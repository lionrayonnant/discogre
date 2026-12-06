//! Interrogation du lecteur : ioctls CD-ROM Linux (`linux/cdrom.h`) ou
//! `DeviceIoControl` sous Windows (`\\.\E:`).

pub use imp::*;

/// État du lecteur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DriveStatus {
    NoInfo,
    NoDisc,
    TrayOpen,
    NotReady,
    Ready,
}

impl std::fmt::Display for DriveStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NoInfo => "état inconnu",
            Self::NoDisc => "aucun disque",
            Self::TrayOpen => "tiroir ouvert",
            Self::NotReady => "pas prêt",
            Self::Ready => "prêt",
        })
    }
}

/// Nature des pistes du disque (`CDROM_DISC_STATUS` ou TOC).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscStatus {
    Audio,
    Data,
    Mixed,
    Other,
}

#[cfg(unix)]
mod imp {
    use super::{DiscStatus, DriveStatus};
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

    /// Ouverture non bloquante, nécessaire pour interroger un lecteur vide.
    pub fn open(path: &Path) -> std::io::Result<File> {
        std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(nix::fcntl::OFlag::O_NONBLOCK.bits())
            .open(path)
    }

    pub fn drive_status(f: &File) -> std::io::Result<DriveStatus> {
        // SAFETY: ioctl sans pointeur, descripteur valide le temps de l'appel.
        let r = unsafe { cdrom_drive_status(f.as_raw_fd(), CDSL_CURRENT) }
            .map_err(std::io::Error::from)?;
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

    /// Ouverture bloquante pour la lecture des secteurs.
    pub fn open_for_read(path: &Path) -> std::io::Result<File> {
        File::open(path)
    }

    /// Protection du disque (`DVD_STRUCT_COPYRIGHT`) : `Some(true)` si CSS.
    pub fn css_protected(f: &File) -> Option<bool> {
        let mut s = DvdStruct([0; 2056]);
        s.0[0] = 1; // DVD_STRUCT_COPYRIGHT, couche 0
        // SAFETY: tampon de la taille de `dvd_struct`, valide pendant l'appel.
        unsafe { dvd_read_struct(f.as_raw_fd(), &mut s) }.ok()?;
        // `struct dvd_copyright` : type, layer_num, cpst, rmi.
        Some(s.0[2] != 0)
    }
}

#[cfg(windows)]
mod imp {
    use super::{DiscStatus, DriveStatus};
    use std::fs::File;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use std::path::Path;
    use windows_sys::Win32::Storage::FileSystem::{
        GetDiskFreeSpaceExW, GetDriveTypeW, GetVolumeInformationW,
    };
    use windows_sys::Win32::System::IO::DeviceIoControl;

    const fn ctl_code(device: u32, function: u32, access: u32) -> u32 {
        (device << 16) | (access << 14) | (function << 2)
    }
    const IOCTL_STORAGE_CHECK_VERIFY2: u32 = ctl_code(0x2D, 0x0200, 0);
    const IOCTL_STORAGE_MEDIA_REMOVAL: u32 = ctl_code(0x2D, 0x0201, 1);
    const IOCTL_STORAGE_EJECT_MEDIA: u32 = ctl_code(0x2D, 0x0202, 1);
    const IOCTL_STORAGE_QUERY_PROPERTY: u32 = ctl_code(0x2D, 0x0500, 0);
    const IOCTL_CDROM_READ_TOC: u32 = ctl_code(0x02, 0x0000, 1);
    const DRIVE_CDROM: u32 = 5;
    const FILE_SHARE_READ_WRITE: u32 = 0x1 | 0x2;
    const ERROR_NOT_READY: i32 = 21;
    const ERROR_MEDIA_CHANGED: i32 = 1110;

    /// `E:`, `E:\` ou `\\.\E:` → `E`.
    pub fn drive_letter(path: &Path) -> Option<char> {
        let s = path.to_str()?;
        let s = s
            .strip_prefix(r"\\.\")
            .or_else(|| s.strip_prefix(r"\\?\"))
            .unwrap_or(s)
            .trim_end_matches(['\\', '/']);
        let mut chars = s.chars();
        let letter = chars.next()?.to_ascii_uppercase();
        (letter.is_ascii_alphabetic() && chars.as_str() == ":").then_some(letter)
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    /// Lettre d'un lecteur de type CD-ROM.
    pub fn is_optical_letter(letter: char) -> bool {
        let root = wide(&format!("{letter}:\\"));
        // SAFETY: chaîne UTF-16 terminée par un zéro.
        unsafe { GetDriveTypeW(root.as_ptr()) == DRIVE_CDROM }
    }

    /// `path` désigne un lecteur optique (`E:`).
    pub fn is_drive(path: &Path) -> bool {
        drive_letter(path).is_some_and(is_optical_letter)
    }

    /// Ouvre le volume brut `\\.\E:` (aucun disque n'est requis).
    pub fn open(path: &Path) -> std::io::Result<File> {
        let letter = drive_letter(path).ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("{} n'est pas une lettre de lecteur", path.display()),
            )
        })?;
        std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ_WRITE)
            .open(format!(r"\\.\{letter}:"))
    }

    fn ioctl(f: &File, code: u32, input: &[u8], output: &mut [u8]) -> std::io::Result<usize> {
        let mut returned = 0u32;
        // SAFETY: tampons valides pendant l'appel, tailles exactes ; appel synchrone.
        let ok = unsafe {
            DeviceIoControl(
                f.as_raw_handle(),
                code,
                if input.is_empty() {
                    std::ptr::null()
                } else {
                    input.as_ptr().cast()
                },
                input.len() as u32,
                if output.is_empty() {
                    std::ptr::null_mut()
                } else {
                    output.as_mut_ptr().cast()
                },
                output.len() as u32,
                &mut returned,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(returned as usize)
    }

    pub fn drive_status(f: &File) -> std::io::Result<DriveStatus> {
        // Un changement de disque est signalé une fois : on réessaie.
        for _ in 0..2 {
            match ioctl(f, IOCTL_STORAGE_CHECK_VERIFY2, &[], &mut []) {
                Ok(_) => return Ok(DriveStatus::Ready),
                Err(e) if e.raw_os_error() == Some(ERROR_NOT_READY) => {
                    return Ok(DriveStatus::NoDisc);
                }
                Err(e) if e.raw_os_error() == Some(ERROR_MEDIA_CHANGED) => continue,
                Err(e) => return Err(e),
            }
        }
        Ok(DriveStatus::NoInfo)
    }

    /// Lit la TOC brute (`CDROM_TOC`, adresses MSF).
    pub fn read_toc(f: &File) -> std::io::Result<Vec<u8>> {
        let mut buf = vec![0u8; 4 + 100 * 8];
        let n = ioctl(f, IOCTL_CDROM_READ_TOC, &[], &mut buf)?;
        buf.truncate(n);
        Ok(buf)
    }

    pub fn disc_status(f: &File) -> std::io::Result<DiscStatus> {
        let toc = read_toc(f)?;
        if toc.len() < 4 {
            return Ok(DiscStatus::Other);
        }
        let (first, last) = (toc[2], toc[3]);
        let (mut audio, mut data) = (0, 0);
        for entry in toc[4..].chunks_exact(8) {
            let track = entry[2];
            if track < first || track > last {
                continue;
            }
            // `TRACK_DATA` : Control dans les 4 bits de poids faible, bit 2 = données.
            if entry[1] & 0x04 != 0 {
                data += 1;
            } else {
                audio += 1;
            }
        }
        Ok(match (audio, data) {
            (0, 0) => DiscStatus::Other,
            (_, 0) => DiscStatus::Audio,
            (0, _) => DiscStatus::Data,
            _ => DiscStatus::Mixed,
        })
    }

    pub fn eject(f: &File) -> std::io::Result<()> {
        // Déverrouillage (PREVENT_MEDIA_REMOVAL = FALSE) : peut échouer sans conséquence.
        let _ = ioctl(f, IOCTL_STORAGE_MEDIA_REMOVAL, &[0], &mut []);
        ioctl(f, IOCTL_STORAGE_EJECT_MEDIA, &[], &mut []).map(|_| ())
    }

    /// Le volume brut `\\.\E:` se lit directement (secteurs alignés).
    pub fn open_for_read(path: &Path) -> std::io::Result<File> {
        open(path)
    }

    /// Protection du disque (`DvdCopyrightDescriptor`) : `Some(true)` si CSS.
    pub fn css_protected(f: &File) -> Option<bool> {
        // `CTL_CODE(FILE_DEVICE_DVD, 0x0450, METHOD_BUFFERED, FILE_READ_ACCESS)`.
        const IOCTL_DVD_READ_STRUCTURE: u32 = ctl_code(0x33, 0x0450, 1);
        // DVD_READ_STRUCTURE : BlockByteOffset (8), Format (4) = DvdCopyrightDescriptor,
        // SessionId (4), LayerNumber (1), alignement → 24 octets.
        let mut query = [0u8; 24];
        query[8] = 1;
        // DVD_DESCRIPTOR_HEADER (4) + DVD_COPYRIGHT_DESCRIPTOR (4).
        let mut out = [0u8; 8];
        ioctl(f, IOCTL_DVD_READ_STRUCTURE, &query, &mut out).ok()?;
        Some(out[4] != 0)
    }

    /// Nom de volume du disque (`GetVolumeInformationW`).
    pub fn volume_label(letter: char) -> Option<String> {
        let root = wide(&format!("{letter}:\\"));
        let mut name = [0u16; 261];
        // SAFETY: tampon de nom de taille annoncée ; autres sorties non demandées.
        let ok = unsafe {
            GetVolumeInformationW(
                root.as_ptr(),
                name.as_mut_ptr(),
                name.len() as u32,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
            )
        };
        if ok == 0 {
            return None;
        }
        let len = name.iter().position(|&c| c == 0).unwrap_or(name.len());
        let s = String::from_utf16_lossy(&name[..len]).trim().to_string();
        (!s.is_empty()).then_some(s)
    }

    /// Taille du disque monté (0 pour un CD audio, sans système de fichiers).
    pub fn media_size(letter: char) -> u64 {
        let root = wide(&format!("{letter}:\\"));
        let mut total = 0u64;
        // SAFETY: chaîne terminée par un zéro ; seule la taille totale est demandée.
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                root.as_ptr(),
                std::ptr::null_mut(),
                &mut total,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 { 0 } else { total }
    }

    /// Fabricant et modèle (`IOCTL_STORAGE_QUERY_PROPERTY`, `StorageDeviceProperty`).
    pub fn vendor_model(f: &File) -> Option<(String, String)> {
        // STORAGE_PROPERTY_QUERY : PropertyId = 0, QueryType = PropertyStandardQuery.
        let query = [0u8; 12];
        let mut out = vec![0u8; 1024];
        let n = ioctl(f, IOCTL_STORAGE_QUERY_PROPERTY, &query, &mut out).ok()?;
        out.truncate(n);
        let u32_at = |o: usize| -> Option<usize> {
            Some(u32::from_le_bytes(out.get(o..o + 4)?.try_into().ok()?) as usize)
        };
        let string_at = |o: usize| -> String {
            if o == 0 || o >= out.len() {
                return String::new();
            }
            let end = out[o..]
                .iter()
                .position(|&b| b == 0)
                .map_or(out.len(), |e| o + e);
            String::from_utf8_lossy(&out[o..end]).trim().to_string()
        };
        Some((string_at(u32_at(12)?), string_at(u32_at(16)?)))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn parses_drive_letters() {
            assert_eq!(drive_letter(Path::new("e:")), Some('E'));
            assert_eq!(drive_letter(Path::new(r"E:\")), Some('E'));
            assert_eq!(drive_letter(Path::new(r"\\.\F:")), Some('F'));
            assert_eq!(drive_letter(Path::new(r"E:\VIDEO_TS")), None);
            assert_eq!(drive_letter(Path::new("film.iso")), None);
        }
    }
}
