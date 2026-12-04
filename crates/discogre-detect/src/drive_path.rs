//! Forme canonique d'un lecteur Windows : `D:`.

use std::path::{Path, PathBuf};

/// `d:`, `D:\`, `D:/`, `\\.\D:` → `D:` ; `None` si ce n'est pas une lettre
/// de lecteur seule. Pure : compilée et testée sur toutes les plateformes.
pub fn normalize_drive(path: &Path) -> Option<PathBuf> {
    let s = path.to_str()?;
    let s = s.strip_prefix(r"\\.\").unwrap_or(s);
    let s = s.strip_suffix(['\\', '/']).unwrap_or(s);
    let mut chars = s.chars();
    match (chars.next(), chars.next(), chars.next()) {
        (Some(l), Some(':'), None) if l.is_ascii_alphabetic() => {
            Some(PathBuf::from(format!("{}:", l.to_ascii_uppercase())))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_drive_letters() {
        for s in ["d:", "D:", "D:\\", "D:/", "\\\\.\\D:", "\\\\.\\d:"] {
            assert_eq!(
                normalize_drive(Path::new(s)),
                Some(PathBuf::from("D:")),
                "{s}"
            );
        }
    }

    #[test]
    fn rejects_non_drives() {
        for s in ["/dev/sr0", "D:\\film.iso", "DD:", "1:", "", "C:dossier"] {
            assert_eq!(normalize_drive(Path::new(s)), None, "{s}");
        }
    }
}
