//! Lecture des propriétés udev d'un lecteur optique (`/run/udev/data/b<maj>:<min>`).

use crate::DiscType;
use std::collections::HashMap;

/// Propriétés `E:CLE=valeur` d'un fichier de base udev.
pub fn parse(content: &str) -> HashMap<String, String> {
    content
        .lines()
        .filter_map(|l| l.strip_prefix("E:"))
        .filter_map(|kv| kv.split_once('='))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn flag(props: &HashMap<String, String>, key: &str) -> bool {
    props.get(key).is_some_and(|v| v == "1")
}

fn count(props: &HashMap<String, String>, key: &str) -> u32 {
    props.get(key).and_then(|v| v.parse().ok()).unwrap_or(0)
}

/// Type de disque d'après udev, `None` si udev ne signale aucun média.
pub fn classify(props: &HashMap<String, String>) -> Option<DiscType> {
    if !flag(props, "ID_CDROM_MEDIA") {
        return None;
    }
    let is_bd = props.keys().any(|k| k.starts_with("ID_CDROM_MEDIA_BD"));
    let is_dvd = props
        .keys()
        .any(|k| k.starts_with("ID_CDROM_MEDIA_DVD") || k.starts_with("ID_CDROM_MEDIA_HDDVD"));
    let audio = count(props, "ID_CDROM_MEDIA_TRACK_COUNT_AUDIO");
    let data = count(props, "ID_CDROM_MEDIA_TRACK_COUNT_DATA");
    Some(if is_bd {
        DiscType::BluRay
    } else if is_dvd {
        // La présence de VIDEO_TS est vérifiée ensuite par discogre-dvd.
        DiscType::DvdVideo
    } else if audio > 0 && data == 0 {
        DiscType::CdAudio
    } else if audio > 0 {
        DiscType::CdMixed
    } else {
        DiscType::DataDisc
    })
}

/// Label du volume (`ID_FS_LABEL`), si présent.
pub fn label(props: &HashMap<String, String>) -> Option<String> {
    props
        .get("ID_FS_LABEL")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DVD: &str = "S:cdrom\nE:ID_CDROM=1\nE:ID_CDROM_MEDIA=1\nE:ID_CDROM_MEDIA_DVD=1\nE:ID_CDROM_MEDIA_TRACK_COUNT_DATA=1\nE:ID_FS_LABEL=ALIEN_PAL\nG:systemd\n";
    const CD: &str = "E:ID_CDROM_MEDIA=1\nE:ID_CDROM_MEDIA_CD=1\nE:ID_CDROM_MEDIA_TRACK_COUNT_AUDIO=12\nE:ID_CDROM_MEDIA_TRACK_COUNT=12\n";
    const MIXED: &str = "E:ID_CDROM_MEDIA=1\nE:ID_CDROM_MEDIA_CD=1\nE:ID_CDROM_MEDIA_TRACK_COUNT_AUDIO=10\nE:ID_CDROM_MEDIA_TRACK_COUNT_DATA=1\n";
    const BD: &str = "E:ID_CDROM_MEDIA=1\nE:ID_CDROM_MEDIA_BD=1\nE:ID_FS_LABEL=MOVIE\n";
    const EMPTY: &str = "E:ID_CDROM=1\nE:ID_CDROM_DVD=1\nE:ID_CDROM_BD=1\n";
    const DATA: &str =
        "E:ID_CDROM_MEDIA=1\nE:ID_CDROM_MEDIA_CD_R=1\nE:ID_CDROM_MEDIA_TRACK_COUNT_DATA=1\n";

    #[test]
    fn classifies_media() {
        assert_eq!(classify(&parse(DVD)), Some(DiscType::DvdVideo));
        assert_eq!(classify(&parse(CD)), Some(DiscType::CdAudio));
        assert_eq!(classify(&parse(MIXED)), Some(DiscType::CdMixed));
        assert_eq!(classify(&parse(BD)), Some(DiscType::BluRay));
        assert_eq!(classify(&parse(DATA)), Some(DiscType::DataDisc));
        // Capacités du lecteur (ID_CDROM_DVD) sans média : rien.
        assert_eq!(classify(&parse(EMPTY)), None);
    }

    #[test]
    fn reads_label() {
        assert_eq!(label(&parse(DVD)).as_deref(), Some("ALIEN_PAL"));
        assert_eq!(label(&parse(CD)), None);
    }
}
