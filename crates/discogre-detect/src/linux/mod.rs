//! Lecteurs optiques sous Linux : ioctls `cdrom.h`, udev et sysfs.

mod device;
mod ioctl;
mod udev;

use crate::{DiscType, DriveProbe, DriveStatus};
use std::io;
use std::path::Path;

pub use device::scan;

/// Linux renvoie directement l'état final : aucune nouvelle tentative.
pub const NOT_READY_RETRIES: u32 = 0;

/// Vrai si `path` est un périphérique bloc (`/dev/sr0`, `/dev/cdrom`…).
pub fn is_drive(path: &Path) -> bool {
    use std::os::unix::fs::FileTypeExt;
    std::fs::metadata(path).is_ok_and(|m| m.file_type().is_block_device())
}

pub fn drive_status(path: &Path) -> io::Result<DriveStatus> {
    let f = ioctl::open(path)?;
    ioctl::drive_status(&f)
}

pub fn probe(path: &Path) -> io::Result<DriveProbe> {
    let f = ioctl::open(path)?;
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
    Ok(DriveProbe {
        disc_type,
        label: udev::label(&props),
        size_bytes,
    })
}

pub fn eject(path: &Path) -> io::Result<()> {
    let f = ioctl::open(path)?;
    ioctl::eject(&f)
}

/// `/dev/sr0` → `sr0` (résout les liens comme `/dev/cdrom`).
fn sys_name(path: &Path) -> Option<String> {
    let real = std::fs::canonicalize(path).ok()?;
    real.file_name().map(|n| n.to_string_lossy().into_owned())
}

/// Ouverture bloquante pour la lecture des secteurs (copie en image).
pub fn open_for_read(path: &Path) -> io::Result<std::fs::File> {
    std::fs::File::open(path)
}

pub fn css_protected(path: &Path) -> Option<bool> {
    let f = ioctl::open(path).ok()?;
    ioctl::css_protected(&f)
}
