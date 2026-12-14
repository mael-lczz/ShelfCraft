//! Lecture à une position donnée. Jamais de fichier projeté en mémoire : débrancher un disque pendant
//! la lecture doit donner une erreur, pas un plantage.

use std::fs::File;
use std::io::{Error, ErrorKind, Result};

pub trait ReadAt {
    /// Remplit `buf` en entier, ou échoue.
    fn read_at(&self, at: u64, buf: &mut [u8]) -> Result<()>;
    fn size(&self) -> u64;

    fn bytes(&self, at: u64, len: usize) -> Result<Vec<u8>> {
        if at.checked_add(len as u64).is_none_or(|end| end > self.size()) {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        let mut v = vec![0; len];
        self.read_at(at, &mut v)?;
        Ok(v)
    }
}

pub struct FileAt {
    file: File,
    size: u64,
}

impl FileAt {
    pub fn open(path: &std::path::Path) -> Result<Self> {
        let file = File::open(path)?;
        let m = file.metadata()?;
        if !m.is_file() {
            return Err(Error::from(ErrorKind::InvalidInput));
        }
        Ok(FileAt { size: m.len(), file })
    }
}

impl ReadAt for FileAt {
    #[cfg(unix)]
    fn read_at(&self, at: u64, buf: &mut [u8]) -> Result<()> {
        std::os::unix::fs::FileExt::read_exact_at(&self.file, buf, at)
    }
    #[cfg(windows)]
    fn read_at(&self, mut at: u64, mut buf: &mut [u8]) -> Result<()> {
        while !buf.is_empty() {
            match std::os::windows::fs::FileExt::seek_read(&self.file, buf, at)? {
                0 => return Err(ErrorKind::UnexpectedEof.into()),
                n => {
                    buf = &mut buf[n..];
                    at += n as u64;
                }
            }
        }
        Ok(())
    }
    fn size(&self) -> u64 {
        self.size
    }
}

impl ReadAt for [u8] {
    fn read_at(&self, at: u64, buf: &mut [u8]) -> Result<()> {
        let at = usize::try_from(at).map_err(|_| ErrorKind::UnexpectedEof)?;
        let end = at.checked_add(buf.len()).ok_or(ErrorKind::UnexpectedEof)?;
        buf.copy_from_slice(self.get(at..end).ok_or(ErrorKind::UnexpectedEof)?);
        Ok(())
    }
    fn size(&self) -> u64 {
        self.len() as u64
    }
}

/// Une partie d'un fichier, vue comme un fichier.
pub struct Part<'a> {
    pub inner: &'a dyn ReadAt,
    pub at: u64,
    pub len: u64,
}

impl ReadAt for Part<'_> {
    fn read_at(&self, at: u64, buf: &mut [u8]) -> Result<()> {
        if at.checked_add(buf.len() as u64).is_none_or(|e| e > self.len) {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        self.inner.read_at(self.at + at, buf)
    }
    fn size(&self) -> u64 {
        self.len
    }
}

impl ReadAt for &[u8] {
    fn read_at(&self, at: u64, buf: &mut [u8]) -> Result<()> {
        (**self).read_at(at, buf)
    }
    fn size(&self) -> u64 {
        self.len() as u64
    }
}
