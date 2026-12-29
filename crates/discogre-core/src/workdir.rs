use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Dossier temporaire d'un rip (`temp_dir/<job-id>/`), supprimé à la
/// destruction sauf s'il a été conservé avec [`WorkDir::persist`].
#[derive(Debug)]
pub struct WorkDir {
    path: PathBuf,
    keep: bool,
}

impl WorkDir {
    pub fn create(temp_root: &Path) -> std::io::Result<Self> {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let path = temp_root.join(format!("job-{}-{ts}", std::process::id()));
        std::fs::create_dir_all(&path)?;
        Ok(Self { path, keep: false })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn join(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }

    /// Conserve le dossier (échec : pour diagnostic ou reprise).
    pub fn persist(&mut self) {
        self.keep = true;
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        if !self.keep
            && let Err(e) = std::fs::remove_dir_all(&self.path)
        {
            tracing::warn!("suppression de {} impossible : {e}", self.path.display());
        }
    }
}
