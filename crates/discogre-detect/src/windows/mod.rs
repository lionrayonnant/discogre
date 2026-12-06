//! Lecteurs optiques sous Windows : `\\.\D:` et `DeviceIoControl`.

mod ioctl;

use crate::win_decode::{classify_profile, classify_toc, descriptor_strings, toc_counts};
use crate::{DiscType, DriveProbe, DriveStatus, OpticalDrive, normalize_drive};
use ioctl::*;
use std::io;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Storage::FileSystem::{
    GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
};

/// Un lecteur qui monte en vitesse répond « pas prêt » quelques secondes.
pub const NOT_READY_RETRIES: u32 = 10;
const DRIVE_CDROM: u32 = 5;
const ERROR_NOT_READY: i32 = 21;
const ERROR_MEDIA_CHANGED: i32 = 1110;

fn wide_root(drive: &Path) -> Vec<u16> {
    format!(r"{}\", drive.display())
        .encode_utf16()
        .chain([0])
        .collect()
}

fn drive_of(path: &Path) -> io::Result<PathBuf> {
    normalize_drive(path).ok_or_else(|| io::ErrorKind::NotFound.into())
}

pub fn is_drive(path: &Path) -> bool {
    normalize_drive(path).is_some_and(|d| {
        // SAFETY : chaîne terminée par NUL.
        unsafe { GetDriveTypeW(wide_root(&d).as_ptr()) == DRIVE_CDROM }
    })
}

pub fn scan() -> Vec<OpticalDrive> {
    // SAFETY : aucun argument.
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .map(|i| PathBuf::from(format!("{}:", (b'A' + i) as char)))
        .filter(|d| is_drive(d))
        .map(|path| {
            let (vendor, model) = open(&path, false)
                .and_then(|h| {
                    // STORAGE_PROPERTY_QUERY : StorageDeviceProperty (0), PropertyStandardQuery (0).
                    let query = [0u8; 12];
                    let mut out = vec![0u8; 1024];
                    let n = ioctl(&h, IOCTL_STORAGE_QUERY_PROPERTY, &query, &mut out)?;
                    Ok(descriptor_strings(&out[..n]))
                })
                .unwrap_or_default();
            OpticalDrive {
                path,
                vendor,
                model,
            }
        })
        .collect()
}

pub fn drive_status(path: &Path) -> io::Result<DriveStatus> {
    let not_ready = |e: &io::Error| e.raw_os_error() == Some(ERROR_NOT_READY);
    let h = match open(&drive_of(path)?, false) {
        Ok(h) => h,
        Err(e) if not_ready(&e) => return Ok(DriveStatus::NotReady),
        Err(e) => return Err(e),
    };
    match ioctl(&h, IOCTL_STORAGE_CHECK_VERIFY2, &[], &mut []) {
        Ok(_) => Ok(DriveStatus::Ready),
        Err(e) if e.raw_os_error() == Some(ERROR_MEDIA_CHANGED) => Ok(DriveStatus::Ready),
        // Lecteur vide ou disque en montée en vitesse : indiscernables ici.
        Err(e) if not_ready(&e) => Ok(DriveStatus::NotReady),
        Err(_) => Ok(DriveStatus::NoInfo),
    }
}

pub fn probe(path: &Path) -> io::Result<DriveProbe> {
    let drive = drive_of(path)?;
    let h = open(&drive, false)?;
    // GET_CONFIGURATION_IOCTL_INPUT : Feature u32 = 0, RequestType u32 = 1 (CURRENT),
    // Reserved [PVOID; 2] → 24 octets en 64 bits.
    let mut input = [0u8; 8 + 2 * std::mem::size_of::<usize>()];
    input[4] = 1;
    let mut hdr = [0u8; 8];
    let profile = ioctl(&h, IOCTL_CDROM_GET_CONFIGURATION, &input, &mut hdr)
        .ok()
        .map(|_| u16::from_be_bytes([hdr[6], hdr[7]]));
    let disc_type = match profile.and_then(classify_profile) {
        Some(t) => t,
        None => {
            let mut toc = [0u8; 804]; // sizeof(CDROM_TOC)
            match ioctl(&h, IOCTL_CDROM_READ_TOC, &[], &mut toc)
                .ok()
                .and_then(|n| toc_counts(&toc[..n]))
            {
                Some((a, d)) => classify_toc(a, d),
                None => DiscType::Unknown,
            }
        }
    };
    let mut len = [0u8; 8];
    let size_bytes = ioctl(&h, IOCTL_DISK_GET_LENGTH_INFO, &[], &mut len)
        .map(|_| u64::from_le_bytes(len))
        .unwrap_or(0);
    Ok(DriveProbe {
        disc_type,
        label: volume_label(&drive),
        size_bytes,
    })
}

fn volume_label(drive: &Path) -> Option<String> {
    let mut name = [0u16; 261];
    // SAFETY : tampon de taille annoncée, pointeurs optionnels nuls.
    let ok = unsafe {
        GetVolumeInformationW(
            wide_root(drive).as_ptr(),
            name.as_mut_ptr(),
            name.len() as u32,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
        )
    };
    let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
    (ok != 0 && end > 0).then(|| String::from_utf16_lossy(&name[..end]))
}

pub fn eject(path: &Path) -> io::Result<()> {
    let drive = drive_of(path)?;
    // Certains pilotes exigent l'accès en écriture pour éjecter.
    let h = open(&drive, true).or_else(|_| open(&drive, false))?;
    // PREVENT_MEDIA_REMOVAL { PreventMediaRemoval: FALSE } ; échec sans conséquence.
    let _ = ioctl(&h, IOCTL_STORAGE_MEDIA_REMOVAL, &[0u8], &mut []);
    ioctl(&h, IOCTL_STORAGE_EJECT_MEDIA, &[], &mut []).map(|_| ())
}

/// Volume brut `\\.\D:` en lecture (secteurs alignés), pour la copie en image.
pub fn open_for_read(path: &Path) -> io::Result<std::fs::File> {
    open(&drive_of(path)?, false).map(std::fs::File::from)
}

/// Protection du disque (`DvdCopyrightDescriptor`) : `Some(true)` si CSS.
pub fn css_protected(path: &Path) -> Option<bool> {
    let h = open(&drive_of(path).ok()?, false).ok()?;
    // DVD_READ_STRUCTURE : BlockByteOffset (8), Format (4) = DvdCopyrightDescriptor,
    // SessionId (4), LayerNumber (1), alignement → 24 octets.
    let mut query = [0u8; 24];
    query[8] = 1;
    // DVD_DESCRIPTOR_HEADER (4) + DVD_COPYRIGHT_DESCRIPTOR (4).
    let mut out = [0u8; 8];
    ioctl(&h, IOCTL_DVD_READ_STRUCTURE, &query, &mut out).ok()?;
    Some(out[4] != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_without_drive_does_not_panic() {
        let _ = scan();
    }

    #[test]
    fn absent_drive_letter_is_error_not_panic() {
        // Q: est presque toujours libre sur un runner CI.
        assert!(!is_drive(Path::new("Q:")));
        assert!(drive_status(Path::new("Q:")).is_err());
    }
}
