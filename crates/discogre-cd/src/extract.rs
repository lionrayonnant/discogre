use std::path::{Path, PathBuf};
use crate::CdError;

#[expect(dead_code, reason = "utilisé par extract_track (Phase 1)")]
pub struct CdExtractor {
    device: PathBuf,
    read_offset: i32,
}

impl CdExtractor {
    pub fn new(device: &Path, read_offset: i32) -> Self {
        Self {
            device: device.to_path_buf(),
            read_offset,
        }
    }

    pub fn extract_track(&self, _track_number: u32, _output: &Path) -> Result<PathBuf, CdError> {
        todo!("Phase 1 : extraction via libcdio-paranoia")
    }
}
