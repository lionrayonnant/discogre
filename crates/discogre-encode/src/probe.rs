//! Sondage des fichiers via `ffprobe -print_format json`.

use crate::EncodeError;
use discogre_process::CancelToken;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum StreamKind {
    Video,
    Audio,
    Subtitle,
    Other,
}

#[derive(Debug, Clone, Serialize)]
pub struct StreamInfo {
    /// Index absolu dans le fichier.
    pub index: usize,
    /// Identifiant du flux dans le conteneur (ex. 0x20 pour un sous-titre DVD).
    pub id: Option<u32>,
    pub kind: StreamKind,
    pub codec: String,
    pub language: Option<String>,
    pub title: Option<String>,
    pub channels: Option<u32>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub field_order: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MediaInfo {
    pub duration_secs: f64,
    pub format_name: String,
    pub streams: Vec<StreamInfo>,
    pub chapters: usize,
}

impl MediaInfo {
    pub fn of_kind(&self, kind: StreamKind) -> impl Iterator<Item = &StreamInfo> {
        self.streams.iter().filter(move |s| s.kind == kind)
    }

    pub fn count(&self, kind: StreamKind) -> usize {
        self.of_kind(kind).count()
    }
}

#[derive(Deserialize)]
struct Raw {
    #[serde(default)]
    streams: Vec<RawStream>,
    format: Option<RawFormat>,
    #[serde(default)]
    chapters: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
struct RawStream {
    index: usize,
    id: Option<String>,
    codec_type: Option<String>,
    codec_name: Option<String>,
    channels: Option<u32>,
    width: Option<u32>,
    height: Option<u32>,
    field_order: Option<String>,
    duration: Option<String>,
    #[serde(default)]
    tags: std::collections::HashMap<String, String>,
}

#[derive(Deserialize)]
struct RawFormat {
    format_name: Option<String>,
    duration: Option<String>,
}

/// Parse la sortie JSON de ffprobe.
pub fn parse(json: &str) -> Result<MediaInfo, EncodeError> {
    let raw: Raw = serde_json::from_str(json).map_err(|e| EncodeError::Probe(e.to_string()))?;
    let format_duration = raw
        .format
        .as_ref()
        .and_then(|f| f.duration.as_deref())
        .and_then(|d| d.parse::<f64>().ok());
    // Repli : durée du flux le plus long (certains conteneurs n'ont pas de durée globale).
    let stream_duration = raw
        .streams
        .iter()
        .filter_map(|s| s.duration.as_deref()?.parse::<f64>().ok())
        .fold(0.0_f64, f64::max);
    let streams = raw
        .streams
        .into_iter()
        .map(|s| {
            let tag = |k: &str| {
                s.tags
                    .iter()
                    .find(|(key, _)| key.eq_ignore_ascii_case(k))
                    .map(|(_, v)| v.clone())
                    .filter(|v| !v.is_empty() && v != "und")
            };
            StreamInfo {
                index: s.index,
                id: s
                    .id
                    .as_deref()
                    .and_then(|i| u32::from_str_radix(i.trim_start_matches("0x"), 16).ok()),
                kind: match s.codec_type.as_deref() {
                    Some("video") => StreamKind::Video,
                    Some("audio") => StreamKind::Audio,
                    Some("subtitle") => StreamKind::Subtitle,
                    _ => StreamKind::Other,
                },
                codec: s.codec_name.clone().unwrap_or_default(),
                language: tag("language"),
                title: tag("title"),
                channels: s.channels,
                width: s.width,
                height: s.height,
                field_order: s.field_order.clone(),
            }
        })
        .collect();
    Ok(MediaInfo {
        duration_secs: format_duration.unwrap_or(stream_duration),
        format_name: raw.format.and_then(|f| f.format_name).unwrap_or_default(),
        streams,
        chapters: raw.chapters.len(),
    })
}

/// Sonde `input`. `extra_input_args` est inséré avant `-i` (ex. `-f dvdvideo -title 1`).
pub fn probe(
    input: &Path,
    extra_input_args: &[String],
    cancel: &CancelToken,
) -> Result<MediaInfo, EncodeError> {
    let mut cmd = discogre_process::command("ffprobe");
    cmd.args([
        "-v",
        "error",
        "-print_format",
        "json",
        "-show_streams",
        "-show_format",
        "-show_chapters",
    ])
    .args(extra_input_args)
    .arg("-i")
    .arg(input);
    let mut json = String::new();
    discogre_process::run(&mut cmd, cancel, |stream, line| {
        if stream == discogre_process::Stream::Stdout {
            json.push_str(line);
            json.push('\n');
        }
    })?;
    parse(&json)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = r#"{
      "streams": [
        {"index": 0, "codec_name": "mpeg2video", "codec_type": "video", "width": 720, "height": 576, "field_order": "tt"},
        {"index": 1, "codec_name": "ac3", "codec_type": "audio", "channels": 6, "tags": {"language": "fre"}},
        {"index": 2, "codec_name": "ac3", "codec_type": "audio", "channels": 2, "tags": {"LANGUAGE": "eng", "title": "Commentaires"}},
        {"index": 3, "id": "0x2a", "codec_name": "dvd_subtitle", "codec_type": "subtitle", "tags": {"language": "und"}},
        {"index": 4, "codec_name": "bin_data", "codec_type": "data"}
      ],
      "chapters": [{"id": 0}, {"id": 1}, {"id": 2}],
      "format": {"format_name": "matroska,webm", "duration": "6532.480000"}
    }"#;

    #[test]
    fn parses_fixture() {
        let m = parse(FIXTURE).unwrap();
        assert_eq!(m.duration_secs, 6532.48);
        assert_eq!(m.chapters, 3);
        assert_eq!(m.count(StreamKind::Audio), 2);
        assert_eq!(m.count(StreamKind::Subtitle), 1);
        let v = m.of_kind(StreamKind::Video).next().unwrap();
        assert_eq!((v.width, v.height), (Some(720), Some(576)));
        assert_eq!(v.field_order.as_deref(), Some("tt"));
        let a: Vec<_> = m.of_kind(StreamKind::Audio).collect();
        assert_eq!(a[0].language.as_deref(), Some("fre"));
        assert_eq!(a[1].language.as_deref(), Some("eng"));
        assert_eq!(a[1].title.as_deref(), Some("Commentaires"));
        assert_eq!(
            m.of_kind(StreamKind::Subtitle).next().unwrap().language,
            None
        );
        assert_eq!(m.streams[4].kind, StreamKind::Other);
        assert_eq!(m.streams[3].id, Some(0x2a));
        assert_eq!(m.streams[0].id, None);
    }

    #[test]
    fn stream_duration_fallback_and_bad_json() {
        let m = parse(
            r#"{"streams":[{"index":0,"codec_type":"audio","duration":"12.5"}],"format":{}}"#,
        )
        .unwrap();
        assert_eq!(m.duration_secs, 12.5);
        assert!(parse("pas du json").is_err());
    }
}
