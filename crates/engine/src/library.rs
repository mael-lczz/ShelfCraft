//! La bibliothèque en mémoire : photos, dossiers, volumes, et ce qui est visible.

use shelfcraft_core::ids::{IdMap, IdSet};
use shelfcraft_core::*;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub struct Library {
    photos: Vec<Photo>,
    at: IdMap<usize>,
    pub synced: IdMap<Synced>,
    /// Photos de chaque dossier, par nom de fichier.
    pub(crate) places: HashMap<FolderId, BTreeMap<String, PhotoId>>,
    pub folders: HashMap<FolderId, Folder>,
    folder_at: HashMap<(String, String), FolderId>,
    pub sources: Vec<Source>,
    /// Nom de chaque volume connu, et son point de montage s'il est branché.
    pub volumes: BTreeMap<String, (String, Option<PathBuf>)>,
    active: IdSet,
    /// Journal des imports, et l'import de chaque photo.
    pub imports: BTreeMap<i64, Import>,
    pub imported: HashMap<PhotoId, i64>,
    /// Empreintes des photos importées un jour, même retirées depuis.
    pub prints: HashSet<u64>,
    /// Collections, et photos de chaque album.
    pub collections: BTreeMap<CollectionId, Collection>,
    pub members: HashMap<CollectionId, HashSet<PhotoId>>,
    pub(crate) last_collection: CollectionId,
    /// Piles faites à la main, et la pile de chaque photo.
    pub stacks: BTreeMap<StackId, Stack>,
    pub(crate) stacked: IdMap<StackId>,
    pub(crate) last_stack: StackId,
    /// Journal des rangements.
    pub operations: BTreeMap<i64, Operation>,
    /// Paires RAW + JPEG ouvertes, par leur première photo.
    pub(crate) open_pairs: HashSet<PhotoId>,
    pub(crate) pairs: Mutex<(u64, Arc<crate::organize::Pairs>)>,
    /// Change quand un fichier arrive, part ou bouge.
    pub(crate) shape: u64,
    names: HashSet<Arc<str>>,
    last_photo: PhotoId,
    last_folder: FolderId,
    /// Change à chaque modification visible.
    pub rev: u64,
}

impl Library {
    pub fn new(l: shelfcraft_catalog::Loaded) -> Self {
        let mut s = Library { sources: l.sources, ..Default::default() };
        s.volumes = l.volumes.into_iter().map(|(u, n)| (u, (n, None))).collect();
        for f in l.folders {
            s.put_folder(f);
        }
        for (p, x) in l.photos {
            s.synced.insert(p.id, x);
            s.insert(p);
        }
        s.imports = l.imports.into_iter().map(|i| (i.id, i)).collect();
        for (import, photo, print) in l.imported {
            s.prints.insert(print);
            if let Some(p) = photo.filter(|p| s.at.contains_key(p)) {
                s.imported.insert(p, import);
            }
        }
        s.prints.remove(&0);
        s.last_collection = l.collections.iter().map(|c| c.id).max().unwrap_or(QUICK);
        s.collections = l.collections.into_iter().map(|c| (c.id, c)).collect();
        for (c, p) in l.members {
            if s.at.contains_key(&p) && (c == QUICK || s.collections.contains_key(&c)) {
                s.members.entry(c).or_default().insert(p);
            }
        }
        s.last_stack = l.stacks.iter().map(|c| c.id).max().unwrap_or(0);
        for k in l.stacks {
            let photos: Arc<[PhotoId]> = k.photos.iter().copied().filter(|p| s.at.contains_key(p)).collect();
            if photos.len() > 1 {
                s.stacked.extend(photos.iter().map(|p| (*p, k.id)));
                s.stacks.insert(k.id, Stack { photos, ..k });
            }
        }
        s.operations = l.operations.into_iter().map(|o| (o.id, o)).collect();
        s.refresh_active();
        s
    }

    // --- Photos ---

    pub fn len(&self) -> usize {
        self.photos.len()
    }
    pub fn is_empty(&self) -> bool {
        self.photos.is_empty()
    }
    pub fn get(&self, id: PhotoId) -> Option<&Photo> {
        self.at.get(&id).map(|k| &self.photos[*k])
    }
    pub fn get_mut(&mut self, id: PhotoId) -> Option<&mut Photo> {
        self.rev += 1;
        self.at.get(&id).map(|k| &mut self.photos[*k])
    }
    /// Toutes les photos des sources actives.
    pub fn visible(&self) -> impl Iterator<Item = &Photo> {
        self.photos.iter().filter(|p| self.active.contains(&p.folder))
    }
    pub fn all(&self) -> &[Photo] {
        &self.photos
    }
    pub fn next_photo(&mut self) -> PhotoId {
        self.last_photo += 1;
        self.last_photo
    }
    pub fn insert(&mut self, p: Photo) {
        self.rev += 1;
        self.last_photo = self.last_photo.max(p.id);
        if self.get(p.id).is_none_or(|o| o.folder != p.folder || o.name != p.name) {
            self.shape += 1;
        }
        self.places.entry(p.folder).or_default().insert(p.name.clone(), p.id);
        match self.at.get(&p.id) {
            Some(k) => self.photos[*k] = p,
            None => {
                self.at.insert(p.id, self.photos.len());
                self.photos.push(p);
            }
        }
    }
    pub fn remove(&mut self, id: PhotoId) -> Option<(Photo, Synced)> {
        let k = self.at.remove(&id)?;
        self.rev += 1;
        self.shape += 1;
        let p = self.photos.swap_remove(k);
        if let Some(m) = self.photos.get(k) {
            self.at.insert(m.id, k);
        }
        self.unplace(&p);
        Some((p, self.synced.remove(&id).unwrap_or_default()))
    }
    fn unplace(&mut self, p: &Photo) {
        if let Some(m) = self.places.get_mut(&p.folder)
            && m.get(&p.name) == Some(&p.id)
        {
            m.remove(&p.name);
        }
    }
    /// La photo a changé de dossier ou de nom sur le disque.
    pub fn relocate(&mut self, id: PhotoId, folder: FolderId, name: &str) {
        let Some(mut p) = self.get(id).cloned() else { return };
        self.unplace(&p);
        self.shape += 1;
        p.folder = folder;
        p.name = name.into();
        p.missing = false;
        self.insert(p);
    }
    pub fn in_folder(&self, f: FolderId) -> Option<&BTreeMap<String, PhotoId>> {
        self.places.get(&f)
    }
    /// Partage un texte répété (appareil, objectif).
    pub fn share(&mut self, s: Option<Arc<str>>) -> Option<Arc<str>> {
        let s = s?;
        if let Some(a) = self.names.get(&s) {
            return Some(a.clone());
        }
        self.names.insert(s.clone());
        Some(s)
    }

    /// Cette photo possède-t-elle `NOM.xmp` ? Quand plusieurs fichiers ont le même nom sans
    /// extension, c'est le RAW, puis le premier par ordre alphabétique (comme LightCraft).
    pub fn owns_stem(&self, p: &Photo) -> bool {
        let prefix = format!("{}.", p.stem());
        let Some(list) = self.places.get(&p.folder) else { return true };
        let rank = |n: &str, k: Kind| (!k.is_raw() || k == Kind::Dng, n.to_string());
        let mine = rank(&p.name, p.kind);
        !list
            .range(prefix.clone()..)
            .take_while(|(n, _)| n.starts_with(&prefix))
            .filter(|(n, id)| **id != p.id && n.rsplit_once('.').is_some_and(|s| s.0 == p.stem()))
            .filter_map(|(_, id)| self.get(*id))
            .any(|o| !o.missing && rank(&o.name, o.kind) < mine)
    }

    // --- Dossiers et volumes ---

    fn put_folder(&mut self, f: Folder) {
        self.last_folder = self.last_folder.max(f.id);
        self.folder_at.insert((f.volume.clone(), f.path.clone()), f.id);
        self.folders.insert(f.id, f);
    }
    pub fn folder_id(&self, volume: &str, path: &str) -> Option<FolderId> {
        self.folder_at.get(&(volume.into(), path.into())).copied()
    }
    /// Le dossier, créé au besoin (`true`).
    pub fn folder(&mut self, volume: &str, path: &str) -> (FolderId, bool) {
        if let Some(id) = self.folder_id(volume, path) {
            return (id, false);
        }
        let f = Folder { id: self.last_folder + 1, volume: volume.into(), path: path.into() };
        let id = f.id;
        self.put_folder(f);
        self.refresh_active();
        (id, true)
    }
    pub fn refresh_active(&mut self) {
        self.rev += 1;
        self.active = self.folders.values().filter(|f| self.sources.iter().any(|s| s.active && s.volume == f.volume && path_under(&f.path, &s.path))).map(|f| f.id).collect();
    }
    pub fn is_active(&self, f: FolderId) -> bool {
        self.active.contains(&f)
    }
    pub fn online(&self, volume: &str) -> bool {
        self.volumes.get(volume).is_some_and(|v| v.1.is_some())
    }
    pub fn resolve(&self, volume: &str, path: &str) -> Option<PathBuf> {
        let m = self.volumes.get(volume)?.1.as_ref()?;
        Some(if path.is_empty() { m.clone() } else { m.join(path) })
    }
    pub fn folder_path(&self, f: FolderId) -> Option<PathBuf> {
        let f = self.folders.get(&f)?;
        self.resolve(&f.volume, &f.path)
    }
    /// Emplacement actuel du fichier ; `None` si son disque est débranché.
    pub fn path(&self, p: &Photo) -> Option<PathBuf> {
        Some(self.folder_path(p.folder)?.join(&p.name))
    }
    pub fn is_offline(&self, p: &Photo) -> bool {
        self.folders.get(&p.folder).is_none_or(|f| !self.online(&f.volume))
    }

    // --- Vue ---

    pub fn in_scope<'a>(&'a self, scope: &Scope) -> impl Fn(&Photo) -> bool + 'a {
        let folders: Option<HashSet<FolderId>> = match scope {
            Scope::All | Scope::Missing | Scope::Recent | Scope::Import(_) | Scope::Collection(_) | Scope::List(..) => None,
            Scope::Volume(v) => Some(self.folders.values().filter(|f| f.volume == *v).map(|f| f.id).collect()),
            Scope::Folder(id) => Some(self.folder_tree(*id)),
        };
        let missing = *scope == Scope::Missing;
        let collection = if let Scope::Collection(id) = scope { Some(self.in_collection(*id)) } else { None };
        let imports: Option<HashSet<i64>> = match scope {
            Scope::Recent => {
                let since = date::now() - import::RECENT;
                Some(self.imports.values().filter(|i| i.at >= since).map(|i| i.id).collect())
            }
            Scope::Import(id) => Some(HashSet::from([*id])),
            _ => None,
        };
        let list = if let Scope::List(_, l) = scope { Some(l.clone()) } else { None };
        move |p| list.as_ref().is_none_or(|l| l.contains(&p.id)) && (!missing || p.missing) && imports.as_ref().is_none_or(|l| self.imported.get(&p.id).is_some_and(|i| l.contains(i))) && folders.as_ref().is_none_or(|f| f.contains(&p.folder)) && collection.as_ref().is_none_or(|c| c(p))
    }

    /// Un dossier et ses sous-dossiers.
    pub fn folder_tree(&self, id: FolderId) -> HashSet<FolderId> {
        let Some(root) = self.folders.get(&id) else { return HashSet::new() };
        self.folders.values().filter(|f| f.volume == root.volume && path_under(&f.path, &root.path)).map(|f| f.id).collect()
    }

    pub fn view(&self, scope: &Scope, filter: &Filter, sort: Sort) -> Vec<PhotoId> {
        let elsewhere = self.elsewhere(filter, true);
        // Chaque fil filtre et trie sa part ; ce qui sert à comparer est gardé à côté de la photo.
        fn part<'a>(lib: &'a Library, photos: &'a [Photo], scope: &Scope, filter: &Filter, elsewhere: &filter::Elsewhere, sort: Sort) -> Vec<(i64, &'a Photo)> {
            let (scope, ok) = (lib.in_scope(scope), filter.matcher_with(elsewhere));
            let mut v: Vec<(i64, &Photo)> = photos.iter().filter(|p| lib.active.contains(&p.folder) && scope(p) && ok(p)).map(|p| (sort.rank(p), p)).collect();
            v.sort_unstable_by(|a, b| sort.compare_ranked(*a, *b));
            v
        }
        let part = |photos| part(self, photos, scope, filter, &elsewhere, sort);
        let threads = if self.photos.len() < 20_000 { 1 } else { std::thread::available_parallelism().map_or(1, |n| n.get() / 2).clamp(1, 6) };
        let v = if threads == 1 {
            part(&self.photos)
        } else {
            let mut all = Vec::with_capacity(self.photos.len());
            std::thread::scope(|s| {
                let work: Vec<_> = self.photos.chunks(self.photos.len().div_ceil(threads)).map(|c| s.spawn(move || part(c))).collect();
                for w in work {
                    match w.join() {
                        Ok(v) => all.extend(v),
                        Err(e) => std::panic::resume_unwind(e),
                    }
                }
            });
            // Des suites déjà triées : le tri stable n'a plus qu'à les réunir.
            all.sort_by(|a, b| sort.compare_ranked(*a, *b));
            all
        };
        v.into_iter().map(|p| p.1.id).collect()
    }

    /// Mots-clés utilisés, niveaux parents compris, avec leur nombre de photos.
    pub fn keywords(&self) -> BTreeMap<String, usize> {
        let mut out: HashMap<&str, usize> = HashMap::new();
        for p in self.visible() {
            keywords::levels(&p.marks.keywords, |k| *out.entry(k).or_default() += 1);
        }
        out.into_iter().map(|(k, n)| (k.to_string(), n)).collect()
    }
}
