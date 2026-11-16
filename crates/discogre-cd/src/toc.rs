#[derive(Debug, Clone)]
pub struct Toc {
    pub tracks: Vec<Track>,
    pub leadout_offset: u32,
    pub disc_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Track {
    pub number: u32,
    pub start_sector: u32,
    pub end_sector: u32,
    pub pregap_sectors: u32,
    pub is_audio: bool,
}

impl Track {
    pub fn duration_secs(&self) -> f64 {
        self.sector_count() as f64 / 75.0
    }

    pub fn sector_count(&self) -> u32 {
        self.end_sector.saturating_sub(self.start_sector)
    }
}

impl Toc {
    pub fn audio_tracks(&self) -> impl Iterator<Item = &Track> {
        self.tracks.iter().filter(|t| t.is_audio)
    }

    pub fn track_count(&self) -> usize {
        self.audio_tracks().count()
    }

    pub fn total_duration_secs(&self) -> f64 {
        self.audio_tracks().map(|t| t.duration_secs()).sum()
    }
}
