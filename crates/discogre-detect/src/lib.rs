mod drive_path;
mod identify;
mod image;
mod status;
#[cfg(any(windows, test))]
mod win_decode;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as sys;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as sys;
#[cfg(not(any(target_os = "linux", windows)))]
compile_error!("discogre ne prend en charge que Linux et Windows");

use std::path::{Path, PathBuf};

pub use drive_path::normalize_drive;
pub use identify::DiscType;
pub use status::DriveStatus;

#[derive(Debug, Clone, serde::Serialize)]
pub struct OpticalDrive {
    pub path: PathBuf,
    pub vendor: String,
    pub model: String,
}

impl OpticalDrive {
    pub fn scan() -> Vec<Self> {
        let mut v = sys::scan();
        v.sort_by(|a, b| a.path.cmp(&b.path));
        v
    }
}

/// Ce que l'on sait d'un lecteur contenant un disque.
pub(crate) struct DriveProbe {
    pub disc_type: DiscType,
    pub label: Option<String>,
    pub size_bytes: u64,
}
pub use image::{ImageCopy, copy_to_image, volume_bytes};

/// Disque protégé par CSS ? `None` si le lecteur ne le dit pas.
pub fn css_protected(path: &Path) -> Option<bool> {
    sys::css_protected(path)
}

/// Source à ripper : lecteur physique, image ISO ou dossier VIDEO_TS.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    Drive,
    Image,
    Directory,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct DiscInfo {
    pub disc_type: DiscType,
    pub label: Option<String>,
    pub size_bytes: u64,
    pub device_path: PathBuf,
    pub source: SourceKind,
    pub status: DriveStatus,
}

#[derive(Debug, thiserror::Error)]
pub enum DetectError {
    #[error("{0} introuvable")]
    NotFound(PathBuf),
    #[cfg_attr(
        unix,
        error(
            "accès refusé à {0} — ajoutez votre utilisateur au groupe du lecteur \
             (`ls -l {0}` ; souvent `optical` ou `cdrom`) puis reconnectez-vous"
        )
    )]
    #[cfg_attr(
        windows,
        error("accès refusé à {0} — le lecteur est peut-être utilisé par une autre application")
    )]
    Permission(PathBuf),
    #[error("aucun disque dans {path} ({status})")]
    NoDisc { path: PathBuf, status: DriveStatus },
    #[error("{0} n'est ni un lecteur optique, ni une image ISO, ni un dossier VIDEO_TS")]
    Unsupported(PathBuf),
    #[error("erreur d'accès à {path} : {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("opération annulée")]
    Cancelled,
}

fn io_err(path: &Path, e: std::io::Error) -> DetectError {
    match e.kind() {
        std::io::ErrorKind::NotFound => DetectError::NotFound(path.to_path_buf()),
        std::io::ErrorKind::PermissionDenied => DetectError::Permission(path.to_path_buf()),
        _ => DetectError::Io {
            path: path.to_path_buf(),
            source: e,
        },
    }
}

impl DiscInfo {
    /// Détecte le disque présent dans `path` (périphérique, ISO ou dossier).
    ///
    /// Pour un DVD, le type `DvdVideo` est provisoire : la présence de
    /// `VIDEO_TS` est confirmée par `discogre-dvd`.
    pub fn detect(path: &Path) -> Result<Self, DetectError> {
        if sys::is_drive(path) {
            return Self::detect_drive(path);
        }
        let meta = std::fs::metadata(path).map_err(|e| io_err(path, e))?;
        let ft = meta.file_type();
        if ft.is_dir() {
            let has_video_ts = path.join("VIDEO_TS").is_dir()
                || path
                    .file_name()
                    .is_some_and(|n| n.eq_ignore_ascii_case("VIDEO_TS"));
            if !has_video_ts {
                return Err(DetectError::Unsupported(path.to_path_buf()));
            }
            return Ok(Self::file_source(
                path,
                SourceKind::Directory,
                dir_size(path),
            ));
        }
        if ft.is_file() {
            return Ok(Self::file_source(path, SourceKind::Image, meta.len()));
        }
        Err(DetectError::Unsupported(path.to_path_buf()))
    }

    fn file_source(path: &Path, source: SourceKind, size: u64) -> Self {
        let label = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .filter(|s| !s.eq_ignore_ascii_case("VIDEO_TS"));
        Self {
            disc_type: DiscType::DvdVideo,
            label,
            size_bytes: size,
            device_path: path.to_path_buf(),
            source,
            status: DriveStatus::Ready,
        }
    }

    fn detect_drive(path: &Path) -> Result<Self, DetectError> {
        let device = normalize_drive(path).unwrap_or_else(|| path.to_path_buf());
        let mut status = status_or_noinfo(&device)?;
        // Lecteur en montée en vitesse : on réessaie (Windows seulement).
        let mut retries = sys::NOT_READY_RETRIES;
        while status == DriveStatus::NotReady && retries > 0 {
            retries -= 1;
            std::thread::sleep(std::time::Duration::from_secs(1));
            status = status_or_noinfo(&device)?;
        }
        if matches!(
            status,
            DriveStatus::NoDisc | DriveStatus::TrayOpen | DriveStatus::NotReady
        ) {
            return Err(DetectError::NoDisc {
                path: device,
                status,
            });
        }
        let p = sys::probe(&device).map_err(|e| io_err(&device, e))?;
        Ok(Self {
            disc_type: p.disc_type,
            label: p.label,
            size_bytes: p.size_bytes,
            device_path: device,
            source: SourceKind::Drive,
            status,
        })
    }
}

/// État du lecteur ; un échec autre que « introuvable » ou « accès refusé »
/// donne `NoInfo` (lecteurs ne gérant pas la requête), comme avant.
fn status_or_noinfo(path: &Path) -> Result<DriveStatus, DetectError> {
    match sys::drive_status(path) {
        Ok(s) => Ok(s),
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied
            ) =>
        {
            Err(io_err(path, e))
        }
        Err(_) => Ok(DriveStatus::NoInfo),
    }
}

/// État du lecteur sans exiger de disque (pour `drives` et la TUI).
pub fn drive_status(path: &Path) -> Result<DriveStatus, DetectError> {
    sys::drive_status(path).map_err(|e| io_err(path, e))
}

/// Éjecte le disque. Sans effet (Ok) pour une image ou un dossier.
pub fn eject(path: &Path) -> Result<(), DetectError> {
    if sys::is_drive(path) {
        return sys::eject(path).map_err(|e| io_err(path, e));
    }
    std::fs::metadata(path).map_err(|e| io_err(path, e))?;
    Ok(())
}

fn dir_size(path: &Path) -> u64 {
    let root = if path.join("VIDEO_TS").is_dir() {
        path.join("VIDEO_TS")
    } else {
        path.to_path_buf()
    };
    std::fs::read_dir(root)
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| e.metadata().ok())
                .filter(|m| m.is_file())
                .map(|m| m.len())
                .sum()
        })
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_ts_directory_is_dvd_source() {
        let tmp = std::env::temp_dir().join(format!("discogre-detect-{}", std::process::id()));
        std::fs::create_dir_all(tmp.join("MON_FILM/VIDEO_TS")).unwrap();
        std::fs::write(tmp.join("MON_FILM/VIDEO_TS/VIDEO_TS.IFO"), [0u8; 10]).unwrap();
        let info = DiscInfo::detect(&tmp.join("MON_FILM")).unwrap();
        assert_eq!(info.disc_type, DiscType::DvdVideo);
        assert_eq!(info.source, SourceKind::Directory);
        assert_eq!(info.label.as_deref(), Some("MON_FILM"));
        assert_eq!(info.size_bytes, 10);
        assert!(matches!(
            DiscInfo::detect(&tmp),
            Err(DetectError::Unsupported(_))
        ));
        std::fs::remove_dir_all(&tmp).unwrap();
    }

    #[test]
    fn missing_path_is_not_found() {
        assert!(matches!(
            DiscInfo::detect(Path::new("/dev/discogre-nope")),
            Err(DetectError::NotFound(_))
        ));
    }

    #[test]
    fn eject_missing_path_is_not_found() {
        assert!(matches!(
            eject(Path::new("/discogre/nope")),
            Err(DetectError::NotFound(_))
        ));
    }

    #[test]
    fn eject_on_regular_file_is_noop() {
        let f = std::env::temp_dir().join(format!("discogre-eject-{}.iso", std::process::id()));
        std::fs::write(&f, b"x").unwrap();
        eject(&f).unwrap();
        std::fs::remove_file(&f).unwrap();
    }
}
