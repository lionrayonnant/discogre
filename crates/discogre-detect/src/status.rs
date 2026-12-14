//! État d'un lecteur optique, commun aux plateformes.

/// État du lecteur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DriveStatus {
    NoInfo,
    NoDisc,
    TrayOpen,
    NotReady,
    Ready,
}

impl std::fmt::Display for DriveStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NoInfo => "état inconnu",
            Self::NoDisc => "aucun disque",
            Self::TrayOpen => "tiroir ouvert",
            Self::NotReady => "pas prêt",
            Self::Ready => "prêt",
        })
    }
}
