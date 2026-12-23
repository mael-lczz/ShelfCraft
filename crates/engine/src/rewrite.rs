//! Écrire dans des photos : orientation, notes et mots-clés. Jamais l'image.
//!
//! Pour chaque fichier : la version modifiée est écrite à côté, relue sur le disque, et son image
//! comparée à celle d'origine. Le journal reçoit de quoi rendre le fichier d'avant à l'octet près ;
//! alors seulement la nouvelle version prend la place de l'ancienne, d'un seul coup. Une coupure
//! laisse donc toujours l'une ou l'autre, entière.

use crate::scan::{io_text, mtime};
use crate::sort::{Bad, Run, SortState};
use crate::{Action, Engine, Inner, Phase, lock};
use shelfcraft_catalog::Write;
use shelfcraft_core::operation::Extra;
use shelfcraft_core::rules::Clash;
use shelfcraft_core::settings::XmpMode;
use shelfcraft_core::*;
use shelfcraft_media::patch::{self, Splice};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const TEMP: &str = ".shelfcraft-ecrit-";
/// Photos préparées ensemble, avant une seule attente du disque pour le journal.
const PACK: usize = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    Left,
    Right,
    Half,
    /// Inscrire dans le fichier la rotation déjà faite dans l'app.
    Keep,
}

impl Turn {
    fn of(self, o: Orientation) -> Orientation {
        match self {
            Turn::Left => o.left(),
            Turn::Right => o.right(),
            Turn::Half => o.right().right(),
            Turn::Keep => o,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Turn::Left => tr("Pivoter à gauche"),
            Turn::Right => tr("Pivoter à droite"),
            Turn::Half => tr("Retourner"),
            Turn::Keep => tr("Inscrire la rotation actuelle"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum What {
    Rotate(Turn),
    /// Notes, couleurs et mots-clés, dans ces types de fichier.
    Embed(Vec<Kind>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct RewriteAsk {
    pub photos: Vec<PhotoId>,
    pub what: What,
}

/// Ce qui serait écrit, et où. Rien n'a encore changé.
#[derive(Clone, Debug, PartialEq)]
pub struct RewritePlan {
    pub what: What,
    /// Photos dont le fichier serait modifié.
    pub inside: Vec<PhotoId>,
    /// Photos dont seul le XMP changerait.
    pub beside: Vec<PhotoId>,
    /// Déjà comme demandé.
    pub same: usize,
    /// Laissées de côté : nom et raison.
    pub left: Vec<(String, String)>,
}

impl RewritePlan {
    pub fn count(&self) -> usize {
        self.inside.len() + self.beside.len()
    }
    pub fn name(&self) -> String {
        match self.what {
            What::Rotate(t) => t.name().into(),
            What::Embed(_) => tr("Écrire les notes dans les photos").into(),
        }
    }
    pub fn kind(&self) -> OpKind {
        if matches!(self.what, What::Rotate(_)) { OpKind::Rotate } else { OpKind::Embed }
    }
}

/// Une version modifiée, prête à prendre la place du fichier.
struct Ready {
    row: Rewrite,
    path: PathBuf,
    tmp: PathBuf,
    seen: (u64, i64),
}

enum Prepared {
    Ready(Box<Ready>),
    /// Le fichier dit déjà ce qu'il faut ; sa ligne du journal.
    Same(Box<Rewrite>),
}

fn hex(d: &[u8]) -> String {
    blake3::hash(d).to_hex().to_string()
}

fn look(p: &Path) -> Result<(u64, i64), String> {
    std::fs::metadata(p).map(|m| (m.len(), mtime(&m))).map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { tr("Fichier introuvable").into() } else { io_text(&e) })
}

impl Inner {
    /// Où est la photo : disque, chemin sur le disque, et chemin complet.
    fn spot(&self, id: PhotoId) -> Result<(Photo, (String, String), PathBuf), String> {
        let (p, path) = self.source(id)?;
        let lib = self.read();
        let f = lib.folders.get(&p.folder).ok_or(tr("Dossier inconnu."))?;
        let rel = if f.path.is_empty() { p.name.clone() } else { format!("{}/{}", f.path, p.name) };
        Ok((p, (f.volume.clone(), rel), path))
    }

    pub(crate) fn plan_rewrite(&self, a: &RewriteAsk) -> RewritePlan {
        let mut out = RewritePlan { what: a.what.clone(), inside: Vec::new(), beside: Vec::new(), same: 0, left: Vec::new() };
        let mut leave = |name: &str, why: &str| out.left.push((name.into(), why.into()));
        for id in &a.photos {
            let (p, path) = {
                let lib = self.read();
                let Some(p) = lib.get(*id).cloned() else { continue };
                let path = lib.path(&p);
                (p, path)
            };
            let Some(path) = path else {
                leave(&p.name, tr("Disque débranché."));
                continue;
            };
            if p.missing || !p.ready {
                leave(&p.name, if p.missing { tr("Fichier introuvable") } else { tr("Pas encore lue : attends la fin de l'indexation") });
                continue;
            }
            match &a.what {
                What::Rotate(t) => {
                    let file = patch::can_orient(p.kind);
                    if t.of(p.orientation()) == p.orientation() && (!file || p.shot.orientation == p.orientation()) {
                        out.same += 1;
                    } else if file {
                        out.inside.push(*id);
                    } else {
                        out.beside.push(*id);
                    }
                }
                What::Embed(kinds) => {
                    if !kinds.contains(&p.kind) || !patch::can_embed(p.kind) {
                        leave(&p.name, tr("Ce type de fichier n'est pas activé"));
                        continue;
                    }
                    let old = shelfcraft_media::probe(&path, p.kind).map(|i| i.xmp.map(|x| shelfcraft_media::xmp::parse(&x)).transpose());
                    match old {
                        Err(e) | Ok(Err(e)) => leave(&p.name, &e),
                        Ok(Ok(m)) => {
                            let m = m.unwrap_or_default();
                            if (Marks { orientation: p.marks.orientation, ..m }) == p.marks { out.same += 1 } else { out.inside.push(*id) }
                        }
                    }
                }
            }
        }
        out
    }

    /// Même image, avant et après : la preuve que seul le reste a changé.
    fn same_image(&self, a: &Path, b: &Path, kind: Kind) -> Result<bool, String> {
        let load = |p: &Path| shelfcraft_media::load(p, kind, &shelfcraft_media::probe(p, kind)?, u32::MAX, &*self.sys);
        Ok(load(a)? == load(b)?)
    }

    /// Écrit la version modifiée à côté de l'original, et la vérifie.
    fn prepare(&self, mut row: Rewrite, change: &(dyn Fn(&[u8], &Photo) -> Result<Vec<Splice>, String> + Sync)) -> Result<Prepared, String> {
        use std::io::{Read, Write};
        let (p, at, path) = self.spot(row.photo)?;
        row.at = at;
        let seen = look(&path)?;
        let old = std::fs::read(&path).map_err(|e| io_text(&e))?;
        let list = change(&old, &p)?;
        if list.is_empty() {
            row.before = hex(&old);
            (row.after, row.mtime, row.done) = (row.before.clone(), seen.1, true);
            return Ok(Prepared::Same(Box::new(row)));
        }
        let odd = || tr("Ce fichier a une forme inhabituelle : il n'a pas été modifié.").to_string();
        let new = patch::apply(&old, &list).ok_or_else(odd)?;
        let back = patch::inverse(&old, &list).ok_or_else(odd)?;
        if patch::apply(&new, &back).as_deref() != Some(&old[..]) {
            return Err(odd());
        }
        (row.before, row.after, row.mtime) = (hex(&old), hex(&new), seen.1);
        row.back = back.into_iter().map(|s| (s.at, s.cut, s.put)).collect();
        let dir = path.parent().ok_or_else(odd)?;
        let tmp = dir.join(format!("{TEMP}{}-{}.tmp", row.op, row.n));
        let r = (|| {
            let mut f = std::fs::File::options().write(true).create_new(true).open(&tmp).map_err(|e| match e.kind() {
                std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::ReadOnlyFilesystem => tr("Ce dossier est en lecture seule.").to_string(),
                _ => io_text(&e),
            })?;
            f.write_all(&new).and_then(|_| f.sync_all()).map_err(|e| io_text(&e))?;
            drop(f);
            let mut f = std::fs::File::open(&tmp).map_err(|e| io_text(&e))?;
            self.sys.uncached(&f);
            let mut back = Vec::with_capacity(new.len());
            f.read_to_end(&mut back).map_err(|e| io_text(&e))?;
            if back != new {
                return Err(tr("La relecture ne correspond pas : le disque est peut-être abîmé.").to_string());
            }
            if !self.same_image(&path, &tmp, p.kind)? {
                return Err(tr("L'image aurait changé : le fichier n'a pas été modifié.").to_string());
            }
            // Un disque exFAT n'a ni droits ni étiquettes : la date suffit.
            if self.sys.copy_attributes(&path, &tmp).is_err() {
                let when = std::fs::metadata(&path).and_then(|m| m.modified()).map_err(|e| io_text(&e))?;
                std::fs::File::options().write(true).open(&tmp).and_then(|f| f.set_modified(when)).map_err(|e| io_text(&e))?;
            }
            Ok(())
        })();
        if let Err(e) = r {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
        Ok(Prepared::Ready(Box::new(Ready { row, path, tmp, seen })))
    }

    /// La nouvelle version prend la place de l'ancienne, et la bibliothèque suit.
    fn swap(&self, r: &mut Ready) -> Result<(), Bad> {
        let _one = lock(&self.scanning);
        let _w = lock(&self.writing);
        if look(&r.path).map_err(Bad::Skip)? != r.seen {
            return Err(Bad::Skip(tr("Le fichier a changé entre-temps").into()));
        }
        self.tick()?;
        std::fs::rename(&r.tmp, &r.path).map_err(|e| Bad::Skip(io_text(&e)))?;
        self.tick()?;
        r.row.done = true;
        self.settle(&r.row, &r.path);
        Ok(())
    }

    /// Reprend dans la bibliothèque la taille, l'empreinte et l'orientation du fichier réécrit.
    fn settle(&self, row: &Rewrite, path: &Path) {
        let Ok(seen) = look(path) else { return };
        let print = shelfcraft_media::fingerprint(path).unwrap_or(0);
        let old = self.read().get(row.photo).map_or(0, |p| p.print);
        // Même image : la vignette sert encore.
        if print != 0
            && old != print
            && let Some(j) = self.cache.read(crate::cache::Size::Thumb, old)
        {
            self.cache.write(crate::cache::Size::Thumb, print, &j);
            if let Some(j) = self.cache.read(crate::cache::Size::Preview, old) {
                self.cache.write(crate::cache::Size::Preview, print, &j);
            }
        }
        self.update(vec![row.photo], |p| {
            (p.size, p.mtime, p.print) = (seen.0, seen.1, print);
            if let Some((_, to)) = row.turn {
                p.shot.orientation = to.into();
            }
            true
        });
    }

    // --- Après une coupure -------------------------------------------------------------------------

    /// L'empreinte de chaque fichier dit s'il a été remplacé ou non. Rien n'est à réparer : il faut
    /// seulement que le journal et la bibliothèque le sachent.
    pub(crate) fn recover_rewrites(&self, mut op: Operation, mut rows: Vec<Rewrite>) {
        let paths: Vec<Option<PathBuf>> = {
            let lib = self.read();
            rows.iter().map(|r| lib.resolve(&r.at.0, &r.at.1)).collect()
        };
        // Un disque débranché : on ne peut rien affirmer. L'opération attend, telle quelle.
        if paths.iter().any(Option::is_none) {
            return;
        }
        let _one = lock(&self.scanning);
        let _w = lock(&self.writing);
        let mine = format!("{TEMP}{}-", op.id);
        let mut dirs: Vec<PathBuf> = paths.iter().flatten().filter_map(|p| p.parent().map(Path::to_path_buf)).collect();
        dirs.sort();
        dirs.dedup();
        for d in dirs {
            for e in std::fs::read_dir(d).into_iter().flatten().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(&mine)) {
                let _ = std::fs::remove_file(e.path());
            }
        }
        for (r, path) in rows.iter_mut().zip(paths.iter().flatten()) {
            r.done = !r.after.is_empty() && std::fs::read(path).is_ok_and(|d| hex(&d) == r.after);
            if r.done {
                self.settle(r, path);
            }
        }
        // Les marques suivent le fichier : appliquées s'il est réécrit, retirées sinon.
        let mut marks = std::mem::take(&mut op.extra.marks);
        marks.retain(|m| rows.iter().find(|r| r.photo == m.0).is_none_or(|r| r.done));
        let undone: Vec<PhotoId> = rows.iter().filter(|r| !r.done).map(|r| r.photo).collect();
        self.put_marks(&marks);
        op.done = rows.len() - undone.len();
        op.extra.marks = marks;
        op.state = OpState::Stopped;
        self.save(vec![Write::Rewrites(rows), Write::Operation(Box::new(op.clone()))]);
        self.recovered(op);
    }

    pub(crate) fn recovered(&self, op: Operation) {
        let mut lib = self.write();
        lib.operations.insert(op.id, op.clone());
        lib.rev += 1;
        drop(lib);
        self.notice(tf!("« {nom} » a été interrompu : {n} photos sur {total} étaient faites. Le journal des opérations permet de tout remettre comme avant.", nom = op.name, n = op.done, total = op.photos));
    }

    /// Pose l'« après » de chaque marque.
    pub(crate) fn put_marks(&self, list: &[(PhotoId, Marks, Marks)]) {
        let mut ids = Vec::new();
        let mut lib = self.write();
        for (id, before, after) in list {
            if let Some(p) = lib.get_mut(*id) {
                p.marks = after.merge(before, &p.marks).0;
                p.unsaved = true;
                ids.push(*id);
            }
        }
        drop(lib);
        self.save_photos(&ids);
        self.mark_dirty(&ids);
    }
}

impl Run<'_> {
    fn log(&mut self, rows: &[Rewrite], sure: bool) -> Result<(), Bad> {
        let w = vec![Write::Operation(Box::new(self.op.clone())), Write::Rewrites(rows.to_vec())];
        if !sure {
            self.i.save(w);
            return Ok(());
        }
        if self.i.save_now(w) { Ok(()) } else { Err(Bad::Halt(tr("Le journal n'a pas pu être écrit : rien n'est modifié sans lui.").into())) }
    }

    fn one_done(&mut self) {
        self.op.done += 1;
        let done = self.op.done;
        self.i.sort_state(|s| s.done = done);
    }
    fn missed(&self, id: PhotoId, e: String) {
        let name = self.i.read().get(id).map_or_else(|| id.to_string(), |p| p.name.clone());
        self.i.sort_state(|s| s.errors.push((name, e)));
    }

    /// Réécrit des photos, par paquets. `marks` : ce que devient chacune dans l'app une fois écrite.
    fn rewrite(&mut self, photos: &[(PhotoId, Option<(u8, u8)>)], change: &(dyn Fn(&[u8], &Photo) -> Result<Vec<Splice>, String> + Sync), marks: &dyn Fn(PhotoId) -> Option<(Marks, Marks)>) -> Result<(), Bad> {
        let i = self.i;
        for pack in photos.chunks(PACK) {
            // Les lignes d'abord, vides : après une coupure, on saura où chercher.
            let mut rows = Vec::new();
            for (id, turn) in pack {
                match i.spot(*id) {
                    Ok((_, at, _)) => {
                        self.n += 1;
                        rows.push(Rewrite { op: self.op.id, n: self.n, photo: *id, at, turn: *turn, ..Default::default() });
                    }
                    Err(e) => self.missed(*id, e),
                }
            }
            self.log(&rows, true)?;
            i.tick()?;
            let slots: Vec<Mutex<Option<Result<Prepared, String>>>> = rows.iter().map(|_| Mutex::new(None)).collect();
            let next = AtomicUsize::new(0);
            std::thread::scope(|s| {
                for _ in 0..4.min(rows.len()) {
                    s.spawn(|| {
                        while let Some(k) = Some(next.fetch_add(1, Ordering::Relaxed)).filter(|k| *k < rows.len() && !i.sort_stop.load(Ordering::Relaxed)) {
                            // Un fichier piégé peut faire paniquer un décodeur.
                            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| i.prepare(rows[k].clone(), change))).unwrap_or_else(|_| Err(tr("Image illisible : fichier abîmé ou variante inconnue.").into()));
                            *lock(&slots[k]) = Some(r);
                        }
                    });
                }
            });
            let (mut ready, mut same) = (Vec::new(), Vec::new());
            for (row, slot) in rows.iter().zip(slots) {
                match slot.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner) {
                    Some(Ok(Prepared::Ready(r))) => ready.push(*r),
                    Some(Ok(Prepared::Same(done))) => {
                        same.push(*done);
                        if let Some((a, b)) = marks(row.photo) {
                            i.put_marks(&[(row.photo, a.clone(), b.clone())]);
                            self.op.extra.marks.push((row.photo, a, b));
                        }
                        self.one_done();
                    }
                    Some(Err(e)) => self.missed(row.photo, e),
                    None => {}
                }
            }
            i.save(vec![Write::Rewrites(same)]);
            let r = self.swap_all(&mut ready, marks);
            if !matches!(r, Err(Bad::Cut)) {
                ready.iter().filter(|r| !r.row.done).for_each(|r| drop(std::fs::remove_file(&r.tmp)));
            }
            r?;
        }
        Ok(())
    }

    fn swap_all(&mut self, ready: &mut [Ready], marks: &dyn Fn(PhotoId) -> Option<(Marks, Marks)>) -> Result<(), Bad> {
        let i = self.i;
        i.tick()?;
        if i.sort_stop.load(Ordering::Relaxed) {
            return Err(Bad::Cancelled);
        }
        let kept = self.op.extra.marks.len();
        self.op.extra.marks.extend(ready.iter().filter_map(|r| marks(r.row.photo).map(|m| (r.row.photo, m.0, m.1))));
        // De quoi tout rendre, sur le disque, avant de toucher à quoi que ce soit.
        self.log(&ready.iter().map(|r| r.row.clone()).collect::<Vec<_>>(), true)?;
        let mut end = Ok(());
        for r in ready.iter_mut() {
            if end.is_err() || i.sort_stop.load(Ordering::Relaxed) {
                end = end.and(Err(Bad::Cancelled));
                break;
            }
            match i.swap(r) {
                Ok(()) => {
                    if let Some((a, b)) = marks(r.row.photo) {
                        i.put_marks(&[(r.row.photo, a, b)]);
                    }
                    self.one_done();
                }
                Err(Bad::Skip(e)) => self.missed(r.row.photo, e),
                Err(e) => end = Err(e),
            }
        }
        if matches!(end, Err(Bad::Cut)) {
            return end;
        }
        let failed: Vec<PhotoId> = ready.iter().filter(|r| !r.row.done).map(|r| r.row.photo).collect();
        let mut k = 0;
        self.op.extra.marks.retain(|m| {
            k += 1;
            k <= kept || !failed.contains(&m.0)
        });
        self.log(&ready.iter().map(|r| r.row.clone()).collect::<Vec<_>>(), false)?;
        end
    }

    /// Rend chaque photo telle qu'elle était, à l'octet près. Si une autre app l'a modifiée depuis,
    /// l'orientation est remise ; le reste n'est pas touché.
    pub fn restore(&mut self, rows: &[Rewrite]) -> Result<(), Bad> {
        let rows: Vec<&Rewrite> = rows.iter().filter(|r| r.done).rev().collect();
        let photos: Vec<(PhotoId, Option<(u8, u8)>)> = rows.iter().map(|r| (r.photo, r.turn.map(|(a, b)| (b, a)))).collect();
        let of = |id: PhotoId| rows.iter().find(|r| r.photo == id).copied();
        let change = |d: &[u8], p: &Photo| -> Result<Vec<Splice>, String> {
            let r = of(p.id).ok_or(tr("Photo inconnue."))?;
            let now = hex(d);
            if now == r.before {
                return Ok(Vec::new());
            }
            if now == r.after {
                return Ok(r.back.iter().map(|(at, cut, put)| Splice { at: *at, cut: *cut, put: put.clone() }).collect());
            }
            match r.turn {
                Some((from, to)) if p.shot.orientation.get() == to => patch::orient(d, p.kind, from.into()),
                _ => Err(tr("Ce fichier a changé depuis : il n'est pas touché.").into()),
            }
        };
        self.rewrite(&photos, &change, &|_| None)
    }
}

/// Plan calculé à côté : lire les notes de milliers de photos prend du temps.
#[derive(Default)]
pub struct RewriteLater {
    slot: Arc<Mutex<Option<RewritePlan>>>,
    pub started: bool,
}

impl RewriteLater {
    pub fn start(&mut self, e: &Engine, a: RewriteAsk) {
        self.started = true;
        let (slot, i) = (self.slot.clone(), e.inner.clone());
        let _ = std::thread::Builder::new().name("lecture".into()).spawn(move || {
            *lock(&slot) = Some(i.plan_rewrite(&a));
            (i.wake)();
        });
    }
    /// Le plan, une fois prêt.
    pub fn take(&self) -> Option<RewritePlan> {
        lock(&self.slot).take()
    }
}

/// Marques d'une photo tournée : l'app ne garde une orientation à elle que si le fichier ne la dit
/// pas, ou si son XMP en parle déjà.
fn turned(p: &Photo, synced: Option<&Synced>, o: Orientation, inside: bool) -> Marks {
    let file = if inside { o } else { p.shot.orientation };
    let own = o != file || synced.is_some_and(|s| s.marks.orientation.is_some());
    Marks { orientation: own.then_some(o), ..p.marks.clone() }
}

impl Engine {
    /// Ce qui serait écrit. Lit les fichiers : pas sur le fil de l'interface.
    pub fn plan_rewrite(&self, a: &RewriteAsk) -> RewritePlan {
        self.inner.plan_rewrite(a)
    }

    pub fn ask_rewrite(&self, plan: Arc<RewritePlan>) -> Result<(), String> {
        if plan.count() == 0 {
            return Err(tr("Il n'y a rien à changer.").into());
        }
        let state = SortState { name: plan.name(), kind: plan.kind(), phase: Phase::Waiting, agent: true, total: plan.count(), ..Default::default() };
        self.ask_op(crate::Request::Rewrite(plan), state)
    }

    /// Écrit, en arrière-plan. Renvoie le numéro de l'opération au journal.
    pub fn apply_rewrite(&self, plan: &RewritePlan, agent: bool) -> Result<i64, String> {
        if plan.count() == 0 {
            return Err(tr("Il n'y a rien à changer.").into());
        }
        let plan = plan.clone();
        let extra = Extra { kind: plan.kind(), ..Default::default() };
        let op = Operation { id: self.next_operation(), at: date::now(), name: plan.name(), agent, photos: plan.count(), extra, ..Default::default() };
        self.begin(op, move |i, op| {
            let _awake = i.sys.keep_awake();
            if i.options().xmp == XmpMode::Auto {
                i.write_sidecars(true);
            }
            let (id, label) = (op.id, format!("{} ({})", op.name, tn!(op.photos, "{n} photo", "{n} photos")));
            let mut run = Run::new(i, op, Clash::Number);
            let r = run.write_plan(&plan);
            let (cut, any) = (matches!(r, Err(Bad::Cut)), run.op.done > 0);
            run.finish(r);
            if any && !cut {
                i.record(label, agent, Action::Operation(id));
            }
        })
    }
}

impl Run<'_> {
    fn write_plan(&mut self, plan: &RewritePlan) -> Result<(), Bad> {
        self.swear(&[])?;
        let i = self.i;
        let french = i.options().french_labels;
        match plan.what {
            What::Embed(_) => {
                let photos: Vec<_> = plan.inside.iter().map(|p| (*p, None)).collect();
                self.rewrite(&photos, &|d, p| patch::embed(d, p.kind, &p.marks, french), &|_| None)
            }
            What::Rotate(t) => {
                // Tout est décidé avant : une rotation posée pendant l'opération ne s'y ajoute pas.
                let mut goal = std::collections::HashMap::new();
                {
                    let lib = i.read();
                    for (id, inside) in plan.inside.iter().map(|p| (*p, true)).chain(plan.beside.iter().map(|p| (*p, false))) {
                        let Some(p) = lib.get(id) else { continue };
                        let o = t.of(p.orientation());
                        goal.insert(id, (o, p.shot.orientation, p.marks.clone(), turned(p, lib.synced.get(&id), o, inside)));
                    }
                }
                let marks = |id: PhotoId| goal.get(&id).filter(|g| g.2 != g.3).map(|g| (g.2.clone(), g.3.clone()));
                let beside: Vec<(PhotoId, Marks, Marks)> = plan.beside.iter().filter_map(|id| marks(*id).map(|m| (*id, m.0, m.1))).collect();
                self.op.extra.marks.extend(beside.iter().cloned());
                self.op.done += plan.beside.len();
                self.swear(&[])?;
                i.tick()?;
                i.put_marks(&beside);
                let photos: Vec<_> = plan.inside.iter().filter_map(|id| goal.get(id).map(|g| (*id, Some((g.1.get(), g.0.get()))))).collect();
                self.rewrite(&photos, &|d, p| goal.get(&p.id).map_or_else(|| Ok(Vec::new()), |g| patch::orient(d, p.kind, g.0)), &marks)
            }
        }
    }
}
