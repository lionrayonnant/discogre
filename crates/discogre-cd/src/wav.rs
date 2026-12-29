//! Lecture minimale des WAV produits par cd-paranoia (PCM 16 bits stéréo 44,1 kHz).

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum WavError {
    #[error("WAV invalide : {0}")]
    Invalid(&'static str),
    #[error("format non supporté : {0} canaux, {1} bits, {2} Hz (attendu 2 / 16 / 44100)")]
    Format(u16, u16, u32),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// Octets d'une trame stéréo 16 bits.
const FRAME_BYTES: u64 = 4;
/// Taille des blocs lus (multiple de [`FRAME_BYTES`]).
const BLOCK_BYTES: usize = 64 * 1024;

/// Bloc `data` d'un WAV, lu au fil de l'eau : une piste pouvant dépasser
/// 700 Mo, elle n'est jamais chargée entière en mémoire.
pub struct WavData<R> {
    /// Positionné au début des données.
    src: R,
    frames: u64,
}

impl WavData<File> {
    pub fn open(path: &Path) -> Result<Self, WavError> {
        Self::new(File::open(path)?)
    }
}

impl<R: Read + Seek> WavData<R> {
    /// Valide l'en-tête et se place au début des données.
    pub fn new(mut src: R) -> Result<Self, WavError> {
        let file_len = src.seek(SeekFrom::End(0))?;
        src.rewind()?;
        let mut riff = [0; 12];
        if file_len >= 12 {
            src.read_exact(&mut riff)?;
        }
        if &riff[..4] != b"RIFF" || &riff[8..] != b"WAVE" {
            return Err(WavError::Invalid("en-tête RIFF/WAVE absent"));
        }
        let mut pos = 12;
        let mut format_ok = false;
        while pos + 8 <= file_len {
            let mut head = [0; 8];
            src.seek(SeekFrom::Start(pos))?;
            src.read_exact(&mut head)?;
            let len = u64::from(u32_at(&head, 4));
            let body = pos + 8;
            match &head[..4] {
                b"fmt " if body + 16 <= file_len => {
                    let mut fmt = [0; 16];
                    src.read_exact(&mut fmt)?;
                    check_format(&fmt)?;
                    format_ok = true;
                }
                b"data" if !format_ok => {
                    return Err(WavError::Invalid("bloc data avant fmt"));
                }
                b"data" => {
                    // Taille éventuellement fausse (flux interrompu) : bornée au fichier.
                    let frames = len.min(file_len - body) / FRAME_BYTES;
                    return Ok(Self { src, frames });
                }
                _ => {}
            }
            pos = body + len + (len & 1);
        }
        Err(WavError::Invalid("bloc data absent"))
    }

    /// Nombre de trames stéréo.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// Passe à `f` les octets PCM, par blocs d'un nombre entier de trames.
    pub fn for_each_block(mut self, mut f: impl FnMut(&[u8])) -> Result<(), WavError> {
        let mut buf = vec![0; BLOCK_BYTES];
        let mut left = self.frames * FRAME_BYTES;
        while left > 0 {
            let n = left.min(BLOCK_BYTES as u64) as usize;
            self.src.read_exact(&mut buf[..n])?;
            f(&buf[..n]);
            left -= n as u64;
        }
        Ok(())
    }
}

fn u16_at(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

/// Bloc `fmt ` : seul le PCM 16 bits stéréo à 44,1 kHz est accepté.
fn check_format(fmt: &[u8; 16]) -> Result<(), WavError> {
    let (tag, channels, rate, bits) = (
        u16_at(fmt, 0),
        u16_at(fmt, 2),
        u32_at(fmt, 4),
        u16_at(fmt, 14),
    );
    if tag != 1 || channels != 2 || bits != 16 || rate != 44_100 {
        return Err(WavError::Format(channels, bits, rate));
    }
    Ok(())
}

/// Construit un WAV CD (tests et outils).
pub fn wav_bytes(frames: &[u32]) -> Vec<u8> {
    let data_len = frames.len() * 4;
    let mut v = Vec::with_capacity(44 + data_len);
    v.extend_from_slice(b"RIFF");
    v.extend_from_slice(&((36 + data_len) as u32).to_le_bytes());
    v.extend_from_slice(b"WAVEfmt ");
    v.extend_from_slice(&16u32.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&2u16.to_le_bytes());
    v.extend_from_slice(&44_100u32.to_le_bytes());
    v.extend_from_slice(&(44_100u32 * 4).to_le_bytes());
    v.extend_from_slice(&4u16.to_le_bytes());
    v.extend_from_slice(&16u16.to_le_bytes());
    v.extend_from_slice(b"data");
    v.extend_from_slice(&(data_len as u32).to_le_bytes());
    for f in frames {
        v.extend_from_slice(&f.to_le_bytes());
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn read(wav: &[u8]) -> Result<Vec<u32>, WavError> {
        let data = WavData::new(Cursor::new(wav))?;
        let expected = data.frames();
        let mut frames = Vec::new();
        data.for_each_block(|b| frames.extend(b.as_chunks::<4>().0.iter().map(|c| u32_at(c, 0))))?;
        assert_eq!(frames.len() as u64, expected);
        Ok(frames)
    }

    #[test]
    fn roundtrip_and_errors() {
        let frames = vec![1u32, 0xFFFF_0000, 42];
        assert_eq!(read(&wav_bytes(&frames)).unwrap(), frames);
        assert!(read(b"RIFF....WAVX").is_err());
        assert!(read(b"RIFF").is_err());
        let mut mono = wav_bytes(&frames);
        mono[22] = 1;
        assert!(matches!(read(&mono), Err(WavError::Format(1, 16, 44100))));
        let truncated = &wav_bytes(&frames)[..50];
        assert_eq!(read(truncated).unwrap(), vec![1]);
    }

    #[test]
    fn spans_several_blocks() {
        let frames: Vec<u32> = (0..BLOCK_BYTES as u32).collect(); // 4 blocs
        assert_eq!(read(&wav_bytes(&frames)).unwrap(), frames);
    }

    #[test]
    fn skips_unknown_chunks() {
        let mut wav = wav_bytes(&[7, 8]);
        // Bloc de taille impaire (3 + 1 octet de bourrage) avant `data`.
        wav.splice(36..36, *b"LIST\x03\0\0\0abc\0");
        assert_eq!(read(&wav).unwrap(), vec![7, 8]);
    }
}
