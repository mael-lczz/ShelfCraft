//! Rangement par règles, sur de vrais fichiers : empreintes avant et après, annulation, et coupure
//! nette du processus à chaque étape.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use shelfcraft_core::rules::*;
use shelfcraft_core::settings::{HOME_VAR, XmpMode};
use shelfcraft_core::*;
use shelfcraft_engine::{Change, Engine, Options, Phase, Sim, SortAsk, SortHow, Status};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Deux disques, et une corbeille à part.
struct Disks {
    list: Mutex<Vec<Volume>>,
    bin: PathBuf,
    free: Mutex<Option<u64>>,
}

impl Platform for Disks {
    fn volumes(&self) -> Vec<Volume> {
        self.list.lock().unwrap().clone()
    }
    fn decode_heic(&self, _: &Path, _: u32) -> Result<Pixels, String> {
        Err("non".into())
    }
    fn free_space(&self, _: &Path) -> Option<u64> {
        *self.free.lock().unwrap()
    }
    fn trash(&self, p: &Path) -> Result<(), String> {
        std::fs::create_dir_all(&self.bin).unwrap();
        let to = (0..).map(|n| self.bin.join(format!("{n}-{}", p.file_name().unwrap().to_string_lossy()))).find(|t| !t.exists()).unwrap();
        std::fs::rename(p, to).map_err(|e| e.to_string())
    }
}

static ONE: Mutex<()> = Mutex::new(());

struct Bench {
    dir: PathBuf,
    disks: Arc<Disks>,
    engine: Option<Engine>,
    _one: MutexGuard<'static, ()>,
}

type Tree = BTreeMap<String, blake3::Hash>;

impl Bench {
    fn at(dir: PathBuf) -> Bench {
        let one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        for d in ["home", "A/Vrac", "B"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        // SAFETY: le verrou garantit qu'aucun autre test ne lit l'environnement.
        unsafe { std::env::set_var(HOME_VAR, dir.join("home")) };
        let v = |n: &str| Volume { uuid: format!("id-{n}"), name: n.into(), mount: dir.join(n), removable: true, read_only: false };
        let disks = Arc::new(Disks { list: Mutex::new(vec![v("A"), v("B")]), bin: dir.join("corbeille"), free: Mutex::new(None) });
        let mut b = Bench { dir, disks, engine: None, _one: one };
        b.open();
        b
    }
    fn new(name: &str) -> Bench {
        let dir = std::env::temp_dir().canonicalize().unwrap().join(format!("shelfcraft-tri-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Bench::at(dir)
    }
    fn open(&mut self) {
        self.engine = None;
        let o = Options { xmp: XmpMode::Auto, french_labels: false, cache_mb: 1000, access: Access::Full, backups: 3 };
        self.engine = Some(Engine::open(self.disks.clone(), o, || {}).map_err(|e| e.to_string()).unwrap());
    }
    fn e(&self) -> &Engine {
        self.engine.as_ref().unwrap()
    }
    fn wait(&self, what: &str, ok: impl Fn(&Engine) -> bool) {
        let t = Instant::now();
        while !ok(self.e()) {
            assert!(t.elapsed() < Duration::from_secs(20), "trop long : {what}\n{:?}\n{:#?}\n{:#?}", self.e().progress(), self.e().sort_state(), self.e().library().visible().map(|p| (&p.name, p.missing, p.ready)).collect::<Vec<_>>());
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    fn calm(&self) {
        self.wait("calme", |e| !e.sorting() && e.operations().iter().all(|o| o.state != OpState::Running) && e.progress().is_none() && e.library().visible().all(|p| p.ready && !p.unsaved));
    }
    fn photo(&self, rel: &str, seed: u8) {
        let p = self.dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        image::RgbImage::from_fn(64, 48, |x, y| image::Rgb([x as u8 ^ seed, y as u8, seed])).save(p).unwrap();
    }
    /// Quatre photos dont un RAW avec son JPEG et son XMP, et un nom déjà pris à l'arrivée.
    fn fill(&self) {
        for (k, n) in ["a", "b", "duo"].iter().enumerate() {
            self.photo(&format!("A/Vrac/{n}.jpg"), 10 + k as u8);
        }
        std::fs::write(self.dir.join("A/Vrac/duo.RW2"), vec![7u8; 9000]).unwrap();
        for d in ["A", "B"] {
            self.photo(&format!("{d}/Rangé/a.jpg"), 99);
        }
        self.e().add_source(&self.dir.join("A/Vrac"), false).unwrap();
        self.wait("parcours", |e| e.library().visible().count() == 4);
        self.calm();
        self.e().mark(&[self.id("duo.RW2"), self.id("b.jpg")], &Change::Rating(4), false);
        self.calm();
    }
    fn id(&self, name: &str) -> PhotoId {
        self.e().library().visible().find(|p| p.name == name).unwrap_or_else(|| panic!("{name} absente")).id
    }
    fn ids(&self) -> Vec<PhotoId> {
        self.e().library().visible().map(|p| p.id).collect()
    }
    /// Tous les fichiers des deux disques.
    fn tree(&self) -> Tree {
        let mut out = Tree::new();
        let mut todo = vec![self.dir.join("A"), self.dir.join("B")];
        while let Some(d) = todo.pop() {
            for e in std::fs::read_dir(d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    todo.push(p);
                } else {
                    out.insert(p.strip_prefix(&self.dir).unwrap().to_str().unwrap().into(), blake3::hash(&std::fs::read(&p).unwrap()));
                }
            }
        }
        out
    }
    fn dirs(&self, rel: &str) -> bool {
        self.dir.join(rel).is_dir()
    }
    fn sim(&self, set: RuleSet) -> Sim {
        self.e().simulate(&SortAsk { name: set.name.clone(), photos: self.ids(), how: SortHow::Rules(set) }).unwrap()
    }
    fn apply(&self, s: Sim) -> i64 {
        let id = self.e().apply_sort(Arc::new(s), false).unwrap();
        self.calm();
        id
    }
    fn undo(&self, id: i64) {
        self.e().undo_operation(id, false).unwrap();
        self.calm();
        let s = self.e().sort_state().unwrap();
        assert!(s.phase == Phase::Done && s.errors.is_empty(), "{s:?}");
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        self.engine = None;
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
}

fn to(disk: &str, folder: &str) -> Place {
    Place { disk: disk.into(), folder: folder.into(), ..Default::default() }
}
fn rule(act: Act) -> Rule {
    Rule { enabled: true, act, ..Default::default() }
}
fn when(field: Subject, is: Test, value: &str, act: Act) -> Rule {
    Rule { conditions: vec![Condition { field, is, value: value.into(), to: String::new() }], ..rule(act) }
}
fn set(mode: Mode, rules: Vec<Rule>) -> RuleSet {
    RuleSet { name: "Essai".into(), mode, clash: Clash::Number, rules }
}
/// Contenus, sans regarder les noms ; les XMP à part.
fn contents(t: &Tree) -> BTreeSet<[u8; 32]> {
    t.iter().filter(|f| !f.0.ends_with(".xmp")).map(|f| *f.1.as_bytes()).collect()
}

#[test]
fn deplacer_sur_le_meme_disque_puis_annuler() {
    let mut b = Bench::new("meme");
    b.fill();
    let before = b.tree();
    // Un Mac ne distingue pas « rangé » et « Rangé », qui existe déjà ; Linux, si.
    let folder = if cfg!(target_os = "linux") { "Rangé" } else { "rangé" };
    let s = b.sim(set(Mode::First, vec![rule(Act::Move(to("A", folder)))]));
    assert_eq!(b.tree(), before, "simuler ne touche à rien");
    let t = s.totals();
    assert_eq!((s.lines.len(), t.moved, t.numbered), (3, 6, 1), "{s:#?}");
    let a = s.lines.iter().find(|l| l.from == "A/Vrac/a.jpg").unwrap();
    assert_eq!((a.to.as_str(), &a.status), ("A/Rangé/a-1.jpg", &Status::Numbered));
    let ids = b.ids();
    let op = b.apply(s);
    let after = b.tree();
    assert_eq!(contents(&after), contents(&before));
    assert_eq!(after.keys().map(String::as_str).filter(|k| k.starts_with("A/")).collect::<Vec<_>>(), ["A/Rangé/a-1.jpg", "A/Rangé/a.jpg", "A/Rangé/b.jpg", "A/Rangé/b.xmp", "A/Rangé/duo.RW2", "A/Rangé/duo.jpg", "A/Rangé/duo.xmp"]);
    // Mêmes photos, mêmes notes, aucune perdue ; le voisin déjà là a rejoint la bibliothèque.
    let now = b.ids();
    assert!(ids.iter().all(|i| now.contains(i)) && now.len() == 5);
    assert_eq!(b.e().library().get(b.id("duo.RW2")).unwrap().marks.rating, 4);
    assert!(b.e().undo().is_none(), "⌘Z demande d'abord");
    // Tout s'annule encore après une relance.
    b.open();
    b.calm();
    assert_eq!(b.e().operations()[0].state, OpState::Done);
    b.undo(op);
    assert_eq!(b.tree(), before);
    assert_eq!(b.e().operations().iter().find(|o| o.id == op).unwrap().state, OpState::Undone);
    assert!(b.e().undo_operation(op, false).is_err());
    assert!(ids.iter().all(|i| b.e().library().get(*i).is_some_and(|p| !p.missing)));
}

#[test]
fn vers_un_autre_disque() {
    let b = Bench::new("autre");
    b.fill();
    let before = b.tree();
    let ids = b.ids();
    let dates = |b: &Bench| ids.iter().map(|i| b.e().path(*i).unwrap().metadata().unwrap().modified().unwrap()).collect::<Vec<_>>();
    let old = dates(&b);
    let op = b.apply(b.sim(set(Mode::First, vec![rule(Act::Move(to("B", "Rangé/{année}/{mois}")))])));
    let after = b.tree();
    assert_eq!(contents(&after), contents(&before));
    assert!(!after.keys().any(|k| k.starts_with("A/Vrac")), "{after:#?}");
    assert_eq!(dates(&b), old, "la date suit");
    assert_eq!(std::fs::read_dir(&b.disks.bin).unwrap().count(), 6, "les originaux sont à la Corbeille");
    b.undo(op);
    assert_eq!(b.tree(), before);
    assert_eq!(dates(&b), old);
    let y = b.dir.join("B/Rangé");
    assert_eq!(std::fs::read_dir(y).unwrap().count(), 1, "les dossiers créés sont repartis");
}

#[test]
fn copies_marques_et_collections() {
    let b = Bench::new("tout");
    b.fill();
    let before = b.tree();
    let marks = |b: &Bench| b.e().library().visible().map(|p| (p.id, p.marks.clone())).collect::<BTreeMap<_, _>>();
    let old = marks(&b);
    let rules = vec![
        when(Subject::Rating, Test::Min, "4", Act::Copy(to("B", "Choix/2026"))),
        when(Subject::Extension, Test::Is, "rw2", Act::Collect { collection: "RAW".into() }),
        when(Subject::Name, Test::Is, "a", Act::Keyword { keyword: "Lieu|Paris".into() }),
        rule(Act::Color { color: "red".into() }),
        when(Subject::Name, Test::Is, "b", Act::Move(to("A", "Autre"))),
        rule(Act::Move(to("B", "Jamais"))),
    ];
    let mut s = set(Mode::All, rules);
    s.rules[5].enabled = false;
    let op = b.apply(b.sim(s));
    let t = b.tree();
    for f in ["A/Autre/b.jpg", "B/Choix/2026/b.jpg", "B/Choix/2026/duo.RW2", "B/Choix/2026/duo.xmp", "A/Vrac/duo.RW2"] {
        assert!(t.contains_key(f), "{f} : {t:#?}");
    }
    assert!(!b.dirs("B/Jamais"));
    {
        let lib = b.e().library();
        let c = lib.collections.values().find(|c| c.name == "RAW").unwrap().id;
        assert_eq!(lib.members[&c].len(), 2, "le JPEG suit son RAW");
        for p in lib.visible().filter(|p| old.contains_key(&p.id)) {
            assert_eq!(p.marks.label, Some(Label::Red));
        }
        assert_eq!(lib.visible().find(|p| p.name == "a.jpg").unwrap().marks.keywords, ["Lieu|Paris"]);
        assert_eq!(lib.visible().count(), 7, "les copies sont dans la bibliothèque");
    }
    // Une note posée depuis survit à l'annulation.
    let a = b.id("a.jpg");
    b.e().mark(&[a], &Change::Rating(5), false);
    b.calm();
    b.undo(op);
    let after = b.tree();
    let raw = |t: &Tree| t.iter().filter(|f| !f.0.ends_with(".xmp")).map(|(a, b)| (a.clone(), *b)).collect::<Tree>();
    assert_eq!(raw(&after), raw(&before));
    let now = marks(&b);
    for (id, m) in &old {
        assert_eq!(now[id], Marks { rating: if *id == a { 5 } else { m.rating }, ..m.clone() });
    }
    assert!(!b.e().library().collections.values().any(|c| c.name == "RAW") && !b.dirs("B/Choix") && now.len() == 4);
}

#[test]
fn conflits_attente_et_disque_plein() {
    let b = Bench::new("conflits");
    b.fill();
    let before = b.tree();
    let count = |s: &Sim| {
        let t = s.totals();
        (t.moved, t.waiting, t.blocked, t.unsorted, t.here)
    };
    let mut s = set(Mode::First, vec![rule(Act::Move(to("A", "Rangé")))]);
    s.clash = Clash::Stop;
    assert_eq!(count(&b.sim(s)), (5, 0, 1, 0, 0));
    // Un disque absent met la règle en attente ; le reste continue.
    let s = set(Mode::First, vec![when(Subject::Name, Test::Is, "a", Act::Move(to("Parti", "x"))), when(Subject::Name, Test::Is, "b", Act::Move(to("A", "Vrac")))]);
    assert_eq!(count(&b.sim(s)), (0, 1, 0, 1, 1));
    // Une variable sans valeur : non classée, avec la raison.
    let s = b.sim(set(Mode::First, vec![rule(Act::Move(to("A", "{objectif}")))]));
    assert_eq!(count(&s), (0, 0, 0, 3, 0));
    assert!(s.lines.iter().all(|l| l.file_date));
    assert!(b.e().apply_sort(Arc::new(s), false).is_err(), "rien à faire");
    *b.disks.free.lock().unwrap() = Some((64 << 20) + 100);
    assert_eq!(count(&b.sim(set(Mode::First, vec![rule(Act::Move(to("B", "x")))]))), (0, 0, 3, 0, 0));
    assert_eq!(count(&b.sim(set(Mode::First, vec![rule(Act::Move(to("A", "x")))]))).0, 6, "déplacer sur place ne prend pas de place");
    // Une photo changée depuis la simulation n'est pas touchée.
    *b.disks.free.lock().unwrap() = None;
    let s = b.sim(set(Mode::First, vec![rule(Act::Move(to("B", "x")))]));
    b.photo("A/Vrac/a.jpg", 200);
    b.apply(s);
    assert!(b.tree().contains_key("A/Vrac/a.jpg") && b.e().sort_state().unwrap().errors.len() == 1);
    let op = b.e().operations()[0].id;
    // Sans son disque, l'annulation attend.
    let all = std::mem::take(&mut *b.disks.list.lock().unwrap());
    b.disks.list.lock().unwrap().push(all[0].clone());
    b.wait("débranché", |e| e.library().visible().any(|p| e.path(p.id).is_none()));
    assert!(b.e().undo_operation(op, false).is_err());
    *b.disks.list.lock().unwrap() = all;
    b.wait("rebranché", |e| e.library().visible().all(|p| e.path(p.id).is_some()));
    b.undo(op);
    assert_eq!(b.tree().len(), before.len());
}

#[test]
fn choisir_un_dossier_a_la_main() {
    let b = Bench::new("main");
    b.fill();
    let before = b.tree();
    let list = vec![(vec![b.id("duo.jpg")], b.dir.join("B/Mariage/Église")), (vec![b.id("a.jpg")], b.dir.join("A/Rangé"))];
    let ask = SortAsk { name: "À la main".into(), photos: vec![b.id("duo.jpg"), b.id("a.jpg")], how: SortHow::Folders(list, Clash::Number) };
    let s = b.e().simulate(&ask).unwrap();
    assert_eq!((s.lines.len(), s.totals().moved), (2, 4), "le RAW et le XMP suivent : {s:#?}");
    let op = b.apply(s);
    assert!(b.tree().contains_key("B/Mariage/Église/duo.RW2") && b.tree().contains_key("A/Rangé/a-1.jpg"));
    b.undo(op);
    assert_eq!(b.tree(), before);
    assert!(!b.dirs("B/Mariage"));
}

#[test]
fn jeux_de_regles_en_toml() {
    let mut b = Bench::new("toml");
    let e = b.e();
    let text = r#"
name = "Rangement annuel"
mode = "all"

[[rule]]
name = "Grande sensibilité"
match = "any"
if = [{ field = "iso", is = "min", value = 3200 }, { field = "date", is = "between", value = "2026-06", to = "2026-08" }]
then = { do = "move", disk = "SSD", folder = "Photos/{année}/{boîtier}" }
"#;
    let s = shelfcraft_engine::parse_rules(text).unwrap();
    assert_eq!((s.mode, s.rules[0].enabled, s.rules[0].conditions[0].value.as_str()), (Mode::All, true, "3200"));
    let out = shelfcraft_engine::write_rules(&s).unwrap();
    assert!(out.contains("[[rule.if]]") && out.contains("Photos/{année}/{boîtier}"), "{out}");
    assert_eq!(shelfcraft_engine::parse_rules(&out).unwrap(), s);
    assert!(shelfcraft_engine::parse_rules("name = 'x'\n[[rule]]\nsi = 1").is_err());
    e.save_rule_set(None, s.clone()).unwrap();
    assert!(e.save_rule_set(None, RuleSet { name: "rangement ANNUEL".into(), ..s.clone() }).is_err());
    e.save_rule_set(Some("Rangement annuel"), RuleSet { name: "Projet".into(), ..s }).unwrap();
    let dir = b.dir.join("home").join("regles");
    let dir = if dir.exists() { dir } else { shelfcraft_core::settings::data_dir().join("regles") };
    std::fs::write(dir.join("casse.toml"), "name = ").unwrap();
    b.open();
    assert_eq!(b.e().rule_sets().iter().map(|s| s.name.clone()).collect::<Vec<_>>(), ["Projet"]);
    assert_eq!(b.e().broken_rules().len(), 1);
    b.e().save_rule_set(None, RuleSet { name: "Casse".into(), ..Default::default() }).unwrap();
    assert_eq!(std::fs::read_to_string(dir.join("casse.toml")).unwrap(), "name = ", "jamais remplacé");
    b.e().delete_rule_set("Projet").unwrap();
    assert_eq!(b.e().rule_sets().len(), 1);
}

// --- Coupure nette ------------------------------------------------------------------------------------

const STEP: &str = "SHELFCRAFT_ESSAI_COUPURE";

fn scenario(b: &Bench, name: &str) -> RuleSet {
    let _ = b;
    match name {
        "meme" => set(Mode::First, vec![rule(Act::Move(to("A", "Rangé/{année}")))]),
        "pris" => set(Mode::First, vec![rule(Act::Move(to("A", "Rangé")))]),
        "tout" => set(Mode::All, vec![when(Subject::Rating, Test::Min, "4", Act::Copy(to("B", "Choix"))), rule(Act::Color { color: "red".into() }), rule(Act::Move(to("B", "Rangé")))]),
        _ => set(Mode::First, vec![rule(Act::Move(to("B", "Rangé")))]),
    }
}

/// Lancé par `coupe_a_chaque_etape` dans un processus à part.
#[test]
#[ignore = "processus fils de coupe_a_chaque_etape"]
fn enfant() {
    let Ok(v) = std::env::var(STEP) else { return };
    let mut v = v.split('|');
    let (dir, name, k) = (PathBuf::from(v.next().unwrap()), v.next().unwrap(), v.next().unwrap().parse::<i64>().unwrap());
    if k >= 0 {
        // Premier passage : tout préparer, puis mourir au milieu, sans rien ranger ni fermer.
        let b = Bench::at(dir);
        b.fill();
        let shot: String = b.tree().iter().map(|(p, h)| format!("{p}\t{h}\n")).collect();
        std::fs::write(b.dir.join("avant.txt"), shot).unwrap();
        let s = Arc::new(b.sim(scenario(&b, name)));
        if name == "retour" {
            let op = b.apply(Arc::unwrap_or_clone(s));
            b.e().cut_after(k);
            b.e().undo_operation(op, false).unwrap();
        } else {
            b.e().cut_after(k);
            b.e().apply_sort(s, false).unwrap();
        }
        b.wait("coupure", |e| !e.sorting());
        let whole = b.e().sort_state().unwrap().phase == Phase::Done;
        std::fs::write(b.dir.join("fini.txt"), if whole { "oui" } else { "non" }).unwrap();
        std::process::abort();
    }
    // Second passage : rouvrir et vérifier.
    let b = Bench::at(dir);
    b.calm();
    let before: Tree = std::fs::read_to_string(b.dir.join("avant.txt")).unwrap().lines().map(|l| l.split_once('\t').unwrap()).map(|(p, h)| (p.to_string(), blake3::Hash::from_hex(h).unwrap())).collect();
    let t = b.tree();
    assert!(contents(&before).is_subset(&contents(&t)), "une photo a disparu : {t:#?}");
    assert!(!t.keys().any(|k| k.contains(".shelfcraft")), "reste un fichier temporaire : {t:#?}");
    let empty = blake3::hash(b"");
    assert!(!t.values().any(|h| *h == empty), "reste un nom réservé : {t:#?}");
    // Le RAW, son JPEG et leur XMP sont ensemble, partout.
    for f in t.keys().filter(|k| k.contains("duo") && !k.ends_with(".jpg.xmp")) {
        let stem = f.rsplit_once('.').unwrap().0;
        for e in ["RW2", "jpg", "xmp"] {
            assert!(t.contains_key(&format!("{stem}.{e}")), "groupe séparé : {t:#?}");
        }
    }
    assert!(b.e().library().visible().all(|p| !p.missing), "{:#?}", b.e().library().visible().collect::<Vec<_>>());
    let op = b.e().operations().into_iter().find(|o| o.undoes.is_none());
    if let Some(o) = op.filter(|o| o.state != OpState::Undone) {
        b.undo(o.id);
    }
    let raw = |t: Tree| t.into_iter().filter(|f| !f.0.ends_with(".xmp")).collect::<Tree>();
    // Un XMP né d'une couleur reste, vidé d'elle : l'app n'en supprime pas.
    let now = b.tree();
    assert!(before.keys().all(|k| now.contains_key(k)), "{now:#?}");
    assert_eq!(raw(now), raw(before));
    let lib = b.e().library();
    assert_eq!(lib.visible().find(|p| p.name == "duo.RW2").unwrap().marks.rating, 4);
    assert!(lib.visible().all(|p| p.marks.label.is_none()));
}

#[test]
fn coupe_a_chaque_etape() {
    let base = std::env::temp_dir().canonicalize().unwrap().join(format!("shelfcraft-coupe-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let run = |dir: &Path, name: &str, k: i64| {
        let o = Command::new(std::env::current_exe().unwrap()).args(["--exact", "enfant", "--ignored", "--nocapture"]).env(STEP, format!("{}|{name}|{k}", dir.display())).output().unwrap();
        (o.status.success(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    // Chaque scénario dans son fil : chaque processus a son propre dossier.
    let names = ["meme", "pris", "autre", "tout", "retour"];
    // Deux files par scénario, une étape sur deux chacune.
    std::thread::scope(|s| {
        for (name, first) in names.iter().flat_map(|n| [(*n, 0), (*n, 1)]) {
            let (base, run) = (&base, &run);
            s.spawn(move || {
                for k in (first..200).step_by(2) {
                    let dir = base.join(format!("{name}-{k}"));
                    std::fs::create_dir_all(&dir).unwrap();
                    let (_, log) = run(&dir, name, k);
                    let end = std::fs::read_to_string(dir.join("fini.txt")).unwrap_or_else(|_| panic!("{name}, étape {k} : {log}"));
                    let (ok, log) = run(&dir, name, -1);
                    assert!(ok, "{name}, coupé à l'étape {k} : {log}");
                    if end == "oui" {
                        assert!(k > 4, "{name} : trop peu d'étapes ({k})");
                        eprintln!("{name} : {k} coupures");
                        return;
                    }
                }
                panic!("{name} ne finit jamais");
            });
        }
    });
    let _ = std::fs::remove_dir_all(&base);
}

/// Mesure : `cargo test --release -p shelfcraft-engine --test rangement cent_mille -- --ignored --nocapture`.
#[test]
#[ignore = "mesure, à lancer en version optimisée"]
fn cent_mille_a_simuler() {
    let b = Bench::new("cent-mille");
    for d in 0..100 {
        let dir = b.dir.join(format!("A/Vrac/{d:03}"));
        std::fs::create_dir_all(&dir).unwrap();
        (0..1000).for_each(|k| std::fs::write(dir.join(format!("IMG_{k:04}.jpg")), [d as u8, k as u8]).unwrap());
    }
    b.e().add_source(&b.dir.join("A/Vrac"), true).unwrap();
    let t = Instant::now();
    while b.e().library().visible().count() < 100_000 || b.e().progress().is_some() {
        assert!(t.elapsed() < Duration::from_secs(120));
        std::thread::sleep(Duration::from_millis(100));
    }
    let to = |f: &str| Place { disk: "A".into(), disk_id: "id-A".into(), folder: f.into() };
    let mut rules: Vec<Rule> = (0..9).map(|k| Rule { enabled: true, conditions: vec![Condition { field: Subject::Name, is: Test::Contains, value: format!("_{k}9"), to: String::new() }], act: Act::Move(to(&format!("Choix {k}/{{année}}"))), ..Default::default() }).collect();
    rules.push(Rule { enabled: true, act: Act::Move(to("Tout/{année}/{mois}")), ..Default::default() });
    let photos: Vec<_> = b.e().library().visible().map(|p| p.id).collect();
    let ask = SortAsk { name: "x".into(), photos, how: SortHow::Rules(RuleSet { name: "x".into(), rules, ..Default::default() }) };
    for _ in 0..3 {
        let t = Instant::now();
        let sim = b.e().simulate(&ask).unwrap();
        println!("simulation de {} photos par 10 règles : {:?}", sim.lines.len(), t.elapsed());
    }
}
