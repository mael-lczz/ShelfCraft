//! Collections et piles : tout est dans le catalogue, aucune photo ne bouge.

use crate::{Action, Engine, Library, lock};
use shelfcraft_catalog::Write;
use shelfcraft_core::collection::{Entry, File, FolderRef, PhotoRef};
use shelfcraft_core::*;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

/// Une collection et ses photos, pour l'historique.
pub type Kept = (Collection, Vec<PhotoId>);

/// Demande d'un agent qui attend l'accord de l'utilisateur.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    DropCollection(CollectionId),
    /// Appliquer un rangement déjà simulé.
    Sort(Arc<crate::Sim>),
    UndoOperation(i64),
    /// Créer des images encadrées.
    Frames(Box<crate::FrameJob>),
    /// Écrire dans des photos.
    Rewrite(Arc<crate::RewritePlan>),
    /// Mettre des doublons à la Corbeille.
    Trash(Box<crate::TrashJob>),
}

/// Groupe d'une photo à l'écran : ses photos dans l'ordre, et s'il est ouvert.
#[derive(Clone, Debug)]
pub struct Group {
    pub photos: Arc<[PhotoId]>,
    pub open: bool,
}

pub type Pairs = HashMap<PhotoId, Arc<[PhotoId]>>;

impl Library {
    // --- Collections ---

    /// La collection, la rapide comprise.
    pub fn collection(&self, id: CollectionId) -> Option<Collection> {
        if id == QUICK { Some(Collection::quick()) } else { self.collections.get(&id).cloned() }
    }
    /// Collections contenues, triées par nom : ensembles d'abord.
    pub fn children(&self, parent: Option<CollectionId>) -> Vec<&Collection> {
        let mut v: Vec<&Collection> = self.collections.values().filter(|c| c.parent == parent).collect();
        v.sort_by(|a, b| (a.content != Content::Set).cmp(&(b.content != Content::Set)).then_with(|| filter::natural(&keywords::fold(&a.name), &keywords::fold(&b.name))));
        v
    }
    /// Une collection et tout ce qu'elle contient.
    pub fn below(&self, id: CollectionId) -> Vec<CollectionId> {
        let mut out = vec![id];
        let mut k = 0;
        while let Some(at) = out.get(k).copied() {
            out.extend(self.collections.values().filter(|c| c.parent == Some(at)).map(|c| c.id).filter(|c| !out.contains(c)).collect::<Vec<_>>());
            k += 1;
        }
        out
    }
    /// Albums où se trouve cette photo.
    pub fn albums_of(&self, id: PhotoId) -> Vec<String> {
        let mut v: Vec<String> = self.members.iter().filter(|(_, m)| m.contains(&id)).filter_map(|(c, _)| self.collection(*c)).map(|c| c.name).collect();
        v.sort_by(|a, b| filter::natural(a, b));
        v
    }

    /// Photos d'une collection.
    pub fn in_collection<'a>(&'a self, id: CollectionId) -> Box<dyn Fn(&Photo) -> bool + 'a> {
        let list: Vec<Box<dyn Fn(&Photo) -> bool + 'a>> = self
            .below(id)
            .into_iter()
            .filter_map(|c| -> Option<Box<dyn Fn(&Photo) -> bool + 'a>> {
                if let Some(Content::Smart(s)) = self.collections.get(&c).map(|c| &c.content) {
                    // Les noms de collections n'y comptent pas : l'une pourrait dépendre de l'autre.
                    let ok = s.filter.matcher_with(self.elsewhere(&s.filter, false));
                    let folders = s.folder.map(|f| self.folder_tree(f));
                    return Some(Box::new(move |p| folders.as_ref().is_none_or(|f| f.contains(&p.folder)) && ok(p)));
                }
                let m = self.members.get(&c)?;
                Some(Box::new(move |p| m.contains(&p.id)))
            })
            .collect();
        Box::new(move |p| list.iter().any(|f| f(p)))
    }

    /// Dossiers et collections dont le nom contient les mots cherchés.
    pub(crate) fn elsewhere(&self, f: &Filter, collections: bool) -> filter::Elsewhere {
        let words = f.query_words();
        let mut out = filter::Elsewhere::default();
        if words.is_empty() {
            return out;
        }
        out.folders = self.folders.values().map(|f| (f.id, filter::found(&words, &keywords::fold(&f.path)))).filter(|x| x.1 != 0).collect();
        if collections {
            for c in self.collections.values().cloned().chain([Collection::quick()]) {
                let m = filter::found(&words, &keywords::fold(&c.name));
                if m == 0 {
                    continue;
                }
                let ok = self.in_collection(c.id);
                self.visible().filter(|p| ok(p)).for_each(|p| *out.photos.entry(p.id).or_default() |= m);
            }
        }
        out
    }

    // --- Piles ---

    /// RAW et JPEG de même nom, dans le même dossier. Recalculé quand un fichier arrive, part ou bouge.
    pub fn pairs(&self) -> Arc<Pairs> {
        let mut kept = lock(&self.pairs);
        if kept.0 != self.shape {
            let mut out = Pairs::new();
            for list in self.places.values() {
                let mut by: HashMap<&str, Vec<&Photo>> = HashMap::new();
                for (name, id) in list {
                    let Some(p) = self.get(*id) else { continue };
                    if p.kind.is_raw() || matches!(p.kind, Kind::Jpeg | Kind::Heic) {
                        by.entry(name.rsplit_once('.').map_or(name, |n| n.0)).or_default().push(p);
                    }
                }
                for mut g in by.into_values().filter(|g| g.len() > 1 && g.iter().any(|p| p.kind.is_raw()) && g.iter().any(|p| !p.kind.is_raw())) {
                    g.sort_by_key(|p| (!p.kind.is_raw(), p.id));
                    let ids: Arc<[PhotoId]> = g.iter().map(|p| p.id).collect();
                    out.extend(ids.iter().map(|i| (*i, ids.clone())));
                }
            }
            *kept = (self.shape, Arc::new(out));
        }
        kept.1.clone()
    }

    /// Pile d'une photo ; `pairs` : les paires RAW + JPEG en forment une.
    pub fn group(&self, id: PhotoId, pairs: Option<&Pairs>) -> Option<Group> {
        if let Some(s) = self.stacked.get(&id).and_then(|s| self.stacks.get(s)) {
            return Some(Group { photos: s.photos.clone(), open: s.open });
        }
        let g = pairs?.get(&id)?;
        // Une photo déjà dans une pile faite à la main ne forme plus de paire.
        (!g.iter().any(|i| self.stacked.contains_key(i))).then(|| Group { photos: g.clone(), open: self.open_pairs.contains(&g[0]) })
    }

    /// Comme `view`, avec les piles : fermée, une pile ne montre que sa première photo ; ouverte, ses
    /// photos se suivent.
    pub fn view_stacked(&self, scope: &Scope, filter: &Filter, sort: Sort, pairs: bool) -> Vec<PhotoId> {
        let v = self.view(scope, filter, sort);
        let pairs = pairs.then(|| self.pairs());
        if self.stacks.is_empty() && pairs.as_ref().is_none_or(|p| p.is_empty()) {
            return v;
        }
        let of = |id: PhotoId| self.group(id, pairs.as_deref());
        // Photos visibles de chaque pile, dans l'ordre de la pile.
        let mut seen: HashMap<PhotoId, Vec<(usize, PhotoId)>> = HashMap::new();
        for id in &v {
            if let Some(g) = of(*id) {
                let k = g.photos.iter().position(|p| p == id).unwrap_or(0);
                seen.entry(g.photos[0]).or_default().push((k, *id));
            }
        }
        seen.values_mut().for_each(|l| l.sort_unstable());
        let mut out = Vec::with_capacity(v.len());
        for id in v {
            let Some(g) = of(id) else {
                out.push(id);
                continue;
            };
            let Some(list) = seen.get(&g.photos[0]).filter(|l| l[0].1 == id) else { continue };
            out.extend(list.iter().take(if g.open { list.len() } else { 1 }).map(|x| x.1));
        }
        out
    }

    fn set_stack(&mut self, id: StackId, s: Option<Stack>) {
        self.rev += 1;
        if let Some(old) = self.stacks.remove(&id) {
            old.photos.iter().for_each(|p| {
                self.stacked.remove(p);
            });
        }
        if let Some(s) = s {
            self.stacked.extend(s.photos.iter().map(|p| (*p, id)));
            self.stacks.insert(id, s);
        }
    }
}

fn gone(id: StackId) -> Stack {
    Stack { id, open: false, photos: Vec::new().into() }
}

impl Engine {
    // --- Collections -----------------------------------------------------------------------------

    fn check_parent(lib: &Library, id: Option<CollectionId>, parent: Option<CollectionId>) -> Result<(), String> {
        let Some(p) = parent else { return Ok(()) };
        if lib.collections.get(&p).is_none_or(|c| c.content != Content::Set) {
            return Err(tr("Une collection ne se range que dans un ensemble.").into());
        }
        if id.is_some_and(|i| lib.below(i).contains(&p)) {
            return Err(tr("Un ensemble ne peut pas se contenir lui-même.").into());
        }
        Ok(())
    }

    /// Crée une collection ; `photos` ne vaut que pour un album.
    pub fn create_collection(&self, name: &str, parent: Option<CollectionId>, content: Content, photos: &[PhotoId], agent: bool) -> Result<CollectionId, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err(tr("Donne un nom à la collection.").into());
        }
        let mut lib = self.inner.write();
        Self::check_parent(&lib, None, parent)?;
        // Jamais le numéro d'une collection supprimée : l'historique pourrait la rétablir.
        lib.last_collection += 1;
        let c = Collection { id: lib.last_collection, parent, name: name.into(), content };
        let photos = if c.content == Content::Album { photos.iter().copied().filter(|p| lib.get(*p).is_some()).collect() } else { Vec::new() };
        drop(lib);
        let id = c.id;
        self.push(tf!("Créer « {nom} »", nom = name), agent, Action::Collections(vec![(id, None, Some((c, photos)))]));
        Ok(id)
    }

    /// Change le nom, la place ou le contenu d'une collection. Un album reste un album.
    pub fn edit_collection(&self, new: Collection, agent: bool) -> Result<(), String> {
        let lib = self.inner.read();
        let old = lib.collections.get(&new.id).cloned().ok_or(tr("Collection inconnue."))?;
        let new = Collection { name: new.name.trim().into(), ..new };
        if new.name.is_empty() {
            return Err(tr("Donne un nom à la collection.").into());
        }
        if std::mem::discriminant(&old.content) != std::mem::discriminant(&new.content) {
            return Err(tr("Une collection ne change pas de genre.").into());
        }
        Self::check_parent(&lib, Some(new.id), new.parent)?;
        let list: Vec<PhotoId> = lib.members.get(&new.id).into_iter().flatten().copied().collect();
        drop(lib);
        if old != new {
            self.push(tf!("Modifier « {nom} »", nom = new.name), agent, Action::Collections(vec![(new.id, Some((old, list.clone())), Some((new, list)))]));
        }
        Ok(())
    }

    /// Supprime une collection et, pour un ensemble, ce qu'il contient. Les photos restent.
    pub fn delete_collection(&self, id: CollectionId, agent: bool) -> bool {
        let lib = self.inner.read();
        let Some(c) = lib.collections.get(&id) else { return false };
        let label = tf!("Supprimer « {nom} »", nom = c.name);
        let list = lib.below(id).into_iter().filter_map(|i| Some((i, Some((lib.collections.get(&i)?.clone(), lib.members.get(&i).into_iter().flatten().copied().collect())), None))).collect();
        drop(lib);
        self.push(label, agent, Action::Collections(list));
        true
    }

    /// Ajoute (`true`) ou retire des photos d'un album. Renvoie combien ont changé.
    pub fn collect(&self, id: CollectionId, photos: &[PhotoId], add: bool, agent: bool) -> Result<usize, String> {
        let lib = self.inner.read();
        let c = lib.collection(id).ok_or(tr("Collection inconnue."))?;
        if c.content != Content::Album {
            return Err(tr("Seul un album reçoit des photos : le contenu des autres se calcule tout seul.").into());
        }
        let empty = HashSet::new();
        let now = lib.members.get(&id).unwrap_or(&empty);
        let list: BTreeSet<PhotoId> = photos.iter().copied().filter(|p| lib.get(*p).is_some() && now.contains(p) != add).collect();
        drop(lib);
        let n = list.len();
        if n > 0 {
            let l = if add { tn!(n, "Ajouter {n} photo à « {nom} »", "Ajouter {n} photos à « {nom} »", nom = c.name) } else { tn!(n, "Retirer {n} photo de « {nom} »", "Retirer {n} photos de « {nom} »", nom = c.name) };
            self.push(l, agent, Action::Members(id, list.into_iter().collect(), add));
        }
        Ok(n)
    }

    /// Exécute une étape et la garde dans l'historique.
    fn push(&self, label: String, agent: bool, a: Action) {
        self.apply(&a, false);
        lock(&self.inner.history).push(label, agent, a);
    }

    pub(crate) fn put_collections(&self, list: &[(CollectionId, Option<Kept>, Option<Kept>)], back: bool) {
        let mut lib = self.inner.write();
        let mut w = Vec::new();
        for (id, a, b) in list {
            w.push(Write::DropCollection(*id));
            lib.collections.remove(id);
            lib.members.remove(id);
            if let Some((c, photos)) = if back { a } else { b } {
                lib.collections.insert(*id, c.clone());
                w.push(Write::Collection(c.clone()));
                if c.content == Content::Album {
                    lib.members.insert(*id, photos.iter().copied().collect());
                    w.push(Write::Members(*id, photos.clone(), Vec::new()));
                }
            }
        }
        lib.rev += 1;
        drop(lib);
        self.inner.save(w);
    }

    pub(crate) fn put_members(&self, id: CollectionId, photos: &[PhotoId], add: bool) {
        let mut lib = self.inner.write();
        let m = lib.members.entry(id).or_default();
        for p in photos {
            if add {
                m.insert(*p);
            } else {
                m.remove(p);
            }
        }
        lib.rev += 1;
        drop(lib);
        let list = photos.to_vec();
        self.inner.save(vec![if add { Write::Members(id, list, Vec::new()) } else { Write::Members(id, Vec::new(), list) }]);
    }

    /// Des photos oubliées reviennent : leurs albums et leurs piles aussi.
    pub(crate) fn rejoin(&self, ids: &[PhotoId]) {
        let lib = self.inner.read();
        let ids: HashSet<PhotoId> = ids.iter().copied().collect();
        let mut w: Vec<Write> = lib.members.iter().map(|(c, m)| Write::Members(*c, m.intersection(&ids).copied().collect(), Vec::new())).collect();
        w.extend(lib.stacks.values().filter(|s| s.photos.iter().any(|p| ids.contains(p))).cloned().map(Write::Stack));
        drop(lib);
        self.inner.save(w);
    }

    // --- Demandes des agents ---

    pub fn ask_user(&self, r: Request) -> Result<(), String> {
        if !self.inner.confirm.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(tr("Cette action demande l'accord de l'utilisateur : ouvre l'app ShelfCraft.").into());
        }
        let mut list = lock(&self.inner.requests);
        if !list.contains(&r) {
            list.push(r);
        }
        drop(list);
        (self.inner.wake)();
        Ok(())
    }
    /// Demandes à soumettre à l'utilisateur, à prendre une fois.
    pub fn requests(&self) -> Vec<Request> {
        std::mem::take(&mut *lock(&self.inner.requests))
    }

    // --- Échange ---

    /// Toutes les collections, en JSON.
    pub fn export_collections(&self) -> Result<String, String> {
        let lib = self.inner.read();
        fn photo(lib: &Library, id: PhotoId) -> Option<PhotoRef> {
            let p = lib.get(id)?;
            let f = lib.folders.get(&p.folder)?;
            Some(PhotoRef { volume: f.volume.clone(), path: if f.path.is_empty() { p.name.clone() } else { format!("{}/{}", f.path, p.name) }, print: format!("{:016x}", p.print) })
        }
        fn entry(lib: &Library, c: &Collection) -> Entry {
            let mut e = Entry { name: c.name.clone(), ..Default::default() };
            match &c.content {
                Content::Album => {
                    e.photos = lib.members.get(&c.id).into_iter().flatten().filter_map(|p| photo(lib, *p)).collect();
                    e.photos.sort_by(|a, b| (&a.volume, &a.path).cmp(&(&b.volume, &b.path)));
                }
                Content::Set => e.collections = Some(lib.children(Some(c.id)).into_iter().map(|c| entry(lib, c)).collect()),
                Content::Smart(s) => {
                    e.filter = Some(s.filter.clone());
                    e.folder = s.folder.and_then(|f| lib.folders.get(&f)).map(|f| FolderRef { volume: f.volume.clone(), path: f.path.clone() });
                }
            }
            e
        }
        let mut list: Vec<Entry> = lib.children(None).into_iter().map(|c| entry(&lib, c)).collect();
        let quick = entry(&lib, &Collection::quick());
        if !quick.photos.is_empty() {
            list.insert(0, quick);
        }
        serde_json::to_string_pretty(&File { shelfcraft: "collections".into(), version: 1, collections: list }).map_err(|e| e.to_string())
    }

    /// Ajoute les collections d'un fichier, en une étape annulable. Renvoie combien de collections,
    /// et combien de photos n'ont pas été retrouvées.
    pub fn import_collections(&self, json: &str) -> Result<(usize, usize), String> {
        let f: File = serde_json::from_str(json).ok().filter(|f: &File| f.shelfcraft == "collections").ok_or(tr("Ce fichier ne contient pas de collections ShelfCraft."))?;
        if f.version > 1 {
            return Err(tr("Ce fichier vient d'une version plus récente de ShelfCraft.").into());
        }
        let mut lib = self.inner.write();
        let prints: HashMap<u64, PhotoId> = lib.all().iter().filter(|p| p.print != 0).map(|p| (p.print, p.id)).collect();
        let (mut out, mut lost) = (Vec::new(), 0);
        let mut todo: Vec<(Option<CollectionId>, Entry)> = f.collections.into_iter().map(|e| (None, e)).collect();
        while let Some((parent, e)) = todo.pop() {
            lib.last_collection += 1;
            let id = lib.last_collection;
            let content = match (&e.collections, e.filter) {
                (Some(_), _) => Content::Set,
                (None, Some(filter)) => {
                    let folder = e.folder.as_ref().and_then(|f| lib.folder_id(&f.volume, &f.path));
                    if e.folder.is_some() && folder.is_none() {
                        // Sans son dossier, le filtre prendrait toute la bibliothèque.
                        return Err(tf!("« {nom} » vise un dossier absent de la bibliothèque. Ajoute-le d'abord.", nom = e.name));
                    }
                    Content::Smart(Smart { filter, folder })
                }
                _ => Content::Album,
            };
            let mut photos = Vec::new();
            for p in &e.photos {
                let (dir, name) = p.path.rsplit_once('/').unwrap_or(("", &p.path));
                let at = lib.folder_id(&p.volume, dir).and_then(|f| lib.in_folder(f)?.get(name).copied());
                match at.or_else(|| prints.get(&u64::from_str_radix(&p.print, 16).ok()?).copied()) {
                    Some(id) => photos.push(id),
                    None => lost += 1,
                }
            }
            let name = if e.name.trim().is_empty() { tr("Sans nom").into() } else { e.name.trim().to_string() };
            out.push((id, None, Some((Collection { id, parent, name, content }, photos))));
            todo.extend(e.collections.into_iter().flatten().map(|c| (Some(id), c)));
        }
        drop(lib);
        let n = out.len();
        if n > 0 {
            self.push(tn!(n, "Importer {n} collection", "Importer {n} collections"), false, Action::Collections(out));
        }
        Ok((n, lost))
    }

    // --- Piles -----------------------------------------------------------------------------------

    /// Empile des photos, la première en couverture. Les piles et les paires touchées s'y fondent.
    pub fn stack(&self, ids: &[PhotoId], pairs: bool, agent: bool) -> Result<(), String> {
        let mut lib = self.inner.write();
        let p = pairs.then(|| lib.pairs());
        let mut photos: Vec<PhotoId> = Vec::new();
        for id in ids.iter().filter(|i| lib.get(**i).is_some()) {
            let whole = lib.group(*id, p.as_deref()).map_or_else(|| vec![*id], |g| g.photos.to_vec());
            for i in std::iter::once(*id).chain(whole) {
                if !photos.contains(&i) {
                    photos.push(i);
                }
            }
        }
        if photos.len() < 2 {
            return Err(tr("Choisis au moins deux photos à empiler.").into());
        }
        let old: BTreeSet<StackId> = photos.iter().filter_map(|i| lib.stacked.get(i)).copied().collect();
        let mut list: Vec<(StackId, Option<Stack>, Option<Stack>)> = old.iter().map(|s| (*s, lib.stacks.get(s).cloned(), None)).collect();
        lib.last_stack += 1;
        let id = lib.last_stack;
        let n = photos.len();
        list.push((id, None, Some(Stack { id, open: false, photos: photos.into() })));
        drop(lib);
        self.push(tn!(n, "Empiler {n} photo", "Empiler {n} photos"), agent, Action::Stacks(list));
        Ok(())
    }

    /// Défait les piles faites à la main qui contiennent ces photos. Renvoie leur nombre.
    pub fn unstack(&self, ids: &[PhotoId], agent: bool) -> usize {
        let lib = self.inner.read();
        let old: BTreeSet<StackId> = ids.iter().filter_map(|i| lib.stacked.get(i)).copied().collect();
        let list: Vec<_> = old.iter().map(|s| (*s, lib.stacks.get(s).cloned(), None)).collect();
        drop(lib);
        let n = list.len();
        if n > 0 {
            self.push(tn!(n, "Défaire {n} pile", "Défaire {n} piles"), agent, Action::Stacks(list));
        }
        n
    }

    /// Met cette photo sur le dessus. Une paire devient une pile faite à la main.
    pub fn cover(&self, id: PhotoId, pairs: bool, agent: bool) -> Result<(), String> {
        let mut lib = self.inner.write();
        let p = pairs.then(|| lib.pairs());
        let g = lib.group(id, p.as_deref()).ok_or(tr("Cette photo n'est pas dans une pile."))?;
        if g.photos[0] == id {
            return Ok(());
        }
        let photos: Vec<PhotoId> = std::iter::once(id).chain(g.photos.iter().copied().filter(|i| *i != id)).collect();
        let old = lib.stacked.get(&id).and_then(|s| lib.stacks.get(s)).cloned();
        let k = old.as_ref().map_or_else(
            || {
                lib.last_stack += 1;
                lib.last_stack
            },
            |s| s.id,
        );
        drop(lib);
        self.push(tr("Changer la couverture de la pile").into(), agent, Action::Stacks(vec![(k, old, Some(Stack { id: k, open: g.open, photos: photos.into() }))]));
        Ok(())
    }

    /// Ouvre ou ferme les piles de ces photos ; `None` : toutes. N'entre pas dans l'historique.
    pub fn open_stacks(&self, ids: Option<&[PhotoId]>, open: bool, pairs: bool) {
        let mut lib = self.inner.write();
        let p = if pairs { lib.pairs() } else { Default::default() };
        let stacks: BTreeSet<StackId> = match ids {
            Some(l) => l.iter().filter_map(|i| lib.stacked.get(i)).copied().collect(),
            None => lib.stacks.keys().copied().collect(),
        };
        let first: Vec<PhotoId> = match ids {
            Some(l) => l.iter().filter_map(|i| p.get(i)).map(|g| g[0]).collect(),
            None => p.values().map(|g| g[0]).collect(),
        };
        for f in first {
            if open {
                lib.open_pairs.insert(f);
            } else {
                lib.open_pairs.remove(&f);
            }
        }
        let mut w = Vec::new();
        for s in stacks {
            if let Some(s) = lib.stacks.get_mut(&s) {
                s.open = open;
                w.push(Write::Stack(s.clone()));
            }
        }
        lib.rev += 1;
        drop(lib);
        self.inner.save(w);
        (self.inner.wake)();
    }

    pub(crate) fn put_stacks(&self, list: &[(StackId, Option<Stack>, Option<Stack>)], back: bool) {
        let mut lib = self.inner.write();
        let mut w: Vec<Write> = Vec::new();
        // Tout défaire avant de refaire : une photo passe d'une pile à l'autre.
        for (id, ..) in list {
            lib.set_stack(*id, None);
            w.push(Write::Stack(gone(*id)));
        }
        for (id, a, b) in list {
            if let Some(s) = if back { a } else { b } {
                lib.set_stack(*id, Some(s.clone()));
                w.push(Write::Stack(s.clone()));
            }
        }
        drop(lib);
        self.inner.save(w);
    }
}
