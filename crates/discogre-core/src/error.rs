use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("aucun disque détecté")]
    NoDisc,
    #[error("type de disque non supporté : {0}")]
    UnsupportedDisc(String),
    #[error("dépendance manquante : {0}")]
    MissingDependency(String),
    #[error("échec de l'analyse : {0}")]
    Analysis(String),
    #[error("échec de l'extraction : {0}")]
    Extraction(String),
    #[error("échec de l'encodage : {0}")]
    Encoding(String),
    #[error("échec de la vérification : {0}")]
    Verification(String),
    #[error(
        "espace disque insuffisant dans {path} : {needed} octets requis, {available} disponibles"
    )]
    InsufficientSpace {
        path: PathBuf,
        needed: u64,
        available: u64,
    },
    #[error("opération annulée")]
    Cancelled,
    #[error(transparent)]
    Config(#[from] discogre_config::ConfigError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

impl From<discogre_detect::DetectError> for CoreError {
    fn from(e: discogre_detect::DetectError) -> Self {
        match e {
            discogre_detect::DetectError::NoDisc { .. } => Self::NoDisc,
            discogre_detect::DetectError::Cancelled => Self::Cancelled,
            e => Self::Analysis(e.to_string()),
        }
    }
}

impl From<discogre_process::ProcessError> for CoreError {
    fn from(e: discogre_process::ProcessError) -> Self {
        match e {
            discogre_process::ProcessError::Cancelled => Self::Cancelled,
            discogre_process::ProcessError::NotFound(p) => Self::MissingDependency(p),
            e => Self::Extraction(e.to_string()),
        }
    }
}

impl From<discogre_encode::EncodeError> for CoreError {
    fn from(e: discogre_encode::EncodeError) -> Self {
        use discogre_encode::EncodeError as E;
        match e {
            E::Cancelled => Self::Cancelled,
            E::NotFound(p) => Self::MissingDependency(p),
            e => Self::Encoding(e.to_string()),
        }
    }
}
