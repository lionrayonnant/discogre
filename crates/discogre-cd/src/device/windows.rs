//! Lecture de la TOC par `IOCTL_CDROM_READ_TOC`.
//!
//! Le motif `CreateFileW` + `DeviceIoControl` est dupliqué volontairement depuis
//! `discogre-detect` (quelques lignes) pour éviter une dépendance entre crates.

use super::win_toc;
use crate::{CdError, Toc};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{GENERIC_READ, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::DeviceIoControl;

const IOCTL_CDROM_READ_TOC: u32 = 0x0002_4000;

/// `d:\`, `\\.\D:` → `D:` (même règle que `discogre_detect::normalize_drive`).
fn drive_letter(device: &Path) -> PathBuf {
    let s = device.to_string_lossy();
    let s = s.trim_start_matches(r"\\.\").trim_end_matches(['\\', '/']);
    PathBuf::from(s.to_ascii_uppercase())
}

/// Lit la TOC du disque présent dans `device` (`D:`).
pub fn read_toc(device: &Path) -> Result<Toc, CdError> {
    let err = |e: std::io::Error| CdError::Open(format!("{} : {e}", device.display()));
    let dev: Vec<u16> = format!(r"\\.\{}", drive_letter(device).display())
        .encode_utf16()
        .chain([0])
        .collect();
    // SAFETY : chaîne terminée par NUL, pointeurs nuls autorisés par l'API.
    let h = unsafe {
        CreateFileW(
            dev.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        )
    };
    if h == INVALID_HANDLE_VALUE {
        return Err(err(std::io::Error::last_os_error()));
    }
    // SAFETY : handle valide, désormais possédé par `h`.
    let h = unsafe { OwnedHandle::from_raw_handle(h as _) };
    let mut buf = [0u8; 804]; // sizeof(CDROM_TOC)
    let mut n = 0u32;
    // SAFETY : tampon de la taille annoncée, appel synchrone.
    let ok = unsafe {
        DeviceIoControl(
            h.as_raw_handle() as _,
            IOCTL_CDROM_READ_TOC,
            std::ptr::null(),
            0,
            buf.as_mut_ptr().cast(),
            buf.len() as u32,
            &mut n,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(err(std::io::Error::last_os_error()));
    }
    win_toc::parse(&buf[..(n as usize).min(buf.len())])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drive_letter_is_normalized() {
        for s in ["d:", r"D:\", r"\\.\D:", "D:/"] {
            assert_eq!(drive_letter(Path::new(s)), PathBuf::from("D:"));
        }
    }
}
