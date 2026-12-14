//! Décodage d'un `CDROM_TOC` Windows (adresses MSF).

use crate::{CdError, Toc};

const LEADOUT: u8 = 0xAA;

fn lba(e: &[u8]) -> u32 {
    let (m, s, f) = (u32::from(e[5]), u32::from(e[6]), u32::from(e[7]));
    ((m * 60 + s) * 75 + f).saturating_sub(150)
}

pub fn parse(buf: &[u8]) -> Result<Toc, CdError> {
    let truncated = || CdError::Open("TOC tronquée".into());
    let first = *buf.get(2).ok_or_else(truncated)?;
    let last = *buf.get(3).ok_or_else(truncated)?;
    if first == 0 || last < first {
        return Err(CdError::NotAudioCd);
    }
    let count = usize::from(last - first) + 1;
    let entry = |i: usize| buf.get(4 + i * 8..12 + i * 8).ok_or_else(truncated);
    let mut starts = Vec::with_capacity(count);
    let mut data = Vec::new();
    for i in 0..count {
        let e = entry(i)?;
        starts.push(lba(e));
        if e[1] & 0x04 != 0 {
            data.push(u32::from(e[2]));
        }
    }
    let lo = entry(count)?;
    if lo[2] != LEADOUT {
        return Err(truncated());
    }
    let toc = Toc::from_offsets(u32::from(first), &starts, lba(lo), &data);
    if toc.track_count() == 0 {
        return Err(CdError::NotAudioCd);
    }
    Ok(toc)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(n: u8, ctrl: u8, m: u8, s: u8, f: u8) -> [u8; 8] {
        [0, 0x10 | ctrl, n, 0, 0, m, s, f]
    }

    #[test]
    fn parses_msf_to_lba() {
        let mut b = vec![0u8, 0, 1, 2];
        b.extend(entry(1, 0, 0, 2, 0)); // 00:02:00 → LBA 0
        b.extend(entry(2, 0, 4, 0, 0)); // 04:00:00 → 17850
        b.extend(entry(0xAA, 0, 8, 0, 0)); // lead-out 08:00:00 → 35850
        assert_eq!(
            parse(&b).unwrap(),
            Toc::from_offsets(1, &[0, 17850], 35850, &[])
        );
    }

    #[test]
    fn data_track_flagged() {
        let mut b = vec![0u8, 0, 1, 2];
        b.extend(entry(1, 0, 0, 2, 0));
        b.extend(entry(2, 0x04, 4, 0, 0));
        b.extend(entry(0xAA, 0, 8, 0, 0));
        assert_eq!(
            parse(&b).unwrap(),
            Toc::from_offsets(1, &[0, 17850], 35850, &[2])
        );
    }

    #[test]
    fn rejects_empty_or_truncated() {
        assert!(matches!(parse(&[0, 0, 0, 0]), Err(CdError::NotAudioCd)));
        assert!(parse(&[0, 0, 1, 5, 0, 0]).is_err());
    }
}
