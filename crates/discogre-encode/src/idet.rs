//! Détection d'entrelacement par le filtre `idet` sur quelques extraits.

use crate::EncodeError;
use discogre_process::{CancelToken, Stream};
use std::path::Path;
use std::process::Command;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IdetStats {
    pub tff: u64,
    pub bff: u64,
    pub progressive: u64,
    pub undetermined: u64,
}

impl IdetStats {
    pub fn add(&mut self, o: IdetStats) {
        self.tff += o.tff;
        self.bff += o.bff;
        self.progressive += o.progressive;
        self.undetermined += o.undetermined;
    }

    /// Part d'images entrelacées parmi les images déterminées.
    pub fn interlaced_ratio(&self) -> f64 {
        let inter = self.tff + self.bff;
        let total = inter + self.progressive;
        if total == 0 {
            0.0
        } else {
            inter as f64 / total as f64
        }
    }

    /// Seuil de la spec : plus de 10 % d'images entrelacées.
    pub fn is_interlaced(&self) -> bool {
        self.interlaced_ratio() > 0.10
    }
}

/// Parse la ligne `Multi frame detection: TFF: 1 BFF: 0 Progressive: 900 Undetermined: 9`.
pub fn parse_line(line: &str) -> Option<IdetStats> {
    let rest = line.split("Multi frame detection:").nth(1)?;
    let mut s = IdetStats::default();
    let mut it = rest.split_whitespace();
    while let Some(key) = it.next() {
        let v: u64 = it.next()?.parse().ok()?;
        match key {
            "TFF:" => s.tff = v,
            "BFF:" => s.bff = v,
            "Progressive:" => s.progressive = v,
            "Undetermined:" => s.undetermined = v,
            _ => {}
        }
    }
    Some(s)
}

/// Analyse `samples` extraits de `frames` images répartis sur la durée.
pub fn detect(
    input: &Path,
    duration_secs: f64,
    samples: usize,
    frames: u32,
    cancel: &CancelToken,
) -> Result<IdetStats, EncodeError> {
    let mut total = IdetStats::default();
    for i in 0..samples.max(1) {
        let at = duration_secs * (i as f64 + 1.0) / (samples as f64 + 1.0);
        let mut cmd = Command::new("ffmpeg");
        cmd.args([
            "-hide_banner",
            "-nostdin",
            "-nostats",
            "-loglevel",
            "info",
            "-ss",
        ])
        .arg(format!("{at:.2}"))
        .arg("-i")
        .arg(input)
        .args(["-map", "0:v:0", "-frames:v"])
        .arg(frames.to_string())
        .args(["-vf", "idet", "-an", "-sn", "-f", "null", "-"]);
        let mut found = None;
        discogre_process::run(&mut cmd, cancel, |stream, line| {
            if stream == Stream::Stderr
                && let Some(s) = parse_line(line)
            {
                found = Some(s);
            }
        })?;
        if let Some(s) = found {
            total.add(s);
        }
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_idet_output() {
        let l = "[Parsed_idet_0 @ 0x55d] Multi frame detection: TFF:          812 BFF:            0 Progressive:          150 Undetermined:           38";
        let s = parse_line(l).unwrap();
        assert_eq!(
            s,
            IdetStats {
                tff: 812,
                bff: 0,
                progressive: 150,
                undetermined: 38
            }
        );
        assert!(s.is_interlaced());
        assert!(parse_line("[Parsed_idet_0] Single frame detection: TFF: 1").is_none());
    }

    #[test]
    fn progressive_source_is_not_interlaced() {
        let s = IdetStats {
            tff: 20,
            bff: 3,
            progressive: 950,
            undetermined: 27,
        };
        assert!(!s.is_interlaced());
        assert_eq!(IdetStats::default().interlaced_ratio(), 0.0);
    }

    #[test]
    fn detects_on_real_progressive_file() {
        let out = std::env::temp_dir().join(format!("discogre-idet-{}.mkv", std::process::id()));
        let st = std::process::Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc=duration=3:size=320x240:rate=25",
                "-c:v",
                "mpeg2video",
            ])
            .arg(&out)
            .status()
            .unwrap();
        assert!(st.success());
        let s = detect(&out, 3.0, 2, 25, &CancelToken::new()).unwrap();
        assert!(s.progressive > 0, "{s:?}");
        assert!(!s.is_interlaced());
        std::fs::remove_file(out).unwrap();
    }
}
