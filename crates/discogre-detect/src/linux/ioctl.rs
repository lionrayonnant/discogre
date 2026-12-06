//! ioctls CD-ROM Linux (`linux/cdrom.h`).

use crate::DriveStatus;
use std::fs::File;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

const CDROMEJECT: u64 = 0x5309;
const CDROM_DRIVE_STATUS: u64 = 0x5326;
const CDROM_DISC_STATUS: u64 = 0x5327;
const CDROM_LOCKDOOR: u64 = 0x5329;
const CDSL_CURRENT: i32 = i32::MAX;

nix::ioctl_none_bad!(cdrom_eject, CDROMEJECT);
nix::ioctl_write_int_bad!(cdrom_drive_status, CDROM_DRIVE_STATUS);
nix::ioctl_none_bad!(cdrom_disc_status, CDROM_DISC_STATUS);
nix::ioctl_write_int_bad!(cdrom_lockdoor, CDROM_LOCKDOOR);

/// Résultat de `CDROM_DISC_STATUS`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscStatus {
    Audio,
    Data,
    Mixed,
    Other,
}

/// Ouverture non bloquante, nécessaire pour interroger un lecteur vide.
pub fn open(path: &Path) -> std::io::Result<File> {
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(nix::fcntl::OFlag::O_NONBLOCK.bits())
        .open(path)
}

pub fn drive_status(f: &File) -> std::io::Result<DriveStatus> {
    // SAFETY: ioctl sans pointeur, descripteur valide le temps de l'appel.
    let r =
        unsafe { cdrom_drive_status(f.as_raw_fd(), CDSL_CURRENT) }.map_err(std::io::Error::from)?;
    Ok(match r {
        1 => DriveStatus::NoDisc,
        2 => DriveStatus::TrayOpen,
        3 => DriveStatus::NotReady,
        4 => DriveStatus::Ready,
        _ => DriveStatus::NoInfo,
    })
}

pub fn disc_status(f: &File) -> std::io::Result<DiscStatus> {
    // SAFETY: ioctl sans argument.
    let r = unsafe { cdrom_disc_status(f.as_raw_fd()) }.map_err(std::io::Error::from)?;
    Ok(match r {
        100 => DiscStatus::Audio,
        101..=104 => DiscStatus::Data,
        105 => DiscStatus::Mixed,
        _ => DiscStatus::Other,
    })
}

pub fn eject(f: &File) -> std::io::Result<()> {
    // SAFETY: ioctls sans pointeur. Le déverrouillage peut échouer sans
    // conséquence (lecteur non verrouillé, droits insuffisants).
    unsafe {
        let _ = cdrom_lockdoor(f.as_raw_fd(), 0);
        cdrom_eject(f.as_raw_fd()).map_err(std::io::Error::from)?;
    }
    Ok(())
}

/// `struct dvd_struct` (linux/cdrom.h) : 2056 octets.
#[repr(C)]
pub struct DvdStruct([u8; 2056]);
nix::ioctl_readwrite_bad!(dvd_read_struct, 0x5390, DvdStruct);

/// Protection du disque (`DVD_STRUCT_COPYRIGHT`) : `Some(true)` si CSS.
pub fn css_protected(f: &File) -> Option<bool> {
    let mut s = DvdStruct([0; 2056]);
    s.0[0] = 1; // DVD_STRUCT_COPYRIGHT, couche 0
    // SAFETY: tampon de la taille de `dvd_struct`, valide pendant l'appel.
    unsafe { dvd_read_struct(f.as_raw_fd(), &mut s) }.ok()?;
    // `struct dvd_copyright` : type, layer_num, cpst, rmi.
    Some(s.0[2] != 0)
}
