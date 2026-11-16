use std::path::{Path, PathBuf};

#[expect(dead_code, reason = "utilisé par run (Phase 4)")]
pub struct RescueSession {
    device: PathBuf,
    output: PathBuf,
    log_file: PathBuf,
}

impl RescueSession {
    pub fn new(device: &Path, output: &Path) -> Self {
        let log_file = output.with_extension("log");
        Self {
            device: device.to_path_buf(),
            output: output.to_path_buf(),
            log_file,
        }
    }

    pub fn run(&self, _progress: &dyn Fn(RescueProgress)) -> Result<PathBuf, RescueError> {
        todo!("Phase 4 : invocation ddrescue en sous-processus")
    }
}

#[derive(Debug, Clone)]
pub struct RescueProgress {
    pub bytes_rescued: u64,
    pub bytes_total: u64,
    pub error_sectors: u64,
    pub pass: u32,
}

#[derive(Debug, thiserror::Error)]
pub enum RescueError {
    #[error("ddrescue introuvable — installez GNU ddrescue")]
    DdrescueNotFound,
    #[error("échec de la récupération : {0}")]
    Failed(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}
