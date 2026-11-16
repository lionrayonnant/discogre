#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PipelineStage {
    Idle,
    Detect,
    Analyze,
    Decrypt,
    Extract,
    Encode,
    Tag,
    Verify,
    Done,
}

pub struct Pipeline {
    stage: PipelineStage,
}

impl Pipeline {
    pub fn new() -> Self {
        Self { stage: PipelineStage::Idle }
    }

    pub fn stage(&self) -> PipelineStage {
        self.stage
    }
}

impl Default for Pipeline {
    fn default() -> Self {
        Self::new()
    }
}
