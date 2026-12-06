//! Géométrie physique du disque : nombre de secteurs et limite entre couches.

use serde::Serialize;
use std::fs::File;
use std::io::{Seek, SeekFrom};
use std::path::Path;

pub const SECTOR_SIZE: u64 = 2048;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Geometry {
    /// Nombre de secteurs logiques du volume.
    pub total_sectors: u64,
    /// Premier secteur logique de la couche 1 (disque double couche).
    pub layer_break: Option<u64>,
    /// Couche 1 lue du bord vers le centre (OTP) plutôt que du centre vers le bord (PTP).
    pub opposite_track_path: bool,
}

impl Geometry {
    /// Taille d'un périphérique ou d'une image ISO ; `None` pour un dossier.
    pub fn probe(source: &Path) -> Option<Self> {
        let mut f = File::open(source).ok()?;
        if f.metadata().ok()?.is_dir() {
            return None;
        }
        let total_sectors = f.seek(SeekFrom::End(0)).ok()? / SECTOR_SIZE;
        if total_sectors == 0 {
            return None;
        }
        let (layer_break, opposite_track_path) = read_layers(&f)
            .filter(|(lb, _)| *lb > 0 && *lb < total_sectors)
            .map_or((None, false), |(lb, otp)| (Some(lb), otp));
        Some(Self {
            total_sectors,
            layer_break,
            opposite_track_path,
        })
    }
}

/// Structure physique via l'ioctl `DVD_READ_STRUCT` (Linux, lecteur uniquement).
/// Retourne (premier secteur logique de la couche 1, OTP).
#[cfg(target_os = "linux")]
fn read_layers(f: &File) -> Option<(u64, bool)> {
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::FileTypeExt;
    const DVD_READ_STRUCT: libc::c_ulong = 0x5390;
    if !f.metadata().ok()?.file_type().is_block_device() {
        return None;
    }
    // `dvd_struct` (linux/cdrom.h) : 2056 octets ; type DVD_STRUCT_PHYSICAL = 0,
    // couche 0 à l'octet 4 (`struct dvd_layer`, champs u32 en ordre natif).
    let mut buf = [0u8; 2056];
    // SAFETY : tampon de la taille de `dvd_struct`, valide pendant l'appel.
    let r = unsafe { libc::ioctl(f.as_raw_fd(), DVD_READ_STRUCT as _, buf.as_mut_ptr()) };
    if r != 0 {
        return None;
    }
    parse_physical(&buf)
}

#[cfg(not(target_os = "linux"))]
fn read_layers(_: &File) -> Option<(u64, bool)> {
    None
}

/// Décode la couche 0 d'un `dvd_struct` physique.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn parse_physical(buf: &[u8]) -> Option<(u64, bool)> {
    let u32_at = |o: usize| u32::from_ne_bytes(buf[o..o + 4].try_into().unwrap());
    let flags = buf[6];
    let track_path = flags & 0x10 != 0;
    let nlayers = (flags >> 5) & 3; // nombre de couches - 1
    if nlayers == 0 {
        return None;
    }
    let start = u64::from(u32_at(12));
    let end_l0 = u64::from(u32_at(20));
    (end_l0 > start).then(|| (end_l0 - start + 1, track_path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dual_layer_otp() {
        // Relevé sur un DVD-9 Disney (lecteur Pioneer DVR-111D).
        let mut b = [0u8; 2056];
        b[4..24].copy_from_slice(&[
            0x01, 0x02, 0x31, 0x10, 0, 0, 0, 0, 0x00, 0x00, 0x03, 0x00, 0xb0, 0x07, 0xf8, 0x00,
            0xaf, 0xa6, 0x22, 0x00,
        ]);
        if cfg!(target_endian = "little") {
            assert_eq!(parse_physical(&b), Some((2_074_288, true)));
        }
    }

    #[test]
    fn single_layer_has_no_break() {
        let mut b = [0u8; 2056];
        b[6] = 0x01;
        assert_eq!(parse_physical(&b), None);
    }

    #[test]
    fn iso_size() {
        let dir = std::env::temp_dir().join(format!("discogre-geom-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let iso = dir.join("a.iso");
        std::fs::write(&iso, vec![0u8; 2048 * 10]).unwrap();
        let g = Geometry::probe(&iso).unwrap();
        assert_eq!(g.total_sectors, 10);
        assert_eq!(g.layer_break, None);
        assert_eq!(Geometry::probe(&dir), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
