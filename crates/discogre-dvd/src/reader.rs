//! Enveloppe sûre autour de libdvdread : ouverture du disque et lecture des IFO.
//! Seul module de la crate contenant de l'`unsafe`.

use crate::DvdError;
use libdvdread_sys as ffi;
use std::ffi::{CStr, CString};
use std::path::Path;

/// Octets du chemin passés à `DVDOpen` : bruts sous Unix, UTF-8 sous Windows
/// (libdvdread les convertit en UTF-16 ; `E:` désigne le lecteur).
#[cfg(unix)]
fn path_bytes(path: &Path) -> Option<Vec<u8>> {
    use std::os::unix::ffi::OsStrExt;
    Some(path.as_os_str().as_bytes().to_vec())
}

#[cfg(windows)]
fn path_bytes(path: &Path) -> Option<Vec<u8>> {
    path.to_str().map(|s| s.as_bytes().to_vec())
}
use std::ptr::NonNull;

/// Disque ouvert (périphérique, image ISO ou dossier).
pub struct Reader {
    ptr: NonNull<ffi::dvd_reader_t>,
}

// SAFETY: le handle libdvdread peut changer de thread tant qu'il n'est pas
// utilisé concurremment ; `Reader` n'est pas `Sync`.
unsafe impl Send for Reader {}

/// Taille maximale d'un IFO acceptée (les vrais IFO font quelques centaines de Ko).
const MAX_IFO: usize = 16 * 1024 * 1024;

impl Reader {
    pub fn open(path: &Path) -> Result<Self, DvdError> {
        let c = path_bytes(path)
            .and_then(|b| CString::new(b).ok())
            .ok_or_else(|| DvdError::Open(format!("chemin invalide : {}", path.display())))?;
        // SAFETY: `c` est une chaîne C valide pour la durée de l'appel.
        let ptr = unsafe { ffi::DVDOpen(c.as_ptr()) };
        NonNull::new(ptr).map(|ptr| Self { ptr }).ok_or_else(|| {
            DvdError::Open(format!("libdvdread n'a pas pu ouvrir {}", path.display()))
        })
    }

    /// Lit `VIDEO_TS.IFO` (`vts == 0`) ou `VTS_nn_0.IFO`, avec repli sur le `.BUP`.
    pub fn read_ifo(&self, vts: u8) -> Result<Vec<u8>, DvdError> {
        let name = if vts == 0 {
            "VIDEO_TS.IFO".to_string()
        } else {
            format!("VTS_{vts:02}_0.IFO")
        };
        let mut last_err = None;
        for domain in [ffi::DVD_READ_INFO_FILE, ffi::DVD_READ_INFO_BACKUP_FILE] {
            match self.read_file(vts, domain) {
                Ok(data) => return Ok(data),
                Err(e) => last_err = Some(e),
            }
        }
        Err(DvdError::Read {
            file: name,
            message: last_err.unwrap_or_default(),
        })
    }

    fn read_file(&self, vts: u8, domain: ffi::dvd_read_domain_t) -> Result<Vec<u8>, String> {
        // SAFETY: `self.ptr` est un lecteur ouvert ; le fichier est fermé
        // avant de retourner, sur tous les chemins.
        unsafe {
            let file = ffi::DVDOpenFile(self.ptr.as_ptr(), i32::from(vts), domain);
            if file.is_null() {
                return Err("fichier introuvable".into());
            }
            let result = (|| {
                let blocks = ffi::DVDFileSize(file);
                if blocks <= 0 {
                    return Err("taille nulle".to_string());
                }
                let size = (blocks as usize)
                    .checked_mul(ffi::DVD_VIDEO_LB_LEN)
                    .filter(|s| *s <= MAX_IFO)
                    .ok_or("taille aberrante")?;
                let mut buf = vec![0u8; size];
                let mut done = 0;
                while done < size {
                    let n = ffi::DVDReadBytes(file, buf[done..].as_mut_ptr().cast(), size - done);
                    if n <= 0 {
                        break;
                    }
                    done += n as usize;
                }
                if done == 0 {
                    return Err("lecture impossible".to_string());
                }
                buf.truncate(done);
                Ok(buf)
            })();
            ffi::DVDCloseFile(file);
            result
        }
    }

    /// Identifiant du volume UDF (label), si disponible.
    pub fn volume_label(&self) -> Option<String> {
        let mut buf = [0 as std::ffi::c_char; 33];
        // SAFETY: tampon de 33 octets annoncé comme tel ; volsetid non demandé.
        let r = unsafe {
            ffi::DVDUDFVolumeInfo(
                self.ptr.as_ptr(),
                buf.as_mut_ptr(),
                buf.len() as u32,
                std::ptr::null_mut(),
                0,
            )
        };
        if r != 0 {
            return None;
        }
        buf[32] = 0;
        // SAFETY: tampon terminé par un zéro (forcé ci-dessus).
        let s = unsafe { CStr::from_ptr(buf.as_ptr()) };
        let s = s.to_string_lossy().trim().to_string();
        (!s.is_empty()).then_some(s)
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        // SAFETY: handle ouvert par DVDOpen, fermé une seule fois.
        unsafe { ffi::DVDClose(self.ptr.as_ptr()) }
    }
}
