//! Profils d'encodage : surcharges partielles de la section `[dvd]`.

use crate::{Config, ConfigError, Container, EncoderBackend, Speed, VideoCodec};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Profile {
    pub codec: Option<VideoCodec>,
    pub crf: Option<u8>,
    pub encoder: Option<EncoderBackend>,
    pub speed: Option<Speed>,
    pub ten_bit: Option<bool>,
    pub container: Option<Container>,
}

/// Noms des profils intégrés.
pub const BUILTIN_PROFILES: [&str; 5] = ["standard", "rapide", "gpu", "nvenc", "archive"];

fn builtin(name: &str) -> Option<Profile> {
    match name {
        // Valeurs de la section [dvd] telles quelles.
        "standard" => Some(Profile::default()),
        "rapide" => Some(Profile {
            codec: Some(VideoCodec::H264),
            crf: Some(22),
            speed: Some(Speed::Veryfast),
            ..Profile::default()
        }),
        // AV1 sur le GPU (VAAPI) : qindex 100.
        "gpu" => Some(Profile {
            codec: Some(VideoCodec::Av1),
            crf: Some(25),
            encoder: Some(EncoderBackend::Vaapi),
            ..Profile::default()
        }),
        // H.265 sur une carte NVIDIA (NVENC) : environ 5 fois plus rapide que
        // x265 medium, fichiers un peu plus gros à qualité égale.
        "nvenc" => Some(Profile {
            codec: Some(VideoCodec::H265),
            crf: Some(24),
            speed: Some(Speed::Slower),
            encoder: Some(EncoderBackend::Nvenc),
            ..Profile::default()
        }),
        "archive" => Some(Profile {
            codec: Some(VideoCodec::Copy),
            container: Some(Container::Mkv),
            ..Profile::default()
        }),
        _ => None,
    }
}

impl Config {
    /// Profil par nom : utilisateur d'abord, puis intégré.
    pub fn profile(&self, name: &str) -> Result<Profile, ConfigError> {
        if let Some(p) = self.profiles.get(name) {
            return Ok(p.clone());
        }
        builtin(name).ok_or_else(|| {
            let mut names: Vec<String> = BUILTIN_PROFILES.iter().map(|s| s.to_string()).collect();
            names.extend(self.profiles.keys().cloned());
            names.sort();
            names.dedup();
            ConfigError::UnknownProfile {
                name: name.to_string(),
                available: names.join(", "),
            }
        })
    }

    /// Configuration effective : profil (`profile` sinon `default_profile`)
    /// appliqué à `[dvd]`, puis `output` qui surcharge `output_dir`.
    pub fn resolve(
        &self,
        profile: Option<&str>,
        output: Option<&Path>,
    ) -> Result<Config, ConfigError> {
        let mut c = self.clone();
        let name = profile.unwrap_or(&self.general.default_profile);
        let p = self.profile(name)?;
        if let Some(v) = p.codec {
            c.dvd.codec = v;
        }
        if let Some(v) = p.crf {
            c.dvd.crf = v;
        }
        if let Some(v) = p.encoder {
            c.dvd.encoder = v;
        }
        if let Some(v) = p.speed {
            c.dvd.speed = v;
        }
        if let Some(v) = p.ten_bit {
            c.dvd.ten_bit = v;
        }
        if let Some(v) = p.container {
            c.dvd.container = v;
        }
        if let Some(o) = output {
            c.general.output_dir = crate::expand_tilde(o);
        }
        c.general.default_profile = name.to_string();
        c.validate()?;
        Ok(c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_profiles_apply() {
        let c = Config::default();
        let r = c.resolve(Some("rapide"), None).unwrap();
        assert_eq!(r.dvd.codec, VideoCodec::H264);
        assert_eq!(r.dvd.crf, 22);
        let a = c.resolve(Some("archive"), None).unwrap();
        assert_eq!(a.dvd.codec, VideoCodec::Copy);
        let s = c.resolve(None, None).unwrap();
        assert_eq!(s.dvd.codec, VideoCodec::H265);
        assert_eq!(s.dvd.crf, 20);
        assert_eq!(s.dvd.encoder, EncoderBackend::Software);
    }

    /// Le profil `gpu` repose sur VAAPI, refusé par `validate()` sous Windows :
    /// `resolve()` le rejette donc sur cette plateforme.
    #[cfg(not(windows))]
    #[test]
    fn gpu_profile_applies() {
        let c = Config::default();
        let g = c.resolve(Some("gpu"), None).unwrap();
        assert_eq!(g.dvd.codec, VideoCodec::Av1);
        assert_eq!(g.dvd.encoder, EncoderBackend::Vaapi);
    }

    #[test]
    fn user_profile_overrides_builtin_and_partial() {
        let c: Config = toml::from_str(
            "[profiles.rapide]\ncrf = 30\n\n[profiles.perso]\ncodec = \"av1\"\nten_bit = true\n",
        )
        .unwrap();
        let r = c.resolve(Some("rapide"), None).unwrap();
        assert_eq!(r.dvd.crf, 30);
        assert_eq!(r.dvd.codec, VideoCodec::H265, "profil utilisateur partiel");
        let p = c.resolve(Some("perso"), None).unwrap();
        assert_eq!(p.dvd.codec, VideoCodec::Av1);
        assert!(p.dvd.ten_bit);
    }

    #[test]
    fn unknown_profile_lists_available() {
        let err = Config::default().resolve(Some("nope"), None).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("archive") && msg.contains("rapide"), "{msg}");
    }

    #[test]
    fn output_override() {
        let r = Config::default()
            .resolve(None, Some(Path::new("/srv/rips")))
            .unwrap();
        assert_eq!(r.general.output_dir, Path::new("/srv/rips"));
    }

    #[test]
    fn unknown_profile_field_rejected() {
        assert!(toml::from_str::<Config>("[profiles.x]\ncrff = 3\n").is_err());
    }
}
