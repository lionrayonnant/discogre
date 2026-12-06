//! Version et fonctionnalités de l'installation ffmpeg.

use discogre_process::{CancelToken, Stream};
use std::process::Command;

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct Capabilities {
    /// Ex. `9.0.2` (préfixe `n` retiré).
    pub version: String,
    pub major: Option<u32>,
    pub dvdvideo: bool,
    pub libx264: bool,
    pub libx265: bool,
    pub libsvtav1: bool,
    pub libopus: bool,
    pub h264_vaapi: bool,
    pub hevc_vaapi: bool,
    pub av1_vaapi: bool,
    pub h264_nvenc: bool,
    pub hevc_nvenc: bool,
    pub av1_nvenc: bool,
}

fn stdout_of(args: &[&str]) -> Option<String> {
    stdout_of_program("ffmpeg", args)
}

fn stdout_of_program(program: &str, args: &[&str]) -> Option<String> {
    let mut out = String::new();
    discogre_process::run(
        Command::new(program).args(args),
        &CancelToken::new(),
        |s, l| {
            if s == Stream::Stdout {
                out.push_str(l);
                out.push('\n');
            }
        },
    )
    .ok()?;
    Some(out)
}

/// `None` si ffmpeg est absent.
pub fn capabilities() -> Option<Capabilities> {
    let version_out = stdout_of(&["-hide_banner", "-version"])?;
    let demuxers = stdout_of(&["-hide_banner", "-demuxers"]).unwrap_or_default();
    let encoders = stdout_of(&["-hide_banner", "-encoders"]).unwrap_or_default();
    Some(parse(&version_out, &demuxers, &encoders))
}

/// `true` si ffprobe connaît le démuxeur `dvdvideo`, `None` si ffprobe est absent.
/// ffmpeg et ffprobe peuvent venir de deux installations différentes : la sonde
/// d'un DVD échoue alors même si ffmpeg, lui, sait lire le disque.
pub fn ffprobe_dvdvideo() -> Option<bool> {
    let demuxers = stdout_of_program("ffprobe", &["-hide_banner", "-demuxers"])?;
    Some(has_demuxer(&demuxers, "dvdvideo"))
}

fn has_demuxer(list: &str, name: &str) -> bool {
    list.lines()
        .any(|l| l.split_whitespace().nth(1) == Some(name))
}

pub fn parse(version_out: &str, demuxers: &str, encoders: &str) -> Capabilities {
    let version = version_out
        .lines()
        .next()
        .and_then(|l| l.strip_prefix("ffmpeg version "))
        .and_then(|l| l.split_whitespace().next())
        .map(|v| v.trim_start_matches('n').to_string())
        .unwrap_or_default();
    let major = version
        .split(|c: char| !c.is_ascii_digit())
        .next()
        .and_then(|m| m.parse().ok());
    let has = |list: &str, name: &str| {
        list.lines()
            .any(|l| l.split_whitespace().nth(1) == Some(name))
    };
    Capabilities {
        major,
        dvdvideo: has_demuxer(demuxers, "dvdvideo"),
        libx264: has(encoders, "libx264"),
        libx265: has(encoders, "libx265"),
        libsvtav1: has(encoders, "libsvtav1"),
        libopus: has(encoders, "libopus"),
        h264_vaapi: has(encoders, "h264_vaapi"),
        hevc_vaapi: has(encoders, "hevc_vaapi"),
        av1_vaapi: has(encoders, "av1_vaapi"),
        h264_nvenc: has(encoders, "h264_nvenc"),
        hevc_nvenc: has(encoders, "hevc_nvenc"),
        av1_nvenc: has(encoders, "av1_nvenc"),
        version,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_outputs() {
        let c = parse(
            "ffmpeg version n9.0.2 Copyright (c) 2000-2026\nbuilt with gcc",
            " D   dvdvideo        DVD-Video\n D   microdvd        MicroDVD",
            " V....D libx265              libx265 H.265 / HEVC (codec hevc)\n V....D av1_vaapi  AV1 (VAAPI)\n A....D libopus  libopus",
        );
        assert_eq!(c.version, "9.0.2");
        assert_eq!(c.major, Some(9));
        assert!(c.dvdvideo && c.libx265 && c.libopus);
        assert!(c.av1_vaapi);
        assert!(!c.libx264 && !c.libsvtav1 && !c.hevc_vaapi);
    }

    #[test]
    fn git_build_version() {
        let c = parse("ffmpeg version N-118000-gabcdef Copyright", "", "");
        assert_eq!(c.version, "N-118000-gabcdef");
        assert_eq!(c.major, None);
    }
}
