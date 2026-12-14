//! `discogre doctor` : vérification des dépendances système.

use discogre_process::which;

pub struct Check {
    pub name: &'static str,
    pub ok: bool,
    pub detail: String,
    /// Requis pour : "DVD", "CD", "DVD + CD".
    pub needed_for: &'static str,
    pub install: Vec<(&'static str, String)>,
}

/// Conseils d'installation : distributions Linux, ou paquet MSYS2 sous Windows.
fn hints(
    (arch, deb, fedora): (&'static str, &'static str, &'static str),
    msys2_pkg: &str,
) -> Vec<(&'static str, String)> {
    if cfg!(windows) {
        vec![(
            "Windows",
            format!(
                "inclus dans l'archive discogre ; sinon MSYS2 : pacman -S mingw-w64-ucrt-x86_64-{msys2_pkg}"
            ),
        )]
    } else {
        vec![
            ("Arch", arch.into()),
            ("Debian/Ubuntu", deb.into()),
            ("Fedora", fedora.into()),
        ]
    }
}

fn tool(
    name: &'static str,
    needed_for: &'static str,
    install: Vec<(&'static str, String)>,
) -> Check {
    let path = which(name);
    Check {
        name,
        ok: path.is_some(),
        detail: path
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "introuvable".into()),
        needed_for,
        install,
    }
}

/// `true` si une bibliothèque partagée est connue de l'éditeur de liens dynamique.
#[cfg(unix)]
fn has_shared_lib(soname_prefix: &str) -> bool {
    let from_ldconfig = std::process::Command::new("ldconfig")
        .arg("-p")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).contains(soname_prefix))
        .unwrap_or(false);
    from_ldconfig
        || [
            "/usr/lib",
            "/usr/lib64",
            "/usr/lib/x86_64-linux-gnu",
            "/usr/local/lib",
        ]
        .iter()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flat_map(|rd| rd.flatten())
        .any(|e| e.file_name().to_string_lossy().starts_with(soname_prefix))
}

#[cfg(unix)]
fn has_dvdcss() -> bool {
    has_shared_lib("libdvdcss.so")
}

/// libdvdcss est chargée dynamiquement par libdvdread : à côté de l'exe ou dans le `PATH`.
#[cfg(windows)]
fn has_dvdcss() -> bool {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()));
    let path = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .unwrap_or_default();
    exe_dir
        .into_iter()
        .chain(path)
        .any(|d| d.join("libdvdcss-2.dll").is_file())
}

pub fn checks() -> Vec<Check> {
    let mut v = Vec::new();
    let caps = discogre_encode::capabilities();
    let ffmpeg_ok = caps
        .as_ref()
        .is_some_and(|c| c.major.is_none_or(|m| m >= 9) && c.dvdvideo);
    v.push(Check {
        name: "ffmpeg",
        ok: ffmpeg_ok,
        detail: match &caps {
            None => "introuvable".into(),
            Some(c) => {
                let mut d = format!(
                    "version {}",
                    if c.version.is_empty() {
                        "?"
                    } else {
                        &c.version
                    }
                );
                if !c.dvdvideo {
                    d.push_str(" — démuxeur dvdvideo absent (compilé sans libdvdnav)");
                }
                if c.major.is_some_and(|m| m < 9) {
                    d.push_str(" — version 9.0 ou plus requise");
                }
                let enc: Vec<&str> = [
                    ("libx265", c.libx265),
                    ("libx264", c.libx264),
                    ("libsvtav1", c.libsvtav1),
                    ("libopus", c.libopus),
                    ("h264_vaapi", c.h264_vaapi),
                    ("hevc_vaapi", c.hevc_vaapi),
                    ("av1_vaapi", c.av1_vaapi),
                    ("h264_nvenc", c.h264_nvenc),
                    ("hevc_nvenc", c.hevc_nvenc),
                    ("av1_nvenc", c.av1_nvenc),
                ]
                .iter()
                .filter(|(_, ok)| *ok)
                .map(|(n, _)| *n)
                .collect();
                d.push_str(&format!(" ; encodeurs : {}", enc.join(", ")));
                d
            }
        },
        needed_for: "DVD + CD",
        install: hints(
            (
                "pacman -S ffmpeg",
                "apt install ffmpeg",
                "dnf install ffmpeg (RPM Fusion)",
            ),
            "ffmpeg",
        ),
    });
    let mut ffprobe = tool(
        "ffprobe",
        "DVD + CD",
        hints(
            (
                "pacman -S ffmpeg",
                "apt install ffmpeg",
                "dnf install ffmpeg (RPM Fusion)",
            ),
            "ffmpeg",
        ),
    );
    // ffprobe peut venir d'une autre installation que ffmpeg (PATH).
    if ffprobe.ok && discogre_encode::ffprobe_dvdvideo() == Some(false) {
        ffprobe.ok = false;
        ffprobe
            .detail
            .push_str(" — démuxeur dvdvideo absent (autre installation que ffmpeg ?)");
    }
    v.push(ffprobe);
    let dvdcss = has_dvdcss();
    v.push(Check {
        name: "libdvdcss",
        ok: dvdcss,
        detail: if dvdcss {
            "présente".into()
        } else {
            "absente — les DVD chiffrés (CSS) seront illisibles".into()
        },
        needed_for: "DVD",
        install: hints(
            (
                "pacman -S libdvdcss",
                "apt install libdvd-pkg && dpkg-reconfigure libdvd-pkg",
                "dnf install libdvdcss (RPM Fusion tainted)",
            ),
            "libdvdcss",
        ),
    });
    v.push(tool(
        "cd-paranoia",
        "CD",
        hints(
            (
                "pacman -S libcdio-paranoia",
                "apt install cd-paranoia",
                "dnf install libcdio-paranoia",
            ),
            "libcdio-paranoia",
        ),
    ));
    v.push(tool(
        "flac",
        "CD",
        hints(
            ("pacman -S flac", "apt install flac", "dnf install flac"),
            "flac",
        ),
    ));
    v.push(tool(
        "metaflac",
        "CD",
        hints(
            ("pacman -S flac", "apt install flac", "dnf install flac"),
            "flac",
        ),
    ));
    v
}

/// Affiche le rapport ; retourne `true` si tout est présent.
pub fn report() -> bool {
    let checks = checks();
    for c in &checks {
        let mark = if c.ok { "✓" } else { "✗" };
        println!("{mark} {:<12} {}  [{}]", c.name, c.detail, c.needed_for);
        if !c.ok {
            for (distro, cmd) in &c.install {
                println!("    {distro:<14} {cmd}");
            }
        }
    }
    checks.iter().all(|c| c.ok)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_hints_match_platform() {
        let h = hints(
            ("pacman -S flac", "apt install flac", "dnf install flac"),
            "flac",
        );
        if cfg!(windows) {
            assert_eq!(h.len(), 1);
            assert!(h[0].1.contains("mingw-w64-ucrt-x86_64-flac"));
        } else {
            assert_eq!(
                h.iter().map(|x| x.0).collect::<Vec<_>>(),
                ["Arch", "Debian/Ubuntu", "Fedora"]
            );
            assert_eq!(h[0].1, "pacman -S flac");
        }
    }
}
