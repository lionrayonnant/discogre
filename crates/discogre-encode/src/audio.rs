//! Arguments d'encodage audio (CD) : `flac` et Opus via ffmpeg.

use std::path::Path;

/// `flac -N --verify` avec tags Vorbis et pochette intégrée.
pub fn flac_args(
    input: &Path,
    output: &Path,
    level: u8,
    tags: &[(String, String)],
    picture: Option<&Path>,
) -> Vec<String> {
    let mut a = vec![
        format!("-{}", level.min(8)),
        "--verify".into(),
        "--silent".into(),
        "--force".into(),
        "-o".into(),
        output.to_string_lossy().into_owned(),
    ];
    for (k, v) in tags {
        a.push("-T".into());
        a.push(format!("{k}={v}"));
    }
    if let Some(p) = picture {
        // Forme complète « type|mime|desc|dims|fichier » : le chemin peut contenir des `|`.
        a.push(format!("--picture=3|image/jpeg|||{}", p.to_string_lossy()));
    }
    a.push(input.to_string_lossy().into_owned());
    a
}

/// Arguments ffmpeg pour un Opus tagué.
pub fn opus_args(
    input: &Path,
    output: &Path,
    bitrate_kbps: u32,
    tags: &[(String, String)],
) -> Vec<String> {
    let mut a = vec![
        "-i".to_string(),
        input.to_string_lossy().into_owned(),
        "-map_metadata".into(),
        "-1".into(),
        "-c:a".into(),
        "libopus".into(),
        "-b:a".into(),
        format!("{bitrate_kbps}k"),
    ];
    for (k, v) in tags {
        a.push("-metadata".into());
        a.push(format!("{k}={v}"));
    }
    a.extend([
        "-f".into(),
        "opus".into(),
        output.to_string_lossy().into_owned(),
    ]);
    a
}

#[cfg(test)]
mod tests {
    use super::*;
    use discogre_process::CancelToken;

    fn tags() -> Vec<(String, String)> {
        vec![
            ("TITLE".into(), "A = B".into()),
            ("TRACKNUMBER".into(), "3".into()),
        ]
    }

    #[test]
    fn flac_args_shape() {
        let a = flac_args(
            Path::new("/t/in.wav"),
            Path::new("/t/o.flac"),
            8,
            &tags(),
            Some(Path::new("/t/c.jpg")),
        );
        assert_eq!(
            a.join(" "),
            "-8 --verify --silent --force -o /t/o.flac -T TITLE=A = B -T TRACKNUMBER=3 --picture=3|image/jpeg|||/t/c.jpg /t/in.wav"
        );
    }

    /// Encode un WAV réel et relit les tags (nécessite flac et metaflac).
    #[test]
    fn flac_roundtrip_tags() {
        let dir = std::env::temp_dir().join(format!("discogre-flac-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let wav = dir.join("in.wav");
        let st = discogre_process::command("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "sine=duration=1:sample_rate=44100",
                "-ac",
                "2",
                "-c:a",
                "pcm_s16le",
            ])
            .arg(&wav)
            .status()
            .unwrap();
        assert!(st.success());
        let out = dir.join("o.flac");
        crate::run_tool(
            discogre_process::command("flac").args(flac_args(&wav, &out, 5, &tags(), None)),
            &CancelToken::new(),
        )
        .unwrap();
        let export = discogre_process::command("metaflac")
            .arg("--export-tags-to=-")
            .arg(&out)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&export.stdout);
        assert!(text.contains("TITLE=A = B"), "{text}");
        assert!(text.contains("TRACKNUMBER=3"), "{text}");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
