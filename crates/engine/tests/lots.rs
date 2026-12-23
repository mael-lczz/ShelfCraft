//! Travail de masse sur les fichiers : rotation, notes dans les photos, renommage, doublons. Chaque
//! opération est vérifiée à l'empreinte, annulée à l'octet près, et coupée net à chaque étape.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use shelfcraft_core::rules::Clash;
use shelfcraft_core::settings::{HOME_VAR, XmpMode};
use shelfcraft_core::*;
use shelfcraft_engine::*;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

struct Disks {
    list: Mutex<Vec<Volume>>,
    bin: PathBuf,
}

impl Platform for Disks {
    fn volumes(&self) -> Vec<Volume> {
        self.list.lock().unwrap().clone()
    }
    fn decode_heic(&self, _: &Path, _: u32) -> Result<Pixels, String> {
        Err("non".into())
    }
    fn trash(&self, p: &Path) -> Result<(), String> {
        self.trash_to(p).map(drop)
    }
    fn trash_to(&self, p: &Path) -> Result<Option<PathBuf>, String> {
        std::fs::create_dir_all(&self.bin).unwrap();
        let to = (0..).map(|n| self.bin.join(format!("{n}-{}", p.file_name().unwrap().to_string_lossy()))).find(|t| !t.exists()).unwrap();
        std::fs::rename(p, &to).map_err(|e| e.to_string())?;
        Ok(Some(to))
    }
}

static ONE: Mutex<()> = Mutex::new(());

struct Bench {
    dir: PathBuf,
    disks: Arc<Disks>,
    engine: Option<Engine>,
    _one: MutexGuard<'static, ()>,
}

type Tree = BTreeMap<String, (blake3::Hash, SystemTime)>;

/// EXIF minimal : orientation et date.
fn exif(o: u8, date: Option<&str>) -> Vec<u8> {
    let mut b = b"II*\0\x08\0\0\0".to_vec();
    b.extend([1 + date.is_some() as u8, 0, 0x12, 1, 3, 0, 1, 0, 0, 0, o, 0, 0, 0]);
    if let Some(d) = date {
        b.extend([0x32, 1, 2, 0, 20, 0, 0, 0, 38, 0, 0, 0, 0, 0, 0, 0]);
        b.extend(d.as_bytes());
        b.push(0);
    } else {
        b.extend([0; 4]);
    }
    b
}

/// Une image reconnaissable, différente pour chaque `seed`.
fn picture(w: u32, h: u32, seed: u32) -> image::RgbImage {
    let s = seed as f32;
    image::RgbImage::from_fn(w, h, |x, y| {
        let (x, y) = (x as f32 / w as f32, y as f32 / h as f32);
        let v = |f: f32| ((((x * (f + s) + s).sin() * (y * (f * 0.7 + s * 1.3) + s * 2.0).cos() + 1.0) * 105.0) + 20.0) as u8;
        image::Rgb([v(7.0), v(11.0), v(4.0)])
    })
}

impl Bench {
    fn at(dir: PathBuf) -> Bench {
        let one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        for d in ["home", "A/Vrac", "B"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        // SAFETY: le verrou garantit qu'aucun autre test ne lit l'environnement.
        unsafe { std::env::set_var(HOME_VAR, dir.join("home")) };
        let v = |n: &str| Volume { uuid: format!("id-{n}"), name: n.into(), mount: dir.join(n), removable: true, read_only: false };
        let disks = Arc::new(Disks { list: Mutex::new(vec![v("A"), v("B")]), bin: dir.join("corbeille") });
        let mut b = Bench { dir, disks, engine: None, _one: one };
        b.open();
        b
    }
    fn new(name: &str) -> Bench {
        let dir = std::env::temp_dir().canonicalize().unwrap().join(format!("shelfcraft-lots-{}-{name}", std::process::id()));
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
            assert!(t.elapsed() < Duration::from_secs(20), "trop long : {what}\n{:?}\n{:#?}", self.e().progress(), self.e().sort_state());
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    fn calm(&self) {
        self.wait("calme", |e| !e.sorting() && e.operations().iter().all(|o| o.state != OpState::Running) && e.progress().is_none() && e.library().visible().all(|p| p.ready && !p.unsaved));
    }
    fn write(&self, rel: &str, data: &[u8]) {
        let p = self.dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, data).unwrap();
        // Une date ancienne : la garder se voit.
        let when = SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000 + rel.len() as u64);
        std::fs::File::options().write(true).open(&p).unwrap().set_modified(when).unwrap();
    }
    fn jpeg(&self, rel: &str, i: &image::RgbImage, quality: u8, exif: Option<Vec<u8>>) {
        use image::ImageEncoder;
        let mut out = Vec::new();
        let mut e = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality);
        if let Some(x) = exif {
            e.set_exif_metadata(x).unwrap();
        }
        e.write_image(i, i.width(), i.height(), image::ExtendedColorType::Rgb8).unwrap();
        self.write(rel, &out);
    }
    fn index(&self, dir: &str, n: usize) {
        self.e().add_source(&self.dir.join(dir), false).unwrap();
        self.wait("parcours", |e| e.library().visible().count() == n);
        self.calm();
    }
    fn id(&self, name: &str) -> PhotoId {
        self.e().library().visible().find(|p| p.name == name).unwrap_or_else(|| panic!("{name} absente")).id
    }
    fn photo(&self, name: &str) -> Photo {
        self.e().library().get(self.id(name)).unwrap().clone()
    }
    fn names(&self) -> Vec<String> {
        let mut v: Vec<String> = self.e().library().visible().map(|p| p.name.clone()).collect();
        v.sort();
        v
    }
    /// Contenu et date de tous les fichiers des deux disques.
    fn tree(&self) -> Tree {
        let mut out = Tree::new();
        let mut todo = vec![self.dir.join("A"), self.dir.join("B")];
        while let Some(d) = todo.pop() {
            for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    todo.push(p);
                } else {
                    out.insert(p.strip_prefix(&self.dir).unwrap().to_str().unwrap().into(), (blake3::hash(&std::fs::read(&p).unwrap()), e.metadata().unwrap().modified().unwrap()));
                }
            }
        }
        out
    }
    fn photos(&self) -> Tree {
        self.tree().into_iter().filter(|f| !f.0.ends_with(".xmp")).collect()
    }
    fn done(&self, errors: usize) {
        self.calm();
        let s = self.e().sort_state().unwrap();
        assert!(s.phase == Phase::Done && s.errors.len() == errors && s.message.is_none(), "{s:#?}");
    }
    fn turn(&self, names: &[&str], t: Turn) -> i64 {
        let plan = self.e().plan_rewrite(&RewriteAsk { photos: names.iter().map(|n| self.id(n)).collect(), what: What::Rotate(t) });
        let id = self.e().apply_rewrite(&plan, false).unwrap();
        self.done(0);
        id
    }
    fn undo(&self, id: i64) {
        self.e().undo_operation(id, false).unwrap();
        self.done(0);
        assert_eq!(self.e().operations().iter().find(|o| o.id == id).unwrap().state, OpState::Undone);
    }
    fn rename(&self, names: &[&str], template: &str, clash: Clash) -> Sim {
        let photos: Vec<PhotoId> = names.iter().map(|n| self.id(n)).collect();
        self.e().simulate(&SortAsk { name: "Noms".into(), photos, how: SortHow::Rename(Naming { template: template.into(), first: 1, ..Default::default() }, clash) }).unwrap()
    }
    fn apply(&self, s: Sim) -> i64 {
        let id = self.e().apply_sort(Arc::new(s), false).unwrap();
        self.done(0);
        id
    }
    fn search(&self, likeness: u8) -> Arc<Vec<DupGroup>> {
        let ids = self.e().library().visible().map(|p| p.id).collect();
        self.e().find_duplicates(ids, likeness);
        self.wait("doublons", |e| e.duplicates_state().phase == Some(Phase::Done));
        self.e().duplicates().0
    }
    fn pixels(&self, rel: &str) -> image::RgbImage {
        image::open(self.dir.join(rel)).unwrap().into_rgb8()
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

#[test]
fn tourner_dans_les_fichiers() {
    let mut b = Bench::new("tourner");
    b.jpeg("A/Vrac/a.jpg", &picture(300, 200, 1), 90, Some(exif(1, Some("2026:05:01 10:00:00"))));
    b.jpeg("A/Vrac/sans.jpg", &picture(300, 200, 2), 90, None);
    b.jpeg("A/Vrac/deja.jpg", &picture(300, 200, 3), 90, Some(exif(6, None)));
    b.write("A/Vrac/r.RW2", &vec![7u8; 9000]);
    picture(120, 80, 4).save(b.dir.join("A/Vrac/n.png")).unwrap();
    b.index("A/Vrac", 5);
    let before = b.photos();
    let image = b.pixels("A/Vrac/a.jpg");
    let all = ["a.jpg", "sans.jpg", "deja.jpg", "r.RW2", "n.png"];
    let ask = RewriteAsk { photos: all.iter().map(|n| b.id(n)).collect(), what: What::Rotate(Turn::Right) };
    let plan = b.e().plan_rewrite(&ask);
    assert_eq!((plan.inside.len(), plan.beside.len()), (3, 2), "les RAW et les PNG ne sont jamais modifiés");
    assert_eq!(b.photos(), before);
    let op = b.turn(&all, Turn::Right);
    let after = b.photos();
    assert_eq!(after["A/Vrac/r.RW2"], before["A/Vrac/r.RW2"]);
    assert_eq!(after["A/Vrac/n.png"], before["A/Vrac/n.png"]);
    for n in ["a.jpg", "sans.jpg", "deja.jpg"] {
        let k = format!("A/Vrac/{n}");
        assert!(after[&k].0 != before[&k].0 && after[&k].1 == before[&k].1, "{n} : contenu changé, date gardée");
    }
    assert_eq!(b.pixels("A/Vrac/a.jpg"), image, "les pixels n'ont pas bougé");
    let look = |b: &Bench| all.map(|n| (b.photo(n).orientation().get(), b.photo(n).marks.orientation.map(Orientation::get)));
    let want = [(6, None), (6, None), (3, None), (6, Some(6)), (6, Some(6))];
    assert_eq!(look(&b), want);
    // Relue depuis zéro, la photo dit la même chose, et l'app ne la croit pas changée.
    b.open();
    b.e().rescan();
    b.calm();
    assert_eq!(look(&b), want);
    assert_eq!(shelfcraft_media::probe(&b.dir.join("A/Vrac/sans.jpg"), Kind::Jpeg).unwrap().shot.orientation.get(), 6);
    b.undo(op);
    assert_eq!(b.photos(), before, "à l'octet près, dates comprises");
    assert_eq!(look(&b), [(1, None), (1, None), (6, None), (1, None), (1, None)]);
}

/// Un parcours des dossiers pendant l'écriture ne prend pas nos copies provisoires pour des restes :
/// elles portent la date, ancienne, de la photo.
#[test]
fn parcours_pendant_l_ecriture() {
    let b = Bench::new("parcours");
    let names: Vec<String> = (0..30).map(|k| format!("P{k:02}.jpg")).collect();
    for (k, n) in names.iter().enumerate() {
        b.jpeg(&format!("A/Vrac/{n}"), &picture(300, 200, k as u32), 90, Some(exif(1, None)));
        let f = std::fs::File::options().write(true).open(b.dir.join("A/Vrac").join(n)).unwrap();
        f.set_modified(std::time::SystemTime::now() - Duration::from_secs(90 * 86_400)).unwrap();
    }
    b.index("A/Vrac", names.len());
    let plan = b.e().plan_rewrite(&RewriteAsk { photos: names.iter().map(|n| b.id(n)).collect(), what: What::Rotate(Turn::Right) });
    let stop = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|s| {
        s.spawn(|| {
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                b.e().rescan();
                std::thread::sleep(Duration::from_millis(2));
            }
        });
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            b.e().apply_rewrite(&plan, false).unwrap();
            b.wait("rotation", |e| !e.sorting());
            assert_eq!(b.e().sort_state().unwrap().errors, []);
        }));
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        r.unwrap();
    });
}

#[test]
fn inscrire_une_rotation_deja_faite() {
    let b = Bench::new("inscrire");
    b.jpeg("A/Vrac/a.jpg", &picture(300, 200, 1), 90, Some(exif(1, None)));
    b.jpeg("A/Vrac/b.jpg", &picture(300, 200, 2), 90, Some(exif(1, None)));
    b.index("A/Vrac", 2);
    let before = b.photos();
    b.e().mark(&[b.id("a.jpg")], &Change::Rotate(true), false);
    b.calm();
    assert_eq!(b.photos(), before, "⌘] n'écrit que dans le XMP");
    let plan = b.e().plan_rewrite(&RewriteAsk { photos: vec![b.id("a.jpg"), b.id("b.jpg")], what: What::Rotate(Turn::Keep) });
    assert_eq!((plan.inside.len(), plan.same), (1, 1));
    let op = b.turn(&["a.jpg", "b.jpg"], Turn::Keep);
    let p = b.photo("a.jpg");
    assert_eq!((p.shot.orientation.get(), p.orientation().get()), (6, 6));
    b.undo(op);
    assert_eq!((b.photos(), b.photo("a.jpg").orientation().get()), (before, 6), "la rotation de l'app reste");
}

#[test]
fn notes_dans_les_photos() {
    let b = Bench::new("noter");
    for (k, n) in ["a", "b", "c"].iter().enumerate() {
        b.jpeg(&format!("A/Vrac/{n}.jpg"), &picture(300, 200, k as u32), 90, Some(exif(1, None)));
    }
    b.write("A/Vrac/r.RW2", &vec![7u8; 9000]);
    b.index("A/Vrac", 4);
    let before = b.photos();
    b.e().mark(&[b.id("a.jpg"), b.id("b.jpg"), b.id("r.RW2")], &Change::Rating(4), false);
    b.e().mark(&[b.id("a.jpg")], &Change::AddKeywords(vec!["Lieu|Besançon".into()]), false);
    b.calm();
    assert_eq!(b.photos(), before, "désactivé par défaut : rien n'est écrit dans les photos");
    let ids: Vec<PhotoId> = b.e().library().visible().map(|p| p.id).collect();
    let plan = |kinds: &[Kind]| b.e().plan_rewrite(&RewriteAsk { photos: ids.clone(), what: What::Embed(kinds.to_vec()) });
    assert_eq!((plan(&[]).count(), plan(&[]).left.len()), (0, 4));
    let p = plan(&[Kind::Jpeg]);
    assert_eq!((p.inside.len(), p.same, p.left.len()), (2, 1, 1), "{p:?}");
    let image = b.pixels("A/Vrac/a.jpg");
    let op = b.e().apply_rewrite(&p, false).unwrap();
    b.done(0);
    let read = |n: &str| shelfcraft_media::xmp::parse(&shelfcraft_media::probe(&b.dir.join("A/Vrac").join(n), Kind::Jpeg).unwrap().xmp.unwrap()).unwrap();
    assert_eq!((read("a.jpg").rating, read("a.jpg").keywords), (4, vec!["Lieu|Besançon".to_string()]));
    assert_eq!(b.pixels("A/Vrac/a.jpg"), image);
    assert_eq!(b.photos()["A/Vrac/r.RW2"], before["A/Vrac/r.RW2"]);
    assert_eq!((plan(&[Kind::Jpeg]).count(), plan(&[Kind::Jpeg]).same), (0, 3), "déjà fait");
    // Les notes de l'app ne changent pas en annulant : seul le fichier revient.
    b.undo(op);
    assert_eq!(b.photos(), before);
    assert_eq!(b.photo("a.jpg").marks.rating, 4);
}

#[test]
fn modifiee_ailleurs_avant_d_annuler() {
    let b = Bench::new("ailleurs");
    for n in ["a", "b"] {
        b.jpeg(&format!("A/Vrac/{n}.jpg"), &picture(300, 200, 5), 90, Some(exif(1, None)));
    }
    b.index("A/Vrac", 2);
    b.e().mark(&[b.id("a.jpg"), b.id("b.jpg")], &Change::Rating(3), false);
    b.calm();
    let ids = [b.id("a.jpg"), b.id("b.jpg")];
    let turned = b.turn(&["a.jpg", "b.jpg"], Turn::Left);
    // Une autre écriture passe entre-temps sur « a ».
    let plan = b.e().plan_rewrite(&RewriteAsk { photos: ids[..1].to_vec(), what: What::Embed(vec![Kind::Jpeg]) });
    b.e().apply_rewrite(&plan, false).unwrap();
    b.done(0);
    b.undo(turned);
    let p = shelfcraft_media::probe(&b.dir.join("A/Vrac/a.jpg"), Kind::Jpeg).unwrap();
    assert_eq!((p.shot.orientation.get(), shelfcraft_media::xmp::parse(&p.xmp.unwrap()).unwrap().rating), (1, 3), "orientation rendue, notes gardées");
}

#[test]
fn renommer_par_lots() {
    let mut b = Bench::new("renommer");
    for (n, d) in [("IMG_1", 3), ("IMG_2", 1), ("IMG_3", 2)] {
        b.jpeg(&format!("A/Vrac/{n}.jpg"), &picture(200, 100, d), 90, Some(exif(1, Some(&format!("2026:05:0{d} 10:00:00")))));
    }
    b.write("A/Vrac/IMG_2.RW2", &vec![9u8; 5000]);
    b.jpeg("A/Vrac/Mer-0003.jpg", &picture(200, 100, 9), 90, None);
    b.index("A/Vrac", 5);
    b.e().mark(&[b.id("IMG_2.RW2")], &Change::Rating(5), false);
    b.calm();
    let before = b.tree();
    // RAW, JPEG et XMP ensemble ; un nom déjà pris est complété, ou laissé.
    let s = b.rename(&["IMG_1.jpg", "IMG_2.jpg", "IMG_3.jpg"], "Mer-{compteur}", Clash::Number);
    assert_eq!(s.lines.iter().map(|l| l.to.as_str()).collect::<Vec<_>>(), ["Mer-0001.jpg", "Mer-0002.RW2", "Mer-0003-1.jpg"], "{s:#?}");
    assert_eq!(s.totals().moved, 5);
    let stop = b.rename(&["IMG_1.jpg", "IMG_3.jpg", "IMG_2.jpg"], "Mer-{compteur}", Clash::Stop);
    assert_eq!((stop.totals().blocked, stop.lines[2].to.as_str()), (1, "Mer-0003.RW2"));
    assert_eq!(b.tree(), before, "simuler ne touche à rien");
    let op = b.apply(s);
    assert_eq!(b.names(), ["Mer-0001.jpg", "Mer-0002.RW2", "Mer-0002.jpg", "Mer-0003-1.jpg", "Mer-0003.jpg"]);
    assert!(b.tree().contains_key("A/Vrac/Mer-0002.xmp"));
    assert_eq!(b.photo("Mer-0002.RW2").marks.rating, 5);
    b.undo(op);
    assert_eq!(b.tree(), before);
    b.open();
    b.calm();
    assert_eq!(b.names(), ["IMG_1.jpg", "IMG_2.RW2", "IMG_2.jpg", "IMG_3.jpg", "Mer-0003.jpg"]);
}

/// Les noms se croisent : chacune prend celui d'une autre, ou change seulement de casse.
#[test]
fn renommer_en_cercle() {
    let b = Bench::new("cercle");
    for (n, k) in [("P0001", 1), ("P0002", 2), ("P0003", 3), ("P0004", 4), ("mer", 5)] {
        b.jpeg(&format!("A/Vrac/{n}.jpg"), &picture(200, 100, k), 90, None);
    }
    b.index("A/Vrac", 5);
    b.e().mark(&[b.id("P0002.jpg")], &Change::Rating(2), false);
    b.calm();
    let before = b.tree();
    let hash = |t: &Tree, n: &str| t[&format!("A/Vrac/{n}.jpg")].0;
    // 2, 1, 4, 3 deviennent 1, 2, 3, 4.
    let op = b.apply(b.rename(&["P0002.jpg", "P0001.jpg", "P0004.jpg", "P0003.jpg"], "P{compteur}", Clash::Stop));
    let t = b.tree();
    assert_eq!(["P0001", "P0002", "P0003", "P0004"].map(|n| hash(&t, n)), ["P0002", "P0001", "P0004", "P0003"].map(|n| hash(&before, n)));
    assert_eq!((t.len(), b.photo("P0001.jpg").marks.rating, b.photo("P0002.jpg").marks.rating), (before.len(), 2, 0));
    assert!(t.contains_key("A/Vrac/P0001.xmp") && !t.contains_key("A/Vrac/P0002.xmp"));
    b.undo(op);
    assert_eq!(b.tree(), before);
    // Décaler toute une suite : P0001 → P0002 → P0003…
    let photos: Vec<PhotoId> = ["P0001.jpg", "P0002.jpg", "P0003.jpg", "P0004.jpg"].iter().map(|n| b.id(n)).collect();
    let shift = Naming { template: "P{compteur}".into(), first: 2, ..Default::default() };
    let op = b.apply(b.e().simulate(&SortAsk { name: "x".into(), photos, how: SortHow::Rename(shift, Clash::Stop) }).unwrap());
    assert_eq!(b.names(), ["P0002.jpg", "P0003.jpg", "P0004.jpg", "P0005.jpg", "mer.jpg"]);
    assert_eq!(hash(&b.tree(), "P0005"), hash(&before, "P0004"));
    b.undo(op);
    let op = b.apply(b.rename(&["mer.jpg"], "MER", Clash::Stop));
    assert!(b.tree().contains_key("A/Vrac/MER.jpg"), "{:?}", b.tree().keys());
    b.undo(op);
    assert_eq!(b.tree(), before);
}

/// Une bibliothèque avec tous les cas : copies, exports, rafale, paire, disque absent.
fn mess(b: &Bench) {
    let date = |s: &str| Some(exif(1, Some(&format!("2026:05:01 10:00:{s}"))));
    b.jpeg("A/Vrac/mer.jpg", &picture(900, 600, 1), 92, date("01"));
    std::fs::create_dir_all(b.dir.join("A/Vrac/copies")).unwrap();
    std::fs::copy(b.dir.join("A/Vrac/mer.jpg"), b.dir.join("A/Vrac/copies/autre nom.jpg")).unwrap();
    std::fs::copy(b.dir.join("A/Vrac/mer.jpg"), b.dir.join("B/mer.jpg")).unwrap();
    // Exportée en petit, très compressée, puis sans aucune information.
    let small = image::imageops::resize(&picture(900, 600, 1), 420, 280, image::imageops::FilterType::Triangle);
    b.jpeg("A/Vrac/exports/mer-web.jpg", &small, 50, None);
    // Rafale : presque la même image, une seconde plus tard et un léger bougé.
    let moved = image::imageops::crop_imm(&picture(924, 616, 1), 24, 16, 900, 600).to_image();
    b.jpeg("A/Vrac/mer-2.jpg", &moved, 92, date("02"));
    b.jpeg("A/Vrac/ville.jpg", &picture(900, 600, 7), 92, date("30"));
    b.jpeg("A/Vrac/noir1.jpg", &image::RgbImage::from_pixel(300, 200, image::Rgb([3, 3, 3])), 90, None);
    b.jpeg("A/Vrac/noir2.jpg", &image::RgbImage::from_pixel(400, 200, image::Rgb([3, 3, 3])), 90, None);
}

#[test]
fn trouver_les_doublons() {
    let mut b = Bench::new("doublons");
    mess(&b);
    b.index("A/Vrac", 7);
    b.index("B", 8);
    let before = b.tree();
    let named = |b: &Bench, g: &DupGroup| g.photos.iter().map(|p| b.e().library().get(*p).unwrap().name.clone()).collect::<Vec<_>>();
    let g = b.search(4);
    assert_eq!((g.len(), g[0].exact, g[1].exact), (2, true, false), "{g:#?}");
    let burst = b.id("mer-2.jpg");
    assert!(b.search(10).iter().all(|g| !g.photos.contains(&burst)), "même au réglage le plus large");
    assert_eq!(b.search(4), g);
    // La rafale, la ville et les images noires n'en sont pas ; ni « copies » ni l'export n'est proposé.
    let (n, m) = (named(&b, &g[0]), named(&b, &g[1]));
    assert_eq!((n.len(), n[0].as_str(), n[2].as_str()), (3, "mer.jpg", "autre nom.jpg"), "{n:?}");
    assert_eq!((m.len(), m[0].as_str(), m[3].as_str()), (4, "mer.jpg", "mer-web.jpg"), "{m:?}");
    assert_eq!(b.tree(), before, "chercher ne touche à rien");
    // Rouvrir l'app ne refait pas l'analyse.
    b.open();
    b.calm();
    let ids: Vec<PhotoId> = b.e().library().visible().map(|p| p.id).collect();
    b.e().find_duplicates(ids, 4);
    b.wait("reprise", |e| e.duplicates_state().total == 8 && e.duplicates_state().done == 8);
    b.wait("fin", |e| e.duplicates_state().phase == Some(Phase::Done));
    assert_eq!(b.e().duplicates().0.len(), 2);
    // Le disque B part : sa copie est montrée, pas jetable, et jamais proposée à garder.
    let gone = b.disks.list.lock().unwrap().pop().unwrap();
    b.wait("départ", |e| !e.library().online("id-B"));
    let g = b.search(4);
    let far = b.e().library().visible().find(|p| b.e().library().is_offline(p)).unwrap().id;
    assert!(g[0].photos.contains(&far) && g[0].photos[0] != far);
    let job = TrashJob { groups: vec![TrashGroup { exact: true, keep: g[0].photos[0], remove: vec![far] }], merge: false };
    b.e().trash_duplicates(job, false).unwrap();
    b.done(1);
    b.disks.list.lock().unwrap().push(gone);
    assert_eq!(b.tree(), before);
}

#[test]
fn paires_et_original_raw() {
    let b = Bench::new("paires");
    // Un RAW ne s'affiche que par son JPEG intégré : un DNG minimal qui en contient un.
    let i = picture(900, 600, 3);
    b.jpeg("tmp.jpg", &i, 92, None);
    let j = std::fs::read(b.dir.join("tmp.jpg")).unwrap();
    let mut dng = b"II*\0\x08\0\0\0\x02\0".to_vec();
    dng.extend([0x01, 2, 4, 0, 1, 0, 0, 0, 38, 0, 0, 0, 0x02, 2, 4, 0, 1, 0, 0, 0]);
    dng.extend((j.len() as u32).to_le_bytes());
    dng.extend([0; 4]);
    dng.extend(&j);
    b.write("A/Vrac/duo.dng", &dng);
    b.write("A/Vrac/duo.jpg", &j);
    b.index("A/Vrac", 2);
    assert!(b.search(10).is_empty(), "un RAW et son JPEG ne sont pas des doublons");
    b.jpeg("A/Vrac/exports/duo-web.jpg", &image::imageops::thumbnail(&i, 450, 300), 60, None);
    b.e().rescan();
    b.wait("export", |e| e.library().visible().count() == 3);
    b.calm();
    let g = b.search(5);
    assert_eq!(g.len(), 1);
    assert_eq!((g[0].photos.clone(), g[0].pair.clone()), (vec![b.id("duo.dng"), b.id("duo-web.jpg")], vec![b.id("duo.jpg")]), "l'original RAW est proposé, avec sa paire");
}

#[test]
fn jeter_puis_reprendre() {
    let b = Bench::new("jeter");
    mess(&b);
    b.index("A/Vrac", 7);
    let (keep, copy, web) = (b.id("mer.jpg"), b.id("autre nom.jpg"), b.id("mer-web.jpg"));
    b.e().mark(&[copy], &Change::Rating(4), false);
    b.e().mark(&[web], &Change::AddKeywords(vec!["site".into()]), false);
    let album = b.e().create_collection("Mer", None, Content::Album, &[copy], false).unwrap();
    b.calm();
    let before = b.tree();
    let group = |exact, keep, remove: &[PhotoId]| TrashGroup { exact, keep, remove: remove.to_vec() };
    // Jamais la dernière copie.
    for bad in [vec![group(true, keep, &[keep])], vec![group(true, keep, &[copy]), group(true, copy, &[keep])], vec![group(true, keep, &[copy, copy])], vec![group(true, keep, &[])]] {
        assert!(b.e().trash_duplicates(TrashJob { groups: bad, merge: true }, false).is_err());
    }
    // Dits identiques, mais ils ne le sont pas : relus juste avant, ils restent.
    b.e().trash_duplicates(TrashJob { groups: vec![group(true, keep, &[web])], merge: false }, false).unwrap();
    b.done(1);
    assert_eq!(b.tree(), before);
    let job = TrashJob { groups: vec![group(false, keep, &[copy, web])], merge: true };
    let op = b.e().trash_duplicates(job.clone(), false).unwrap();
    b.done(0);
    let t = b.tree();
    assert!(!t.contains_key("A/Vrac/copies/autre nom.jpg") && !t.contains_key("A/Vrac/copies/autre nom.xmp") && !t.contains_key("A/Vrac/exports/mer-web.jpg"));
    assert_eq!(t["A/Vrac/mer.jpg"], before["A/Vrac/mer.jpg"]);
    let m = b.photo("mer.jpg").marks;
    assert_eq!((m.rating, m.keywords), (4, vec!["site".to_string()]));
    assert!(b.e().library().members[&album].contains(&keep));
    assert_eq!(b.e().library().visible().count(), 5, "les photos jetées ne sont pas « manquantes »");
    b.e().rescan();
    b.calm();
    assert_eq!(b.e().library().visible().filter(|p| p.missing).count(), 0);
    b.undo(op);
    let raw = |t: Tree| t.into_iter().filter(|f| f.0 != "A/Vrac/mer.xmp").collect::<Tree>();
    assert_eq!(raw(b.tree()), raw(before.clone()));
    assert_eq!((b.id("autre nom.jpg"), b.photo("autre nom.jpg").marks.rating, b.photo("mer.jpg").marks.rating), (copy, 4, 0));
    assert!(!b.e().library().members[&album].contains(&keep) && b.e().library().members[&album].contains(&copy));
    // Marquer rejeté ne touche à aucun fichier, et ⌘Z l'annule.
    assert_eq!(b.e().reject_duplicates(&TrashJob { merge: false, ..job.clone() }, false), 2);
    b.calm();
    assert_eq!((b.photo("mer-web.jpg").marks.flag, b.photos().len()), (Flag::Reject, 8));
    b.e().undo().unwrap();
    assert_eq!(b.photo("mer-web.jpg").marks.flag, Flag::None);
    // La photo gardée disparaît : ses doubles restent.
    std::fs::rename(b.dir.join("A/Vrac/mer.jpg"), b.dir.join("mer.jpg")).unwrap();
    b.e().trash_duplicates(job, false).unwrap();
    b.calm();
    assert_eq!(b.e().sort_state().unwrap().errors.len(), 2);
    assert!(b.tree().contains_key("A/Vrac/exports/mer-web.jpg") && b.tree().contains_key("A/Vrac/copies/autre nom.jpg"));
}

// --- Coupures ------------------------------------------------------------------------------------------

const STEP: &str = "SHELFCRAFT_ESSAI_LOTS";

/// Lancé par `coupe_a_chaque_etape` dans un processus à part.
#[test]
#[ignore = "processus fils de coupe_a_chaque_etape"]
fn enfant() {
    let Ok(v) = std::env::var(STEP) else { return };
    let mut v = v.split('|');
    let (dir, name, k) = (PathBuf::from(v.next().unwrap()), v.next().unwrap().to_string(), v.next().unwrap().parse::<i64>().unwrap());
    let what = name.trim_start_matches("retour-");
    if k >= 0 {
        let b = Bench::at(dir);
        for (n, s) in [("P0001", 1), ("P0002", 2), ("P0003", 3)] {
            b.jpeg(&format!("A/Vrac/{n}.jpg"), &picture(300, 200, s), 90, Some(exif(1, None)));
        }
        std::fs::copy(b.dir.join("A/Vrac/P0003.jpg"), b.dir.join("A/Vrac/copie.jpg")).unwrap();
        b.write("A/Vrac/P0002.RW2", &vec![8u8; 4000]);
        b.index("A/Vrac", 5);
        b.e().mark(&[b.id("copie.jpg"), b.id("P0001.jpg"), b.id("P0002.RW2")], &Change::Rating(4), false);
        b.calm();
        let shot: String = b.tree().iter().map(|(p, h)| format!("{p}\t{}\n", h.0)).collect();
        std::fs::write(b.dir.join("avant.txt"), shot).unwrap();
        let go = |b: &Bench| -> i64 {
            let ids = |l: &[&str]| l.iter().map(|n| b.id(n)).collect::<Vec<_>>();
            match what {
                "tourner" => b.e().apply_rewrite(&b.e().plan_rewrite(&RewriteAsk { photos: ids(&["P0001.jpg", "P0002.jpg", "P0002.RW2"]), what: What::Rotate(Turn::Right) }), false),
                "noter" => b.e().apply_rewrite(&b.e().plan_rewrite(&RewriteAsk { photos: ids(&["P0001.jpg", "copie.jpg"]), what: What::Embed(vec![Kind::Jpeg]) }), false),
                "renommer" => b.e().apply_sort(Arc::new(b.rename(&["P0002.jpg", "P0001.jpg", "P0003.jpg"], "P{compteur}", Clash::Stop)), false),
                _ => b.e().trash_duplicates(TrashJob { groups: vec![TrashGroup { exact: true, keep: b.id("P0003.jpg"), remove: ids(&["copie.jpg"]) }], merge: true }, false),
            }
            .unwrap()
        };
        if name.starts_with("retour-") {
            let op = go(&b);
            b.calm();
            b.e().cut_after(k);
            b.e().undo_operation(op, false).unwrap();
        } else {
            b.e().cut_after(k);
            go(&b);
        }
        b.wait("coupure", |e| !e.sorting());
        let whole = b.e().sort_state().unwrap().phase == Phase::Done;
        std::fs::write(b.dir.join("fini.txt"), if whole { "oui" } else { "non" }).unwrap();
        std::process::abort();
    }
    // Second passage : rouvrir, vérifier que tout est entier, puis tout annuler.
    let b = Bench::at(dir);
    b.calm();
    let before: BTreeMap<String, String> = std::fs::read_to_string(b.dir.join("avant.txt")).unwrap().lines().map(|l| l.split_once('\t').unwrap()).map(|(p, h)| (p.into(), h.into())).collect();
    let t = b.tree();
    assert!(!t.keys().any(|k| k.contains(".shelfcraft")), "reste un fichier provisoire : {t:#?}");
    for f in t.keys().filter(|f| f.ends_with(".jpg")) {
        let p = shelfcraft_media::probe(&b.dir.join(f), Kind::Jpeg).unwrap_or_else(|e| panic!("{f} : {e}"));
        image::open(b.dir.join(f)).unwrap_or_else(|e| panic!("{f} incomplète : {e}"));
        // La bibliothèque dit la même chose que le fichier.
        let q = b.photo(f.rsplit('/').next().unwrap());
        assert_eq!((q.shot.orientation, q.missing), (p.shot.orientation, false), "{f}");
        assert!(q.marks.orientation.is_none_or(|o| o == p.shot.orientation), "{f}");
    }
    let bin = std::fs::read_dir(b.dir.join("corbeille")).into_iter().flatten().count();
    let xmp = |t: &Tree| t.keys().filter(|k| k.ends_with(".xmp")).count();
    assert!(t.len() - xmp(&t) + bin.min(1) >= 5, "une photo a disparu : {t:#?}");
    for o in b.e().operations().into_iter().filter(|o| o.undoes.is_none() && o.state != OpState::Undone) {
        b.e().undo_operation(o.id, false).unwrap();
        b.calm();
        let s = b.e().sort_state().unwrap();
        // Coupée juste après avoir jeté : le journal ne sait pas où, et le dit.
        let blind = s.errors.iter().all(|e| e.1.contains("Corbeille")) && what == "jeter";
        assert!(s.errors.is_empty() || blind, "{s:#?}");
        if !s.errors.is_empty() {
            assert!(bin > 0, "elle est bien dans la Corbeille");
            return;
        }
    }
    let now: BTreeMap<String, String> = b.tree().into_iter().map(|(p, h)| (p, h.0.to_string())).collect();
    for (p, h) in before.iter().filter(|f| !f.0.ends_with(".xmp")) {
        assert_eq!(now.get(p), Some(h), "{p} n'est pas revenue à l'identique : {now:#?}");
    }
    assert!(before.keys().all(|p| now.contains_key(p)), "{now:#?}");
    assert_eq!((b.photo("copie.jpg").marks.rating, b.photo("P0003.jpg").marks.rating, b.photo("P0002.RW2").marks.rating), (4, 0, 4));
    assert!(b.e().library().visible().all(|p| p.orientation().get() == 1));
}

#[test]
fn coupe_a_chaque_etape() {
    let base = std::env::temp_dir().canonicalize().unwrap().join(format!("shelfcraft-lots-coupe-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let run = |dir: &Path, name: &str, k: i64| {
        let o = Command::new(std::env::current_exe().unwrap()).args(["--exact", "enfant", "--ignored", "--nocapture"]).env(STEP, format!("{}|{name}|{k}", dir.display())).output().unwrap();
        (o.status.success(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    std::thread::scope(|s| {
        for name in ["tourner", "noter", "renommer", "jeter", "retour-tourner", "retour-noter", "retour-renommer", "retour-jeter"] {
            let (base, run) = (&base, &run);
            s.spawn(move || {
                for k in 0..200 {
                    let dir = base.join(format!("{name}-{k}"));
                    std::fs::create_dir_all(&dir).unwrap();
                    let (_, log) = run(&dir, name, k);
                    let end = std::fs::read_to_string(dir.join("fini.txt")).unwrap_or_else(|_| panic!("{name}, étape {k} : {log}"));
                    let (ok, log) = run(&dir, name, -1);
                    assert!(ok, "{name}, coupé à l'étape {k} : {log}");
                    if end == "oui" {
                        assert!(k >= 2, "{name} : trop peu d'étapes ({k})");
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
