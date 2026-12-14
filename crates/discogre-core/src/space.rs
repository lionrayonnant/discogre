//! Vérification de l'espace disque disponible.

use crate::CoreError;
use std::path::Path;

/// Octets disponibles pour l'utilisateur sur le système de fichiers de `path`
/// (ou de son premier ancêtre existant).
pub fn available_bytes(path: &Path) -> std::io::Result<u64> {
    let mut p = path;
    while !p.exists() {
        let parent = match p.parent() {
            // Chemin relatif épuisé : le dossier courant.
            Some(parent) if parent.as_os_str().is_empty() => Path::new("."),
            Some(parent) => parent,
            // Aucun ancêtre réel (Windows : lecteur absent). Unix : `/` existe.
            None => return Err(std::io::ErrorKind::NotFound.into()),
        };
        // `.` absent (dossier courant supprimé) : pas d'ancêtre réel.
        if parent == p {
            return Err(std::io::ErrorKind::NotFound.into());
        }
        p = parent;
    }
    sys_available(p)
}

#[cfg(unix)]
fn sys_available(p: &Path) -> std::io::Result<u64> {
    let st = nix::sys::statvfs::statvfs(p).map_err(std::io::Error::from)?;
    Ok(st.blocks_available() as u64 * st.fragment_size() as u64)
}

#[cfg(windows)]
fn sys_available(p: &Path) -> std::io::Result<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let wide: Vec<u16> = p.as_os_str().encode_wide().chain([0]).collect();
    let mut avail = 0u64;
    // SAFETY : chaîne terminée par NUL, pointeurs valides ou nuls.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut avail,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(avail)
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

    #[test]
    fn relative_missing_path_uses_current_dir() {
        let p = Path::new("dossier-relatif-inexistant/x");
        assert!(available_bytes(p).unwrap() > 0);
    }

    #[cfg(windows)]
    #[test]
    fn missing_drive_is_not_found() {
        // Q: est presque toujours libre sur un runner.
        let e = available_bytes(std::path::Path::new(r"Q:\Rips\x")).unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::NotFound);
    }
}
