//! Construction des arguments ffmpeg d'un encodage vidéo (spec §5.3, étape 2).

use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq)]
pub enum VideoOut {
    /// Copie du flux d'origine.
    Copy,
    Encode {
        /// `libx265`, `libx264`, `libsvtav1`, ou `*_vaapi` avec `hw_device`.
        encoder: String,
        /// CRF en logiciel ; QP (`-qp`) ou qindex AV1 (`-global_quality`) en VAAPI.
        crf: u8,
        /// Preset x26x (`medium`…) ou numérique SVT-AV1 ; ignoré en VAAPI.
        preset: String,
        ten_bit: bool,
        /// Chaîne de filtres `-vf` (désentrelacement…).
        filters: Vec<String>,
        /// Périphérique VAAPI (`/dev/dri/renderD128`) : encodage GPU.
        hw_device: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum AudioAction {
    Copy,
    Encode {
        encoder: String,
        /// `None` pour un codec sans perte (FLAC).
        bitrate_kbps: Option<u32>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct AudioOut {
    /// Index parmi les pistes audio de l'entrée (`0:a:N`).
    pub input: usize,
    pub action: AudioAction,
    pub default: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SubtitleOut {
    /// Index parmi les sous-titres de l'entrée (`0:s:N`).
    pub input: usize,
    pub default: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VideoJob {
    pub input: PathBuf,
    pub output: PathBuf,
    pub video: VideoOut,
    pub audio: Vec<AudioOut>,
    pub subtitles: Vec<SubtitleOut>,
    /// Muxer ffmpeg (`matroska`, `mp4`).
    pub format: String,
    pub metadata: Vec<(String, String)>,
    /// 0 = automatique.
    pub threads: u32,
}

impl VideoJob {
    /// Nombre de flux attendus dans la sortie.
    pub fn output_stream_count(&self) -> usize {
        1 + self.audio.len() + self.subtitles.len()
    }

    pub fn args(&self) -> Vec<String> {
        let mut a: Vec<String> = Vec::new();
        let push =
            |v: &mut Vec<String>, items: &[&str]| v.extend(items.iter().map(|s| s.to_string()));
        if let VideoOut::Encode {
            hw_device: Some(dev),
            ..
        } = &self.video
        {
            a.push("-vaapi_device".into());
            a.push(dev.clone());
        }
        a.push("-i".into());
        a.push(self.input.to_string_lossy().into_owned());
        push(&mut a, &["-map", "0:v:0"]);
        for au in &self.audio {
            a.push("-map".into());
            a.push(format!("0:a:{}", au.input));
        }
        for s in &self.subtitles {
            a.push("-map".into());
            a.push(format!("0:s:{}", s.input));
        }
        push(&mut a, &["-map_chapters", "0"]);

        match &self.video {
            VideoOut::Copy => push(&mut a, &["-c:v", "copy"]),
            VideoOut::Encode {
                encoder,
                crf,
                preset: _,
                ten_bit,
                filters,
                hw_device: Some(_),
            } => {
                // Filtres sur le CPU, puis envoi des images au GPU.
                let mut f = filters.clone();
                f.push(format!("format={}", if *ten_bit { "p010" } else { "nv12" }));
                f.push("hwupload".into());
                a.push("-vf".into());
                a.push(f.join(","));
                a.push("-c:v".into());
                a.push(encoder.clone());
                push(&mut a, &["-rc_mode", "CQP"]);
                if encoder == "av1_vaapi" {
                    a.push("-global_quality".into());
                    a.push((u32::from(*crf) * 4).min(255).to_string());
                } else {
                    a.push("-qp".into());
                    a.push(crf.to_string());
                }
                if *ten_bit && encoder == "hevc_vaapi" {
                    push(&mut a, &["-profile:v", "main10"]);
                }
            }
            // NVENC (NVIDIA) : filtres sur le CPU, qualité constante (`-cq`).
            VideoOut::Encode {
                encoder,
                crf,
                preset,
                ten_bit,
                filters,
                hw_device: None,
            } if encoder.ends_with("_nvenc") => {
                if !filters.is_empty() {
                    a.push("-vf".into());
                    a.push(filters.join(","));
                }
                a.push("-c:v".into());
                a.push(encoder.clone());
                a.push("-preset".into());
                a.push(preset.clone());
                push(&mut a, &["-tune", "hq", "-rc", "vbr", "-cq"]);
                a.push(crf.to_string());
                push(&mut a, &["-b:v", "0"]);
                // h264_nvenc n'encode pas en 10 bits sur la plupart des cartes.
                let ten = *ten_bit && encoder != "h264_nvenc";
                a.push("-pix_fmt".into());
                a.push(if ten { "p010le" } else { "yuv420p" }.into());
                if ten && encoder == "hevc_nvenc" {
                    push(&mut a, &["-profile:v", "main10"]);
                }
            }
            VideoOut::Encode {
                encoder,
                crf,
                preset,
                ten_bit,
                filters,
                hw_device: None,
            } => {
                if !filters.is_empty() {
                    a.push("-vf".into());
                    a.push(filters.join(","));
                }
                a.push("-c:v".into());
                a.push(encoder.clone());
                a.push("-crf".into());
                a.push(crf.to_string());
                a.push("-preset".into());
                a.push(preset.clone());
                a.push("-pix_fmt".into());
                a.push(if *ten_bit { "yuv420p10le" } else { "yuv420p" }.into());
                if encoder == "libx265" {
                    push(&mut a, &["-x265-params", "log-level=error"]);
                }
            }
        }

        for (k, au) in self.audio.iter().enumerate() {
            match &au.action {
                AudioAction::Copy => {
                    a.push(format!("-c:a:{k}"));
                    a.push("copy".into());
                }
                AudioAction::Encode {
                    encoder,
                    bitrate_kbps,
                } => {
                    a.push(format!("-c:a:{k}"));
                    a.push(encoder.clone());
                    if let Some(b) = bitrate_kbps {
                        a.push(format!("-b:a:{k}"));
                        a.push(format!("{b}k"));
                    }
                }
            }
            a.push(format!("-disposition:a:{k}"));
            a.push(if au.default { "default" } else { "0" }.into());
        }
        if !self.subtitles.is_empty() {
            push(&mut a, &["-c:s", "copy"]);
        }
        for (k, s) in self.subtitles.iter().enumerate() {
            a.push(format!("-disposition:s:{k}"));
            a.push(if s.default { "default" } else { "0" }.into());
        }
        for (k, v) in &self.metadata {
            a.push("-metadata".into());
            a.push(format!("{k}={v}"));
        }
        if self.threads > 0 {
            a.push("-threads".into());
            a.push(self.threads.to_string());
        }
        push(&mut a, &["-max_muxing_queue_size", "4096", "-f"]);
        a.push(self.format.clone());
        a.push(self.output.to_string_lossy().into_owned());
        a
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(video: VideoOut) -> VideoJob {
        VideoJob {
            input: "/t/in.mkv".into(),
            output: "/t/out.mkv".into(),
            video,
            audio: vec![
                AudioOut {
                    input: 0,
                    action: AudioAction::Copy,
                    default: true,
                },
                AudioOut {
                    input: 2,
                    action: AudioAction::Encode {
                        encoder: "flac".into(),
                        bitrate_kbps: None,
                    },
                    default: false,
                },
            ],
            subtitles: vec![SubtitleOut {
                input: 1,
                default: false,
            }],
            format: "matroska".into(),
            metadata: vec![("title".into(), "Alien".into())],
            threads: 0,
        }
    }

    #[test]
    fn x265_ten_bit_with_deinterlace() {
        let j = job(VideoOut::Encode {
            encoder: "libx265".into(),
            crf: 20,
            preset: "medium".into(),
            ten_bit: true,
            filters: vec!["bwdif=mode=send_frame:deint=interlaced".into()],
            hw_device: None,
        });
        assert_eq!(
            j.args().join(" "),
            "-i /t/in.mkv -map 0:v:0 -map 0:a:0 -map 0:a:2 -map 0:s:1 -map_chapters 0 \
             -vf bwdif=mode=send_frame:deint=interlaced -c:v libx265 -crf 20 -preset medium \
             -pix_fmt yuv420p10le -x265-params log-level=error \
             -c:a:0 copy -disposition:a:0 default -c:a:1 flac -disposition:a:1 0 \
             -c:s copy -disposition:s:0 0 -metadata title=Alien \
             -max_muxing_queue_size 4096 -f matroska /t/out.mkv"
        );
        assert_eq!(j.output_stream_count(), 4);
    }

    #[test]
    fn vaapi_av1_uploads_frames_and_maps_quality() {
        let j = job(VideoOut::Encode {
            encoder: "av1_vaapi".into(),
            crf: 25,
            preset: "6".into(),
            ten_bit: false,
            filters: vec!["bwdif=mode=send_frame:deint=interlaced".into()],
            hw_device: Some("/dev/dri/renderD128".into()),
        });
        let s = j.args().join(" ");
        assert!(
            s.starts_with("-vaapi_device /dev/dri/renderD128 -i /t/in.mkv "),
            "{s}"
        );
        assert!(s.contains(
            "-vf bwdif=mode=send_frame:deint=interlaced,format=nv12,hwupload \
             -c:v av1_vaapi -rc_mode CQP -global_quality 100 -c:a:0"
        ));
        assert!(!s.contains("-preset") && !s.contains("-pix_fmt") && !s.contains("-crf"));
    }

    #[test]
    fn nvenc_hevc_uses_constant_quality() {
        let j = job(VideoOut::Encode {
            encoder: "hevc_nvenc".into(),
            crf: 24,
            preset: "p5".into(),
            ten_bit: true,
            filters: vec!["bwdif=mode=send_frame:deint=interlaced".into()],
            hw_device: None,
        });
        let s = j.args().join(" ");
        assert!(s.starts_with("-i /t/in.mkv "), "{s}");
        assert!(s.contains(
            "-vf bwdif=mode=send_frame:deint=interlaced -c:v hevc_nvenc -preset p5 \
             -tune hq -rc vbr -cq 24 -b:v 0 -pix_fmt p010le -profile:v main10 -c:a:0"
        ));
        assert!(!s.contains("-crf") && !s.contains("x265-params"));
    }

    #[test]
    fn nvenc_h264_stays_eight_bit() {
        let j = job(VideoOut::Encode {
            encoder: "h264_nvenc".into(),
            crf: 22,
            preset: "p3".into(),
            ten_bit: true,
            filters: vec![],
            hw_device: None,
        });
        let s = j.args().join(" ");
        assert!(
            s.contains("-pix_fmt yuv420p ") && !s.contains("main10"),
            "{s}"
        );
    }

    #[test]
    fn vaapi_hevc_ten_bit_uses_qp_and_main10() {
        let j = job(VideoOut::Encode {
            encoder: "hevc_vaapi".into(),
            crf: 24,
            preset: "medium".into(),
            ten_bit: true,
            filters: vec![],
            hw_device: Some("/dev/dri/renderD129".into()),
        });
        let s = j.args().join(" ");
        assert!(s.contains(
            "-vf format=p010,hwupload -c:v hevc_vaapi -rc_mode CQP -qp 24 -profile:v main10"
        ));
    }

    #[test]
    fn copy_video_and_transcoded_audio_with_bitrate() {
        let mut j = job(VideoOut::Copy);
        j.audio = vec![AudioOut {
            input: 0,
            action: AudioAction::Encode {
                encoder: "aac".into(),
                bitrate_kbps: Some(256),
            },
            default: true,
        }];
        j.subtitles.clear();
        j.threads = 4;
        j.format = "mp4".into();
        let s = j.args().join(" ");
        assert!(s.contains("-c:v copy"));
        assert!(s.contains("-c:a:0 aac -b:a:0 256k"));
        assert!(!s.contains("-c:s"));
        assert!(s.contains("-threads 4"));
        assert!(s.ends_with("-f mp4 /t/out.mkv"));
    }
}
