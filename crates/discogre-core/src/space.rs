//! Vérification de l'espace disque disponible.

use crate::CoreError;
use std::path::Path;

/// Octets disponibles pour l'utilisateur sur le système de fichiers de `path`
/// (ou de son premier ancêtre existant).
pub fn available_bytes(path: &Path) -> std::io::Result<u64> {
    let mut p = path;
    while !p.exists() {
        p = p.parent().unwrap_or(Path::new("/"));
    }
    free_bytes(p)
}

#[cfg(unix)]
fn free_bytes(p: &Path) -> std::io::Result<u64> {
    let st = nix::sys::statvfs::statvfs(p).map_err(std::io::Error::from)?;
    Ok(st.blocks_available() as u64 * st.fragment_size() as u64)
}

#[cfg(windows)]
fn free_bytes(p: &Path) -> std::io::Result<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let wide: Vec<u16> = p.as_os_str().encode_wide().chain([0]).collect();
    let mut available = 0u64;
    // SAFETY: chaîne UTF-16 terminée par un zéro ; seuls les octets disponibles
    // pour l'appelant sont demandés.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut available,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(available)
}

pub fn ensure_space(path: &Path, needed: u64) -> Result<(), CoreError> {
    let available = available_bytes(path)?;
    if available < needed {
        return Err(CoreError::InsufficientSpace {
            path: path.to_path_buf(),
            needed,
            available,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn available_space_on_missing_subdir() {
        let p = std::env::temp_dir().join("discogre-inexistant/a/b");
        assert!(available_bytes(&p).unwrap() > 0);
        assert!(ensure_space(&p, 1).is_ok());
        assert!(matches!(
            ensure_space(&p, u64::MAX),
            Err(CoreError::InsufficientSpace { .. })
        ));
    }
}
