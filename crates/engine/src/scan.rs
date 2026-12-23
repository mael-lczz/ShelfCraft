//! Parcours des dossiers et rapprochement avec la bibliothèque.

use crate::{Inner, lock};
use shelfcraft_catalog::Write;
use shelfcraft_core::*;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

pub struct Found {
    pub name: String,
    pub kind: Kind,
    pub size: u64,
    pub mtime: i64,
}

#[derive(Default)]
pub struct Listing {
    pub files: Vec<Found>,
    /// XMP du dossier et leur date.
    pub xmp: HashMap<String, i64>,
    pub dirs: Vec<String>,
    pub videos: usize,
    /// XMP provisoires : nom, programme qui l'écrivait, et s'il a plus d'une heure.
    pub temps: Vec<(String, u32, bool)>,
}

pub fn mtime(m: &std::fs::Metadata) -> i64 {
    m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as i64)
}

/// Dossiers qui sont en fait des documents d'autres apps.
fn is_package(name: &str) -> bool {
    let ext = name.rsplit_once('.').map(|e| e.1.to_ascii_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "app" | "photoslibrary" | "lrdata" | "lrlibrary" | "cocatalog" | "cosessiondb" | "bundle" | "fcpbundle" | "dvr")
}

/// « .shelfcraft-1234-5.tmp » : un XMP en cours d'écriture, et le numéro du programme. Les autres
/// fichiers provisoires sont des copies de photos : ils portent la date de l'original, qui ne dit
/// rien de leur âge, et l'opération qui les a créés s'en occupe.
fn xmp_temp(name: &str) -> Option<u32> {
    let (pid, n) = name.strip_prefix(".shelfcraft-")?.strip_suffix(".tmp")?.split_once('-')?;
    n.parse::<u64>().ok()?;
    pid.parse().ok()
}

pub fn list(dir: &Path) -> std::io::Result<Listing> {
    let mut out = Listing::default();
    for e in std::fs::read_dir(dir)? {
        let Ok(e) = e else { continue };
        let Ok(name) = e.file_name().into_string() else { continue };
        if name.starts_with('.') {
            if let Some(pid) = xmp_temp(&name) {
                let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|t| t.as_secs() > 3600);
                out.temps.push((name, pid, old));
            }
            continue;
        }
        let Ok(t) = e.file_type() else { continue };
        if t.is_dir() {
            if !is_package(&name) {
                out.dirs.push(name);
            }
        } else if t.is_file() {
            if let Some(kind) = Kind::from_name(&name) {
                let Ok(m) = e.metadata() else { continue };
                out.files.push(Found { name, kind, size: m.len(), mtime: mtime(&m) });
            } else if name.to_ascii_lowercase().ends_with(".xmp")
                && let Ok(m) = e.metadata()
            {
                out.xmp.insert(name, mtime(&m));
            } else if is_video(&name) {
                out.videos += 1;
            }
        }
    }
    out.files.sort_by(|a, b| filter::natural(&a.name, &b.name));
    out.dirs.sort_by(|a, b| filter::natural(a, b));
    Ok(out)
}

fn is_video(name: &str) -> bool {
    let ext = name.rsplit_once('.').map(|e| e.1.to_ascii_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "mov" | "mp4" | "m4v" | "avi" | "mts" | "m2ts" | "mxf" | "crm" | "braw" | "r3d")
}

fn join(a: &str, b: &str) -> String {
    if a.is_empty() { b.into() } else { format!("{a}/{b}") }
}

/// Noms possibles du XMP d'une photo, par ordre de préférence.
pub fn sidecar_names(p: &Photo, owns: bool) -> Vec<String> {
    let mut v = Vec::new();
    if owns {
        v.extend([format!("{}.xmp", p.stem()), format!("{}.XMP", p.stem())]);
    }
    v.extend([format!("{}.xmp", p.name), format!("{}.XMP", p.name)]);
    v
}

impl Inner {
    /// Met la bibliothèque d'accord avec un dossier du disque. `deep` : avec ses sous-dossiers.
    pub fn scan(&self, volume: &str, root: &str, deep: bool) {
        let _one = lock(&self.scanning);
        self.scans.fetch_add(1, Ordering::Relaxed);
        self.scan_now(volume, root, deep);
        self.scans.fetch_sub(1, Ordering::Relaxed);
        self.count_done(&lock(&self.queue));
        self.bell.notify_all();
        (self.wake)();
    }

    fn scan_now(&self, volume: &str, root: &str, deep: bool) {
        // Taille → photos : seules celles-là peuvent être un fichier déplacé.
        let mut by_size: HashMap<u64, Vec<PhotoId>> = HashMap::new();
        for p in self.read().all().iter().filter(|p| p.print != 0) {
            by_size.entry(p.size).or_default().push(p.id);
        }
        let mut todo = vec![root.to_string()];
        let mut gone: Vec<FolderId> = Vec::new();
        let mut absent: Vec<PhotoId> = Vec::new();
        while let Some(dir) = todo.pop() {
            if self.stopped() {
                return;
            }
            let Some(path) = self.read().resolve(volume, &dir) else { return };
            let l = match list(&path) {
                Ok(l) => l,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    // Le disque vient peut-être d'être débranché : ses photos sont hors ligne, pas manquantes.
                    if self.sys.volumes().iter().any(|v| v.uuid == volume) {
                        let lib = self.read();
                        gone.extend(lib.folders.values().filter(|f| f.volume == volume && path_under(&f.path, &dir)).map(|f| f.id));
                    }
                    continue;
                }
                Err(e) => {
                    self.notice(shelfcraft_core::tf!("Dossier illisible : {dossier} ({e})", dossier = path.display(), e = io_text(&e)));
                    continue;
                }
            };
            // Laissés par une coupure : ceux du lancement d'avant, tout de suite ; les autres, s'ils sont vieux.
            for (n, pid, old) in l.temps.iter().filter(|t| t.1 != std::process::id()) {
                if *old || self.before == Some(*pid) {
                    let _ = std::fs::remove_file(path.join(n));
                }
            }
            absent.extend(self.merge_folder(volume, &dir, &path, &l, &by_size));
            let names: HashSet<&String> = l.dirs.iter().collect();
            {
                // Sous-dossiers connus qui ont disparu.
                let lib = self.read();
                for f in lib.folders.values().filter(|f| f.volume == volume && f.path != dir && path_under(&f.path, &dir)) {
                    let rest = f.path[dir.len()..].trim_start_matches('/');
                    if !names.contains(&rest.split('/').next().unwrap_or_default().to_string()) {
                        gone.push(f.id);
                    }
                }
            }
            if deep {
                todo.extend(l.dirs.iter().rev().map(|d| join(&dir, d)));
            }
        }
        // En dernier : un fichier déplacé a déjà retrouvé sa photo.
        {
            let lib = self.read();
            absent.extend(gone.iter().filter_map(|f| lib.in_folder(*f)).flat_map(|m| m.values().copied()));
        }
        // Pendant une éjection, les dossiers se vident un instant avant que le disque ne disparaisse
        // de la liste : on attend d'être sûr avant de dire qu'une photo manque.
        if !absent.is_empty() {
            for _ in 0..4 {
                std::thread::sleep(std::time::Duration::from_millis(100));
                if self.stopped() || !self.sys.volumes().iter().any(|v| v.uuid == volume) {
                    return;
                }
            }
        }
        self.update(absent, |p| {
            let change = !p.missing;
            p.missing = true;
            change
        });
    }

    /// Rapproche un dossier ; renvoie ses photos dont le fichier n'est plus là.
    fn merge_folder(&self, volume: &str, dir: &str, path: &Path, l: &Listing, by_size: &HashMap<u64, Vec<PhotoId>>) -> Vec<PhotoId> {
        let known: HashMap<String, PhotoId> = {
            let lib = self.read();
            lib.folder_id(volume, dir).and_then(|f| lib.in_folder(f)).map(|m| m.iter().map(|(n, i)| (n.clone(), *i)).collect()).unwrap_or_default()
        };
        if l.files.is_empty() && known.is_empty() && l.dirs.is_empty() {
            return Vec::new();
        }
        // Les fichiers inconnus qui ont la taille d'une photo connue : peut-être déplacés.
        let mut moved: HashMap<&str, PhotoId> = HashMap::new();
        for f in l.files.iter().filter(|f| !known.contains_key(&f.name)) {
            let Some(list) = by_size.get(&f.size) else { continue };
            let Ok(print) = shelfcraft_media::fingerprint(&path.join(&f.name)) else { continue };
            let lib = self.read();
            let twins = list.iter().filter_map(|i| lib.get(*i)).filter(|p| p.print == print && !moved.values().any(|m| *m == p.id));
            // L'ancien fichier existe encore : c'est une copie, pas un déplacement.
            let left: Vec<(PhotoId, bool, PathBuf)> = twins.filter_map(|p| lib.path(p).map(|old| (p.id, p.name != f.name, old))).collect();
            drop(lib);
            if let Some((id, ..)) = left.into_iter().filter(|(.., old)| !old.exists()).min_by_key(|(id, renamed, _)| (*renamed, *id)) {
                moved.insert(&f.name, id);
            }
        }
        let mut writes = Vec::new();
        let mut index = Vec::new();
        let now = date::now();
        let mut lib = self.write();
        let (folder, new) = lib.folder(volume, dir);
        if new && let Some(f) = lib.folders.get(&folder) {
            writes.push(Write::Folder(f.clone()));
        }
        let mut touched = Vec::new();
        for f in &l.files {
            if let Some(id) = known.get(&f.name) {
                let Some(p) = lib.get(*id) else { continue };
                if p.missing || p.size != f.size || p.mtime != f.mtime {
                    let changed = p.size != f.size || p.mtime != f.mtime;
                    if let Some(p) = lib.get_mut(*id) {
                        p.missing = false;
                        (p.size, p.mtime) = (f.size, f.mtime);
                        if changed {
                            p.ready = false;
                        }
                    }
                    touched.push(*id);
                }
            } else if let Some(id) = moved.get(f.name.as_str()) {
                lib.relocate(*id, folder, &f.name);
                if let Some(p) = lib.get_mut(*id) {
                    p.mtime = f.mtime;
                }
                touched.push(*id);
            } else {
                let id = lib.next_photo();
                let shot = Shot::default();
                lib.insert(Photo { id, folder, name: f.name.clone(), kind: f.kind, size: f.size, mtime: f.mtime, added: now, print: 0, ready: false, missing: false, error: None, shot, marks: Marks::default(), unsaved: false, xmp_error: None });
                lib.synced.insert(id, Synced::default());
                touched.push(id);
            }
        }
        // XMP apparus, modifiés ou retirés depuis la dernière lecture.
        let mut reread = Vec::new();
        let ids: Vec<PhotoId> = lib.in_folder(folder).map(|m| m.values().copied().collect()).unwrap_or_default();
        for id in ids {
            let Some(p) = lib.get(id) else { continue };
            if !p.ready {
                index.push(id);
                continue;
            }
            let at = sidecar_names(p, lib.owns_stem(p)).iter().find_map(|n| l.xmp.get(n)).copied().unwrap_or(0);
            if lib.synced.get(&id).map_or(0, |s| s.mtime) != at && !p.missing {
                reread.push(id);
            }
        }
        for id in touched {
            if let Some(p) = lib.get(id) {
                writes.push(Write::Photo(Box::new((p.clone(), lib.synced.get(&id).cloned().unwrap_or_default()))));
            }
        }
        drop(lib);
        self.step();
        self.save(writes);
        self.enqueue(index, reread);
        let here: HashSet<&str> = l.files.iter().map(|f| f.name.as_str()).collect();
        known.into_iter().filter(|(n, _)| !here.contains(n.as_str())).map(|(_, id)| id).collect()
    }
}

pub fn io_text(e: &std::io::Error) -> String {
    if e.kind() == std::io::ErrorKind::PermissionDenied { tr("macOS refuse l'accès. Autorise ShelfCraft dans Réglages Système › Confidentialité et sécurité › Fichiers et dossiers.").into() } else { e.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seuls_les_xmp_provisoires() {
        assert_eq!(xmp_temp(".shelfcraft-1234-5.tmp"), Some(1234));
        for n in [".shelfcraft-ecrit-12-3.tmp", ".shelfcraft-import-12-3-0.tmp", ".shelfcraft-tri-1-2.tmp", ".shelfcraft-cadre-1.tmp", ".shelfcraft-12-3.jpg", "shelfcraft-1-2.tmp"] {
            assert_eq!(xmp_temp(n), None, "{n}");
        }
    }
}
