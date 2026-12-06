//! Pilotage des outils d'encodage externes.

pub mod audio;
pub mod caps;
pub mod idet;
pub mod probe;
pub mod progress;
pub mod video;

use discogre_process::{CancelToken, ProcessError, Stream};
use std::process::Command;

pub use caps::{Capabilities, capabilities, ffprobe_dvdvideo};
pub use probe::{MediaInfo, StreamInfo, StreamKind, probe};
pub use progress::{EncodeProgress, ProgressParser};
pub use video::{AudioAction, AudioOut, SubtitleOut, VideoJob, VideoOut};

#[derive(Debug, thiserror::Error)]
pub enum EncodeError {
    #[error("{0} introuvable — installez ffmpeg >= 9.0 (lancez `discogre doctor`)")]
    NotFound(String),
    #[error("échec de l'encodage : {0}")]
    Failed(String),
    #[error("sortie ffprobe illisible : {0}")]
    Probe(String),
    #[error("opération annulée")]
    Cancelled,
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

impl From<ProcessError> for EncodeError {
    fn from(e: ProcessError) -> Self {
        match e {
            ProcessError::NotFound(p) => Self::NotFound(p),
            ProcessError::Cancelled => Self::Cancelled,
            ProcessError::Io(e) => Self::Io(e),
            e @ ProcessError::Failed { .. } => Self::Failed(e.to_string()),
        }
    }
}

/// Options globales ajoutées devant chaque appel ffmpeg.
const FFMPEG_GLOBAL: [&str; 9] = [
    "-hide_banner",
    "-nostdin",
    "-y",
    "-loglevel",
    "error",
    "-nostats",
    "-progress",
    "pipe:1",
    "-stats_period",
];

/// Lance ffmpeg avec `args` (entrées, filtres, sorties) et remonte la
/// progression lue sur `-progress pipe:1`. Retourne les dernières lignes de
/// stderr (avertissements).
pub fn run_ffmpeg(
    args: &[String],
    cancel: &CancelToken,
    mut on_progress: impl FnMut(&EncodeProgress),
) -> Result<Vec<String>, EncodeError> {
    let mut cmd = discogre_process::command("ffmpeg");
    cmd.args(FFMPEG_GLOBAL).arg("1").args(args);
    let mut parser = ProgressParser::default();
    let out = discogre_process::run(&mut cmd, cancel, |stream, line| {
        if stream == Stream::Stdout {
            if let Some(p) = parser.feed(line) {
                on_progress(&p);
            }
        } else {
            tracing::debug!("ffmpeg: {line}");
        }
    })?;
    Ok(out.stderr_tail)
}

/// Lance une commande quelconque sans progression (flac, metaflac…).
pub fn run_tool(cmd: &mut Command, cancel: &CancelToken) -> Result<Vec<String>, EncodeError> {
    let out = discogre_process::run(cmd, cancel, |_, line| tracing::debug!("{line}"))?;
    Ok(out.stderr_tail)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Encode 2 s de mire, puis sonde le résultat (nécessite ffmpeg).
    #[test]
    fn ffmpeg_roundtrip_with_progress() {
        let out = std::env::temp_dir().join(format!("discogre-enc-{}.mkv", std::process::id()));
        let args: Vec<String> = [
            "-f",
            "lavfi",
            "-i",
            "testsrc=duration=2:size=320x240:rate=25",
            "-f",
            "lavfi",
            "-i",
            "sine=duration=2",
            "-c:v",
            "mpeg2video",
            "-c:a",
            "ac3",
            "-metadata:s:a:0",
            "language=fre",
        ]
        .iter()
        .map(|s| s.to_string())
        .chain([out.to_string_lossy().into_owned()])
        .collect();
        let mut last = None;
        run_ffmpeg(&args, &CancelToken::new(), |p| last = Some(p.clone())).unwrap();
        let last = last.expect("progression reçue");
        assert!(last.done);
        let info = probe(&out, &[], &CancelToken::new()).unwrap();
        assert!(
            (info.duration_secs - 2.0).abs() < 0.2,
            "{}",
            info.duration_secs
        );
        assert_eq!(info.count(StreamKind::Video), 1);
        let a = info.of_kind(StreamKind::Audio).next().unwrap();
        assert_eq!(a.language.as_deref(), Some("fre"));
        std::fs::remove_file(&out).unwrap();
    }

    #[test]
    fn ffmpeg_failure_is_reported() {
        let err = run_ffmpeg(
            &[
                "-i".into(),
                "/nonexistent.mkv".into(),
                "-f".into(),
                "null".into(),
                "-".into(),
            ],
            &CancelToken::new(),
            |_| {},
        )
        .unwrap_err();
        assert!(matches!(err, EncodeError::Failed(_)), "{err}");
    }
}
