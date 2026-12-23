//! Le moteur de bout en bout, sur de vrais fichiers. Chaque test vérifie à la fin que les photos
//! n'ont changé ni de contenu ni de date.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use shelfcraft_core::settings::{HOME_VAR, XmpMode};
use shelfcraft_core::*;
use shelfcraft_engine::{Ask, Browse, Change, Engine, Loaded, Options, Phase};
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
    Volume { uuid: uuid.into(), name: uuid.into(), mount: mount.into(), removable: true, read_only: false }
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
        let mut b = Bench { dir, disks, engine: None, options: Options { xmp: XmpMode::Auto, french_labels: false, cache_mb: 1000, access: Access::Full, backups: 3 }, _one: one };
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

// --- Import --------------------------------------------------------------------------------------

/// Branche une carte d'appareil photo : `DCIM/100CANON` et `DCIM/101_PANA`.
fn card(b: &Bench) -> PathBuf {
    let c = b.dir.join("carte");
    for d in ["DCIM/100CANON", "DCIM/101_PANA", "PRIVATE"] {
        std::fs::create_dir_all(c.join(d)).unwrap();
    }
    let jpeg = |rel: &str, seed: u8| image::RgbImage::from_fn(640, 480, |x, y| image::Rgb([x as u8 ^ seed, y as u8, seed])).save(c.join(rel)).unwrap();
    jpeg("DCIM/100CANON/IMG_0001.JPG", 1);
    std::fs::write(c.join("DCIM/100CANON/IMG_0001.CR3"), b"faux raw de la paire").unwrap();
    std::fs::write(c.join("DCIM/100CANON/IMG_0001.xmp"), shelfcraft_media::xmp::update(None, &Marks { rating: 5, ..Default::default() }, false, "CR3").unwrap()).unwrap();
    std::fs::write(c.join("DCIM/100CANON/IMG_0001.JPG.xmp"), shelfcraft_media::xmp::update(None, &Marks { rating: 2, ..Default::default() }, false, "").unwrap()).unwrap();
    jpeg("DCIM/100CANON/IMG_0002.JPG", 2);
    // Un autre dossier, un compteur reparti à zéro.
    jpeg("DCIM/101_PANA/IMG_0001.JPG", 3);
    std::fs::write(c.join("DCIM/101_PANA/P1.MP4"), b"video").unwrap();
    std::fs::write(c.join("PRIVATE/x.jpg"), b"pas dans DCIM").unwrap();
    let day = SystemTime::UNIX_EPOCH + Duration::from_secs(1_765_584_000 + 3600);
    for (k, f) in ["100CANON/IMG_0001.JPG", "100CANON/IMG_0001.CR3", "100CANON/IMG_0002.JPG", "101_PANA/IMG_0001.JPG"].iter().enumerate() {
        std::fs::File::options().write(true).open(c.join("DCIM").join(f)).unwrap().set_modified(day + Duration::from_secs(if k < 2 { 0 } else { 86_400 * (k as u64 - 1) })).unwrap();
    }
    b.disks.0.lock().unwrap().push(volume("CARTE", &c));
    c
}

fn read(b: &Bench, root: &Path) -> Arc<Browse> {
    let x = b.e().browse(root).unwrap();
    b.wait("lecture", |_| x.shelf().done());
    x
}
fn ids(x: &Browse, ok: impl Fn(&shelfcraft_engine::Item) -> bool) -> HashSet<PhotoId> {
    x.shelf().items.iter().filter(|p| ok(p)).map(|p| p.id).collect()
}
fn finish(b: &Bench) -> shelfcraft_engine::ImportState {
    b.wait("import", |e| !e.importing());
    b.e().import_state().unwrap()
}
fn names(d: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(d).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).collect();
    v.sort();
    v
}
fn rating(p: PathBuf) -> u8 {
    shelfcraft_media::xmp::parse(&std::fs::read(p).unwrap()).unwrap().rating
}

#[test]
fn import_d_une_carte() {
    let mut b = Bench::new("import");
    let c = card(&b);
    b.wait("carte vue", |e| e.plugged().iter().any(|m| m.card));
    assert_eq!(b.e().arrivals().len(), 1);
    assert!(b.e().arrivals().is_empty());
    let before = originals(&c);
    let x = read(&b, &c);
    {
        let s = x.shelf();
        assert_eq!((s.items.len(), s.videos), (4, 1), "seulement DCIM, sans les vidéos");
        assert!(s.items.iter().all(|p| !p.known && p.id < 0 && p.print != 0));
        let own = |n: &str| s.items.iter().find(|p| p.name == n && p.dir.ends_with("100CANON")).unwrap().xmp.clone();
        assert_eq!((own("IMG_0001.CR3"), own("IMG_0001.JPG")), (vec!["IMG_0001.xmp".to_string()], vec!["IMG_0001.JPG.xmp".to_string()]));
    }
    // Vignettes avant l'import.
    let one = x.shelf().items.iter().find(|p| p.name == "IMG_0002.JPG").unwrap().id;
    x.want(vec![one]);
    let t = Instant::now();
    while !b.e().loaded().iter().any(|l| matches!(l, Loaded::Thumb(i, Ok(_)) if *i == one)) {
        assert!(t.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(10));
    }

    // Un fichier de même nom attend déjà à l'arrivée : il ne doit ni être écrasé, ni former une paire.
    let dest = b.dir.join("disque/Import");
    std::fs::create_dir_all(dest.join("2025/2025-12-13")).unwrap();
    std::fs::write(dest.join("2025/2025-12-13/img_0001.png"), b"deja la").unwrap();
    let o = ImportOptions { dest: dest.clone(), folders: "{année}/{année}-{mois}-{jour}".into(), keywords: vec!["Lieu|Mer".into()], ..Default::default() };
    let plan = b.e().plan(&x.pick(&ids(&x, |_| true)), &o).unwrap();
    assert_eq!((plan.photos, plan.groups.len(), plan.clashes), (4, 3, 1));
    assert!(!dest.join("2025/2025-12-14").exists(), "le plan n'écrit rien");
    b.e().start_import(Ask::new(&x, &ids(&x, |_| true), o.clone(), false)).unwrap();
    assert!(b.e().start_import(Ask::new(&x, &ids(&x, |_| true), o.clone(), false)).is_err() || !b.e().importing(), "un seul à la fois");
    let s = finish(&b);
    assert_eq!((s.phase, s.done, s.errors.len(), s.message.clone()), (Phase::Done, 4, 0, None));
    assert_eq!(s.bytes_done, s.bytes);
    let day = dest.join("2025/2025-12-13");
    assert_eq!(std::fs::read(day.join("img_0001.png")).unwrap(), b"deja la");
    for f in ["IMG_0001-2.CR3", "IMG_0001-2.JPG", "IMG_0001-2.xmp", "IMG_0001-2.JPG.xmp"] {
        assert!(day.join(f).exists(), "{f} : {:?}", names(&day));
    }
    // Contenu et date identiques à ceux de la carte, et la carte n'a pas bougé.
    let copy = originals(&dest);
    for (from, to) in [("100CANON/IMG_0001.CR3", "2025-12-13/IMG_0001-2.CR3"), ("100CANON/IMG_0002.JPG", "2025-12-14/IMG_0002.JPG"), ("101_PANA/IMG_0001.JPG", "2025-12-15/IMG_0001.JPG")] {
        assert_eq!(copy[&dest.join("2025").join(to)], before[&c.join("DCIM").join(from)], "{from}");
    }
    assert_eq!(originals(&c), before);
    assert_eq!(names(&c.join("DCIM/100CANON")).len(), 5, "rien n'est écrit sur la carte");

    // Dans la bibliothèque : notes des XMP copiés, mots-clés, collection.
    b.indexed(5);
    b.saved();
    assert_eq!((rating(day.join("IMG_0001-2.xmp")), rating(day.join("IMG_0001-2.JPG.xmp"))), (5, 2));
    let recent = b.e().library().view(&Scope::Recent, &Filter::default(), Sort::default());
    assert_eq!((recent.len(), b.e().library().view(&Scope::Import(s.id), &Filter::default(), Sort::default()).len()), (4, 4));
    let raw = b.photo("IMG_0001-2.CR3").marks;
    assert_eq!((raw.rating, raw.keywords.as_slice()), (5, ["Lieu|Mer".to_string()].as_slice()));
    assert!(b.photo("img_0001.png").marks.keywords.is_empty(), "seulement les photos importées");
    b.e().undo().unwrap();
    assert!(recent.iter().all(|i| b.e().library().get(*i).unwrap().marks.keywords.is_empty()));
    assert_eq!(b.photo("IMG_0001-2.CR3").marks.rating, 5);

    // Tout est reconnu, même une photo jetée depuis ; et le journal survit à la relance.
    std::fs::remove_file(dest.join("2025/2025-12-14/IMG_0002.JPG")).unwrap();
    b.wait("manquante", |e| e.library().all().iter().any(|p| p.missing));
    let gone = b.id("IMG_0002.JPG");
    b.e().forget_missing(&[gone]);
    x.cancel();
    b.open();
    let x = read(&b, &c);
    assert!(x.shelf().items.iter().all(|p| p.known));
    let i = b.e().library().imports.values().next().unwrap().clone();
    assert_eq!((i.photos, i.volume.as_str(), i.mode), (4, "CARTE", ImportMode::Copy));
    assert_eq!(b.e().library().view(&Scope::Recent, &Filter::default(), Sort::default()).len(), 3);
}

#[test]
fn import_renomme_et_refuse() {
    let b = Bench::new("renomme");
    let c = card(&b);
    let before = originals(&c);
    let x = read(&b, &c);
    let all = ids(&x, |_| true);
    let dest = b.photos();
    let go = |o: ImportOptions, ids: &HashSet<PhotoId>| b.e().start_import(Ask::new(&x, ids, o, false));
    let o = ImportOptions { dest: dest.clone(), rename: Some("{projet}_{compteur:3}".into()), project: "Été".into(), first: 8, ..Default::default() };
    assert!(go(ImportOptions { dest: PathBuf::new(), ..o.clone() }, &all).is_err());
    assert!(go(ImportOptions { dest: c.clone(), ..o.clone() }, &all).is_err(), "jamais sur la carte");
    assert!(go(ImportOptions { dest: b.dir.join("nulle part"), ..o.clone() }, &all).is_err());
    assert!(go(ImportOptions { rename: Some("{truc}".into()), ..o.clone() }, &all).is_err());
    assert!(go(o.clone(), &HashSet::new()).is_err());
    assert!(b.e().plan(&x.pick(&all), &ImportOptions { rename: Some(" ".into()), ..o.clone() }).is_err());
    // Un modèle qui donne le même nom à tout le monde : rien n'est perdu.
    let same = b.e().plan(&x.pick(&all), &ImportOptions { rename: Some("photo".into()), ..o.clone() }).unwrap();
    assert_eq!((same.clashes, same.groups.iter().map(|g| g.stem.as_str()).collect::<Vec<_>>()), (2, vec!["photo", "photo-2", "photo-3"]));
    go(o, &all).unwrap();
    assert_eq!(finish(&b).phase, Phase::Done);
    // Le RAW, son JPEG et leurs XMP partagent le même nom.
    assert_eq!(names(&dest), ["Été_008.CR3", "Été_008.JPG", "Été_008.JPG.xmp", "Été_008.xmp", "Été_009.JPG", "Été_010.JPG"]);
    // Seul le JPEG d'une paire : il ne prend pas le XMP du RAW.
    let jpeg = ids(&x, |p| p.name == "IMG_0001.JPG" && p.dir.ends_with("100CANON"));
    let alone = b.dir.join("ailleurs");
    b.disks.0.lock().unwrap().push(volume("B", &alone));
    go(ImportOptions { dest: alone.clone(), ..Default::default() }, &jpeg).unwrap();
    finish(&b);
    assert_eq!(names(&alone), ["IMG_0001.JPG", "IMG_0001.JPG.xmp"]);
    assert_eq!(originals(&c), before);
}

#[test]
fn import_interrompu() {
    let b = Bench::new("interrompu");
    let c = b.dir.join("carte");
    std::fs::create_dir_all(c.join("DCIM")).unwrap();
    for k in 0..40u32 {
        std::fs::write(c.join(format!("DCIM/P{k:03}.RW2")), vec![k as u8; 3 << 20]).unwrap();
    }
    b.disks.0.lock().unwrap().push(volume("CARTE", &c));
    let before = originals(&c);
    let x = read(&b, &c);
    let dest = b.photos();
    let o = ImportOptions { dest: dest.clone(), ..Default::default() };
    b.e().start_import(Ask::new(&x, &ids(&x, |_| true), o.clone(), false)).unwrap();
    b.wait("début", |e| e.import_state().unwrap().done >= 3);
    b.e().cancel_import();
    let s = finish(&b);
    assert_eq!(s.phase, Phase::Stopped);
    assert!(s.done < 40);
    let full = |d: &Path| {
        for n in names(d) {
            assert_eq!(std::fs::read(d.join(&n)).unwrap(), std::fs::read(c.join("DCIM").join(&n)).unwrap(), "{n} est complet");
        }
    };
    full(&dest);
    assert_eq!(names(&dest).len(), s.done);
    x.cancel();
    // La suite : ce qui manque seulement, malgré la carte retirée en cours de route.
    let x = read(&b, &c);
    let rest = ids(&x, |p| !p.known);
    assert_eq!(rest.len(), 40 - s.done);
    let n = s.done;
    b.e().start_import(Ask::new(&x, &rest, o, false)).unwrap();
    b.wait("reprise", |e| e.import_state().unwrap().done >= 2);
    std::fs::rename(&c, b.dir.join("retiree")).unwrap();
    let s = finish(&b);
    if s.done < rest.len() {
        assert!(s.phase == Phase::Stopped && s.message.is_some(), "{s:?}");
    }
    std::fs::rename(b.dir.join("retiree"), &c).unwrap();
    full(&dest);
    assert_eq!(names(&dest).len(), n + s.done);
    assert_eq!(originals(&c), before);
}

#[test]
fn indexer_sur_place() {
    let b = Bench::new("sur-place");
    let c = card(&b);
    let before = originals(&c);
    let x = read(&b, &c);
    let o = ImportOptions { mode: ImportMode::Index, keywords: vec!["disque".into()], ..Default::default() };
    b.e().start_import(Ask::new(&x, &HashSet::new(), o, false)).unwrap();
    let s = finish(&b);
    assert_eq!((s.phase, s.done), (Phase::Done, 5));
    b.indexed(5);
    b.saved();
    assert!(b.e().library().visible().all(|p| p.marks.keywords == ["disque"]));
    assert_eq!(originals(&c), before);
}

#[test]
fn collections_piles_et_recherche() {
    let mut b = Bench::new("collections");
    let p = b.photos();
    for k in 0..5 {
        b.jpeg(&format!("Été 2026/p{k}.jpg"), k * 40);
    }
    b.jpeg("IMG_1.JPG", 3);
    std::fs::write(p.join("IMG_1.CR3"), b"faux raw").unwrap();
    let before = originals(&p);
    b.e().add_source(&p, false).unwrap();
    b.indexed(7);
    let ids: Vec<PhotoId> = (0..5).map(|k| b.id(&format!("p{k}.jpg"))).collect();
    let view = |b: &Bench, s: Scope| b.e().library().view(&s, &Filter::default(), Sort { key: SortKey::Name, descending: false });
    let e = b.e();

    // Un ensemble, un album dedans, une collection dynamique, la rapide.
    let set = e.create_collection("Voyages", None, Content::Set, &[], false).unwrap();
    let album = e.create_collection(" Rome ", Some(set), Content::Album, &ids[..2], false).unwrap();
    assert!(e.create_collection("  ", None, Content::Album, &[], false).is_err());
    assert!(e.create_collection("x", Some(album), Content::Album, &[], false).is_err(), "un album ne contient pas de collection");
    let folder = b.photo("p0.jpg").folder;
    let smart = Smart { filter: Filter { rating: Some((Cmp::AtLeast, 4)), ..Default::default() }, folder: Some(folder) };
    let smart = e.create_collection("Meilleures", None, Content::Smart(smart), &[], false).unwrap();
    assert!(view(&b, Scope::Collection(smart)).is_empty());
    e.mark(&[ids[3], b.id("IMG_1.JPG")], &Change::Rating(5), false);
    assert_eq!(view(&b, Scope::Collection(smart)), [ids[3]], "se met à jour, dans son dossier seulement");
    assert!(e.collect(smart, &ids, true, false).is_err());
    assert_eq!(e.collect(QUICK, &[ids[4], ids[4]], true, false), Ok(1));
    assert_eq!(e.collect(album, &ids[..3], true, false), Ok(1), "déjà dedans : pas compté");
    assert_eq!(view(&b, Scope::Collection(set)), ids[..3]);
    let c = e.library().collection(set).unwrap();
    assert!(e.edit_collection(Collection { parent: Some(set), ..c }, false).is_err(), "pas dans lui-même");

    // Recherche globale : dossier, collection, nom, dans n'importe quel ordre.
    let find = |q: &str| b.e().library().view(&Scope::All, &Filter { query: q.into(), ..Default::default() }, Sort { key: SortKey::Name, descending: false });
    assert_eq!(find("ete"), ids);
    assert_eq!(find("rome p1"), [ids[1]]);
    assert_eq!(find("voyages"), ids[..3]);
    assert_eq!(find("rapide"), [ids[4]]);
    assert!(find("rome img").is_empty());

    // Supprimer l'ensemble emporte l'album, jamais les photos ; annuler rend tout.
    assert!(e.delete_collection(set, false));
    assert!(e.library().collection(album).is_none() && e.library().visible().count() == 7);
    e.undo().unwrap();
    assert_eq!(view(&b, Scope::Collection(album)), ids[..3]);

    // Échange : relu ici, tout revient en double ; annuler le retire.
    let json = e.export_collections().unwrap();
    assert_eq!(e.import_collections(&json), Ok((4, 0)));
    assert_eq!(e.library().collections.len(), 7);
    let copy = e.library().collections.values().filter(|c| c.name == "Rome").map(|c| c.id).max().unwrap();
    assert_eq!(view(&b, Scope::Collection(copy)), ids[..3]);
    e.undo().unwrap();
    assert_eq!(e.library().collections.len(), 3);
    assert!(e.import_collections("{}").is_err() && e.import_collections("non").is_err());

    // Piles : la paire toute seule, puis une pile à la main.
    let stacked = |b: &Bench, pairs| b.e().library().view_stacked(&Scope::All, &Filter::default(), Sort { key: SortKey::Name, descending: false }, pairs);
    let (raw, jpg) = (b.id("IMG_1.CR3"), b.id("IMG_1.JPG"));
    assert_eq!((stacked(&b, false).len(), stacked(&b, true).len()), (7, 6));
    assert!(stacked(&b, true).contains(&raw) && !stacked(&b, true).contains(&jpg));
    e.open_stacks(Some(&[raw]), true, true);
    assert_eq!(stacked(&b, true)[..2], [raw, jpg]);
    e.open_stacks(None, false, true);
    e.cover(jpg, true, false).unwrap();
    assert!(stacked(&b, false).contains(&jpg) && !stacked(&b, false).contains(&raw), "la couverture choisie, même sans les paires");
    assert!(e.stack(&ids[..1], true, false).is_err());
    e.stack(&[ids[2], ids[0]], true, false).unwrap();
    assert_eq!(stacked(&b, true), [jpg, ids[1], ids[2], ids[3], ids[4]]);
    // Fermée, la pile montre ce que le filtre laisse voir.
    let only = Filter { text: "p0".into(), ..Default::default() };
    assert_eq!(e.library().view_stacked(&Scope::All, &only, Sort::default(), true), [ids[0]]);
    // Empiler deux piles les réunit, et s'annule.
    e.stack(&[ids[4], ids[0]], true, true).unwrap();
    assert_eq!(e.library().stacks.len(), 2);
    assert_eq!(e.library().group(ids[0], None).unwrap().photos[..], [ids[4], ids[0], ids[2]]);
    assert!(e.undo_agent().is_ok());
    assert_eq!(e.library().group(ids[0], None).unwrap().photos[..], [ids[2], ids[0]]);

    // Une photo oubliée puis rendue retrouve sa pile et ses albums, même après une relance.
    let away = b.dir.join("ailleurs/p0.jpg");
    std::fs::rename(p.join("Été 2026/p0.jpg"), &away).unwrap();
    b.wait("manquante", |e| e.library().get(ids[0]).unwrap().missing);
    assert_eq!(e.forget_missing(&[ids[0]]), 1);
    e.undo().unwrap();
    std::fs::rename(&away, p.join("Été 2026/p0.jpg")).unwrap();
    b.wait("revenue", |e| e.library().visible().filter(|p| !p.missing).count() == 7);
    b.open();
    b.indexed(7);
    assert_eq!(view(&b, Scope::Collection(set)), ids[..3]);
    assert_eq!(view(&b, Scope::Collection(QUICK)), [ids[4]]);
    assert_eq!(view(&b, Scope::Collection(smart)), [ids[3]]);
    assert_eq!(b.e().library().group(ids[0], None).unwrap().photos[..], [ids[2], ids[0]]);
    assert_eq!(b.e().unstack(&[ids[0], jpg], false), 2);
    assert_eq!(stacked(&b, true).len(), 6);
    assert_eq!(originals(&p), before);
}

/// Noms avec accents et émojis, chemins très longs, fichiers vides ou coupés, XMP illisibles.
#[test]
fn fichiers_bizarres() {
    let b = Bench::new("bizarres");
    let p = b.photos();
    let long = "très long nom de dossier avec des accents éèà ".repeat(4);
    let deep: PathBuf = (0..4).map(|k| format!("{k} {}", long.trim())).collect();
    let names = ["Été à Noël.jpg", "e\u{301}te\u{301}.jpg", "🦔🎉 photo 👨‍👩‍👧.JPG", " espace au début.jpg", "deux..points.jpg", "guillemet\"et'apostrophe.jpg", "日本語.jpg", "sans fin .jpg", "100%_#&?.jpg"];
    for (k, n) in names.iter().enumerate() {
        b.jpeg(&format!("Drôles de noms 🎈/{n}"), k as u8 * 20);
    }
    b.jpeg(deep.join("au fond.jpg").to_str().unwrap(), 250);
    let whole = std::fs::read(p.join("Drôles de noms 🎈/日本語.jpg")).unwrap();
    std::fs::write(p.join("vide.jpg"), b"").unwrap();
    std::fs::write(p.join("vide.RW2"), b"").unwrap();
    std::fs::write(p.join("coupée.jpg"), &whole[..whole.len() / 3]).unwrap();
    std::fs::write(p.join("coupé.CR2"), b"II*\0\x10\0\0\0CR\x02\0").unwrap();
    let bad: [&[u8]; 4] = [b"", b"<x:xmpmeta", b"\xff\xfe\0\0", b"pas du XML du tout"];
    for (k, x) in bad.iter().enumerate() {
        b.jpeg(&format!("xmp{k}.jpg"), 100 + k as u8);
        std::fs::write(p.join(format!("xmp{k}.xmp")), x).unwrap();
    }
    let before = originals(&p);
    b.e().add_source(&p, false).unwrap();
    b.indexed(names.len() + 1 + 4 + bad.len());
    let lib = b.e().library();
    let odd = ["vide.jpg", "vide.RW2", "coupé.CR2", "coupée.jpg"];
    assert!(lib.visible().all(|p| p.error.is_none() || odd.contains(&p.name.as_str())));
    assert!(odd[..3].iter().all(|n| lib.visible().any(|p| p.name == *n && p.error.is_some())));
    let ids: Vec<PhotoId> = lib.visible().map(|p| p.id).collect();
    drop(lib);
    // Noter tout : chaque nom étrange reçoit son XMP, un XMP illisible n'est pas écrasé.
    b.e().mark(&ids, &Change::Rating(4), false);
    b.e().save_metadata_now();
    for n in names {
        let x = p.join("Drôles de noms 🎈").join(format!("{}.xmp", n.rsplit_once('.').unwrap().0));
        assert_eq!(rating(x), 4, "{n}");
    }
    assert_eq!(rating(p.join(deep).join("au fond.xmp")), 4);
    for (k, x) in bad.iter().enumerate().skip(1) {
        assert_eq!(std::fs::read(p.join(format!("xmp{k}.xmp"))).unwrap(), *x, "XMP illisible remplacé");
    }
    assert_eq!(originals(&p), before);
    // Rangées ailleurs, puis remises : les noms reviennent tels quels.
    let e = b.e();
    let some: Vec<PhotoId> = ids.iter().copied().filter(|i| e.path(*i).unwrap().starts_with(p.join("Drôles de noms 🎈"))).collect();
    let how = shelfcraft_engine::SortHow::Folders(vec![(some.clone(), p.join("Rangé 🗂"))], Default::default());
    let sim = Arc::new(e.simulate(&shelfcraft_engine::SortAsk { name: "x".into(), photos: some, how }).unwrap());
    let op = e.apply_sort(sim, false).unwrap();
    b.wait("rangement", |e| !e.sorting());
    assert_eq!(e.sort_state().unwrap().errors, []);
    assert_eq!(std::fs::read_dir(p.join("Rangé 🗂")).unwrap().count(), names.len() * 2);
    e.undo_operation(op, false).unwrap();
    b.wait("retour", |e| !e.sorting());
    assert_eq!(originals(&p), before);
}

/// Le cache vidé se refait tout seul ; l'aperçu d'un disque débranché reste visible en grand.
#[test]
fn cache_refait_et_apercu_hors_ligne() {
    let b = Bench::new("cache");
    let p = b.photos();
    for k in 0..6u8 {
        b.jpeg(&format!("p{k}.jpg"), k * 40);
    }
    // Assez grande pour être lente à décoder : son aperçu est gardé.
    image::RgbImage::from_fn(3600, 2400, |x, y| image::Rgb([x as u8, y as u8, 9])).save(p.join("grande.jpg")).unwrap();
    b.e().add_source(&p, false).unwrap();
    b.indexed(7);
    let count = |d: &str| std::fs::read_dir(b.dir.join("home/cache").join(d)).into_iter().flatten().flatten().flat_map(|d| std::fs::read_dir(d.path()).into_iter().flatten().flatten()).count();
    assert_eq!((count("vignettes"), count("apercus")), (7, 0));
    let big = b.id("grande.jpg");
    let large = |e: &Engine, w: u32| e.loaded().iter().any(|l| matches!(l, Loaded::Large(_, _, Ok(x)) if x.w == w));
    b.e().request(vec![(big, 3600)], Vec::new(), HashSet::new());
    b.wait("grande image", |e| large(e, 3600));
    b.wait("aperçu", |_| count("apercus") == 1);
    b.e().clear_cache().unwrap();
    b.wait("vignettes refaites", |e| count("vignettes") == 7 && e.refilling() == 0);
    b.e().request(vec![(big, 3600)], Vec::new(), HashSet::new());
    b.wait("aperçu refait", |_| count("apercus") == 1);
    b.disks.0.lock().unwrap().clear();
    b.wait("débranché", |e| e.path(big).is_none());
    b.e().loaded();
    b.e().request(vec![(big, 2048)], Vec::new(), HashSet::new());
    b.wait("aperçu hors ligne", |e| large(e, 2048));
}
