//! Copie d'un disque en image ISO par gros blocs.
//!
//! Sous Windows, libdvdread lit le volume brut secteur par secteur (2 Ko par
//! requête, sans lecture anticipée) : l'extraction plafonne vers 1x. Copier
//! d'abord le disque par blocs de 1 Mo exploite la vitesse réelle du lecteur ;
//! ffmpeg lit ensuite l'image depuis le disque dur.

use crate::{DetectError, io_err, ioctl};
use std::fs::File;
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;

pub const SECTOR: u64 = 2048;
/// 512 secteurs = 1 Mo par lecture.
const CHUNK_SECTORS: u64 = 512;
/// Au-delà, le disque est jugé illisible à cet endroit.
const MAX_CONSECUTIVE_BAD: u64 = 256;

/// Bilan d'une copie.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ImageCopy {
    pub sectors: u64,
    /// Secteurs illisibles, remplacés par des zéros dans l'image.
    pub bad_sectors: u64,
}

/// Copie le volume de `device` dans `dest`. `progress(secteurs_lus, total)`
/// est appelé après chaque bloc ; il renvoie `false` pour annuler.
pub fn copy_to_image(
    device: &Path,
    dest: &Path,
    mut progress: impl FnMut(u64, u64) -> bool,
) -> Result<ImageCopy, DetectError> {
    let mut f = ioctl::open_for_read(device).map_err(|e| io_err(device, e))?;
    let mut buf = AlignedBuf::new((CHUNK_SECTORS * SECTOR) as usize);
    let total = volume_sectors(&mut f, buf.as_mut_slice()).map_err(|e| io_err(device, e))?;
    let out = File::create(dest).map_err(|e| io_err(dest, e))?;
    let mut out = BufWriter::with_capacity(4 << 20, out);
    let write_err = |e| io_err(dest, e);

    let mut report = ImageCopy {
        sectors: total,
        bad_sectors: 0,
    };
    let mut consecutive_bad = 0;
    let mut lba = 0;
    while lba < total {
        let n = CHUNK_SECTORS.min(total - lba);
        let len = (n * SECTOR) as usize;
        match read_at(&mut f, lba, &mut buf.as_mut_slice()[..len]) {
            Ok(()) => {
                out.write_all(&buf.as_slice()[..len]).map_err(write_err)?;
                consecutive_bad = 0;
            }
            Err(e) if device_gone(&e) => return Err(io_err(device, e)),
            Err(_) => {
                // Repli secteur par secteur autour de la zone défectueuse.
                for s in lba..lba + n {
                    let sector = &mut buf.as_mut_slice()[..SECTOR as usize];
                    match read_at(&mut f, s, sector) {
                        Ok(()) => consecutive_bad = 0,
                        Err(e) if device_gone(&e) => return Err(io_err(device, e)),
                        Err(_) => {
                            sector.fill(0);
                            report.bad_sectors += 1;
                            consecutive_bad += 1;
                            if consecutive_bad >= MAX_CONSECUTIVE_BAD {
                                return Err(io_err(
                                    device,
                                    std::io::Error::other(format!(
                                        "{consecutive_bad} secteurs illisibles d'affilée \
                                         (secteur {s}) : disque endommagé"
                                    )),
                                ));
                            }
                        }
                    }
                    out.write_all(&buf.as_slice()[..SECTOR as usize])
                        .map_err(write_err)?;
                }
            }
        }
        lba += n;
        if !progress(lba, total) {
            return Err(DetectError::Cancelled);
        }
    }
    out.flush().map_err(write_err)?;
    Ok(report)
}

/// Taille de l'image qu'on obtiendrait en copiant `device`, en octets.
pub fn volume_bytes(device: &Path) -> Result<u64, DetectError> {
    let mut f = ioctl::open_for_read(device).map_err(|e| io_err(device, e))?;
    let mut buf = AlignedBuf::new(SECTOR as usize);
    let n = volume_sectors(&mut f, buf.as_mut_slice()).map_err(|e| io_err(device, e))?;
    Ok(n * SECTOR)
}

/// Taille du volume en secteurs, lue dans le descripteur ISO 9660 primaire
/// (secteur 16) : les DVD-Video sont des disques « UDF bridge ».
fn volume_sectors(f: &mut File, buf: &mut [u8]) -> std::io::Result<u64> {
    let pvd = &mut buf[..SECTOR as usize];
    read_at(f, 16, pvd)?;
    if pvd[0] != 1 || &pvd[1..6] != b"CD001" {
        return Err(std::io::Error::other(
            "descripteur ISO 9660 absent : taille du volume inconnue",
        ));
    }
    let n = u32::from_le_bytes(pvd[80..84].try_into().unwrap());
    if n <= 16 {
        return Err(std::io::Error::other("taille de volume aberrante"));
    }
    Ok(u64::from(n))
}

fn read_at(f: &mut File, lba: u64, buf: &mut [u8]) -> std::io::Result<()> {
    f.seek(SeekFrom::Start(lba * SECTOR))?;
    let mut done = 0;
    while done < buf.len() {
        match f.read(&mut buf[done..])? {
            0 => return Err(std::io::ErrorKind::UnexpectedEof.into()),
            n => done += n,
        }
    }
    Ok(())
}

/// Erreurs qui signalent un lecteur absent ou déconnecté : inutile d'insister.
fn device_gone(e: &std::io::Error) -> bool {
    #[cfg(windows)]
    const GONE: &[i32] = &[2, 6, 21, 55, 433, 1167];
    // ENOENT, ENXIO, ENODEV, ENOMEDIUM
    #[cfg(unix)]
    const GONE: &[i32] = &[2, 6, 19, 123];
    e.raw_os_error().is_some_and(|c| GONE.contains(&c))
}

/// Tampon aligné sur 4 Ko : les lectures directes d'un volume brut l'exigent
/// sur certains pilotes.
struct AlignedBuf {
    ptr: std::ptr::NonNull<u8>,
    layout: std::alloc::Layout,
}

impl AlignedBuf {
    fn new(len: usize) -> Self {
        let layout = std::alloc::Layout::from_size_align(len, 4096).expect("taille valide");
        // SAFETY: `layout` a une taille non nulle.
        let ptr = unsafe { std::alloc::alloc_zeroed(layout) };
        let ptr =
            std::ptr::NonNull::new(ptr).unwrap_or_else(|| std::alloc::handle_alloc_error(layout));
        Self { ptr, layout }
    }

    fn as_slice(&self) -> &[u8] {
        // SAFETY: zone allouée de `layout.size()` octets, initialisée à zéro.
        unsafe { std::slice::from_raw_parts(self.ptr.as_ptr(), self.layout.size()) }
    }

    fn as_mut_slice(&mut self) -> &mut [u8] {
        // SAFETY: idem, accès exclusif via `&mut self`.
        unsafe { std::slice::from_raw_parts_mut(self.ptr.as_ptr(), self.layout.size()) }
    }
}

impl Drop for AlignedBuf {
    fn drop(&mut self) {
        // SAFETY: allouée avec ce même `layout`.
        unsafe { std::alloc::dealloc(self.ptr.as_ptr(), self.layout) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Image ISO 9660 minimale : descripteur primaire au secteur 16.
    fn fake_iso(path: &Path, sectors: u32) {
        let mut data = vec![0u8; (sectors as usize) * SECTOR as usize];
        let pvd = 16 * SECTOR as usize;
        data[pvd] = 1;
        data[pvd + 1..pvd + 6].copy_from_slice(b"CD001");
        data[pvd + 80..pvd + 84].copy_from_slice(&sectors.to_le_bytes());
        for (i, b) in data.iter_mut().enumerate().skip(17 * SECTOR as usize) {
            *b = (i / SECTOR as usize) as u8;
        }
        std::fs::write(path, data).unwrap();
    }

    #[test]
    fn copies_whole_volume_with_progress() {
        let dir = std::env::temp_dir().join(format!("discogre-img-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("src.iso");
        let dst = dir.join("dst.iso");
        fake_iso(&src, 1200);
        let mut calls = Vec::new();
        let r = copy_to_image(&src, &dst, |done, total| {
            calls.push((done, total));
            true
        });
        #[cfg(windows)]
        {
            // Sous Windows, `open_for_read` n'ouvre que des lettres de lecteur.
            assert!(r.is_err());
        }
        #[cfg(unix)]
        {
            let r = r.unwrap();
            assert_eq!(
                r,
                ImageCopy {
                    sectors: 1200,
                    bad_sectors: 0
                }
            );
            assert_eq!(std::fs::read(&src).unwrap(), std::fs::read(&dst).unwrap());
            assert_eq!(calls, [(512, 1200), (1024, 1200), (1200, 1200)]);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reads_volume_size_from_pvd() {
        let dir = std::env::temp_dir().join(format!("discogre-pvd-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("a.iso");
        fake_iso(&src, 40);
        let mut f = File::open(&src).unwrap();
        let mut buf = vec![0u8; SECTOR as usize];
        assert_eq!(volume_sectors(&mut f, &mut buf).unwrap(), 40);
        std::fs::write(&src, vec![0u8; 40 * SECTOR as usize]).unwrap();
        let mut f = File::open(&src).unwrap();
        assert!(volume_sectors(&mut f, &mut buf).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
