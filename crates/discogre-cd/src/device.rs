//! Lecture de la TOC : ioctl `linux/cdrom.h` sous Linux,
//! `IOCTL_CDROM_READ_TOC` sous Windows.

pub use imp::read_toc;

#[cfg(unix)]
mod imp {
    use crate::{CdError, Toc};
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::OpenOptionsExt;
    use std::path::Path;

    const CDROMREADTOCHDR: u64 = 0x5305;
    const CDROMREADTOCENTRY: u64 = 0x5306;
    const CDROM_LBA: u8 = 0x01;
    const CDROM_LEADOUT: u8 = 0xAA;
    const CDROM_DATA_TRACK: u8 = 0x04;

    #[repr(C)]
    #[derive(Default)]
    struct CdromTochdr {
        trk0: u8,
        trk1: u8,
    }

    /// `struct cdrom_tocentry` : l'union d'adresse est alignée sur 4 octets.
    #[repr(C)]
    #[derive(Default)]
    pub(super) struct CdromTocentry {
        track: u8,
        /// Champs de bits : adr (4 bits de poids faible), ctrl (4 bits de poids fort).
        adr_ctrl: u8,
        format: u8,
        lba: i32,
        datamode: u8,
    }

    nix::ioctl_read_bad!(read_tochdr, CDROMREADTOCHDR, CdromTochdr);
    nix::ioctl_readwrite_bad!(read_tocentry, CDROMREADTOCENTRY, CdromTocentry);

    fn entry(fd: i32, track: u8) -> Result<CdromTocentry, CdError> {
        let mut e = CdromTocentry {
            track,
            format: CDROM_LBA,
            ..Default::default()
        };
        // SAFETY: structure repr(C) conforme à linux/cdrom.h, valide pendant l'appel.
        unsafe { read_tocentry(fd, &mut e) }
            .map_err(|err| CdError::Open(format!("lecture de la TOC (piste {track}) : {err}")))?;
        Ok(e)
    }

    /// Lit la TOC du disque présent dans `device`.
    pub fn read_toc(device: &Path) -> Result<Toc, CdError> {
        let f = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(nix::fcntl::OFlag::O_NONBLOCK.bits())
            .open(device)
            .map_err(|e| CdError::Open(format!("{} : {e}", device.display())))?;
        let fd = f.as_raw_fd();
        let mut hdr = CdromTochdr::default();
        // SAFETY: structure repr(C) conforme à linux/cdrom.h.
        unsafe { read_tochdr(fd, &mut hdr) }
            .map_err(|e| CdError::Open(format!("en-tête de TOC : {e}")))?;
        if hdr.trk0 == 0 || hdr.trk1 < hdr.trk0 {
            return Err(CdError::NotAudioCd);
        }
        let mut starts = Vec::new();
        let mut data = Vec::new();
        for t in hdr.trk0..=hdr.trk1 {
            let e = entry(fd, t)?;
            starts.push(e.lba.max(0) as u32);
            if (e.adr_ctrl >> 4) & CDROM_DATA_TRACK != 0 {
                data.push(u32::from(t));
            }
        }
        let leadout = entry(fd, CDROM_LEADOUT)?.lba.max(0) as u32;
        let toc = Toc::from_offsets(u32::from(hdr.trk0), &starts, leadout, &data);
        if toc.track_count() == 0 {
            return Err(CdError::NotAudioCd);
        }
        Ok(toc)
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn tocentry_layout_matches_linux() {
            assert_eq!(std::mem::size_of::<super::CdromTocentry>(), 12);
            assert_eq!(std::mem::offset_of!(super::CdromTocentry, lba), 4);
            assert_eq!(std::mem::offset_of!(super::CdromTocentry, datamode), 8);
        }
    }
}

#[cfg(windows)]
mod imp {
    use crate::{CdError, Toc};
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use std::path::Path;
    use windows_sys::Win32::System::IO::DeviceIoControl;

    /// `CTL_CODE(FILE_DEVICE_CD_ROM, 0, METHOD_BUFFERED, FILE_READ_ACCESS)`.
    const IOCTL_CDROM_READ_TOC: u32 = (0x02 << 16) | (1 << 14);
    const LEADOUT: u8 = 0xAA;
    const DATA_TRACK: u8 = 0x04;

    /// `E:` / `E:\` / `\\.\E:` → `\\.\E:`.
    fn volume_path(device: &Path) -> Option<String> {
        let s = device.to_str()?;
        let s = s
            .strip_prefix(r"\\.\")
            .unwrap_or(s)
            .trim_end_matches(['\\', '/']);
        let mut chars = s.chars();
        let letter = chars.next()?.to_ascii_uppercase();
        (letter.is_ascii_alphabetic() && chars.as_str() == ":").then(|| format!(r"\\.\{letter}:"))
    }

    /// Adresse MSF → LBA (les 150 secteurs de pré-gap ne sont pas adressables).
    fn msf_to_lba(addr: &[u8]) -> u32 {
        let (m, s, f) = (u32::from(addr[1]), u32::from(addr[2]), u32::from(addr[3]));
        ((m * 60 + s) * 75 + f).saturating_sub(150)
    }

    /// Lit la TOC du disque présent dans `device` (`E:`).
    pub fn read_toc(device: &Path) -> Result<Toc, CdError> {
        let vol = volume_path(device).ok_or_else(|| {
            CdError::Open(format!(
                "{} n'est pas une lettre de lecteur",
                device.display()
            ))
        })?;
        let f = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0x1 | 0x2)
            .open(&vol)
            .map_err(|e| CdError::Open(format!("{} : {e}", device.display())))?;
        // CDROM_TOC : Length[2], FirstTrack, LastTrack, TrackData[100] (8 octets).
        let mut buf = vec![0u8; 4 + 100 * 8];
        let mut returned = 0u32;
        // SAFETY: tampon de sortie de taille annoncée, appel synchrone.
        let ok = unsafe {
            DeviceIoControl(
                f.as_raw_handle(),
                IOCTL_CDROM_READ_TOC,
                std::ptr::null(),
                0,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &mut returned,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(CdError::Open(format!(
                "lecture de la TOC : {}",
                std::io::Error::last_os_error()
            )));
        }
        parse_toc(&buf[..returned as usize])
    }

    fn parse_toc(buf: &[u8]) -> Result<Toc, CdError> {
        if buf.len() < 4 {
            return Err(CdError::NotAudioCd);
        }
        let (first, last) = (buf[2], buf[3]);
        if first == 0 || last < first {
            return Err(CdError::NotAudioCd);
        }
        let mut starts = Vec::new();
        let mut data = Vec::new();
        let mut leadout = None;
        for e in buf[4..].chunks_exact(8) {
            // TRACK_DATA : Reserved, Control:4 | Adr:4, TrackNumber, Reserved1, Address[4].
            let track = e[2];
            if track == LEADOUT {
                leadout = Some(msf_to_lba(&e[4..8]));
                break;
            }
            if track < first || track > last {
                continue;
            }
            starts.push(msf_to_lba(&e[4..8]));
            if e[1] & DATA_TRACK != 0 {
                data.push(u32::from(track));
            }
        }
        let leadout = leadout.ok_or(CdError::NotAudioCd)?;
        let toc = Toc::from_offsets(u32::from(first), &starts, leadout, &data);
        if toc.track_count() == 0 {
            return Err(CdError::NotAudioCd);
        }
        Ok(toc)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn msf_offsets() {
            assert_eq!(msf_to_lba(&[0, 0, 2, 0]), 0);
            assert_eq!(msf_to_lba(&[0, 1, 0, 0]), 4350);
        }

        #[test]
        fn volume_paths() {
            assert_eq!(volume_path(Path::new("e:")).as_deref(), Some(r"\\.\E:"));
            assert_eq!(volume_path(Path::new("film.iso")), None);
        }
    }
}
