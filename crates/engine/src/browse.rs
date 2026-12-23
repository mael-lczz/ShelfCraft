//! Contenu d'une carte ou d'un disque, lu avant l'import. Rien n'entre dans la bibliothèque ici.

use crate::cache::THUMB;
use crate::scan::list;
use crate::{Engine, Inner, Loaded, lock};
use shelfcraft_core::*;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError, RwLock, RwLockReadGuard};
use std::time::Duration;

/// Une photo proposée à l'import. Son `id` est négatif : jamais celui d'une photo de la bibliothèque.
#[derive(Clone, Debug)]
pub struct Item {
    pub id: PhotoId,
    pub dir: PathBuf,
    pub name: String,
    pub kind: Kind,
    pub size: u64,
    pub mtime: i64,
    pub shot: Shot,
    /// Date de prise de vue ou, à défaut, du fichier ; heure locale.
    pub when: i64,
    pub print: u64,
    /// Lue : la date, l'appareil et `known` sont sûrs.
    pub read: bool,
    /// Déjà dans la bibliothèque, ou déjà importée.
    pub known: bool,
    pub error: Option<String>,
    /// XMP qui lui appartiennent.
    pub xmp: Vec<String>,
}

impl Item {
    pub fn stem(&self) -> &str {
        self.name.rsplit_once('.').map_or(self.name.as_str(), |p| p.0)
    }
    pub fn path(&self) -> PathBuf {
        self.dir.join(&self.name)
    }
    /// Entre un RAW et un JPEG du même nom, le RAW passe devant, comme dans `Library::owns_stem`.
    pub fn rank(&self) -> (bool, &str) {
        (!self.kind.is_raw() || self.kind == Kind::Dng, &self.name)
    }
}

#[derive(Default)]
pub struct Shelf {
    pub items: Vec<Item>,
    /// Tous les dossiers ont été parcourus.
    pub listed: bool,
    pub read: usize,
    /// Vidéos rencontrées : elles ne sont pas importées.
    pub videos: usize,
    pub error: Option<String>,
    pub rev: u64,
}

impl Shelf {
    pub fn done(&self) -> bool {
        self.listed && self.read == self.items.len()
    }
}

/// Disque branché.
#[derive(Clone, Debug, PartialEq)]
pub struct Mounted {
    pub volume: Volume,
    /// Rempli par un appareil photo (dossier DCIM).
    pub card: bool,
}

/// Photos de la bibliothèque, pour reconnaître celles qui y sont déjà.
struct Known {
    prints: HashSet<u64>,
    names: HashMap<(String, u64), Vec<(i64, Option<i64>)>>,
}

impl Known {
    fn has(&self, p: &Item) -> bool {
        let near = |a: i64, b: i64| (a - b).abs() <= 2;
        self.prints.contains(&p.print) && p.print != 0
            // Les dates des cartes FAT sont à deux secondes près.
            || self.names.get(&(p.name.to_lowercase(), p.size)).is_some_and(|l| l.iter().any(|(m, t)| near(*m, p.mtime / 1_000_000_000) || t.is_some() && *t == p.shot.taken))
    }
}

pub struct Browse {
    pub root: PathBuf,
    pub volume: Volume,
    pub card: bool,
    base: PhotoId,
    shelf: RwLock<Shelf>,
    want: Mutex<VecDeque<PhotoId>>,
    bell: Condvar,
    next: AtomicUsize,
    stop: AtomicBool,
}

/// Photos d'une lecture au plus : la plage d'identifiants qui lui est réservée.
const BLOCK: i64 = 10_000_000;

impl Browse {
    pub fn shelf(&self) -> RwLockReadGuard<'_, Shelf> {
        self.shelf.read().unwrap_or_else(PoisonError::into_inner)
    }
    fn change(&self, f: impl FnOnce(&mut Shelf)) {
        let mut s = self.shelf.write().unwrap_or_else(PoisonError::into_inner);
        f(&mut s);
        s.rev += 1;
    }
    /// Vignettes à lire en premier : ce qui est à l'écran.
    pub fn want(&self, ids: Vec<PhotoId>) {
        *lock(&self.want) = ids.into();
        self.bell.notify_all();
    }
    /// Arrête la lecture ; ce qui est lu reste.
    pub fn cancel(&self) {
        self.stop.store(true, Ordering::Relaxed);
        self.bell.notify_all();
    }
    pub fn pick(&self, ids: &HashSet<PhotoId>) -> Vec<Item> {
        self.shelf().items.iter().filter(|p| ids.contains(&p.id)).cloned().collect()
    }
    pub fn index_of(&self, id: PhotoId) -> Option<usize> {
        usize::try_from(self.base - id).ok()
    }
    fn stopped(&self, i: &Inner) -> bool {
        self.stop.load(Ordering::Relaxed) || i.stopped()
    }

    fn walk(&self, i: &Inner) {
        let dcim = self.root.join("DCIM");
        let mut todo = vec![if self.card && dcim.is_dir() { dcim } else { self.root.clone() }];
        let mut first = true;
        while let Some(dir) = todo.pop() {
            if self.stopped(i) {
                return;
            }
            let l = match list(&dir) {
                Ok(l) => l,
                Err(e) => {
                    // Un sous-dossier interdit ne cache pas le reste.
                    if first {
                        self.change(|s| s.error = Some(shelfcraft_core::io_text(&e)));
                    }
                    first = false;
                    continue;
                }
            };
            first = false;
            todo.extend(l.dirs.iter().rev().map(|d| dir.join(d)));
            let mut items: Vec<Item> = l
                .files
                .into_iter()
                .map(|f| {
                    let secs = f.mtime / 1_000_000_000;
                    Item { id: 0, dir: dir.clone(), when: secs + i.sys.local_offset(secs), name: f.name, kind: f.kind, size: f.size, mtime: f.mtime, shot: Shot::default(), print: 0, read: false, known: false, error: None, xmp: Vec::new() }
                })
                .collect();
            let owners: HashMap<String, String> = items.iter().fold(HashMap::new(), |mut m: HashMap<String, &Item>, p| {
                let o = m.entry(p.stem().into()).or_insert(p);
                if p.rank() < o.rank() {
                    *o = p;
                }
                m
            }).into_iter().map(|(s, p)| (s, p.name.clone())).collect();
            for p in &mut items {
                let owns = owners.get(p.stem()) == Some(&p.name);
                p.xmp = l.xmp.keys().filter(|x| x.len() > 4 && x.is_char_boundary(x.len() - 4)).filter(|x| { let s = &x[..x.len() - 4]; s == p.name || owns && s == p.stem() }).cloned().collect();
            }
            self.change(|s| {
                s.videos += l.videos;
                for mut p in items {
                    if (s.items.len() as i64) < BLOCK {
                        p.id = self.base - s.items.len() as i64;
                        s.items.push(p);
                    }
                }
            });
            self.bell.notify_all();
            (i.wake)();
        }
        self.change(|s| s.listed = true);
        (i.wake)();
    }

    fn read(&self, i: &Inner, k: usize, known: &Known) {
        let Some(mut p) = self.shelf().items.get(k).cloned() else { return };
        let path = p.path();
        p.print = shelfcraft_media::fingerprint(&path).unwrap_or(0);
        match std::panic::catch_unwind(|| shelfcraft_media::probe(&path, p.kind)) {
            Ok(Ok(x)) => p.shot = x.shot,
            Ok(Err(e)) => p.error = Some(e),
            Err(_) => p.error = Some(tr("Image illisible : fichier abîmé ou variante inconnue.").into()),
        }
        p.when = p.shot.taken.unwrap_or(p.when);
        p.known = known.has(&p);
        p.read = true;
        self.change(|s| {
            s.read += 1;
            if let Some(x) = s.items.get_mut(k) {
                *x = p;
            }
        });
        (i.wake)();
    }

    fn thumb(&self, i: &Inner, id: PhotoId) {
        let Some(p) = self.index_of(id).and_then(|k| self.shelf().items.get(k).cloned()) else { return };
        // La même empreinte servira après l'import : la vignette sera déjà prête.
        let make = || {
            let path = p.path();
            let print = if p.print != 0 { p.print } else { shelfcraft_media::fingerprint(&path).unwrap_or(0) };
            if let Some(x) = i.cache.read(crate::cache::Size::Thumb, print).and_then(|j| shelfcraft_media::decode_jpeg(&j, false).ok()) {
                return Ok(x);
            }
            let x = shelfcraft_media::shrink(shelfcraft_media::load(&path, p.kind, &shelfcraft_media::probe(&path, p.kind)?, THUMB, &*i.sys)?, THUMB);
            if print != 0
                && let Ok(j) = shelfcraft_media::encode_thumb(&x, 85)
            {
                i.cache.write(crate::cache::Size::Thumb, print, &j);
            }
            Ok(x)
        };
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(make)).unwrap_or_else(|_| Err(tr("Image illisible : fichier abîmé ou variante inconnue.").into()));
        i.send(Loaded::Thumb(id, r));
    }

    fn work(&self, i: &Inner, known: &Known) {
        while !self.stopped(i) {
            let wanted = lock(&self.want).pop_front();
            if let Some(id) = wanted {
                self.thumb(i, id);
                continue;
            }
            let k = self.next.load(Ordering::Relaxed);
            if k < self.shelf().items.len() {
                if self.next.compare_exchange(k, k + 1, Ordering::Relaxed, Ordering::Relaxed).is_ok() {
                    self.read(i, k, known);
                }
                continue;
            }
            let q = lock(&self.want);
            if q.is_empty() {
                drop(self.bell.wait_timeout(q, Duration::from_millis(200)));
            }
        }
    }
}

impl Inner {
    fn known(&self) -> Known {
        let lib = self.read();
        let mut k = Known { prints: lib.prints.clone(), names: HashMap::new() };
        for p in lib.visible().filter(|p| !p.missing) {
            k.prints.insert(p.print);
            k.names.entry((p.name.to_lowercase(), p.size)).or_default().push((p.mtime / 1_000_000_000, p.shot.taken));
        }
        k
    }
}

impl Engine {
    /// Lit en arrière-plan ce que contient un disque ou un dossier.
    pub fn browse(&self, root: &Path) -> Result<Arc<Browse>, String> {
        static NEXT: AtomicI64 = AtomicI64::new(0);
        let list = self.inner.sys.volumes();
        let volume = platform::volume_of(&list, root).ok_or(tr("Disque inconnu."))?.clone();
        let card = root == volume.mount && volume.removable && root.join("DCIM").is_dir();
        let base = -1 - BLOCK * NEXT.fetch_add(1, Ordering::Relaxed);
        let b = Arc::new(Browse { root: root.into(), volume, card, base, shelf: RwLock::default(), want: Mutex::default(), bell: Condvar::new(), next: AtomicUsize::new(0), stop: AtomicBool::new(false) });
        let spawn = |f: Box<dyn FnOnce() + Send>| std::thread::Builder::new().name("lecture".into()).spawn(f).map_err(|e| e.to_string());
        let (i, x) = (self.inner.clone(), b.clone());
        spawn(Box::new(move || {
            let known = Arc::new(i.known());
            // Quatre lectures à la fois : une carte SD n'en tire pas plus.
            for _ in 0..4 {
                let (i, x, known) = (i.clone(), x.clone(), known.clone());
                let _ = std::thread::Builder::new().name("lecture".into()).spawn(move || x.work(&i, &known));
            }
            drop(known);
            x.walk(&i);
        }))?;
        Ok(b)
    }

    /// Disques branchés qu'on peut retirer.
    pub fn plugged(&self) -> Vec<Mounted> {
        lock(&self.inner.mounted).iter().filter(|m| m.volume.removable).cloned().collect()
    }
    /// Disques branchés depuis le dernier appel.
    pub fn arrivals(&self) -> Vec<Mounted> {
        std::mem::take(&mut *lock(&self.inner.arrivals))
    }

    /// Éjecte un disque, en arrière-plan ; le résultat arrive dans les messages.
    pub fn eject(&self, uuid: &str) {
        let i = self.inner.clone();
        let uuid = uuid.to_string();
        let _ = std::thread::Builder::new().name("éjection".into()).spawn(move || {
            let Some(m) = lock(&i.mounted).iter().find(|m| m.volume.uuid == uuid).cloned() else { return };
            let name = m.volume.name;
            if i.importing_on(&m.volume.mount) {
                return i.notice(tf!("« {nom} » sert à l'import en cours : attends la fin, ou arrête l'import.", nom = name));
            }
            // Les notes en attente partent avec le disque.
            if i.options().xmp == settings::XmpMode::Auto {
                i.write_sidecars(true);
            }
            lock(&i.ejected).insert(uuid.clone());
            match i.sys.eject(&m.volume.mount) {
                Ok(()) => {
                    i.poll_volumes();
                    lock(&i.ejected).remove(&uuid);
                    i.notice(tf!("Tu peux retirer « {nom} ».", nom = name));
                }
                Err(e) => {
                    lock(&i.ejected).remove(&uuid);
                    i.notice(tf!("« {nom} » n'est pas éjecté. {e}", nom = name, e = e));
                }
            }
        });
    }
}

impl Inner {
    /// Tient à jour la liste des disques branchés ; note les nouveaux.
    pub fn plug(&self, now: &[Volume], first: bool) {
        let mut old = lock(&self.mounted);
        if old.len() == now.len() && old.iter().zip(now).all(|(a, b)| a.volume == *b) {
            return;
        }
        let list: Vec<Mounted> = now
            .iter()
            .map(|v| match old.iter().find(|m| m.volume == *v) {
                Some(m) => m.clone(),
                None => Mounted { card: v.removable && v.mount.join("DCIM").is_dir(), volume: v.clone() },
            })
            .collect();
        if !first {
            let new = list.iter().filter(|m| m.volume.removable && !old.iter().any(|o| o.volume.uuid == m.volume.uuid)).cloned();
            lock(&self.arrivals).extend(new);
        }
        *old = list;
        drop(old);
        (self.wake)();
    }
}
