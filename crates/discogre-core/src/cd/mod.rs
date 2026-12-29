//! Pipeline CD audio : TOC, MusicBrainz, extraction, AccurateRip, FLAC/Opus.

mod report;

use crate::naming::{self, Vars};
use crate::{CoreError, Ctx, Stage, WorkDir, deliver, space};
use discogre_cd::wav::{WavData, WavError};
use discogre_cd::{CdError, ExtractReport, Paranoia, Toc};
use discogre_config::{CdFormat, Config, ParanoiaMode};
use discogre_detect::DiscInfo;
use discogre_encode::audio;
use discogre_metadata::AlbumMetadata;
use discogre_metadata::musicbrainz::MusicBrainzClient;
use discogre_verify::accuraterip::DbarEntry;
use discogre_verify::{TrackSums, VerifyResult, VerifyStatus, accuraterip};
use std::path::{Path, PathBuf};
use std::process::Command;

pub use report::{cue_sheet, rip_log};

#[derive(Debug, Clone, serde::Serialize)]
pub struct CdAnalysis {
    pub info: DiscInfo,
    pub toc: Toc,
    pub musicbrainz_id: String,
    pub releases: Vec<AlbumMetadata>,
    pub warnings: Vec<String>,
}

impl From<CdError> for CoreError {
    fn from(e: CdError) -> Self {
        match e {
            CdError::Cancelled => Self::Cancelled,
            CdError::ToolMissing(t) => Self::MissingDependency(t),
            CdError::NotAudioCd => Self::UnsupportedDisc("aucune piste audio".into()),
            e @ CdError::Open(_) => Self::Analysis(e.to_string()),
            e @ CdError::ReadError { .. } => Self::Extraction(e.to_string()),
        }
    }
}

pub fn analyze_cd(info: DiscInfo, cfg: &Config) -> Result<CdAnalysis, CoreError> {
    let toc = discogre_cd::read_toc(&info.device_path)?;
    let musicbrainz_id = toc.musicbrainz_id();
    let mut warnings = Vec::new();
    let mut releases = Vec::new();
    if cfg.metadata.musicbrainz_enabled {
        match MusicBrainzClient::new()
            .and_then(|c| c.lookup_disc(&musicbrainz_id, &toc.musicbrainz_toc(), toc.track_count()))
        {
            Ok(r) if r.is_empty() => {
                warnings.push(format!("disque inconnu de MusicBrainz ({musicbrainz_id})"))
            }
            Ok(r) => releases = r,
            Err(e) => warnings.push(format!("MusicBrainz : {e}")),
        }
    }
    Ok(CdAnalysis {
        info,
        toc,
        musicbrainz_id,
        releases,
        warnings,
    })
}

/// Parse une sélection de pistes `1,3-5`.
pub fn parse_tracks(spec: &str, available: &[u32]) -> Result<Vec<u32>, CoreError> {
    let mut out = Vec::new();
    for part in spec.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let bad = || CoreError::Analysis(format!("sélection de pistes invalide : « {part} »"));
        let (a, b) = match part.split_once('-') {
            Some((a, b)) => (
                a.trim().parse::<u32>().map_err(|_| bad())?,
                b.trim().parse::<u32>().map_err(|_| bad())?,
            ),
            None => {
                let n = part.parse::<u32>().map_err(|_| bad())?;
                (n, n)
            }
        };
        if a > b {
            return Err(bad());
        }
        for n in a..=b {
            if !available.contains(&n) {
                return Err(CoreError::Analysis(format!(
                    "piste {n} inexistante (pistes audio : {})",
                    available
                        .iter()
                        .map(u32::to_string)
                        .collect::<Vec<_>>()
                        .join(", ")
                )));
            }
            if !out.contains(&n) {
                out.push(n);
            }
        }
    }
    if out.is_empty() {
        return Err(CoreError::Analysis("aucune piste sélectionnée".into()));
    }
    out.sort_unstable();
    Ok(out)
}

#[derive(Debug, Clone)]
pub struct CdJob {
    pub device: PathBuf,
    pub drive_name: String,
    pub toc: Toc,
    pub musicbrainz_id: String,
    pub album: AlbumMetadata,
    pub tracks: Vec<u32>,
    pub config: Config,
    pub eject: bool,
}

impl CdJob {
    /// `release` : index dans `analysis.releases` (défaut : la première).
    pub fn new(
        analysis: &CdAnalysis,
        release: Option<usize>,
        tracks: Option<Vec<u32>>,
        config: Config,
        eject: bool,
    ) -> Self {
        let numbers: Vec<u32> = analysis.toc.audio_tracks().map(|t| t.number).collect();
        let album = release
            .and_then(|i| analysis.releases.get(i))
            .or(analysis.releases.first())
            .cloned()
            .unwrap_or_else(|| AlbumMetadata::unknown(&numbers));
        let drive_name = discogre_detect::OpticalDrive::scan()
            .into_iter()
            .find(|d| d.path == analysis.info.device_path)
            .map(|d| format!("{} {}", d.vendor, d.model))
            .unwrap_or_else(|| analysis.info.device_path.display().to_string());
        Self {
            device: analysis.info.device_path.clone(),
            drive_name,
            toc: analysis.toc.clone(),
            musicbrainz_id: analysis.musicbrainz_id.clone(),
            album,
            tracks: tracks.unwrap_or(numbers),
            config,
            eject,
        }
    }
}

/// Résultat d'extraction d'une piste.
#[derive(Debug, Clone)]
pub struct TrackRip {
    pub number: u32,
    pub crc32: u32,
    pub ar_v1: u32,
    pub ar_v2: u32,
    pub skips: u32,
    pub scratches: u32,
    pub accuraterip: Option<VerifyResult>,
    pub output: Option<PathBuf>,
}

/// Choisit le mode de lecture de chaque piste.
struct ReadPlan<'a> {
    /// Mode de référence, utilisé quand la lecture rapide n'est pas possible.
    thorough: Paranoia,
    /// Base AccurateRip, tant que la lecture rapide vaut la peine d'être tentée.
    fast: Option<&'a [DbarEntry]>,
}

impl<'a> ReadPlan<'a> {
    fn new(cfg: &Config, dbar: Option<&'a [DbarEntry]>, ctx: &Ctx) -> Self {
        let thorough = match cfg.cd.paranoia_mode {
            ParanoiaMode::Auto | ParanoiaMode::Full => Paranoia::Full,
            ParanoiaMode::Overlap => Paranoia::Overlap,
            ParanoiaMode::Disable => Paranoia::Disable,
        };
        let mut fast = None;
        if cfg.cd.paranoia_mode == ParanoiaMode::Auto {
            fast = dbar.filter(|e| !e.is_empty() && cfg.cd.read_offset.is_some());
            if fast.is_none() {
                ctx.log("lecture rapide impossible sans AccurateRip ni offset : mode complet");
            }
        }
        Self { thorough, fast }
    }
}

/// La base AccurateRip contient-elle ces sommes pour la piste `position` ?
fn is_confirmed(dbar: &[DbarEntry], position: u32, sums: &TrackSums) -> bool {
    let ar = sums.accuraterip();
    accuraterip::compare(dbar, &[(position, ar.v1(), ar.v2())])
        .iter()
        .any(|r| r.ar_confidence.is_some())
}

/// Tags Vorbis d'une piste.
pub fn track_tags(
    album: &AlbumMetadata,
    number: u32,
    track_total: u32,
    disc_id: &str,
) -> Vec<(String, String)> {
    let t = album.track(number);
    let mut tags: Vec<(String, String)> = vec![
        (
            "TITLE".into(),
            t.map(|t| t.title.clone())
                .unwrap_or_else(|| format!("Piste {number}")),
        ),
        (
            "ARTIST".into(),
            t.and_then(|t| t.artist.clone())
                .unwrap_or_else(|| album.artist.clone()),
        ),
        ("ALBUM".into(), album.title.clone()),
        ("ALBUMARTIST".into(), album.artist.clone()),
        ("TRACKNUMBER".into(), number.to_string()),
        ("TRACKTOTAL".into(), track_total.to_string()),
        ("DISCNUMBER".into(), album.disc_number.to_string()),
        ("DISCTOTAL".into(), album.disc_total.to_string()),
    ];
    let mut opt = |k: &str, v: Option<String>| {
        if let Some(v) = v.filter(|v| !v.is_empty()) {
            tags.push((k.to_string(), v));
        }
    };
    opt(
        "DATE",
        album.date.clone().or(album.year.map(|y| y.to_string())),
    );
    opt("LABEL", album.label.clone());
    opt("RELEASECOUNTRY", album.country.clone());
    opt("GENRE", album.genre.clone());
    opt("MUSICBRAINZ_ALBUMID", album.musicbrainz_id.clone());
    opt(
        "MUSICBRAINZ_ALBUMARTISTID",
        album.musicbrainz_artist_id.clone(),
    );
    opt(
        "MUSICBRAINZ_RELEASETRACKID",
        t.and_then(|t| t.musicbrainz_track_id.clone()),
    );
    opt(
        "MUSICBRAINZ_TRACKID",
        t.and_then(|t| t.musicbrainz_recording_id.clone()),
    );
    opt("MUSICBRAINZ_DISCID", Some(disc_id.to_string()));
    tags
}

fn track_vars(album: &AlbumMetadata, number: u32) -> Vars {
    let t = album.track(number);
    let mut v = Vars::new();
    v.set("artist", &album.artist)
        .set("album", &album.title)
        .set_opt("year", album.year)
        .set("track", number)
        .set("disc", album.disc_number)
        .set(
            "title",
            t.map(|t| t.title.clone())
                .unwrap_or_else(|| format!("Piste {number}")),
        );
    v
}

/// Rang (1…) de la piste parmi les pistes audio, tel qu'attendu par AccurateRip.
fn audio_position(toc: &Toc, number: u32) -> u32 {
    toc.audio_tracks()
        .position(|t| t.number == number)
        .map_or(number, |p| p as u32 + 1)
}

/// Piste extraite, en attente d'encodage.
struct Extracted {
    rip: TrackRip,
    wav: PathBuf,
}

/// Rip CD complet. Retourne le dossier de l'album.
pub fn rip_cd(job: &CdJob, ctx: &Ctx, work: &mut WorkDir) -> Result<PathBuf, CoreError> {
    let cfg = &job.config;

    ctx.stage(Stage::Metadata);
    let cover = fetch_cover(job, ctx, work)?;
    let dbar = fetch_accuraterip(job, ctx);

    let sectors: u64 = job
        .tracks
        .iter()
        .filter_map(|n| job.toc.track(*n))
        .map(|t| u64::from(t.sector_count()))
        .sum();
    let bytes = sectors * 2352;
    space::ensure_space(work.path(), bytes + bytes / 20)?;
    space::ensure_space(&cfg.general.output_dir, bytes * 7 / 10)?;

    ctx.check_cancel()?;
    ctx.stage(Stage::Extract);
    let offset = read_offset(cfg, ctx);
    let plan = ReadPlan::new(cfg, dbar.as_deref(), ctx);
    let mut tracks = extract_tracks(job, ctx, work, offset, sectors, plan)?;
    if job.eject
        && let Err(e) = discogre_detect::eject(&job.device)
    {
        ctx.warn(format!("éjection impossible : {e}"));
    }
    ctx.drive_released();

    if let Some(dbar) = &dbar {
        ctx.stage(Stage::Verify);
        check_accuraterip(&job.toc, dbar, &mut tracks, ctx);
    }

    ctx.check_cancel()?;
    ctx.stage(Stage::Encode);
    let rips = encode_tracks(job, ctx, work, tracks, cover.as_deref())?;

    ctx.stage(Stage::Tag);
    let album_dir = rips
        .first()
        .and_then(|r| r.output.as_deref()?.parent())
        .unwrap_or(&cfg.general.output_dir)
        .to_path_buf();
    write_companions(job, &rips, offset, cover.as_deref(), &album_dir)?;
    let mismatches = rips
        .iter()
        .filter_map(|r| r.accuraterip.as_ref())
        .filter(|a| a.status == VerifyStatus::AccurateRipMismatch)
        .count();
    if mismatches > 0 {
        ctx.warn(format!(
            "{mismatches} piste(s) non conforme(s) à AccurateRip — voir rip.log"
        ));
    }
    Ok(album_dir)
}

/// Télécharge la pochette dans `work` ; `None` si désactivée ou indisponible.
fn fetch_cover(job: &CdJob, ctx: &Ctx, work: &WorkDir) -> Result<Option<PathBuf>, CoreError> {
    let meta = &job.config.metadata;
    let Some(id) = job.album.musicbrainz_id.as_ref().filter(|_| meta.cover_art) else {
        return Ok(None);
    };
    ctx.progress(0, 0, "pochette (Cover Art Archive)");
    match discogre_metadata::cover::fetch_front(id, meta.cover_max_size) {
        Ok(bytes) => {
            let path = work.join("cover.jpg");
            std::fs::write(&path, bytes)?;
            Ok(Some(path))
        }
        Err(e) => {
            ctx.warn(format!("pochette indisponible : {e}"));
            Ok(None)
        }
    }
}

fn read_offset(cfg: &Config, ctx: &Ctx) -> i32 {
    cfg.cd.read_offset.unwrap_or_else(|| {
        ctx.warn(
            "cd.read_offset non configuré : offset 0 utilisé, les sommes AccurateRip \
             risquent de ne pas correspondre (voir la base des offsets AccurateRip)",
        );
        0
    })
}

/// Extrait les pistes demandées en WAV et calcule leurs sommes de contrôle.
fn extract_tracks(
    job: &CdJob,
    ctx: &Ctx,
    work: &WorkDir,
    offset: i32,
    sectors: u64,
    mut plan: ReadPlan,
) -> Result<Vec<Extracted>, CoreError> {
    let toc = &job.toc;
    let total_tracks = toc.track_count() as u32;
    let mut out: Vec<Extracted> = Vec::with_capacity(job.tracks.len());
    let mut done: u64 = 0;
    for (i, &n) in job.tracks.iter().enumerate() {
        ctx.check_cancel()?;
        let track = toc
            .track(n)
            .filter(|t| t.is_audio)
            .ok_or_else(|| CoreError::Analysis(format!("piste {n} absente ou non audio")))?;
        let position = audio_position(toc, n);
        let wav = work.join(&format!("track{n:02}.wav"));
        let label = format!("piste {n} ({}/{})", i + 1, job.tracks.len());
        let read = |mode, label: &str| -> Result<(ExtractReport, TrackSums), CoreError> {
            let report = discogre_cd::extract_track(
                &job.device,
                track,
                offset,
                mode,
                &wav,
                ctx.cancel,
                |s, _| ctx.progress(done + s, sectors, label),
            )?;
            let sums = track_sums(&wav, position, total_tracks)
                .map_err(|e| CoreError::Extraction(format!("piste {n} : {e}")))?;
            Ok((report, sums))
        };

        let mut fast_read = None;
        if let Some(dbar) = plan.fast {
            match read(Paranoia::Disable, &label) {
                Ok((report, sums)) if report.skips == 0 && is_confirmed(dbar, position, &sums) => {
                    ctx.log(format!("piste {n} : lecture rapide confirmée"));
                    fast_read = Some((report, sums));
                }
                // Une lecture ratée ou non confirmée se rattrape en mode complet.
                Ok(_) | Err(CoreError::Extraction(_)) => {
                    ctx.log(format!("piste {n} : non confirmée, relecture complète"));
                }
                Err(e) => return Err(e),
            }
        }
        let (report, sums) = match fast_read {
            Some(r) => r,
            None => {
                let r = read(plan.thorough, &label)?;
                // Toujours pas confirmée (autre pressage, mauvais offset, disque
                // abîmé) : inutile de lire deux fois les pistes suivantes.
                if plan
                    .fast
                    .take_if(|dbar| !is_confirmed(dbar, position, &r.1))
                    .is_some()
                {
                    ctx.log("lecture rapide abandonnée pour la suite du disque");
                }
                r
            }
        };
        done += u64::from(track.sector_count());
        if report.skips > 0 {
            ctx.warn(format!(
                "piste {n} : {} secteur(s) illisible(s) ignoré(s)",
                report.skips
            ));
        }
        out.push(Extracted {
            rip: TrackRip {
                number: n,
                crc32: sums.crc32(),
                ar_v1: sums.accuraterip().v1(),
                ar_v2: sums.accuraterip().v2(),
                skips: report.skips,
                scratches: report.scratches,
                accuraterip: None,
                output: None,
            },
            wav,
        });
    }
    Ok(out)
}

fn track_sums(wav: &Path, position: u32, total_tracks: u32) -> Result<TrackSums, WavError> {
    let data = WavData::open(wav)?;
    let mut sums = TrackSums::new(position, total_tracks, data.frames());
    data.for_each_block(|pcm| sums.update(pcm))?;
    Ok(sums)
}

/// Entrées AccurateRip du disque (vide s'il est absent de la base) ; `None` si
/// la vérification est désactivée ou la base injoignable, ce qui n'est pas bloquant.
fn fetch_accuraterip(job: &CdJob, ctx: &Ctx) -> Option<Vec<DbarEntry>> {
    if !job.config.cd.accuraterip {
        return None;
    }
    ctx.progress(0, 0, "interrogation d'AccurateRip");
    match accuraterip::fetch_dbar(&job.toc.accuraterip_url()) {
        Ok(Some(entries)) => Some(entries),
        Ok(None) => {
            ctx.log("disque absent de la base AccurateRip");
            Some(Vec::new())
        }
        Err(e) => {
            ctx.warn(e.to_string());
            None
        }
    }
}

/// Compare les pistes à la base AccurateRip.
fn check_accuraterip(toc: &Toc, dbar: &[DbarEntry], tracks: &mut [Extracted], ctx: &Ctx) {
    let crcs: Vec<(u32, u32, u32)> = tracks
        .iter()
        .map(|t| (audio_position(toc, t.rip.number), t.rip.ar_v1, t.rip.ar_v2))
        .collect();
    let results = accuraterip::compare(dbar, &crcs);
    for (Extracted { rip, .. }, mut res) in tracks.iter_mut().zip(results) {
        res.track = rip.number;
        if res.status == VerifyStatus::AccurateRipMismatch {
            ctx.warn(format!("piste {} : {}", rip.number, res.status));
        }
        rip.accuraterip = Some(res);
    }
}

/// Encode, étiquette et livre chaque piste ; les WAV sont supprimés au fur et à mesure.
fn encode_tracks(
    job: &CdJob,
    ctx: &Ctx,
    work: &WorkDir,
    tracks: Vec<Extracted>,
    cover: Option<&Path>,
) -> Result<Vec<TrackRip>, CoreError> {
    let cfg = &job.config;
    let ext = cfg.cd.format.extension();
    let total_tracks = job.toc.track_count() as u32;
    let count = tracks.len() as u64;
    let mut rips = Vec::with_capacity(tracks.len());
    for (i, Extracted { mut rip, wav }) in tracks.into_iter().enumerate() {
        ctx.check_cancel()?;
        ctx.progress(i as u64, count, format!("piste {}", rip.number));
        let tags = track_tags(&job.album, rip.number, total_tracks, &job.musicbrainz_id);
        let encoded = work.join(&format!("track{:02}.{ext}", rip.number));
        match cfg.cd.format {
            CdFormat::Flac => {
                let args = audio::flac_args(&wav, &encoded, cfg.cd.flac_level, &tags, cover);
                discogre_encode::run_tool(Command::new("flac").args(args), ctx.cancel)?;
            }
            CdFormat::Opus => {
                let args = audio::opus_args(&wav, &encoded, cfg.cd.opus_bitrate, &tags);
                discogre_encode::run_ffmpeg(&args, ctx.cancel, |_| {})?;
            }
        }
        let vars = track_vars(&job.album, rip.number);
        let rel = naming::render(&cfg.cd.naming, &vars, Some(ext));
        rip.output = Some(deliver::move_unique(
            &encoded,
            &cfg.general.output_dir.join(rel),
        )?);
        let _ = std::fs::remove_file(&wav);
        rips.push(rip);
    }
    ctx.progress(count, count, "");
    Ok(rips)
}

/// Pochette, cue sheet et journal de rip, à côté des pistes.
fn write_companions(
    job: &CdJob,
    rips: &[TrackRip],
    offset: i32,
    cover: Option<&Path>,
    album_dir: &Path,
) -> Result<(), CoreError> {
    if let Some(cover) = cover {
        let dest = album_dir.join("cover.jpg");
        if !dest.exists() {
            std::fs::copy(cover, dest)?;
        }
    }
    if job.config.cd.cue_sheet {
        let name = naming::render("{album}", &track_vars(&job.album, 1), Some("cue"));
        std::fs::write(
            deliver::unique_path(&album_dir.join(name)),
            cue_sheet(&job.album, rips, album_dir),
        )?;
    }
    std::fs::write(
        deliver::unique_path(&album_dir.join("rip.log")),
        rip_log(job, rips, offset),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_selection() {
        let avail = [1, 2, 3, 4, 5, 6];
        assert_eq!(parse_tracks("1,3-5", &avail).unwrap(), [1, 3, 4, 5]);
        assert_eq!(parse_tracks(" 6 , 1-2,2 ", &avail).unwrap(), [1, 2, 6]);
        assert!(parse_tracks("7", &avail).is_err());
        assert!(parse_tracks("3-1", &avail).is_err());
        assert!(parse_tracks("a", &avail).is_err());
        assert!(parse_tracks("", &avail).is_err());
    }

    #[test]
    fn tags_and_vars() {
        let mut album = AlbumMetadata::unknown(&[1, 2]);
        album.musicbrainz_id = Some("rel".into());
        album.year = Some(1999);
        album.tracks[1].artist = Some("Invité".into());
        let tags = track_tags(&album, 2, 2, "DISC");
        let get = |k: &str| tags.iter().find(|(kk, _)| kk == k).map(|(_, v)| v.as_str());
        assert_eq!(get("TITLE"), Some("Piste 2"));
        assert_eq!(get("ARTIST"), Some("Invité"));
        assert_eq!(get("ALBUMARTIST"), Some("Artiste inconnu"));
        assert_eq!(get("DATE"), Some("1999"));
        assert_eq!(get("MUSICBRAINZ_ALBUMID"), Some("rel"));
        assert_eq!(get("LABEL"), None);
        let p = naming::render(
            &Config::default().cd.naming,
            &track_vars(&album, 2),
            Some("flac"),
        );
        assert_eq!(
            p,
            PathBuf::from("Artiste inconnu/Album inconnu/02 - Piste 2.flac")
        );
    }

    /// Pistes lues sur une image avec une base donnée : (journal, CRC32).
    fn read_image(tag: &str, corrupt: &[u32], offset: Option<i32>) -> (Vec<String>, Vec<u32>) {
        const SECTOR: usize = 2352;
        let root = std::env::temp_dir().join(format!("discogre-auto-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        // 3 pistes de 4 s. Son continu, pas du bruit : cd-paranoia devine l'ordre
        // des octets d'après la régularité du signal.
        let pcm: Vec<u8> = (0..900 * SECTOR / 4)
            .flat_map(|i| {
                let t = i as f64;
                let wave = |f: f64| ((t * f).sin() * 9000.0 + (t * f / 37.0).sin() * 4000.0) as i16;
                let ([a, b], [c, d]) = (wave(0.06).to_le_bytes(), wave(0.041).to_le_bytes());
                [a, b, c, d]
            })
            .collect();
        std::fs::write(root.join("d.bin"), &pcm).unwrap();
        let cue = root.join("d.cue");
        std::fs::write(
            &cue,
            "FILE \"d.bin\" BINARY\n  TRACK 01 AUDIO\n    INDEX 01 00:00:00\n  \
             TRACK 02 AUDIO\n    INDEX 01 00:04:00\n  TRACK 03 AUDIO\n    INDEX 01 00:08:00\n",
        )
        .unwrap();
        let tracks = pcm
            .chunks(300 * SECTOR)
            .zip(1u32..)
            .map(|(t, n)| {
                let mut sums = TrackSums::new(n, 3, t.len() as u64 / 4);
                sums.update(t);
                let bad = u32::from(corrupt.contains(&n));
                (9, sums.accuraterip().v2().wrapping_add(bad))
            })
            .collect();
        let dbar = [DbarEntry {
            id1: 0,
            id2: 0,
            cddb: 0,
            tracks,
        }];
        let mut config = Config::default();
        config.cd.paranoia_mode = ParanoiaMode::Auto;
        config.cd.read_offset = offset;
        let job = CdJob {
            device: cue,
            drive_name: "image".into(),
            toc: Toc::from_offsets(1, &[0, 300, 600], 900, &[]),
            musicbrainz_id: String::new(),
            album: AlbumMetadata::unknown(&[1, 2, 3]),
            tracks: vec![1, 2, 3],
            config,
            eject: false,
        };
        let log = std::sync::Mutex::new(Vec::new());
        let sink = crate::FnSink(|e| {
            if let crate::ProgressEvent::Log(l) = e {
                log.lock().unwrap().push(l);
            }
        });
        let cancel = crate::CancelToken::new();
        let ctx = Ctx {
            sink: &sink,
            cancel: &cancel,
        };
        let work = WorkDir::create(&root).unwrap();
        let plan = ReadPlan::new(&job.config, Some(&dbar), &ctx);
        let out = extract_tracks(&job, &ctx, &work, 0, 900, plan).unwrap();
        for (t, raw) in out.iter().zip(pcm.chunks(300 * SECTOR)) {
            assert_eq!(t.rip.crc32, crc32fast::hash(raw), "piste {}", t.rip.number);
        }
        drop(work);
        std::fs::remove_dir_all(&root).unwrap();
        let crcs = out.iter().map(|t| t.rip.crc32).collect();
        (log.into_inner().unwrap(), crcs)
    }

    #[test]
    fn auto_mode_rereads_only_unconfirmed_tracks() {
        if discogre_process::which("cd-paranoia").is_none() {
            eprintln!("cd-paranoia absent : test ignoré");
            return;
        }
        let (log, crcs) = read_image("ok", &[], Some(0));
        assert_eq!(crcs.len(), 3);
        assert_eq!(log.len(), 3, "{log:?}");
        assert!(log.iter().all(|l| l.contains("confirmée")), "{log:?}");

        // Piste 2 jamais confirmée : relue, puis la piste 3 est lue une seule fois.
        let (log, _) = read_image("bad", &[2], Some(0));
        assert_eq!(
            log,
            [
                "piste 1 : lecture rapide confirmée",
                "piste 2 : non confirmée, relecture complète",
                "lecture rapide abandonnée pour la suite du disque",
            ]
        );

        // Sans offset configuré, AccurateRip ne peut rien confirmer.
        let (log, _) = read_image("offset", &[], None);
        assert_eq!(log.len(), 1, "{log:?}");
        assert!(log[0].contains("mode complet"), "{log:?}");
    }
}
