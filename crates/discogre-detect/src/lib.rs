mod device;
mod identify;
mod ioctl;
mod udev;

use std::path::{Path, PathBuf};

pub use device::OpticalDrive;
pub use identify::DiscType;
pub use ioctl::DriveStatus;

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
    #[error(
        "accès refusé à {0} — ajoutez votre utilisateur au groupe du lecteur \
         (`ls -l {0}` ; souvent `optical` ou `cdrom`) puis reconnectez-vous"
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
        use std::os::unix::fs::FileTypeExt;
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
        if !ft.is_block_device() {
            return Err(DetectError::Unsupported(path.to_path_buf()));
        }
        Self::detect_drive(path)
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
        let f = ioctl::open(path).map_err(|e| io_err(path, e))?;
        let status = ioctl::drive_status(&f).unwrap_or(DriveStatus::NoInfo);
        if matches!(
            status,
            DriveStatus::NoDisc | DriveStatus::TrayOpen | DriveStatus::NotReady
        ) {
            return Err(DetectError::NoDisc {
                path: path.to_path_buf(),
                status,
            });
        }
        let props = sys_name(path)
            .and_then(|n| std::fs::read_to_string(format!("/sys/class/block/{n}/dev")).ok())
            .and_then(|majmin| {
                std::fs::read_to_string(format!("/run/udev/data/b{}", majmin.trim())).ok()
            })
            .map(|c| udev::parse(&c))
            .unwrap_or_default();

        let disc_type = match udev::classify(&props) {
            Some(t) => t,
            None => match ioctl::disc_status(&f) {
                Ok(ioctl::DiscStatus::Audio) => DiscType::CdAudio,
                Ok(ioctl::DiscStatus::Mixed) => DiscType::CdMixed,
                // Un disque de données peut être un DVD vidéo : discogre-dvd tranchera.
                Ok(ioctl::DiscStatus::Data) => DiscType::DataDisc,
                Ok(ioctl::DiscStatus::Other) | Err(_) => DiscType::Unknown,
            },
        };
        let size_bytes = sys_name(path)
            .and_then(|n| std::fs::read_to_string(format!("/sys/class/block/{n}/size")).ok())
            .and_then(|s| s.trim().parse::<u64>().ok())
            .map(|sectors| sectors * 512)
            .unwrap_or(0);
        Ok(Self {
            disc_type,
            label: udev::label(&props),
            size_bytes,
            device_path: path.to_path_buf(),
            source: SourceKind::Drive,
            status,
        })
    }
}

/// État du lecteur sans exiger de disque (pour `drives` et la TUI).
pub fn drive_status(path: &Path) -> Result<DriveStatus, DetectError> {
    let f = ioctl::open(path).map_err(|e| io_err(path, e))?;
    ioctl::drive_status(&f).map_err(|e| io_err(path, e))
}

/// Demande au lecteur sa vitesse maximale : certains se brident sur les DVD
/// vidéo. Beaucoup ignorent la demande ou la refusent.
pub fn select_max_speed(path: &Path) -> Result<(), DetectError> {
    let f = ioctl::open(path).map_err(|e| io_err(path, e))?;
    ioctl::select_max_speed(&f).map_err(|e| io_err(path, e))
}

/// Éjecte le disque. Sans effet (Ok) pour une image ou un dossier.
pub fn eject(path: &Path) -> Result<(), DetectError> {
    use std::os::unix::fs::FileTypeExt;
    let meta = std::fs::metadata(path).map_err(|e| io_err(path, e))?;
    if !meta.file_type().is_block_device() {
        return Ok(());
    }
    let f = ioctl::open(path).map_err(|e| io_err(path, e))?;
    ioctl::eject(&f).map_err(|e| io_err(path, e))
}

/// `/dev/sr0` → `sr0` (résout les liens comme `/dev/cdrom`).
fn sys_name(path: &Path) -> Option<String> {
    let real = std::fs::canonicalize(path).ok()?;
    real.file_name().map(|n| n.to_string_lossy().into_owned())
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
    fn eject_on_regular_file_is_noop() {
        let f = std::env::temp_dir().join(format!("discogre-eject-{}.iso", std::process::id()));
        std::fs::write(&f, b"x").unwrap();
        eject(&f).unwrap();
        std::fs::remove_file(&f).unwrap();
    }
}
