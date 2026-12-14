//! Pipeline DVD : analyse, métadonnées, remux, encodage, vérification, livraison.

pub mod plan;

use crate::naming::{self, Vars};
use crate::{CoreError, Ctx, Stage, WorkDir, deliver, space};
use discogre_config::{Config, VideoCodec};
use discogre_detect::{DiscInfo, SourceKind};
use discogre_dvd::{DvdDisc, DvdError, DvdTitle, Selection};
use discogre_encode::{EncodeError, MediaInfo, StreamKind};
use discogre_metadata::{MovieMetadata, clean_volume_label, tmdb::TmdbClient};
use std::path::{Path, PathBuf};

pub use plan::StreamSelection;

/// Écart de durée toléré entre le remux et la sortie encodée.
const DURATION_TOLERANCE_SECS: f64 = 2.0;

/// Conseil d'installation de libdvdcss selon la plate-forme.
const DVDCSS_HINT: &str = if cfg!(windows) {
    "libdvdcss-2.dll absente du dossier de discogre — réinstallez l'archive complète"
} else {
    "installez libdvdcss (Arch : pacman -S libdvdcss ; \
     Debian/Ubuntu : apt install libdvd-pkg && dpkg-reconfigure libdvd-pkg)"
};

#[derive(Debug, Clone, serde::Serialize)]
pub struct DvdAnalysis {
    pub info: DiscInfo,
    pub disc: DvdDisc,
    pub selection: Selection,
}

impl DvdAnalysis {
    /// Titre principal, ou `title` s'il est fourni.
    pub fn pick(&self, title: Option<u32>) -> Result<&DvdTitle, CoreError> {
        let index = match title {
            Some(t) => t,
            None => self
                .selection
                .main
                .ok_or_else(|| CoreError::Analysis("aucun titre de plus d'une minute".into()))?,
        };
        self.disc.title(index).ok_or_else(|| {
            CoreError::Analysis(format!(
                "titre {index} inexistant (titres : 1–{})",
                self.disc.titles.len()
            ))
        })
    }

    /// Nom lisible tiré du label du volume.
    pub fn display_name(&self) -> Option<String> {
        self.disc
            .volume_label
            .as_deref()
            .or(self.info.label.as_deref())
            .and_then(clean_volume_label)
    }
}

pub fn analyze_dvd(info: DiscInfo) -> Result<DvdAnalysis, CoreError> {
    let disc = DvdDisc::open(&info.device_path).map_err(|e| match e {
        DvdError::NoVideoTs => {
            CoreError::UnsupportedDisc("disque sans VIDEO_TS (disque de données ?)".into())
        }
        e => CoreError::Analysis(e.to_string()),
    })?;
    if disc.titles.is_empty() {
        return Err(CoreError::Analysis("aucun titre lisible sur le DVD".into()));
    }
    let selection = disc.select_main();
    Ok(DvdAnalysis {
        info,
        disc,
        selection,
    })
}

/// Paramètres d'un rip DVD.
#[derive(Debug, Clone)]
pub struct DvdJob {
    pub source: PathBuf,
    pub source_kind: SourceKind,
    pub title: DvdTitle,
    /// Label nettoyé, utilisé pour la recherche et à défaut de métadonnées.
    pub name_hint: Option<String>,
    pub label: Option<String>,
    /// Configuration effective (profil appliqué).
    pub config: Config,
    pub eject: bool,
    /// Métadonnées déjà choisies (TUI) ; sinon recherche TMDb automatique.
    pub movie: Option<MovieMetadata>,
    pub streams: StreamSelection,
    /// Taille et couches du disque, pour la carte de lecture.
    pub geometry: Option<discogre_dvd::Geometry>,
}

impl DvdJob {
    pub fn new(analysis: &DvdAnalysis, title: &DvdTitle, config: Config, eject: bool) -> Self {
        Self {
            source: analysis.info.device_path.clone(),
            source_kind: analysis.info.source,
            title: title.clone(),
            name_hint: analysis.display_name(),
            label: analysis
                .disc
                .volume_label
                .clone()
                .or(analysis.info.label.clone()),
            config,
            eject,
            movie: None,
            streams: StreamSelection::default(),
            geometry: analysis.disc.geometry,
        }
    }
}

struct Naming {
    title: String,
    year: Option<u16>,
    poster: Option<Vec<u8>>,
}

fn resolve_naming(job: &DvdJob, ctx: &Ctx) -> Naming {
    let meta = &job.config.metadata;
    let mut movie = job.movie.clone();
    let mut client = None;
    if movie.is_none() && meta.tmdb_enabled && !meta.tmdb_api_key.trim().is_empty() {
        match (
            TmdbClient::new(meta.tmdb_api_key.clone(), meta.tmdb_language.clone()),
            job.name_hint.as_deref(),
        ) {
            (Ok(c), Some(q)) => {
                ctx.progress(0, 0, format!("recherche TMDb « {q} »"));
                match c.find_movie(q, Some(job.title.duration_secs)) {
                    Ok(Some(m)) => {
                        ctx.log(format!(
                            "TMDb : {} ({})",
                            m.title,
                            m.year.map(|y| y.to_string()).unwrap_or_default()
                        ));
                        movie = Some(m);
                    }
                    Ok(None) => ctx.warn(format!("TMDb : aucun film correspondant à « {q} »")),
                    Err(e) => ctx.warn(format!("TMDb : {e}")),
                }
                client = Some(c);
            }
            (Err(e), _) => ctx.warn(format!("TMDb : {e}")),
            (Ok(_), None) => ctx.warn("TMDb : label du disque inexploitable, recherche ignorée"),
        }
    }
    let poster = match (&movie, meta.cover_art) {
        (Some(m), true) if m.poster_path.is_some() => {
            let c = client.or_else(|| {
                TmdbClient::new(meta.tmdb_api_key.clone(), meta.tmdb_language.clone()).ok()
            });
            c.and_then(|c| match c.fetch_poster(m) {
                Ok(p) => Some(p),
                Err(e) => {
                    ctx.warn(format!("poster TMDb : {e}"));
                    None
                }
            })
        }
        _ => None,
    };
    match movie {
        Some(m) => Naming {
            title: m.title,
            year: m.year,
            poster,
        },
        None => Naming {
            title: job
                .name_hint
                .clone()
                .unwrap_or_else(|| format!("DVD titre {}", job.title.index)),
            year: None,
            poster: None,
        },
    }
}

fn map_extract_error(e: EncodeError) -> CoreError {
    match e {
        EncodeError::Failed(msg)
            if msg.contains("ncrypt") || msg.to_lowercase().contains("css") =>
        {
            CoreError::MissingDependency(format!("DVD chiffré illisible — {DVDCSS_HINT}\n{msg}"))
        }
        EncodeError::Failed(msg) => CoreError::Extraction(msg),
        e => e.into(),
    }
}

/// Exécute un rip DVD complet dans `work`. Retourne le chemin du fichier livré.
pub fn rip_dvd(job: &DvdJob, ctx: &Ctx, work: &mut WorkDir) -> Result<PathBuf, CoreError> {
    let cfg = &job.config;
    let title = &job.title;

    // --- Métadonnées et destination
    ctx.stage(Stage::Metadata);
    let naming_info = resolve_naming(job, ctx);
    let mut vars = Vars::new();
    vars.set("title", &naming_info.title)
        .set_opt("year", naming_info.year)
        .set_opt("label", job.label.as_deref());
    let ext = cfg.dvd.container.extension();
    let dest = cfg
        .general
        .output_dir
        .join(naming::render(&cfg.dvd.naming, &vars, Some(ext)));
    ctx.log(format!("destination : {}", dest.display()));
    let mut metadata = vec![("title".to_string(), naming_info.title.clone())];
    if let Some(y) = naming_info.year {
        metadata.push(("date".into(), y.to_string()));
    }

    // --- Espace disque
    let size = title.size_bytes.max(1);
    space::ensure_space(work.path(), size + size / 10)?;
    let out_need = if cfg.dvd.codec == VideoCodec::Copy {
        size + size / 20
    } else {
        size / 2
    };
    space::ensure_space(&cfg.general.output_dir, out_need)?;

    // --- Étape 1 : remux sans perte
    ctx.check_cancel()?;
    check_dvd_tools()?;
    ctx.stage(Stage::Extract);
    let image = copy_disc_image(job, work, ctx)?;
    // L'image copiée remplace le lecteur, déjà libéré (et éjecté).
    let source = image.as_deref().unwrap_or(&job.source);
    let remux = work.join("title.mkv");
    ctx.progress(0, 0, "ouverture du DVD (récupération des clés CSS)");
    let maps = remux_maps(job, source, ctx);
    let args = discogre_dvd::remux_args(source, title.index, &remux, &maps, &metadata);
    let total = title.duration_secs.max(1.0) as u64;
    let map = crate::DiscMap::new(title, job.geometry);
    let map_secs = map
        .as_ref()
        .map(|m| m.total_secs())
        .filter(|s| *s > 0.0)
        .unwrap_or(title.duration_secs.max(1.0));
    if let (Some(m), None) = (map, &image) {
        ctx.disc_map(m);
    }
    discogre_encode::run_ffmpeg(&args, ctx.cancel, |p| {
        ctx.progress(
            p.out_time_secs as u64,
            total,
            format!("titre {} — {:.1}x", title.index, p.speed),
        );
        if image.is_none() {
            ctx.disc_read(p.out_time_secs / map_secs);
        }
    })
    .map_err(map_extract_error)?;

    if image.is_none() {
        ctx.disc_read(1.0);
        release_drive(job, ctx);
    } else if let Some(iso) = &image {
        // L'image n'est plus utile : place libérée avant l'encodage.
        let _ = std::fs::remove_file(iso);
    }

    // ffmpeg peut sortir sans erreur après une lecture interrompue : le fichier
    // extrait est alors vide ou tronqué, et ne doit pas partir à l'encodage.
    let src = discogre_encode::probe(&remux, &[], ctx.cancel).map_err(|e| {
        CoreError::Extraction(format!(
            "le fichier extrait est illisible ({e}) — lecture du disque interrompue \
             (disque rayé ou lecteur déconnecté ?)"
        ))
    })?;
    check_remux(&src, title, ctx)?;

    // --- Étape 2 : encodage
    let final_file = if cfg.dvd.codec == VideoCodec::Copy {
        if !job.streams.audio.is_none() || !job.streams.subtitles.is_none() {
            ctx.warn("profil sans ré-encodage : toutes les pistes sont conservées");
        }
        remux.clone()
    } else {
        ctx.check_cancel()?;
        ctx.stage(Stage::Encode);
        let _slot = ctx.encode_slot()?;
        let deinterlace = cfg.dvd.auto_deinterlace && {
            ctx.progress(0, 0, "analyse de l'entrelacement");
            let stats =
                discogre_encode::idet::detect(&remux, src.duration_secs, 3, 1000, ctx.cancel)?;
            ctx.log(format!(
                "idet : {:.0} % d'images entrelacées ({} TFF, {} BFF, {} progressives)",
                stats.interlaced_ratio() * 100.0,
                stats.tff,
                stats.bff,
                stats.progressive
            ));
            stats.is_interlaced()
        };
        let encoded = work.join(&format!("encoded.{ext}"));
        let plan = plan::plan(
            &src,
            &remux,
            &encoded,
            cfg,
            deinterlace,
            &job.streams,
            metadata.clone(),
        );
        for w in &plan.warnings {
            ctx.warn(w.clone());
        }
        let total = src.duration_secs.max(1.0) as u64;
        discogre_encode::run_ffmpeg(&plan.job.args(), ctx.cancel, |p| {
            ctx.progress(
                p.out_time_secs as u64,
                total,
                format!("{:.0} i/s — {:.2}x", p.fps, p.speed),
            );
        })?;

        // --- Vérification
        ctx.stage(Stage::Verify);
        let out = discogre_encode::probe(&encoded, &[], ctx.cancel)?;
        verify_output(&src, &out, plan.job.output_stream_count())?;
        encoded
    };

    // --- Livraison
    ctx.stage(Stage::Tag);
    let delivered = deliver::move_unique(&final_file, &dest)?;
    if delivered != dest {
        ctx.warn(format!(
            "{} existait déjà : livré sous {}",
            dest.display(),
            delivered.display()
        ));
    }
    if let Some(poster) = naming_info.poster {
        let cover = cover_path(&delivered, &cfg.general.output_dir);
        if !cover.exists() {
            if let Err(e) = std::fs::write(&cover, poster) {
                ctx.warn(format!("écriture du poster impossible : {e}"));
            }
        }
    }
    Ok(delivered)
}

/// Éjecte le disque si demandé et signale que le lecteur est libre.
fn release_drive(job: &DvdJob, ctx: &Ctx) {
    if job.eject && job.source_kind == SourceKind::Drive {
        if let Err(e) = discogre_detect::eject(&job.source) {
            ctx.warn(format!("éjection impossible : {e}"));
        }
    }
    ctx.drive_released();
}

/// Copie le disque en image ISO par blocs de 1 Mo (`dvd.copy_to_image`).
/// `None` : lecture directe du lecteur (option désactivée, image, disque
/// chiffré, taille inconnue ou place insuffisante).
fn copy_disc_image(job: &DvdJob, work: &WorkDir, ctx: &Ctx) -> Result<Option<PathBuf>, CoreError> {
    if !job.config.dvd.copy_to_image || job.source_kind != SourceKind::Drive {
        return Ok(None);
    }
    // Les secteurs chiffrés ne se lisent pas tels quels : libdvdcss doit
    // négocier avec le lecteur, ce que seule la lecture directe permet.
    match discogre_detect::css_protected(&job.source) {
        Some(false) => {}
        Some(true) => {
            ctx.log("disque chiffré (CSS) : lecture directe, sans copie préalable");
            return Ok(None);
        }
        None => {
            ctx.log("protection du disque inconnue : lecture directe");
            return Ok(None);
        }
    }
    let disc_bytes = match discogre_detect::volume_bytes(&job.source) {
        Ok(b) => b,
        Err(e) => {
            ctx.warn(format!(
                "copie du disque impossible ({e}) : lecture directe"
            ));
            return Ok(None);
        }
    };
    let title_bytes = job.title.size_bytes.max(1);
    if let Err(e) = space::ensure_space(work.path(), disc_bytes + title_bytes + title_bytes / 10) {
        ctx.warn(format!("{e} : lecture directe, sans copie du disque"));
        return Ok(None);
    }

    let iso = work.join("disc.iso");
    let start = std::time::Instant::now();
    let mib = |sectors: u64| (sectors * DVD_SECTOR) >> 20;
    let report = discogre_detect::copy_to_image(&job.source, &iso, |done, total| {
        let secs = start.elapsed().as_secs_f64().max(0.001);
        ctx.progress(
            mib(done),
            mib(total),
            format!("copie du disque — {:.1} Mo/s", mib(done) as f64 / secs),
        );
        ctx.disc_read(done as f64 / total as f64);
        !ctx.cancel.is_cancelled()
    })
    .map_err(|e| match e {
        discogre_detect::DetectError::Cancelled => CoreError::Cancelled,
        e => CoreError::Extraction(format!("copie du disque : {e}")),
    })?;
    let secs = start.elapsed().as_secs_f64().max(0.001);
    ctx.log(format!(
        "disque copié : {} Mo en {:.0} s ({:.1} Mo/s)",
        mib(report.sectors),
        secs,
        mib(report.sectors) as f64 / secs
    ));
    if report.bad_sectors > 0 {
        ctx.warn(format!(
            "{} secteur(s) illisible(s) remplacé(s) par des zéros : défauts possibles à l'image",
            report.bad_sectors
        ));
    }
    ctx.disc_read(1.0);
    release_drive(job, ctx);
    Ok(Some(iso))
}

/// Taille d'un secteur DVD.
const DVD_SECTOR: u64 = 2048;

/// ffmpeg (extraction) et ffprobe (sonde) doivent tous deux connaître le
/// démuxeur `dvdvideo`. Deux installations différentes dans le `PATH` donnent
/// sinon des échecs obscurs (« Unknown input format: dvdvideo »).
fn check_dvd_tools() -> Result<(), CoreError> {
    let ffmpeg_ok = discogre_encode::capabilities().is_some_and(|c| c.dvdvideo);
    let ffprobe_ok = discogre_encode::ffprobe_dvdvideo().unwrap_or(false);
    let missing: Vec<String> = [("ffmpeg", ffmpeg_ok), ("ffprobe", ffprobe_ok)]
        .into_iter()
        .filter(|(_, ok)| !ok)
        .map(|(tool, _)| match discogre_process::which(tool) {
            Some(p) => format!("{tool} ({})", p.display()),
            None => format!("{tool} (introuvable)"),
        })
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    Err(CoreError::Extraction(format!(
        "{} ne sait pas lire les DVD (démuxeur dvdvideo absent). Installez un ffmpeg \
         récent compilé avec libdvdnav, ffmpeg et ffprobe de la même installation ; \
         si vous venez de modifier le PATH, ouvrez un nouveau terminal. \
         `discogre doctor` vérifie l'installation.",
        missing.join(" et ")
    )))
}

/// Flux à copier : vidéo, audio, et une seule variante de chaque sous-titre
/// (ffmpeg expose aussi les variantes letterbox/pan-scan des titres 16:9).
/// Vide (= tout copier) si la sonde de la source échoue.
fn remux_maps(job: &DvdJob, source: &Path, ctx: &Ctx) -> Vec<String> {
    let input = [
        "-f".to_string(),
        "dvdvideo".into(),
        "-title".into(),
        job.title.index.to_string(),
        "-angle".into(),
        "1".into(),
    ];
    let probe = match discogre_encode::probe(source, &input, ctx.cancel) {
        Ok(p) => p,
        Err(e) => {
            ctx.warn(format!(
                "sonde du titre impossible ({e}) : tous les flux seront copiés"
            ));
            return Vec::new();
        }
    };
    subtitle_maps(&probe, &job.title)
}

pub(crate) fn subtitle_maps(probe: &MediaInfo, title: &DvdTitle) -> Vec<String> {
    let wanted: Vec<u32> = title.subtitle_streams.iter().map(|s| s.stream_id).collect();
    let mut maps = vec!["0:v:0".to_string(), "0:a?".to_string()];
    let subs: Vec<_> = probe.of_kind(StreamKind::Subtitle).collect();
    let chosen: Vec<_> = subs
        .iter()
        .filter(|s| s.id.is_some_and(|id| wanted.contains(&id)))
        .collect();
    if chosen.is_empty() && !subs.is_empty() {
        // Identifiants inconnus : on garde tout plutôt que de perdre des sous-titres.
        maps.push("0:s?".into());
    } else {
        maps.extend(chosen.iter().map(|s| format!("0:{}", s.index)));
    }
    maps
}

/// `cover.jpg` dans un dossier propre au film, sinon `<nom>.jpg`.
fn cover_path(file: &Path, output_dir: &Path) -> PathBuf {
    match file.parent() {
        Some(dir) if dir != output_dir => dir.join("cover.jpg"),
        _ => file.with_extension("jpg"),
    }
}

fn check_remux(src: &MediaInfo, title: &DvdTitle, ctx: &Ctx) -> Result<(), CoreError> {
    if src.count(StreamKind::Video) == 0 {
        return Err(CoreError::Extraction(
            "le remux ne contient aucune piste vidéo".into(),
        ));
    }
    // Les durées IFO sont indicatives : simple avertissement.
    if title.duration_secs > 0.0 && src.duration_secs < title.duration_secs * 0.95 {
        ctx.warn(format!(
            "remux plus court que prévu ({:.0} s au lieu de {:.0} s) : disque rayé ou titre leurre ?",
            src.duration_secs, title.duration_secs
        ));
    }
    Ok(())
}

pub(crate) fn verify_output(
    src: &MediaInfo,
    out: &MediaInfo,
    expected_streams: usize,
) -> Result<(), CoreError> {
    let delta = (out.duration_secs - src.duration_secs).abs();
    if delta > DURATION_TOLERANCE_SECS {
        return Err(CoreError::Verification(format!(
            "durée de sortie {:.1} s, source {:.1} s (écart {delta:.1} s)",
            out.duration_secs, src.duration_secs
        )));
    }
    let n = out
        .streams
        .iter()
        .filter(|s| s.kind != StreamKind::Other)
        .count();
    if n != expected_streams {
        return Err(CoreError::Verification(format!(
            "{n} flux en sortie, {expected_streams} attendus"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn media(duration: f64, kinds: &[StreamKind]) -> MediaInfo {
        MediaInfo {
            duration_secs: duration,
            format_name: String::new(),
            chapters: 0,
            streams: kinds
                .iter()
                .enumerate()
                .map(|(i, k)| discogre_encode::StreamInfo {
                    index: i,
                    id: None,
                    kind: *k,
                    codec: String::new(),
                    language: None,
                    title: None,
                    channels: None,
                    width: None,
                    height: None,
                    field_order: None,
                })
                .collect(),
        }
    }

    #[test]
    fn verify_detects_truncation_and_missing_streams() {
        use StreamKind::*;
        let src = media(6000.0, &[Video, Audio, Audio, Subtitle]);
        assert!(
            verify_output(
                &src,
                &media(5999.0, &[Video, Audio, Audio, Subtitle, Other]),
                4
            )
            .is_ok()
        );
        assert!(matches!(
            verify_output(&src, &media(3000.0, &[Video, Audio, Audio, Subtitle]), 4),
            Err(CoreError::Verification(_))
        ));
        assert!(verify_output(&src, &media(6000.0, &[Video, Audio]), 4).is_err());
    }

    #[test]
    fn keeps_one_subtitle_variant() {
        use StreamKind::*;
        let mut probe = media(
            100.0,
            &[Video, Audio, Subtitle, Subtitle, Subtitle, Subtitle],
        );
        for (i, id) in [(2, 0x20), (3, 0x2a), (4, 0x21), (5, 0x2b)] {
            probe.streams[i].id = Some(id);
        }
        let mut t = discogre_dvd::select::tests_support::title();
        t.subtitle_streams = [0x20, 0x21]
            .iter()
            .enumerate()
            .map(|(i, id)| discogre_dvd::SubtitleStream {
                index: i as u32,
                language: None,
                purpose: discogre_dvd::ifo::StreamPurpose::Normal,
                stream_id: *id,
            })
            .collect();
        assert_eq!(subtitle_maps(&probe, &t), ["0:v:0", "0:a?", "0:2", "0:4"]);
        for s in &mut probe.streams {
            s.id = None;
        }
        assert_eq!(subtitle_maps(&probe, &t), ["0:v:0", "0:a?", "0:s?"]);
    }

    #[test]
    fn cover_location() {
        let out = Path::new("/rips");
        assert_eq!(
            cover_path(Path::new("/rips/Alien (1979)/Alien (1979).mkv"), out),
            Path::new("/rips/Alien (1979)/cover.jpg")
        );
        assert_eq!(
            cover_path(Path::new("/rips/Alien.mkv"), out),
            Path::new("/rips/Alien.jpg")
        );
    }

    #[test]
    fn css_error_hint() {
        let e = map_extract_error(EncodeError::Failed(
            "libdvdread: Encrypted DVD support unavailable".into(),
        ));
        assert!(matches!(e, CoreError::MissingDependency(_)));
        let e = map_extract_error(EncodeError::Failed("I/O error".into()));
        assert!(matches!(e, CoreError::Extraction(_)));
    }
}
