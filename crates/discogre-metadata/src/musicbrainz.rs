use crate::{AlbumMetadata, MetadataError};

#[expect(dead_code, reason = "utilisé par lookup_disc_id (Phase 1)")]
pub struct MusicBrainzClient {
    client: reqwest::Client,
}

impl MusicBrainzClient {
    pub fn new() -> Self {
        let client = reqwest::Client::builder()
            .user_agent("discogre/0.1.0 (https://github.com/lionrayonnant/discogre)")
            .build()
            .expect("HTTP client build");
        Self { client }
    }

    pub async fn lookup_disc_id(&self, _disc_id: &str) -> Result<AlbumMetadata, MetadataError> {
        todo!("Phase 1 : requête MusicBrainz API /ws/2/discid/")
    }
}

impl Default for MusicBrainzClient {
    fn default() -> Self {
        Self::new()
    }
}
