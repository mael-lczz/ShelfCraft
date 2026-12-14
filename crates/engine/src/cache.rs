//! Vignettes sur le disque, rangées par empreinte de la photo : une photo déplacée garde la sienne.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

/// Grand côté d'une vignette.
pub const THUMB: u32 = 512;

pub struct Cache {
    dir: PathBuf,
    size: AtomicU64,
}

impl Cache {
    pub fn new() -> Cache {
        let dir = shelfcraft_core::settings::cache_dir().join("vignettes");
        Cache { dir, size: AtomicU64::new(0) }
    }

    fn file(&self, print: u64) -> PathBuf {
        self.dir.join(format!("{:02x}/{print:016x}.jpg", print >> 56))
    }
    pub fn read(&self, print: u64) -> Option<Vec<u8>> {
        if print == 0 {
            return None;
        }
        std::fs::read(self.file(print)).ok()
    }
    /// Un échec est sans gravité : la vignette sera refaite.
    pub fn write(&self, print: u64, data: &[u8]) {
        let path = self.file(print);
        // macOS a pu vider le cache entre-temps : le dossier est recréé à chaque fois.
        let dir = path.parent().unwrap_or(&self.dir);
        let tmp = dir.join(format!("{print:016x}.{:?}.tmp", std::thread::current().id()));
        let ok = std::fs::create_dir_all(dir).and_then(|_| std::fs::write(&tmp, data)).and_then(|_| std::fs::rename(&tmp, &path));
        match ok {
            Ok(()) => {
                self.size.fetch_add(data.len() as u64, Ordering::Relaxed);
            }
            Err(_) => {
                let _ = std::fs::remove_file(&tmp);
            }
        }
    }

    fn files(&self) -> Vec<(PathBuf, u64, std::time::SystemTime)> {
        let dirs = std::fs::read_dir(&self.dir).into_iter().flatten().flatten();
        dirs.flat_map(|d| std::fs::read_dir(d.path()).into_iter().flatten().flatten())
            .filter_map(|f| {
                let m = f.metadata().ok()?;
                Some((f.path(), m.len(), m.modified().ok()?))
            })
            .collect()
    }

    /// Taille connue, en octets (exacte après `trim`).
    pub fn size(&self) -> u64 {
        self.size.load(Ordering::Relaxed)
    }

    /// Ramène le cache sous `max` octets : les plus anciennes d'abord, `keep` en dernier (celles
    /// d'un disque débranché ne peuvent pas être refaites tout de suite).
    pub fn trim(&self, max: u64, keep: &std::collections::HashSet<u64>) {
        let mut files = self.files();
        let mut total: u64 = files.iter().map(|f| f.1).sum();
        if total > max {
            let kept = |p: &PathBuf| p.file_stem().and_then(|s| u64::from_str_radix(&s.to_string_lossy(), 16).ok()).is_some_and(|n| keep.contains(&n));
            files.sort_by_cached_key(|f| (kept(&f.0), f.2));
            // Un peu de marge, pour ne pas recommencer à chaque vignette.
            let goal = max - max / 10;
            for (p, n, _) in files {
                if total <= goal {
                    break;
                }
                if std::fs::remove_file(p).is_ok() {
                    total -= n;
                }
            }
        }
        self.size.store(total, Ordering::Relaxed);
    }

    pub fn clear(&self) -> std::io::Result<()> {
        self.size.store(0, Ordering::Relaxed);
        match std::fs::remove_dir_all(&self.dir) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

impl Default for Cache {
    fn default() -> Self {
        Self::new()
    }
}
