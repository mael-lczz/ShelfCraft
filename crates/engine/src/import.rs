//! Import : copie vérifiée, renommage, puis entrée dans la bibliothèque.
//!
//! Un fichier est copié sous un nom temporaire, relu sur le disque et comparé à l'original, puis
//! renommé. Un RAW, son JPEG et leurs XMP apparaissent ensemble ou pas du tout. Rien n'est jamais
//! écrit sur la carte, et aucun fichier existant n'est remplacé.

use crate::browse::{Browse, Item};
use crate::trace::Trace;
use crate::{Action, Engine, Inner, lock};
use shelfcraft_catalog::Write;
use shelfcraft_core::rename::{Facts, Template};
use shelfcraft_core::*;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::io::{ErrorKind, Read, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use xxhash_rust::xxh3::Xxh3;

/// Place laissée sur le disque de destination.
pub(crate) const MARGIN: u64 = 64 << 20;
const CHUNK: usize = 4 << 20;
/// Les photos copiées entrent dans la bibliothèque par petits paquets.
const BATCH: Duration = Duration::from_millis(600);
pub(crate) const TEMP: &str = ".shelfcraft-import-";

/// Un fichier à copier. `tail` : ce qui suit le nom commun, « .RW2 » ou « .JPG.xmp ».
#[derive(Clone, Debug)]
pub struct Copy {
    pub from: PathBuf,
    pub tail: String,
    pub size: u64,
    /// Empreinte rapide, pour une photo ; `None` pour un XMP.
    pub print: Option<u64>,
}

/// Un RAW, son JPEG et leurs XMP : ils gardent un nom commun.
#[derive(Clone, Debug)]
pub struct Group {
    pub folders: Vec<String>,
    pub stem: String,
    pub old: String,
    pub files: Vec<Copy>,
}

#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub groups: Vec<Group>,
    pub photos: usize,
    pub bytes: u64,
    /// Noms déjà pris, auxquels un numéro est ajouté.
    pub clashes: usize,
    pub free: Option<u64>,
}

impl Plan {
    pub fn fits(&self) -> bool {
        self.free.is_none_or(|f| f >= self.bytes + MARGIN)
    }
}

/// Noms du dossier, sans extension et en minuscules. Le nom compte à lui seul : un JPEG déjà là ne
/// doit pas former une fausse paire, donc partager son XMP, avec un RAW qui arrive.
pub(crate) fn stems(dir: &Path) -> HashSet<String> {
    let mut out = HashSet::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let n = e.file_name().to_string_lossy().to_lowercase();
        if let Some((s, ext)) = n.rsplit_once('.') {
            if ext == "xmp"
                && let Some((s, _)) = s.rsplit_once('.')
            {
                out.insert(s.to_string());
            }
            out.insert(s.to_string());
        } else {
            out.insert(n);
        }
    }
    out
}

pub(crate) fn bump(stem: &str, taken: &HashSet<String>, first: u32) -> String {
    (first..).map(|n| format!("{stem}-{n}")).find(|s| !taken.contains(&s.to_lowercase())).unwrap_or_else(|| stem.into())
}

/// Décide de chaque nom avant de copier quoi que ce soit.
pub fn plan(sys: &dyn Platform, items: &[Item], o: &ImportOptions) -> Result<Plan, String> {
    let folders = Template::parse(&o.folders)?;
    let rename = o.rename.as_deref().map(Template::parse).transpose()?;
    if rename.is_some() && o.rename.as_deref().is_some_and(|r| r.trim().is_empty()) {
        return Err(tr("Écris un modèle de nom, ou décoche le renommage.").into());
    }
    let mut pairs: BTreeMap<(&Path, &str), Vec<&Item>> = BTreeMap::new();
    for p in items {
        pairs.entry((&p.dir, p.stem())).or_default().push(p);
    }
    let mut pairs: Vec<Vec<&Item>> = pairs.into_values().collect();
    pairs.iter_mut().for_each(|g| g.sort_by(|a, b| a.rank().cmp(&b.rank())));
    pairs.sort_by(|a, b| a[0].when.cmp(&b[0].when).then_with(|| filter::natural(&a[0].name, &b[0].name)).then_with(|| a[0].dir.cmp(&b[0].dir)));
    let mut out = Plan { photos: items.len(), free: sys.free_space(&o.dest), ..Default::default() };
    let mut taken: HashMap<PathBuf, HashSet<String>> = HashMap::new();
    for (k, g) in pairs.iter().enumerate() {
        let lead = g[0];
        let text = |f: fn(&Item) -> Option<&str>| g.iter().find_map(|p| f(p)).unwrap_or_default();
        let facts = Facts { when: lead.when, camera: text(|p| p.shot.camera.as_deref()), lens: text(|p| p.shot.lens.as_deref()), stem: lead.stem(), counter: o.first.saturating_add(k as u32), project: &o.project, date: o.date, keywords: &[] };
        let folders = folders.folders(&facts);
        let dir = folders.iter().fold(o.dest.clone(), |d, f| d.join(f));
        // Deux dossiers qui ne diffèrent que par la casse n'en font qu'un sur un Mac.
        let used = taken.entry(PathBuf::from(dir.to_string_lossy().to_lowercase())).or_insert_with(|| stems(&dir));
        let mut stem = rename.as_ref().map_or_else(|| lead.stem().to_string(), |r| r.name(&facts));
        if used.contains(&stem.to_lowercase()) {
            stem = bump(&stem, used, 2);
            out.clashes += 1;
        }
        used.insert(stem.to_lowercase());
        let mut files = Vec::new();
        for p in g {
            let tail = |n: &str| n[lead.stem().len()..].to_string();
            files.push(Copy { from: p.path(), tail: tail(&p.name), size: p.size, print: Some(p.print) });
            files.extend(p.xmp.iter().map(|x| {
                let from = p.dir.join(x);
                Copy { size: std::fs::metadata(&from).map_or(0, |m| m.len()), tail: tail(x), from, print: None }
            }));
        }
        out.bytes += files.iter().map(|f| f.size).sum::<u64>();
        out.groups.push(Group { folders, stem, old: lead.stem().into(), files });
    }
    Ok(out)
}

/// Ce qu'on demande d'importer.
#[derive(Clone)]
pub struct Ask {
    pub root: PathBuf,
    pub volume: Volume,
    pub card: bool,
    /// Vide pour une indexation sur place, qui prend tout.
    pub items: Vec<Item>,
    pub options: ImportOptions,
    pub agent: bool,
    /// Action d'agent qui l'a demandé.
    pub act: i64,
}

impl Ask {
    pub fn new(b: &Browse, ids: &HashSet<PhotoId>, options: ImportOptions, agent: bool) -> Ask {
        Ask { root: b.root.clone(), volume: b.volume.clone(), card: b.card, items: b.pick(ids), options, agent, act: 0 }
    }
    /// D'où viennent les photos : la carte, ou le dossier choisi.
    pub fn from(&self) -> String {
        self.root.file_name().filter(|_| self.root != self.volume.mount).map_or_else(|| self.volume.name.clone(), |n| n.to_string_lossy().into_owned())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    /// Demandé par un agent, en attente de l'accord de l'utilisateur.
    Waiting,
    #[default]
    Running,
    Done,
    /// Arrêté avant la fin, par l'utilisateur ou par une erreur.
    Stopped,
    Refused,
}

#[derive(Clone, Debug, Default)]
pub struct ImportState {
    /// 0 : rien d'importé pour l'instant.
    pub id: i64,
    pub phase: Phase,
    /// Disque d'origine.
    pub volume: Volume,
    pub dest: PathBuf,
    pub mode: ImportMode,
    pub total: usize,
    pub done: usize,
    pub bytes: u64,
    pub bytes_done: u64,
    /// Fichier et raison.
    pub errors: Vec<(String, String)>,
    /// Pourquoi l'import s'est arrêté.
    pub message: Option<String>,
    pub agent: bool,
    pub act: i64,
}

#[derive(Default)]
pub struct Imports {
    pub state: Option<ImportState>,
    pub asked: Option<Ask>,
    pub thread: Option<std::thread::JoinHandle<()>>,
}

pub(crate) enum Fail {
    /// Rien d'autre ne pourra être copié.
    Stop(String),
    /// Ce fichier seulement.
    Skip(String),
    Cancelled,
}

pub(crate) struct Job<'a> {
    i: &'a Inner,
    ask: &'a Ask,
    /// Disque de destination, et chemin de la destination dessus.
    to: (Volume, String),
    id: i64,
    at: i64,
    found: Vec<PhotoId>,
    /// Copiées, pas encore dans la bibliothèque : dossier relatif, nom, empreinte.
    fresh: Vec<(String, String, u64)>,
    marks: Vec<(PhotoId, Marks, Marks)>,
    seen: HashSet<String>,
    last: Instant,
    trace: Option<Trace>,
}

/// Copie `from` dans `tmp` et vérifie en relisant le disque.
pub(crate) fn copy_file(sys: &dyn Platform, from: &Path, tmp: &Path, stop: &AtomicBool, step: &mut dyn FnMut(u64)) -> Result<(), Fail> {
    let read = |e: std::io::Error| Fail::Skip(tf!("Lecture impossible : {e}", e = shelfcraft_core::io_text(&e)));
    let write = |e: std::io::Error| match e.kind() {
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => Fail::Stop(tr("Le disque de destination est plein. Ce qui est déjà copié est complet.").into()),
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => Fail::Stop(tr("Le dossier de destination est en lecture seule.").into()),
        _ => Fail::Skip(tf!("Écriture impossible : {e}", e = io_text(&e))),
    };
    let mut src = File::open(from).map_err(read)?;
    let meta = src.metadata().map_err(read)?;
    let mut out = File::options().write(true).create_new(true).open(tmp).map_err(write)?;
    sys.uncached(&out);
    let mut buf = vec![0u8; CHUNK];
    let mut hash = Xxh3::new();
    let mut n = 0u64;
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err(Fail::Cancelled);
        }
        let k = src.read(&mut buf).map_err(read)?;
        if k == 0 {
            break;
        }
        hash.update(&buf[..k]);
        out.write_all(&buf[..k]).map_err(write)?;
        n += k as u64;
        step(k as u64);
    }
    if n != meta.len() {
        return Err(Fail::Skip(tr("Fichier incomplet.").into()));
    }
    out.sync_all().map_err(write)?;
    let mut check = Xxh3::new();
    let mut back = File::open(tmp).map_err(write)?;
    sys.uncached(&back);
    loop {
        let k = back.read(&mut buf).map_err(write)?;
        if k == 0 {
            break;
        }
        check.update(&buf[..k]);
    }
    if check.digest128() != hash.digest128() {
        return Err(Fail::Skip(tr("La copie ne correspond pas à l'original : le disque ou la carte est peut-être abîmé.").into()));
    }
    // Les dates d'origine suivent ; certains disques ne les acceptent pas, ce n'est pas grave.
    let mut t = std::fs::FileTimes::new();
    if let Ok(m) = meta.modified() {
        t = t.set_modified(m);
    }
    #[cfg(target_os = "macos")]
    if let Ok(c) = meta.created() {
        t = std::os::macos::fs::FileTimesExt::set_created(t, c);
    }
    let _ = out.set_times(t);
    Ok(())
}

impl Inner {
    pub(crate) fn importing_on(&self, mount: &Path) -> bool {
        lock(&self.imports).state.as_ref().is_some_and(|s| s.phase == Phase::Running && (s.volume.mount == mount || s.dest.starts_with(mount)))
    }
    fn state(&self, f: impl FnOnce(&mut ImportState)) {
        if let Some(s) = &mut lock(&self.imports).state {
            f(s);
        }
        (self.wake)();
    }
    fn cancelled(&self) -> bool {
        self.import_stop.load(Ordering::Relaxed)
    }

    fn copy(&self, from: &Path, tmp: &Path) -> Result<(), Fail> {
        copy_file(&*self.sys, from, tmp, &self.import_stop, &mut |k| self.state(|s| s.bytes_done += k))
    }

    /// Copie un groupe entier, puis lui donne son nom. Renvoie le nom commun final.
    fn copy_group(&self, dir: &Path, g: &Group, n: usize, trace: &mut Option<Trace>) -> Result<String, (String, Fail)> {
        let temps: Vec<PathBuf> = (0..g.files.len()).map(|k| dir.join(format!("{TEMP}{}-{n}-{k}.tmp", std::process::id()))).collect();
        let clean = || temps.iter().for_each(|t| drop(std::fs::remove_file(t)));
        for (f, t) in g.files.iter().zip(&temps) {
            self.step();
            let before = lock(&self.imports).state.as_ref().map_or(0, |s| s.bytes_done);
            let mut r = self.copy(&f.from, t);
            if matches!(r, Err(Fail::Skip(_))) {
                // Un contact fugitif ne condamne pas la photo : une seconde chance.
                let _ = std::fs::remove_file(t);
                self.state(|s| s.bytes_done = before);
                r = self.copy(&f.from, t);
            }
            if let Err(e) = r {
                clean();
                return Err((format!("{}{}", g.old, f.tail), e));
            }
        }
        name(self, dir, g, &temps, trace).map_err(|e| {
            clean();
            (g.stem.clone(), Fail::Skip(tf!("Écriture impossible : {e}", e = io_text(&e))))
        })
    }
}

/// Donne leur nom définitif aux copies, sans jamais remplacer un fichier, même s'il vient
/// d'apparaître. Un groupe prend ses noms en entier ou pas du tout.
fn name(i: &Inner, dir: &Path, g: &Group, temps: &[PathBuf], trace: &mut Option<Trace>) -> std::io::Result<String> {
    let mut stem = g.stem.clone();
    'again: for _ in 0..1000 {
        let pairs: Vec<(PathBuf, PathBuf)> = temps.iter().cloned().zip(g.files.iter().map(|f| dir.join(format!("{stem}{}", f.tail)))).collect();
        if let Some(t) = trace {
            t.names(pairs.clone());
        }
        for (k, (tmp, to)) in pairs.iter().enumerate() {
            i.step();
            if let Err(e) = i.sys.rename_new(tmp, to) {
                for (tmp, to) in &pairs[..k] {
                    i.sys.rename_new(to, tmp)?;
                }
                if e.kind() == ErrorKind::AlreadyExists {
                    stem = bump(&g.stem, &stems(dir), 2);
                    continue 'again;
                }
                return Err(e);
            }
        }
        i.step();
        return Ok(stem);
    }
    Err(ErrorKind::AlreadyExists.into())
}

/// Copies inachevées d'un import coupé net (panne, plantage). L'app est seule à les écrire.
fn sweep(dir: &Path) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|t| t > Duration::from_secs(3600));
        let n = e.file_name();
        let n = n.to_string_lossy();
        if old && n.starts_with(TEMP) && n.ends_with(".tmp") {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

fn join(a: &str, b: &str) -> String {
    if a.is_empty() || b.is_empty() { format!("{a}{b}") } else { format!("{a}/{b}") }
}

impl Job<'_> {
    /// Finit un import coupé net : les photos arrivées entrent au journal, avec leurs mots-clés.
    pub(crate) fn resume(i: &Inner, ask: &Ask, to: (Volume, String), id: i64, at: i64, fresh: Vec<(String, String, u64)>, found: Vec<PhotoId>) {
        let known: HashSet<PhotoId> = found.iter().copied().collect();
        let left = fresh.into_iter().filter(|(dir, name, _)| {
            let lib = i.read();
            lib.folder_id(&to.0.uuid, dir).and_then(|f| lib.in_folder(f)).and_then(|m| m.get(name)).is_none_or(|p| !known.contains(p))
        });
        let fresh = left.collect();
        let mut j = Job { i, ask, to, id, at, found, fresh, marks: Vec::new(), seen: HashSet::new(), last: Instant::now(), trace: None };
        j.adopt(true);
    }

    fn copy_all(&mut self) -> Result<(), String> {
        let i = self.i;
        let o = &self.ask.options;
        let plan = plan(&*i.sys, &self.ask.items, o)?;
        if !plan.fits() {
            return Err(tr("Il n'y a pas assez de place sur le disque de destination. Rien n'a été copié.").into());
        }
        i.state(|s| s.bytes = plan.bytes);
        for (n, g) in plan.groups.iter().enumerate() {
            if i.cancelled() {
                break;
            }
            let rel = join(&self.to.1, &g.folders.join("/"));
            let dir = g.folders.iter().fold(o.dest.clone(), |d, f| d.join(f));
            if self.seen.insert(rel.clone()) {
                if let Some(t) = &mut self.trace {
                    t.dir(&dir);
                }
                i.step();
                if !o.dest.is_dir() {
                    return Err(tr("Le dossier de destination n'est plus accessible.").into());
                }
                std::fs::create_dir_all(&dir).map_err(|e| tf!("Dossier impossible à créer : {e}", e = shelfcraft_core::io_text(&e)))?;
                sweep(&dir);
                // Les dossiers intermédiaires, pour que l'arborescence soit complète.
                let mut up = self.to.1.clone();
                for f in std::iter::once("").chain(g.folders.iter().map(String::as_str)) {
                    up = join(&up, f);
                    i.scan(&self.to.0.uuid, &up, false);
                }
            }
            let start = lock(&i.imports).state.as_ref().map_or(0, |s| s.bytes_done);
            let size: u64 = g.files.iter().map(|f| f.size).sum();
            match i.copy_group(&dir, g, n, &mut self.trace) {
                Ok(stem) => {
                    let new: Vec<(String, String, u64)> = g.files.iter().filter_map(|f| Some((rel.clone(), format!("{stem}{}", f.tail), f.print?))).collect();
                    if let Some(t) = &mut self.trace {
                        t.done(&new);
                    }
                    i.step();
                    self.fresh.extend(new);
                    let k = g.files.iter().filter(|f| f.print.is_some()).count();
                    i.state(|s| {
                        s.done += k;
                        s.bytes_done = start + size;
                    });
                }
                Err((_, Fail::Cancelled)) => break,
                Err((_, Fail::Stop(m))) => return Err(m),
                Err((file, Fail::Skip(m))) => {
                    // La carte ou le disque a pu être retiré : inutile d'échouer mille fois.
                    if !self.ask.root.is_dir() {
                        return Err(tr("La carte n'est plus accessible. Rebranche-la et relance l'import : ce qui est déjà copié sera reconnu.").into());
                    }
                    if !o.dest.is_dir() {
                        return Err(tr("Le dossier de destination n'est plus accessible.").into());
                    }
                    i.state(|s| {
                        s.errors.push((file, m));
                        s.bytes_done = start + size;
                    });
                }
            }
            if self.last.elapsed() > BATCH {
                self.adopt(false);
            }
        }
        Ok(())
    }

    /// Fait entrer les photos copiées dans la bibliothèque : on peut déjà les trier.
    fn adopt(&mut self, last: bool) {
        self.last = Instant::now();
        let i = self.i;
        let dirs: HashSet<&String> = self.fresh.iter().map(|f| &f.0).collect();
        dirs.iter().for_each(|d| i.scan(&self.to.0.uuid, d, false));
        let mut found = Vec::new();
        {
            let lib = i.read();
            self.fresh.retain(|(dir, name, print)| {
                let id = lib.folder_id(&self.to.0.uuid, dir).and_then(|f| lib.in_folder(f)).and_then(|m| m.get(name).copied().or_else(|| m.iter().find(|(n, _)| keywords::fold(n) == keywords::fold(name)).map(|x| *x.1)));
                found.extend(id.map(|id| (id, *print)));
                id.is_none()
            });
        }
        self.keep(found, last);
    }

    /// Inscrit des photos au journal de cet import, avec leurs mots-clés.
    fn keep(&mut self, found: Vec<(PhotoId, u64)>, last: bool) {
        let i = self.i;
        let words = &self.ask.options.keywords;
        let mut lib = i.write();
        let mut late = Vec::new();
        for (id, print) in &found {
            lib.imported.insert(*id, self.id);
            lib.prints.insert(*print);
            let Some(p) = lib.get_mut(*id) else { continue };
            let new = Marks { keywords: keywords::tidy(p.marks.keywords.iter().chain(words).cloned()), ..p.marks.clone() };
            if new != p.marks {
                self.marks.push((*id, std::mem::replace(&mut p.marks, new.clone()), new));
                p.unsaved = true;
                // Sinon l'indexation, qui lit d'abord le XMP copié, s'en chargera.
                if p.ready {
                    late.push(*id);
                }
            }
        }
        self.found.extend(found.iter().map(|f| f.0));
        let errors = lock(&i.imports).state.as_ref().map_or(0, |s| s.errors.len());
        let o = &self.ask.options;
        let rec = Import { id: self.id, at: self.at, volume: self.ask.from(), dest: if o.mode == ImportMode::Index { self.ask.root.display().to_string() } else { o.dest.display().to_string() }, mode: o.mode, photos: self.found.len(), errors, agent: self.ask.agent };
        let any = !self.found.is_empty() && (last || !found.is_empty());
        if any {
            lib.imports.insert(self.id, rec.clone());
        }
        lib.rev += 1;
        drop(lib);
        if any {
            // Les photos et leurs mots-clés d'abord : une photo au journal est tenue pour finie, et une
            // coupure entre les deux lui ferait perdre ses mots-clés.
            i.save_photos(&found.iter().map(|f| f.0).collect::<Vec<_>>());
            i.save_now(Vec::new());
            i.step();
            i.save(vec![Write::Import(rec), Write::Imported(found.iter().map(|(p, h)| (self.id, Some(*p), *h)).collect())]);
            i.mark_dirty(&late);
            let id = self.id;
            i.state(|s| s.id = id);
        }
    }

    /// Rien n'est copié : les photos nouvelles du dossier entrent dans la bibliothèque.
    fn index_all(&mut self, before: &HashSet<PhotoId>) {
        let i = self.i;
        i.scan(&self.to.0.uuid, &self.to.1, true);
        let found: Vec<(PhotoId, u64)> = {
            let lib = i.read();
            let ok = lib.folders.values().filter(|f| f.volume == self.to.0.uuid && path_under(&f.path, &self.to.1)).map(|f| f.id).collect::<HashSet<_>>();
            lib.visible().filter(|p| ok.contains(&p.folder) && !before.contains(&p.id)).map(|p| (p.id, p.print)).collect()
        };
        i.state(|s| (s.total, s.done) = (found.len(), found.len()));
        self.keep(found, true);
    }
}

fn run(i: &Inner, ask: &Ask, to: (Volume, String), before: &HashSet<PhotoId>) {
    let _awake = i.sys.keep_awake();
    let id = i.read().imports.keys().max().copied().unwrap_or(0) + 1;
    let at = date::now();
    let trace = (ask.options.mode == ImportMode::Copy).then(|| Trace::start(ask, id, at, &to));
    let mut j = Job { i, ask, to, id, at, found: Vec::new(), fresh: Vec::new(), marks: Vec::new(), seen: HashSet::new(), last: Instant::now(), trace };
    let r = if ask.options.mode == ImportMode::Copy {
        let r = j.copy_all();
        j.adopt(true);
        r
    } else {
        j.index_all(before);
        Ok(())
    };
    if let Some(t) = j.trace.take() {
        // Tout est au journal, sur le disque : la trace ne sert plus.
        i.save_now(Vec::new());
        i.step();
        t.end();
    }
    let (n, marks, photos) = (j.found.len(), std::mem::take(&mut j.marks), j.found.iter().copied().take(5000).collect::<Vec<_>>());
    if !marks.is_empty() {
        let words = tf!("Ajouter {mots}", mots = ask.options.keywords.join(", "));
        let label = format!("{words} ({})", tn!(n, "{n} photo", "{n} photos"));
        i.record(label, ask.agent, Action::Marks(marks));
    }
    let phase = if r.is_err() || i.cancelled() { Phase::Stopped } else { Phase::Done };
    if ask.act != 0 {
        i.act(ask.act, |a| (a.photos, a.count) = (photos, n));
    }
    i.act_over(ask.act, phase, r.as_ref().err().cloned());
    i.state(|s| {
        s.phase = phase;
        s.message = r.err();
    });
}

impl Engine {
    /// Noms, place et collisions d'un import, sans rien écrire. Lit la destination : pas sur le fil
    /// de l'interface.
    pub fn plan(&self, items: &[Item], o: &ImportOptions) -> Result<Plan, String> {
        plan(self.platform(), items, o)
    }

    /// Lance un import en arrière-plan. Un seul à la fois.
    pub fn start_import(&self, mut ask: Ask) -> Result<(), String> {
        let busy = tr("Un import est déjà en cours.");
        if self.importing() {
            return Err(busy.into());
        }
        if self.sorting() {
            return Err(tr("Un rangement est en cours : attends qu'il se termine.").into());
        }
        ask.options.keywords = keywords::tidy(std::mem::take(&mut ask.options.keywords));
        let copy = ask.options.mode == ImportMode::Copy;
        if copy {
            if ask.items.is_empty() {
                return Err(tr("Aucune photo n'est cochée.").into());
            }
            if ask.options.dest.as_os_str().is_empty() {
                return Err(tr("Choisis un dossier de destination.").into());
            }
            if !ask.options.dest.is_dir() {
                return Err(tf!("Le dossier de destination est introuvable : {dossier}", dossier = ask.options.dest.display()));
            }
            Template::parse(&ask.options.folders)?;
            ask.options.rename.as_deref().map(Template::parse).transpose()?;
        }
        let root = if copy { ask.options.dest.clone() } else { ask.root.clone() };
        let to = self.place(&root)?;
        if copy && ask.card && to.0.uuid == ask.volume.uuid {
            return Err(tr("La destination est sur la carte : choisis un autre disque.").into());
        }
        let before: HashSet<PhotoId> = self.library().visible().map(|p| p.id).collect();
        let known = self.library().sources.iter().any(|s| s.active && s.volume == to.0.uuid && path_under(&to.1, &s.path));
        let mut im = lock(&self.inner.imports);
        // Un double clic, ou un agent au même instant.
        if im.state.as_ref().is_some_and(|s| s.phase == Phase::Running) {
            return Err(busy.into());
        }
        im.asked = None;
        im.state = Some(ImportState { volume: ask.volume.clone(), dest: root.clone(), mode: ask.options.mode, total: ask.items.len(), agent: ask.agent, act: ask.act, ..Default::default() });
        if let Some(t) = im.thread.take() {
            let _ = t.join();
        }
        self.inner.import_stop.store(false, Ordering::Relaxed);
        drop(im);
        if !known && let Err(e) = self.add_source(&root, ask.agent) {
            lock(&self.inner.imports).state = None;
            return Err(e);
        }
        let i = self.inner.clone();
        if ask.act != 0 {
            i.act(ask.act, |a| (a.state, a.label) = (ActState::Running, tf!("Import depuis « {nom} »", nom = ask.from())));
        }
        let t = std::thread::Builder::new().name("import".into()).spawn(move || crate::on_behalf(ask.act, || run(&i, &ask, to, &before))).map_err(|e| e.to_string());
        let mut im = lock(&self.inner.imports);
        match t {
            Ok(t) => im.thread = Some(t),
            Err(e) => {
                im.state = None;
                return Err(e);
            }
        }
        Ok(())
    }

    /// Import coupé net à la dernière fermeture, à proposer une fois de reprendre.
    pub fn interrupted_import(&self) -> Option<crate::Interrupted> {
        lock(&self.inner.interrupted).take()
    }
    /// Dernier import, en cours ou fini.
    pub fn import_state(&self) -> Option<ImportState> {
        lock(&self.inner.imports).state.clone()
    }
    pub fn importing(&self) -> bool {
        lock(&self.inner.imports).state.as_ref().is_some_and(|s| s.phase == Phase::Running)
    }
    /// Arrête après avoir nettoyé la copie en cours ; ce qui est copié reste.
    pub fn cancel_import(&self) {
        self.inner.import_stop.store(true, Ordering::Relaxed);
    }

    // --- Demandes des agents ---

    /// L'interface est ouverte : elle peut demander l'accord de l'utilisateur.
    pub fn can_confirm(&self, on: bool) {
        self.inner.confirm.store(on, Ordering::Relaxed);
    }
    /// Un agent propose un import : rien ne commence sans l'accord de l'utilisateur.
    pub fn ask_import(&self, mut ask: Ask) -> Result<(), String> {
        if !self.inner.confirm.load(Ordering::Relaxed) {
            return Err(tr("L'import demande l'accord de l'utilisateur : ouvre l'app ShelfCraft.").into());
        }
        let mut im = lock(&self.inner.imports);
        if im.state.as_ref().is_some_and(|s| matches!(s.phase, Phase::Running | Phase::Waiting)) {
            return Err(tr("Un import est déjà en cours, ou attend l'accord de l'utilisateur.").into());
        }
        ask.act = crate::agents::now();
        im.state = Some(ImportState { phase: Phase::Waiting, volume: ask.volume.clone(), dest: ask.options.dest.clone(), mode: ask.options.mode, total: ask.items.len(), agent: true, act: ask.act, ..Default::default() });
        let (act, n) = (ask.act, ask.items.len());
        im.asked = Some(ask);
        drop(im);
        if act != 0 {
            self.inner.act(act, |a| (a.state, a.count) = (ActState::Waiting, n));
        }
        (self.inner.wake)();
        Ok(())
    }
    /// Import qu'un agent propose ; à prendre une fois, puis à accepter avec `start_import` ou à refuser.
    pub fn import_asked(&self) -> Option<Ask> {
        lock(&self.inner.imports).asked.take()
    }
    pub fn refuse_import(&self) {
        let mut act = 0;
        self.inner.state(|s| {
            if s.phase == Phase::Waiting {
                s.phase = Phase::Refused;
                act = s.act;
            }
        });
        self.inner.act_state(act, ActState::Refused);
    }
}

/// Aperçu calculé à côté : l'interface demande, puis regarde s'il est prêt.
#[derive(Default)]
pub struct Preview {
    key: u64,
    shown: Option<Result<Arc<Plan>, String>>,
    busy: Arc<AtomicBool>,
    slot: Arc<std::sync::Mutex<Option<(u64, Result<Plan, String>)>>>,
}

impl Preview {
    /// Le plan pour `key`, ou le précédent en attendant ; `true` : à jour.
    pub fn get(&mut self, e: &Arc<Engine>, key: u64, b: &Arc<Browse>, ids: impl FnOnce() -> HashSet<PhotoId>, o: &ImportOptions) -> (Option<&Result<Arc<Plan>, String>>, bool) {
        if let Some((k, r)) = lock(&self.slot).take() {
            (self.key, self.shown) = (k, Some(r.map(Arc::new)));
        }
        let fresh = self.shown.is_some() && self.key == key;
        if !fresh && !self.busy.swap(true, Ordering::Relaxed) {
            let (ids, o, b, busy, slot) = (ids(), o.clone(), b.clone(), self.busy.clone(), self.slot.clone());
            // Pas de référence forte au moteur : fermer l'app n'attend pas un aperçu.
            let i = e.inner.clone();
            let r = std::thread::Builder::new().name("aperçu".into()).spawn(move || {
                let r = plan(&*i.sys, &b.pick(&ids), &o);
                *lock(&slot) = Some((key, r));
                busy.store(false, Ordering::Relaxed);
                (i.wake)();
            });
            if r.is_err() {
                self.busy.store(false, Ordering::Relaxed);
            }
        }
        (self.shown.as_ref(), fresh)
    }
}
