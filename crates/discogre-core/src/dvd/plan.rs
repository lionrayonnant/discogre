//! Plan d'encodage d'un titre remuxé : choix des codecs, pistes et dispositions.

use crate::lang;
use discogre_config::{
    Config, Container, DeinterlaceMethod, EncoderBackend, SubtitleMode, VideoCodec,
};
use discogre_encode::{
    AudioAction, AudioOut, MediaInfo, StreamKind, SubtitleOut, VideoJob, VideoOut,
};
use std::path::Path;

/// Pistes à conserver (indices parmi les pistes audio/sous-titres du remux),
/// `None` = toutes.
#[derive(Debug, Clone, Default)]
pub struct StreamSelection {
    pub audio: Option<Vec<usize>>,
    pub subtitles: Option<Vec<usize>>,
}

pub struct Plan {
    pub job: VideoJob,
    pub warnings: Vec<String>,
}

pub fn deinterlace_filter(method: DeinterlaceMethod) -> String {
    match method {
        DeinterlaceMethod::Bwdif => "bwdif=mode=send_frame:deint=interlaced".into(),
        DeinterlaceMethod::Yadif => "yadif=mode=send_frame:deint=interlaced".into(),
    }
}

fn video_out(cfg: &Config, deinterlace: bool) -> VideoOut {
    let d = &cfg.dvd;
    use EncoderBackend::{Nvenc, Software, Vaapi};
    let vaapi = d.encoder == Vaapi;
    let nvenc = d.speed.nvenc_preset().to_string();
    let (encoder, preset) = match (d.codec, d.encoder) {
        (VideoCodec::Copy, _) => return VideoOut::Copy,
        (VideoCodec::H265, Software) => ("libx265", d.speed.x26x_name().to_string()),
        (VideoCodec::H264, Software) => ("libx264", d.speed.x26x_name().to_string()),
        (VideoCodec::Av1, Software) => ("libsvtav1", d.speed.svtav1_preset().to_string()),
        (VideoCodec::H265, Vaapi) => ("hevc_vaapi", String::new()),
        (VideoCodec::H264, Vaapi) => ("h264_vaapi", String::new()),
        (VideoCodec::Av1, Vaapi) => ("av1_vaapi", String::new()),
        (VideoCodec::H265, Nvenc) => ("hevc_nvenc", nvenc),
        (VideoCodec::H264, Nvenc) => ("h264_nvenc", nvenc),
        (VideoCodec::Av1, Nvenc) => ("av1_nvenc", nvenc),
    };
    VideoOut::Encode {
        encoder: encoder.into(),
        crf: d.crf,
        preset,
        ten_bit: d.ten_bit,
        filters: if deinterlace {
            vec![deinterlace_filter(d.deinterlace_method)]
        } else {
            vec![]
        },
        hw_device: vaapi.then(|| d.vaapi_device.to_string_lossy().into_owned()),
    }
}

fn selected(sel: &Option<Vec<usize>>, count: usize) -> Vec<usize> {
    match sel {
        None => (0..count).collect(),
        Some(v) => v.iter().copied().filter(|i| *i < count).collect(),
    }
}

/// Meilleure piste selon les langues préférées ; à défaut, la première.
fn best_by_language(langs: &[Option<&str>], preferred: &[String]) -> Option<usize> {
    if langs.is_empty() {
        return None;
    }
    langs
        .iter()
        .enumerate()
        .filter_map(|(i, l)| lang::rank(preferred, *l).map(|r| (r, i)))
        .min()
        .map(|(_, i)| i)
        .or(Some(0))
}

pub fn plan(
    src: &MediaInfo,
    input: &Path,
    output: &Path,
    cfg: &Config,
    deinterlace: bool,
    selection: &StreamSelection,
    metadata: Vec<(String, String)>,
) -> Plan {
    let mut warnings = Vec::new();
    let d = &cfg.dvd;
    let audio_streams: Vec<_> = src.of_kind(StreamKind::Audio).collect();
    let sub_streams: Vec<_> = src.of_kind(StreamKind::Subtitle).collect();

    let audio_idx = selected(&selection.audio, audio_streams.len());
    let audio_langs: Vec<Option<&str>> = audio_idx
        .iter()
        .map(|i| audio_streams[*i].language.as_deref())
        .collect();
    let default_audio = best_by_language(&audio_langs, &cfg.general.preferred_languages);
    let audio = audio_idx
        .iter()
        .enumerate()
        .map(|(k, &i)| {
            let codec = audio_streams[i].codec.as_str();
            let transcode = AudioAction::Encode {
                encoder: d.audio_transcode_codec.ffmpeg_encoder().into(),
                bitrate_kbps: (d.audio_transcode_codec != discogre_config::AudioCodec::Flac)
                    .then_some(d.audio_transcode_bitrate),
            };
            let action = if !d.audio_passthrough {
                transcode
            } else if codec.starts_with("pcm_") {
                // LPCM : sans perte en MKV, transcodé en MP4.
                match d.container {
                    Container::Mkv => AudioAction::Encode {
                        encoder: "flac".into(),
                        bitrate_kbps: None,
                    },
                    Container::Mp4 => transcode,
                }
            } else {
                AudioAction::Copy
            };
            AudioOut {
                input: i,
                action,
                default: Some(k) == default_audio,
            }
        })
        .collect();

    let mut subtitles = Vec::new();
    if d.subtitle_mode != SubtitleMode::None && !sub_streams.is_empty() {
        if d.container == Container::Mp4 {
            warnings.push(
                "sous-titres DVD (images) ignorés : non supportés en MP4, utilisez MKV".into(),
            );
        } else {
            let sub_idx = selected(&selection.subtitles, sub_streams.len());
            // Sous-titre par défaut seulement si l'audio par défaut n'est pas
            // dans la langue préférée et qu'un sous-titre l'est.
            let pref0 = cfg.general.preferred_languages.first();
            let audio_is_pref = default_audio
                .and_then(|k| audio_langs[k])
                .zip(pref0)
                .is_some_and(|(code, p)| lang::matches(p, code));
            let default_sub = if audio_is_pref {
                None
            } else {
                pref0.and_then(|p| {
                    sub_idx.iter().position(|i| {
                        sub_streams[*i]
                            .language
                            .as_deref()
                            .is_some_and(|l| lang::matches(p, l))
                    })
                })
            };
            subtitles = sub_idx
                .iter()
                .enumerate()
                .map(|(k, &i)| SubtitleOut {
                    input: i,
                    default: Some(k) == default_sub,
                })
                .collect();
        }
    }

    Plan {
        job: VideoJob {
            input: input.to_path_buf(),
            output: output.to_path_buf(),
            video: video_out(cfg, deinterlace),
            audio,
            subtitles,
            format: d.container.ffmpeg_format().into(),
            metadata,
            threads: cfg.general.threads,
        },
        warnings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use discogre_encode::StreamInfo;

    fn stream(index: usize, kind: StreamKind, codec: &str, lang: Option<&str>) -> StreamInfo {
        StreamInfo {
            index,
            id: None,
            kind,
            codec: codec.into(),
            language: lang.map(String::from),
            title: None,
            channels: None,
            width: None,
            height: None,
            field_order: None,
        }
    }

    fn src() -> MediaInfo {
        MediaInfo {
            duration_secs: 6000.0,
            format_name: "matroska".into(),
            chapters: 12,
            streams: vec![
                stream(0, StreamKind::Video, "mpeg2video", None),
                stream(1, StreamKind::Audio, "ac3", Some("eng")),
                stream(2, StreamKind::Audio, "ac3", Some("fre")),
                stream(3, StreamKind::Audio, "pcm_dvd", Some("eng")),
                stream(4, StreamKind::Subtitle, "dvd_subtitle", Some("fre")),
                stream(5, StreamKind::Subtitle, "dvd_subtitle", Some("eng")),
            ],
        }
    }

    fn p(cfg: &Config, deint: bool, sel: StreamSelection) -> Plan {
        plan(
            &src(),
            Path::new("/i.mkv"),
            Path::new("/o.mkv"),
            cfg,
            deint,
            &sel,
            vec![],
        )
    }

    #[test]
    fn default_plan_h265_passthrough_french_default() {
        let cfg = Config::default();
        let pl = p(&cfg, true, StreamSelection::default());
        let j = &pl.job;
        match &j.video {
            VideoOut::Encode {
                encoder,
                crf,
                preset,
                filters,
                ..
            } => {
                assert_eq!(encoder, "libx265");
                assert_eq!(*crf, 20);
                assert_eq!(preset, "medium");
                assert_eq!(filters.len(), 1);
            }
            v => panic!("{v:?}"),
        }
        assert_eq!(j.audio.len(), 3);
        assert_eq!(j.audio[0].action, AudioAction::Copy);
        assert!(j.audio[1].default, "piste française par défaut");
        assert!(!j.audio[0].default);
        assert_eq!(
            j.audio[2].action,
            AudioAction::Encode {
                encoder: "flac".into(),
                bitrate_kbps: None
            }
        );
        assert_eq!(j.subtitles.len(), 2);
        assert!(
            j.subtitles.iter().all(|s| !s.default),
            "audio déjà en français"
        );
        assert!(pl.warnings.is_empty());
    }

    #[test]
    fn english_only_audio_gets_french_subtitle_default() {
        let cfg = Config::default();
        let pl = p(
            &cfg,
            false,
            StreamSelection {
                audio: Some(vec![0]),
                subtitles: None,
            },
        );
        assert_eq!(pl.job.audio.len(), 1);
        assert!(pl.job.audio[0].default);
        assert!(pl.job.subtitles[0].default);
        assert!(!pl.job.subtitles[1].default);
        match &pl.job.video {
            VideoOut::Encode { filters, .. } => assert!(filters.is_empty()),
            v => panic!("{v:?}"),
        }
    }

    #[test]
    fn mp4_drops_subs_and_transcodes_lpcm() {
        let mut cfg = Config::default();
        cfg.dvd.container = Container::Mp4;
        let pl = p(&cfg, false, StreamSelection::default());
        assert!(pl.job.subtitles.is_empty());
        assert_eq!(pl.warnings.len(), 1);
        assert_eq!(
            pl.job.audio[2].action,
            AudioAction::Encode {
                encoder: "aac".into(),
                bitrate_kbps: Some(256)
            }
        );
        assert_eq!(pl.job.format, "mp4");
    }

    #[test]
    fn archive_profile_copies_video_and_av1_preset() {
        let cfg = Config::default().resolve(Some("archive"), None).unwrap();
        assert_eq!(
            p(&cfg, true, StreamSelection::default()).job.video,
            VideoOut::Copy
        );
        let mut cfg = Config::default();
        cfg.dvd.codec = VideoCodec::Av1;
        match p(&cfg, false, StreamSelection::default()).job.video {
            VideoOut::Encode {
                encoder, preset, ..
            } => {
                assert_eq!(encoder, "libsvtav1");
                assert_eq!(preset, "6");
            }
            v => panic!("{v:?}"),
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn gpu_profile_uses_vaapi_av1() {
        let cfg = Config::default().resolve(Some("gpu"), None).unwrap();
        match p(&cfg, true, StreamSelection::default()).job.video {
            VideoOut::Encode {
                encoder,
                hw_device,
                filters,
                ..
            } => {
                assert_eq!(encoder, "av1_vaapi");
                assert_eq!(hw_device.as_deref(), Some("/dev/dri/renderD128"));
                assert_eq!(filters.len(), 1);
            }
            v => panic!("{v:?}"),
        }
    }

    #[test]
    fn no_passthrough_and_no_subtitles() {
        let mut cfg = Config::default();
        cfg.dvd.audio_passthrough = false;
        cfg.dvd.subtitle_mode = SubtitleMode::None;
        let pl = p(
            &cfg,
            false,
            StreamSelection {
                audio: Some(vec![1, 9]),
                subtitles: None,
            },
        );
        assert_eq!(pl.job.audio.len(), 1, "index hors limites ignoré");
        assert!(matches!(pl.job.audio[0].action, AudioAction::Encode { .. }));
        assert!(pl.job.subtitles.is_empty());
    }
}
