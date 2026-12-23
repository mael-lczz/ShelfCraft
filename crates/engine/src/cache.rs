//! Images réduites sur le disque, rangées par empreinte de la photo : une photo déplacée garde les
//! siennes. Deux tailles : la vignette de chaque photo, et un aperçu des photos regardées en grand
//! quand l'original est lent à lire ou peut être débranché.

use std::collections::HashSet;
use std::fs::File;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

/// Grand côté d'une vignette.
pub const THUMB: u32 = 512;
/// Grand côté d'un aperçu.
pub const PREVIEW: u32 = 2048;
/// Une image relue redevient récente, mais sa date ne change pas à chaque lecture.
const TOUCH: Duration = Duration::from_secs(86_400);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    Thumb,
    Preview,
}

pub struct Cache {
    dir: PathBuf,
    size: AtomicU64,
}

struct Entry {
    path: PathBuf,
    print: u64,
    kind: Size,
    bytes: u64,
    used: SystemTime,
}

impl Cache {
    pub fn new() -> Cache {
        Cache { dir: shelfcraft_core::settings::cache_dir(), size: AtomicU64::new(0) }
    }

    fn home(&self, s: Size) -> PathBuf {
        self.dir.join(if s == Size::Thumb { "vignettes" } else { "apercus" })
    }
    fn file(&self, s: Size, print: u64) -> PathBuf {
        self.home(s).join(format!("{:02x}/{print:016x}.jpg", print >> 56))
    }
    pub fn has(&self, s: Size, print: u64) -> bool {
        print != 0 && self.file(s, print).exists()
    }
    pub fn read(&self, s: Size, print: u64) -> Option<Vec<u8>> {
        if print == 0 {
            return None;
        }
        let mut f = File::open(self.file(s, print)).ok()?;
        let mut out = Vec::new();
        std::io::Read::read_to_end(&mut f, &mut out).ok()?;
        let now = SystemTime::now();
        if f.metadata().and_then(|m| m.modified()).is_ok_and(|t| now.duration_since(t).is_ok_and(|d| d > TOUCH)) {
            let _ = f.set_modified(now);
        }
        Some(out)
    }
    /// Un échec est sans gravité : l'image sera refaite.
    pub fn write(&self, s: Size, print: u64, data: &[u8]) {
        if print == 0 {
            return;
        }
        let path = self.file(s, print);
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

    fn entries(&self) -> Vec<Entry> {
        let mut out = Vec::new();
        for kind in [Size::Thumb, Size::Preview] {
            let dirs = std::fs::read_dir(self.home(kind)).into_iter().flatten().flatten();
            for f in dirs.flat_map(|d| std::fs::read_dir(d.path()).into_iter().flatten().flatten()) {
                let (path, Ok(m)) = (f.path(), f.metadata()) else { continue };
                let used = m.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                match path.file_stem().and_then(|s| u64::from_str_radix(&s.to_string_lossy(), 16).ok()) {
                    Some(print) if path.extension().is_some_and(|e| e == "jpg") => out.push(Entry { path, print, kind, bytes: m.len(), used }),
                    // Reste d'une écriture coupée net.
                    _ if used.elapsed().is_ok_and(|t| t > Duration::from_secs(3600)) => drop(std::fs::remove_file(path)),
                    _ => {}
                }
            }
        }
        out
    }

    /// Taille connue, en octets (exacte après `trim`).
    pub fn size(&self) -> u64 {
        self.size.load(Ordering::Relaxed)
    }

    /// Ramène le cache sous `max` octets, et renvoie les photos qui ont encore leur vignette. Les
    /// aperçus partent d'abord, puis les vignettes ; dans chaque taille, les moins utilisées en
    /// premier, et en dernier celles de `keep` : un disque débranché ne permet pas de les refaire.
    pub fn trim(&self, max: u64, keep: &HashSet<u64>) -> HashSet<u64> {
        let mut list = self.entries();
        let mut total: u64 = list.iter().map(|f| f.bytes).sum();
        if total > max {
            list.sort_by_key(|f| (f.kind == Size::Thumb, keep.contains(&f.print), f.used));
            // Un peu de marge, pour ne pas recommencer à chaque vignette.
            let goal = max - max / 10;
            list.retain(|f| {
                if total > goal && std::fs::remove_file(&f.path).is_ok() {
                    total -= f.bytes;
                    return false;
                }
                true
            });
        }
        self.size.store(total, Ordering::Relaxed);
        list.into_iter().filter(|f| f.kind == Size::Thumb).map(|f| f.print).collect()
    }

    pub fn clear(&self) -> std::io::Result<()> {
        self.size.store(0, Ordering::Relaxed);
        for s in [Size::Thumb, Size::Preview] {
            match std::fs::remove_dir_all(self.home(s)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
        Ok(())
    }
}

impl Default for Cache {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn purge_dans_le_bon_ordre() {
        let dir = std::env::temp_dir().join(format!("shelfcraft-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let c = Cache { dir: dir.clone(), size: AtomicU64::new(0) };
        let old = |s: Size, p: u64, days: u64| File::options().write(true).open(c.file(s, p)).unwrap().set_modified(SystemTime::now() - Duration::from_secs(days * 86_400)).unwrap();
        for (p, days) in [(1, 9), (2, 8), (3, 7), (4, 6)] {
            c.write(Size::Thumb, p, &[0; 1000]);
            old(Size::Thumb, p, days);
        }
        c.write(Size::Preview, 9, &[0; 4000]);
        // La plus ancienne vient d'être relue : elle passe devant les autres.
        c.read(Size::Thumb, 1).unwrap();
        assert_eq!(c.trim(10_000, &HashSet::new()).len(), 4);
        assert_eq!(c.size(), 8000);
        // L'aperçu part le premier, même s'il est récent.
        assert_eq!(c.trim(5000, &HashSet::new()).len(), 4);
        assert!(!c.has(Size::Preview, 9));
        // Puis les vignettes les moins utilisées, sauf celles d'un disque débranché.
        let left = c.trim(2500, &HashSet::from([2]));
        assert_eq!(left, HashSet::from([1, 2]));
        c.clear().unwrap();
        assert!(!c.has(Size::Thumb, 1) && c.size() == 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
