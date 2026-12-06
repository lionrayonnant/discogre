mod profile;
mod types;

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub use profile::{BUILTIN_PROFILES, Profile};
pub use types::*;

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
    /// Profils utilisateur, qui s'ajoutent aux profils intégrés ou les remplacent.
    pub profiles: BTreeMap<String, Profile>,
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
    /// Encodages vidéo simultanés dans la TUI (0 = sans limite).
    pub parallel_encodes: u32,
    pub nice_level: u32,
    pub preferred_languages: Vec<String>,
    /// Affiche l'ogre animé dans la TUI (terminal en couleurs 24 bits).
    pub mascot: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DeviceConfig {
    pub path: PathBuf,
    pub detection: DetectionMethod,
    pub poll_interval: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CdConfig {
    pub format: CdFormat,
    pub flac_level: u8,
    pub opus_bitrate: u32,
    pub paranoia_mode: ParanoiaMode,
    pub read_offset: Option<i32>,
    pub accuraterip: bool,
    pub ctdb: bool,
    pub cue_sheet: bool,
    pub naming: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DvdConfig {
    pub codec: VideoCodec,
    /// CRF en logiciel ; en VAAPI, QP (H.264/H.265) ou ×4 en qindex (AV1).
    pub crf: u8,
    pub encoder: EncoderBackend,
    /// Périphérique DRM utilisé par VAAPI.
    pub vaapi_device: PathBuf,
    pub speed: Speed,
    pub ten_bit: bool,
    pub auto_deinterlace: bool,
    pub deinterlace_method: DeinterlaceMethod,
    pub audio_passthrough: bool,
    pub audio_transcode_codec: AudioCodec,
    pub audio_transcode_bitrate: u32,
    pub subtitle_mode: SubtitleMode,
    pub ocr_languages: Vec<String>,
    pub container: Container,
    pub naming: String,
    /// Copie d'abord le disque en image ISO (lecture par blocs de 1 Mo), puis
    /// extrait le titre de l'image. Sous Windows, la lecture directe du lecteur
    /// se fait secteur par secteur (2 Ko) et plafonne vers 1x ; activé par
    /// défaut sous Windows. Ignoré pour un disque chiffré (CSS).
    pub copy_to_image: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BlurayConfig {
    pub codec: VideoCodec,
    pub crf: u8,
    pub speed: Speed,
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
    /// Charge, développe les chemins et valide la configuration.
    /// Un fichier absent donne la configuration par défaut.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let content = std::fs::read_to_string(path)?;
        let mut config: Self = toml::from_str(&content)?;
        config.expand_paths();
        config.validate()?;
        Ok(config)
    }

    fn expand_paths(&mut self) {
        self.general.output_dir = expand_tilde(&self.general.output_dir);
        self.general.temp_dir = expand_tilde(&self.general.temp_dir);
        self.device.path = expand_tilde(&self.device.path);
        self.bluray.aacs_keydb_path = expand_tilde(&self.bluray.aacs_keydb_path);
    }

    /// Vérifie les plages de valeurs numériques et le profil par défaut.
    pub fn validate(&self) -> Result<(), ConfigError> {
        fn check(ok: bool, msg: String) -> Result<(), ConfigError> {
            if ok {
                Ok(())
            } else {
                Err(ConfigError::Invalid(msg))
            }
        }
        check(
            self.dvd.crf <= 51,
            format!("dvd.crf = {} (attendu 0–51)", self.dvd.crf),
        )?;
        check(
            self.bluray.crf <= 51,
            format!("bluray.crf = {} (attendu 0–51)", self.bluray.crf),
        )?;
        check(
            self.cd.flac_level <= 8,
            format!("cd.flac_level = {} (attendu 0–8)", self.cd.flac_level),
        )?;
        check(
            self.cd.opus_bitrate > 0,
            "cd.opus_bitrate doit être > 0".into(),
        )?;
        check(
            self.dvd.audio_transcode_bitrate > 0,
            "dvd.audio_transcode_bitrate doit être > 0".into(),
        )?;
        check(
            self.metadata.cover_max_size > 0,
            "metadata.cover_max_size doit être > 0".into(),
        )?;
        check(
            !(cfg!(windows) && self.dvd.encoder == EncoderBackend::Vaapi),
            "dvd.encoder = \"vaapi\" : encodage matériel non pris en charge sous Windows".into(),
        )?;
        check(
            !(cfg!(windows) && self.rescue.auto_rescue),
            "rescue.auto_rescue : non pris en charge sous Windows".into(),
        )?;
        for (name, p) in &self.profiles {
            if let Some(crf) = p.crf {
                check(
                    crf <= 51,
                    format!("profiles.{name}.crf = {crf} (attendu 0–51)"),
                )?;
            }
        }
        self.profile(&self.general.default_profile).map(|_| ())
    }

    /// Options présentes dans la config mais sans effet en V1.
    pub fn v1_ignored_options(&self) -> Vec<&'static str> {
        let mut v = Vec::new();
        if self.cd.ctdb {
            v.push("cd.ctdb (CTDB non supporté en V1)");
        }
        if self.general.auto_rip {
            v.push("general.auto_rip (utilisez « discogre watch » à la place)");
        }
        if self.dvd.subtitle_mode == SubtitleMode::Ocr {
            v.push("dvd.subtitle_mode = \"ocr\" (traité comme \"passthrough\" en V1)");
        }
        v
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
    if cfg!(windows) {
        // Sous Windows, XDG_CONFIG_HOME est ignoré.
        return env_dir("APPDATA");
    }
    // Spec XDG : une valeur vide ou relative doit être ignorée.
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| home_dir().map(|h| h.join(".config")))
}

fn env_dir(var: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
}

fn home_dir() -> Option<PathBuf> {
    env_dir(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
}

/// `%<var>%\<rel>` sous Windows si la variable existe, sinon `fallback`.
fn windows_dir_or(var: &str, rel: &[&str], fallback: &str) -> PathBuf {
    if cfg!(windows) {
        if let Some(base) = env_dir(var) {
            return rel.iter().fold(base, |p, r| p.join(r));
        }
    }
    PathBuf::from(fallback)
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
    #[error("configuration invalide : {0}")]
    Invalid(String),
    #[error("profil inconnu « {name} » (disponibles : {available})")]
    UnknownProfile { name: String, available: String },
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
            profiles: BTreeMap::new(),
        };
        config.expand_paths();
        config
    }
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            output_dir: PathBuf::from("~/Rips"),
            // Pas /tmp : souvent un tmpfs en RAM, trop petit pour un remux DVD.
            temp_dir: windows_dir_or("LOCALAPPDATA", &["discogre", "cache"], "~/.cache/discogre"),
            auto_eject: true,
            auto_rip: false,
            default_profile: "standard".to_string(),
            threads: 0,
            parallel_encodes: 1,
            nice_level: 10,
            preferred_languages: vec!["fr".to_string(), "en".to_string()],
            mascot: true,
        }
    }
}

impl Default for DeviceConfig {
    fn default() -> Self {
        Self {
            // Sous Windows, vide : résolu paresseusement vers le premier
            // lecteur de `OpticalDrive::scan()`.
            path: if cfg!(windows) {
                PathBuf::new()
            } else {
                PathBuf::from("/dev/sr0")
            },
            detection: DetectionMethod::Udev,
            poll_interval: 2,
        }
    }
}

impl Default for CdConfig {
    fn default() -> Self {
        Self {
            format: CdFormat::Flac,
            flac_level: 8,
            opus_bitrate: 192,
            paranoia_mode: ParanoiaMode::Full,
            read_offset: None,
            accuraterip: true,
            ctdb: false,
            cue_sheet: true,
            naming: "{artist}/{album}/{track:02} - {title}".to_string(),
        }
    }
}

impl Default for DvdConfig {
    fn default() -> Self {
        Self {
            codec: VideoCodec::H265,
            crf: 20,
            encoder: EncoderBackend::Software,
            vaapi_device: if cfg!(windows) {
                PathBuf::new()
            } else {
                PathBuf::from("/dev/dri/renderD128")
            },
            speed: Speed::Medium,
            ten_bit: false,
            auto_deinterlace: true,
            deinterlace_method: DeinterlaceMethod::Bwdif,
            audio_passthrough: true,
            audio_transcode_codec: AudioCodec::Aac,
            audio_transcode_bitrate: 256,
            subtitle_mode: SubtitleMode::Passthrough,
            ocr_languages: vec!["fra".to_string(), "eng".to_string()],
            container: Container::Mkv,
            naming: "{title} ({year})/{title} ({year})".to_string(),
            copy_to_image: cfg!(windows),
        }
    }
}

impl Default for BlurayConfig {
    fn default() -> Self {
        Self {
            codec: VideoCodec::H265,
            crf: 18,
            speed: Speed::Slow,
            ten_bit: true,
            audio_hd_passthrough: true,
            aacs_keydb_path: windows_dir_or(
                "APPDATA",
                &["aacs", "KEYDB.cfg"],
                "~/.config/aacs/KEYDB.cfg",
            ),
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
    fn default_config_roundtrips_and_validates() {
        let config = Config::default();
        config.validate().unwrap();
        let text = toml::to_string_pretty(&config).unwrap();
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.general.output_dir, config.general.output_dir);
        assert_eq!(back.dvd.codec, VideoCodec::H265);
    }

    #[test]
    fn unknown_enum_value_lists_allowed_values() {
        let err = toml::from_str::<Config>("[dvd]\ncodec = \"h266\"\n").unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("h266"), "{msg}");
        assert!(msg.contains("h265"), "{msg}");
    }

    #[test]
    fn out_of_range_crf_is_rejected() {
        let config: Config = toml::from_str("[dvd]\ncrf = 60\n").unwrap();
        assert!(matches!(config.validate(), Err(ConfigError::Invalid(_))));
    }

    #[test]
    fn partial_file_keeps_defaults() {
        let config: Config = toml::from_str("[cd]\nflac_level = 5\n").unwrap();
        assert_eq!(config.cd.flac_level, 5);
        assert_eq!(config.cd.format, CdFormat::Flac);
        assert_eq!(config.dvd.crf, 20);
    }

    #[test]
    fn load_missing_file_gives_defaults() {
        let c = Config::load(Path::new("/nonexistent/discogre.toml")).unwrap();
        assert_eq!(c.general.default_profile, "standard");
    }

    #[cfg(windows)]
    #[test]
    fn windows_defaults() {
        let c = Config::default();
        assert_eq!(c.device.path, PathBuf::new());
        assert_eq!(c.dvd.vaapi_device, PathBuf::new());
        let appdata = PathBuf::from(std::env::var_os("APPDATA").unwrap());
        assert_eq!(
            Config::config_path(),
            appdata.join("discogre").join("config.toml")
        );
        let local = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap());
        assert_eq!(c.general.temp_dir, local.join("discogre").join("cache"));
    }

    #[cfg(windows)]
    #[test]
    fn unsupported_features_rejected_on_windows() {
        let mut c = Config::default();
        c.dvd.encoder = EncoderBackend::Vaapi;
        assert!(matches!(c.validate(), Err(ConfigError::Invalid(_))));
        let mut c = Config::default();
        c.rescue.auto_rescue = true;
        assert!(matches!(c.validate(), Err(ConfigError::Invalid(_))));
        assert!(Config::default().resolve(Some("gpu"), None).is_err());
    }
}
