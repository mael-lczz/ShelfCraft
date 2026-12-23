//! Cadres de bout en bout : de nouveaux fichiers, jamais les originaux.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use shelfcraft_core::frame::*;
use shelfcraft_core::settings::{HOME_VAR, XmpMode};
use shelfcraft_core::*;
use shelfcraft_engine::{Engine, FrameAsk, FrameJob, Options, Phase};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

struct Disk(PathBuf);
impl Platform for Disk {
    fn volumes(&self) -> Vec<Volume> {
        vec![Volume { uuid: "A".into(), name: "A".into(), mount: self.0.clone(), removable: false, read_only: false }]
    }
    fn decode_heic(&self, _: &Path, _: u32) -> Result<Pixels, String> {
        Err("non".into())
    }
    fn trash(&self, p: &Path) -> Result<(), String> {
        std::fs::remove_file(p).map_err(|e| e.to_string())
    }
}

static ONE: Mutex<()> = Mutex::new(());

struct Bench {
    dir: PathBuf,
    engine: Option<Engine>,
    _one: MutexGuard<'static, ()>,
}

/// Bloc EXIF minimal : appareil, ouverture, sensibilité.
fn exif() -> Vec<u8> {
    let mut b = b"II*\0\x08\0\0\0\x02\0".to_vec();
    b.extend([0x10, 1, 2, 0, 8, 0, 0, 0, 38, 0, 0, 0]);
    b.extend([0x69, 0x87, 4, 0, 1, 0, 0, 0, 46, 0, 0, 0]);
    b.extend([0; 4]);
    b.extend(b"DC-S5M2\0");
    b.extend([2, 0, 0x9d, 0x82, 5, 0, 1, 0, 0, 0, 76, 0, 0, 0, 0x27, 0x88, 3, 0, 1, 0, 0, 0, 0x90, 1, 0, 0, 0, 0, 0, 0]);
    b.extend([18, 0, 0, 0, 10, 0, 0, 0]);
    b
}

fn picture(path: &Path, with_exif: bool) {
    use image::ImageEncoder;
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let i = image::RgbImage::from_fn(600, 400, |x, y| image::Rgb([(x / 3) as u8, 90, (y / 2) as u8]));
    let mut out = Vec::new();
    let mut e = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90);
    if with_exif {
        e.set_exif_metadata(exif()).unwrap();
    }
    e.write_image(&i, 600, 400, image::ExtendedColorType::Rgb8).unwrap();
    std::fs::write(path, out).unwrap();
}

impl Bench {
    fn new(name: &str) -> Bench {
        let one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        let dir = std::env::temp_dir().canonicalize().unwrap().join(format!("shelfcraft-cadre-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Photos")).unwrap();
        // SAFETY: le verrou garantit qu'aucun autre test ne lit l'environnement.
        unsafe { std::env::set_var(HOME_VAR, dir.join("home")) };
        let mut b = Bench { dir, engine: None, _one: one };
        b.open();
        b
    }
    fn open(&mut self) {
        self.engine = None;
        let o = Options { xmp: XmpMode::Auto, french_labels: false, cache_mb: 1000, access: Access::Full, backups: 3 };
        self.engine = Some(Engine::open(Arc::new(Disk(self.dir.clone())), o, || {}).map_err(|e| e.to_string()).unwrap());
    }
    fn e(&self) -> &Engine {
        self.engine.as_ref().unwrap()
    }
    fn index(&self, n: usize) -> Vec<PhotoId> {
        self.e().add_source(&self.dir.join("Photos"), false).unwrap();
        self.wait("indexation", |e| e.progress().is_none() && e.library().visible().filter(|p| p.ready).count() == n);
        self.e().library().view(&Scope::All, &Filter::default(), Sort { key: SortKey::Name, descending: false })
    }
    fn wait(&self, what: &str, ok: impl Fn(&Engine) -> bool) {
        let t = Instant::now();
        while !ok(self.e()) {
            assert!(t.elapsed() < Duration::from_secs(20), "trop long : {what} {:#?}", self.e().frame_state());
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    fn export(&self, job: FrameJob) -> shelfcraft_engine::FrameState {
        self.e().export_frames(job, false).unwrap();
        self.wait("export", |e| !e.framing());
        self.e().frame_state().unwrap()
    }
}
impl Drop for Bench {
    fn drop(&mut self) {
        self.engine = None;
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn state(dir: &Path) -> BTreeMap<PathBuf, (blake3::Hash, SystemTime)> {
    std::fs::read_dir(dir).unwrap().flatten().map(|e| (e.path(), (blake3::hash(&std::fs::read(e.path()).unwrap()), e.metadata().unwrap().modified().unwrap()))).collect()
}
fn name(p: &Path) -> String {
    p.file_name().unwrap().to_string_lossy().into_owned()
}

#[test]
fn nouveaux_fichiers_originaux_intacts() {
    let b = Bench::new("export");
    let dir = b.dir.join("Photos");
    for k in 0..6 {
        picture(&dir.join(format!("p{k}.jpg")), true);
    }
    std::fs::write(dir.join("cassee.jpg"), b"\xff\xd8 rien").unwrap();
    let ids = b.index(7);
    let before = state(&dir);
    // Le pire cas : écrire à côté des originaux, sous le même nom.
    let mut frame = model(Model::Polaroid);
    frame.output = Output { long: Some(500), name: "{nom d'origine}".into(), ..frame.output };
    let job = FrameJob { photos: ids.clone(), frame: frame.clone(), folder: dir.clone(), borrow: false };
    let s = b.export(job.clone());
    assert_eq!((s.phase, s.done, s.written.len(), s.errors.len()), (Phase::Done, 7, 6, 1), "{s:#?}");
    assert_eq!(s.errors[0].0, "cassee.jpg");
    let after = state(&dir);
    assert!(before.iter().all(|(p, v)| after.get(p) == Some(v)), "originaux intacts");
    assert_eq!(after.len(), before.len() + 6);
    let mut names: Vec<String> = s.written.iter().map(|p| name(p)).collect();
    names.sort();
    assert_eq!(names, ["p0-1.jpg", "p1-1.jpg", "p2-1.jpg", "p3-1.jpg", "p4-1.jpg", "p5-1.jpg"]);
    // Une seconde fois : encore de nouveaux noms, aucun fichier provisoire.
    let s = b.export(job);
    assert!(s.written.iter().all(|p| name(p).ends_with("-2.jpg")), "{:?}", s.written);
    let last = state(&dir);
    assert!(after.iter().all(|(p, v)| last.get(p) == Some(v)) && last.keys().all(|p| !name(p).starts_with('.')));
    // L'image écrite a la taille annoncée, et garde sa prise de vue.
    let out = shelfcraft_media::probe(&s.written[0], Kind::Jpeg).unwrap().shot;
    assert_eq!((out.width.max(out.height), out.camera.as_deref(), out.iso, out.aperture), (500, Some("DC-S5M2"), Some(400), Some(1.8)));
    let v = b.e().frame_picture(&FrameAsk { photo: ids[1], frame, side: 400, borrow: false }).unwrap().1;
    assert_eq!(v.size, (out.width, out.height));
}

#[test]
fn prise_de_vue_reprise_du_raw() {
    let b = Bench::new("raw");
    let dir = b.dir.join("Photos");
    // Un DNG réduit à ses informations, et son export vidé.
    std::fs::write(dir.join("P1.dng"), exif()).unwrap();
    picture(&dir.join("Exports/P1.jpg"), false);
    picture(&dir.join("Exports/P2.jpg"), false);
    let ids = b.index(3);
    let id = |n: &str| ids.iter().copied().find(|i| b.e().library().get(*i).unwrap().name == n).unwrap();
    let raw = id("P1.dng");
    assert_eq!(b.e().library().raw_twin(id("P1.jpg")), Some(raw));
    assert_eq!(b.e().library().raw_twin(id("P2.jpg")), None);
    assert_eq!(b.e().library().raw_twin(raw), None);
    let out = b.dir.join("Cadres");
    let job = |borrow| FrameJob { photos: vec![id("P1.jpg")], frame: model(Model::Polaroid), folder: out.clone(), borrow };
    let shot = |s: shelfcraft_engine::FrameState| shelfcraft_media::probe(&s.written[0], Kind::Jpeg).unwrap().shot;
    assert_eq!(shot(b.export(job(false))).camera, None, "rien sans le demander");
    assert_eq!(shot(b.export(job(true))).iso, Some(400));
}

#[test]
fn prereglages_logos_et_noms() {
    let mut b = Bench::new("reglages");
    let e = b.e();
    let mut f = Frame { name: "Mon site".into(), place: "Besançon".into(), ..model(Model::Band) };
    f.output.ratio = Ratio::Fixed(4.0, 5.0);
    f.output.folder = Some("/tmp/x y".into());
    e.save_frame_preset(None, f.clone()).unwrap();
    assert!(e.save_frame_preset(None, Frame { name: "mon SITE".into(), ..f.clone() }).is_err());
    assert!(e.save_frame_preset(None, Frame { name: " ".into(), ..f.clone() }).is_err());
    let bad = Frame { name: "Faux".into(), lines: vec![Line { text: "{truc}".into(), ..Default::default() }], ..f.clone() };
    assert!(e.save_frame_preset(None, bad).is_err());
    assert_eq!(shelfcraft_engine::parse_frame(&shelfcraft_engine::write_frame(&f).unwrap()).unwrap(), f);
    e.name_camera("DC-S5M2", "Lumix S5 II").unwrap();
    let svg = |n: &str, c: &str| {
        let p = b.dir.join(n);
        std::fs::write(&p, format!(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect width="10" height="10" fill="{c}"/></svg>"##)).unwrap();
        p
    };
    e.import_logo(&svg("autre.svg", "#00ff00")).unwrap();
    e.import_logo(&svg("lumix.svg", "#ff0000")).unwrap();
    e.set_logo_cameras("autre.svg", "").unwrap();
    std::fs::write(b.dir.join("faux.svg"), "rien").unwrap();
    assert!(e.import_logo(&b.dir.join("faux.svg")).is_err() && e.import_font(&b.dir.join("faux.svg")).is_err());
    b.open();
    let e = b.e();
    assert_eq!(e.frame_presets(), [f.clone()]);
    assert_eq!(e.camera_names()["DC-S5M2"], "Lumix S5 II");
    assert_eq!(e.logos().iter().map(|l| (l.file.as_str(), l.cameras.as_str())).collect::<Vec<_>>(), [("autre.svg", ""), ("lumix.svg", "lumix")]);
    // Le logo suit l'appareil, même sous son nouveau nom ; à défaut, celui qui vaut pour tous.
    picture(&b.dir.join("Photos/a.jpg"), true);
    picture(&b.dir.join("Photos/b.jpg"), false);
    let ids = b.index(2);
    let seen = |id, red: bool| {
        let f = Frame { lines: vec![], ..f.clone() };
        let v = b.e().frame_picture(&FrameAsk { photo: id, frame: f, side: 500, borrow: false }).unwrap().1;
        v.pixels.rgba.as_chunks::<4>().0.iter().filter(|c| if red { c[0] > 250 && c[1] < 5 } else { c[1] > 250 && c[0] < 5 }).count()
    };
    assert!(seen(ids[0], true) > 100 && seen(ids[0], false) == 0);
    assert!(seen(ids[1], false) > 100 && seen(ids[1], true) == 0);
    b.e().remove_logo("lumix.svg").unwrap();
    assert!(seen(ids[0], false) > 100);
    b.e().delete_frame_preset("Mon site").unwrap();
    assert!(b.e().frame_presets().is_empty());
}

#[test]
fn arret_et_accord() {
    let b = Bench::new("arret");
    for k in 0..30 {
        picture(&b.dir.join(format!("Photos/p{k:02}.jpg")), true);
    }
    let ids = b.index(30);
    let job = FrameJob { photos: ids, frame: Frame { output: Output { long: Some(3000), ..Default::default() }, ..Default::default() }, folder: b.dir.join("Cadres"), borrow: false };
    assert!(b.e().ask_frames(job.clone()).is_err(), "sans interface, personne ne peut accepter");
    b.e().can_confirm(true);
    b.e().ask_frames(job.clone()).unwrap();
    assert_eq!(b.e().frame_state().unwrap().phase, Phase::Waiting);
    assert_eq!(b.e().requests().len(), 1);
    b.e().refuse_frames();
    assert_eq!(b.e().frame_state().unwrap().phase, Phase::Refused);
    assert!(!b.dir.join("Cadres").exists());
    b.e().export_frames(job.clone(), false).unwrap();
    assert!(b.e().export_frames(job, false).is_err(), "un à la fois");
    b.wait("premiers cadres", |e| e.frame_state().unwrap().done > 0);
    b.e().cancel_frames();
    b.wait("arrêt", |e| !e.framing());
    let s = b.e().frame_state().unwrap();
    assert!(s.phase == Phase::Stopped && s.done < 30 && s.errors.is_empty(), "{s:#?}");
    let files = state(&b.dir.join("Cadres"));
    assert!(files.len() == s.written.len() && files.keys().all(|p| image::open(p).is_ok()), "aucune image incomplète");
}
