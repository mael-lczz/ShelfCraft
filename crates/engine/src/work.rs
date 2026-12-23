//! Fils de travail : ce qui est à l'écran d'abord, ses voisines ensuite, l'indexation enfin.

use crate::cache::{PREVIEW, Size, THUMB};
use crate::{Engine, Inner, Progress, lock};
use shelfcraft_core::*;
use std::collections::{HashSet, VecDeque};
use std::sync::atomic::Ordering;
use std::time::Duration;

#[derive(Default)]
pub struct Queue {
    /// Grandes images, la plus urgente d'abord : photo et côté voulu.
    large: VecDeque<(PhotoId, u32)>,
    thumbs: VecDeque<PhotoId>,
    /// Photos à l'écran.
    visible: HashSet<PhotoId>,
    /// À indexer : ordre d'arrivée, et celles qui restent.
    index: VecDeque<PhotoId>,
    pending: HashSet<PhotoId>,
    reread: VecDeque<PhotoId>,
    /// Vignettes perdues à refaire, quand il n'y a rien d'autre.
    fill: VecDeque<PhotoId>,
    busy: HashSet<Job>,
}

/// Fils occupés au plus à refaire des vignettes : le tri garde les autres.
const FILLERS: usize = 2;
/// Une photo plus grande que cela est lente à décoder : son aperçu est gardé.
const HEAVY: u32 = 3000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Job {
    Large(PhotoId, u32),
    Thumb(PhotoId),
    Index(PhotoId),
    Reread(PhotoId),
    Fill(PhotoId),
}

/// Image prête pour l'interface.
#[derive(Debug)]
pub enum Loaded {
    Thumb(PhotoId, Result<Pixels, String>),
    Large(PhotoId, u32, Result<Pixels, String>),
}

impl Queue {
    fn pop(&mut self) -> Option<Job> {
        while let Some((id, side)) = self.large.pop_front() {
            if self.busy.insert(Job::Large(id, side)) {
                return Some(Job::Large(id, side));
            }
        }
        while let Some(id) = self.thumbs.pop_front() {
            // Pas encore indexée : l'indexer donne aussi sa vignette.
            let j = if self.pending.remove(&id) { Job::Index(id) } else { Job::Thumb(id) };
            if !self.busy.contains(&Job::Index(id)) && self.busy.insert(j) {
                return Some(j);
            }
        }
        if let Some(id) = self.reread.pop_front() {
            self.busy.insert(Job::Reread(id));
            return Some(Job::Reread(id));
        }
        while let Some(id) = self.index.pop_front() {
            if self.pending.remove(&id) {
                self.busy.insert(Job::Index(id));
                return Some(Job::Index(id));
            }
        }
        if self.busy.iter().filter(|j| matches!(j, Job::Fill(_))).count() < FILLERS
            && let Some(id) = self.fill.pop_front()
        {
            self.busy.insert(Job::Fill(id));
            return Some(Job::Fill(id));
        }
        None
    }
}

/// Copie réduite, sans dupliquer l'image entière en mémoire.
fn reduced(x: &Pixels, side: u32) -> Option<Pixels> {
    let long = x.w.max(x.h).max(1);
    let scale = |v: u32| (v as u64 * side.min(long) as u64 / long as u64).max(1) as u32;
    shelfcraft_media::resize(x, [0.0, 0.0, 1.0, 1.0], scale(x.w), scale(x.h)).ok()
}

pub fn run(i: &Inner) {
    let mut q = lock(&i.queue);
    while !i.stopped() {
        let Some(job) = q.pop() else {
            q = i.bell.wait_timeout(q, Duration::from_millis(500)).map_or_else(|e| e.into_inner().0, |r| r.0);
            continue;
        };
        drop(q);
        // Un fichier piégé peut faire paniquer un décodeur : le fil continue, la photo a une erreur.
        let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| i.work(job))).is_ok();
        if !ok {
            i.crashed(job);
        }
        q = lock(&i.queue);
        q.busy.remove(&job);
        if matches!(job, Job::Index(_)) {
            i.done.fetch_add(1, Ordering::Relaxed);
            i.count_done(&q);
        }
    }
}

/// Range le cache au lancement, puis quand il dépasse sa taille ; et refait les vignettes perdues.
pub fn cache_loop(i: &Inner) {
    // Disques branchés à la dernière vérification : un retour peut permettre de refaire des vignettes.
    let mut seen = None;
    while !i.stopped() {
        let max = i.options().cache_mb.max(50) << 20;
        let now = i.rewatch.load(Ordering::Relaxed);
        let fresh = seen != Some(now) || i.refill.swap(false, Ordering::Relaxed);
        if fresh || i.cache.size() > max {
            seen = Some(now);
            let lib = i.read();
            let keep = lib.all().iter().filter(|p| lib.is_offline(p)).map(|p| p.print).collect();
            drop(lib);
            let there = i.cache.trim(max, &keep);
            if fresh {
                i.fill(&there, max);
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

impl Inner {
    /// Plus rien à indexer et plus de parcours : le compteur repart de zéro. À appeler quand l'un des
    /// deux finit, car rien ne dit lequel sera le dernier.
    pub fn count_done(&self, q: &Queue) {
        let left = q.pending.len() + q.busy.iter().filter(|j| matches!(j, Job::Index(_))).count();
        if left == 0 && self.scans.load(Ordering::Relaxed) == 0 {
            self.total.store(0, Ordering::Relaxed);
            self.done.store(0, Ordering::Relaxed);
        }
    }

    pub fn enqueue(&self, index: Vec<PhotoId>, reread: Vec<PhotoId>) {
        if index.is_empty() && reread.is_empty() {
            return;
        }
        let mut q = lock(&self.queue);
        for id in index {
            if !q.busy.contains(&Job::Index(id)) && q.pending.insert(id) {
                q.index.push_back(id);
                self.total.fetch_add(1, Ordering::Relaxed);
            }
        }
        q.reread.extend(reread);
        drop(q);
        self.bell.notify_all();
    }

    /// Met en attente les vignettes absentes du cache, tant qu'elles y tiendront.
    fn fill(&self, there: &HashSet<u64>, max: u64) {
        let ids: Vec<PhotoId> = {
            let lib = self.read();
            lib.visible().filter(|p| p.ready && !p.missing && p.error.is_none() && p.print != 0 && !there.contains(&p.print) && !lib.is_offline(p)).map(|p| p.id).collect()
        };
        // Taille moyenne d'une vignette, ou 40 Ko si le cache est vide.
        let one = self.cache.size().checked_div(there.len() as u64).unwrap_or(40_000).clamp(20_000, 200_000);
        let room = (max - max / 10).saturating_sub(self.cache.size()) / one;
        lock(&self.queue).fill = ids.into_iter().take(room as usize).collect();
        self.bell.notify_all();
    }

    pub fn send(&self, l: Loaded) {
        let _ = lock(&self.loaded).send(l);
        (self.wake)();
    }

    fn work(&self, job: Job) {
        match job {
            Job::Index(id) => self.index(id),
            Job::Reread(id) => {
                self.read_sidecar(id, None);
                self.save_photos(&[id]);
                (self.wake)();
            }
            Job::Thumb(id) => {
                let r = self.thumb(id);
                self.send(Loaded::Thumb(id, r));
            }
            Job::Large(id, side) => match self.large(id, side) {
                Ok((x, keep)) => {
                    // L'écran d'abord ; l'aperçu se range ensuite.
                    let small = keep.and_then(|print| Some((print, reduced(&x, PREVIEW)?)));
                    self.send(Loaded::Large(id, side, Ok(x)));
                    if let Some((print, x)) = small
                        && let Ok(j) = shelfcraft_media::encode_thumb(&x, 85)
                    {
                        self.cache.write(Size::Preview, print, &j);
                    }
                }
                Err(e) => self.send(Loaded::Large(id, side, Err(e))),
            },
            // Seulement pour le cache : l'écran la demandera s'il en a besoin.
            Job::Fill(id) => drop(self.thumb(id)),
        }
    }

    fn crashed(&self, job: Job) {
        let e = || tr("Image illisible : fichier abîmé ou variante inconnue.").to_string();
        match job {
            Job::Thumb(id) => self.send(Loaded::Thumb(id, Err(e()))),
            Job::Large(id, side) => self.send(Loaded::Large(id, side, Err(e()))),
            Job::Fill(_) => {}
            Job::Index(id) | Job::Reread(id) => self.update(vec![id], |p| {
                p.ready = true;
                p.error = Some(e());
                true
            }),
        }
    }

    fn index(&self, id: PhotoId) {
        let lib = self.read();
        let Some(p) = lib.get(id).cloned() else { return };
        // Disque débranché entre-temps : elle sera reprise à son retour.
        let Some(path) = lib.path(&p) else { return };
        drop(lib);
        let print = match shelfcraft_media::fingerprint(&path) {
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return self.update(vec![id], |p| {
                    p.missing = true;
                    true
                });
            }
            Err(_) => 0,
        };
        let probe = shelfcraft_media::probe(&path, p.kind);
        let visible = || lock(&self.queue).visible.contains(&id);
        let mut error = None;
        let mut pixels = None;
        match &probe {
            Err(e) => error = Some(e.clone()),
            Ok(_) if self.cache.has(Size::Thumb, print) && !visible() => {}
            Ok(i) => match shelfcraft_media::load(&path, p.kind, i, THUMB, &*self.sys) {
                Ok(x) => {
                    let x = shelfcraft_media::shrink(x, THUMB);
                    if let Ok(j) = shelfcraft_media::encode_thumb(&x, 85)
                        && print != 0
                    {
                        self.cache.write(Size::Thumb, print, &j);
                    }
                    pixels = Some(x);
                }
                Err(e) => error = Some(e),
            },
        }
        let embedded = probe.as_ref().ok().and_then(|i| i.xmp.as_deref()).and_then(|x| shelfcraft_media::xmp::parse(x).ok());
        self.read_sidecar(id, embedded);
        self.step();
        let mut lib = self.write();
        let shot = probe.ok().map(|i| {
            let mut s = i.shot;
            (s.camera, s.lens) = (lib.share(s.camera), lib.share(s.lens));
            s
        });
        if let Some(p) = lib.get_mut(id) {
            p.print = print;
            p.ready = true;
            p.error = error.clone();
            if let Some(s) = shot {
                p.shot = s;
            }
        }
        // Des mots-clés posés par un import pendant la lecture.
        let late = lib.get(id).is_some_and(|p| p.unsaved);
        drop(lib);
        if late {
            self.mark_dirty(&[id]);
        }
        self.save_photos(&[id]);
        match (pixels, error) {
            (Some(x), _) if visible() => self.send(Loaded::Thumb(id, Ok(x))),
            (None, Some(e)) if visible() => self.send(Loaded::Thumb(id, Err(e))),
            // Sinon, l'écran demandera la vignette au cache.
            _ => (self.wake)(),
        }
    }

    pub fn source(&self, id: PhotoId) -> Result<(Photo, std::path::PathBuf), String> {
        let lib = self.read();
        let p = lib.get(id).ok_or(tr("Photo inconnue."))?;
        let path = lib.path(p).ok_or(tr("Disque débranché."))?;
        Ok((p.clone(), path))
    }

    /// Vignette du cache, refaite depuis la photo si le système l'a effacée.
    pub fn thumb(&self, id: PhotoId) -> Result<Pixels, String> {
        let print = self.read().get(id).map_or(0, |p| p.print);
        if let Some(j) = self.cache.read(Size::Thumb, print)
            // `false` : déjà dans l'espace de l'écran.
            && let Ok(x) = shelfcraft_media::decode_jpeg(&j, false)
        {
            return Ok(x);
        }
        let x = shelfcraft_media::shrink(self.decode(id, THUMB)?, THUMB);
        if print != 0
            && let Ok(j) = shelfcraft_media::encode_thumb(&x, 85)
        {
            self.cache.write(Size::Thumb, print, &j);
        }
        Ok(x)
    }

    fn decode(&self, id: PhotoId, side: u32) -> Result<Pixels, String> {
        let (p, path) = self.source(id)?;
        if p.missing {
            return Err(tr("Fichier introuvable.").into());
        }
        shelfcraft_media::load(&path, p.kind, &shelfcraft_media::probe(&path, p.kind)?, side, &*self.sys)
    }

    /// Assez grande pour `side`, et pas beaucoup plus : la mémoire de la carte graphique est comptée.
    /// Renvoie aussi l'empreinte sous laquelle garder un aperçu, si cela vaut la peine.
    fn large(&self, id: PhotoId, side: u32) -> Result<(Pixels, Option<u64>), String> {
        let (print, heavy, away) = {
            let lib = self.read();
            let p = lib.get(id).ok_or(tr("Photo inconnue."))?;
            let whole = p.shot.preview.0.max(p.shot.preview.1);
            // Sur un disque qui peut partir, l'aperçu servira quand il ne sera plus là.
            let volume = lib.folders.get(&p.folder).map(|f| f.volume.as_str()).unwrap_or_default();
            let removable = lock(&self.mounted).iter().any(|m| m.volume.uuid == volume);
            (p.print, whole > HEAVY || p.kind == Kind::Heic || removable, lib.is_offline(p) || p.missing)
        };
        let kept = || self.cache.read(Size::Preview, print).and_then(|j| shelfcraft_media::decode_jpeg(&j, false).ok());
        if (away || heavy && side <= PREVIEW)
            && let Some(x) = kept()
        {
            return Ok((x, None));
        }
        let x = self.decode(id, side)?;
        // Jusqu'à deux fois trop grande, la carte graphique la réduit sans perte visible : le temps
        // gagné ici se voit à chaque changement de photo.
        let x = if x.w.max(x.h) as f32 > side as f32 * 2.0 { shelfcraft_media::shrink(x, side) } else { x };
        Ok((x, (heavy && print != 0 && !self.cache.has(Size::Preview, print)).then_some(print)))
    }
}

impl Engine {
    /// Ce dont l'écran a besoin maintenant ; remplace la demande précédente.
    /// `large` : grandes images, par urgence. `thumbs` : vignettes absentes de l'écran.
    /// `visible` : tout ce qui est affiché.
    pub fn request(&self, large: Vec<(PhotoId, u32)>, thumbs: Vec<PhotoId>, visible: HashSet<PhotoId>) {
        let mut q = lock(&self.inner.queue);
        q.large = large.into();
        q.thumbs = thumbs.into();
        q.visible = visible;
        let any = !q.large.is_empty() || !q.thumbs.is_empty();
        drop(q);
        if any {
            self.inner.bell.notify_all();
        }
    }

    /// Images terminées depuis le dernier appel.
    pub fn loaded(&self) -> Vec<Loaded> {
        lock(&self.loads).try_iter().collect()
    }

    pub fn progress(&self) -> Option<Progress> {
        let i = &self.inner;
        let (done, total, scanning) = (i.done.load(Ordering::Relaxed), i.total.load(Ordering::Relaxed), i.scans.load(Ordering::Relaxed) > 0);
        (total > 0 || scanning).then_some(Progress { done: done.min(total), total, scanning })
    }

    /// Arrête l'indexation ; les photos déjà trouvées restent, sans leurs informations.
    pub fn cancel_index(&self) {
        let mut q = lock(&self.inner.queue);
        q.index.clear();
        q.pending.clear();
        drop(q);
        self.inner.total.store(0, Ordering::Relaxed);
        self.inner.done.store(0, Ordering::Relaxed);
    }

    /// Vignettes qui restent à refaire, quand le cache a été vidé.
    pub fn refilling(&self) -> usize {
        lock(&self.inner.queue).fill.len()
    }

    /// Photos dont l'indexation n'est pas faite, hors disques débranchés.
    pub fn unindexed(&self) -> usize {
        let lib = self.inner.read();
        lib.visible().filter(|p| !p.ready && !p.missing && !lib.is_offline(p)).count()
    }

    /// Reprend une indexation arrêtée.
    pub fn resume_index(&self) {
        let lib = self.inner.read();
        let ids = lib.visible().filter(|p| !p.ready && !p.missing && !lib.is_offline(p)).map(|p| p.id).collect();
        drop(lib);
        self.inner.enqueue(ids, Vec::new());
    }

    /// Grande image, tout de suite (mesures).
    pub fn large_now(&self, id: PhotoId, side: u32) -> Result<Pixels, String> {
        self.inner.large(id, side).map(|x| x.0)
    }

    /// Planche de vignettes, `columns` par ligne, pour qu'un agent en compare beaucoup d'un coup.
    /// Renvoie aussi les photos qui n'ont pas pu être dessinées.
    pub fn contact_sheet(&self, ids: &[PhotoId], columns: usize, cell: u32) -> Result<(Vec<u8>, Vec<PhotoId>), String> {
        const GAP: u32 = 6;
        let columns = columns.clamp(1, ids.len().max(1));
        let rows = ids.len().div_ceil(columns);
        let step = cell + GAP;
        let (w, h) = (columns as u32 * step + GAP, rows as u32 * step + GAP);
        let mut sheet = Pixels { w, h, rgba: [28, 28, 30, 255].repeat((w * h) as usize) };
        let mut blank = Vec::new();
        for (k, id) in ids.iter().enumerate() {
            let turn = self.inner.read().get(*id).map(Photo::orientation).unwrap_or_default();
            let Ok(x) = self.inner.thumb(*id) else {
                blank.push(*id);
                continue;
            };
            let x = shelfcraft_media::upright(shelfcraft_media::shrink(x, cell), turn);
            let left = GAP + (k % columns) as u32 * step + (cell - x.w.min(cell)) / 2;
            let top = GAP + (k / columns) as u32 * step + (cell - x.h.min(cell)) / 2;
            for (y, row) in x.rgba.chunks_exact(x.w as usize * 4).enumerate() {
                let at = ((top + y as u32) * w + left) as usize * 4;
                if let Some(to) = sheet.rgba.get_mut(at..at + row.len()) {
                    to.copy_from_slice(row);
                }
            }
        }
        Ok((shelfcraft_media::encode_thumb(&sheet, 82)?, blank))
    }

    /// JPEG d'au plus `side` pixels, à l'endroit, pour un agent.
    pub fn picture(&self, id: PhotoId, side: u32) -> Result<Vec<u8>, String> {
        let o = self.inner.read().get(id).ok_or(tr("Photo inconnue."))?.orientation();
        let x = if side <= THUMB { self.inner.thumb(id)? } else { self.inner.large(id, side).map(|x| x.0).or_else(|_| self.inner.thumb(id))? };
        shelfcraft_media::encode_thumb(&shelfcraft_media::upright(shelfcraft_media::shrink(x, side), o), 80)
    }
}
