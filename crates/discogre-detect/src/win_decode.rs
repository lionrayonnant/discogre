//! Décodage pur des structures Win32 des lecteurs optiques.

use crate::DiscType;

/// Profil MMC courant (`GET_CONFIGURATION_HEADER.CurrentProfile`).
pub fn classify_profile(profile: u16) -> Option<DiscType> {
    match profile {
        // DVD-ROM, ±R, ±RW, DL… : provisoire, discogre-dvd confirme VIDEO_TS.
        0x0010..=0x001B | 0x002A | 0x002B => Some(DiscType::DvdVideo),
        0x0040..=0x0043 => Some(DiscType::BluRay),
        _ => None,
    }
}

pub fn classify_toc(audio: usize, data: usize) -> DiscType {
    match (audio, data) {
        (0, 0) => DiscType::Unknown,
        (_, 0) => DiscType::CdAudio,
        (0, _) => DiscType::DataDisc,
        _ => DiscType::CdMixed,
    }
}

/// Nombre de pistes (audio, données) d'un `CDROM_TOC` brut.
pub fn toc_counts(buf: &[u8]) -> Option<(usize, usize)> {
    let (first, last) = (*buf.get(2)?, *buf.get(3)?);
    if first == 0 || last < first {
        return None;
    }
    let mut counts = (0, 0);
    for i in 0..=usize::from(last - first) {
        // Control = quartet bas de l'octet 1 (inverse de Linux).
        let ctrl = buf.get(4 + i * 8 + 1)? & 0x0F;
        if ctrl & 0x04 != 0 {
            counts.1 += 1;
        } else {
            counts.0 += 1;
        }
    }
    Some(counts)
}

/// (vendor, produit) d'un `STORAGE_DEVICE_DESCRIPTOR`.
pub fn descriptor_strings(buf: &[u8]) -> (String, String) {
    let at = |field: usize| -> String {
        let Some(raw) = buf.get(field..field + 4) else {
            return String::new();
        };
        let off = u32::from_le_bytes(raw.try_into().unwrap()) as usize;
        if off == 0 || off >= buf.len() {
            return String::new();
        }
        let end = buf[off..]
            .iter()
            .position(|&b| b == 0)
            .map_or(buf.len(), |p| off + p);
        String::from_utf8_lossy(&buf[off..end]).trim().to_string()
    };
    (at(12), at(16))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DiscType;

    #[test]
    fn profiles() {
        assert_eq!(classify_profile(0x0010), Some(DiscType::DvdVideo));
        assert_eq!(classify_profile(0x001B), Some(DiscType::DvdVideo));
        assert_eq!(classify_profile(0x002B), Some(DiscType::DvdVideo));
        assert_eq!(classify_profile(0x0020), None);
        assert_eq!(classify_profile(0x0040), Some(DiscType::BluRay));
        assert_eq!(classify_profile(0x0008), None); // CD : la TOC tranche
        assert_eq!(classify_profile(0x0000), None);
    }

    #[test]
    fn toc_classification() {
        assert_eq!(classify_toc(12, 0), DiscType::CdAudio);
        assert_eq!(classify_toc(10, 1), DiscType::CdMixed);
        assert_eq!(classify_toc(0, 1), DiscType::DataDisc);
        assert_eq!(classify_toc(0, 0), DiscType::Unknown);
    }

    #[test]
    fn toc_counts_reads_low_control_nibble() {
        // en-tête (Length, First=1, Last=3) + 3 pistes + lead-out ; Adr=1 en quartet haut.
        let mut b = vec![0u8, 0, 1, 3];
        for (n, ctrl) in [(1u8, 0x00u8), (2, 0x00), (3, 0x04), (0xAA, 0x00)] {
            b.extend([0, 0x10 | ctrl, n, 0, 0, 0, 2, 0]);
        }
        assert_eq!(toc_counts(&b), Some((2, 1)));
        assert_eq!(toc_counts(&[0, 0]), None);
        assert_eq!(toc_counts(&[0, 0, 1, 3, 0]), None); // tronqué
    }

    #[test]
    fn descriptor_vendor_product() {
        let mut b = vec![0u8; 64];
        b[12..16].copy_from_slice(&40u32.to_le_bytes());
        b[16..20].copy_from_slice(&48u32.to_le_bytes());
        b[40..47].copy_from_slice(b"HL-DT-S");
        b[48..55].copy_from_slice(b"BH16NS4");
        assert_eq!(descriptor_strings(&b), ("HL-DT-S".into(), "BH16NS4".into()));
        assert_eq!(
            descriptor_strings(&[0u8; 8]),
            (String::new(), String::new())
        );
    }
}
