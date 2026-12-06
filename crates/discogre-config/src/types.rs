//! Valeurs énumérées de la configuration. Une valeur inconnue dans le TOML
//! produit une erreur serde listant les valeurs admises.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum DetectionMethod {
    Udev,
    Polling,
}

/// Codec vidéo de sortie. `Copy` conserve le flux MPEG-2 d'origine (remux).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum VideoCodec {
    H264,
    H265,
    Av1,
    Copy,
}

/// Préréglage de vitesse (noms x264/x265, convertis pour SVT-AV1).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Speed {
    Ultrafast,
    Superfast,
    Veryfast,
    Faster,
    Fast,
    Medium,
    Slow,
    Slower,
    Veryslow,
}

impl Speed {
    /// Nom du preset x264/x265.
    pub fn x26x_name(self) -> &'static str {
        match self {
            Self::Ultrafast => "ultrafast",
            Self::Superfast => "superfast",
            Self::Veryfast => "veryfast",
            Self::Faster => "faster",
            Self::Fast => "fast",
            Self::Medium => "medium",
            Self::Slow => "slow",
            Self::Slower => "slower",
            Self::Veryslow => "veryslow",
        }
    }

    /// Preset numérique SVT-AV1 (0 = le plus lent, 13 = le plus rapide).
    pub fn svtav1_preset(self) -> u8 {
        match self {
            Self::Ultrafast => 12,
            Self::Superfast => 11,
            Self::Veryfast => 10,
            Self::Faster => 9,
            Self::Fast => 8,
            Self::Medium => 6,
            Self::Slow => 5,
            Self::Slower => 4,
            Self::Veryslow => 2,
        }
    }

    /// Preset NVENC (`p1` = le plus rapide, `p7` = la meilleure qualité).
    pub fn nvenc_preset(self) -> &'static str {
        match self {
            Self::Ultrafast => "p1",
            Self::Superfast => "p2",
            Self::Veryfast => "p3",
            Self::Faster | Self::Fast => "p4",
            Self::Medium => "p5",
            Self::Slow => "p6",
            Self::Slower | Self::Veryslow => "p7",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Container {
    Mkv,
    Mp4,
}

impl Container {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Mkv => "mkv",
            Self::Mp4 => "mp4",
        }
    }

    /// Nom du muxer ffmpeg.
    pub fn ffmpeg_format(self) -> &'static str {
        match self {
            Self::Mkv => "matroska",
            Self::Mp4 => "mp4",
        }
    }
}

/// Moteur d'encodage vidéo : logiciel (x264/x265/SVT-AV1), GPU via VAAPI
/// (Linux, Intel/AMD) ou NVENC (cartes NVIDIA, Linux et Windows).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum EncoderBackend {
    Software,
    Vaapi,
    Nvenc,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum DeinterlaceMethod {
    Bwdif,
    Yadif,
}

/// Codec de transcodage audio pour les DVD.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum AudioCodec {
    Aac,
    Opus,
    Ac3,
    Flac,
}

impl AudioCodec {
    pub fn ffmpeg_encoder(self) -> &'static str {
        match self {
            Self::Aac => "aac",
            Self::Opus => "libopus",
            Self::Ac3 => "ac3",
            Self::Flac => "flac",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SubtitleMode {
    /// Copie des sous-titres image (VobSub).
    Passthrough,
    /// Aucun sous-titre.
    None,
    /// OCR vers SRT (hors V1 : traité comme `passthrough`).
    Ocr,
}

/// Format de sortie des CD audio.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum CdFormat {
    Flac,
    Opus,
}

impl CdFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Flac => "flac",
            Self::Opus => "opus",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ParanoiaMode {
    /// Vérification complète (défaut cd-paranoia).
    Full,
    /// Vérification par chevauchement seulement (`-Y`).
    Overlap,
    /// Aucune vérification (`-Z`).
    Disable,
}
