//! Pipeline CD audio : TOC, MusicBrainz, extraction, AccurateRip, FLAC/Opus.

mod report;

use crate::naming::{self, Vars};
use crate::{CoreError, Ctx, Stage, WorkDir, deliver, space};
use discogre_cd::{CdError, Paranoia, Toc};
use discogre_config::{CdFormat, Config, ParanoiaMode};
use discogre_detect::DiscInfo;
use discogre_metadata::AlbumMetadata;
use discogre_metadata::musicbrainz::MusicBrainzClient;
use discogre_verify::{VerifyResult, VerifyStatus};
use std::path::{Path, PathBuf};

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

fn paranoia(mode: ParanoiaMode) -> Paranoia {
    match mode {
        ParanoiaMode::Full => Paranoia::Full,
        ParanoiaMode::Overlap => Paranoia::Overlap,
        ParanoiaMode::Disable => Paranoia::Disable,
    }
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

/// Rip CD complet. Retourne le dossier de l'album.
pub fn rip_cd(job: &CdJob, ctx: &Ctx, work: &mut WorkDir) -> Result<PathBuf, CoreError> {
    let cfg = &job.config;
    let toc = &job.toc;
    let audio_numbers: Vec<u32> = toc.audio_tracks().map(|t| t.number).collect();
    let total_tracks = audio_numbers.len() as u32;

    // --- Métadonnées : pochette
    ctx.stage(Stage::Metadata);
    let cover_path = work.join("cover.jpg");
    let mut has_cover = false;
    if cfg.metadata.cover_art {
        if let Some(id) = &job.album.musicbrainz_id {
            ctx.progress(0, 0, "pochette (Cover Art Archive)");
            match discogre_metadata::cover::fetch_front(id, cfg.metadata.cover_max_size) {
                Ok(bytes) => {
                    std::fs::write(&cover_path, bytes)?;
                    has_cover = true;
                }
                Err(e) => ctx.warn(format!("pochette indisponible : {e}")),
            }
        }
    }

    // --- Espace disque
    let sectors: u64 = job
        .tracks
        .iter()
        .filter_map(|n| toc.track(*n))
        .map(|t| u64::from(t.sector_count()))
        .sum();
    let bytes = sectors * 2352;
    space::ensure_space(work.path(), bytes + bytes / 20)?;
    space::ensure_space(&cfg.general.output_dir, bytes * 7 / 10)?;

    // --- Extraction
    ctx.check_cancel()?;
    ctx.stage(Stage::Extract);
    let offset = match cfg.cd.read_offset {
        Some(o) => o,
        None => {
            ctx.warn(
                "cd.read_offset non configuré : offset 0 utilisé, les sommes AccurateRip \
                 risquent de ne pas correspondre (voir la base des offsets AccurateRip)",
            );
            0
        }
    };
    let mode = paranoia(cfg.cd.paranoia_mode);
    let mut rips: Vec<(TrackRip, PathBuf)> = Vec::new();
    let mut done: u64 = 0;
    for &n in &job.tracks {
        ctx.check_cancel()?;
        let track = toc
            .track(n)
            .filter(|t| t.is_audio)
            .ok_or_else(|| CoreError::Analysis(format!("piste {n} absente ou non audio")))?;
        let wav = work.join(&format!("track{n:02}.wav"));
        let report = discogre_cd::extract_track(
            &job.device,
            track,
            offset,
            mode,
            &wav,
            ctx.cancel,
            |s, _| {
                ctx.progress(
                    done + s,
                    sectors,
                    format!("piste {n} ({}/{})", rips.len() + 1, job.tracks.len()),
                );
            },
        )?;
        done += u64::from(track.sector_count());
        if report.skips > 0 {
            ctx.warn(format!(
                "piste {n} : {} secteur(s) illisible(s) ignoré(s)",
                report.skips
            ));
        }
        let frames = discogre_cd::wav::read_frames(&wav)
            .map_err(|e| CoreError::Extraction(format!("piste {n} : {e}")))?;
        let position = audio_numbers
            .iter()
            .position(|x| *x == n)
            .map(|p| p as u32 + 1)
            .unwrap_or(n);
        let (ar_v1, ar_v2) =
            discogre_verify::accuraterip::compute_crcs(&frames, position, total_tracks);
        rips.push((
            TrackRip {
                number: n,
                crc32: discogre_verify::crc32(&frames),
                ar_v1,
                ar_v2,
                skips: report.skips,
                scratches: report.scratches,
                accuraterip: None,
                output: None,
            },
            wav,
        ));
    }
    if job.eject {
        if let Err(e) = discogre_detect::eject(&job.device) {
            ctx.warn(format!("éjection impossible : {e}"));
        }
    }
    ctx.drive_released();

    // --- AccurateRip
    if cfg.cd.accuraterip {
        ctx.stage(Stage::Verify);
        ctx.progress(0, 0, "interrogation d'AccurateRip");
        match discogre_verify::accuraterip::fetch_dbar(&toc.accuraterip_url()) {
            Ok(entries) => {
                let crcs: Vec<(u32, u32, u32)> = rips
                    .iter()
                    .map(|(r, _)| {
                        let pos = audio_numbers
                            .iter()
                            .position(|x| *x == r.number)
                            .unwrap_or(0) as u32
                            + 1;
                        (pos, r.ar_v1, r.ar_v2)
                    })
                    .collect();
                let results =
                    discogre_verify::accuraterip::compare(entries.as_deref().unwrap_or(&[]), &crcs);
                for ((r, _), mut res) in rips.iter_mut().zip(results) {
                    res.track = r.number;
                    if res.status == VerifyStatus::AccurateRipMismatch {
                        ctx.warn(format!("piste {} : {}", r.number, res.status));
                    }
                    r.accuraterip = Some(res);
                }
                if entries.is_none() {
                    ctx.log("disque absent de la base AccurateRip");
                }
            }
            Err(e) => ctx.warn(e.to_string()),
        }
    }

    // --- Encodage et tags
    ctx.check_cancel()?;
    ctx.stage(Stage::Encode);
    let ext = cfg.cd.format.extension();
    let mut album_dir: Option<PathBuf> = None;
    let count = rips.len() as u64;
    for (i, (r, wav)) in rips.iter_mut().enumerate() {
        ctx.check_cancel()?;
        ctx.progress(i as u64, count, format!("piste {}", r.number));
        let tags = track_tags(&job.album, r.number, total_tracks, &job.musicbrainz_id);
        let encoded = work.join(&format!("track{:02}.{ext}", r.number));
        match cfg.cd.format {
            CdFormat::Flac => {
                let args = discogre_encode::audio::flac_args(
                    wav,
                    &encoded,
                    cfg.cd.flac_level,
                    &tags,
                    has_cover.then_some(cover_path.as_path()),
                );
                discogre_encode::run_tool(
                    discogre_process::command("flac").args(args),
                    ctx.cancel,
                )?;
            }
            CdFormat::Opus => {
                let args =
                    discogre_encode::audio::opus_args(wav, &encoded, cfg.cd.opus_bitrate, &tags);
                discogre_encode::run_ffmpeg(&args, ctx.cancel, |_| {})?;
            }
        }
        let rel = naming::render(&cfg.cd.naming, &track_vars(&job.album, r.number), Some(ext));
        let dest = deliver::move_unique(&encoded, &cfg.general.output_dir.join(rel))?;
        if album_dir.is_none() {
            album_dir = dest.parent().map(Path::to_path_buf);
        }
        r.output = Some(dest);
        let _ = std::fs::remove_file(&*wav);
    }
    ctx.progress(count, count, "");

    // --- Fichiers d'accompagnement
    ctx.stage(Stage::Tag);
    let album_dir = album_dir.unwrap_or_else(|| cfg.general.output_dir.clone());
    if has_cover {
        let dest = album_dir.join("cover.jpg");
        if !dest.exists() {
            std::fs::copy(&cover_path, dest)?;
        }
    }
    let rips: Vec<TrackRip> = rips.into_iter().map(|(r, _)| r).collect();
    if cfg.cd.cue_sheet {
        let name = naming::render("{album}", &track_vars(&job.album, 1), Some("cue"));
        std::fs::write(
            deliver::unique_path(&album_dir.join(name)),
            cue_sheet(&job.album, &rips, &album_dir),
        )?;
    }
    let log = rip_log(job, &rips, offset);
    std::fs::write(deliver::unique_path(&album_dir.join("rip.log")), log)?;
    let mismatches = rips
        .iter()
        .filter(|r| {
            r.accuraterip
                .as_ref()
                .is_some_and(|a| a.status == VerifyStatus::AccurateRipMismatch)
        })
        .count();
    if mismatches > 0 {
        ctx.warn(format!(
            "{mismatches} piste(s) non conforme(s) à AccurateRip — voir rip.log"
        ));
    }
    Ok(album_dir)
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
}
