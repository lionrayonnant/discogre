use std::path::PathBuf;

#[derive(Debug, Clone, serde::Serialize)]
pub struct OpticalDrive {
    pub path: PathBuf,
    pub vendor: String,
    pub model: String,
}

impl OpticalDrive {
    /// Lecteurs de type CD-ROM, de `A:` à `Z:`.
    #[cfg(windows)]
    pub fn scan() -> Vec<Self> {
        ('A'..='Z')
            .filter(|&l| crate::ioctl::is_optical_letter(l))
            .map(|l| {
                let path = PathBuf::from(format!("{l}:"));
                let (vendor, model) = crate::ioctl::open(&path)
                    .ok()
                    .and_then(|f| crate::ioctl::vendor_model(&f))
                    .unwrap_or_default();
                Self {
                    path,
                    vendor,
                    model,
                }
            })
            .collect()
    }

    #[cfg(unix)]
    pub fn scan() -> Vec<Self> {
        use std::path::Path;
        let mut drives = Vec::new();
        let sr_glob = Path::new("/sys/class/block");
        if let Ok(entries) = std::fs::read_dir(sr_glob) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let name_str = name.to_string_lossy();
                if name_str.starts_with("sr") {
                    let dev_path = PathBuf::from(format!("/dev/{name_str}"));
                    let vendor = std::fs::read_to_string(entry.path().join("device/vendor"))
                        .unwrap_or_default()
                        .trim()
                        .to_string();
                    let model = std::fs::read_to_string(entry.path().join("device/model"))
                        .unwrap_or_default()
                        .trim()
                        .to_string();
                    drives.push(Self {
                        path: dev_path,
                        vendor,
                        model,
                    });
                }
            }
        }
        drives.sort_by(|a, b| a.path.cmp(&b.path));
        drives
    }
}
