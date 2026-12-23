//! Doublons : même contenu, ou même photo exportée plusieurs fois ; et leur mise à la Corbeille.
//!
//! L'analyse tourne à côté et garde ce qu'elle apprend de chaque photo dans le catalogue : fermer
//! l'app n'en perd rien. Une photo gardée est relue juste avant de jeter ses doubles ; sans elle,
//! rien n'est jeté.

use crate::sort::{Bad, Run, SortState, sidecars, split, there};
use crate::{Action, Engine, Inner, Phase, lock};
use shelfcraft_catalog::{Look, Write};
use shelfcraft_core::operation::Extra;
use shelfcraft_core::rules::Clash;
use shelfcraft_core::settings::XmpMode;
use shelfcraft_core::*;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// Disque imaginaire où vont les photos jetées : elles gardent notes et collections, hors de vue, et
/// les retrouvent si on annule.
pub(crate) const BIN: &str = "corbeille";

/// Empreinte visuelle : 256 bits de formes, lesquels comptent, puis 64 couleurs moyennes.
const BITS: usize = 32;
const SIZE: usize = BITS * 2 + 192;

#[derive(Default)]
pub struct Dups {
    looks: Mutex<Option<HashMap<PhotoId, Look>>>,
    state: Mutex<DupState>,
    pub thread: Mutex<Option<std::thread::JoinHandle<()>>>,
    stop: AtomicBool,
    groups: Mutex<Arc<Vec<DupGroup>>>,
    rev: AtomicU64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DupState {
    pub phase: Option<Phase>,
    pub total: usize,
    pub done: usize,
    /// Photos qui n'ont pas pu être comparées : illisibles, ou sans relief.
    pub blind: usize,
    /// Action d'agent qui l'a lancée.
    pub act: i64,
}

/// Des photos identiques, ou presque.
#[derive(Clone, Debug, PartialEq)]
pub struct DupGroup {
    /// Même contenu, à l'octet près.
    pub exact: bool,
    /// La meilleure d'abord : celle que l'on propose de garder.
    pub photos: Vec<PhotoId>,
    /// Compagnes RAW ou JPEG de la première : ce ne sont pas des doubles d'elle.
    pub pair: Vec<PhotoId>,
    /// Place occupée par les autres.
    pub extra: u64,
}

/// Des doublons à jeter : pour chaque groupe, ce qu'on garde et ce qu'on jette.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TrashJob {
    pub groups: Vec<TrashGroup>,
    /// Réunir notes, mots-clés et collections sur la photo gardée.
    pub merge: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TrashGroup {
    pub exact: bool,
    pub keep: PhotoId,
    pub remove: Vec<PhotoId>,
}

impl TrashJob {
    pub fn count(&self) -> usize {
        self.groups.iter().map(|g| g.remove.len()).sum()
    }
}

/// Formes et couleurs d'une image à l'endroit ; `None` : trop unie pour être reconnue.
fn see(p: &Pixels) -> Option<Vec<u8>> {
    const N: usize = 64;
    const K: usize = 17;
    if p.w == 0 || p.h == 0 {
        return None;
    }
    let small = shelfcraft_media::resize(p, [0.0, 0.0, 1.0, 1.0], N as u32, N as u32).ok()?;
    let px = small.rgba.as_chunks::<4>().0;
    let gray: Vec<f32> = px.iter().map(|c| 0.299 * c[0] as f32 + 0.587 * c[1] as f32 + 0.114 * c[2] as f32).collect();
    // Les basses fréquences (transformée en cosinus) résistent à la compression et à la réduction.
    let wave: Vec<[f32; N]> = (0..K).map(|k| std::array::from_fn(|x| (std::f32::consts::PI * k as f32 * (x as f32 + 0.5) / N as f32).cos())).collect();
    let rows: Vec<[f32; K]> = (0..N).map(|y| std::array::from_fn(|k| (0..N).map(|x| gray[y * N + x] * wave[k][x]).sum())).collect();
    let mut freq = Vec::with_capacity(K * K);
    for (v, w) in wave.iter().enumerate() {
        // La toute première est la luminosité moyenne : elle ne dit rien des formes.
        for u in usize::from(v == 0)..K {
            if freq.len() < BITS * 8 {
                freq.push(rows.iter().zip(w).map(|(r, w)| r[u] * w).sum::<f32>());
            }
        }
    }
    let energy = freq.iter().map(|f| f.abs()).sum::<f32>() / freq.len() as f32;
    if energy < 60.0 {
        return None;
    }
    let mut out = vec![0u8; BITS * 2];
    // Le signe de chaque fréquence : positif ou négatif, il ne dépend ni de la lumière ni du contraste.
    // Une fréquence presque nulle change de signe au moindre bruit : elle ne compte pas.
    for (k, f) in freq.iter().enumerate() {
        out[k / 8] |= u8::from(*f > 0.0) << (k % 8);
        out[BITS + k / 8] |= u8::from(f.abs() > energy * 0.08) << (k % 8);
    }
    for by in 0..8 {
        for bx in 0..8 {
            let mut sum = [0u32; 3];
            for k in 0..64 {
                let c = px[(by * 8 + k / 8) * N + bx * 8 + k % 8];
                sum.iter_mut().zip(c).for_each(|(s, v)| *s += v as u32);
            }
            out.extend(sum.map(|s| (s / 64) as u8));
        }
    }
    Some(out)
}

/// Écart entre deux empreintes : formes (0 à 256) et couleurs (0 à 255).
fn gap(a: &[u8], b: &[u8]) -> (u32, f32) {
    let word = |x: &[u8], k: usize| x[k * 8..].first_chunk::<8>().map_or(0, |b| u64::from_le_bytes(*b));
    let (mut wrong, mut seen) = (0, 0);
    for k in 0..BITS / 8 {
        let both = word(&a[BITS..], k) & word(&b[BITS..], k);
        wrong += ((word(a, k) ^ word(b, k)) & both).count_ones();
        seen += both.count_ones();
    }
    // Rapporté à 256 ; trop peu de points communs ne prouve rien.
    let shape = if seen < 40 { 256 } else { wrong * 256 / seen };
    if shape > limits(10).0 {
        return (shape, 255.0);
    }
    let color: u32 = a[BITS * 2..].iter().zip(&b[BITS * 2..]).map(|(a, b)| a.abs_diff(*b) as u32).sum();
    (shape, color as f32 / 192.0)
}

/// Écarts admis, de 0 (strict) à 10 (large).
fn limits(likeness: u8) -> (u32, f32) {
    let k = likeness.min(10) as u32;
    (8 + k * 6, 3.0 + k as f32 * 1.3)
}

struct Sets(Vec<usize>);
impl Sets {
    fn root(&mut self, mut k: usize) -> usize {
        while self.0[k] != k {
            self.0[k] = self.0[self.0[k]];
            k = self.0[k];
        }
        k
    }
    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.root(a), self.root(b));
        self.0[a.max(b)] = a.min(b);
    }
}

impl Inner {
    fn looks(&self) -> std::sync::MutexGuard<'_, Option<HashMap<PhotoId, Look>>> {
        let mut l = lock(&self.dups.looks);
        if l.is_none() {
            self.save_now(Vec::new());
            *l = Some(shelfcraft_catalog::looks().unwrap_or_default().into_iter().map(|x| (x.photo, x)).collect());
        }
        l
    }

    fn dup_state(&self, f: impl FnOnce(&mut DupState)) {
        f(&mut lock(&self.dups.state));
        (self.wake)();
    }

    /// Empreinte visuelle d'une photo, d'après sa vignette.
    fn look_at(&self, p: &Photo) -> Look {
        let look = self.thumb(p.id).ok().map(|t| see(&shelfcraft_media::upright(t, p.orientation())).unwrap_or_default());
        Look { photo: p.id, print: p.print, turn: p.orientation().get(), full: None, look }
    }

    fn analyse(&self, photos: Vec<PhotoId>, likeness: u8) {
        let stopped = || self.dups.stop.load(Ordering::Relaxed);
        let list: Vec<Photo> = {
            let lib = self.read();
            photos.iter().filter_map(|i| lib.get(*i)).filter(|p| p.ready && !p.missing && p.print != 0).cloned().collect()
        };
        // Le contenu entier ne se lit que si une autre photo a la même taille.
        let mut sizes: HashMap<u64, usize> = HashMap::new();
        list.iter().for_each(|p| *sizes.entry(p.size).or_default() += 1);
        let todo: Vec<(&Photo, bool, bool)> = {
            let known = self.looks();
            let lib = self.read();
            list.iter()
                .filter_map(|p| {
                    let k = known.as_ref().and_then(|k| k.get(&p.id)).filter(|k| (k.print, k.turn) == (p.print, p.orientation().get()));
                    let full = sizes[&p.size] > 1 && !lib.is_offline(p) && k.is_none_or(|k| k.full.is_none());
                    let look = k.is_none_or(|k| k.look.is_none());
                    (full || look).then_some((p, full, look))
                })
                .collect()
        };
        self.dup_state(|s| (s.total, s.done) = (list.len(), list.len() - todo.len()));
        let next = AtomicUsize::new(0);
        // Quatre fils au plus : l'indexation et l'écran passent avant.
        std::thread::scope(|s| {
            for _ in 0..4.min(todo.len()) {
                s.spawn(|| {
                    let mut fresh = Vec::new();
                    while let Some((p, full, look)) = todo.get(next.fetch_add(1, Ordering::Relaxed)).copied().filter(|_| !stopped()) {
                        let mut l = self.looks().as_ref().and_then(|k| k.get(&p.id)).filter(|k| (k.print, k.turn) == (p.print, p.orientation().get())).cloned().unwrap_or_default();
                        if look {
                            l = Look { full: l.full, ..std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.look_at(p))).unwrap_or(Look { photo: p.id, print: p.print, turn: p.orientation().get(), full: None, look: Some(Vec::new()) }) };
                        }
                        if full {
                            let path = self.read().path(p);
                            l.full = path.and_then(|p| digest(&p, &self.dups.stop));
                        }
                        if let Some(k) = self.looks().as_mut() {
                            k.insert(p.id, l.clone());
                        }
                        fresh.push(l);
                        if fresh.len() >= 50 {
                            self.save(vec![Write::Looks(std::mem::take(&mut fresh))]);
                        }
                        self.dup_state(|s| s.done += 1);
                    }
                    self.save(vec![Write::Looks(fresh)]);
                });
            }
        });
        if stopped() {
            return self.dup_state(|s| s.phase = Some(Phase::Stopped));
        }
        self.group(&photos, likeness);
        self.dup_state(|s| s.phase = Some(Phase::Done));
    }

    /// Réunit les photos semblables d'après ce que l'on sait déjà.
    fn group(&self, photos: &[PhotoId], likeness: u8) {
        struct Seen {
            photo: Photo,
            full: Option<[u8; 32]>,
            look: Option<Vec<u8>>,
            online: bool,
            path: String,
        }
        let list: Vec<Seen> = {
            let known = self.looks();
            let lib = self.read();
            photos
                .iter()
                .filter_map(|i| {
                    let p = lib.get(*i).filter(|p| lib.is_active(p.folder) && !p.missing)?;
                    let k = known.as_ref()?.get(i).filter(|k| (k.print, k.turn) == (p.print, p.orientation().get()))?;
                    let path = lib.folders.get(&p.folder).map(|f| f.path.clone()).unwrap_or_default();
                    Some(Seen { full: k.full, look: k.look.clone().filter(|l| l.len() == SIZE), online: !lib.is_offline(p), photo: p.clone(), path })
                })
                .collect()
        };
        let blind = list.iter().filter(|s| s.look.is_none()).count();
        let pair = |a: &Photo, b: &Photo| a.folder == b.folder && a.kind.is_raw() != b.kind.is_raw() && a.stem().eq_ignore_ascii_case(b.stem());

        let mut sets = Sets((0..list.len()).collect());
        let mut by: HashMap<[u8; 32], usize> = HashMap::new();
        // Sur un disque débranché, la taille et l'empreinte rapide suffisent pour le signaler ; rien
        // n'y sera jeté.
        let mut quick: HashMap<(u64, u64), usize> = HashMap::new();
        for (k, s) in list.iter().enumerate() {
            if let Some(f) = s.full {
                let first = *by.entry(f).or_insert(k);
                sets.join(first, k);
            }
            let first = *quick.entry((s.photo.size, s.photo.print)).or_insert(k);
            if s.full.is_none() || list[first].full.is_none() {
                sets.join(first, k);
            }
        }
        let same: Vec<usize> = (0..list.len()).map(|k| sets.root(k)).collect();

        let (shape, color) = limits(likeness);
        let found: Mutex<Vec<(u32, usize, usize)>> = Mutex::default();
        let next = AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()).saturating_sub(2).clamp(1, 8) {
                s.spawn(|| {
                    while let Some(a) = Some(next.fetch_add(1, Ordering::Relaxed)).filter(|a| *a < list.len() && !self.dups.stop.load(Ordering::Relaxed)) {
                        let Some(x) = &list[a].look else { continue };
                        for (b, s) in list.iter().enumerate().skip(a + 1) {
                            let Some(y) = &s.look else { continue };
                            let (g, c) = gap(x, y);
                            if g > shape || c > color {
                                continue;
                            }
                            let (p, q) = (&list[a].photo, &s.photo);
                            // Deux instants de prise de vue : une rafale, pas un double.
                            let apart = p.shot.taken.zip(q.shot.taken).is_some_and(|(t, u)| t != u);
                            if !apart && !pair(p, q) {
                                lock(&found).push((g * 100 + (c * 10.0) as u32, a, b));
                            }
                        }
                    }
                });
            }
        });
        // Les plus proches d'abord. Une image sans date rejoint celle qui lui ressemble le plus, et ne
        // réunit pas deux photos d'une rafale.
        let mut found = found.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner);
        found.sort_unstable();
        let mut when: Vec<Option<i64>> = list.iter().map(|s| s.photo.shot.taken).collect();
        for k in 0..list.len() {
            let r = sets.root(k);
            when[r] = when[r].or(when[k]);
        }
        for (_, a, b) in found {
            let (a, b) = (sets.root(a), sets.root(b));
            if when[a].zip(when[b]).is_none_or(|(t, u)| t == u) {
                sets.join(a, b);
                let r = sets.root(a);
                when[r] = when[a].or(when[b]);
            }
        }

        // Accessible, non rejetée, RAW, la plus grande, notée, puis pas une copie, la plus lourde et le
        // chemin le plus court : « Photos/a.jpg » avant « Sauvegarde/copie de a.jpg ».
        let score = |s: &Seen| {
            let (p, m) = (&s.photo, &s.photo.marks);
            let marked = m.rating > 0 || m.flag == Flag::Pick || m.label.is_some() || !m.keywords.is_empty();
            let words = keywords::fold(&format!("{}/{}", s.path.rsplit('/').next().unwrap_or_default(), p.name));
            let copy = ["copie", "copy", "sauvegarde", "backup", "export", "doublon", "duplicate"].iter().any(|w| words.contains(w));
            (s.online, m.flag != Flag::Reject, p.kind.is_raw(), p.shot.width as u64 * p.shot.height as u64, marked, m.rating, (!copy, p.size), std::cmp::Reverse(s.path.len() + p.name.len()), std::cmp::Reverse(p.id))
        };
        let gather = |roots: Vec<usize>| {
            let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
            roots.into_iter().enumerate().for_each(|(k, r)| groups.entry(r).or_default().push(k));
            groups.into_values().filter(|g| g.len() > 1)
        };
        let group = |mut g: Vec<usize>, exact: bool| {
            g.sort_by_key(|k| std::cmp::Reverse(score(&list[*k])));
            let (mates, others): (Vec<usize>, Vec<usize>) = g[1..].iter().partition(|k| pair(&list[g[0]].photo, &list[**k].photo));
            if others.is_empty() {
                return None;
            }
            let id = |k: &usize| list[*k].photo.id;
            Some(DupGroup { exact, extra: others.iter().map(|k| list[*k].photo.size).sum(), photos: std::iter::once(&g[0]).chain(&others).map(id).collect(), pair: mates.iter().map(id).collect() })
        };
        // Des copies identiques ont leur groupe, même si un export leur ressemble aussi.
        let near: Vec<usize> = (0..list.len()).map(|k| sets.root(k)).collect();
        let mut out: Vec<DupGroup> = gather(same.clone()).filter_map(|g| group(g, true)).collect();
        out.extend(gather(near).filter(|g| g.iter().any(|k| same[*k] != same[g[0]])).filter_map(|g| group(g, false)));
        out.sort_by_key(|g| (!g.exact, std::cmp::Reverse(g.extra), g.photos[0]));
        *lock(&self.dups.groups) = Arc::new(out);
        self.dups.rev.fetch_add(1, Ordering::Relaxed);
        self.dup_state(|s| s.blind = blind);
    }

    // --- Corbeille ---------------------------------------------------------------------------------

    /// La photo gardée est bien là, lisible, et n'est pas le même fichier que celle à jeter.
    fn safe_to_trash(&self, exact: bool, keep: &Path, gone: &Path) -> Result<(), String> {
        let same = |a: &Path, b: &Path| -> std::io::Result<bool> {
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                let (a, b) = (std::fs::metadata(a)?, std::fs::metadata(b)?);
                Ok((a.dev(), a.ino()) == (b.dev(), b.ino()))
            }
            #[cfg(not(unix))]
            Ok(a.canonicalize()? == b.canonicalize()?)
        };
        match same(keep, gone) {
            Err(_) => return Err(tr("La photo à garder, ou son double, est introuvable.").into()),
            Ok(true) => return Err(tr("C'est le même fichier que la photo gardée.").into()),
            Ok(false) => {}
        }
        if exact {
            let never = AtomicBool::new(false);
            let (a, b) = (digest(keep, &never), digest(gone, &never));
            return if a.is_some() && a == b { Ok(()) } else { Err(tr("Les deux fichiers ne sont plus identiques.").into()) };
        }
        let kind = Kind::from_name(&keep.to_string_lossy()).ok_or(tr("Image illisible : fichier abîmé ou variante inconnue."))?;
        shelfcraft_media::load(keep, kind, &shelfcraft_media::probe(keep, kind)?, 256, &*self.sys).map(drop)
    }

    /// La photo quitte la bibliothèque visible, avec ses notes et ses collections.
    fn hide(&self, id: PhotoId, op: i64) {
        let mut w = Vec::new();
        let mut lib = self.write();
        let Some(name) = lib.get(id).map(|p| format!("{id}-{}", p.name)) else { return };
        let (folder, new) = lib.folder(BIN, &op.to_string());
        if new && let Some(f) = lib.folders.get(&folder) {
            w.push(Write::Folder(f.clone()));
        }
        lib.relocate(id, folder, &name);
        if let Some(p) = lib.get_mut(id) {
            // Son XMP est jeté avec elle : plus rien à écrire.
            p.unsaved = false;
        }
        drop(lib);
        lock(&self.dirty).remove(&id);
        self.save(w);
        self.save_photos(&[id]);
    }

    fn show_again(&self, id: PhotoId, at: &(String, String)) {
        let (dir, name) = split(&at.1);
        let mut w = Vec::new();
        let mut lib = self.write();
        // Remise à la main entre-temps, et déjà retrouvée par un parcours : une seule des deux reste.
        let twin = lib.folder_id(&at.0, dir).and_then(|d| lib.in_folder(d)).and_then(|m| m.get(name)).copied().filter(|t| *t != id);
        if let Some(t) = twin {
            lib.remove(t);
            w.push(Write::Forget(vec![t]));
        }
        let folder = self.folder_row(&mut lib, &(at.0.clone(), dir.into()), &mut w);
        lib.relocate(id, folder, name);
        drop(lib);
        self.save(w);
        self.save_photos(&[id]);
    }

    pub(crate) fn recover_trash(&self, mut op: Operation, mut files: Vec<OpFile>) {
        let paths: Vec<Option<PathBuf>> = {
            let lib = self.read();
            files.iter().map(|f| lib.resolve(&f.from.0, &f.from.1)).collect()
        };
        if paths.iter().any(Option::is_none) {
            return;
        }
        for (f, path) in files.iter_mut().zip(paths.iter().flatten()) {
            // Partie sans que le journal ait pu noter où : elle est dans la Corbeille.
            f.done = f.done || !there(path);
            if let Some(id) = f.photo.filter(|_| f.done) {
                self.hide(id, op.id);
            }
        }
        op.done = files.iter().filter(|f| f.done && f.photo.is_some()).count();
        op.state = OpState::Stopped;
        self.save(vec![Write::OpFiles(files), Write::Operation(Box::new(op.clone()))]);
        self.recovered(op);
    }
}

/// Empreinte BLAKE3 d'un fichier entier.
fn digest(path: &Path, stop: &AtomicBool) -> Option<[u8; 32]> {
    use std::io::Read;
    let mut f = std::fs::File::open(path).ok()?;
    let mut h = blake3::Hasher::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        match f.read(&mut buf).ok()? {
            0 => return Some(*h.finalize().as_bytes()),
            _ if stop.load(Ordering::Relaxed) => return None,
            n => h.update(&buf[..n]),
        };
    }
}

/// Notes de la photo gardée, enrichies de celles de ses doubles.
fn gather(keep: &Marks, others: &[Marks]) -> Marks {
    let all = || std::iter::once(keep).chain(others);
    let pick = all().any(|m| m.flag == Flag::Pick);
    Marks {
        rating: all().map(|m| m.rating).max().unwrap_or(0),
        flag: if keep.flag == Flag::None && pick { Flag::Pick } else { keep.flag },
        label: keep.label.or_else(|| others.iter().find_map(|m| m.label)),
        orientation: keep.orientation,
        keywords: keywords::tidy(all().flat_map(|m| m.keywords.iter().cloned())),
    }
}

impl Run<'_> {
    fn trash(&mut self, job: &TrashJob) -> Result<(), Bad> {
        self.swear(&[])?;
        for g in &job.groups {
            if self.i.sort_stop.load(Ordering::Relaxed) {
                return Err(Bad::Cancelled);
            }
            self.trash_group(g, job.merge)?;
        }
        Ok(())
    }

    fn refuse(&self, id: PhotoId, why: String) {
        let name = self.i.read().get(id).map_or_else(|| id.to_string(), |p| p.name.clone());
        self.i.sort_state(|s| s.errors.push((name, why)));
    }

    fn trash_group(&mut self, g: &TrashGroup, merge: bool) -> Result<(), Bad> {
        let i = self.i;
        // Une photo ne peut pas être à la fois gardée et jetée.
        let remove: Vec<PhotoId> = g.remove.iter().copied().filter(|r| *r != g.keep).collect();
        let keep = match i.source(g.keep) {
            Ok((p, path)) if !p.missing => (p, path),
            Ok(_) | Err(_) => {
                remove.iter().for_each(|r| self.refuse(*r, tr("La photo à garder est introuvable, ou son disque débranché : rien n'est jeté.").into()));
                return Ok(());
            }
        };
        let mut gone: Vec<PhotoId> = Vec::new();
        for id in remove {
            let (p, path) = match i.source(id) {
                Ok(x) => x,
                Err(e) => {
                    self.refuse(id, e);
                    continue;
                }
            };
            if let Err(e) = i.safe_to_trash(g.exact, &keep.1, &path) {
                self.refuse(id, e);
                continue;
            }
            let _one = lock(&i.scanning);
            let _w = lock(&i.writing);
            let (volume, rel, names) = {
                let lib = i.read();
                let Some(f) = lib.folders.get(&p.folder) else { continue };
                // Le XMP au nom commun part avec elle, sauf s'il sert à une autre photo du même nom.
                let shared = lib.in_folder(p.folder).into_iter().flat_map(|m| m.values()).filter_map(|o| lib.get(*o)).any(|o| o.id != id && !o.missing && o.stem().eq_ignore_ascii_case(p.stem()));
                let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
                let stem = if shared { p.name.as_str() } else { p.stem() };
                (f.volume.clone(), f.path.clone(), std::iter::once((Some(id), p.name.clone())).chain(sidecars(&dir, stem, &[(None, p.name.clone())]).into_iter().map(|n| (None, n))).collect::<Vec<_>>())
            };
            self.group += 1;
            let mut rows: Vec<OpFile> = names
                .into_iter()
                .map(|(photo, name)| {
                    self.n += 1;
                    let from = if rel.is_empty() { name } else { format!("{rel}/{name}") };
                    OpFile { op: self.op.id, n: self.n, group: self.group, photo, copy: false, from: (volume.clone(), from), to: (BIN.into(), String::new()), size: 0, done: false }
                })
                .collect();
            self.swear(&rows)?;
            let mut stuck = None;
            for r in rows.iter_mut() {
                i.tick()?;
                match i.at(&r.from).and_then(|p| i.sys.trash_to(&p).map_err(Bad::Skip)) {
                    Ok(to) => {
                        r.to.1 = to.map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
                        r.done = true;
                    }
                    Err(Bad::Skip(e)) => {
                        stuck = Some(tf!("N'a pas pu aller à la Corbeille : {e}", e = e));
                        break;
                    }
                    Err(e) => return Err(e),
                }
                i.tick()?;
            }
            if rows[0].done {
                gone.push(id);
                self.op.done += 1;
                i.hide(id, self.op.id);
            }
            self.save(&rows);
            let done = self.op.done;
            i.sort_state(|s| s.done = done);
            if let Some(e) = stuck {
                self.refuse(id, e);
            }
        }
        if merge && !gone.is_empty() {
            self.gather(g.keep, &gone);
        }
        Ok(())
    }

    fn gather(&mut self, keep: PhotoId, gone: &[PhotoId]) {
        let i = self.i;
        let mut w = Vec::new();
        let mut lib = i.write();
        let Some(old) = lib.get(keep).map(|p| p.marks.clone()) else { return };
        let others: Vec<Marks> = gone.iter().filter_map(|g| lib.get(*g)).map(|p| p.marks.clone()).collect();
        for (c, m) in lib.members.iter_mut() {
            if gone.iter().any(|g| m.contains(g)) && m.insert(keep) {
                w.push(Write::Members(*c, vec![keep], Vec::new()));
                self.op.extra.members.push((*c, vec![keep]));
            }
        }
        lib.rev += 1;
        drop(lib);
        i.save(w);
        let new = gather(&old, &others);
        if new != old {
            self.op.extra.marks.push((keep, old.clone(), new.clone()));
            self.save(&[]);
            i.put_marks(&[(keep, old, new)]);
        }
    }

    /// Reprend les photos dans la Corbeille.
    pub fn untrash(&mut self, files: &[OpFile]) -> Result<(), Bad> {
        let i = self.i;
        for f in files.iter().filter(|f| f.done) {
            i.tick()?;
            let (_, name) = split(&f.from.1);
            let fail = |e: String| i.sort_state(|s| s.errors.push((name.to_string(), e)));
            let _one = lock(&i.scanning);
            let _w = lock(&i.writing);
            let to = i.at(&f.from)?;
            let from = PathBuf::from(&f.to.1);
            let back = there(&to) && !there(&from);
            if !back {
                if f.to.1.is_empty() || !there(&from) {
                    fail(tr("N'est plus dans la Corbeille, ou macOS n'y donne pas accès. Ouvre la Corbeille dans le Finder, clic droit sur la photo, « Remettre ».").into());
                    continue;
                }
                if there(&to) {
                    fail(tr("Un autre fichier a pris sa place.").into());
                    continue;
                }
                if let Some(d) = to.parent() {
                    let _ = std::fs::create_dir_all(d);
                }
                if let Err(e) = i.sys.rename_new(&from, &to) {
                    fail(tf!("macOS ne laisse pas reprendre ce fichier ({e}). Ouvre la Corbeille dans le Finder, clic droit sur la photo, « Remettre ».", e = e));
                    continue;
                }
            }
            if let Some(id) = f.photo {
                i.show_again(id, &f.from);
                self.op.done += 1;
                let done = self.op.done;
                i.sort_state(|s| s.done = done);
            }
        }
        Ok(())
    }
}

impl Engine {
    /// Cherche les doublons parmi ces photos, à côté. Ce qui est déjà analysé ne l'est pas deux fois.
    pub fn find_duplicates(&self, photos: Vec<PhotoId>, likeness: u8) {
        self.stop_duplicates();
        if let Some(t) = lock(&self.inner.dups.thread).take() {
            let _ = t.join();
        }
        self.inner.dups.stop.store(false, Ordering::Relaxed);
        let act = crate::agents::now();
        *lock(&self.inner.dups.state) = DupState { phase: Some(Phase::Running), total: photos.len(), act, ..Default::default() };
        let i = self.inner.clone();
        let t = std::thread::Builder::new().name("doublons".into()).spawn(move || {
            i.act_state(act, ActState::Running);
            i.analyse(photos, likeness);
            let p = lock(&i.dups.state).phase;
            i.act_over(act, p.unwrap_or(Phase::Stopped), None);
        });
        *lock(&self.inner.dups.thread) = t.ok();
    }
    pub fn stop_duplicates(&self) {
        self.inner.dups.stop.store(true, Ordering::Relaxed);
    }
    pub fn duplicates_state(&self) -> DupState {
        *lock(&self.inner.dups.state)
    }
    /// Groupes trouvés, et leur numéro de version.
    pub fn duplicates(&self) -> (Arc<Vec<DupGroup>>, u64) {
        (lock(&self.inner.dups.groups).clone(), self.inner.dups.rev.load(Ordering::Relaxed))
    }

    /// Vérifie une demande : chaque groupe garde une photo, et aucune n'est gardée ici et jetée là.
    fn check_trash(&self, job: &TrashJob) -> Result<(), String> {
        if job.count() == 0 {
            return Err(tr("Il n'y a rien à mettre à la Corbeille.").into());
        }
        let mut gone = HashSet::new();
        let lib = self.inner.read();
        for g in &job.groups {
            for r in &g.remove {
                if lib.get(*r).is_none() || *r == g.keep || !gone.insert(*r) {
                    return Err(tr("Demande incohérente : une photo est gardée et jetée à la fois, ou jetée deux fois.").into());
                }
            }
        }
        if job.groups.iter().any(|g| !g.remove.is_empty() && (gone.contains(&g.keep) || lib.get(g.keep).is_none())) {
            return Err(tr("Demande incohérente : une photo est gardée et jetée à la fois, ou jetée deux fois.").into());
        }
        Ok(())
    }

    pub fn ask_trash(&self, job: TrashJob) -> Result<(), String> {
        self.check_trash(&job)?;
        let state = SortState { name: tr("Doublons à la Corbeille").into(), kind: OpKind::Trash, phase: Phase::Waiting, agent: true, total: job.count(), ..Default::default() };
        self.ask_op(crate::Request::Trash(Box::new(job)), state)
    }

    /// Met des doublons à la Corbeille, en arrière-plan. Renvoie le numéro de l'opération.
    pub fn trash_duplicates(&self, job: TrashJob, agent: bool) -> Result<i64, String> {
        self.check_trash(&job)?;
        let extra = Extra { kind: OpKind::Trash, ..Default::default() };
        let op = Operation { id: self.next_operation(), at: date::now(), name: tr("Doublons à la Corbeille").into(), agent, photos: job.count(), extra, ..Default::default() };
        self.begin(op, move |i, op| {
            if i.options().xmp == XmpMode::Auto {
                i.write_sidecars(true);
            }
            let (id, label) = (op.id, format!("{} ({})", op.name, tn!(op.photos, "{n} photo", "{n} photos")));
            let mut run = Run::new(i, op, Clash::Number);
            let r = run.trash(&job);
            let (cut, any) = (matches!(r, Err(Bad::Cut)), run.op.done > 0);
            run.finish(r);
            if any && !cut {
                i.record(label, agent, Action::Operation(id));
            }
        })
    }

    /// Marque des doublons comme rejetés, sans toucher aux fichiers. Une étape annulable avec ⌘Z.
    pub fn reject_duplicates(&self, job: &TrashJob, agent: bool) -> usize {
        let mut list = Vec::new();
        {
            let lib = self.inner.read();
            for g in &job.groups {
                let of = |id: &PhotoId| lib.get(*id).map(|p| p.marks.clone());
                let others: Vec<(PhotoId, Marks)> = g.remove.iter().filter(|r| **r != g.keep).filter_map(|r| Some((*r, of(r)?))).collect();
                if let Some(old) = of(&g.keep).filter(|_| job.merge && !others.is_empty()) {
                    let new = gather(&old, &others.iter().map(|o| o.1.clone()).collect::<Vec<_>>());
                    list.push((g.keep, old, new));
                }
                list.extend(others.into_iter().map(|(id, m)| (id, m.clone(), Marks { flag: Flag::Reject, ..m })));
            }
        }
        list.retain(|(_, a, b)| a != b);
        let n = list.iter().filter(|l| l.2.flag == Flag::Reject).count();
        if !list.is_empty() {
            self.inner.put_marks(&list);
            self.inner.record(tn!(n, "Rejeter {n} doublon", "Rejeter {n} doublons"), agent, Action::Marks(list));
            (self.inner.wake)();
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wave(w: u32, h: u32, phase: f32) -> Pixels {
        let at = |x: u32, y: u32| (x as f32 / w as f32, y as f32 / h as f32);
        let rgba = (0..w * h).flat_map(|k| {
            let (x, y) = at(k % w, k / w);
            let v = |f: f32| ((((x * f + phase).sin() * (y * f * 0.7 + phase * 2.0).cos() + 1.0) * 100.0) + 20.0) as u8;
            [v(9.0), v(14.0), v(5.0), 255]
        });
        Pixels { w, h, rgba: rgba.collect() }
    }

    #[test]
    fn meme_image_a_une_autre_taille() {
        let a = see(&wave(900, 600, 0.3)).unwrap();
        assert_eq!(a.len(), SIZE);
        let j = shelfcraft_media::encode_thumb(&wave(300, 200, 0.3), 40).unwrap();
        let b = see(&shelfcraft_media::decode_jpeg(&j, false).unwrap()).unwrap();
        let (s, c) = gap(&a, &b);
        println!("même image : {s} {c}");
        assert!(s <= limits(2).0 && c <= limits(2).1, "{s} {c}");
        let (s, _) = gap(&a, &see(&wave(900, 600, 1.7)).unwrap());
        assert!(s > limits(10).0, "{s}");
        // Un aplat ne ressemble à rien : sinon toutes les photos noires seraient des doubles.
        assert!(see(&Pixels { w: 50, h: 50, rgba: [9, 9, 9, 255].repeat(2500) }).is_none());
    }

    /// Mesure : `cargo test --release -p shelfcraft-engine --lib cent_mille -- --ignored --nocapture`.
    #[test]
    #[ignore = "mesure, à lancer en version optimisée"]
    fn cent_mille_comparaisons() {
        let mut x = 1u64;
        let mut byte = || {
            x = x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (x >> 56) as u8
        };
        let list: Vec<Vec<u8>> = (0..100_000).map(|_| (0..SIZE).map(|_| byte()).collect()).collect();
        let t = std::time::Instant::now();
        let hits: usize = list.iter().take(2000).map(|a| list.iter().filter(|b| gap(a, b).0 <= limits(4).0).count()).sum();
        let one = t.elapsed().as_secs_f64() / 2000.0;
        println!("100 000 photos : {:.1} s sur 8 fils ({hits} proches)", one * 100_000.0 / 2.0 / 8.0);
    }

    #[test]
    fn notes_reunies() {
        let m = |rating, flag, label, k: &[&str]| Marks { rating, flag, label, keywords: k.iter().map(|s| s.to_string()).collect(), ..Default::default() };
        let all = gather(&m(2, Flag::None, None, &["a"]), &[m(4, Flag::Pick, Some(Label::Red), &["b"]), m(0, Flag::Reject, None, &["a", "c"])]);
        assert_eq!(all, m(4, Flag::Pick, Some(Label::Red), &["a", "b", "c"]));
        assert_eq!(gather(&m(0, Flag::Reject, None, &[]), &[m(0, Flag::Pick, None, &[])]).flag, Flag::Reject, "la photo gardée garde son drapeau");
    }
}
