//! Vérification des rips : AccurateRip et sommes de contrôle.

pub mod accuraterip;

use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct VerifyResult {
    pub track: u32,
    pub status: VerifyStatus,
    pub ar_confidence: Option<u32>,
    pub crc_v1: u32,
    pub crc_v2: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum VerifyStatus {
    AccurateRipMatch,
    AccurateRipMatchV2,
    AccurateRipMismatch,
    NotInDatabase,
}

impl std::fmt::Display for VerifyStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::AccurateRipMatch => "exact (AccurateRip v1)",
            Self::AccurateRipMatchV2 => "exact (AccurateRip v2)",
            Self::AccurateRipMismatch => "DIFFÉRENT de la base AccurateRip",
            Self::NotInDatabase => "absent de la base AccurateRip",
        })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum VerifyError {
    #[error("AccurateRip : erreur réseau : {0}")]
    Network(String),
    #[error("AccurateRip : réponse invalide : {0}")]
    Parse(String),
}

/// Sommes de contrôle d'une piste, calculées en une seule passe.
#[derive(Debug, Clone)]
pub struct TrackSums {
    crc32: crc32fast::Hasher,
    accuraterip: accuraterip::ArSums,
}

impl TrackSums {
    /// Mêmes paramètres que [`accuraterip::ArSums::new`].
    pub fn new(position: u32, total_tracks: u32, frames: u64) -> Self {
        Self {
            crc32: crc32fast::Hasher::new(),
            accuraterip: accuraterip::ArSums::new(position, total_tracks, frames),
        }
    }

    /// Ajoute des octets PCM (nombre entier de trames).
    pub fn update(&mut self, pcm: &[u8]) {
        self.crc32.update(pcm);
        self.accuraterip.update(pcm);
    }

    /// CRC32 (somme de contrôle classique des journaux de rip).
    pub fn crc32(&self) -> u32 {
        self.crc32.clone().finalize()
    }

    pub fn accuraterip(&self) -> &accuraterip::ArSums {
        &self.accuraterip
    }
}
