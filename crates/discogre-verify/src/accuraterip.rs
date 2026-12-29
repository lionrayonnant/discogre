//! AccurateRip : sommes v1/v2 et comparaison avec la base dBAR.

use crate::{VerifyError, VerifyResult, VerifyStatus};
use std::ops::RangeInclusive;
use std::time::Duration;

/// Trames stéréo par secteur.
const FRAMES_PER_SECTOR: u32 = 588;
/// Secteurs ignorés au début de la première piste et à la fin de la dernière.
const SKIP_SECTORS: u32 = 5;

/// Sommes AccurateRip v1 et v2 d'une piste, calculées au fil de sa lecture.
///
/// Chaque trame (gauche dans les 16 bits faibles) est multipliée par son rang
/// sur 64 bits. v1 additionne les moitiés basses des produits, v2 y ajoute les
/// moitiés hautes.
#[derive(Debug, Clone)]
pub struct ArSums {
    /// Rang de la prochaine trame (à partir de 1).
    rank: u64,
    /// Rangs pris en compte.
    checked: RangeInclusive<u64>,
    low: u32,
    high: u32,
}

impl ArSums {
    /// `position` : rang de la piste parmi les `total_tracks` pistes audio
    /// (1…) ; `frames` : nombre de trames de la piste.
    pub fn new(position: u32, total_tracks: u32, frames: u64) -> Self {
        let skip = u64::from(SKIP_SECTORS * FRAMES_PER_SECTOR);
        let first = if position == 1 { skip } else { 1 };
        let last = if position == total_tracks {
            frames.saturating_sub(skip)
        } else {
            frames
        };
        Self {
            rank: 1,
            checked: first..=last,
            low: 0,
            high: 0,
        }
    }

    /// Ajoute les trames suivantes ; `pcm` en contient un nombre entier.
    pub fn update(&mut self, pcm: &[u8]) {
        debug_assert_eq!(pcm.len() % 4, 0);
        let frames = pcm.len() as u64 / 4;
        // Bornes calculées par bloc : la boucle reste sans condition, donc vectorisable.
        let index = |rank: u64| rank.saturating_sub(self.rank).min(frames) as usize;
        let from = index(*self.checked.start());
        let to = index(self.checked.end() + 1).max(from);
        let first_rank = self.rank as u32 + from as u32;
        for (i, c) in pcm[from * 4..to * 4].as_chunks::<4>().0.iter().enumerate() {
            let sample = u32::from_le_bytes([c[0], c[1], c[2], c[3]]);
            let product = u64::from(sample) * u64::from(first_rank.wrapping_add(i as u32));
            self.low = self.low.wrapping_add(product as u32);
            self.high = self.high.wrapping_add((product >> 32) as u32);
        }
        self.rank += frames;
    }

    pub fn v1(&self) -> u32 {
        self.low
    }

    pub fn v2(&self) -> u32 {
        self.low.wrapping_add(self.high)
    }
}

/// Un pressage du disque dans la base.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DbarEntry {
    pub id1: u32,
    pub id2: u32,
    pub cddb: u32,
    /// (confiance, CRC) par piste.
    pub tracks: Vec<(u8, u32)>,
}

/// Parse un fichier dBAR (plusieurs blocs de 13 + 9 × n octets, little-endian).
pub fn parse_dbar(data: &[u8]) -> Result<Vec<DbarEntry>, VerifyError> {
    let u32_at = |o: usize| u32::from_le_bytes([data[o], data[o + 1], data[o + 2], data[o + 3]]);
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < data.len() {
        if pos + 13 > data.len() {
            return Err(VerifyError::Parse("bloc dBAR tronqué".into()));
        }
        let n = data[pos] as usize;
        let end = pos + 13 + n * 9;
        if end > data.len() {
            return Err(VerifyError::Parse("pistes dBAR tronquées".into()));
        }
        let tracks = (0..n)
            .map(|i| {
                let o = pos + 13 + i * 9;
                (data[o], u32_at(o + 1))
            })
            .collect();
        out.push(DbarEntry {
            id1: u32_at(pos + 1),
            id2: u32_at(pos + 5),
            cddb: u32_at(pos + 9),
            tracks,
        });
        pos = end;
    }
    Ok(out)
}

/// Compare les sommes calculées à la base. `crcs` : (piste, v1, v2).
pub fn compare(entries: &[DbarEntry], crcs: &[(u32, u32, u32)]) -> Vec<VerifyResult> {
    crcs.iter()
        .map(|&(track, v1, v2)| {
            let idx = track as usize - 1;
            let mut best: Option<(u32, &'static str)> = None;
            let mut present = false;
            for e in entries {
                if let Some(&(conf, crc)) = e.tracks.get(idx) {
                    present = true;
                    let version = if crc == v2 && v2 != 0 {
                        Some("v2")
                    } else if crc == v1 && v1 != 0 {
                        Some("v1")
                    } else {
                        None
                    };
                    if let Some(v) = version
                        && best.is_none_or(|(c, _)| u32::from(conf) > c)
                    {
                        best = Some((u32::from(conf), v));
                    }
                }
            }
            let (status, confidence) = match best {
                Some((c, v)) => (
                    if v == "v2" {
                        VerifyStatus::AccurateRipMatchV2
                    } else {
                        VerifyStatus::AccurateRipMatch
                    },
                    Some(c),
                ),
                None if present => (VerifyStatus::AccurateRipMismatch, None),
                None => (VerifyStatus::NotInDatabase, None),
            };
            VerifyResult {
                track,
                status,
                ar_confidence: confidence,
                crc_v1: v1,
                crc_v2: v2,
            }
        })
        .collect()
}

/// Télécharge le dBAR du disque. `Ok(None)` si le disque n'est pas dans la base.
pub fn fetch_dbar(url: &str) -> Result<Option<Vec<DbarEntry>>, VerifyError> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| VerifyError::Network(e.to_string()))?;
    let resp = client
        .get(url)
        .send()
        .map_err(|e| VerifyError::Network(e.to_string()))?;
    match resp.status().as_u16() {
        200 => {
            let body = resp
                .bytes()
                .map_err(|e| VerifyError::Network(e.to_string()))?;
            if body.is_empty() {
                return Ok(None);
            }
            parse_dbar(&body).map(Some)
        }
        404 => Ok(None),
        s => Err(VerifyError::Network(format!("HTTP {s}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(frames: &[u32]) -> Vec<u8> {
        frames.iter().flat_map(|f| f.to_le_bytes()).collect()
    }

    fn compute_crcs(frames: &[u32], position: u32, total_tracks: u32) -> (u32, u32) {
        let mut s = ArSums::new(position, total_tracks, frames.len() as u64);
        s.update(&bytes(frames));
        (s.v1(), s.v2())
    }

    #[test]
    fn block_size_does_not_change_sums() {
        // Piste unique : les blocs chevauchent les deux zones ignorées.
        let frames: Vec<u32> = (0..10_000u32)
            .map(|i| i.wrapping_mul(0x9E37_79B9))
            .collect();
        let pcm = bytes(&frames);
        for (position, total) in [(1, 1), (1, 3), (2, 3), (3, 3)] {
            let expected = compute_crcs(&frames, position, total);
            for block in [1, 7, 2939, 2940, 2941, 4096] {
                let mut s = ArSums::new(position, total, frames.len() as u64);
                pcm.chunks(block * 4).for_each(|b| s.update(b));
                assert_eq!((s.v1(), s.v2()), expected, "{position}/{total}, {block}");
            }
        }
        // Piste plus courte que les zones ignorées.
        assert_eq!(compute_crcs(&frames[..100], 1, 1), (0, 0));
    }

    #[test]
    fn crc_small_middle_track() {
        // Piste du milieu : aucune trame ignorée.
        let frames = [1u32, 2, 3, 0xFFFF_FFFF];
        let (v1, v2) = compute_crcs(&frames, 2, 3);
        let mut e1: u32 = 0;
        let mut e2: u32 = 0;
        for (i, f) in frames.iter().enumerate() {
            let m = i as u64 + 1;
            e1 = e1.wrapping_add((m as u32).wrapping_mul(*f));
            let p = u64::from(*f) * m;
            e2 = e2.wrapping_add(p as u32).wrapping_add((p >> 32) as u32);
        }
        assert_eq!((v1, v2), (e1, e2));
        assert_eq!(v1, 4u32.wrapping_mul(0xFFFF_FFFF).wrapping_add(1 + 4 + 9));
        // v2 ajoute la partie haute : 4 × 0xFFFFFFFF = 0x3_FFFF_FFFC → +3
        assert_eq!(v2, v1.wrapping_add(3));
    }

    #[test]
    fn crc_skips_edges_of_disc() {
        let skip = (5 * 588) as usize;
        let mut frames = vec![0u32; skip * 3];
        // Valeurs non nulles uniquement dans les zones ignorées.
        frames[0] = 7;
        frames[skip - 2] = 7;
        *frames.last_mut().unwrap() = 7;
        assert_eq!(compute_crcs(&frames, 1, 1), (0, 0));
        // Trame d'indice skip-1 (multiplicateur = skip) : comptée.
        frames[skip - 1] = 1;
        assert_eq!(compute_crcs(&frames, 1, 1).0, skip as u32);
        // Piste unique du milieu : tout est compté.
        assert_ne!(compute_crcs(&frames, 2, 3).0, skip as u32);
    }

    fn dbar_block(conf_crc: &[(u8, u32)]) -> Vec<u8> {
        let mut v = vec![conf_crc.len() as u8];
        v.extend_from_slice(&0x11u32.to_le_bytes());
        v.extend_from_slice(&0x22u32.to_le_bytes());
        v.extend_from_slice(&0x33u32.to_le_bytes());
        for (c, crc) in conf_crc {
            v.push(*c);
            v.extend_from_slice(&crc.to_le_bytes());
            v.extend_from_slice(&0u32.to_le_bytes());
        }
        v
    }

    #[test]
    fn parses_and_compares() {
        let mut data = dbar_block(&[(12, 0xAAAA), (12, 0xBBBB)]);
        data.extend(dbar_block(&[(40, 0xCCCC), (3, 0xDDDD)]));
        let e = parse_dbar(&data).unwrap();
        assert_eq!(e.len(), 2);
        assert_eq!(e[0].id1, 0x11);
        assert_eq!(e[1].tracks[0], (40, 0xCCCC));
        let r = compare(&e, &[(1, 0xAAAA, 0xCCCC), (2, 0xBBBB, 0x1), (3, 5, 6)]);
        assert_eq!(r[0].status, VerifyStatus::AccurateRipMatchV2);
        assert_eq!(r[0].ar_confidence, Some(40));
        assert_eq!(r[1].status, VerifyStatus::AccurateRipMatch);
        assert_eq!(r[1].ar_confidence, Some(12));
        assert_eq!(r[2].status, VerifyStatus::NotInDatabase);
        let r = compare(&e, &[(2, 0x9, 0x9)]);
        assert_eq!(r[0].status, VerifyStatus::AccurateRipMismatch);
        assert!(parse_dbar(&data[..20]).is_err());
    }
}
