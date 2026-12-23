//! Rangement et renommage : déplacer, copier, et tout annuler.
//!
//! Chaque fichier est inscrit au journal avant d'être touché. Sur le même disque, il est renommé
//! sans jamais remplacer un autre ; vers un autre disque, il est copié, relu et comparé, puis
//! l'original va à la Corbeille. Un RAW, son JPEG et leurs XMP bougent ensemble ou pas du tout.
//! Après une coupure, `recover` regarde le disque et remet chaque groupe d'un seul côté.

use crate::import::{Fail, bump, copy_file, stems};
use crate::rules::{Sim, find_collection};
use crate::scan::{io_text, mtime};
use crate::{Action, Engine, Inner, Phase, lock};
use shelfcraft_catalog::Write;
use shelfcraft_core::rules::{Act, Clash};
use shelfcraft_core::settings::XmpMode;
use shelfcraft_core::*;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const TEMP: &str = ".shelfcraft-tri-";
/// Le journal s'écrit par paquets : une attente du disque pour cent photos, pas pour chacune.
const PACK: usize = 100;

#[derive(Clone, Debug, Default)]
pub struct SortState {
    /// Opération du journal ; 0 : pas encore commencée.
    pub id: i64,
    pub name: String,
    pub phase: Phase,
    pub kind: OpKind,
    /// Remet les photos à leur place.
    pub undo: bool,
    pub agent: bool,
    /// Action d'agent qui l'a demandée.
    pub act: i64,
    /// Photos.
    pub total: usize,
    pub done: usize,
    pub errors: Vec<(String, String)>,
    pub message: Option<String>,
}

#[derive(Default)]
pub struct Sorts {
    pub state: Option<SortState>,
    pub thread: Option<std::thread::JoinHandle<()>>,
    /// Dernière simulation d'un agent.
    sim: Option<(i64, Arc<Sim>)>,
    count: i64,
}

pub(crate) enum Bad {
    /// Ce groupe seulement.
    Skip(String),
    /// Rien d'autre ne pourra être fait.
    Halt(String),
    Cancelled,
    /// Essais : comme une panne, sans rien nettoyer.
    Cut,
}

impl From<Fail> for Bad {
    fn from(f: Fail) -> Bad {
        match f {
            Fail::Skip(m) => Bad::Skip(m),
            Fail::Stop(m) => Bad::Halt(m),
            Fail::Cancelled => Bad::Cancelled,
        }
    }
}

/// Un groupe à déplacer ou à copier.
struct Task {
    copy: bool,
    photos: Vec<(Option<PhotoId>, String)>,
    from: (String, String),
    to: (String, String),
    /// Nom commun, avant et après.
    stem: String,
    new: String,
    /// Première moitié d'un échange de noms : la photo passe par un nom provisoire.
    half: bool,
    /// Seconde moitié : attend que tout le reste soit fait.
    late: bool,
}

/// Met les déplacements dans un ordre où chaque nom est libre à son tour. Une photo peut prendre le
/// nom qu'une autre quitte ; deux photos qui échangent leurs noms passent par un nom provisoire.
fn untangle(tasks: Vec<Task>, op: i64) -> Vec<Task> {
    type Key = (String, String, String);
    let from = |t: &Task| -> Key { (t.from.0.clone(), t.from.1.to_lowercase(), t.stem.to_lowercase()) };
    let to = |t: &Task| -> Key { (t.to.0.clone(), t.to.1.to_lowercase(), t.new.to_lowercase()) };
    let at: std::collections::HashMap<Key, usize> = tasks.iter().enumerate().filter(|t| !t.1.copy).map(|(k, t)| (from(t), k)).collect();
    // Qui doit partir avant : celle qui occupe la place voulue.
    let before: Vec<Option<usize>> = tasks.iter().map(|t| at.get(&to(t)).copied()).collect();
    let mut state = vec![0u8; tasks.len()];
    let (mut order, mut split) = (Vec::with_capacity(tasks.len()), HashSet::new());
    for k in 0..tasks.len() {
        let (mut path, mut next) = (Vec::new(), Some(k));
        while let Some(n) = next.filter(|n| state[*n] == 0) {
            state[n] = 1;
            path.push(n);
            next = before[n];
        }
        // On retombe sur ce chemin : un cercle. Un seul nom provisoire suffit à l'ouvrir.
        if let Some(n) = next.filter(|n| state[*n] == 1) {
            split.insert(n);
        }
        for n in path.into_iter().rev() {
            state[n] = 2;
            order.push(n);
        }
    }
    let mut slots: Vec<Option<Task>> = tasks.into_iter().map(Some).collect();
    let (mut first, mut middle, mut last) = (Vec::new(), Vec::new(), Vec::new());
    for n in order {
        let Some(t) = slots[n].take() else { continue };
        if !split.contains(&n) {
            middle.push(t);
            continue;
        }
        let hop = format!("{}-shelfcraft-{op}-{n}", t.stem);
        let moved = |name: &str| format!("{hop}{}", name.get(t.stem.len()..).unwrap_or_default());
        last.push(Task { copy: false, photos: t.photos.iter().map(|p| (p.0, moved(&p.1))).collect(), from: t.from.clone(), to: t.to.clone(), stem: hop.clone(), new: t.new.clone(), half: false, late: true });
        first.push(Task { to: t.from.clone(), new: hop.clone(), half: true, ..t });
    }
    first.into_iter().chain(middle).chain(last).collect()
}

fn join(a: &str, b: &str) -> String {
    if a.is_empty() || b.is_empty() { format!("{a}{b}") } else { format!("{a}/{b}") }
}

pub(crate) fn split(p: &str) -> (&str, &str) {
    p.rsplit_once('/').unwrap_or(("", p))
}

fn stem_of(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |s| s.0)
}

pub(crate) fn there(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok()
}

/// XMP d'un groupe, avec leur vrai nom sur le disque.
pub(crate) fn sidecars(dir: &Path, stem: &str, names: &[(Option<PhotoId>, String)]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for n in std::iter::once(stem).chain(names.iter().map(|n| n.1.as_str())) {
        for ext in ["xmp", "XMP"] {
            let p = dir.join(format!("{n}.{ext}"));
            if !std::fs::symlink_metadata(&p).is_ok_and(|m| m.is_file()) {
                continue;
            }
            // Un Mac ne distingue pas « a.xmp » et « a.XMP » : le même fichier ne compte qu'une fois.
            let real = p.canonicalize().ok().and_then(|p| Some(p.file_name()?.to_str()?.to_string())).filter(|r| r.to_lowercase() == format!("{n}.{ext}").to_lowercase()).unwrap_or_else(|| format!("{n}.{ext}"));
            if !out.contains(&real) {
                out.push(real);
            }
        }
    }
    out
}

/// Mêmes octets, lus sur le disque.
fn same_content(sys: &dyn Platform, a: &Path, b: &Path) -> bool {
    use std::io::Read;
    let open = |p: &Path| std::fs::File::open(p).inspect(|f| sys.uncached(f));
    let (Ok(mut a), Ok(mut b)) = (open(a), open(b)) else { return false };
    let (mut x, mut y) = (vec![0u8; 1 << 20], vec![0u8; 1 << 20]);
    let fill = |f: &mut std::fs::File, buf: &mut [u8]| -> std::io::Result<usize> {
        let mut n = 0;
        while n < buf.len() {
            match f.read(&mut buf[n..])? {
                0 => break,
                k => n += k,
            }
        }
        Ok(n)
    };
    loop {
        match (fill(&mut a, &mut x), fill(&mut b, &mut y)) {
            (Ok(n), Ok(m)) if n == m && x[..n] == y[..n] => {
                if n == 0 {
                    return true;
                }
            }
            _ => return false,
        }
    }
}

pub(crate) struct Run<'a> {
    pub i: &'a Inner,
    pub op: Operation,
    /// Prochain numéro de ligne et de groupe du journal.
    pub n: i64,
    pub group: i64,
    clash: Clash,
    /// Dossiers où des copies sont arrivées : à parcourir à la fin.
    fresh: BTreeSet<(String, String)>,
    last: Instant,
}

impl Inner {
    pub(crate) fn sort_state(&self, f: impl FnOnce(&mut SortState)) {
        if let Some(s) = &mut lock(&self.sorts).state {
            f(s);
        }
        (self.wake)();
    }
    pub(crate) fn tick(&self) -> Result<(), Bad> {
        if self.fuse.load(Ordering::Relaxed) == i64::MAX || self.fuse.fetch_sub(1, Ordering::Relaxed) > 0 { Ok(()) } else { Err(Bad::Cut) }
    }
    pub(crate) fn at(&self, p: &(String, String)) -> Result<PathBuf, Bad> {
        let lib = self.read();
        lib.resolve(&p.0, &p.1).ok_or_else(|| Bad::Halt(tf!("Le disque « {nom} » n'est plus accessible.", nom = lib.volumes.get(&p.0).map_or("?", |v| v.0.as_str()))))
    }

    /// Le dossier dans la bibliothèque, avec ceux qui le contiennent, pour que l'arborescence soit
    /// complète.
    pub(crate) fn folder_row(&self, lib: &mut crate::Library, at: &(String, String), w: &mut Vec<Write>) -> FolderId {
        let root = lib.sources.iter().filter(|s| s.active && s.volume == at.0 && path_under(&at.1, &s.path)).map(|s| s.path.clone()).min_by_key(String::len).unwrap_or_else(|| at.1.clone());
        let mut path = root.clone();
        let mut rest = at.1[root.len()..].split('/').filter(|p| !p.is_empty());
        loop {
            let (id, new) = lib.folder(&at.0, &path);
            if new && let Some(f) = lib.folders.get(&id) {
                w.push(Write::Folder(f.clone()));
            }
            match rest.next() {
                Some(p) => path = join(&path, p),
                None => return id,
            }
        }
    }

    /// Les photos d'un groupe ont changé de place : la bibliothèque suit.
    fn adopt(&self, files: &[OpFile]) {
        let mut w = Vec::new();
        let mut ids = Vec::new();
        let mut lib = self.write();
        for f in files.iter().filter(|f| f.done && !f.copy) {
            let Some(id) = f.photo.filter(|p| lib.get(*p).is_some()) else { continue };
            let (dir, name) = split(&f.to.1);
            let folder = self.folder_row(&mut lib, &(f.to.0.clone(), dir.to_string()), &mut w);
            lib.relocate(id, folder, name);
            let time = lib.resolve(&f.to.0, &f.to.1).and_then(|p| std::fs::metadata(p).ok()).map(|m| mtime(&m));
            if let (Some(p), Some(t)) = (lib.get_mut(id), time) {
                p.mtime = t;
            }
            ids.push(id);
        }
        drop(lib);
        self.save(w);
        self.save_photos(&ids);
    }

    // --- Après une coupure -------------------------------------------------------------------------

    /// Remet d'accord le disque, le journal et la bibliothèque. Un groupe à moitié déplacé revient à
    /// son point de départ, ou finit d'arriver si ses originaux sont déjà à la Corbeille.
    fn recover_moves(&self, mut op: Operation, files: Vec<OpFile>) {
        let mut groups: BTreeMap<i64, Vec<OpFile>> = BTreeMap::new();
        for f in files {
            groups.entry(f.group).or_default().push(f);
        }
        let paths = |f: &OpFile| {
            let lib = self.read();
            Some((lib.resolve(&f.from.0, &f.from.1)?, lib.resolve(&f.to.0, &f.to.1)?))
        };
        // Un disque débranché : on ne peut rien affirmer. L'opération attend, telle quelle.
        if groups.values().flatten().any(|f| paths(f).is_none()) {
            return;
        }
        let _one = lock(&self.scanning);
        let _w = lock(&self.writing);
        let mut dirs: HashSet<PathBuf> = HashSet::new();
        let mut done = 0;
        // Du dernier groupe au premier : un renommage peut donner à une photo le nom qu'une autre vient
        // de quitter. `taken` : les noms où une photo suivante est bien arrivée.
        let mut taken: HashSet<PathBuf> = HashSet::new();
        // Les noms qu'une photo n'a fait que traverser, et les photos dont la place est déjà connue.
        let mut passed: HashSet<PathBuf> = HashSet::new();
        let mut settled: HashSet<PhotoId> = HashSet::new();
        for g in groups.values_mut().rev() {
            let list: Vec<(PathBuf, PathBuf)> = g.iter().filter_map(paths).collect();
            dirs.extend(list.iter().filter_map(|l| l.1.parent().map(Path::to_path_buf)));
            for (f, (from, to)) in g.iter().zip(&list) {
                // Nom réservé, resté vide.
                if f.size > 0 && there(from) && std::fs::metadata(to).is_ok_and(|m| m.len() == 0) {
                    let _ = self.sys.trash(to);
                }
            }
            let still = |a: &Path| there(a) && !taken.contains(a);
            let at: Vec<(bool, bool)> = list.iter().map(|(a, b)| (still(a), there(b) || passed.contains(b))).collect();
            let copy = g.iter().any(|f| f.copy);
            if copy {
                let whole = list.iter().all(|(a, b)| there(b) && same_content(&*self.sys, a, b)) || g.iter().all(|f| f.done);
                if !whole {
                    self.discard(&list);
                }
                g.iter_mut().for_each(|f| f.done = whole);
            } else if at.iter().all(|a| !a.0 && a.1) {
                g.iter_mut().for_each(|f| f.done = true);
            } else if g.iter().any(|f| f.from.0 != f.to.0) {
                if at.iter().any(|a| !a.0 && a.1) {
                    // La Corbeille a commencé à servir, donc toutes les copies sont arrivées et vérifiées.
                    for ((a, b), f) in list.iter().zip(g.iter_mut()) {
                        if there(a) && there(b) && same_content(&*self.sys, a, b) {
                            let _ = self.sys.trash(a);
                        }
                        f.done = there(b);
                    }
                } else {
                    self.discard(&list);
                    g.iter_mut().for_each(|f| f.done = false);
                }
            } else {
                for ((a, b), f) in list.iter().zip(g.iter_mut()) {
                    if !still(a) && there(b) {
                        f.done = self.sys.rename_new(b, a).is_err();
                    } else {
                        f.done = false;
                    }
                }
            }
            // Une copie inachevée a pu être vue par un parcours avant d'être jetée.
            let gone: Vec<PhotoId> = {
                let lib = self.read();
                let seen = |f: &OpFile| {
                    let (dir, name) = split(&f.to.1);
                    lib.folder_id(&f.to.0, dir).and_then(|d| lib.in_folder(d)).and_then(|m| m.get(name)).copied().filter(|id| Some(*id) != f.photo)
                };
                g.iter().zip(&list).filter(|(f, l)| (f.copy || f.from.0 != f.to.0) && !f.done && !there(&l.1)).filter_map(|(f, _)| seen(f)).collect()
            };
            if !gone.is_empty() {
                let mut lib = self.write();
                gone.iter().for_each(|id| drop(lib.remove(*id)));
                drop(lib);
                self.save(vec![Write::Forget(gone)]);
            }
            taken.extend(g.iter().zip(&list).filter(|x| x.0.done).map(|x| x.1.1.clone()));
            passed.extend(g.iter().zip(&list).filter(|x| x.0.done).map(|x| x.1.0.clone()));
            let last: Vec<OpFile> = g.iter().filter(|f| f.photo.is_none_or(|p| !settled.contains(&p))).cloned().collect();
            self.adopt(&last);
            let new: Vec<PhotoId> = last.iter().filter(|f| f.done).filter_map(|f| f.photo).collect();
            done += new.len();
            settled.extend(new);
        }
        for d in dirs {
            let mine = format!("{TEMP}{}-", op.id);
            for e in std::fs::read_dir(d).into_iter().flatten().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(&mine)) {
                let _ = std::fs::remove_file(e.path());
            }
        }
        op.state = OpState::Stopped;
        op.done = done;
        self.save(vec![Write::OpFiles(groups.into_values().flatten().collect()), Write::Operation(Box::new(op.clone()))]);
        let mut lib = self.write();
        lib.operations.insert(op.id, op.clone());
        lib.rev += 1;
        drop(lib);
        self.notice(tf!("« {nom} » a été interrompu : {n} photos sur {total} étaient faites. Le journal des opérations permet de les remettre à leur place.", nom = op.name, n = op.done, total = op.photos));
    }

    /// Copies d'un groupe inachevé dont l'original est toujours là, identique.
    fn discard(&self, list: &[(PathBuf, PathBuf)]) {
        for (a, b) in list {
            if there(a) && there(b) && same_content(&*self.sys, a, b) {
                let _ = self.sys.trash(b);
            }
        }
    }
}

impl Inner {
    /// Après une coupure, selon ce que faisait l'opération.
    pub fn recover(&self, op: Operation, files: Vec<OpFile>, rewrites: Vec<Rewrite>) {
        match op.extra.kind {
            OpKind::Sort | OpKind::Rename => self.recover_moves(op, files),
            OpKind::Rotate | OpKind::Embed => self.recover_rewrites(op, rewrites),
            OpKind::Trash => self.recover_trash(op, files),
        }
    }
}

impl<'a> Run<'a> {
    pub fn new(i: &'a Inner, op: Operation, clash: Clash) -> Run<'a> {
        Run { i, op, n: 0, group: 0, clash, fresh: BTreeSet::new(), last: Instant::now() }
    }
}

impl Run<'_> {
    pub fn save(&mut self, files: &[OpFile]) {
        let mut w = Vec::new();
        if !files.is_empty() {
            w.push(Write::OpFiles(files.to_vec()));
        }
        if files.is_empty() || self.last.elapsed() > Duration::from_millis(300) {
            self.last = Instant::now();
            w.push(Write::Operation(Box::new(self.op.clone())));
        }
        self.i.save(w);
    }
    /// Sur le disque, ou on n'y touche pas.
    pub fn swear(&self, files: &[OpFile]) -> Result<(), Bad> {
        let w = vec![Write::Operation(Box::new(self.op.clone())), Write::OpFiles(files.to_vec())];
        if self.i.save_now(w) { Ok(()) } else { Err(Bad::Halt(tr("Le journal n'a pas pu être écrit : rien n'est déplacé sans lui.").into())) }
    }

    fn rows(&mut self, t: &Task) -> Result<Vec<OpFile>, Bad> {
        let dir = self.i.at(&t.from)?;
        self.group += 1;
        let names: Vec<(Option<PhotoId>, String)> = t.photos.iter().cloned().chain(sidecars(&dir, &t.stem, &t.photos).into_iter().map(|n| (None, n))).collect();
        let mut out = Vec::new();
        for (photo, name) in names {
            let size = std::fs::metadata(dir.join(&name)).map_err(|e| Bad::Skip(if e.kind() == ErrorKind::NotFound { tr("Fichier introuvable").into() } else { io_text(&e) }))?.len();
            out.push(self.row(t, photo, &name, size));
        }
        Ok(out)
    }
    fn row(&mut self, t: &Task, photo: Option<PhotoId>, name: &str, size: u64) -> OpFile {
        self.n += 1;
        let tail = name.get(t.stem.len()..).unwrap_or_default();
        OpFile { op: self.op.id, n: self.n, group: self.group, photo, copy: t.copy, from: (t.from.0.clone(), join(&t.from.1, name)), to: (t.to.0.clone(), join(&t.to.1, &format!("{}{tail}", t.new))), size, done: false }
    }

    /// Crée le dossier d'arrivée ; ceux qui manquent sont notés, pour les retirer en annulant.
    fn make_dir(&mut self, at: &(String, String)) -> Result<PathBuf, Bad> {
        let dir = self.i.at(at)?;
        if dir.is_dir() {
            return Ok(dir);
        }
        let root = self.i.at(&(at.0.clone(), String::new()))?;
        if !root.is_dir() {
            return Err(Bad::Halt(tr("Le disque de destination n'est plus accessible.").into()));
        }
        let mut path = String::new();
        for p in at.1.split('/') {
            path = join(&path, p);
            if !there(&root.join(&path)) {
                self.op.extra.folders.push((at.0.clone(), path.clone()));
            }
        }
        self.swear(&[])?;
        self.i.tick()?;
        std::fs::create_dir_all(&dir).map_err(|e| Bad::Skip(tf!("Dossier impossible à créer : {e}", e = io_text(&e))))?;
        Ok(dir)
    }

    /// XMP apparus depuis que le groupe est inscrit : une note vient d'être posée.
    fn late(&mut self, t: &Task, files: &mut Vec<OpFile>, dir: &Path) -> Result<(), Bad> {
        let new: Vec<String> = sidecars(dir, &t.stem, &t.photos).into_iter().filter(|n| !files.iter().any(|f| split(&f.from.1).1 == n)).collect();
        // Un XMP inscrit peut aussi avoir disparu.
        files.retain(|f| f.photo.is_some() || there(&dir.join(split(&f.from.1).1)) || t.photos.iter().any(|p| p.1 == split(&f.from.1).1));
        if new.is_empty() {
            return Ok(());
        }
        let group = self.group;
        self.group = files[0].group;
        for n in new {
            let row = self.row(t, None, &n, 0);
            files.push(row);
        }
        self.group = group;
        self.swear(files)
    }

    /// Trouve un nom libre pour tout le groupe ; le journal le connaît avant le disque.
    fn free_name(&mut self, t: &mut Task, files: &mut [OpFile], to: &Path, force: bool) -> Result<(), Bad> {
        if !force && !files.iter().any(|f| there(&to.join(split(&f.to.1).1))) {
            return Ok(());
        }
        if self.clash == Clash::Stop {
            return Err(Bad::Skip(tr("Ce nom est déjà pris à l'arrivée").into()));
        }
        t.new = bump(&t.stem, &stems(to), 1);
        for f in files.iter_mut() {
            let tail = split(&f.from.1).1.get(t.stem.len()..).unwrap_or_default().to_string();
            f.to.1 = join(&t.to.1, &format!("{}{tail}", t.new));
        }
        self.swear(files)
    }

    /// Déplace un groupe sur le même disque. `false` : ce n'en était pas un, il faut copier.
    fn rename(&mut self, t: &mut Task, files: &mut Vec<OpFile>, from: &Path, to: &Path) -> Result<bool, Bad> {
        let i = self.i;
        let _one = lock(&i.scanning);
        let _w = lock(&i.writing);
        self.late(t, files, from)?;
        let mut force = false;
        'again: for _ in 0..100 {
            self.free_name(t, files, to, force)?;
            let pairs: Vec<(PathBuf, PathBuf)> = files.iter().map(|f| (from.join(split(&f.from.1).1), to.join(split(&f.to.1).1))).collect();
            for (k, (a, b)) in pairs.iter().enumerate() {
                i.tick()?;
                if let Err(e) = i.sys.rename_new(a, b) {
                    for (a, b) in pairs[..k].iter().rev() {
                        i.sys.rename_new(b, a).map_err(|e| Bad::Halt(io_text(&e)))?;
                    }
                    match e.kind() {
                        ErrorKind::AlreadyExists => {
                            force = true;
                            continue 'again;
                        }
                        ErrorKind::CrossesDevices => return Ok(false),
                        ErrorKind::ReadOnlyFilesystem => return Err(Bad::Halt(tr("Ce disque est en lecture seule.").into())),
                        _ => return Err(Bad::Skip(io_text(&e))),
                    }
                }
            }
            i.tick()?;
            files.iter_mut().for_each(|f| f.done = true);
            i.adopt(files);
            return Ok(true);
        }
        Err(Bad::Skip(tr("Ce nom est déjà pris à l'arrivée").into()))
    }

    /// Copie vérifiée d'un groupe ; pour un déplacement, les originaux vont ensuite à la Corbeille.
    fn copy(&mut self, t: &mut Task, files: &mut Vec<OpFile>, from: &Path, to: &Path) -> Result<(), Bad> {
        let mut temps: Vec<PathBuf> = Vec::new();
        let r = self.copy_inner(t, files, from, to, &mut temps);
        if !matches!(r, Ok(()) | Err(Bad::Cut)) {
            temps.iter().for_each(|t| drop(std::fs::remove_file(t)));
        }
        r
    }

    fn copy_inner(&mut self, t: &mut Task, files: &mut Vec<OpFile>, from: &Path, to: &Path, temps: &mut Vec<PathBuf>) -> Result<(), Bad> {
        let i = self.i;
        let id = self.op.id;
        let look = |p: &Path| std::fs::metadata(p).map(|m| (m.len(), mtime(&m))).map_err(|e| Bad::Skip(io_text(&e)));
        let one = |f: &OpFile, temps: &mut Vec<PathBuf>| -> Result<(u64, i64), Bad> {
            i.tick()?;
            let (src, tmp) = (from.join(split(&f.from.1).1), to.join(format!("{TEMP}{id}-{}.tmp", f.n)));
            let before = look(&src)?;
            temps.push(tmp.clone());
            let go = || copy_file(&*i.sys, &src, &tmp, &i.sort_stop, &mut |_| {});
            match go() {
                Err(Fail::Skip(_)) => {
                    // Un contact fugitif ne condamne pas la photo : une seconde chance.
                    let _ = std::fs::remove_file(&tmp);
                    go()?;
                }
                r => r?,
            }
            Ok(before)
        };
        let photos = files.iter().filter(|f| t.photos.iter().any(|p| p.1 == split(&f.from.1).1)).count();
        let mut seen = Vec::new();
        for f in &files[..photos] {
            seen.push(one(f, temps)?);
        }
        let _one = lock(&i.scanning);
        let _w = lock(&i.writing);
        self.late(t, files, from)?;
        // Les XMP, minuscules, pendant que personne ne les écrit.
        for f in &files[photos..] {
            seen.push(one(f, temps)?);
        }
        for (f, s) in files.iter().zip(&seen) {
            if look(&from.join(split(&f.from.1).1))? != *s {
                return Err(Bad::Skip(tr("Le fichier a changé pendant la copie").into()));
            }
        }
        let mut force = false;
        let mut left = 100;
        let names = 'again: loop {
            self.free_name(t, files, to, force)?;
            let names: Vec<PathBuf> = files.iter().map(|f| to.join(split(&f.to.1).1)).collect();
            for (k, (tmp, b)) in temps.iter().zip(&names).enumerate() {
                i.tick()?;
                if let Err(e) = i.sys.rename_new(tmp, b) {
                    for (tmp, b) in temps.iter().zip(&names[..k]) {
                        i.sys.rename_new(b, tmp).map_err(|e| Bad::Halt(io_text(&e)))?;
                    }
                    left -= 1;
                    if e.kind() == ErrorKind::AlreadyExists && left > 0 {
                        force = true;
                        continue 'again;
                    }
                    return Err(Bad::Skip(io_text(&e)));
                }
            }
            break names;
        };
        if !t.copy {
            for (k, f) in files.iter().enumerate() {
                i.tick()?;
                let src = from.join(split(&f.from.1).1);
                if let Err(e) = i.sys.trash(&src) {
                    if k == 0 {
                        // Rien n'a bougé : ce sont nos copies qui s'en vont, les originaux restent.
                        if there(&src) {
                            names.iter().for_each(|n| drop(std::fs::remove_file(n)));
                        }
                        return Err(Bad::Skip(tf!("L'original n'a pas pu aller à la Corbeille : {e}", e = e)));
                    }
                    let name = split(&f.from.1).1.to_string();
                    i.sort_state(|s| s.errors.push((name, tf!("Copiée, mais l'original est resté en place : {e}", e = e))));
                }
            }
        }
        i.tick()?;
        files.iter_mut().for_each(|f| f.done = true);
        if t.copy {
            self.fresh.insert(t.to.clone());
        } else {
            i.adopt(files);
        }
        Ok(())
    }

    fn one(&mut self, t: &mut Task, files: &mut Vec<OpFile>) -> Result<(), Bad> {
        let from = self.i.at(&t.from)?;
        let to = self.make_dir(&t.to)?;
        if t.from.0 == t.to.0 && !t.copy && self.rename(t, files, &from, &to)? {
            return Ok(());
        }
        self.copy(t, files, &from, &to)
    }

    fn all(&mut self, tasks: Vec<Task>) -> Result<(), Bad> {
        let i = self.i;
        let mut tasks = tasks.into_iter().peekable();
        loop {
            let mut pack: Vec<(Task, Vec<OpFile>)> = Vec::new();
            while let Some(t) = tasks.next_if(|t| pack.is_empty() || pack.len() < PACK && !t.late) {
                match self.rows(&t) {
                    Ok(r) => pack.push((t, r)),
                    Err(Bad::Skip(m)) => self.failed(&t, m),
                    Err(e) => return Err(e),
                }
            }
            if pack.is_empty() {
                if tasks.peek().is_none() {
                    return Ok(());
                }
                continue;
            }
            self.swear(&pack.iter().flat_map(|p| p.1.iter().cloned()).collect::<Vec<_>>())?;
            for (mut t, mut files) in pack {
                if i.sort_stop.load(Ordering::Relaxed) {
                    return Err(Bad::Cancelled);
                }
                match self.one(&mut t, &mut files) {
                    Ok(()) => {
                        self.op.done += if t.half { 0 } else { t.photos.len() };
                        self.save(&files);
                        let done = self.op.done;
                        i.sort_state(|s| s.done = done);
                    }
                    Err(Bad::Skip(m)) => {
                        // Le disque a pu partir : inutile d'échouer mille fois.
                        for at in [&t.from, &t.to] {
                            if !i.at(&(at.0.clone(), String::new()))?.is_dir() {
                                return Err(Bad::Halt(tr("Un disque n'est plus accessible. Ce qui est fait est complet.").into()));
                            }
                        }
                        self.failed(&t, m);
                    }
                    Err(e) => return Err(e),
                }
            }
        }
    }
    fn failed(&self, t: &Task, m: String) {
        let name = t.photos.first().map(|p| p.1.clone()).unwrap_or_default();
        self.i.sort_state(|s| s.errors.push((name, m)));
    }

    /// Mots-clés, couleurs et collections. L'avant est au journal d'abord.
    fn marks(&mut self, sim: &Sim) -> Result<(), Bad> {
        let i = self.i;
        i.tick()?;
        let mut new: BTreeMap<PhotoId, (Marks, Marks)> = BTreeMap::new();
        let mut members: BTreeMap<String, Vec<PhotoId>> = BTreeMap::new();
        {
            let lib = i.read();
            for l in sim.lines.iter().filter(|l| l.status.goes()) {
                for id in &l.chosen {
                    let Some(p) = lib.get(*id) else { continue };
                    let m = &mut new.entry(*id).or_insert_with(|| (p.marks.clone(), p.marks.clone())).1;
                    match l.act.as_deref() {
                        Some(Act::Keyword { keyword }) => m.keywords = keywords::tidy(std::mem::take(&mut m.keywords).into_iter().chain([keyword.clone()])),
                        Some(Act::Color { color }) => m.label = Label::ALL.into_iter().find(|l| l.code() == color),
                        Some(Act::Collect { collection }) => members.entry(collection.clone()).or_default().push(*id),
                        _ => {}
                    }
                }
            }
        }
        new.retain(|_, (a, b)| a != b);
        let mut w = Vec::new();
        let mut lib = i.write();
        for (name, ids) in members {
            let c = find_collection(&lib, &name, true).unwrap_or_else(|| {
                lib.last_collection += 1;
                let c = Collection { id: lib.last_collection, parent: None, name: name.trim().into(), content: Content::Album };
                self.op.extra.albums.push(c.id);
                w.push(Write::Collection(c.clone()));
                let id = c.id;
                lib.collections.insert(id, c);
                id
            });
            let m = lib.members.entry(c).or_default();
            let ids: Vec<PhotoId> = ids.into_iter().filter(|i| m.insert(*i)).collect();
            w.push(Write::Members(c, ids.clone(), Vec::new()));
            self.op.extra.members.push((c, ids));
        }
        self.op.extra.marks = new.into_iter().map(|(id, (a, b))| (id, a, b)).collect();
        for (id, _, m) in &self.op.extra.marks {
            if let Some(p) = lib.get_mut(*id) {
                p.marks = m.clone();
                p.unsaved = true;
            }
        }
        lib.rev += 1;
        drop(lib);
        self.save(&[]);
        i.save(w);
        let ids: Vec<PhotoId> = self.op.extra.marks.iter().map(|m| m.0).collect();
        i.save_photos(&ids);
        i.mark_dirty(&ids);
        Ok(())
    }

    /// Défait ce qui n'est pas un déplacement : copies, marques, collections, dossiers créés.
    pub fn revert(&mut self, old: &Operation, copies: &[OpFile]) -> Result<(), Bad> {
        let i = self.i;
        for f in copies {
            i.tick()?;
            let _one = lock(&i.scanning);
            let path = i.at(&f.to)?;
            if !there(&path) {
                continue;
            }
            let (dir, name) = split(&f.to.1);
            // Un XMP écrit depuis, à côté de la copie, part avec elle.
            if f.photo.is_some() && let Some(d) = path.parent() {
                let more = sidecars(d, stem_of(name), &[(None, name.to_string())]);
                for m in more.iter().filter(|m| !copies.iter().any(|c| c.to.0 == f.to.0 && c.to.1 == join(dir, m))) {
                    let _ = i.sys.trash(&d.join(m));
                }
            }
            if let Err(e) = i.sys.trash(&path) {
                i.sort_state(|s| s.errors.push((name.to_string(), tf!("La copie n'a pas pu aller à la Corbeille : {e}", e = e))));
                continue;
            }
            let mut lib = i.write();
            let gone = lib.folder_id(&f.to.0, dir).and_then(|d| lib.in_folder(d)).and_then(|m| m.get(name)).copied();
            if let Some(id) = gone {
                lib.remove(id);
                drop(lib);
                i.save(vec![Write::Forget(vec![id])]);
            }
        }
        i.tick()?;
        let x = &old.extra;
        let mut w = Vec::new();
        let mut ids = Vec::new();
        let mut lib = i.write();
        for (id, before, after) in &x.marks {
            if let Some(p) = lib.get_mut(*id) {
                // Ce qui a changé depuis est gardé.
                p.marks = p.marks.merge(after, before).0;
                p.unsaved = true;
                ids.push(*id);
            }
        }
        for (c, list) in &x.members {
            if let Some(m) = lib.members.get_mut(c) {
                m.retain(|p| !list.contains(p));
            }
            w.push(Write::Members(*c, Vec::new(), list.clone()));
        }
        for c in &x.albums {
            if lib.members.get(c).is_none_or(HashSet::is_empty) {
                lib.collections.remove(c);
                lib.members.remove(c);
                w.push(Write::DropCollection(*c));
            }
        }
        lib.rev += 1;
        drop(lib);
        i.save(w);
        i.save_photos(&ids);
        i.mark_dirty(&ids);
        // Les plus profonds d'abord ; un dossier où il reste quelque chose n'est pas touché.
        for f in x.folders.iter().rev() {
            if let Ok(p) = i.at(f) {
                let _ = std::fs::remove_dir(&p);
                // Suivi pour ce rangement, et disparu avec lui.
                let source = i.read().sources.iter().find(|s| s.active && s.volume == f.0 && s.path == f.1).map(|s| s.id);
                if let Some(id) = source.filter(|_| !there(&p)) {
                    i.set_source(id, false);
                }
            }
        }
        Ok(())
    }

    /// Clôt l'opération. `false` : tout n'est pas fait.
    pub fn finish(mut self, r: Result<(), Bad>) -> bool {
        let i = self.i;
        if matches!(r, Err(Bad::Cut)) {
            i.sort_state(|s| s.phase = Phase::Stopped);
            return false;
        }
        for (v, p) in std::mem::take(&mut self.fresh) {
            let mut w = Vec::new();
            i.folder_row(&mut i.write(), &(v.clone(), p.clone()), &mut w);
            i.save(w);
            i.scan(&v, &p, false);
        }
        let errors = lock(&i.sorts).state.as_ref().map_or(0, |s| s.errors.len());
        self.op.state = if r.is_ok() { OpState::Done } else { OpState::Stopped };
        self.save(&[]);
        let mut lib = i.write();
        lib.operations.insert(self.op.id, self.op.clone());
        lib.rev += 1;
        drop(lib);
        let all = r.is_ok() && errors == 0;
        let phase = if r.is_ok() { Phase::Done } else { Phase::Stopped };
        let said = match &r {
            Err(Bad::Halt(m)) => Some(m.clone()),
            _ if errors > 0 => Some(tn!(errors, "{n} photo n'a pas pu être traitée.", "{n} photos n'ont pas pu être traitées.")),
            _ => None,
        };
        i.act_over(crate::agents::now(), phase, said);
        i.sort_state(|s| {
            s.phase = phase;
            s.message = match r {
                Err(Bad::Halt(m)) => Some(m),
                _ => None,
            };
        });
        all
    }
}

impl Engine {
    pub fn sort_state(&self) -> Option<SortState> {
        lock(&self.inner.sorts).state.clone()
    }
    pub fn sorting(&self) -> bool {
        lock(&self.inner.sorts).state.as_ref().is_some_and(|s| s.phase == Phase::Running)
    }
    /// S'arrête entre deux photos ; ce qui est fait reste, et s'annule.
    pub fn cancel_sort(&self) {
        self.inner.sort_stop.store(true, Ordering::Relaxed);
    }
    /// La dernière étape de l'historique est un rangement : l'annuler déplace des fichiers.
    pub fn undo_moves_files(&self) -> Option<i64> {
        match lock(&self.inner.history).last()?.action {
            Action::Operation(id) => Some(id),
            _ => None,
        }
    }
    /// Garde une simulation pour l'agent qui l'a demandée, et la numérote.
    pub fn keep_sim(&self, sim: Arc<Sim>) -> i64 {
        let mut s = lock(&self.inner.sorts);
        s.count += 1;
        s.sim = Some((s.count, sim));
        s.count
    }
    pub fn kept_sim(&self, id: i64) -> Option<Arc<Sim>> {
        lock(&self.inner.sorts).sim.as_ref().filter(|s| s.0 == id).map(|s| s.1.clone())
    }
    /// Le journal, du plus récent au plus ancien.
    pub fn operations(&self) -> Vec<Operation> {
        self.inner.read().operations.values().rev().cloned().collect()
    }
    /// Fichiers d'une opération, relus dans le catalogue.
    pub fn operation_files(&self, id: i64) -> Result<Vec<OpFile>, String> {
        self.inner.save_now(Vec::new());
        shelfcraft_catalog::op_files(id)
    }
    /// Photos réécrites par une opération, relues dans le catalogue.
    pub fn operation_rewrites(&self, id: i64) -> Result<Vec<Rewrite>, String> {
        self.inner.save_now(Vec::new());
        shelfcraft_catalog::rewrites(id)
    }
    /// Essais seulement : le prochain rangement s'arrête net après `n` étapes.
    #[doc(hidden)]
    pub fn cut_after(&self, n: i64) {
        self.inner.fuse.store(n, Ordering::Relaxed);
    }

    /// Essais seulement : le programme s'arrête d'un coup après `n` étapes.
    #[doc(hidden)]
    pub fn die_after(&self, n: i64) {
        self.inner.bomb.store(n, Ordering::Relaxed);
    }

    /// Une demande d'agent attend l'accord de l'utilisateur.
    pub fn ask_sort(&self, sim: Arc<Sim>) -> Result<(), String> {
        let state = SortState { name: sim.name.clone(), kind: sim.kind, phase: Phase::Waiting, agent: true, total: sim.lines.len(), ..Default::default() };
        self.ask_op(crate::Request::Sort(sim), state)
    }
    pub fn ask_undo_operation(&self, id: i64) -> Result<(), String> {
        let o = self.inner.read().operations.get(&id).cloned().ok_or(tr("Rangement inconnu."))?;
        if o.undoes.is_some() || o.state == OpState::Undone {
            return Err(tr("Ce rangement est déjà annulé.").into());
        }
        self.ask_op(crate::Request::UndoOperation(id), SortState { name: o.name, kind: o.extra.kind, phase: Phase::Waiting, agent: true, undo: true, total: o.done, ..Default::default() })
    }
    pub(crate) fn ask_op(&self, r: crate::Request, state: SortState) -> Result<(), String> {
        if lock(&self.inner.sorts).state.as_ref().is_some_and(|s| matches!(s.phase, Phase::Running | Phase::Waiting)) {
            return Err(tr("Un rangement est déjà en cours, ou attend l'accord de l'utilisateur.").into());
        }
        self.ask_user(r)?;
        lock(&self.inner.sorts).state = Some(SortState { act: crate::agents::now(), ..state });
        Ok(())
    }
    pub fn refuse_sort(&self) {
        let mut act = 0;
        self.inner.sort_state(|s| {
            if s.phase == Phase::Waiting {
                s.phase = Phase::Refused;
                act = s.act;
            }
        });
        self.inner.act_state(act, ActState::Refused);
    }

    pub(crate) fn begin(&self, op: Operation, work: impl FnOnce(&Inner, Operation) + Send + 'static) -> Result<i64, String> {
        if self.importing() {
            return Err(tr("Un import est en cours : attends qu'il se termine.").into());
        }
        let mut s = lock(&self.inner.sorts);
        if s.state.as_ref().is_some_and(|s| s.phase == Phase::Running) {
            return Err(tr("Un rangement est déjà en cours.").into());
        }
        if let Some(t) = s.thread.take() {
            let _ = t.join();
        }
        self.inner.sort_stop.store(false, Ordering::Relaxed);
        let act = crate::agents::now();
        s.state = Some(SortState { id: op.id, name: op.name.clone(), phase: Phase::Running, undo: op.undoes.is_some(), kind: op.extra.kind, agent: op.agent, act, total: op.photos, ..Default::default() });
        self.inner.write().operations.insert(op.id, op.clone());
        let (i, id) = (self.inner.clone(), op.id);
        if act != 0 {
            let undo = op.undoes.is_some();
            i.act(act, |a| {
                (a.state, a.op) = (ActState::Running, Some(id));
                a.label = if undo { tf!("Annulation de « {nom} »", nom = op.name) } else { op.name.clone() };
            });
        }
        match std::thread::Builder::new().name("rangement".into()).spawn(move || crate::on_behalf(act, || work(&i, op))) {
            Ok(t) => s.thread = Some(t),
            Err(e) => {
                s.state = None;
                self.inner.write().operations.remove(&id);
                return Err(e.to_string());
            }
        }
        Ok(id)
    }
    pub(crate) fn next_operation(&self) -> i64 {
        self.inner.read().operations.keys().max().copied().unwrap_or(0) + 1
    }

    /// Applique une simulation, en arrière-plan. Renvoie le numéro de l'opération au journal.
    pub fn apply_sort(&self, sim: Arc<Sim>, agent: bool) -> Result<i64, String> {
        if !sim.totals().any() {
            return Err(tr("Il n'y a rien à ranger.").into());
        }
        let photos = sim.lines.iter().filter(|l| l.dest.is_some() && l.status.goes()).map(|l| l.photos.len()).sum::<usize>();
        let marked: HashSet<PhotoId> = sim.lines.iter().filter(|l| l.dest.is_none() && l.status.goes()).flat_map(|l| l.chosen.iter().copied()).collect();
        let op = Operation { id: self.next_operation(), at: date::now(), name: sim.name.clone(), agent, photos: if photos > 0 { photos } else { marked.len() }, extra: shelfcraft_core::operation::Extra { kind: sim.kind, ..Default::default() }, ..Default::default() };
        self.begin(op, move |i, op| {
            let _awake = i.sys.keep_awake();
            if i.options().xmp == XmpMode::Auto {
                i.write_sidecars(true);
            }
            let (id, label) = (op.id, format!("{} ({})", op.name, tn!(op.photos, "{n} photo", "{n} photos")));
            let mut run = Run::new(i, op, sim.clash);
            let r = (|| {
                run.swear(&[])?;
                run.follow(&sim)?;
                let tasks = run.tasks(&sim);
                run.all(tasks)?;
                run.marks(&sim)
            })();
            if photos == 0 && r.is_ok() {
                run.op.done = run.op.photos;
            }
            let (cut, any) = (matches!(r, Err(Bad::Cut)), run.op.done > 0);
            run.finish(r);
            if any && !cut {
                i.record(label, agent, Action::Operation(id));
            }
        })
    }

    /// Remet tout comme avant : fichiers, mots-clés, couleurs, collections. Les copies vont à la
    /// Corbeille.
    pub fn undo_operation(&self, id: i64, agent: bool) -> Result<i64, String> {
        let old = self.inner.read().operations.get(&id).cloned().ok_or(tr("Rangement inconnu."))?;
        if old.state == OpState::Undone || old.undoes.is_some() {
            return Err(tr("Ce rangement est déjà annulé.").into());
        }
        if self.sorting() {
            return Err(tr("Un rangement est déjà en cours.").into());
        }
        let files = self.operation_files(id)?;
        let rewrites = self.operation_rewrites(id)?;
        {
            let lib = self.inner.read();
            let used = files.iter().flat_map(|f| [&f.from.0, &f.to.0]).filter(|v| *v != crate::dups::BIN).chain(rewrites.iter().map(|r| &r.at.0));
            if let Some(v) = used.into_iter().find(|v| !lib.online(v)) {
                return Err(tf!("Rebranche le disque « {nom} » pour annuler ce rangement.", nom = lib.volumes.get(v).map_or("?", |v| v.0.as_str())));
            }
        }
        let op = Operation { id: self.next_operation(), at: date::now(), name: old.name.clone(), agent, undoes: Some(id), photos: old.done, extra: shelfcraft_core::operation::Extra { kind: old.extra.kind, ..Default::default() }, ..Default::default() };
        self.begin(op, move |i, op| {
            let _awake = i.sys.keep_awake();
            let (old, files, rewrites) = if old.state == OpState::Running {
                // Coupée net, et son disque n'était pas là à l'ouverture.
                i.recover(old.clone(), files, rewrites);
                i.save_now(Vec::new());
                (i.read().operations.get(&id).cloned().unwrap_or(old), shelfcraft_catalog::op_files(id).unwrap_or_default(), shelfcraft_catalog::rewrites(id).unwrap_or_default())
            } else {
                (old, files, rewrites)
            };
            if i.options().xmp == XmpMode::Auto {
                i.write_sidecars(true);
            }
            let mut run = Run::new(i, op, Clash::Number);
            let r = (|| {
                run.swear(&[])?;
                match old.extra.kind {
                    OpKind::Rotate | OpKind::Embed => {
                        run.restore(&rewrites)?;
                        return run.revert(&old, &[]);
                    }
                    OpKind::Trash => {
                        run.untrash(&files)?;
                        return run.revert(&old, &[]);
                    }
                    OpKind::Sort | OpKind::Rename => {}
                }
                let tasks = run.back(&files);
                run.all(tasks)?;
                let copies: Vec<OpFile> = files.into_iter().filter(|f| f.copy && f.done).collect();
                run.revert(&old, &copies)
            })();
            if run.finish(r) {
                let old = Operation { state: OpState::Undone, ..old };
                i.save(vec![Write::Operation(Box::new(old.clone()))]);
                let mut lib = i.write();
                lib.operations.insert(id, old);
                lib.rev += 1;
                drop(lib);
                lock(&i.history).drop_operation(id);
                (i.wake)();
            }
        })
    }
}

impl Run<'_> {
    /// Les dossiers d'arrivée rejoignent la bibliothèque, sinon les photos en sortiraient.
    fn follow(&mut self, sim: &Sim) -> Result<(), Bad> {
        let i = self.i;
        let used: HashSet<&String> = sim.lines.iter().filter_map(|l| l.dest.as_ref()).map(|d| &d.0).collect();
        for v in i.sys.volumes().iter().filter(|v| used.contains(&v.uuid)) {
            i.write().volumes.insert(v.uuid.clone(), (v.name.clone(), Some(v.mount.clone())));
            i.save(vec![Write::Volume(v.uuid.clone(), v.name.clone())]);
        }
        for at in &sim.follow {
            self.make_dir(at)?;
            let mut lib = i.write();
            let id = lib.sources.iter().find(|s| s.volume == at.0 && s.path == at.1).map(|s| s.id).unwrap_or_else(|| {
                let id = lib.sources.iter().map(|s| s.id).max().unwrap_or(0) + 1;
                lib.sources.push(Source { id, volume: at.0.clone(), path: at.1.clone(), active: false });
                id
            });
            drop(lib);
            i.set_source(id, true);
        }
        Ok(())
    }

    fn tasks(&self, sim: &Sim) -> Vec<Task> {
        let lib = self.i.read();
        let mut out = Vec::new();
        for l in sim.lines.iter().filter(|l| l.status.goes()) {
            let (Some(dest), Some(act)) = (&l.dest, &l.act) else { continue };
            let Some(f) = lib.folders.get(&l.folder) else { continue };
            let photos: Vec<&Photo> = l.photos.iter().filter_map(|p| lib.get(*p)).collect();
            let t = Task { copy: matches!(**act, Act::Copy(_)), photos: photos.iter().map(|p| (Some(p.id), p.name.clone())).collect(), from: (f.volume.clone(), f.path.clone()), to: (dest.0.clone(), dest.1.clone()), stem: l.stem.clone(), new: dest.2.clone(), half: false, late: false };
            // Ce qui a été montré doit être encore vrai.
            let same = |p: &&Photo| p.folder == l.folder && p.stem() == l.stem && lib.path(p).and_then(|d| std::fs::metadata(d).ok()).is_some_and(|m| m.len() == p.size && mtime(&m) == p.mtime);
            if photos.len() == l.photos.len() && photos.iter().all(same) {
                out.push(t);
            } else {
                self.failed(&t, tr("A changé depuis la simulation").into());
            }
        }
        // Une photo copiée et déplacée : la copie d'abord, pendant qu'elle est encore là.
        out.sort_by_key(|t| !t.copy);
        untangle(out, self.op.id)
    }

    /// Chaque photo repart d'où elle est maintenant vers où elle était.
    fn back(&self, files: &[OpFile]) -> Vec<Task> {
        let lib = self.i.read();
        let mut out: BTreeMap<(i64, String, String), Task> = BTreeMap::new();
        // Une photo passée par un nom provisoire a deux lignes : la première dit d'où elle vient.
        let mut first: BTreeMap<PhotoId, &OpFile> = BTreeMap::new();
        for f in files.iter().filter(|f| f.done && !f.copy) {
            if let Some(id) = f.photo {
                first.entry(id).or_insert(f);
            }
        }
        let mut list: Vec<(PhotoId, &OpFile)> = first.into_iter().collect();
        list.sort_by_key(|f| std::cmp::Reverse(f.1.n));
        for (id, f) in list {
            let known = lib.get(id).and_then(|p| Some(((lib.folders.get(&p.folder)?.volume.clone(), lib.folders.get(&p.folder)?.path.clone()), p.name.clone())));
            // Oubliée par la bibliothèque : là où l'opération l'avait mise.
            let (at, name) = known.clone().unwrap_or_else(|| ((f.to.0.clone(), split(&f.to.1).0.into()), split(&f.to.1).1.into()));
            let (dir, first) = split(&f.from.1);
            if at == (f.from.0.clone(), dir.to_string()) && name == first {
                continue;
            }
            let stem = stem_of(&name).to_string();
            let t = out.entry((f.group, join(&at.0, &at.1), stem.clone())).or_insert_with(|| Task { copy: false, photos: Vec::new(), from: at, to: (f.from.0.clone(), dir.into()), stem, new: stem_of(first).into(), half: false, late: false });
            t.photos.push((known.map(|_| id), name));
        }
        let mut list: Vec<Task> = out.into_values().collect();
        list.iter_mut().for_each(|t| t.photos.reverse());
        untangle(list, self.op.id)
    }
}
