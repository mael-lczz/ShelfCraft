//! Moteur de ShelfCraft : tout ce qui touche au disque, en arrière-plan. L'interface et les agents
//! passent par `Engine` ; aucune de ses méthodes courantes n'attend un fichier.
#![forbid(unsafe_code)]

mod agents;
mod browse;
mod cache;
mod care;
mod dups;
mod frames;
mod history;
mod import;
mod library;
mod marks;
mod organize;
mod rewrite;
mod rules;
mod scan;
mod shelf;
mod sidecar;
mod sort;
mod trace;
mod watch;
mod work;

pub use agents::{Asked, CanUndo, Prefs, Show, View, Who, full_folder, on_behalf};
pub use browse::{Browse, Item, Mounted, Shelf};
pub use cache::{PREVIEW, THUMB};
pub use care::{Care, ask_restore};
pub use frames::{FrameAsk, FrameJob, FrameLater, FrameState, FrameView, LogoFile, parse as parse_frame, write as write_frame};
pub use history::{Action, Step};
pub use import::{Ask, Group, ImportState, Phase, Plan, Preview};
pub use library::Library;
pub use marks::Change;
pub use organize::{Pairs, Request};
pub use dups::{DupGroup, DupState, TrashGroup, TrashJob};
pub use rewrite::{RewriteAsk, RewriteLater, RewritePlan, Turn, What};
pub use rules::{Later, Line, Naming, Sim, SortAsk, SortHow, Status, Totals, parse as parse_rules, write as write_rules};
pub use shelfcraft_catalog::OpenError;
pub use sort::SortState;
pub use trace::Interrupted;
pub use work::Loaded;
pub use shelfcraft_catalog::backup::{Backup, list as backups};

use cache::Cache;
use history::History;
use shelfcraft_catalog::{Db, Write};
use shelfcraft_core::settings::XmpMode;
use shelfcraft_core::*;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Réglages que le moteur suit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    pub xmp: XmpMode,
    pub french_labels: bool,
    pub cache_mb: u64,
    /// Ce que les agents peuvent faire.
    pub access: Access,
    /// Sauvegardes du catalogue à garder.
    pub backups: usize,
}

impl From<&Settings> for Options {
    fn from(s: &Settings) -> Self {
        Options { xmp: s.xmp, french_labels: s.french_labels, cache_mb: s.cache_mb, access: s.agent_access, backups: s.backups }
    }
}

/// Photos traitées d'affilée : la bibliothèque est rendue à l'interface entre deux paquets.
pub(crate) const CHUNK: usize = 1000;

pub(crate) enum ToDb {
    Write(Vec<Write>),
    /// L'état de ces photos au moment d'écrire : les copier ici retarderait l'affichage.
    Photos(Vec<PhotoId>),
    /// Répond `true` si tout est écrit.
    Flush(Sender<bool>),
}

pub(crate) struct ScanAsk {
    pub volume: String,
    pub path: String,
    pub deep: bool,
}

pub(crate) struct Inner {
    lib: RwLock<Library>,
    pub sys: Arc<dyn Platform>,
    pub wake: Box<dyn Fn() + Send + Sync>,
    options: RwLock<Options>,
    history: Mutex<History>,
    pub queue: Mutex<work::Queue>,
    pub bell: Condvar,
    pub cache: Cache,
    /// Chercher les vignettes perdues, et les refaire.
    pub refill: AtomicBool,
    db: Mutex<Sender<ToDb>>,
    pub loaded: Mutex<Sender<Loaded>>,
    scan: Mutex<Sender<ScanAsk>>,
    /// Un seul parcours à la fois.
    scanning: Mutex<()>,
    pub scans: AtomicUsize,
    pub total: AtomicUsize,
    pub done: AtomicUsize,
    notices: Mutex<Vec<String>>,
    /// Photos dont les marques attendent d'être écrites, et depuis quand.
    pub dirty: Mutex<HashMap<PhotoId, Instant>>,
    /// Écrire tout de suite, même en mode manuel.
    pub force: AtomicBool,
    pub writing: Mutex<()>,
    stop: AtomicBool,
    /// Les sources ou les volumes ont changé.
    pub rewatch: AtomicU64,
    /// Volumes branchés, et ceux qui viennent d'arriver.
    pub mounted: Mutex<Vec<Mounted>>,
    pub arrivals: Mutex<Vec<Mounted>>,
    /// Volumes éjectés par l'app : leur départ n'est pas une surprise.
    pub ejected: Mutex<HashSet<String>>,
    pub imports: Mutex<import::Imports>,
    pub import_stop: AtomicBool,
    /// Demandes des agents qui attendent un accord.
    pub requests: Mutex<Vec<agents::Asked>>,
    pub desk: agents::Desk,
    pub sorts: Mutex<sort::Sorts>,
    pub sort_stop: AtomicBool,
    /// Jeux de règles, relus au démarrage.
    pub rules: Mutex<shelf::Shelf<RuleSet>>,
    pub frames: frames::Studio,
    pub dups: dups::Dups,
    /// Essais : le rangement s'arrête net après ce nombre d'étapes, comme une panne.
    pub fuse: std::sync::atomic::AtomicI64,
    /// Essais : l'app s'arrête d'un coup après ce nombre d'étapes, comme si elle était tuée.
    bomb: std::sync::atomic::AtomicI64,
    /// Import coupé net, à proposer de reprendre.
    pub interrupted: Mutex<Option<trace::Interrupted>>,
    pub care: Mutex<Care>,
    /// Numéro du programme qui tenait le catalogue avant celui-ci.
    pub before: Option<u32>,
    /// Une interface peut demander l'accord de l'utilisateur.
    pub confirm: AtomicBool,
}

impl Inner {
    pub fn read(&self) -> RwLockReadGuard<'_, Library> {
        self.lib.read().unwrap_or_else(PoisonError::into_inner)
    }
    pub fn write(&self) -> RwLockWriteGuard<'_, Library> {
        self.lib.write().unwrap_or_else(PoisonError::into_inner)
    }
    pub fn options(&self) -> Options {
        *self.options.read().unwrap_or_else(PoisonError::into_inner)
    }
    /// Entre deux paquets d'un gros travail : laisse passer ceux qui attendent la bibliothèque.
    pub(crate) fn breathe(&self, total: usize) {
        if total > CHUNK {
            std::thread::sleep(Duration::from_micros(150));
        }
    }
    /// Une étape qu'une coupure peut suivre. Sans effet hors des essais.
    pub(crate) fn step(&self) {
        if self.bomb.load(Ordering::Relaxed) != i64::MAX && self.bomb.fetch_sub(1, Ordering::Relaxed) <= 0 {
            std::process::exit(9);
        }
    }
    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
    pub fn save(&self, w: Vec<Write>) {
        if !w.is_empty() {
            let _ = lock(&self.db).send(ToDb::Write(w));
        }
    }
    pub fn save_photos(&self, ids: &[PhotoId]) {
        if !ids.is_empty() {
            let _ = lock(&self.db).send(ToDb::Photos(ids.to_vec()));
        }
    }
    /// Modifie des photos et enregistre celles qui changent.
    pub fn update(&self, ids: Vec<PhotoId>, f: impl Fn(&mut Photo) -> bool) {
        if ids.is_empty() {
            return;
        }
        let mut lib = self.write();
        let changed: Vec<PhotoId> = ids.into_iter().filter(|id| lib.get_mut(*id).is_some_and(&f)).collect();
        drop(lib);
        self.save_photos(&changed);
    }
    pub fn notice(&self, text: String) {
        let mut n = lock(&self.notices);
        // Cent fichiers en erreur ne font pas cent messages.
        if n.len() < 20 && !n.contains(&text) {
            n.push(text);
        }
        drop(n);
        (self.wake)();
    }
    /// Écrit et attend que ce soit sur le disque ; `false` : rien n'est garanti.
    pub fn save_now(&self, w: Vec<Write>) -> bool {
        let (tx, rx) = channel();
        let db = lock(&self.db);
        if !w.is_empty() {
            let _ = db.send(ToDb::Write(w));
        }
        let _ = db.send(ToDb::Flush(tx));
        drop(db);
        rx.recv_timeout(Duration::from_secs(60)).unwrap_or(false)
    }
    pub fn set_source(&self, id: i64, on: bool) {
        let mut lib = self.write();
        let Some(s) = lib.sources.iter_mut().find(|s| s.id == id) else { return };
        s.active = on;
        let s = s.clone();
        lib.refresh_active();
        drop(lib);
        self.save(vec![Write::Source(s.clone())]);
        self.rewatch.fetch_add(1, Ordering::Relaxed);
        if on {
            self.ask_scan(&s.volume, &s.path, true);
        }
        (self.wake)();
    }
    pub fn ask_scan(&self, volume: &str, path: &str, deep: bool) {
        let _ = lock(&self.scan).send(ScanAsk { volume: volume.into(), path: path.into(), deep });
    }
}

/// Avancement de l'indexation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
    pub scanning: bool,
}

pub struct Engine {
    inner: Arc<Inner>,
    threads: Vec<JoinHandle<()>>,
    loads: Mutex<Receiver<Loaded>>,
    /// Relâché à la fermeture, même brutale.
    _guard: std::fs::File,
}

static WAIT: AtomicBool = AtomicBool::new(false);

/// Attendre que le catalogue se libère, au lieu de refuser aussitôt.
pub fn wait_for_catalog() {
    WAIT.store(true, Ordering::Relaxed);
}

/// Un seul programme à la fois tient le catalogue : deux s'écraseraient leurs notes.
fn only_one() -> Result<(std::fs::File, Option<u32>), OpenError> {
    let other = |e: std::io::Error| OpenError::Other(e.to_string());
    let dir = settings::data_dir();
    std::fs::create_dir_all(&dir).map_err(other)?;
    let mut f = std::fs::OpenOptions::new().create(true).truncate(false).read(true).write(true).open(dir.join("verrou")).map_err(other)?;
    // Relancée par elle-même, l'app attend que l'ancienne ait fini de se fermer.
    let until = Instant::now() + if WAIT.load(Ordering::Relaxed) { Duration::from_secs(20) } else { Duration::ZERO };
    loop {
        match f.try_lock() {
            Ok(()) => {
                // Le numéro du programme d'avant : il signe les fichiers provisoires qu'il a pu laisser.
                use std::io::{Read, Seek, Write};
                let mut old = String::new();
                let _ = f.read_to_string(&mut old);
                let _ = f.rewind().and_then(|_| f.set_len(0)).and_then(|_| write!(f, "{}", std::process::id()));
                return Ok((f, old.trim().parse().ok()));
            }
            Err(std::fs::TryLockError::WouldBlock) if Instant::now() < until => std::thread::sleep(Duration::from_millis(100)),
            Err(std::fs::TryLockError::WouldBlock) => return Err(OpenError::Busy),
            Err(std::fs::TryLockError::Error(e)) => return Err(other(e)),
        }
    }
}

impl Engine {
    /// Ouvre le catalogue. `wake` est appelée, depuis n'importe quel fil, quand il y a du nouveau.
    pub fn open(sys: Arc<dyn Platform>, options: Options, wake: impl Fn() + Send + Sync + 'static) -> Result<Engine, OpenError> {
        let (guard, before) = only_one()?;
        let restored = shelfcraft_catalog::backup::restore_if_asked();
        let care = Care { restored: restored.clone(), ..Default::default() };
        let mut db = Db::open(&shelfcraft_catalog::path())?;
        let mut loaded = db.load()?;
        let acts = std::mem::take(&mut loaded.acts);
        let mut lib = Library::new(loaded);
        let cut: Vec<(Operation, Vec<OpFile>, Vec<Rewrite>)> = lib.operations.values().filter(|o| o.state == OpState::Running).map(|o| Ok((o.clone(), db.op_files(o.id)?, db.rewrites(o.id)?))).collect::<Result<_, OpenError>>()?;
        let mounted = sys.volumes();
        for v in &mounted {
            if let Some(k) = lib.volumes.get_mut(&v.uuid) {
                *k = (v.name.clone(), Some(v.mount.clone()));
            }
        }
        let dirty = lib.all().iter().filter(|p| p.unsaved).map(|p| (p.id, Instant::now())).collect();
        let (db_tx, db_rx) = channel();
        let (load_tx, load_rx) = channel();
        let (scan_tx, scan_rx) = channel::<ScanAsk>();
        let inner = Arc::new(Inner {
            lib: RwLock::new(lib),
            sys,
            wake: Box::new(wake),
            options: RwLock::new(options),
            history: Mutex::default(),
            queue: Mutex::default(),
            bell: Condvar::new(),
            cache: Cache::new(),
            refill: AtomicBool::new(false),
            db: Mutex::new(db_tx),
            loaded: Mutex::new(load_tx),
            scan: Mutex::new(scan_tx),
            scanning: Mutex::new(()),
            scans: AtomicUsize::new(0),
            total: AtomicUsize::new(0),
            done: AtomicUsize::new(0),
            notices: Mutex::default(),
            dirty: Mutex::new(dirty),
            force: AtomicBool::new(false),
            writing: Mutex::new(()),
            stop: AtomicBool::new(false),
            rewatch: AtomicU64::new(1),
            mounted: Mutex::default(),
            arrivals: Mutex::default(),
            ejected: Mutex::default(),
            imports: Mutex::default(),
            import_stop: AtomicBool::new(false),
            requests: Mutex::default(),
            desk: agents::Desk::load(acts),
            confirm: AtomicBool::new(false),
            sorts: Mutex::default(),
            sort_stop: AtomicBool::new(false),
            rules: Mutex::new(shelf::Shelf::load()),
            frames: frames::Studio::load(),
            dups: dups::Dups::default(),
            fuse: std::sync::atomic::AtomicI64::new(i64::MAX),
            bomb: std::sync::atomic::AtomicI64::new(i64::MAX),
            interrupted: Mutex::default(),
            before,
            care: Mutex::new(care),
        });
        inner.plug(&mounted, true);
        let mut threads = Vec::new();
        let mut spawn = |name: &str, f: Box<dyn FnOnce(&Inner) + Send>| -> Result<(), OpenError> {
            let i = inner.clone();
            threads.push(std::thread::Builder::new().name(name.into()).spawn(move || f(&i)).map_err(|e| OpenError::Other(e.to_string()))?);
            Ok(())
        };
        spawn("catalogue", Box::new(move |i| write_loop(i, &mut db, &db_rx)))?;
        spawn(
            "parcours",
            Box::new(move |i| {
                // Un rangement coupé net se répare avant de regarder les dossiers.
                for (o, files, rewrites) in cut {
                    i.recover(o, files, rewrites);
                }
                i.recover_import();
                while !i.stopped() {
                    if let Ok(a) = scan_rx.recv_timeout(Duration::from_millis(200)) {
                        i.scan(&a.volume, &a.path, a.deep);
                    }
                }
            }),
        )?;
        spawn("xmp", Box::new(sidecar::write_loop))?;
        spawn("veille", Box::new(watch::run))?;
        // Deux cœurs restent libres pour l'interface.
        let n = std::thread::available_parallelism().map_or(4, |n| n.get()).saturating_sub(2).clamp(2, 16);
        for k in 0..n {
            spawn(&format!("travail-{k}"), Box::new(work::run))?;
        }
        spawn("cache", Box::new(work::cache_loop))?;
        spawn("sauvegarde", Box::new(care::run))?;
        // Le premier parcours est demandé par la veille.
        Ok(Engine { inner, threads, loads: Mutex::new(load_rx), _guard: guard })
    }

    pub fn library(&self) -> RwLockReadGuard<'_, Library> {
        self.inner.read()
    }
    pub fn platform(&self) -> &dyn Platform {
        &*self.inner.sys
    }
    pub fn configure(&self, o: Options) {
        *self.inner.options.write().unwrap_or_else(PoisonError::into_inner) = o;
    }
    pub fn notices(&self) -> Vec<String> {
        std::mem::take(&mut *lock(&self.inner.notices))
    }

    // --- Sources ---

    /// Reparcourt toutes les sources branchées.
    pub fn rescan(&self) {
        let lib = self.inner.read();
        for s in lib.sources.iter().filter(|s| s.active && lib.online(&s.volume)) {
            self.inner.ask_scan(&s.volume, &s.path, true);
        }
    }

    /// Volume et chemin relatif d'un dossier du disque.
    fn place(&self, path: &Path) -> Result<(Volume, String), String> {
        let path = path.canonicalize().map_err(|e| e.to_string())?;
        if !path.is_dir() {
            return Err(tr("Choisis un dossier.").into());
        }
        let list = self.inner.sys.volumes();
        let v = platform::volume_of(&list, &path).ok_or(tr("Disque inconnu."))?;
        let rel = path.strip_prefix(&v.mount).map_err(|e| e.to_string())?;
        let rel = rel.to_str().ok_or(tr("Nom de dossier illisible."))?.replace(std::path::MAIN_SEPARATOR, "/");
        Ok((v.clone(), rel))
    }

    /// Suit un dossier et ses sous-dossiers, là où ils sont.
    pub fn add_source(&self, path: &Path, agent: bool) -> Result<i64, String> {
        let (v, rel) = self.place(path)?;
        let mut lib = self.inner.write();
        if lib.sources.iter().any(|s| s.active && s.volume == v.uuid && path_under(&rel, &s.path)) {
            return Err(tr("Ce dossier est déjà dans la bibliothèque.").into());
        }
        lib.volumes.insert(v.uuid.clone(), (v.name.clone(), Some(v.mount.clone())));
        let id = match lib.sources.iter().find(|s| s.volume == v.uuid && s.path == rel) {
            Some(s) => s.id,
            None => {
                let id = lib.sources.iter().map(|s| s.id).max().unwrap_or(0) + 1;
                lib.sources.push(Source { id, volume: v.uuid.clone(), path: rel.clone(), active: false });
                id
            }
        };
        drop(lib);
        self.inner.save(vec![Write::Volume(v.uuid, v.name)]);
        self.inner.set_source(id, true);
        let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
        self.inner.record(tf!("Ajouter « {dossier} »", dossier = name), agent, Action::Source(id, true));
        Ok(id)
    }

    /// Retire un dossier de la bibliothèque ; rien ne change sur le disque.
    pub fn remove_source(&self, id: i64) {
        let name = self.inner.read().sources.iter().find(|s| s.id == id).map(|s| s.path.rsplit('/').next().unwrap_or_default().to_string()).unwrap_or_default();
        self.inner.set_source(id, false);
        self.inner.record(tf!("Retirer « {dossier} »", dossier = name), false, Action::Source(id, false));
    }

    /// Un dossier suivi a été déplacé : voici son nouvel emplacement.
    pub fn locate(&self, folder: FolderId, path: &Path) -> Result<(), String> {
        let (v, rel) = self.place(path)?;
        let mut lib = self.inner.write();
        let old = lib.folders.get(&folder).cloned().ok_or(tr("Dossier inconnu."))?;
        lib.volumes.insert(v.uuid.clone(), (v.name.clone(), Some(v.mount.clone())));
        // La source qui commence à ce dossier change d'adresse ; les photos se retrouvent à l'empreinte.
        let mut moved = None;
        if let Some(s) = lib.sources.iter_mut().find(|s| s.active && s.volume == old.volume && s.path == old.path) {
            (s.volume, s.path) = (v.uuid.clone(), rel.clone());
            moved = Some(s.clone());
            lib.refresh_active();
        }
        let known = lib.sources.iter().any(|s| s.active && s.volume == v.uuid && path_under(&rel, &s.path));
        drop(lib);
        self.inner.save(vec![Write::Volume(v.uuid.clone(), v.name)]);
        self.inner.save(moved.into_iter().map(Write::Source).collect());
        if !known {
            self.add_source(path, false)?;
        }
        self.inner.rewatch.fetch_add(1, Ordering::Relaxed);
        self.inner.ask_scan(&v.uuid, &rel, true);
        Ok(())
    }

    /// Oublie des photos manquantes (leurs fichiers n'existent déjà plus à cet endroit).
    pub fn forget_missing(&self, ids: &[PhotoId]) -> usize {
        let mut lib = self.inner.write();
        let ids: Vec<PhotoId> = ids.iter().copied().filter(|i| lib.get(*i).is_some_and(|p| p.missing)).collect();
        let gone: Vec<_> = ids.iter().filter_map(|i| lib.remove(*i)).collect();
        drop(lib);
        let n = gone.len();
        if n > 0 {
            self.inner.save(vec![Write::Forget(ids)]);
            self.inner.record(tn!(n, "Oublier {n} photo manquante", "Oublier {n} photos manquantes"), false, Action::Forget(gone));
            (self.inner.wake)();
        }
        n
    }

    // --- Historique ---

    /// Annule la dernière étape et renvoie son nom.
    pub fn undo(&self) -> Option<String> {
        let mut h = lock(&self.inner.history);
        // Des fichiers bougeraient : cela se demande à part (`undo_operation`).
        if h.last().is_some_and(|s| matches!(s.action, Action::Operation(_))) {
            return None;
        }
        let s = h.back()?;
        drop(h);
        self.apply(&s.action, true);
        Some(s.label.clone())
    }
    pub fn redo(&self) -> Option<String> {
        let s = lock(&self.inner.history).forward()?;
        self.apply(&s.action, false);
        Some(s.label.clone())
    }
    /// Annule la dernière étape si elle vient d'un agent.
    pub fn undo_agent(&self) -> Result<String, String> {
        let no = tr("Rien à annuler : la dernière modification n'est pas d'un agent.");
        match lock(&self.inner.history).last() {
            Some(Step { action: Action::Operation(id), agent: true, .. }) => return Err(tf!("La dernière modification est un rangement : annule-la avec undo_operation, operation_id {id}.", id = id)),
            Some(s) if s.agent => {}
            _ => return Err(no.into()),
        }
        self.undo().ok_or(no.into())
    }
    /// Photos que toucherait l'annulation (`true`) ou le rétablissement.
    pub fn history_weight(&self, back: bool) -> usize {
        let h = lock(&self.inner.history);
        let s = if back { h.last() } else { h.steps.get(h.done).map(|s| &**s) };
        s.map_or(0, |s| if let Action::Marks(l) = &s.action { l.len() } else { 0 })
    }
    /// Étapes, et combien sont en vigueur.
    pub fn history(&self) -> (Vec<Arc<Step>>, usize) {
        let h = lock(&self.inner.history);
        (h.steps.clone(), h.done)
    }
    /// Noms des étapes à annuler et à rétablir, et numéro de révision.
    pub fn history_tips(&self) -> (Option<String>, Option<String>, u64) {
        let h = lock(&self.inner.history);
        (h.last().map(|s| s.label.clone()), h.steps.get(h.done).map(|s| s.label.clone()), h.rev)
    }

    fn apply(&self, a: &Action, back: bool) {
        match a {
            Action::Marks(list) => {
                for part in list.chunks(CHUNK) {
                    let mut lib = self.inner.write();
                    let mut ids = Vec::with_capacity(part.len());
                    for (id, a, b) in part {
                        let (from, to) = if back { (b, a) } else { (a, b) };
                        if let Some(p) = lib.get_mut(*id) {
                            // Ce qu'une autre app a changé entre-temps est gardé.
                            p.marks = to.merge(from, &p.marks).0;
                            p.unsaved = true;
                            ids.push(*id);
                        }
                    }
                    drop(lib);
                    self.inner.save_photos(&ids);
                    self.inner.mark_dirty(&ids);
                    self.inner.breathe(list.len());
                }
            }
            Action::Collections(list) => self.put_collections(list, back),
            Action::Members(id, photos, add) => self.put_members(*id, photos, *add != back),
            Action::Stacks(list) => self.put_stacks(list, back),
            // S'annule avec `undo_operation`, après confirmation.
            Action::Operation(_) => {}
            Action::Source(id, added) => self.inner.set_source(*id, *added != back),
            Action::Forget(list) => {
                let mut lib = self.inner.write();
                let ids: Vec<PhotoId> = list.iter().map(|p| p.0.id).collect();
                if back {
                    for (p, s) in list {
                        lib.synced.insert(p.id, s.clone());
                        lib.insert(p.clone());
                    }
                    let journal = ids.iter().filter_map(|i| Some((*lib.imported.get(i)?, Some(*i), lib.get(*i)?.print))).collect();
                    drop(lib);
                    self.inner.save_photos(&ids);
                    self.inner.save(vec![Write::Imported(journal)]);
                    self.rejoin(&ids);
                } else {
                    ids.iter().for_each(|i| drop(lib.remove(*i)));
                    drop(lib);
                    self.inner.save(vec![Write::Forget(ids)]);
                }
            }
        }
        (self.inner.wake)();
    }

    // --- Cache et fin ---

    pub fn cache_size(&self) -> u64 {
        self.inner.cache.size()
    }
    pub fn clear_cache(&self) -> Result<(), String> {
        self.inner.cache.clear().map_err(|e| e.to_string())?;
        self.inner.refill.store(true, Ordering::Relaxed);
        Ok(())
    }

    /// Attend que le catalogue soit écrit.
    pub fn flush(&self) {
        let (tx, rx) = channel();
        let _ = lock(&self.inner.db).send(ToDb::Flush(tx));
        let _ = rx.recv_timeout(Duration::from_secs(10));
    }

    /// Chemin actuel d'une photo, si son disque est branché.
    pub fn path(&self, id: PhotoId) -> Option<PathBuf> {
        let lib = self.inner.read();
        lib.path(lib.get(id)?)
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        // La copie en cours est nettoyée ; ce qui est copié reste.
        self.cancel_import();
        self.cancel_sort();
        self.cancel_frames();
        self.stop_duplicates();
        let dups = lock(&self.inner.dups.thread).take();
        if let Some(t) = dups {
            let _ = t.join();
        }
        let frames = lock(&self.inner.frames.run).thread.take();
        if let Some(t) = frames {
            let _ = t.join();
        }
        let sort = lock(&self.inner.sorts).thread.take();
        if let Some(t) = sort {
            let _ = t.join();
        }
        let import = lock(&self.inner.imports).thread.take();
        if let Some(t) = import {
            let _ = t.join();
        }
        // En mode automatique, rien ne reste en attente.
        if self.inner.options().xmp == XmpMode::Auto {
            self.inner.write_sidecars(true);
        }
        self.flush();
        self.inner.stop.store(true, Ordering::Relaxed);
        self.inner.bell.notify_all();
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

/// Le seul fil qui écrit dans la base : il regroupe ce qui arrive en une transaction.
fn write_loop(i: &Inner, db: &mut Db, rx: &Receiver<ToDb>) {
    loop {
        let first = match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(m) => m,
            Err(_) if i.stopped() => return,
            Err(_) => continue,
        };
        let (mut list, mut waiting) = (Vec::new(), Vec::new());
        for m in std::iter::once(first).chain(rx.try_iter()) {
            match m {
                ToDb::Write(w) => list.extend(w),
                ToDb::Photos(ids) => {
                    for part in ids.chunks(CHUNK) {
                        let lib = i.read();
                        list.extend(part.iter().filter_map(|id| Some(Write::Photo(Box::new((lib.get(*id)?.clone(), lib.synced.get(id).cloned().unwrap_or_default()))))));
                    }
                }
                ToDb::Flush(tx) => waiting.push(tx),
            }
        }
        let mut ok = true;
        i.step();
        if !list.is_empty()
            && let Err(e) = db.write(&list)
        {
            // Une base occupée un instant : une seconde chance, puis un message.
            std::thread::sleep(Duration::from_millis(300));
            if db.write(&list).is_err() {
                ok = false;
                i.notice(tf!("Le catalogue n'a pas pu être enregistré : {e}", e = e));
            }
        }
        waiting.into_iter().for_each(|w| {
            let _ = w.send(ok);
        });
    }
}
