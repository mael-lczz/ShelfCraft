//! Jeux de règles enregistrés, et simulation d'un rangement : où irait chaque photo, sans rien
//! toucher.

use crate::import::{MARGIN, bump, stems};
use crate::shelf::Named;
use crate::{Engine, Inner, Library, lock};
use shelfcraft_core::rename::Facts;
use shelfcraft_core::rules::{Act, Around, Clash, Compiled, Mode, Rule, folders};
use shelfcraft_core::*;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

// --- Jeux enregistrés -------------------------------------------------------------------------------

pub fn parse(toml: &str) -> Result<RuleSet, String> {
    crate::shelf::read(toml)
}

pub fn write(s: &RuleSet) -> Result<String, String> {
    crate::shelf::write(s)
}

impl Named for RuleSet {
    const DIR: &'static str = "regles";
    fn name(&self) -> &str {
        &self.name
    }
    fn rename(&mut self, n: String) {
        self.name = n;
    }
    fn nameless() -> String {
        tr("Donne un nom au jeu de règles.").into()
    }
    fn taken(n: &str) -> String {
        tf!("Un jeu de règles s'appelle déjà « {nom} ».", nom = n)
    }
}

impl Engine {
    /// Ce qui ne va pas dans une règle.
    pub fn check_rule(&self, r: &Rule) -> Option<String> {
        let lib = self.inner.read();
        r.compile(&|n| find_collection(&lib, n, false)).err()
    }
    pub fn rule_sets(&self) -> Vec<RuleSet> {
        lock(&self.inner.rules).all()
    }
    pub fn rule_set(&self, name: &str) -> Option<RuleSet> {
        lock(&self.inner.rules).get(name)
    }
    /// Change avec les jeux enregistrés.
    pub fn rules_rev(&self) -> u64 {
        lock(&self.inner.rules).rev
    }
    /// Fichiers de règles illisibles, à signaler une fois.
    pub fn broken_rules(&self) -> Vec<String> {
        std::mem::take(&mut lock(&self.inner.rules).broken)
    }
    /// Enregistre un jeu ; `old` : son nom précédent, `None` pour un nouveau.
    pub fn save_rule_set(&self, old: Option<&str>, set: RuleSet) -> Result<(), String> {
        lock(&self.inner.rules).save(old, set)?;
        (self.inner.wake)();
        Ok(())
    }
    /// Le fichier va à la Corbeille.
    pub fn delete_rule_set(&self, name: &str) -> Result<(), String> {
        lock(&self.inner.rules).delete(name, &*self.inner.sys)
    }
}

// --- Simulation -------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub enum SortHow {
    Rules(RuleSet),
    /// Choisi photo par photo : vers ces dossiers.
    Folders(Vec<(Vec<PhotoId>, PathBuf)>, Clash),
    /// De nouveaux noms, sans changer de dossier.
    Rename(Naming, Clash),
}

/// Renommage par lots : le même modèle qu'à l'import.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Naming {
    pub template: String,
    pub date: rename::DateStyle,
    pub project: String,
    /// Premier numéro de `{compteur}` ; les photos se suivent dans l'ordre donné.
    pub first: u32,
}

#[derive(Clone, Debug)]
pub struct SortAsk {
    pub name: String,
    pub photos: Vec<PhotoId>,
    pub how: SortHow,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Go,
    /// Le nom est pris : un numéro est ajouté.
    Numbered,
    /// Déjà à sa place : rien à faire.
    Here,
    /// Le disque visé est débranché.
    Waiting(String),
    Blocked(String),
    /// Aucune règle ne la prend, ou elle ne peut pas être rangée : pourquoi.
    Unsorted(String),
}

impl Line {
    /// Dossier d'arrivée, si elle en a un.
    pub fn dest_folder(&self) -> Option<&str> {
        self.dest.as_ref().map(|d| d.1.as_str())
    }
    /// Change de disque.
    pub fn leaves_disk(&self) -> bool {
        self.away
    }
}

impl Status {
    pub fn goes(&self) -> bool {
        matches!(self, Status::Go | Status::Numbered)
    }
}

/// Une photo, avec son JPEG et leurs XMP, et ce qui lui arrive.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// RAW d'abord.
    pub photos: Vec<PhotoId>,
    /// Parmi elles, celles que l'on a choisies : seules à recevoir mot-clé, couleur ou collection.
    pub chosen: Vec<PhotoId>,
    /// Règle, et son nom.
    pub rule: Option<usize>,
    pub title: Arc<str>,
    pub act: Option<Arc<Act>>,
    /// Chemins lisibles, avant et après.
    pub from: String,
    pub to: String,
    pub status: Status,
    /// Fichiers concernés, XMP compris, et leur poids.
    pub files: usize,
    pub bytes: u64,
    /// Sans date de prise de vue : celle du fichier a servi.
    pub file_date: bool,
    /// Dossier d'origine et nom sans extension.
    pub(crate) away: bool,
    pub(crate) folder: FolderId,
    pub(crate) stem: String,
    /// Disque, dossier et nom sans extension à l'arrivée.
    pub(crate) dest: Option<(String, String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sim {
    pub kind: OpKind,
    pub name: String,
    pub clash: Clash,
    pub lines: Vec<Line>,
    /// Dossiers qui rejoindront la bibliothèque : disque et chemin.
    pub follow: Vec<(String, String)>,
}

/// Ce que fera « Appliquer ».
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Totals {
    /// Fichiers déplacés et copiés, XMP compris.
    pub moved: usize,
    pub copied: usize,
    /// Photos qui reçoivent un mot-clé, une couleur ou une collection.
    pub marked: usize,
    pub here: usize,
    pub waiting: usize,
    pub blocked: usize,
    pub unsorted: usize,
    pub numbered: usize,
}

impl Totals {
    pub fn any(&self) -> bool {
        self.moved + self.copied + self.marked > 0
    }
}

impl Sim {
    pub fn totals(&self) -> Totals {
        let mut t = Totals::default();
        for l in &self.lines {
            match &l.status {
                Status::Here => t.here += 1,
                Status::Waiting(_) => t.waiting += 1,
                Status::Blocked(_) => t.blocked += 1,
                Status::Unsorted(_) => t.unsorted += 1,
                Status::Go | Status::Numbered => {
                    t.numbered += (l.status == Status::Numbered) as usize;
                    match l.act.as_deref() {
                        Some(Act::Move(_)) => t.moved += l.files,
                        Some(Act::Copy(_)) => t.copied += l.files,
                        _ => t.marked += l.chosen.len(),
                    }
                }
            }
        }
        t
    }
}

pub(crate) fn find_collection(lib: &Library, name: &str, album: bool) -> Option<CollectionId> {
    let want = keywords::fold(name.trim());
    let path = |c: &Collection| {
        let mut s = c.name.clone();
        let mut up = c.parent;
        while let Some(p) = up.and_then(|p| lib.collections.get(&p)) {
            s = format!("{}/{s}", p.name);
            up = p.parent;
        }
        s
    };
    let ok = |c: &&Collection| !album || c.content == Content::Album;
    let quick = Collection::quick();
    if want == keywords::fold(&quick.name) {
        return Some(QUICK);
    }
    lib.collections.values().filter(ok).find(|c| keywords::fold(&c.name) == want).or_else(|| lib.collections.values().filter(ok).find(|c| keywords::fold(&path(c)) == want)).map(|c| c.id)
}

/// Une photo et ses compagnes de même nom.
struct Group {
    photos: Vec<PhotoId>,
    chosen: Vec<PhotoId>,
    names: Vec<String>,
    stem: String,
    folder: FolderId,
    volume: String,
    rel: String,
    from: String,
    bytes: u64,
    file_date: bool,
    /// Pourquoi elle ne peut pas bouger.
    stuck: Option<String>,
    /// Nouveau nom, pour un renommage.
    named: Option<String>,
}

/// Où va un groupe : un dossier depuis la racine d'un disque, ou une variable sans valeur.
struct Want {
    group: usize,
    rule: usize,
    folder: Option<Result<String, String>>,
    /// Rien à changer : elle a déjà ce mot-clé, cette couleur…
    already: bool,
}

struct Arrival {
    rel: String,
    path: PathBuf,
    taken: HashSet<String>,
}

fn join(a: &str, b: &str) -> String {
    if a.is_empty() || b.is_empty() { format!("{a}{b}") } else { format!("{a}/{b}") }
}

/// Le dossier tel qu'il s'écrit déjà sur le disque : « photos » et « Photos » n'en font qu'un.
fn real(mount: &Path, rel: &str) -> String {
    let parts: Vec<&str> = rel.split('/').filter(|p| !p.is_empty()).collect();
    for k in (1..=parts.len()).rev() {
        let head = parts[..k].iter().fold(mount.to_path_buf(), |d, p| d.join(p));
        if let Ok(c) = head.canonicalize() {
            let Some(c) = c.strip_prefix(mount).ok().and_then(Path::to_str) else { break };
            return join(c, &parts[k..].join("/"));
        }
    }
    parts.join("/")
}

/// Dossiers trop larges pour rejoindre la bibliothèque en entier : la racine d'un disque, `/Users`,
/// un dossier de départ.
fn too_wide(rel: &str) -> bool {
    rel.is_empty() || rel == "Users" || rel.strip_prefix("Users/").is_some_and(|r| !r.contains('/'))
}

pub(crate) fn simulate(i: &Inner, ask: &SortAsk) -> Result<Sim, String> {
    // --- Les règles, ou les dossiers choisis ---
    struct Ready {
        index: usize,
        title: Arc<str>,
        act: Arc<Act>,
        test: Option<Compiled>,
        /// Dossier choisi à la main.
        fixed: Option<String>,
        root: String,
    }
    let volumes = i.sys.volumes();
    let mut ready = Vec::new();
    let mut manual: HashMap<PhotoId, usize> = HashMap::new();
    let (mode, clash) = match &ask.how {
        SortHow::Rules(set) => {
            let lib = i.read();
            for (index, r) in set.rules.iter().enumerate().filter(|r| r.1.enabled) {
                let test = r.compile(&|n| find_collection(&lib, n, false)).map_err(|e| tf!("Règle {n}, « {nom} » : {e}", n = index + 1, nom = r.title(), e = e))?;
                let root = test.template.as_ref().map(rename::Template::fixed).unwrap_or_default();
                ready.push(Ready { index, title: r.title().into(), act: Arc::new(r.act.clone()), test: Some(test), fixed: None, root });
            }
            if ready.is_empty() {
                return Err(tr("Aucune règle n'est activée.").into());
            }
            (set.mode, set.clash)
        }
        SortHow::Folders(list, clash) => {
            for (index, (ids, dir)) in list.iter().enumerate() {
                // Le dossier peut ne pas exister encore : son premier parent existant dit le disque.
                let head = dir.ancestors().find_map(|a| a.canonicalize().ok().map(|c| (c, a.to_path_buf()))).filter(|_| dir.is_absolute()).ok_or_else(|| tf!("Dossier introuvable : {dossier}", dossier = dir.display()))?;
                let full = head.0.join(dir.strip_prefix(&head.1).unwrap_or(Path::new("")));
                if full.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
                    return Err(tf!("Dossier introuvable : {dossier}", dossier = dir.display()));
                }
                let v = platform::volume_of(&volumes, &full).ok_or(tr("Disque inconnu."))?;
                let rel = full.strip_prefix(&v.mount).ok().and_then(Path::to_str).ok_or(tr("Nom de dossier illisible."))?.trim_end_matches('/').to_string();
                manual.extend(ids.iter().map(|p| (*p, index)));
                let act = Act::Move(rules::Place { disk: v.name.clone(), disk_id: v.uuid.clone(), folder: rel.clone() });
                ready.push(Ready { index, title: tr("Choisi à la main").into(), act: Arc::new(act), test: None, fixed: Some(rel.clone()), root: rel });
            }
            (Mode::First, *clash)
        }
        SortHow::Rename(_, clash) => (Mode::First, *clash),
    };
    let naming = if let SortHow::Rename(n, _) = &ask.how { Some((n, rename::Template::parse(&n.template)?)) } else { None };

    // --- Les photos, réunies avec leurs compagnes ---
    let mut groups: Vec<Group> = Vec::new();
    let mut wants: Vec<Want> = Vec::new();
    let mut place: HashMap<PhotoId, usize> = HashMap::new();
    let mut count = 0;
    // Par paquets : l'interface lit la même bibliothèque.
    for part in ask.photos.chunks(2000) {
        let lib = i.read();
        let used: HashSet<CollectionId> = ready.iter().filter_map(|r| r.test.as_ref()).flat_map(Compiled::collections).collect();
        let inside: HashMap<CollectionId, _> = used.into_iter().map(|c| (c, lib.in_collection(c))).collect();
        for id in part {
            if let Some(g) = place.get(id) {
                let g = &mut groups[*g];
                if !g.chosen.contains(id) {
                    g.chosen.push(*id);
                }
                continue;
            }
            let Some(p) = lib.get(*id) else { continue };
            let Some(f) = lib.folders.get(&p.folder) else { continue };
            let prefix = format!("{}.", p.stem());
            let mut all: Vec<&Photo> = lib.in_folder(p.folder).into_iter().flat_map(|m| m.range(prefix.clone()..).take_while(|(n, _)| n.starts_with(&prefix))).filter_map(|(_, i)| lib.get(*i)).filter(|o| o.stem() == p.stem() && !o.missing).collect();
            all.sort_by_key(|o| (!o.kind.is_raw() || o.kind == Kind::Dng, o.name.clone()));
            if all.is_empty() {
                all.push(p);
            }
            let lead = all[0];
            let disk = lib.volumes.get(&f.volume).map_or("?", |v| v.0.as_str());
            let stuck = if p.missing {
                Some(tr("Fichier introuvable").to_string())
            } else if lib.is_offline(p) {
                Some(tf!("Disque « {nom} » débranché", nom = disk))
            } else if all.iter().any(|o| !o.ready) {
                Some(tr("Pas encore lue : attends la fin de l'indexation").into())
            } else {
                None
            };
            let k = groups.len();
            place.extend(all.iter().map(|o| (o.id, k)));
            let when = lead.shot.taken.unwrap_or_else(|| {
                let t = lead.mtime.div_euclid(1_000_000_000);
                t + i.sys.local_offset(t)
            });
            let from = join(disk, &f.path);
            let text = |f: fn(&Photo) -> Option<&str>| all.iter().find_map(|o| f(o)).unwrap_or_default();
            let facts = Facts { when, camera: text(|p| p.shot.camera.as_deref()), lens: text(|p| p.shot.lens.as_deref()), stem: lead.stem(), keywords: &lead.marks.keywords, ..Default::default() };
            let named = naming.as_ref().filter(|_| stuck.is_none()).map(|(n, t)| {
                let counter = n.first.saturating_add(count);
                count += 1;
                t.name(&Facts { counter, project: &n.project, date: n.date, ..facts.clone() })
            });
            if stuck.is_none() {
                let member = |c: CollectionId| inside.get(&c).is_some_and(|f| f(lead));
                let around = Around { when, folder: &from, member: &member };
                let mut moved = false;
                for (n, r) in ready.iter().enumerate() {
                    let hit = match &r.test {
                        Some(t) => t.matches(lead, &around),
                        None => all.iter().any(|o| manual.get(&o.id) == Some(&n)),
                    };
                    // Une photo ne va qu'à un endroit : le premier déplacement compte.
                    if !hit || moved && matches!(*r.act, Act::Move(_)) {
                        continue;
                    }
                    moved |= matches!(*r.act, Act::Move(_));
                    let folder = match (&r.fixed, r.test.as_ref().and_then(|t| t.template.as_ref())) {
                        (Some(f), _) => Some(Ok(f.clone())),
                        (None, Some(t)) => Some(folders(t, &facts)),
                        _ => None,
                    };
                    let already = match &*r.act {
                        Act::Keyword { keyword } => p.marks.keywords.iter().any(|h| keywords::fold(h) == keywords::fold(&keywords::clean(keyword))),
                        Act::Color { color } => p.marks.label.map_or("none", Label::code) == color,
                        Act::Collect { collection } => find_collection(&lib, collection, true).and_then(|c| lib.members.get(&c)).is_some_and(|m| m.contains(id)),
                        _ => false,
                    };
                    wants.push(Want { group: k, rule: n, folder, already });
                    if mode == Mode::First {
                        break;
                    }
                }
            }
            groups.push(Group { chosen: vec![*id], names: all.iter().map(|o| o.name.clone()).collect(), stem: lead.stem().into(), folder: p.folder, volume: f.volume.clone(), rel: f.path.clone(), from, bytes: all.iter().map(|o| o.size).sum(), file_date: lead.shot.taken.is_none(), stuck, named, photos: all.iter().map(|o| o.id).collect() });
        }
    }

    // --- Sur les disques : noms pris, XMP, place libre ---
    let mounts: HashMap<&str, &Volume> = volumes.iter().map(|v| (v.uuid.as_str(), v)).collect();
    let mut here: HashMap<FolderId, HashSet<String>> = HashMap::new();
    let mut arrivals: HashMap<(String, String), Arrival> = HashMap::new();
    let mut free: HashMap<String, Option<u64>> = HashMap::new();
    let mut follow: BTreeSet<(String, String)> = BTreeSet::new();
    let mut sim = Sim { name: ask.name.clone(), clash, ..Default::default() };
    if naming.is_some() {
        rename_lines(&groups, &volumes, clash, &mut sim);
        return Ok(sim);
    }
    let mut next = wants.into_iter().peekable();
    for (k, g) in groups.iter().enumerate() {
        let files = here.entry(g.folder).or_insert_with(|| {
            let dir = mounts.get(g.volume.as_str()).map(|v| v.mount.join(&g.rel));
            dir.and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().to_lowercase()).collect()
        });
        let xmp = std::iter::once(&g.stem).chain(&g.names).filter(|n| files.contains(&format!("{}.xmp", n.to_lowercase()))).count();
        let gone = g.names.iter().any(|n| !files.contains(&n.to_lowercase()));
        let line = |rule: Option<&Ready>, to: String, status: Status, dest: Option<(String, String, String)>| Line {
            photos: g.photos.clone(),
            chosen: g.chosen.clone(),
            rule: rule.map(|r| r.index),
            title: rule.map_or_else(|| "".into(), |r| r.title.clone()),
            act: rule.map(|r| r.act.clone()),
            from: join(&g.from, &g.names[0]),
            to,
            status,
            files: g.names.len() + xmp,
            bytes: g.bytes,
            file_date: g.file_date,
            away: dest.as_ref().is_some_and(|d| d.0 != g.volume),
            folder: g.folder,
            stem: g.stem.clone(),
            dest,
        };
        if let Some(why) = g.stuck.clone().or_else(|| gone.then(|| tr("Fichier introuvable").to_string())) {
            while next.next_if(|w| w.group == k).is_some() {}
            sim.lines.push(line(None, String::new(), Status::Unsorted(why), None));
            continue;
        }
        let mut any = false;
        while let Some(w) = next.next_if(|w| w.group == k) {
            any = true;
            let r = &ready[w.rule];
            let Some(folder) = w.folder else {
                let to = match &*r.act {
                    Act::Keyword { keyword } => format!("+ {}", keywords::clean(keyword)),
                    Act::Collect { collection } => format!("+ {collection}"),
                    Act::Color { color } => Label::ALL.iter().find(|l| l.code() == color).map_or(tr("Sans couleur"), |l| l.name()).into(),
                    _ => String::new(),
                };
                sim.lines.push(line(Some(r), to, if w.already { Status::Here } else { Status::Go }, None));
                continue;
            };
            let folder = match folder {
                Ok(f) => f,
                Err(var) => {
                    sim.lines.push(line(Some(r), String::new(), Status::Unsorted(tf!("Pas de valeur pour {variable}", variable = var)), None));
                    continue;
                }
            };
            let Some(place) = r.act.place() else { continue };
            // Par son identifiant ; à défaut par son nom, s'il n'y en a qu'un.
            let mut named = volumes.iter().filter(|v| keywords::fold(&v.name) == keywords::fold(&place.disk));
            let v = mounts.get(place.disk_id.as_str()).copied().or_else(|| named.next().filter(|_| named.next().is_none()));
            let Some(v) = v else {
                sim.lines.push(line(Some(r), join(&place.disk, &folder), Status::Waiting(place.disk.clone()), None));
                continue;
            };
            let a = arrivals.entry((v.uuid.clone(), folder.to_lowercase())).or_insert_with(|| {
                let rel = real(&v.mount, &folder);
                let path = v.mount.join(&rel);
                Arrival { taken: stems(&path), rel, path }
            });
            let show = |stem: &str| join(&join(&v.name, &a.rel), &format!("{stem}{}", &g.names[0][g.stem.len()..]));
            if v.uuid == g.volume && a.rel == g.rel {
                sim.lines.push(line(Some(r), show(&g.stem), Status::Here, None));
                continue;
            }
            if v.read_only {
                sim.lines.push(line(Some(r), show(&g.stem), Status::Blocked(tf!("Le disque « {nom} » est en lecture seule", nom = v.name)), None));
                continue;
            }
            if a.path.exists() && !a.path.is_dir() {
                sim.lines.push(line(Some(r), show(&g.stem), Status::Blocked(tr("Un fichier porte le nom de ce dossier").into()), None));
                continue;
            }
            let clashes = a.taken.contains(&g.stem.to_lowercase());
            if clashes && clash == Clash::Stop {
                sim.lines.push(line(Some(r), show(&g.stem), Status::Blocked(tr("Ce nom est déjà pris à l'arrivée").into()), None));
                continue;
            }
            if v.uuid != g.volume || matches!(*r.act, Act::Copy(_)) {
                let left = free.entry(v.uuid.clone()).or_insert_with(|| i.sys.free_space(&v.mount));
                if let Some(n) = left {
                    if *n < g.bytes + MARGIN {
                        sim.lines.push(line(Some(r), show(&g.stem), Status::Blocked(tf!("Plus assez de place sur « {nom} »", nom = v.name)), None));
                        continue;
                    }
                    *n -= g.bytes;
                }
            }
            let stem = if clashes { bump(&g.stem, &a.taken, 1) } else { g.stem.clone() };
            a.taken.insert(stem.to_lowercase());
            let mut root = real(&v.mount, &r.root);
            // « {année} » à la racine d'un disque : seul le dossier de l'année est suivi.
            while too_wide(&root) && root.len() < a.rel.len() {
                let rest = a.rel[root.len()..].trim_start_matches('/');
                root = join(&root, rest.split('/').next().unwrap_or_default());
            }
            follow.insert((v.uuid.clone(), if path_under(&a.rel, &root) { root } else { a.rel.clone() }));
            let to = show(&stem);
            let dest = Some((v.uuid.clone(), a.rel.clone(), stem));
            sim.lines.push(line(Some(r), to, if clashes { Status::Numbered } else { Status::Go }, dest));
        }
        if !any {
            sim.lines.push(line(None, String::new(), Status::Unsorted(tr("Aucune règle ne correspond").into()), None));
        }
    }
    let lib = i.read();
    let known = |v: &str, p: &str| lib.sources.iter().any(|s| s.active && s.volume == v && path_under(p, &s.path));
    let list: Vec<(String, String)> = follow.into_iter().filter(|(v, p)| !known(v, p)).collect();
    sim.follow = list.iter().filter(|(v, p)| !list.iter().any(|(w, q)| v == w && p != q && path_under(p, q))).cloned().collect();
    Ok(sim)
}

/// Renommage : un nom que laisse une photo peut servir à une autre.
fn rename_lines(groups: &[Group], volumes: &[Volume], clash: Clash, sim: &mut Sim) {
    sim.kind = OpKind::Rename;
    let title: Arc<str> = tr("Renommage").into();
    let act = Arc::new(Act::Move(rules::Place::default()));
    let mut folders: BTreeMap<FolderId, Vec<usize>> = BTreeMap::new();
    for (k, g) in groups.iter().enumerate() {
        folders.entry(g.folder).or_default().push(k);
    }
    let mut out: Vec<Option<Line>> = vec![None; groups.len()];
    for list in folders.into_values() {
        let v = volumes.iter().find(|v| v.uuid == groups[list[0]].volume);
        let dir = v.map(|v| v.mount.join(&groups[list[0]].rel)).unwrap_or_default();
        let files: HashSet<String> = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().to_lowercase()).collect();
        let all = stems(&dir);
        let locked = v.is_some_and(|v| v.read_only);
        let gone = |g: &Group| g.names.iter().any(|n| !files.contains(&n.to_lowercase()));
        let moves = |g: &Group| !locked && g.stuck.is_none() && !gone(g) && g.named.as_ref().is_some_and(|n| *n != g.stem);
        // Les photos qui gardent leur nom le gardent pour elles ; il peut en rester plus que prévu si
        // d'autres sont bloquées, d'où la boucle.
        let mut stay: HashSet<usize> = list.iter().copied().filter(|k| !moves(&groups[*k])).collect();
        let names = loop {
            let mut taken = all.clone();
            for k in list.iter().filter(|k| !stay.contains(k)) {
                taken.remove(&groups[*k].stem.to_lowercase());
            }
            let mut names: HashMap<usize, (String, bool)> = HashMap::new();
            let mut blocked = Vec::new();
            for k in list.iter().filter(|k| !stay.contains(k)) {
                let want = groups[*k].named.clone().unwrap_or_default();
                let clashes = taken.contains(&want.to_lowercase());
                if clashes && clash == Clash::Stop {
                    blocked.push(*k);
                    continue;
                }
                let name = if clashes { bump(&want, &taken, 1) } else { want };
                taken.insert(name.to_lowercase());
                names.insert(*k, (name, clashes));
            }
            if blocked.is_empty() {
                break names;
            }
            stay.extend(blocked);
        };
        for k in list {
            let g = &groups[k];
            let want = g.named.clone().unwrap_or_else(|| g.stem.clone());
            let (name, status) = match names.get(&k) {
                Some((n, clashes)) => (n.clone(), if *clashes { Status::Numbered } else { Status::Go }),
                None if g.stuck.is_some() => (String::new(), Status::Unsorted(g.stuck.clone().unwrap_or_default())),
                None if gone(g) => (String::new(), Status::Unsorted(tr("Fichier introuvable").into())),
                None if locked => (want, Status::Blocked(tr("Ce disque est en lecture seule.").into())),
                None if want == g.stem => (want, Status::Here),
                None => (want, Status::Blocked(tr("Ce nom est déjà pris").into())),
            };
            let xmp = std::iter::once(&g.stem).chain(&g.names).filter(|n| files.contains(&format!("{}.xmp", n.to_lowercase()))).count();
            let tail = &g.names[0][g.stem.len()..];
            out[k] = Some(Line {
                photos: g.photos.clone(),
                chosen: g.chosen.clone(),
                rule: None,
                title: title.clone(),
                act: Some(act.clone()),
                from: join(&g.from, &g.names[0]),
                to: if name.is_empty() { name.clone() } else { format!("{name}{tail}") },
                files: g.names.len() + xmp,
                bytes: g.bytes,
                file_date: g.file_date,
                away: false,
                folder: g.folder,
                stem: g.stem.clone(),
                dest: status.goes().then(|| (g.volume.clone(), g.rel.clone(), name)),
                status,
            });
        }
    }
    sim.lines = out.into_iter().flatten().collect();
}

impl Engine {
    /// Où irait chaque photo. Lit les dossiers : pas sur le fil de l'interface.
    pub fn simulate(&self, ask: &SortAsk) -> Result<Sim, String> {
        simulate(&self.inner, ask)
    }

    /// Photos que prend chaque règle.
    pub fn rule_hits(sim: &Sim) -> BTreeMap<usize, usize> {
        let mut m = BTreeMap::new();
        for r in sim.lines.iter().filter_map(|l| l.rule) {
            *m.entry(r).or_default() += 1;
        }
        m
    }
}

type Answer = Result<Arc<Sim>, String>;

/// Simulation calculée à côté : l'interface demande, puis regarde si elle est prête.
#[derive(Default)]
pub struct Later {
    key: u64,
    shown: Option<Answer>,
    busy: Arc<AtomicBool>,
    slot: Arc<Mutex<Option<(u64, Answer)>>>,
}

impl Later {
    /// Le résultat pour `key`, ou le précédent en attendant ; `true` : à jour.
    pub fn get(&mut self, e: &Engine, key: u64, ask: impl FnOnce() -> SortAsk) -> (Option<&Answer>, bool) {
        if let Some((k, r)) = lock(&self.slot).take() {
            (self.key, self.shown) = (k, Some(r));
        }
        let fresh = self.shown.is_some() && self.key == key;
        if !fresh && !self.busy.swap(true, Ordering::Relaxed) {
            let (ask, busy, slot, i) = (ask(), self.busy.clone(), self.slot.clone(), e.inner.clone());
            let r = std::thread::Builder::new().name("simulation".into()).spawn(move || {
                let r = simulate(&i, &ask).map(Arc::new);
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
