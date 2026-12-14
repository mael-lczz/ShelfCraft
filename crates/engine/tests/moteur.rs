//! Le moteur de bout en bout, sur de vrais fichiers. Chaque test vérifie à la fin que les photos
//! n'ont changé ni de contenu ni de date.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use shelfcraft_core::settings::{HOME_VAR, XmpMode};
use shelfcraft_core::*;
use shelfcraft_engine::{Change, Engine, Loaded, Options};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

/// Des disques qu'on branche et débranche.
struct Disks(Mutex<Vec<Volume>>);

impl Platform for Disks {
    fn volumes(&self) -> Vec<Volume> {
        self.0.lock().unwrap().clone()
    }
    fn decode_heic(&self, _: &Path, _: u32) -> Result<Pixels, String> {
        Err("non".into())
    }
}

/// L'emplacement de l'app est une variable du processus : un test à la fois.
static ONE: Mutex<()> = Mutex::new(());

struct Bench {
    dir: PathBuf,
    disks: Arc<Disks>,
    engine: Option<Engine>,
    options: Options,
    _one: MutexGuard<'static, ()>,
}

fn volume(uuid: &str, mount: &Path) -> Volume {
    Volume { uuid: uuid.into(), name: uuid.into(), mount: mount.into(), removable: true }
}

impl Bench {
    fn new(name: &str) -> Bench {
        let one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        let dir = std::env::temp_dir().canonicalize().unwrap().join(format!("shelfcraft-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for d in ["home", "disque/Photos", "ailleurs"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        // SAFETY: le verrou garantit qu'aucun autre test ne lit l'environnement.
        unsafe { std::env::set_var(HOME_VAR, dir.join("home")) };
        let disks = Arc::new(Disks(Mutex::new(vec![volume("A", &dir.join("disque"))])));
        let mut b = Bench { dir, disks, engine: None, options: Options { xmp: XmpMode::Auto, french_labels: false, cache_mb: 1000 }, _one: one };
        b.open();
        b
    }
    fn open(&mut self) {
        self.engine = None;
        self.engine = Some(Engine::open(self.disks.clone(), self.options, || {}).map_err(|e| e.to_string()).unwrap());
    }
    fn e(&self) -> &Engine {
        self.engine.as_ref().unwrap()
    }
    fn photos(&self) -> PathBuf {
        self.dir.join("disque/Photos")
    }
    fn jpeg(&self, rel: &str, seed: u8) -> PathBuf {
        let p = self.photos().join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        image::RgbImage::from_fn(640, 480, |x, y| image::Rgb([x as u8 ^ seed, y as u8, seed])).save(&p).unwrap();
        p
    }
    fn wait(&self, what: &str, ok: impl Fn(&Engine) -> bool) {
        let t = Instant::now();
        while !ok(self.e()) {
            assert!(t.elapsed() < Duration::from_secs(12), "trop long : {what}\n{:#?}", self.e().library().all());
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    fn indexed(&self, n: usize) {
        self.wait("indexation", |e| e.progress().is_none() && e.library().visible().filter(|p| p.ready).count() == n);
    }
    fn id(&self, name: &str) -> PhotoId {
        self.e().library().visible().find(|p| p.name == name).unwrap_or_else(|| panic!("{name} absente")).id
    }
    fn photo(&self, name: &str) -> Photo {
        self.e().library().get(self.id(name)).unwrap().clone()
    }
    fn saved(&self) {
        self.wait("XMP", |e| e.library().all().iter().all(|p| !p.unsaved));
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        self.engine = None;
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Contenu et date de toutes les photos d'un dossier (tout sauf les XMP).
fn originals(dir: &Path) -> BTreeMap<PathBuf, (blake3::Hash, SystemTime)> {
    let mut out = BTreeMap::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                todo.push(p);
            } else if p.extension().is_none_or(|x| x != "xmp") {
                out.insert(p.clone(), (blake3::hash(&std::fs::read(&p).unwrap()), e.metadata().unwrap().modified().unwrap()));
            }
        }
    }
    out
}

#[test]
fn originaux_intacts_et_etapes_annulables() {
    let mut b = Bench::new("intacts");
    for k in 0..6 {
        b.jpeg(&format!("a/p{k}.jpg"), k * 40);
    }
    let p = b.photos();
    std::fs::write(p.join("cassée.jpg"), b"\xff\xd8 pas vraiment une image").unwrap();
    std::fs::write(p.join("vide.RW2"), b"").unwrap();
    image::RgbImage::from_pixel(300, 200, image::Rgb([9, 80, 200])).save(p.join("t.tif")).unwrap();
    image::RgbImage::from_pixel(300, 200, image::Rgb([200, 80, 9])).save(p.join("n.png")).unwrap();
    std::fs::write(p.join("notes.txt"), "rien à voir").unwrap();
    let before = originals(&p);

    b.e().add_source(&p, false).unwrap();
    assert!(b.e().add_source(&p.join("a"), false).is_err(), "déjà suivi");
    b.indexed(10);
    for n in ["cassée.jpg", "vide.RW2"] {
        assert!(b.photo(n).error.is_some(), "{n} doit avoir une erreur lisible");
    }
    let t = b.photo("t.tif");
    assert_eq!((t.error.clone(), t.shot.width, t.shot.height), (None, 300, 200));

    let all: Vec<PhotoId> = b.e().library().visible().map(|p| p.id).collect();
    let one = [b.id("p1.jpg")];
    assert_eq!(b.e().mark(&all, &Change::Rating(4), false), 10);
    b.e().mark(&one, &Change::Flag(Flag::Reject), false);
    b.e().mark(&one, &Change::Label(Some(Label::Purple)), false);
    b.e().mark(&one, &Change::Rotate(true), false);
    b.e().mark(&all, &Change::AddKeywords(vec!["Lieu|Paris".into()]), true);
    b.saved();
    assert_eq!(std::fs::read_dir(p.join("a")).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "xmp")).count(), 6);
    let m = b.photo("p1.jpg").marks;
    assert_eq!(m, Marks { rating: 4, flag: Flag::Reject, label: Some(Label::Purple), orientation: Some(6.into()), keywords: vec!["Lieu|Paris".into()] });
    let x = shelfcraft_media::xmp::parse(&std::fs::read(p.join("a/p1.xmp")).unwrap()).unwrap();
    assert_eq!(x, m);

    // Tout annuler, puis tout rétablir.
    assert!(b.e().undo_agent().is_ok());
    assert!(b.e().undo_agent().is_err(), "la dernière étape n'est pas d'un agent");
    for _ in 0..4 {
        b.e().undo().unwrap();
    }
    assert!(b.e().library().visible().all(|p| p.marks == Marks::default()));
    b.saved();
    assert_eq!(shelfcraft_media::xmp::parse(&std::fs::read(p.join("a/p1.xmp")).unwrap()).unwrap(), Marks::default());
    for _ in 0..5 {
        b.e().redo().unwrap();
    }
    assert!(b.e().redo().is_none());
    assert_eq!(b.photo("p1.jpg").marks, m);
    // La source elle-même s'annule.
    let s = b.e().library().sources[0].id;
    b.e().remove_source(s);
    assert_eq!(b.e().library().visible().count(), 0);
    b.e().undo().unwrap();
    assert_eq!(b.e().library().visible().count(), 10);
    b.saved();

    // Relancer retrouve tout.
    b.open();
    b.wait("relance", |e| e.progress().is_none());
    assert_eq!(b.photo("p1.jpg").marks, m);
    assert_eq!(b.e().library().visible().filter(|p| p.ready).count(), 10);

    // Cache effacé : la vignette revient.
    std::fs::remove_dir_all(b.dir.join("home/cache")).unwrap();
    b.e().request(vec![(one[0], 4000)], vec![one[0]], HashSet::from(one));
    let mut got = 0;
    let t = Instant::now();
    while got < 2 && t.elapsed() < Duration::from_secs(5) {
        for l in b.e().loaded() {
            match l {
                Loaded::Thumb(_, r) => assert_eq!(r.unwrap().w, 512),
                Loaded::Large(_, _, r) => assert_eq!(r.unwrap().w, 640),
            }
            got += 1;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(got, 2);
    assert!(b.dir.join("home/cache").exists());
    assert_eq!(originals(&p), before);
}

#[test]
fn une_autre_app_modifie_le_xmp() {
    let mut b = Bench::new("xmp");
    b.options.xmp = XmpMode::Manual;
    b.open();
    let p = b.photos();
    b.jpeg("p.jpg", 1);
    let before = originals(&p);
    let write = |m: &Marks| {
        let old = std::fs::read(p.join("p.xmp")).ok();
        std::fs::write(p.join("p.xmp"), shelfcraft_media::xmp::update(old.as_deref(), m, false, "").unwrap()).unwrap();
    };
    write(&Marks { rating: 2, keywords: vec!["mer".into()], ..Default::default() });
    b.e().add_source(&p, false).unwrap();
    b.indexed(1);
    assert_eq!(b.photo("p.jpg").marks.rating, 2);
    // L'autre app change la note et ajoute un mot ; nous, la couleur et un autre mot, pas encore écrits.
    let id = [b.id("p.jpg")];
    b.e().mark(&id, &Change::Label(Some(Label::Red)), false);
    b.e().mark(&id, &Change::AddKeywords(vec!["soir".into()]), false);
    write(&Marks { rating: 5, keywords: vec!["bateau".into(), "mer".into()], ..Default::default() });
    let want = Marks { rating: 5, label: Some(Label::Red), keywords: vec!["bateau".into(), "mer".into(), "soir".into()], ..Default::default() };
    b.wait("relecture", |e| e.library().get(id[0]).unwrap().marks == want);
    assert!(b.photo("p.jpg").unsaved, "en mode manuel, rien n'est écrit sans demande");
    assert_eq!(shelfcraft_media::xmp::parse(&std::fs::read(p.join("p.xmp")).unwrap()).unwrap().label, None);
    b.e().save_metadata();
    b.saved();
    assert_eq!(shelfcraft_media::xmp::parse(&std::fs::read(p.join("p.xmp")).unwrap()).unwrap(), want);
    // Un XMP illisible n'est jamais remplacé.
    std::fs::write(p.join("p.xmp"), "<cassé").unwrap();
    b.wait("erreur", |e| e.library().get(id[0]).unwrap().xmp_error.is_some());
    b.e().mark(&id, &Change::Rating(1), false);
    b.e().save_metadata_now();
    assert_eq!(std::fs::read(p.join("p.xmp")).unwrap(), "<cassé".as_bytes());
    let p1 = b.photo("p.jpg");
    assert!(p1.unsaved && p1.marks.rating == 1);
    assert_eq!(originals(&p), before);
}

#[test]
fn raw_et_jpeg_du_meme_nom() {
    let b = Bench::new("paire");
    let p = b.photos();
    b.jpeg("IMG_1.JPG", 3);
    std::fs::write(p.join("IMG_1.CR3"), b"faux raw").unwrap();
    b.e().add_source(&p, false).unwrap();
    b.indexed(2);
    b.e().mark(&[b.id("IMG_1.JPG")], &Change::Rating(1), false);
    b.e().mark(&[b.id("IMG_1.CR3")], &Change::Rating(5), false);
    b.saved();
    let rating = |n: &str| shelfcraft_media::xmp::parse(&std::fs::read(p.join(n)).unwrap()).unwrap().rating;
    assert_eq!((rating("IMG_1.xmp"), rating("IMG_1.JPG.xmp")), (5, 1));
}

#[test]
fn fichiers_deplaces_et_manquants() {
    let b = Bench::new("deplaces");
    let p = b.photos();
    for k in 0..4 {
        b.jpeg(&format!("été/p{k}.jpg"), k * 50);
    }
    let before: Vec<_> = originals(&p).into_values().collect();
    b.e().add_source(&p, false).unwrap();
    b.indexed(4);
    let ids: Vec<PhotoId> = (0..4).map(|k| b.id(&format!("p{k}.jpg"))).collect();
    b.e().mark(&ids, &Change::Rating(3), false);
    b.saved();
    // Un fichier renommé, puis le dossier entier.
    std::fs::rename(p.join("été/p0.jpg"), p.join("été/renommée.jpg")).unwrap();
    b.wait("renommage", |e| e.library().get(ids[0]).unwrap().name == "renommée.jpg");
    std::fs::rename(p.join("été"), p.join("hiver")).unwrap();
    b.wait("dossier", |e| ids.iter().all(|i| e.path(*i).is_some_and(|x| x.starts_with(p.join("hiver"))) && !e.library().get(*i).unwrap().missing));
    b.wait("calme", |e| e.progress().is_none());
    assert_eq!(b.e().library().all().len(), 4, "aucun doublon");
    assert!(b.e().library().all().iter().all(|p| p.marks.rating == 3));
    // Une copie n'est pas un déplacement.
    std::fs::copy(p.join("hiver/p1.jpg"), p.join("copie.jpg")).unwrap();
    b.indexed(5);
    assert_eq!(b.photo("p1.jpg").id, ids[1]);
    std::fs::remove_file(p.join("copie.jpg")).unwrap();
    b.wait("copie retirée", |e| e.library().all().iter().any(|p| p.missing));
    assert_eq!(b.e().forget_missing(&[ids[1], b.id("copie.jpg")]), 1, "seules les manquantes s'oublient");
    // Déplacé hors de la bibliothèque : manquant, puis retrouvé avec « Localiser le dossier ».
    std::fs::rename(p.join("hiver"), b.dir.join("disque/Archive")).unwrap();
    b.wait("manquantes", |e| e.library().all().iter().all(|p| p.missing));
    let f = b.photo("p2.jpg").folder;
    b.e().locate(f, &b.dir.join("disque/Archive")).unwrap();
    b.wait("retrouvées", |e| ids.iter().all(|i| !e.library().get(*i).unwrap().missing));
    assert_eq!(b.photo("p2.jpg").marks.rating, 3);
    assert_eq!(b.e().library().all().len(), 4);
    let sort = |mut v: Vec<(blake3::Hash, SystemTime)>| {
        v.sort_by_key(|x| x.0.to_hex().to_string());
        v
    };
    assert_eq!(sort(originals(&b.dir.join("disque/Archive")).into_values().collect()), sort(before));
}

#[test]
fn disque_debranche_puis_rebranche_ailleurs() {
    let b = Bench::new("disque");
    let p = b.photos();
    b.jpeg("a.jpg", 10);
    b.jpeg("b.jpg", 90);
    let before: Vec<_> = originals(&p).into_values().collect();
    b.e().add_source(&p, false).unwrap();
    b.indexed(2);
    let id = b.id("a.jpg");
    // Débranché : le point de montage disparaît.
    let away = b.dir.join("ailleurs/tiroir");
    std::fs::rename(b.dir.join("disque"), &away).unwrap();
    b.disks.0.lock().unwrap().clear();
    b.wait("hors ligne", |e| e.path(id).is_none());
    std::thread::sleep(Duration::from_millis(900));
    let a = b.photo("a.jpg");
    assert!(!a.missing && b.e().library().is_offline(&a), "hors ligne, pas manquante");
    // Les vignettes restent visibles ; une note attend.
    b.e().request(vec![], vec![id], HashSet::from([id]));
    let t = Instant::now();
    let thumb = loop {
        if let Some(l) = b.e().loaded().pop() {
            break l;
        }
        assert!(t.elapsed() < Duration::from_secs(5));
    };
    assert!(matches!(thumb, Loaded::Thumb(_, Ok(_))), "{thumb:?}");
    b.e().mark(&[id], &Change::Rating(5), false);
    std::thread::sleep(Duration::from_millis(900));
    assert!(b.photo("a.jpg").unsaved);
    // Rebranché sous un autre nom.
    let new = b.dir.join("ailleurs/Disque 1");
    std::fs::rename(&away, &new).unwrap();
    b.disks.0.lock().unwrap().push(volume("A", &new));
    b.wait("retour", |e| e.path(id) == Some(new.join("Photos/a.jpg")));
    b.saved();
    assert_eq!(shelfcraft_media::xmp::parse(&std::fs::read(new.join("Photos/a.xmp")).unwrap()).unwrap().rating, 5);
    assert_eq!(b.e().library().all().len(), 2);
    // La veille suit le nouveau point de montage.
    std::fs::remove_file(new.join("Photos/b.jpg")).unwrap();
    b.wait("veille", |e| e.library().all().iter().any(|p| p.missing && p.name == "b.jpg"));
    assert_eq!(before.len(), 2);
    assert_eq!(originals(&new).into_values().next().unwrap(), before[0]);
}
