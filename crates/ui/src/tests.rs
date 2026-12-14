//! Tests de bout en bout : la vraie interface, pilotée à la souris et au clavier, sur de vrais
//! fichiers. `SHELFCRAFT_SHOTS=<dossier>` enregistre des captures ; `SHELFCRAFT_PHOTOS=<dossier>`
//! remplace les images fabriquées par de vraies photos dans le test des captures.

use crate::app::{App, Mode, Start};
use crate::commands::Cmd;
use crate::settings::Page;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, pos2, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use shelfcraft_core::settings::{HOME_VAR, Theme, XmpMode};
use shelfcraft_core::*;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

/// L'emplacement de l'app est une variable du processus : un test à la fois.
static ONE: Mutex<()> = Mutex::new(());

struct H {
    h: Harness<'static, App>,
    dir: PathBuf,
    _one: MutexGuard<'static, ()>,
}

impl std::ops::Deref for H {
    type Target = Harness<'static, App>;
    fn deref(&self) -> &Self::Target {
        &self.h
    }
}
impl std::ops::DerefMut for H {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.h
    }
}

fn harness(name: &str, photos: usize) -> H {
    let one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let dir = std::env::temp_dir().canonicalize().unwrap().join(format!("shelfcraft-ui-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("home")).unwrap();
    std::fs::create_dir_all(dir.join("Photos/Été")).unwrap();
    // SAFETY: le verrou garantit qu'aucun autre test ne lit l'environnement.
    unsafe {
        std::env::set_var(HOME_VAR, dir.join("home"));
        std::env::set_var("SHELFCRAFT_LANG", "fr");
    }
    for k in 0..photos {
        let img = image::RgbImage::from_fn(300, 200, |x, y| image::Rgb([(x * 255 / 300) as u8, (y * 255 / 200) as u8, (k * 37 % 256) as u8]));
        let sub = if k % 3 == 0 { "Photos/Été" } else { "Photos" };
        img.save(dir.join(sub).join(format!("IMG_{:03}.jpg", k + 1))).unwrap();
    }
    let folders = if photos > 0 { vec![dir.join("Photos")] } else { Vec::new() };
    open(dir, folders, one)
}

#[cfg(target_os = "macos")]
fn platform() -> Arc<dyn Platform> {
    Arc::new(shelfcraft_platform_macos::Mac)
}
#[cfg(not(target_os = "macos"))]
fn platform() -> Arc<dyn Platform> {
    Arc::new(Neutral)
}

fn open(dir: PathBuf, folders: Vec<PathBuf>, one: MutexGuard<'static, ()>) -> H {
    let h = Harness::builder()
        .with_size(vec2(1440.0, 900.0))
        .with_pixels_per_point(if std::env::var_os("SHELFCRAFT_RETINA").is_some() { 2.0 } else { 1.0 })
        .with_max_steps(30)
        .with_step_dt(1.0 / 60.0)
        .wgpu()
        .build_eframe(move |cc| {
            let s = Start { platform: platform(), folders: folders.clone(), native_menu: false, wide: None };
            App::new(&cc.egui_ctx, cc.wgpu_render_state.clone(), s).map_err(|e| e.to_string()).unwrap()
        });
    let mut h = H { h, dir, _one: one };
    h.state_mut().window_menu = false;
    settle(&mut h);
    h
}

/// Attend que l'indexation et les images demandées soient là.
fn settle(h: &mut H) {
    let t = Instant::now();
    let mut quiet = 0;
    while quiet < 12 {
        assert!(t.elapsed() < Duration::from_secs(60), "le moteur ne s'arrête pas");
        h.step();
        std::thread::sleep(Duration::from_millis(15));
        let busy = h.state().engine.progress().is_some() || h.state().pending();
        quiet = if busy { 0 } else { quiet + 1 };
    }
}

fn shot(h: &mut H, name: &str) {
    if let Ok(dir) = std::env::var("SHELFCRAFT_SHOTS") {
        std::fs::create_dir_all(&dir).unwrap();
        h.render().unwrap().save(format!("{dir}/{name}.png")).unwrap();
    }
}

fn run(h: &mut H, c: Cmd) {
    let ctx = h.ctx.clone();
    h.state_mut().run(&ctx, c);
    h.run_steps(3);
}
fn key(h: &mut H, k: Key) {
    h.key_press(k);
    h.run_steps(3);
}
fn click(h: &mut H, p: Pos2, m: Modifiers) {
    h.event_modifiers(Event::PointerMoved(p), m);
    h.step();
    for pressed in [true, false] {
        h.event_modifiers(Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: m }, m);
        h.step();
    }
    // Deux clics distincts ne font pas un double-clic.
    h.run_steps(30);
}
fn marks(h: &H, id: PhotoId) -> Marks {
    h.state().engine.library().get(id).unwrap().marks.clone()
}
fn active(h: &H) -> PhotoId {
    h.state().active.unwrap()
}

/// Contenu et date de chaque photo.
fn photos(dir: &Path) -> Vec<(PathBuf, blake3::Hash, SystemTime)> {
    fn walk(d: &Path, out: &mut Vec<(PathBuf, blake3::Hash, SystemTime)>) {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_none_or(|e| e != "xmp") {
                out.push((p.clone(), blake3::hash(&std::fs::read(&p).unwrap()), e.metadata().unwrap().modified().unwrap()));
            }
        }
    }
    let mut v = Vec::new();
    walk(dir, &mut v);
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}

#[test]
fn tri_au_clavier() {
    let mut h = harness("tri", 12);
    let before = photos(&h.dir.join("Photos"));
    assert_eq!(h.state().photos.len(), 12);
    let a = active(&h);
    assert_eq!(h.state().active_place(), Some(0));
    for k in [Key::P, Key::Num4, Key::Num6] {
        key(&mut h, k);
    }
    let m = marks(&h, a);
    assert_eq!((m.flag, m.rating, m.label), (Flag::Pick, 4, Some(Label::Red)));
    // La même couleur une seconde fois la retire.
    key(&mut h, Key::Num6);
    assert_eq!(marks(&h, a).label, None);
    key(&mut h, Key::ArrowRight);
    assert_eq!(h.state().active_place(), Some(1));
    key(&mut h, Key::X);
    let b = active(&h);
    assert_eq!(marks(&h, b).flag, Flag::Reject);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(3);
    assert_eq!(marks(&h, b).flag, Flag::None);
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
    h.run_steps(3);
    assert_eq!(marks(&h, b).flag, Flag::Reject);
    // Flèches, début, fin, sélection étendue.
    key(&mut h, Key::End);
    assert_eq!(h.state().active_place(), Some(11));
    key(&mut h, Key::Home);
    key(&mut h, Key::ArrowDown);
    assert_eq!(h.state().active_place(), Some(h.state().columns));
    key(&mut h, Key::Home);
    h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowRight);
    h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowRight);
    h.run_steps(3);
    assert_eq!(h.state().selected.len(), 3);
    key(&mut h, Key::Num2);
    assert!(h.state().selected.iter().all(|i| marks(&h, *i).rating == 2));
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.run_steps(3);
    assert_eq!(h.state().selected.len(), 12);
    // Avance automatique.
    key(&mut h, Key::Home);
    h.state_mut().settings.auto_advance = true;
    key(&mut h, Key::Num5);
    assert_eq!(h.state().active_place(), Some(1));
    // Les photos n'ont pas bougé, et les XMP sont là.
    h.state().engine.save_metadata_now();
    assert_eq!(photos(&h.dir.join("Photos")), before);
    let xmp = walk_xmp(&h.dir.join("Photos"));
    assert!(xmp >= 3, "{xmp} XMP");
}

fn walk_xmp(d: &Path) -> usize {
    std::fs::read_dir(d).unwrap().flatten().map(|e| if e.path().is_dir() { walk_xmp(&e.path()) } else { e.path().extension().is_some_and(|x| x == "xmp") as usize }).sum()
}

#[test]
fn loupe_zoom_et_plein_ecran() {
    let mut h = harness("loupe", 6);
    key(&mut h, Key::E);
    settle(&mut h);
    assert_eq!(h.state().mode, Mode::Loupe);
    key(&mut h, Key::ArrowRight);
    assert_eq!(h.state().active_place(), Some(1));
    key(&mut h, Key::Z);
    assert_eq!(h.state().zoom.scale, Some(1.0));
    click(&mut h, pos2(720.0, 400.0), Modifiers::NONE);
    assert_eq!(h.state().zoom.scale, None);
    key(&mut h, Key::F);
    assert!(h.state().full);
    assert!(h.query_by_label("Toutes les photos").is_none(), "aucune interface en plein écran");
    key(&mut h, Key::ArrowRight);
    key(&mut h, Key::P);
    assert_eq!(marks(&h, active(&h)).flag, Flag::Pick);
    key(&mut h, Key::Escape);
    assert!(!h.state().full && h.state().mode == Mode::Loupe);
    key(&mut h, Key::G);
    assert_eq!(h.state().mode, Mode::Grid);
}

#[test]
fn souris_dans_la_grille() {
    let mut h = harness("souris", 12);
    h.state_mut().settings.filmstrip = false;
    h.run_steps(3);
    let at = |h: &H, n: &str| h.get_by_label(n).rect().center();
    let (a, c) = (at(&h, "IMG_002.jpg"), at(&h, "IMG_005.jpg"));
    click(&mut h, a, Modifiers::NONE);
    assert_eq!(h.state().selected.len(), 1);
    click(&mut h, c, Modifiers::COMMAND);
    assert_eq!(h.state().selected.len(), 2);
    click(&mut h, a, Modifiers::NONE);
    click(&mut h, c, Modifiers::SHIFT);
    assert_eq!(h.state().selected.len(), 4, "de 002 à 005");
    // Étoiles du panneau de droite.
    h.get_all_by_label("Étoile 3").last().unwrap().click();
    h.run_steps(3);
    assert!(h.state().selected.iter().all(|i| marks(&h, *i).rating == 3));
}

#[test]
fn mots_cles_et_filtres() {
    let mut h = harness("mots", 9);
    let ctx = h.ctx.clone();
    h.state_mut().add_keywords(&ctx, "Lieu|Paris, mer");
    h.run_steps(3);
    let a = active(&h);
    assert_eq!(marks(&h, a).keywords, ["Lieu|Paris", "mer"]);
    std::thread::sleep(Duration::from_millis(450));
    settle(&mut h);
    // Complétion : « par » + flèche + Entrée.
    key(&mut h, Key::ArrowRight);
    run(&mut h, Cmd::Keywords);
    h.event(Event::Text("par".into()));
    h.run_steps(3);
    key(&mut h, Key::ArrowDown);
    key(&mut h, Key::Enter);
    let b = active(&h);
    assert_ne!(a, b);
    assert_eq!(marks(&h, b).keywords, ["Lieu|Paris"]);
    // Une lettre tapée dans le champ n'est pas un raccourci.
    h.event(Event::Text("p".into()));
    key(&mut h, Key::P);
    assert_eq!(marks(&h, b).flag, Flag::None);
    key(&mut h, Key::Escape);

    h.state_mut().filter.keyword = Some("Lieu".into());
    h.state_mut().stale = true;
    h.run_steps(3);
    assert_eq!(h.state().photos, [a, b]);
    h.state_mut().filter.keyword = Some("mer".into());
    h.state_mut().stale = true;
    h.run_steps(3);
    assert_eq!(h.state().photos, [a]);
    run(&mut h, Cmd::ClearFilters);
    assert_eq!(h.state().photos.len(), 9);
    // Recherche par nom, dans la barre.
    run(&mut h, Cmd::Search);
    h.event(Event::Text("007".into()));
    h.run_steps(3);
    assert_eq!(h.state().photos.len(), 1);
    key(&mut h, Key::Escape);
    h.run_steps(2);
    assert_eq!(h.state().photos.len(), 9);
    // Dossier : sous-dossiers compris.
    h.get_by_label("Été").click();
    h.run_steps(3);
    assert_eq!(h.state().photos.len(), 3);
}

#[test]
fn preferences() {
    let mut h = harness("prefs", 2);
    run(&mut h, Cmd::Settings);
    h.get_by_label("Métadonnées (XMP)").click();
    h.run_steps(3);
    h.get_by_label("À la demande, avec « Enregistrer les métadonnées » (⌘S)").click();
    h.run_steps(3);
    assert_eq!(h.state().settings.xmp, XmpMode::Manual);
    key(&mut h, Key::Escape);
    assert!(h.state().dialogs.is_empty());
    key(&mut h, Key::Num3);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(walk_xmp(&h.dir.join("Photos")), 0, "rien sans demande");
    h.key_press_modifiers(Modifiers::COMMAND, Key::S);
    h.run_steps(3);
    let t = Instant::now();
    while walk_xmp(&h.dir.join("Photos")) == 0 {
        assert!(t.elapsed() < Duration::from_secs(5), "⌘S écrit");
        h.step();
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn bibliotheque_vide() {
    let mut h = harness("vide", 0);
    assert!(h.query_all_by_label("Ajouter un dossier…").count() == 2);
    for k in [Key::P, Key::Num3, Key::ArrowRight, Key::E, Key::F, Key::Z, Key::End] {
        key(&mut h, k);
    }
    assert!(h.state().photos.is_empty() && !h.state().full);
    shot(&mut h, "vide");
}

/// Cent mille photos d'un disque débranché : l'interface doit rester sous 8 ms par image (120 Hz).
/// Mesure en version optimisée : `cargo test --release -p shelfcraft-ui cent_mille -- --ignored --nocapture`.
#[test]
#[ignore = "mesure, à lancer en version optimisée"]
fn cent_mille_photos() {
    use shelfcraft_catalog::{Db, Write};
    let h = harness("cent-mille", 0);
    let H { h: first, dir, _one: one } = h;
    drop(first);
    let mut w = vec![Write::Volume("X".into(), "Archives".into()), Write::Source(Source { id: 1, volume: "X".into(), path: "Photos".into(), active: true })];
    w.extend((0..100).map(|k| Write::Folder(Folder { id: k + 1, volume: "X".into(), path: if k == 0 { "Photos".into() } else { format!("Photos/{k:03}") } })));
    w.extend((0..100_000i64).map(|k| {
        let shot = Shot { taken: Some(1_700_000_000 + k * 37 % 9_000_000), camera: Some(["DC-S5M2", "Canon EOS 700D"][(k % 2) as usize].into()), width: 6000, height: 4000, ..Default::default() };
        let marks = Marks { rating: (k % 6) as u8, keywords: vec![format!("Lieu|Ville {}", k % 50)], ..Default::default() };
        let p = Photo { id: k + 1, folder: k % 100 + 1, name: format!("IMG_{k:06}.RW2"), kind: Kind::Rw2, size: 1, mtime: k, added: k, print: 0, ready: true, missing: false, error: None, shot, marks, unsaved: false, xmp_error: None };
        Write::Photo(Box::new((p, Synced::default())))
    }));
    Db::open(&shelfcraft_catalog::path()).map_err(|e| e.to_string()).unwrap().write(&w).unwrap();
    let t = Instant::now();
    let mut h = open(dir, Vec::new(), one);
    println!("ouverture : {:?}", t.elapsed());
    assert_eq!(h.state().photos.len(), 100_000);
    shot(&mut h, "cent-mille");
    let mut times = Vec::new();
    for k in 0..300 {
        let m = egui::MouseWheelUnit::Point;
        h.event(Event::PointerMoved(pos2(700.0, 400.0)));
        h.event(Event::MouseWheel { unit: m, delta: vec2(0.0, -4000.0), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Unknown, modifiers: Modifiers::NONE });
        if k % 10 == 0 {
            h.key_press(Key::ArrowDown);
        }
        h.step();
        times.push(h.state().last_dt * 1000.0);
    }
    times.sort_by(f32::total_cmp);
    println!("défilement : médiane {:.2} ms, 99 % {:.2} ms, pire {:.2} ms", times[150], times[297], times[299]);
    for (n, f) in [("note", Filter { rating: Some((Cmp::AtLeast, 4)), ..Default::default() }), ("nom", Filter { text: "0421".into(), ..Default::default() }), ("mot-clé", Filter { keyword: Some("Lieu|Ville 7".into()), ..Default::default() })] {
        h.state_mut().filter = f;
        h.state_mut().stale = true;
        h.step();
        println!("filtre {n} : {} photos, image en {:.1} ms", h.state().photos.len(), h.state().last_dt * 1000.0);
    }
    run(&mut h, Cmd::ClearFilters);
    let t = Instant::now();
    run(&mut h, Cmd::SelectAll);
    println!("tout sélectionner : {:?}", t.elapsed());
    key(&mut h, Key::Num3);
    println!("note sur 100 000 : image la plus longue {:.0} ms", h.state().last_dt * 1000.0);
    assert!(times[297] < 8.0);
}

#[test]
fn captures() {
    let Some(photos) = std::env::var_os("SHELFCRAFT_PHOTOS").map(PathBuf::from) else { return };
    let mut h = harness("captures", 0);
    h.state_mut().add_folders(std::slice::from_ref(&photos));
    settle(&mut h);
    std::thread::sleep(Duration::from_millis(500));
    settle(&mut h);
    shot(&mut h, "grille");
    let list: Vec<PhotoId> = h.state().photos.iter().copied().take(8).collect();
    for (k, id) in list.iter().enumerate() {
        let e = h.state().engine.clone();
        use shelfcraft_engine::Change;
        e.mark(&[*id], &Change::Rating(k as u8 % 6), false);
        e.mark(&[*id], &Change::Flag([Flag::Pick, Flag::None, Flag::Reject][k % 3]), false);
        e.mark(&[*id], &Change::Label(Label::ALL.get(k).copied()), false);
        e.mark(&[*id], &Change::AddKeywords(vec!["Lieu|Besançon".into(), "voyage".into()]), false);
    }
    e_undo(&mut h);
    settle(&mut h);
    shot(&mut h, "grille-notes");
    for (name, page) in [("pref-general", Page::General), ("pref-dossiers", Page::Folders), ("pref-xmp", Page::Metadata), ("pref-raccourcis", Page::Keys), ("pref-agents", Page::Agents)] {
        h.state_mut().open_settings(page);
        h.run_steps(4);
        shot(&mut h, name);
        key(&mut h, Key::Escape);
    }
    run(&mut h, Cmd::Loupe);
    settle(&mut h);
    shot(&mut h, "loupe");
    run(&mut h, Cmd::Zoom);
    settle(&mut h);
    shot(&mut h, "loupe-100");
    run(&mut h, Cmd::FullScreen);
    run(&mut h, Cmd::Zoom);
    settle(&mut h);
    shot(&mut h, "plein-ecran");
    run(&mut h, Cmd::Grid);
    h.state_mut().settings.theme = Theme::Light;
    let ctx = h.ctx.clone();
    crate::theme::choose(&ctx, Theme::Light);
    i18n::set_ui(Lang::from_code("en").unwrap());
    settle(&mut h);
    shot(&mut h, "grid-light-en");
    run(&mut h, Cmd::Loupe);
    settle(&mut h);
    shot(&mut h, "loupe-light-en");
    i18n::set_ui(Lang::FR);
}

fn e_undo(h: &mut H) {
    let _ = h.state().engine.undo();
    let _ = h.state().engine.redo();
}
