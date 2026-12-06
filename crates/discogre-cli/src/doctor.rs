//! `discogre doctor` : vérification des dépendances système.

use discogre_process::which;

pub struct Check {
    pub name: &'static str,
    pub ok: bool,
    pub detail: String,
    /// Requis pour : "DVD", "CD", "DVD + CD".
    pub needed_for: &'static str,
    pub install: [(&'static str, &'static str); 3],
}

fn hints(
    arch: &'static str,
    deb: &'static str,
    fedora: &'static str,
) -> [(&'static str, &'static str); 3] {
    [("Arch", arch), ("Debian/Ubuntu", deb), ("Fedora", fedora)]
}

fn tool(
    name: &'static str,
    needed_for: &'static str,
    install: [(&'static str, &'static str); 3],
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

/// libdvdcss présente : DLL à côté de l'exécutable ou dans le `PATH` sous Windows
/// (la libdvdread de vcpkg est liée à `dvdcss-2.dll`).
#[cfg(windows)]
fn has_dvdcss() -> bool {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(std::path::Path::to_path_buf));
    let path = std::env::var_os("PATH").unwrap_or_default();
    exe_dir
        .into_iter()
        .chain(std::env::split_paths(&path))
        .any(|d| {
            ["dvdcss-2.dll", "libdvdcss-2.dll"]
                .iter()
                .any(|n| d.join(n).is_file())
        })
}

#[cfg(unix)]
fn has_dvdcss() -> bool {
    has_shared_lib("libdvdcss.so")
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
            "pacman -S ffmpeg",
            "apt install ffmpeg",
            "dnf install ffmpeg (RPM Fusion)",
        ),
    });
    let mut ffprobe = tool(
        "ffprobe",
        "DVD + CD",
        hints(
            "pacman -S ffmpeg",
            "apt install ffmpeg",
            "dnf install ffmpeg (RPM Fusion)",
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
            "pacman -S libdvdcss",
            "apt install libdvd-pkg && dpkg-reconfigure libdvd-pkg",
            "dnf install libdvdcss (RPM Fusion tainted)",
        ),
    });
    v.push(tool(
        "cd-paranoia",
        "CD",
        hints(
            "pacman -S libcdio-paranoia",
            "apt install cd-paranoia",
            "dnf install libcdio-paranoia",
        ),
    ));
    v.push(tool(
        "flac",
        "CD",
        hints("pacman -S flac", "apt install flac", "dnf install flac"),
    ));
    v.push(tool(
        "metaflac",
        "CD",
        hints("pacman -S flac", "apt install flac", "dnf install flac"),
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
            for (distro, cmd) in c.install {
                println!("    {distro:<14} {cmd}");
            }
        }
    }
    checks.iter().all(|c| c.ok)
}
