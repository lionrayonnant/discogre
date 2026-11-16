use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub general: GeneralConfig,
    pub device: DeviceConfig,
    pub cd: CdConfig,
    pub dvd: DvdConfig,
    pub bluray: BlurayConfig,
    pub metadata: MetadataConfig,
    pub notifications: NotificationsConfig,
    pub rescue: RescueConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralConfig {
    pub output_dir: PathBuf,
    pub temp_dir: PathBuf,
    pub auto_eject: bool,
    pub auto_rip: bool,
    pub default_profile: String,
    pub threads: u32,
    pub nice_level: u32,
    pub preferred_languages: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DeviceConfig {
    pub path: PathBuf,
    pub detection: DetectionMethod,
    pub poll_interval: u32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum DetectionMethod {
    Udev,
    Polling,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CdConfig {
    pub format: String,
    pub flac_level: u8,
    pub opus_bitrate: u32,
    pub paranoia_mode: String,
    pub read_offset: Option<i32>,
    pub accuraterip: bool,
    pub ctdb: bool,
    pub cue_sheet: bool,
    pub naming: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DvdConfig {
    pub codec: String,
    pub crf: u8,
    pub speed: String,
    pub auto_deinterlace: bool,
    pub deinterlace_method: String,
    pub audio_passthrough: bool,
    pub audio_transcode_codec: String,
    pub audio_transcode_bitrate: u32,
    pub subtitle_mode: String,
    pub ocr_languages: Vec<String>,
    pub container: String,
    pub naming: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BlurayConfig {
    pub codec: String,
    pub crf: u8,
    pub speed: String,
    pub ten_bit: bool,
    pub audio_hd_passthrough: bool,
    pub aacs_keydb_path: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct MetadataConfig {
    pub musicbrainz_enabled: bool,
    pub tmdb_enabled: bool,
    pub tmdb_api_key: String,
    pub tmdb_language: String,
    pub cover_art: bool,
    pub cover_max_size: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct NotificationsConfig {
    pub desktop: bool,
    pub webhook_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct RescueConfig {
    pub auto_rescue: bool,
    pub max_retries: u32,
    pub ddrescue_path: String,
}

impl Config {
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let content = std::fs::read_to_string(path)?;
        let mut config: Self = toml::from_str(&content)?;
        config.expand_paths();
        Ok(config)
    }

    fn expand_paths(&mut self) {
        self.general.output_dir = expand_tilde(&self.general.output_dir);
        self.general.temp_dir = expand_tilde(&self.general.temp_dir);
        self.device.path = expand_tilde(&self.device.path);
        self.bluray.aacs_keydb_path = expand_tilde(&self.bluray.aacs_keydb_path);
    }

    pub fn config_path() -> PathBuf {
        dirs_or_default("discogre", "config.toml")
    }

    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        let content = toml::to_string_pretty(self)?;
        std::fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
        std::fs::write(path, content)?;
        Ok(())
    }
}

fn dirs_or_default(app: &str, file: &str) -> PathBuf {
    if let Some(config_dir) = dirs_config_dir() {
        config_dir.join(app).join(file)
    } else {
        PathBuf::from(format!(".config/{app}/{file}"))
    }
}

fn dirs_config_dir() -> Option<PathBuf> {
    // Spec XDG : une valeur vide ou relative doit être ignorée.
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| home_dir().map(|h| h.join(".config")))
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

/// Remplace un `~` initial par le répertoire personnel de l'utilisateur.
/// Les chemins par défaut (`~/Rips`, …) ne sont jamais développés par le système.
pub fn expand_tilde(path: &Path) -> PathBuf {
    match path.strip_prefix("~") {
        Ok(rest) => match home_dir() {
            Some(home) => home.join(rest),
            None => path.to_path_buf(),
        },
        Err(_) => path.to_path_buf(),
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("erreur de lecture de la configuration : {0}")]
    Parse(#[from] toml::de::Error),
    #[error("erreur de sérialisation : {0}")]
    Serialize(#[from] toml::ser::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

impl Default for Config {
    fn default() -> Self {
        let mut config = Self {
            general: GeneralConfig::default(),
            device: DeviceConfig::default(),
            cd: CdConfig::default(),
            dvd: DvdConfig::default(),
            bluray: BlurayConfig::default(),
            metadata: MetadataConfig::default(),
            notifications: NotificationsConfig::default(),
            rescue: RescueConfig::default(),
        };
        config.expand_paths();
        config
    }
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            output_dir: PathBuf::from("~/Rips"),
            temp_dir: PathBuf::from("/tmp/discogre"),
            auto_eject: true,
            auto_rip: false,
            default_profile: "standard".to_string(),
            threads: 0,
            nice_level: 10,
            preferred_languages: vec!["fr".to_string(), "en".to_string()],
        }
    }
}

impl Default for DeviceConfig {
    fn default() -> Self {
        Self {
            path: PathBuf::from("/dev/sr0"),
            detection: DetectionMethod::Udev,
            poll_interval: 2,
        }
    }
}

impl Default for CdConfig {
    fn default() -> Self {
        Self {
            format: "flac".to_string(),
            flac_level: 8,
            opus_bitrate: 192,
            paranoia_mode: "full".to_string(),
            read_offset: None,
            accuraterip: true,
            ctdb: true,
            cue_sheet: true,
            naming: "{artist}/{album}/{track:02} - {title}".to_string(),
        }
    }
}

impl Default for DvdConfig {
    fn default() -> Self {
        Self {
            codec: "h265".to_string(),
            crf: 20,
            speed: "medium".to_string(),
            auto_deinterlace: true,
            deinterlace_method: "bwdif".to_string(),
            audio_passthrough: true,
            audio_transcode_codec: "aac".to_string(),
            audio_transcode_bitrate: 256,
            subtitle_mode: "passthrough".to_string(),
            ocr_languages: vec!["fra".to_string(), "eng".to_string()],
            container: "mkv".to_string(),
            naming: "{title} ({year})/{title} ({year})".to_string(),
        }
    }
}

impl Default for BlurayConfig {
    fn default() -> Self {
        Self {
            codec: "h265".to_string(),
            crf: 18,
            speed: "slow".to_string(),
            ten_bit: true,
            audio_hd_passthrough: true,
            aacs_keydb_path: PathBuf::from("~/.config/aacs/KEYDB.cfg"),
        }
    }
}

impl Default for MetadataConfig {
    fn default() -> Self {
        Self {
            musicbrainz_enabled: true,
            tmdb_enabled: true,
            tmdb_api_key: String::new(),
            tmdb_language: "fr-FR".to_string(),
            cover_art: true,
            cover_max_size: 1200,
        }
    }
}

impl Default for NotificationsConfig {
    fn default() -> Self {
        Self {
            desktop: true,
            webhook_url: String::new(),
        }
    }
}

impl Default for RescueConfig {
    fn default() -> Self {
        Self {
            auto_rescue: false,
            max_retries: 3,
            ddrescue_path: "ddrescue".to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expand_tilde_only_touches_leading_tilde() {
        let home = home_dir().expect("HOME défini");
        assert_eq!(expand_tilde(Path::new("~/Rips")), home.join("Rips"));
        assert_eq!(expand_tilde(Path::new("/tmp/~x")), PathBuf::from("/tmp/~x"));
        assert_eq!(expand_tilde(Path::new("~user/x")), PathBuf::from("~user/x"));
    }

    #[test]
    fn default_config_roundtrips() {
        let config = Config::default();
        let text = toml::to_string_pretty(&config).unwrap();
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.general.output_dir, config.general.output_dir);
    }
}
