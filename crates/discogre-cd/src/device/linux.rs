//! Lecture de la TOC par ioctl (`linux/cdrom.h`).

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
struct CdromTocentry {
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
