//! Lecture et écriture des XMP posés à côté des photos.

use crate::scan::{mtime, sidecar_names};
use crate::{Engine, Inner, lock};
use shelfcraft_core::settings::{XmpMode, write_atomic};
use shelfcraft_core::*;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::Duration;
use xxhash_rust::xxh3::xxh3_64;

/// Une suite de notes rapides sur la même photo ne fait qu'une écriture.
const CALM: Duration = Duration::from_millis(700);

pub struct Sidecar {
    pub path: PathBuf,
    pub data: Vec<u8>,
    pub print: u64,
    pub mtime: i64,
}

/// Le XMP d'une photo, s'il existe.
pub fn find(dir: &Path, names: &[String]) -> Result<Option<Sidecar>, String> {
    for n in names {
        let path = dir.join(n);
        match std::fs::read(&path) {
            Ok(data) => {
                let mtime = std::fs::metadata(&path).map_or(0, |m| mtime(&m));
                return Ok(Some(Sidecar { print: xxh3_64(&data).max(1), path, data, mtime }));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(tf!("XMP illisible : {e}", e = e)),
        }
    }
    Ok(None)
}

impl Inner {
    /// Reprend ce que dit le XMP (ou, à défaut, le XMP intégré à la photo).
    pub fn read_sidecar(&self, id: PhotoId, embedded: Option<Marks>) {
        let lib = self.read();
        let Some(p) = lib.get(id) else { return };
        let Some(dir) = lib.folder_path(p.folder) else { return };
        let names = sidecar_names(p, lib.owns_stem(p));
        drop(lib);
        let found = find(&dir, &names).and_then(|f| f.map(|f| shelfcraft_media::xmp::parse(&f.data).map(|m| (f.print, f.mtime, m)).map_err(|e| (f.mtime, e))).transpose().map_err(|(_, e)| e));
        let mut lib = self.write();
        let old = lib.synced.get(&id).cloned().unwrap_or_default();
        let Some(p) = lib.get_mut(id) else { return };
        let mut dirty = false;
        let synced = match found {
            Err(e) => {
                p.xmp_error = Some(e);
                // La date est retenue, pour ne pas le relire sans fin.
                let m = names.iter().find_map(|n| std::fs::metadata(dir.join(n)).ok()).map_or(0, |m| mtime(&m));
                Synced { mtime: m, ..old }
            }
            Ok(Some((print, mtime, theirs))) => {
                p.xmp_error = None;
                p.marks = p.marks.merge(&old.marks, &theirs).0;
                dirty = p.marks != theirs;
                Synced { print, mtime, marks: theirs }
            }
            // XMP supprimé : les notes restent dans le catalogue, et il n'est pas recréé de force.
            Ok(None) if old.print != 0 => Synced { print: 0, mtime: 0, marks: p.marks.clone() },
            Ok(None) => {
                p.xmp_error = None;
                let theirs = embedded.map_or(old.marks.clone(), |m| Marks { orientation: None, ..m });
                p.marks = p.marks.merge(&old.marks, &theirs).0;
                dirty = p.marks != theirs;
                Synced { print: 0, mtime: 0, marks: theirs }
            }
        };
        p.unsaved = dirty;
        lib.synced.insert(id, synced);
        drop(lib);
        if dirty {
            self.mark_dirty(&[id]);
        }
    }

    /// Écrit les XMP en attente ; `now` : sans attendre que l'utilisateur ait fini.
    pub fn write_sidecars(&self, now: bool) {
        let _one = lock(&self.writing);
        let ready: Vec<PhotoId> = {
            let lib = self.read();
            lock(&self.dirty).iter().filter(|(id, t)| (now || t.elapsed() >= CALM) && lib.get(**id).is_none_or(|p| !lib.is_offline(p) && !p.missing)).map(|(id, _)| *id).collect()
        };
        if ready.is_empty() {
            return;
        }
        for id in &ready {
            let since = lock(&self.dirty).remove(id);
            match self.write_sidecar(*id) {
                Ok(true) => {}
                // Changée pendant l'écriture : elle repassera.
                Ok(false) => {
                    lock(&self.dirty).entry(*id).or_insert(since.unwrap_or_else(std::time::Instant::now));
                }
                Err(e) => {
                    let name = self.read().get(*id).map(|p| p.name.clone()).unwrap_or_default();
                    self.notice(tf!("{nom} : métadonnées non enregistrées. {e}", nom = name, e = e));
                    self.update(vec![*id], |p| {
                        p.xmp_error = Some(e.clone());
                        true
                    });
                }
            }
        }
        self.save_photos(&ready);
        (self.wake)();
    }

    fn write_sidecar(&self, id: PhotoId) -> Result<bool, String> {
        let lib = self.read();
        let Some(p) = lib.get(id).cloned() else { return Ok(true) };
        let Some(dir) = lib.folder_path(p.folder) else { return Ok(false) };
        let names = sidecar_names(&p, lib.owns_stem(&p));
        let synced = lib.synced.get(&id).cloned().unwrap_or_default();
        drop(lib);
        let french = self.options().french_labels;
        let mut tries = 0;
        let (marks, print, at) = loop {
            let old = find(&dir, &names)?;
            let mut marks = p.marks.clone();
            let print = old.as_ref().map_or(0, |o| o.print);
            if let Some(o) = &old
                && print != synced.print
            {
                // Une autre app est passée : ses changements et les nôtres se cumulent.
                let theirs = shelfcraft_media::xmp::parse(&o.data)?;
                marks = p.marks.merge(&synced.marks, &theirs).0;
                if marks != p.marks {
                    self.notice(tf!("{nom} : une autre app avait modifié le XMP. Ses changements ont été repris.", nom = p.name));
                }
            }
            // Pas de XMP, et rien de plus que ce que dit déjà la photo.
            if old.is_none() && marks == synced.marks {
                break (marks, 0, 0);
            }
            let ext = if p.kind.is_raw() { p.name.rsplit_once('.').map_or("", |e| e.1) } else { "" };
            let data = shelfcraft_media::xmp::update(old.as_ref().map(|o| &o.data[..]), &marks, french, ext)?;
            let path = old.as_ref().map_or_else(|| dir.join(&names[0]), |o| o.path.clone());
            if old.as_ref().is_some_and(|o| o.data == data) {
                break (marks, print, old.map_or(0, |o| o.mtime));
            }
            // Dernier regard avant de remplacer : rien ne doit avoir changé depuis la lecture.
            if find(&dir, &names)?.map_or(0, |n| n.print) != print {
                tries += 1;
                if tries > 5 {
                    return Err(tr("Une autre app écrit ce XMP sans arrêt.").into());
                }
                continue;
            }
            self.step();
            write_atomic(&path, &data).map_err(|e| match e.kind() {
                std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::ReadOnlyFilesystem => tr("Ce dossier est en lecture seule.").to_string(),
                _ => e.to_string(),
            })?;
            self.step();
            break (marks, xxh3_64(&data).max(1), std::fs::metadata(&path).map_or(0, |m| mtime(&m)));
        };
        let mut lib = self.write();
        lib.synced.insert(id, Synced { print, mtime: at, marks: marks.clone() });
        let Some(now) = lib.get_mut(id) else { return Ok(true) };
        let same = now.marks == p.marks;
        now.marks = now.marks.merge(&p.marks, &marks).0;
        now.unsaved = !same;
        now.xmp_error = None;
        Ok(same)
    }
}

pub fn write_loop(i: &Inner) {
    while !i.stopped() {
        std::thread::sleep(Duration::from_millis(100));
        let force = i.force.swap(false, Ordering::Relaxed);
        if force || i.options().xmp == XmpMode::Auto && !lock(&i.dirty).is_empty() {
            i.write_sidecars(force);
        }
    }
}

impl Engine {
    /// « Enregistrer les métadonnées » : écrit maintenant tous les XMP en attente, y compris ceux
    /// qui avaient échoué. Renvoie leur nombre.
    pub fn save_metadata(&self) -> usize {
        let ids: Vec<PhotoId> = self.inner.read().all().iter().filter(|p| p.unsaved).map(|p| p.id).collect();
        self.inner.mark_dirty(&ids);
        self.inner.force.store(true, Ordering::Relaxed);
        ids.len()
    }
    /// Écrit les XMP en attente avant de rendre la main (agents, tests).
    pub fn save_metadata_now(&self) {
        self.save_metadata();
        self.inner.force.store(false, Ordering::Relaxed);
        self.inner.write_sidecars(true);
    }
}
