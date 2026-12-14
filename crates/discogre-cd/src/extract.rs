//! Extraction d'une piste via cd-paranoia.

use crate::{CdError, Track};
use discogre_process::{CancelToken, ProcessError, Stream};
use std::path::Path;

/// Mots de 16 bits par secteur audio (2352 octets).
const WORDS_PER_SECTOR: u64 = 1176;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Paranoia {
    Full,
    Overlap,
    Disable,
}

/// Bilan d'une extraction : incidents signalés par cd-paranoia.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExtractReport {
    /// Secteurs abandonnés (`skip`) : données probablement altérées.
    pub skips: u32,
    /// Rayures détectées/réparées.
    pub scratches: u32,
    /// Corrections et instabilités (`jitter`, `drift`…).
    pub corrections: u32,
}

pub fn args(
    device: &Path,
    read_offset: i32,
    mode: Paranoia,
    track: u32,
    output: &Path,
) -> Vec<String> {
    let mut a = vec![
        "-d".to_string(),
        cdio_source(device),
        "-O".into(),
        read_offset.to_string(),
    ];
    match mode {
        Paranoia::Full => {}
        Paranoia::Overlap => a.push("-Y".into()),
        Paranoia::Disable => a.push("-Z".into()),
    }
    a.extend([
        "-e".into(),
        "-w".into(),
        track.to_string(),
        output.to_string_lossy().into_owned(),
    ]);
    a
}

/// Source passée à libcdio. Son pilote bincue cherche le BIN d'un CUE dans le
/// dossier du CUE en ne reconnaissant que `/` comme séparateur : sous Windows,
/// un chemin d'image `C:\…\disc.cue` est donc converti en `C:/…/disc.cue`
/// (accepté par Win32). Les chemins de périphérique `\\.\` et `\\?\` restent intacts.
fn cdio_source(device: &Path) -> String {
    let s = device.to_string_lossy();
    if cfg!(windows) && !s.starts_with(r"\\.\") && !s.starts_with(r"\\?\") {
        s.replace('\\', "/")
    } else {
        s.into_owned()
    }
}

/// (dossier, nom relatif) : cd-paranoia reçoit un nom ASCII court, le chemin
/// éventuellement accentué passe par le répertoire courant du processus.
fn split_output(output: &Path) -> (Option<&Path>, &Path) {
    match (output.parent(), output.file_name()) {
        (Some(dir), Some(name)) if !dir.as_os_str().is_empty() => (Some(dir), Path::new(name)),
        _ => (None, output),
    }
}

/// Ligne `##: <code> [<fonction>] @ <position en mots>`.
pub fn parse_progress(line: &str) -> Option<(String, u64)> {
    let rest = line.strip_prefix("##:")?;
    let open = rest.find('[')?;
    let close = rest[open..].find(']')? + open;
    let func = rest[open + 1..close].to_string();
    let pos = rest[close + 1..]
        .trim()
        .strip_prefix('@')?
        .trim()
        .parse()
        .ok()?;
    Some((func, pos))
}

/// Extrait `track` vers `output` (WAV). `on_progress(secteurs lus, total)`.
pub fn extract_track(
    device: &Path,
    track: &Track,
    read_offset: i32,
    mode: Paranoia,
    output: &Path,
    cancel: &CancelToken,
    mut on_progress: impl FnMut(u64, u64),
) -> Result<ExtractReport, CdError> {
    let (dir, name) = split_output(output);
    let mut cmd = discogre_process::command("cd-paranoia");
    if let Some(dir) = dir {
        cmd.current_dir(dir);
    }
    cmd.args(args(device, read_offset, mode, track.number, name));
    let total = u64::from(track.sector_count());
    let start = u64::from(track.start_lba);
    let mut report = ExtractReport::default();
    let mut last_sector = 0;
    let result = discogre_process::run(&mut cmd, cancel, |stream, line| {
        if stream != Stream::Stderr {
            return;
        }
        let Some((func, pos)) = parse_progress(line) else {
            return;
        };
        match func.as_str() {
            "skip" => report.skips += 1,
            "scratch" | "scratch repair" => report.scratches += 1,
            "jitter" | "drift" | "correction" | "dropped" | "duped" => report.corrections += 1,
            _ => {}
        }
        let sector = (pos / WORDS_PER_SECTOR).saturating_sub(start).min(total);
        if sector > last_sector {
            last_sector = sector;
            on_progress(sector, total);
        }
    });
    match result {
        Ok(_) => Ok(report),
        Err(ProcessError::Cancelled) => Err(CdError::Cancelled),
        Err(ProcessError::NotFound(p)) => Err(CdError::ToolMissing(p)),
        Err(e) => Err(CdError::ReadError {
            track: track.number,
            message: e.to_string(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_args() {
        let a = args(
            Path::new("/dev/sr0"),
            6,
            Paranoia::Overlap,
            3,
            Path::new("/t/03.wav"),
        );
        assert_eq!(a.join(" "), "-d /dev/sr0 -O 6 -Y -e -w 3 /t/03.wav");
        let a = args(
            Path::new("/dev/sr0"),
            -30,
            Paranoia::Full,
            1,
            Path::new("x.wav"),
        );
        assert_eq!(a.join(" "), "-d /dev/sr0 -O -30 -e -w 1 x.wav");
    }

    #[cfg(windows)]
    #[test]
    fn image_paths_use_forward_slashes_for_libcdio() {
        let dev = |d: &str| args(Path::new(d), 0, Paranoia::Full, 1, Path::new("x.wav"))[1].clone();
        assert_eq!(dev(r"C:\Users\Léa\disc.cue"), "C:/Users/Léa/disc.cue");
        assert_eq!(dev("D:"), "D:");
        assert_eq!(dev(r"\\.\D:"), r"\\.\D:");
    }

    #[test]
    fn output_is_split_into_dir_and_relative_name() {
        let p = Path::new("/tmp/Léa/cache/03.wav");
        assert_eq!(
            split_output(p),
            (Some(Path::new("/tmp/Léa/cache")), Path::new("03.wav"))
        );
        assert_eq!(
            split_output(Path::new("03.wav")),
            (None, Path::new("03.wav"))
        );
    }

    #[test]
    fn parses_progress_lines() {
        assert_eq!(
            parse_progress("##: 0 [read] @ 176400"),
            Some(("read".into(), 176400))
        );
        assert_eq!(
            parse_progress("##: 6 [skip] @ 1176"),
            Some(("skip".into(), 1176))
        );
        assert_eq!(
            parse_progress("##: -2 [wrote] @ 2352"),
            Some(("wrote".into(), 2352))
        );
        assert_eq!(
            parse_progress("##: 5 [scratch repair] @ 10"),
            Some(("scratch repair".into(), 10))
        );
        assert_eq!(parse_progress("Ripping from sector 0"), None);
    }
}
