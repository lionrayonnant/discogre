//! Livraison des fichiers produits vers le dossier de sortie.

use std::path::{Path, PathBuf};

/// Premier chemin libre : `nom.ext`, puis `nom (2).ext`, `nom (3).ext`…
pub fn unique_path(p: &Path) -> PathBuf {
    if !p.exists() {
        return p.to_path_buf();
    }
    let stem = p
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = p
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    (2..)
        .map(|n| p.with_file_name(format!("{stem} ({n}){ext}")))
        .find(|c| !c.exists())
        .unwrap_or_else(|| p.to_path_buf())
}

/// Code d'erreur d'un `rename` entre deux systèmes de fichiers.
#[cfg(unix)]
const CROSS_DEVICE: i32 = nix::errno::Errno::EXDEV as i32;
/// `ERROR_NOT_SAME_DEVICE` : déplacement d'un lecteur à un autre.
#[cfg(windows)]
const CROSS_DEVICE: i32 = 17;

/// Déplace `src` vers `dest` (ou un nom libre dérivé), en créant les dossiers.
/// Copie puis supprime si les deux chemins sont sur des systèmes de fichiers différents.
pub fn move_unique(src: &Path, dest: &Path) -> std::io::Result<PathBuf> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let target = unique_path(dest);
    match std::fs::rename(src, &target) {
        Ok(()) => Ok(target),
        Err(e) if e.raw_os_error() == Some(CROSS_DEVICE) => {
            let partial = target.with_extension("partial");
            std::fs::copy(src, &partial)?;
            std::fs::rename(&partial, &target)?;
            std::fs::remove_file(src)?;
            Ok(target)
        }
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_without_overwriting() {
        let root = std::env::temp_dir().join(format!("discogre-deliver-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let dest = root.join("out/Film/Film.mkv");
        for i in 0..3 {
            let src = root.join(format!("src{i}"));
            std::fs::write(&src, format!("{i}")).unwrap();
            move_unique(&src, &dest).unwrap();
            assert!(!src.exists());
        }
        assert_eq!(std::fs::read_to_string(&dest).unwrap(), "0");
        assert_eq!(
            std::fs::read_to_string(root.join("out/Film/Film (2).mkv")).unwrap(),
            "1"
        );
        assert_eq!(
            std::fs::read_to_string(root.join("out/Film/Film (3).mkv")).unwrap(),
            "2"
        );
        std::fs::remove_dir_all(root).unwrap();
    }
}
