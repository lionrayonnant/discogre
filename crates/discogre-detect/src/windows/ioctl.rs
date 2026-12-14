//! Accès Win32 aux lecteurs optiques (`\\.\D:`).

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use windows_sys::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::DeviceIoControl;

// Codes CTL_CODE (vérifiés contre windows-sys 0.61.2).
pub const IOCTL_STORAGE_CHECK_VERIFY2: u32 = 0x002D_0800;
pub const IOCTL_STORAGE_MEDIA_REMOVAL: u32 = 0x002D_4804;
pub const IOCTL_STORAGE_EJECT_MEDIA: u32 = 0x002D_4808;
pub const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
pub const IOCTL_CDROM_READ_TOC: u32 = 0x0002_4000;
pub const IOCTL_CDROM_GET_CONFIGURATION: u32 = 0x0002_4058;
pub const IOCTL_DISK_GET_LENGTH_INFO: u32 = 0x0007_405C;
// CTL_CODE(FILE_DEVICE_DVD, 0x0450, METHOD_BUFFERED, FILE_READ_ACCESS).
pub const IOCTL_DVD_READ_STRUCTURE: u32 = 0x0033_5140;

/// Ouvre `\\.\D:` (`drive` déjà normalisé). `write` : accès lecture+écriture.
pub fn open(drive: &Path, write: bool) -> io::Result<OwnedHandle> {
    let dev: Vec<u16> = format!(r"\\.\{}", drive.display())
        .encode_utf16()
        .chain([0])
        .collect();
    let access = if write {
        GENERIC_READ | GENERIC_WRITE
    } else {
        GENERIC_READ
    };
    // SAFETY : chaîne terminée par NUL ; le handle retourné est confié à OwnedHandle.
    let h = unsafe {
        CreateFileW(
            dev.as_ptr(),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        )
    };
    if h == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY : handle valide fraîchement ouvert, possédé par personne d'autre.
    Ok(unsafe { OwnedHandle::from_raw_handle(h as _) })
}

/// `DeviceIoControl` synchrone ; retourne le nombre d'octets écrits dans `out`.
pub fn ioctl(h: &OwnedHandle, code: u32, input: &[u8], out: &mut [u8]) -> io::Result<usize> {
    let mut returned = 0u32;
    // SAFETY : tampons valides pendant l'appel, tailles exactes, appel synchrone.
    let ok = unsafe {
        DeviceIoControl(
            h.as_raw_handle() as _,
            code,
            if input.is_empty() {
                std::ptr::null()
            } else {
                input.as_ptr().cast()
            },
            input.len() as u32,
            if out.is_empty() {
                std::ptr::null_mut()
            } else {
                out.as_mut_ptr().cast()
            },
            out.len() as u32,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(returned as usize)
}
