//! Tests de bout en bout : la vraie interface, pilotée à la souris et au clavier, sur de vrais
//! fichiers. `SHELFCRAFT_SHOTS=<dossier>` enregistre des captures ; `SHELFCRAFT_PHOTOS=<dossier>`
//! remplace les images fabriquées par de vraies photos dans le test des captures.

use crate::app::{App, Mode, Start};
use crate::commands::Cmd;
use crate::settings::Page;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, pos2, vec2};
use egui_kittest::{Harness, kittest::{NodeT, Queryable}};
use shelfcraft_core::settings::{HOME_VAR, Theme, XmpMode};
use shelfcraft_core::*;
use shelfcraft_core::frame::Frame as Frame2;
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
    let mut h = open(dir, folders, one);
    // La photo active est la première lue ; les tests partent de la première affichée.
    if photos > 0 {
        h.state_mut().go(0, false);
        settle(&mut h);
    }
    h
}

#[cfg(target_os = "macos")]
fn platform() -> Arc<dyn Platform> {
    Arc::new(shelfcraft_platform_macos::Mac)
}
#[cfg(not(target_os = "macos"))]
fn platform() -> Arc<dyn Platform> {
    Arc::new(shelfcraft_core::platform::Neutral)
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
    // Une vraie carte branchée pendant les tests n'ouvre rien.
    h.state_mut().settings.offer = Offer::Never;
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

/// Chaque langue dans chaque thème.
const LOOKS: [(&str, Theme, &str); 4] = [("", Theme::Dark, "fr"), ("-light-en", Theme::Light, "en"), ("-light-fr", Theme::Light, "fr"), ("-dark-en", Theme::Dark, "en")];

fn look(h: &mut H, theme: Theme, lang: &str) {
    i18n::set_ui(Lang::from_code(lang).unwrap());
    h.state_mut().settings.theme = theme;
    let ctx = h.ctx.clone();
    crate::theme::choose(&ctx, theme);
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

/// Une copie des vraies photos : les captures posent des notes, donc écrivent des XMP.
fn borrowed(h: &H, from: &Path) -> PathBuf {
    let to = h.dir.join("Vraies photos");
    std::fs::create_dir_all(&to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten().filter(|e| e.path().is_file()) {
        std::fs::copy(e.path(), to.join(e.file_name())).unwrap();
    }
    to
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

/// L'accueil ne vient qu'une fois, jamais à qui se sert déjà de l'app, et Échap le passe.
#[test]
fn accueil() {
    let mut h = harness("accueil", 3);
    h.state_mut().first_open();
    assert!(h.state().dialogs.is_empty() && h.state().settings.welcomed, "des dossiers sont déjà suivis");
    drop(h);

    let mut h = harness("accueil2", 0);
    h.state_mut().first_open();
    h.run_steps(3);
    h.get_by_label("English").click();
    h.run_steps(3);
    h.get_by_label("Light").click();
    h.run_steps(3);
    assert_eq!((h.state().settings.lang, h.state().settings.theme), (Some(Lang::EN), Theme::Light));
    h.get_by_label("Next").click();
    h.run_steps(3);
    let dir = h.dir.join("Photos");
    h.state_mut().add_folders(std::slice::from_ref(&dir));
    h.run_steps(3);
    assert!(h.query_by_label("Add another folder…").is_some());
    h.get_by_label("Back").click();
    h.run_steps(3);
    assert!(h.query_by_label("Welcome to ShelfCraft").is_some());
    // Entrée avance ; les raccourcis de tri dorment pendant ce temps.
    key(&mut h, Key::Enter);
    key(&mut h, Key::Enter);
    assert!(h.query_by_label("Cull with the keyboard").is_some());
    assert!(!h.state().settings.welcomed);
    key(&mut h, Key::Escape);
    assert!(h.state().dialogs.is_empty() && h.state().settings.welcomed && Settings::load().welcomed);
    h.state_mut().first_open();
    assert!(h.state().dialogs.is_empty(), "une seule fois");
    run(&mut h, Cmd::Welcome);
    assert_eq!(h.state().dialogs.len(), 1, "mais le menu Aide le rouvre");
    i18n::set_ui(Lang::FR);
}

/// ⌘/ ouvre et ferme l'aide-mémoire, qui suit les raccourcis modifiés.
#[test]
fn aide_memoire() {
    let mut h = harness("aide", 2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Slash);
    h.run_steps(3);
    assert!(h.query_by_label("Retenir : P").is_some());
    h.key_press_modifiers(Modifiers::COMMAND, Key::Slash);
    h.run_steps(3);
    assert!(h.state().dialogs.is_empty());
    h.state_mut().settings.shortcuts = [("Flag(Pick)".to_string(), "Shift+P".to_string()), ("Compare".into(), String::new())].into();
    crate::commands::set_custom(&h.state().settings.shortcuts);
    run(&mut h, Cmd::Cheat);
    assert!(h.query_by_label("Retenir : P").is_none());
    let sheet = crate::welcome::sheet();
    assert!(!sheet.iter().flatten().flat_map(|g| &g.1).any(|l| l.0 == "Comparaison"), "sans touche, sans ligne");
    h.get_by_label("Modifier les raccourcis…").click();
    h.run_steps(3);
    assert!(matches!(h.state().dialogs[..], [crate::dialogs::Dialog::Settings(Page::Keys)]));
    crate::commands::set_custom(&Default::default());
}

/// Une nouvelle version s'annonce sans interrompre ; ignorée, elle ne revient pas d'elle-même.
#[test]
fn mises_a_jour() {
    use crate::update::Version;
    let mut h = harness("maj", 2);
    let (new, now) = (Version::read("99.0.0").unwrap(), Version::here());
    h.state_mut().told_version(Err("hors ligne".into()));
    h.state_mut().told_version(Ok(now));
    h.run_steps(3);
    assert!(h.state().dialogs.is_empty() && h.state().toast.is_none() && h.state().updates.found.is_none());
    h.state_mut().told_version(Ok(new));
    h.run_steps(3);
    assert!(h.state().dialogs.is_empty(), "rien ne s'ouvre pendant le tri");
    key(&mut h, Key::P);
    assert_eq!(marks(&h, active(&h)).flag, Flag::Pick);
    h.get_by_label("ShelfCraft 99.0.0 est disponible").click();
    h.run_steps(3);
    shot(&mut h, "v10-maj");
    h.get_by_label("Ignorer cette version").click();
    h.run_steps(3);
    h.state_mut().told_version(Ok(new));
    assert!(h.state().updates.found.is_none() && h.state().dialogs.is_empty());
    assert!(Settings::load().updates_at > 0);
    // Coupée : aucune demande au lancement.
    h.state_mut().settings.updates = false;
    h.state_mut().settings.welcomed = true;
    h.state_mut().settings.updates_at = 0;
    h.state_mut().updates.armed = true;
    h.run_steps(3);
    assert!(!h.state().updates.armed && !h.state().updates.busy());
}

/// Les écrans de la V0.9, dans chaque langue et chaque thème.
#[test]
fn captures_accueil() {
    if std::env::var_os("SHELFCRAFT_SHOTS").is_none() {
        return;
    }
    let mut h = harness("captures9", 0);
    for (tag, theme, lang) in LOOKS {
        look(&mut h, theme, lang);
        h.run_steps(3);
        shot(&mut h, &format!("v9-vide{tag}"));
        run(&mut h, Cmd::Welcome);
        for k in 1..=4 {
            shot(&mut h, &format!("v9-accueil{k}{tag}"));
            key(&mut h, Key::Enter);
        }
        h.state_mut().dialogs.clear();
        run(&mut h, Cmd::Cheat);
        shot(&mut h, &format!("v9-aide{tag}"));
        key(&mut h, Key::Escape);
    }
    i18n::set_ui(Lang::FR);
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
    for (n, f) in [("note", Filter { rating: Some((Cmp::AtLeast, 4)), ..Default::default() }), ("nom", Filter { text: "0421".into(), ..Default::default() }), ("mot-clé", Filter { keyword: Some("Lieu|Ville 7".into()), ..Default::default() }), ("partout", Filter { query: "lumix 0421 ville".into(), ..Default::default() }), ("partout 2", Filter { query: "dc-s5m2 ville".into(), ..Default::default() })] {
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
    // Une collection dynamique et mille piles : la grille reste fluide.
    let e = h.state().engine.clone();
    let smart = Content::Smart(Smart { filter: Filter { query: "ville 7".into(), ..Default::default() }, folder: None });
    e.create_collection("Ville 7", None, smart, &[], false).unwrap();
    let ids = h.state().photos.clone();
    let t = Instant::now();
    ids.chunks(3).take(300).for_each(|c| e.stack(c, true, false).unwrap());
    println!("300 piles : {:?}", t.elapsed());
    let mut worst = (0.0f32, 0.0f32);
    for k in 0..60 {
        h.step();
        std::thread::sleep(Duration::from_millis(10));
        let dt = h.state().last_dt * 1000.0;
        if k < 3 { worst.0 = worst.0.max(dt) } else { worst.1 = worst.1.max(dt) }
    }
    println!("après les piles : première image {:.1} ms, puis {:.1} ms au pire", worst.0, worst.1);
    run(&mut h, Cmd::Compare);
    let mut times2 = Vec::new();
    for k in 0..120 {
        h.event(Event::PointerMoved(pos2(500.0 + k as f32, 400.0)));
        if k % 12 == 0 {
            h.key_press(Key::ArrowRight);
        }
        h.step();
        times2.push(h.state().last_dt * 1000.0);
    }
    times2.sort_by(f32::total_cmp);
    println!("comparaison : médiane {:.2} ms, pire {:.2} ms", times2[60], times2[119]);
    // La fenêtre de rangement, toutes les photos dedans.
    run(&mut h, Cmd::Grid);
    h.state_mut().open_sort(Some(Scope::All), None);
    let (t, mut worst, mut table) = (Instant::now(), 0.0f32, Vec::new());
    while h.query_by_label("Simulation…").is_some() || t.elapsed() < Duration::from_millis(1500) {
        assert!(t.elapsed() < Duration::from_secs(20));
        h.step();
        worst = worst.max(h.state().last_dt * 1000.0);
        std::thread::sleep(Duration::from_millis(4));
    }
    for _ in 0..120 {
        h.event(Event::PointerMoved(pos2(900.0, 400.0)));
        h.event(Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, -4000.0), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Unknown, modifiers: Modifiers::NONE });
        h.step();
        table.push(h.state().last_dt * 1000.0);
    }
    table.sort_by(f32::total_cmp);
    println!("rangement : pire image pendant la simulation {worst:.1} ms ; tableau : médiane {:.2} ms, pire {:.2} ms", table[60], table[119]);
    assert!(times[297] < 8.0);
}

#[test]
fn captures() {
    let Some(photos) = std::env::var_os("SHELFCRAFT_PHOTOS").map(PathBuf::from) else { return };
    let mut h = harness("captures", 0);
    let photos = borrowed(&h, &photos);
    // L'import, avant que ces photos soient dans la bibliothèque.
    let dest = h.dir.join("Photos");
    h.state_mut().settings.import = ImportPrefs { dest: Some(dest), subfolders: true, project: "Vosges".into(), ..Default::default() };
    for (name, theme, lang) in [("import", Theme::Dark, "fr"), ("import-light-en", Theme::Light, "en")] {
        i18n::set_ui(Lang::from_code(lang).unwrap());
        h.state_mut().settings.theme = theme;
        let ctx = h.ctx.clone();
        crate::theme::choose(&ctx, theme);
        read_card(&mut h, &photos);
        let v = h.state_mut().import.as_mut().unwrap();
        (v.mode, v.rename) = (ImportMode::Copy, true);
        h.run_steps(3);
        std::thread::sleep(Duration::from_millis(600));
        settle(&mut h);
        shot(&mut h, name);
        key(&mut h, Key::Escape);
        h.state_mut().open_settings(Page::Import);
        h.run_steps(4);
        shot(&mut h, &format!("pref-{name}"));
        key(&mut h, Key::Escape);
    }
    i18n::set_ui(Lang::FR);
    h.state_mut().settings.theme = Theme::Dark;
    let ctx = h.ctx.clone();
    crate::theme::choose(&ctx, Theme::Dark);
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

/// Les écrans de la V0.3, dans les deux thèmes et les deux langues.
#[test]
fn captures_organisation() {
    let Some(photos) = std::env::var_os("SHELFCRAFT_PHOTOS").map(PathBuf::from) else { return };
    let mut h = harness("captures3", 0);
    let photos = borrowed(&h, &photos);
    h.state_mut().add_folders(std::slice::from_ref(&photos));
    settle(&mut h);
    let all = h.state().photos.clone();
    let e = h.state().engine.clone();
    let filter = Filter { rating: Some((Cmp::AtLeast, 4)), ..Default::default() };
    let set = e.create_collection("Vosges 2026", None, Content::Set, &[], false).unwrap();
    let album = e.create_collection("À imprimer", Some(set), Content::Album, &all[..5.min(all.len())], false).unwrap();
    e.create_collection("Quatre étoiles et plus", Some(set), Content::Smart(Smart { filter: filter.clone(), folder: None }), &[], false).unwrap();
    e.collect(QUICK, &all[1..3], true, false).unwrap();
    e.mark(&all[..4], &shelfcraft_engine::Change::Rating(4), false);
    e.stack(&all[4..7.min(all.len())], true, false).unwrap();
    for (tag, theme, lang) in LOOKS {
        i18n::set_ui(Lang::from_code(lang).unwrap());
        h.state_mut().settings.theme = theme;
        let ctx = h.ctx.clone();
        crate::theme::choose(&ctx, theme);
        h.state_mut().look_at(Scope::All);
        run(&mut h, Cmd::Grid);
        h.state_mut().select_only(all[1]);
        settle(&mut h);
        shot(&mut h, &format!("v3-grille{tag}"));
        run(&mut h, Cmd::Compare);
        settle(&mut h);
        shot(&mut h, &format!("v3-comparaison{tag}"));
        run(&mut h, Cmd::Zoom);
        settle(&mut h);
        shot(&mut h, &format!("v3-comparaison-100{tag}"));
        run(&mut h, Cmd::Grid);
        h.state_mut().selected = all[..5.min(all.len())].iter().copied().collect();
        run(&mut h, Cmd::Survey);
        settle(&mut h);
        shot(&mut h, &format!("v3-ensemble{tag}"));
        run(&mut h, Cmd::Grid);
        h.state_mut().look_at(Scope::Collection(album));
        h.state_mut().open_settings(Page::Info);
        h.run_steps(4);
        shot(&mut h, &format!("v3-pref-infos{tag}"));
        key(&mut h, Key::Escape);
        h.state_mut().filter = filter.clone();
        run(&mut h, Cmd::NewSmart);
        h.run_steps(4);
        shot(&mut h, &format!("v3-dynamique{tag}"));
        key(&mut h, Key::Escape);
        run(&mut h, Cmd::ClearFilters);
        for k in 1..4 {
            run(&mut h, Cmd::Space(k));
            settle(&mut h);
            shot(&mut h, &format!("v3-espace{k}{tag}"));
        }
        run(&mut h, Cmd::Space(0));
    }
    i18n::set_ui(Lang::FR);
}

fn e_undo(h: &mut H) {
    let _ = h.state().engine.undo();
    let _ = h.state().engine.redo();
}

/// Une « carte » : un dossier avec des photos de deux jours, et une vidéo.
fn card(h: &H) -> PathBuf {
    let d = h.dir.join("Carte/DCIM/100");
    std::fs::create_dir_all(&d).unwrap();
    for k in 0..8u8 {
        let p = d.join(format!("P{k:03}.jpg"));
        image::RgbImage::from_fn(300, 200, |x, _| image::Rgb([x as u8, k * 30, 90])).save(&p).unwrap();
        let day = 1_760_000_000 + (k as u64 / 5) * 86_400;
        std::fs::File::options().write(true).open(&p).unwrap().set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(day)).unwrap();
    }
    std::fs::write(d.join("V1.MP4"), b"video").unwrap();
    h.dir.join("Carte")
}

fn until(h: &mut H, what: &str, ok: impl Fn(&App) -> bool) {
    let t = Instant::now();
    while !ok(h.state()) {
        assert!(t.elapsed() < Duration::from_secs(30), "{what}");
        h.step();
        std::thread::sleep(Duration::from_millis(15));
    }
    h.run_steps(3);
}

fn chosen(h: &H) -> usize {
    h.state().import.as_ref().unwrap().chosen().len()
}

fn read_card(h: &mut H, root: &Path) {
    h.state_mut().open_import(Some(root));
    until(h, "lecture de la carte", |a| a.import.as_ref().is_some_and(|v| v.browse.as_ref().is_some_and(|b| b.shelf().done())));
    settle(h);
}

#[test]
fn fenetre_d_import() {
    let mut h = harness("import", 0);
    let root = card(&h);
    let before = photos(&root);
    let dest = h.dir.join("Arrivée");
    std::fs::create_dir_all(&dest).unwrap();
    h.state_mut().settings.import = ImportPrefs { dest: Some(dest.clone()), subfolders: true, ..Default::default() };
    read_card(&mut h, &root);
    h.state_mut().import.as_mut().unwrap().mode = ImportMode::Copy;
    h.run_steps(4);
    assert_eq!(chosen(&h), 8);
    h.get_by_label("Tout décocher").click();
    h.run_steps(3);
    assert_eq!(chosen(&h), 0);
    // Une case, puis ⇧ jusqu'à la quatrième.
    let at = |h: &H, n: &str| h.get_by_label(n).rect().center();
    let (a, d) = (at(&h, "P000.jpg"), at(&h, "P003.jpg"));
    click(&mut h, a, Modifiers::NONE);
    assert_eq!(chosen(&h), 1);
    click(&mut h, d, Modifiers::SHIFT);
    assert_eq!(chosen(&h), 4);
    // Tout le second jour.
    let second = h.get_all_by_role(egui::accesskit::Role::CheckBox).filter_map(|n| n.accesskit_node().label()).filter(|l| l.starts_with("Tout le")).nth(1).unwrap();
    h.get_by_label(&second).click();
    h.run_steps(3);
    assert_eq!(chosen(&h), 7);
    // Les touches de tri ne traversent pas la fenêtre.
    key(&mut h, Key::P);
    assert!(h.state().import.is_some());
    assert!(!h.state().import.as_ref().unwrap().rename, "le renommage est toujours décoché au départ");
    h.get_by_label("Renommer les copies").click();
    h.run_steps(3);
    h.state_mut().settings.import.rename = "Mer-{compteur:2}".into();
    std::thread::sleep(Duration::from_millis(200));
    settle(&mut h);
    shot(&mut h, "import-test");
    h.get_by_label("Importer 7 photos").click();
    h.run_steps(3);
    assert!(h.state().import.is_none(), "la fenêtre se ferme, le tri peut commencer");
    until(&mut h, "import", |a| !a.engine.importing() && a.photos.len() == 7);
    assert!(matches!(h.state().scope, Scope::Import(_)));
    settle(&mut h);
    let copies = photos(&dest);
    assert_eq!(copies.len(), 7);
    assert!(copies.iter().all(|c| c.0.file_name().unwrap().to_string_lossy().starts_with("Mer-") && before.iter().any(|b| b.1 == c.1)));
    assert_eq!(photos(&root), before, "la carte n'a pas bougé");
    until(&mut h, "compteurs", |a| a.facets.recent == 7);
    assert!(h.query_by_label("Imports récents").is_some());
    shot(&mut h, "import-fini");
    // La fois suivante, seule la huitième est nouvelle.
    read_card(&mut h, &root);
    h.state_mut().import.as_mut().unwrap().mode = ImportMode::Copy;
    h.run_steps(3);
    assert_eq!(chosen(&h), 1);
    assert!(!h.state().import.as_ref().unwrap().rename);
    key(&mut h, Key::Escape);
    assert!(h.state().import.is_none());
    run(&mut h, Cmd::Imports);
    assert!(h.query_by_label("Historique des imports").is_some());
    shot(&mut h, "historique");
}

#[test]
fn disque_branche_et_agent() {
    use shelfcraft_engine::{Ask, Mounted, Phase};
    let mut h = harness("branche", 3);
    let root = card(&h);
    let ctx = h.ctx.clone();
    let plug = |h: &mut H, uuid: &str, card: bool, read_only: bool, offer: Offer| {
        let a = h.state_mut();
        a.settings.offer = offer;
        (a.banner, a.dialogs) = (None, Vec::new());
        a.plugged_in(&ctx, Mounted { volume: Volume { uuid: uuid.into(), name: "D".into(), mount: root.clone(), removable: true, read_only }, card });
        let seen = (a.dialogs.len(), a.banner.is_some());
        (a.banner, a.dialogs) = (None, Vec::new());
        a.settings.offer = Offer::Never;
        seen
    };
    assert_eq!(plug(&mut h, "N", true, false, Offer::Window), (1, false));
    assert_eq!(plug(&mut h, "N", true, false, Offer::Banner), (0, true));
    assert_eq!(plug(&mut h, "N", true, false, Offer::Never), (0, false));
    assert_eq!(plug(&mut h, "N", false, true, Offer::Window), (0, false), "image disque d'un logiciel");
    assert_eq!(plug(&mut h, "N", true, true, Offer::Window), (1, false), "carte verrouillée");
    let v = Volume { uuid: "ABC".into(), name: "LUMIX".into(), mount: root.clone(), removable: true, ..Default::default() };
    h.state_mut().dialogs.push(crate::dialogs::Dialog::Plugged(Mounted { volume: v.clone(), card: true }, OnPlug::Ask));
    h.run_steps(3);
    shot(&mut h, "branche");
    h.get_by_label("Ignorer ce volume").click();
    h.run_steps(3);
    h.get_by_label("Ignorer").click();
    h.run_steps(3);
    assert!(h.state().dialogs.is_empty() && h.state().import.is_none());
    assert_eq!(Settings::load().volumes.get("ABC").map(|r| r.on_plug), Some(OnPlug::Ignore), "retenu");
    assert_eq!(plug(&mut h, "ABC", true, false, Offer::Window), (0, false), "ignoré");
    // L'agent demande : rien sans clic, et Entrée ne vaut pas accord.
    let dest = h.dir.join("Agent");
    std::fs::create_dir_all(&dest).unwrap();
    let e = h.state().engine.clone();
    let b = e.browse(&root).unwrap();
    while !b.shelf().done() {
        std::thread::sleep(Duration::from_millis(10));
    }
    let ids = b.shelf().items.iter().map(|p| p.id).collect();
    let ask = || Ask::new(&b, &ids, ImportOptions { dest: dest.clone(), ..Default::default() }, true);
    e.ask_import(ask()).unwrap();
    until(&mut h, "demande", |a| !a.dialogs.is_empty());
    shot(&mut h, "agent");
    key(&mut h, Key::Enter);
    assert_eq!(h.state().dialogs.len(), 1);
    h.get_by_label("Refuser").click();
    h.run_steps(3);
    assert_eq!(e.import_state().unwrap().phase, Phase::Refused);
    assert!(photos(&dest).is_empty());
    e.ask_import(ask()).unwrap();
    until(&mut h, "demande", |a| !a.dialogs.is_empty());
    h.get_by_label("Importer").click();
    h.run_steps(3);
    until(&mut h, "import", |a| !a.engine.importing());
    assert_eq!((e.import_state().unwrap().phase, photos(&dest).len()), (Phase::Done, 8));
    b.cancel();
}

#[test]
fn comparaison_et_ensemble() {
    let mut h = harness("comparaison", 9);
    let before = photos(&h.dir.join("Photos"));
    let all = h.state().photos.clone();
    key(&mut h, Key::C);
    settle(&mut h);
    assert_eq!(h.state().mode, Mode::Compare);
    assert_eq!(h.state().compare.pair, [all[0], all[1]]);
    // Les flèches changent la candidate, qui reçoit les notes.
    key(&mut h, Key::ArrowRight);
    assert_eq!(h.state().compare.pair, [all[0], all[2]]);
    key(&mut h, Key::Num4);
    assert_eq!((marks(&h, all[2]).rating, marks(&h, all[0]).rating), (4, 0));
    // Échanger, puis garder la candidate.
    key(&mut h, Key::ArrowDown);
    assert_eq!(h.state().compare.pair, [all[2], all[0]]);
    key(&mut h, Key::ArrowUp);
    assert_eq!(h.state().compare.pair, [all[0], all[1]]);
    // Un clic zoome les deux côtés au même endroit ; glisser déplace les deux.
    let (left, right) = (pos2(480.0, 400.0), pos2(950.0, 400.0));
    click(&mut h, right, Modifiers::NONE);
    assert_eq!(h.state().zoom.scale, Some(1.0));
    click(&mut h, right, Modifiers::NONE);
    assert_eq!(h.state().zoom.scale, None);
    click(&mut h, left, Modifiers::NONE);
    assert_eq!(active(&h), all[0], "la photo cliquée reçoit les notes");
    key(&mut h, Key::Num2);
    assert_eq!(marks(&h, all[0]).rating, 2);
    // La candidate sort du filtre : la suivante prend sa place.
    h.state_mut().filter.flags = vec![Flag::None];
    h.state_mut().stale = true;
    h.run_steps(3);
    h.state_mut().next_candidate(1);
    let c = h.state().compare.pair[1];
    key(&mut h, Key::X);
    h.run_steps(3);
    assert!(h.state().compare.pair[0] == all[0] && h.state().compare.pair[1] != c);
    run(&mut h, Cmd::ClearFilters);

    // Ensemble : quatre photos, on en retire une.
    run(&mut h, Cmd::Grid);
    h.state_mut().selected = all[..4].iter().copied().collect();
    h.state_mut().active = Some(all[0]);
    key(&mut h, Key::N);
    settle(&mut h);
    assert_eq!(h.state().mode, Mode::Survey);
    key(&mut h, Key::ArrowRight);
    assert_eq!((active(&h), h.state().selected.len()), (all[1], 4));
    key(&mut h, Key::P);
    assert!(marks(&h, all[1]).flag == Flag::Pick && marks(&h, all[3]).flag == Flag::None, "seule l'active est notée");
    let name = h.state().engine.library().get(all[1]).unwrap().name.clone();
    let r = h.get_all_by_label(&name).map(|n| n.rect()).max_by(|a, b| a.area().total_cmp(&b.area())).unwrap();
    h.event(Event::PointerMoved(r.center()));
    h.run_steps(3);
    h.get_by_label(&format!("Retirer {name} de l'ensemble")).click();
    h.run_steps(3);
    assert!(h.state().selected.len() == 3 && !h.state().selected.contains(&all[1]));
    assert_eq!(active(&h), all[2]);
    // I : jeu 1, jeu 2, rien.
    let i = |h: &H| h.state().settings.info;
    assert_eq!(i(&h), 1);
    key(&mut h, Key::I);
    assert_eq!(i(&h), 2);
    key(&mut h, Key::I);
    assert_eq!(i(&h), 0);
    h.state().engine.save_metadata_now();
    assert_eq!(photos(&h.dir.join("Photos")), before);
}

#[test]
fn collections_et_piles_a_la_souris() {
    let mut h = harness("collections", 9);
    let all = h.state().photos.clone();
    let count = |h: &H, id| h.state().counts.get(&id).copied().unwrap_or(0);
    // B ajoute, B retire.
    key(&mut h, Key::B);
    until(&mut h, "rapide", |a| a.counts.get(&QUICK) == Some(&1));
    key(&mut h, Key::B);
    until(&mut h, "rapide vide", |a| a.counts.get(&QUICK) == Some(&0));
    // Nouvelle collection avec les photos choisies.
    h.state_mut().selected = all[..3].iter().copied().collect();
    run(&mut h, Cmd::NewCollection);
    h.event(Event::Text("Mariage".into()));
    h.run_steps(2);
    key(&mut h, Key::Enter);
    assert!(h.state().dialogs.is_empty());
    settle(&mut h);
    let Scope::Collection(album) = h.state().scope.clone() else { panic!("la collection est affichée") };
    assert_eq!(h.state().photos.len(), 3);
    // Suppr retire de la collection, pas du disque.
    h.state_mut().select_only(all[0]);
    key(&mut h, Key::Delete);
    settle(&mut h);
    assert_eq!(h.state().photos.len(), 2);
    assert_eq!(photos(&h.dir.join("Photos")).len(), 9);
    // Glisser une photo sur la collection.
    h.state_mut().look_at(Scope::All);
    settle(&mut h);
    let name = h.state().engine.library().get(all[5]).unwrap().name.clone();
    let from = h.get_all_by_label(&name).next().unwrap().rect().center();
    let to = h.get_all_by_label("Mariage").map(|n| n.rect().center()).find(|p| p.x < 236.0).unwrap();
    h.event(Event::PointerMoved(from));
    h.step();
    h.event(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    for k in 1..=6 {
        h.event(Event::PointerMoved(from + (to - from) * k as f32 / 6.0));
        h.step();
    }
    h.event(Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.run_steps(3);
    assert!(h.state().engine.library().members[&album].contains(&all[5]));
    // Dynamique : les filtres en cours, puis elle suit les notes.
    h.state_mut().filter.rating = Some((Cmp::AtLeast, 5));
    run(&mut h, Cmd::NewSmart);
    h.event(Event::Text("Cinq étoiles".into()));
    h.run_steps(2);
    h.get_by_label("Créer").click();
    h.run_steps(3);
    run(&mut h, Cmd::ClearFilters);
    settle(&mut h);
    let Scope::Collection(smart) = h.state().scope.clone() else { panic!() };
    assert_eq!(h.state().photos.len(), 0);
    let e = h.state().engine.clone();
    e.mark(&all[..2], &shelfcraft_engine::Change::Rating(5), false);
    until(&mut h, "suit les notes", move |a| a.photos.len() == 2 && a.counts.get(&smart) == Some(&2));
    assert_eq!(count(&h, album), 3);

    // Recherche partout, puis retour à la collection.
    h.state_mut().look_at(Scope::Collection(album));
    run(&mut h, Cmd::Search);
    h.event(Event::Text("mariage 0".into()));
    h.run_steps(3);
    assert_eq!((h.state().photos.len(), &h.state().scope), (3, &Scope::All));
    key(&mut h, Key::Escape);
    h.run_steps(3);
    assert_eq!(h.state().scope, Scope::Collection(album));
    h.state_mut().look_at(Scope::All);
    h.run_steps(3);

    // Piles : ⌘G, S pour ouvrir, une note sur la pile fermée ne touche que la couverture.
    h.state_mut().selected = all[..3].iter().copied().collect();
    h.state_mut().active = Some(all[1]);
    h.key_press_modifiers(Modifiers::COMMAND, Key::G);
    settle(&mut h);
    assert_eq!((h.state().photos.len(), active(&h)), (7, all[1]));
    key(&mut h, Key::Num3);
    assert_eq!((marks(&h, all[1]).rating, marks(&h, all[0]).rating), (3, 5));
    key(&mut h, Key::S);
    settle(&mut h);
    assert_eq!(h.state().photos.len(), 9);
    h.state_mut().select_only(all[2]);
    run(&mut h, Cmd::StackCover);
    key(&mut h, Key::S);
    settle(&mut h);
    assert!(h.state().photos.len() == 7 && h.state().photos.contains(&all[2]));
    h.get_all_by_label("Pile de 3 photos").next().unwrap().click();
    settle(&mut h);
    assert_eq!(h.state().photos.len(), 9);
    run(&mut h, Cmd::Unstack);
    settle(&mut h);
    assert!(h.state().engine.library().stacks.is_empty());

    // Un agent demande une suppression : rien sans accord.
    e.ask_user(shelfcraft_engine::Request::DropCollection(album)).unwrap();
    h.run_steps(3);
    key(&mut h, Key::Enter);
    assert!(e.library().collection(album).is_some(), "Entrée ne suffit pas");
    h.get_by_label("Refuser").click();
    h.run_steps(3);
    assert!(h.state().dialogs.is_empty() && e.library().collection(album).is_some());
    e.ask_user(shelfcraft_engine::Request::DropCollection(album)).unwrap();
    h.run_steps(3);
    h.get_by_label("Supprimer").click();
    h.run_steps(3);
    assert!(e.library().collection(album).is_none());
}

#[test]
fn panneaux_et_espaces() {
    use crate::docks::Pane;
    let mut h = harness("panneaux", 3);
    let wide = |h: &H| h.get_all_by_label("IMG_001.jpg").next().unwrap().rect().width();
    let open = |h: &H, p| h.state().pane_open(p);
    let cell = wide(&h);
    // Tab masque tout, puis rend la même disposition.
    let folders = h.get_by_label("Toutes les photos").rect();
    key(&mut h, Key::Tab);
    assert!(h.query_by_label("Toutes les photos").is_none() && !open(&h, Pane::Metadata));
    key(&mut h, Key::Tab);
    h.run_steps(3);
    let back = h.get_by_label("Toutes les photos").rect();
    assert!((folders.width() - back.width()).abs() < 1.0, "{folders} {back}");
    // Un côté à la fois ; l'autre garde sa largeur.
    let right = h.get_by_label_contains("Pivoter à gauche").rect();
    run(&mut h, Cmd::LeftPanel);
    h.run_steps(3);
    assert!(!open(&h, Pane::Folders) && open(&h, Pane::Rating));
    assert!((h.get_by_label_contains("Pivoter à gauche").rect().min.x - right.min.x).abs() < 1.5);
    // Rien ne glisse d'une image à l'autre.
    h.run_steps(60);
    assert_eq!(h.get_by_label_contains("Pivoter à gauche").rect().min.x, right.min.x);
    // Un panneau fermé revient avec ⌘K.
    run(&mut h, Cmd::Pane(Pane::Keywords));
    assert!(!open(&h, Pane::Keywords));
    run(&mut h, Cmd::Keywords);
    h.run_steps(3);
    assert!(open(&h, Pane::Keywords));
    run(&mut h, Cmd::LeftPanel);
    // Agrandir la fenêtre n'élargit que les photos.
    h.set_size(vec2(1800.0, 1000.0));
    h.run_steps(4);
    assert!((h.get_by_label("Toutes les photos").rect().width() - folders.width()).abs() < 2.0);
    h.set_size(vec2(1440.0, 900.0));
    h.run_steps(4);
    // Enregistrer un espace, en changer, y revenir.
    run(&mut h, Cmd::SaveSpace);
    h.event(Event::Text("Mon tri".into()));
    h.run_steps(2);
    key(&mut h, Key::Enter);
    assert_eq!(h.state().space_index(), Some(4));
    run(&mut h, Cmd::Space(1));
    assert!(!open(&h, Pane::Folders));
    run(&mut h, Cmd::Space(4));
    assert!(open(&h, Pane::Folders) && open(&h, Pane::Keywords));
    assert!((wide(&h) - cell).abs() < 3.0);
    run(&mut h, Cmd::Space(2));
    // Relancer retrouve l'espace et ses panneaux.
    let H { h: first, dir, _one: one } = h;
    drop(first);
    let mut h = open_again(dir, one);
    assert_eq!((h.state().space_index(), h.state().space_names().len()), (Some(2), 5));
    run(&mut h, Cmd::DeleteSpace("Mon tri".into()));
    assert_eq!(h.state().space_names().len(), 4);
}

fn open_again(dir: PathBuf, one: MutexGuard<'static, ()>) -> H {
    open(dir, Vec::new(), one)
}

// --- Rangement -----------------------------------------------------------------------------------------

/// Attend la simulation affichée, ou la fin d'un rangement.
fn sorted(h: &mut H) {
    let t = Instant::now();
    loop {
        settle(h);
        if !h.state().engine.sorting() && h.query_by_label("Simulation…").is_none() {
            return;
        }
        assert!(t.elapsed() < Duration::from_secs(30), "simulation trop longue");
    }
}
/// Le bouton le plus au-dessus : celui de la confirmation.
fn press(h: &mut H, label: &str) {
    h.get_all_by_label(label).last().unwrap().click();
    h.run_steps(4);
}
fn tree(h: &H) -> Vec<(PathBuf, blake3::Hash, SystemTime)> {
    let mut v = photos(&h.dir.join("Photos"));
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}

#[test]
fn ranger_par_regles_puis_annuler() {
    let mut h = harness("ranger", 6);
    let before = tree(&h);
    let ctx = h.ctx.clone();
    run(&mut h, Cmd::SortFiles);
    sorted(&mut h);
    // Un premier jeu tout prêt, par année et par mois ; rien ne bouge en regardant.
    assert_eq!(h.state().sort.as_ref().unwrap().set.rules.len(), 1);
    assert_eq!(tree(&h), before);
    press(&mut h, "Appliquer (6 fichiers)");
    assert_eq!(h.state().dialogs.len(), 1, "une confirmation");
    assert_eq!(tree(&h), before);
    press(&mut h, "Annuler");
    assert!(h.state().dialogs.is_empty() && h.state().sort.is_some());
    press(&mut h, "Appliquer (6 fichiers)");
    press(&mut h, "Appliquer (6 fichiers)");
    sorted(&mut h);
    assert!(h.state().sort.is_none() && h.state().dialogs.is_empty());
    let after = tree(&h);
    let hashes = |t: &[(PathBuf, blake3::Hash, SystemTime)]| t.iter().map(|x| *x.1.as_bytes()).collect::<std::collections::BTreeSet<_>>();
    assert_eq!((after.len(), hashes(&after)), (6, hashes(&before)));
    assert!(after.iter().all(|x| x.0.strip_prefix(h.dir.join("Photos")).unwrap().components().count() == 3), "{after:#?}");
    assert!(h.state().photos.len() == 6, "toujours dans la bibliothèque");
    // ⌘Z demande, avec le nombre de fichiers ; Échap ne fait rien.
    run(&mut h, Cmd::Undo);
    h.get_by_label("6 fichiers reviendront à leur place, XMP compris.");
    key(&mut h, Key::Escape);
    assert_eq!(tree(&h), after);
    // Et depuis le journal.
    run(&mut h, Cmd::Operations);
    shot(&mut h, "v4-journal");
    press(&mut h, "Annuler « Rangement par date »");
    press(&mut h, "Annuler le rangement (6 fichiers)");
    sorted(&mut h);
    assert_eq!(tree(&h), before);
    // Le jeu de règles s'est enregistré tout seul.
    assert_eq!(h.state().engine.rule_sets().len(), 1);
    drop(ctx);
}

#[test]
fn editeur_de_regles() {
    let mut h = harness("regles", 4);
    let ids = h.state().photos.clone();
    h.state().engine.mark(&ids[..2], &shelfcraft_engine::Change::Rating(4), false);
    // Les XMP comptent parmi les fichiers.
    h.state().engine.save_metadata_now();
    settle(&mut h);
    run(&mut h, Cmd::SortFiles);
    sorted(&mut h);
    press(&mut h, "Ajouter une condition");
    sorted(&mut h);
    // « Note au moins 3 » : les deux photos notées, avec leur XMP.
    h.get_by_label("Appliquer (4 fichiers)");
    press(&mut h, "Non classées  2");
    assert_eq!(h.state().sort.as_ref().unwrap().tab, crate::sort::Tab::Unsorted);
    let v = h.get_by_label("Valeur 1");
    v.focus();
    h.run_steps(2);
    h.get_by_label("Valeur 1").type_text("9");
    sorted(&mut h);
    assert!(h.query_by_label("Appliquer (4 fichiers)").is_none());
    press(&mut h, "Retirer la condition 1");
    press(&mut h, "Ajouter une règle");
    sorted(&mut h);
    assert!(h.state().sort.as_ref().unwrap().set.rules.len() == 2);
    // La nouvelle règle est incomplète : elle le dit, et rien ne peut être appliqué.
    let text = h.state().engine.check_rule(&h.state().sort.as_ref().unwrap().set.rules[1]).unwrap();
    assert!(text.contains("il manque une valeur"), "{text}");
    key(&mut h, Key::Escape);
}

#[test]
fn deplacer_a_la_main_et_accord_des_agents() {
    let mut h = harness("main", 3);
    let before = tree(&h);
    let ids = h.state().photos.clone();
    h.state_mut().select_only(ids[0]);
    let to = h.dir.join("Photos/Choix");
    h.state_mut().move_to(Some(to.clone()));
    sorted(&mut h);
    press(&mut h, "Appliquer (1 fichier)");
    press(&mut h, "Appliquer (1 fichier)");
    sorted(&mut h);
    assert_eq!(photos(&to).len(), 1);
    run(&mut h, Cmd::Undo);
    press(&mut h, "Annuler le rangement (1 fichier)");
    sorted(&mut h);
    assert_eq!(tree(&h), before);
    assert!(!to.exists());
    // Un agent propose : Entrée ne suffit pas, Refuser est transmis.
    let e = h.state().engine.clone();
    let ask = shelfcraft_engine::SortAsk { name: "Agent".into(), photos: ids.clone(), how: shelfcraft_engine::SortHow::Folders(vec![(ids, to.clone())], Default::default()) };
    let sim = Arc::new(e.simulate(&ask).unwrap());
    e.ask_sort(sim.clone()).unwrap();
    h.run_steps(4);
    shot(&mut h, "v4-agent");
    key(&mut h, Key::Enter);
    assert!(h.state().dialogs.len() == 1 && !to.exists());
    press(&mut h, "Refuser");
    assert_eq!(e.sort_state().unwrap().phase, shelfcraft_engine::Phase::Refused);
    e.ask_sort(sim).unwrap();
    h.run_steps(4);
    press(&mut h, "Appliquer (3 fichiers)");
    sorted(&mut h);
    assert_eq!(photos(&to).len(), 3);
    assert!(e.operations()[0].agent);
    let id = e.operations()[0].id;
    e.ask_undo_operation(id).unwrap();
    h.run_steps(4);
    key(&mut h, Key::Enter);
    assert_eq!(photos(&to).len(), 3, "Entrée ne suffit pas");
    press(&mut h, "Annuler le rangement (3 fichiers)");
    sorted(&mut h);
    assert_eq!(tree(&h), before);
}

#[test]
fn simuler_apres_un_import() {
    let mut h = harness("apres", 2);
    let from = h.dir.join("Carte");
    std::fs::create_dir_all(&from).unwrap();
    for k in 0..3u8 {
        image::RgbImage::from_pixel(200, 100, image::Rgb([k * 60, 9, 200])).save(from.join(format!("C{k}.jpg"))).unwrap();
    }
    let place = rules::Place { disk: "Absent".into(), folder: "x".into(), ..Default::default() };
    let set = RuleSet { name: "Projet".into(), rules: vec![rules::Rule { enabled: true, act: rules::Act::Move(place), ..Default::default() }], ..Default::default() };
    h.state().engine.save_rule_set(None, set).unwrap();
    h.state_mut().settings.import.dest = Some(h.dir.join("Photos"));
    h.state_mut().settings.import.rules = "Projet".into();
    h.state_mut().open_import(Some(&from));
    h.state_mut().import.as_mut().unwrap().mode = ImportMode::Copy;
    let t = Instant::now();
    while h.state().import.is_some() {
        assert!(t.elapsed() < Duration::from_secs(20));
        settle(&mut h);
        if h.query_by_label("Importer 3 photos").is_some() {
            press(&mut h, "Importer 3 photos");
        }
    }
    let t = Instant::now();
    while h.state().sort.is_none() {
        assert!(t.elapsed() < Duration::from_secs(20));
        settle(&mut h);
    }
    sorted(&mut h);
    // Les trois photos de l'import, et une règle qui attend son disque sans erreur.
    h.get_by_label("En attente d'un disque  3");
    assert!(h.state().engine.operations().is_empty() && h.state().dialogs.is_empty());
}

#[test]
fn captures_rangement() {
    let Some(photos) = std::env::var_os("SHELFCRAFT_PHOTOS").map(PathBuf::from) else { return };
    let mut h = harness("captures4", 0);
    let photos = borrowed(&h, &photos);
    h.state_mut().add_folders(std::slice::from_ref(&photos));
    settle(&mut h);
    let e = h.state().engine.clone();
    let all = h.state().photos.clone();
    e.mark(&all[..3], &shelfcraft_engine::Change::Rating(5), false);
    let (disk, id) = e.library().volumes.iter().next().map(|(k, v)| (v.0.clone(), k.clone())).unwrap();
    let to = |f: &str| rules::Place { disk: disk.clone(), disk_id: id.clone(), folder: f.into() };
    let cond = |field, is, value: &str| rules::Condition { field, is, value: value.into(), to: String::new() };
    use rules::{Act, Rule, Subject, Test};
    let set = RuleSet {
        name: "Rangement annuel".into(),
        rules: vec![
            Rule { enabled: true, name: "Les meilleures".into(), conditions: vec![cond(Subject::Rating, Test::Min, "4"), cond(Subject::Orientation, Test::Is, "landscape")], act: Act::Move(to("Users/Shared/Photos/Choix/{année}")), ..Default::default() },
            Rule { enabled: true, conditions: vec![cond(Subject::Iso, Test::Min, "1600")], act: Act::Copy(rules::Place { disk: "SSD Archives".into(), folder: "Nuit/{année}-{mois}".into(), ..Default::default() }), ..Default::default() },
            Rule { enabled: true, conditions: vec![cond(Subject::Name, Test::Contains, "1")], act: Act::Move(to("Users/Shared/Photos/{année}/{boîtier}")), ..Default::default() },
        ],
        ..Default::default()
    };
    e.save_rule_set(None, set).unwrap();
    settle(&mut h);
    for (tag, theme, lang) in LOOKS {
        i18n::set_ui(Lang::from_code(lang).unwrap());
        h.state_mut().settings.theme = theme;
        let ctx = h.ctx.clone();
        crate::theme::choose(&ctx, theme);
        // Simulation seulement : ces photos sont celles de l'utilisateur.
        h.state_mut().open_sort(Some(Scope::All), None);
        for _ in 0..6 {
            settle(&mut h);
        }
        let first = if lang == "fr" { "Règle 1 : Les meilleures" } else { "Rule 1: Les meilleures" };
        h.get_by_label(first).click();
        settle(&mut h);
        shot(&mut h, &format!("v4-rangement{tag}"));
        h.state_mut().sort.as_mut().unwrap().tab = crate::sort::Tab::Unsorted;
        settle(&mut h);
        shot(&mut h, &format!("v4-non-classees{tag}"));
        let sim = h.state().engine.simulate(&shelfcraft_engine::SortAsk { name: "Rangement annuel".into(), photos: all.clone(), how: shelfcraft_engine::SortHow::Rules(h.state().sort.as_ref().unwrap().set.clone()) }).unwrap();
        h.state_mut().dialogs.push(crate::dialogs::Dialog::Sort(Arc::new(sim)));
        h.run_steps(4);
        shot(&mut h, &format!("v4-confirmation{tag}"));
        key(&mut h, Key::Escape);
        h.state_mut().close_sort();
    }
    i18n::set_ui(Lang::FR);
}

// --- Cadres --------------------------------------------------------------------------------------------

fn framed(h: &mut H) {
    let t = Instant::now();
    loop {
        settle(h);
        if !h.state().engine.framing() {
            return;
        }
        assert!(t.elapsed() < Duration::from_secs(40), "export trop long");
    }
}

#[test]
fn cadres_du_reglage_a_l_export() {
    use crate::docks::Pane;
    let mut h = harness("cadres", 4);
    let before = tree(&h);
    let out = h.dir.join("Cadres");
    std::fs::create_dir_all(&out).unwrap();
    run(&mut h, Cmd::Frames);
    settle(&mut h);
    assert!(h.state().mode == Mode::Frames && h.state().pane_open(Pane::Frame));
    let shape = |h: &H| h.get_by_label("Aperçu du cadre").rect();
    let first = shape(&h);
    // Un autre modèle : l'aperçu suit tout de suite.
    h.get_by_label("Texte sur la photo").click();
    settle(&mut h);
    assert!((shape(&h).aspect_ratio() - 1.5).abs() < 0.02 && shape(&h) != first, "{}", shape(&h).aspect_ratio());
    h.get_by_label("Bandeau noir").click();
    settle(&mut h);
    // Les flèches passent d'une photo à l'autre, les notes marchent toujours.
    let a = active(&h);
    key(&mut h, Key::ArrowRight);
    settle(&mut h);
    assert_ne!(active(&h), a);
    key(&mut h, Key::Num4);
    assert_eq!(marks(&h, active(&h)).rating, 4);
    // Une variable inconnue est signalée dès la frappe.
    h.state_mut().settings.frame.lines[0].text = "{truc}".into();
    h.run_steps(3);
    assert!(h.query_by_label("Variable inconnue : {truc}").is_some());
    h.state_mut().settings.frame.lines[0].text = "Vosges · {nom}".into();
    h.state_mut().settings.frame.output.folder = Some(out.clone());
    // Enregistrer un préréglage, le modifier, y revenir.
    h.get_by_label("Enregistrer le préréglage").click();
    h.run_steps(3);
    h.event(Event::Text("Mon site".into()));
    h.run_steps(2);
    key(&mut h, Key::Enter);
    assert_eq!(h.state().engine.frame_presets().len(), 1);
    let kept = h.state().settings.frame.clone();
    h.state_mut().settings.frame.bottom = 40.0;
    h.run_steps(3);
    assert!(h.query_all_by_value("Mon site (modifié)").next().is_some() || h.query_all_by_label_contains("Mon site (modifié)").next().is_some());
    h.get_by_label("Autres actions").click();
    h.run_steps(4);
    h.get_by_label("Revenir au préréglage enregistré").click();
    h.run_steps(4);
    assert_eq!(h.state().settings.frame, kept);
    // Exporter toute la sélection.
    h.state_mut().selected = h.state().photos.iter().copied().collect();
    h.run_steps(3);
    h.get_by_label("Exporter 4 cadres").click();
    h.run_steps(3);
    framed(&mut h);
    let files = photos(&out);
    assert_eq!(files.len(), 4, "{:?}", h.state().engine.frame_state());
    assert!(files.iter().all(|f| f.0.to_string_lossy().ends_with("_cadre.jpg")));
    assert!(h.query_by_label("Montrer les 4 images créées").is_some());
    let i = image::open(&files[0].0).unwrap();
    assert_eq!(i.width().max(i.height()), 2048);
    // Le réglage survit à un redémarrage ; les photos n'ont pas bougé.
    h.state().engine.save_metadata_now();
    h.state_mut().keep_frame();
    assert_eq!(tree(&h), before);
    assert_eq!(Settings::load().frame, kept);
    run(&mut h, Cmd::Space(0));
    assert!(h.state().mode == Mode::Grid && !h.state().pane_open(Pane::Frame));
}

#[test]
fn cadres_demandes_par_un_agent() {
    let mut h = harness("cadres-agent", 2);
    let e = h.state().engine.clone();
    let out = h.dir.join("Agent");
    let job = shelfcraft_engine::FrameJob { photos: h.state().photos.clone(), frame: Default::default(), folder: out.clone(), borrow: false };
    e.ask_frames(job.clone()).unwrap();
    h.run_steps(4);
    key(&mut h, Key::Enter);
    assert!(h.state().dialogs.len() == 1 && !out.exists(), "Entrée ne suffit pas");
    press(&mut h, "Refuser");
    assert!(e.frame_state().unwrap().phase == shelfcraft_engine::Phase::Refused && !out.exists());
    e.ask_frames(job).unwrap();
    h.run_steps(4);
    press(&mut h, "Créer 2 images");
    framed(&mut h);
    assert_eq!(photos(&out).len(), 2);
}

#[test]
fn captures_cadres() {
    let Some(photos) = std::env::var_os("SHELFCRAFT_PHOTOS").map(PathBuf::from) else { return };
    let mut h = harness("captures5", 0);
    let photos = borrowed(&h, &photos);
    h.state_mut().add_folders(std::slice::from_ref(&photos));
    settle(&mut h);
    let e = h.state().engine.clone();
    let svg = h.dir.join("Apple.svg");
    std::fs::write(&svg, r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><circle cx="50" cy="50" r="48" fill="#0a7d75"/><path d="M25 65 45 35 58 52 66 42 80 65Z" fill="#fff"/></svg>"##).unwrap();
    e.import_logo(&svg).unwrap();
    e.save_frame_preset(None, Frame2 { name: "Mon site".into(), ..frame::model(frame::Model::Band) }).unwrap();
    for (tag, theme, lang) in LOOKS {
        i18n::set_ui(Lang::from_code(lang).unwrap());
        h.state_mut().settings.theme = theme;
        let ctx = h.ctx.clone();
        crate::theme::choose(&ctx, theme);
        h.state_mut().settings.frame = frame::model(frame::Model::Polaroid);
        run(&mut h, Cmd::Frames);
        settle(&mut h);
        shot(&mut h, &format!("v5-cadre{tag}"));
        h.get_by_label(if lang == "fr" { "Régler la ligne 1" } else { "Adjust line 1" }).click();
        h.state_mut().settings.frame = Frame2 { fill: frame::Fill::Pale, ..frame::model(frame::Model::Band) };
        h.state_mut().settings.frame.output.ratio = frame::Ratio::Fixed(4.0, 5.0);
        key(&mut h, Key::ArrowRight);
        settle(&mut h);
        shot(&mut h, &format!("v5-bandeau{tag}"));
        let c = h.get_by_label(if lang == "fr" { "Cadre" } else { "Frame" }).rect().center() + vec2(0.0, 300.0);
        h.event(Event::PointerMoved(c));
        h.event(Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, -4000.0), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Unknown, modifiers: Modifiers::NONE });
        h.run_steps(30);
        settle(&mut h);
        shot(&mut h, &format!("v5-sortie{tag}"));
        h.state_mut().dialogs.push(crate::dialogs::Dialog::Logos);
        h.run_steps(4);
        shot(&mut h, &format!("v5-logos{tag}"));
        key(&mut h, Key::Escape);
    }
    i18n::set_ui(Lang::FR);
}

// --- Travail de masse ----------------------------------------------------------------------------------

/// Attend un plan, une recherche ou la fin d'une opération.
fn worked(h: &mut H) {
    let t = Instant::now();
    loop {
        settle(h);
        let e = &h.state().engine;
        if !e.sorting() && e.duplicates_state().phase != Some(shelfcraft_engine::Phase::Running) && h.query_by_label("Lecture des photos…").is_none() && h.query_by_label("Simulation…").is_none() {
            return;
        }
        assert!(t.elapsed() < Duration::from_secs(40), "trop long");
    }
}
fn names(h: &H) -> Vec<String> {
    let mut v: Vec<String> = h.state().engine.library().visible().map(|p| p.name.clone()).collect();
    v.sort();
    v
}

#[test]
fn renommer_a_la_souris() {
    let mut h = harness("renommer", 5);
    let before = tree(&h);
    let old = names(&h);
    h.state_mut().selected = h.state().photos.iter().copied().take(3).collect();
    key(&mut h, Key::F2);
    worked(&mut h);
    h.state_mut().sort.as_mut().unwrap().names.as_mut().unwrap().set("Mer-{compteur:2}");
    worked(&mut h);
    assert_eq!(tree(&h), before);
    press(&mut h, "Appliquer (3 fichiers)");
    press(&mut h, "Appliquer (3 fichiers)");
    worked(&mut h);
    assert!(h.state().sort.is_none());
    let new = names(&h);
    assert_eq!((new.len(), new.iter().filter(|n| n.starts_with("Mer-0")).count()), (5, 3), "{new:?}");
    // Le modèle est retenu pour la fois suivante, sans changer celui de l'import.
    assert_eq!((Settings::load().rename.as_str(), Settings::load().import.rename.as_str()), ("Mer-{compteur:2}", "{date}_{compteur}"));
    run(&mut h, Cmd::Undo);
    h.get_by_label("3 fichiers reprendront leur ancien nom, XMP compris.");
    press(&mut h, "Annuler l'opération");
    worked(&mut h);
    assert_eq!((names(&h), tree(&h)), (old, before));
}

#[test]
fn pivoter_et_noter_dans_les_fichiers() {
    let mut h = harness("pivoter", 3);
    let before = tree(&h);
    let all = h.state().photos.clone();
    h.state_mut().selected = all.iter().copied().collect();
    run(&mut h, Cmd::RotateFiles);
    worked(&mut h);
    h.get_by_label("3 fichiers seront modifiés : seule leur balise d'orientation change.");
    assert_eq!(tree(&h), before, "rien avant la confirmation");
    key(&mut h, Key::Escape);
    assert!(h.state().dialogs.is_empty() && tree(&h) == before);
    run(&mut h, Cmd::RotateFiles);
    worked(&mut h);
    press(&mut h, "Modifier 3 fichiers");
    worked(&mut h);
    let changed = |h: &H| tree(h).iter().zip(&before).filter(|(a, b)| a.1 != b.1).count();
    assert_eq!(changed(&h), 3);
    assert!(all.iter().all(|i| h.state().engine.library().get(*i).unwrap().orientation().get() == 6));
    run(&mut h, Cmd::Operations);
    press(&mut h, "Annuler « Pivoter à droite »");
    press(&mut h, "Annuler l'opération");
    worked(&mut h);
    key(&mut h, Key::Escape);
    assert_eq!(tree(&h), before);

    // Notes dans les photos : rien tant que le type n'est pas coché.
    h.state().engine.mark(&all[..2], &shelfcraft_engine::Change::Rating(5), false);
    settle(&mut h);
    run(&mut h, Cmd::EmbedNotes);
    worked(&mut h);
    assert!(h.query_by_label("Il n'y a rien à changer.").is_some());
    h.get_all_by_role(egui::accesskit::Role::CheckBox).find(|n| n.accesskit_node().label().as_deref() == Some("JPEG")).unwrap().click();
    h.run_steps(3);
    worked(&mut h);
    press(&mut h, "Modifier 2 fichiers");
    worked(&mut h);
    assert_eq!((changed(&h), Settings::load().embed), (2, vec![Kind::Jpeg]));
    run(&mut h, Cmd::Undo);
    press(&mut h, "Annuler l'opération");
    worked(&mut h);
    h.state().engine.save_metadata_now();
    assert_eq!(tree(&h), before);
}

#[test]
fn doublons_cote_a_cote() {
    let mut h = harness("jumeaux", 4);
    let dir = h.dir.join("Photos");
    std::fs::create_dir_all(dir.join("copies")).unwrap();
    std::fs::copy(dir.join("IMG_002.jpg"), dir.join("copies/double.jpg")).unwrap();
    std::fs::copy(dir.join("IMG_002.jpg"), dir.join("copies/triple.jpg")).unwrap();
    h.state().engine.rescan();
    until(&mut h, "copies", |a| a.engine.library().visible().count() == 6);
    settle(&mut h);
    let before = tree(&h);
    run(&mut h, Cmd::Duplicates);
    worked(&mut h);
    h.state_mut().twins.as_mut().unwrap().exact = true;
    h.run_steps(3);
    shot(&mut h, "v6-doublons-test");
    assert_eq!(h.state().twins_job().count(), 2);
    // Garder aussi « double », puis changer d'avis ; la dernière ne se retire pas.
    h.get_by_label("double.jpg : À la Corbeille").click();
    h.run_steps(3);
    assert_eq!(h.state().twins_job().count(), 1);
    h.get_by_label("IMG_002.jpg : Gardée").click();
    h.run_steps(3);
    h.get_by_label("double.jpg : Gardée").click();
    h.run_steps(3);
    let job = h.state().twins_job();
    assert_eq!((job.count(), h.state().engine.library().get(job.groups[0].keep).unwrap().name.clone()), (2, "double.jpg".to_string()));
    press(&mut h, "Mettre 2 photos à la Corbeille…");
    assert_eq!(tree(&h), before, "une confirmation d'abord");
    shot(&mut h, "v6-doublons-confirmer");
    press(&mut h, "Annuler");
    // Seulement marquer.
    press(&mut h, "Seulement marquer « rejetée »");
    settle(&mut h);
    assert_eq!((tree(&h), h.state().engine.library().visible().filter(|p| p.marks.flag == Flag::Reject).count()), (before.clone(), 2));
    assert!(h.state().engine.undo().is_some());
    key(&mut h, Key::Escape);
    assert!(h.state().twins.is_none());
    assert!(!Settings::load().duplicates_running, "recherche finie : rien à reprendre");
}

#[test]
fn accord_des_agents_pour_les_fichiers() {
    use shelfcraft_engine::{Phase, RewriteAsk, TrashGroup, TrashJob, Turn, What};
    let mut h = harness("accord", 2);
    let before = tree(&h);
    let e = h.state().engine.clone();
    let ids = h.state().photos.clone();
    e.ask_rewrite(Arc::new(e.plan_rewrite(&RewriteAsk { photos: ids.clone(), what: What::Rotate(Turn::Left) }))).unwrap();
    h.run_steps(4);
    key(&mut h, Key::Enter);
    assert_eq!((h.state().dialogs.len(), tree(&h)), (1, before.clone()), "Entrée ne suffit pas");
    press(&mut h, "Refuser");
    assert_eq!(e.sort_state().unwrap().phase, Phase::Refused);
    e.ask_trash(TrashJob { groups: vec![TrashGroup { exact: true, keep: ids[0], remove: vec![ids[1]] }], merge: true }).unwrap();
    h.run_steps(4);
    key(&mut h, Key::Enter);
    assert_eq!(h.state().dialogs.len(), 1);
    // Accepté, mais ces deux photos ne sont pas identiques : rien n'est jeté.
    press(&mut h, "Mettre 1 photo à la Corbeille");
    worked(&mut h);
    assert_eq!((tree(&h), e.sort_state().unwrap().errors.len()), (before, 1));
}

#[test]
fn captures_masse() {
    let Some(photos) = std::env::var_os("SHELFCRAFT_PHOTOS").map(PathBuf::from) else { return };
    let mut h = harness("captures6", 0);
    let photos = borrowed(&h, &photos);
    // Des copies et des exports, comme dans une vraie bibliothèque.
    let mut files: Vec<PathBuf> = std::fs::read_dir(&photos).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "JPG")).collect();
    files.sort();
    for d in ["Exports web", "Sauvegarde"] {
        std::fs::create_dir_all(photos.join(d)).unwrap();
    }
    for f in &files {
        let i = image::open(f).unwrap();
        i.resize(1400, 1400, image::imageops::FilterType::Triangle).save(photos.join("Exports web").join(f.file_stem().unwrap()).with_extension("web.jpg")).unwrap();
    }
    std::fs::copy(&files[0], photos.join("Sauvegarde/copie.jpg")).unwrap();
    std::fs::copy(&files[1], photos.join("Sauvegarde").join(files[1].file_name().unwrap())).unwrap();
    h.state_mut().add_folders(std::slice::from_ref(&photos));
    settle(&mut h);
    let all = h.state().photos.clone();
    h.state().engine.mark(&all[..2], &shelfcraft_engine::Change::Rating(4), false);
    settle(&mut h);
    for (tag, theme, lang) in LOOKS {
        i18n::set_ui(Lang::from_code(lang).unwrap());
        h.state_mut().settings.theme = theme;
        let ctx = h.ctx.clone();
        crate::theme::choose(&ctx, theme);
        h.state_mut().selected = all.iter().copied().collect();
        run(&mut h, Cmd::RenameFiles);
        for _ in 0..4 {
            settle(&mut h);
        }
        shot(&mut h, &format!("v6-renommer{tag}"));
        key(&mut h, Key::Escape);
        run(&mut h, Cmd::RotateFiles);
        for _ in 0..3 {
            settle(&mut h);
        }
        shot(&mut h, &format!("v6-pivoter{tag}"));
        key(&mut h, Key::Escape);
        h.state_mut().settings.embed = vec![Kind::Jpeg];
        run(&mut h, Cmd::EmbedNotes);
        for _ in 0..3 {
            settle(&mut h);
        }
        shot(&mut h, &format!("v6-noter{tag}"));
        key(&mut h, Key::Escape);
        run(&mut h, Cmd::Duplicates);
        worked(&mut h);
        settle(&mut h);
        h.state_mut().twins.as_mut().unwrap().exact = true;
        settle(&mut h);
        shot(&mut h, &format!("v6-identiques{tag}"));
        h.state_mut().twins.as_mut().unwrap().exact = false;
        settle(&mut h);
        shot(&mut h, &format!("v6-ressemblantes{tag}"));
        key(&mut h, Key::Escape);
        h.state_mut().open_settings(Page::Metadata);
        h.run_steps(4);
        shot(&mut h, &format!("v6-pref{tag}"));
        key(&mut h, Key::Escape);
    }
    i18n::set_ui(Lang::FR);
}

// --- V0.7 : agents ---------------------------------------------------------------------------------

/// Un appel d'outil, comme s'il venait d'un agent connecté.
fn tool(h: &H, session: &str, name: &str, args: serde_json::Value) -> Result<serde_json::Value, String> {
    let who = shelfcraft_engine::Who { name: "Claude".into(), session: session.into() };
    let e = h.state().engine.clone();
    shelfcraft_mcp::tools::call(&e, &who, name, &args).map(|r| match &r[0] {
        shelfcraft_mcp::Content::Json(v) => v.clone(),
        shelfcraft_mcp::Content::Jpeg(_) => serde_json::Value::Null,
    })
}

#[test]
fn confiance_et_annulation_d_un_bloc() {
    use serde_json::json;
    let mut h = harness("confiance", 4);
    let before = tree(&h);
    let ids = h.state().photos.clone();
    let e = h.state().engine.clone();
    tool(&h, "un", "mark_photos", json!({"photo_ids": ids, "rating": 4})).unwrap();
    tool(&h, "un", "rotate_files", json!({"photo_ids": [ids[0]], "turn": "right"})).unwrap();
    h.run_steps(4);
    h.get_by_label("Claude demande ton accord");
    // Cocher puis refuser ne vaut pas confiance.
    press(&mut h, "Faire confiance à Claude pour cette session");
    press(&mut h, "Refuser");
    assert!(!e.trusts("un"));
    assert_eq!(e.acts().last().unwrap().state, ActState::Refused);
    tool(&h, "un", "rotate_files", json!({"photo_ids": [ids[0]], "turn": "right"})).unwrap();
    h.run_steps(4);
    press(&mut h, "Faire confiance à Claude pour cette session");
    press(&mut h, "Modifier 1 fichier");
    worked(&mut h);
    assert!(e.trusts("un") && !e.trusts("deux"));
    // La suite se fait sans question, pour cette connexion seulement.
    let sim = tool(&h, "un", "simulate_rename", json!({"photo_ids": ids, "template": "Mer-{counter}"})).unwrap();
    tool(&h, "un", "apply_simulation", json!({"simulation_id": sim["simulation_id"]})).unwrap();
    h.run_steps(4);
    assert!(h.state().dialogs.is_empty());
    worked(&mut h);
    assert!(names(&h).iter().all(|n| n.starts_with("Mer-")), "{:?}", names(&h));
    tool(&h, "deux", "rotate_files", json!({"photo_ids": [ids[1]], "turn": "left"})).unwrap();
    h.run_steps(4);
    assert_eq!(h.state().dialogs.len(), 1, "une autre connexion demande toujours");
    press(&mut h, "Refuser");
    // L'utilisateur change une note, puis annule tout ce que l'agent a fait.
    e.mark(&[ids[3]], &shelfcraft_engine::Change::Rating(1), false);
    run(&mut h, Cmd::Pane(crate::docks::Pane::Activity));
    settle(&mut h);
    shot(&mut h, "v7-activite-test");
    press(&mut h, "Tout annuler");
    shot(&mut h, "v7-tout-annuler-test");
    press_last(&mut h, "Tout annuler");
    let t = Instant::now();
    while e.operations().iter().any(|o| o.undoes.is_none() && o.state != OpState::Undone) {
        assert!(t.elapsed() < Duration::from_secs(30));
        settle(&mut h);
    }
    settle(&mut h);
    e.save_metadata_now();
    assert_eq!((marks(&h, ids[0]).rating, marks(&h, ids[3]).rating), (0, 1), "la note de l'utilisateur reste");
    assert_eq!(photos(&h.dir.join("Photos")), before.into_iter().filter(|f| f.0.extension().is_none_or(|x| x != "xmp")).collect::<Vec<_>>(), "fichiers rendus à l'octet près");
}

/// Le dernier élément de ce nom : celui de la fenêtre au-dessus.
fn press_last(h: &mut H, label: &str) {
    let at = h.query_all_by_label(label).last().unwrap().rect().center();
    click(h, at, Modifiers::NONE);
}

#[test]
fn agent_montre_regle_et_lit_la_selection() {
    use serde_json::json;
    let mut h = harness("montre", 5);
    let ids = h.state().photos.clone();
    tool(&h, "s", "show_photos", json!({"photo_ids": [ids[1], ids[3]], "title": "Les plus nettes"})).unwrap();
    h.run_steps(4);
    assert_eq!((h.state().photos.len(), h.state().selected.len(), h.state().dialogs.len()), (2, 2, 0));
    h.get_by_label("Les plus nettes");
    // L'outil attend la réponse de l'interface : il est appelé d'un autre fil.
    let e = h.state().engine.clone();
    let t = std::thread::spawn(move || e.view());
    while !t.is_finished() {
        h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    let v = t.join().unwrap().unwrap();
    assert_eq!((v.selected, v.place.as_str(), v.mode), (vec![ids[1], ids[3]], "Les plus nettes", "grid"));
    tool(&h, "s", "show_photos", json!({"photo_ids": [ids[0], ids[2]], "view": "compare"})).unwrap();
    h.run_steps(4);
    assert_eq!(h.state().mode, Mode::Compare);
    run(&mut h, Cmd::Grid);
    tool(&h, "s", "set_preferences", json!({"sort": "name", "descending": true, "theme": "light", "thumbnail_size": 250})).unwrap();
    h.run_steps(4);
    let s = Settings::load();
    assert_eq!((s.sort, s.theme, s.thumb), (Sort { key: SortKey::Name, descending: true }, Theme::Light, 250.0));
    // Niveau « lecture seule », choisi dans les préférences.
    h.state_mut().open_settings(Page::Agents);
    h.run_steps(3);
    press(&mut h, "Lecture seule");
    assert_eq!(Settings::load().agent_access, Access::Read);
    assert!(tool(&h, "s", "mark_photos", json!({"photo_ids": ids, "rating": 5})).unwrap_err().starts_with("permission_denied"));
    key(&mut h, Key::Escape);
    h.state_mut().settings.agent_access = Access::Full;
    h.state_mut().keep_settings();
    // Un dossier proposé : Entrée ne suffit pas.
    let other = h.dir.join("Autre");
    std::fs::create_dir_all(&other).unwrap();
    tool(&h, "s", "add_folder", json!({"path": other})).unwrap();
    h.run_steps(4);
    key(&mut h, Key::Enter);
    assert_eq!((h.state().dialogs.len(), h.state().engine.library().sources.len()), (1, 1));
    press(&mut h, "Ajouter");
    assert_eq!(h.state().engine.library().sources.len(), 2);
    assert_eq!(h.state().engine.acts().last().unwrap().state, ActState::Done);
    crate::theme::choose(&h.ctx.clone(), Theme::Dark);
}

/// Écrans de la V0.7, dans les deux thèmes et les deux langues.
#[test]
fn captures_agents() {
    use serde_json::json;
    let Some(photos) = std::env::var_os("SHELFCRAFT_PHOTOS").map(PathBuf::from) else { return };
    let mut h = harness("captures7", 0);
    let photos = borrowed(&h, &photos);
    h.state_mut().add_folders(std::slice::from_ref(&photos));
    settle(&mut h);
    let ids = h.state().photos.clone();
    for (tag, theme, lang) in LOOKS {
        i18n::set_ui(Lang::from_code(lang).unwrap());
        h.state_mut().settings.theme = theme;
        let ctx = h.ctx.clone();
        crate::theme::choose(&ctx, theme);
        let s = format!("s{tag}");
        tool(&h, &s, "contact_sheet", json!({"photo_ids": ids})).unwrap();
        if let Ok(dir) = std::env::var("SHELFCRAFT_SHOTS") {
            std::fs::write(format!("{dir}/v7-planche.jpg"), h.state().engine.contact_sheet(&ids, 3, 256).unwrap().0).unwrap();
        }
        tool(&h, &s, "mark_photos", json!({"photo_ids": ids[..2], "rating": 5, "flag": "pick"})).unwrap();
        tool(&h, &s, "mark_photos", json!({"photo_ids": [ids[2]], "add_keywords": ["Lieu|Besançon", "ciel"]})).unwrap();
        let _ = tool(&h, &s, "edit_collection", json!({"name": format!("Sélection {lang}")}));
        let _ = tool(&h, &s, "forget_missing", json!({"photo_ids": [ids[0]]}));
        tool(&h, &s, "rotate_files", json!({"photo_ids": ids, "turn": "right"})).unwrap();
        h.run_steps(4);
        h.state_mut().trust = true;
        h.run_steps(3);
        shot(&mut h, &format!("v7-accord{tag}"));
        press(&mut h, if lang == "fr" { "Refuser" } else { "Decline" });
        tool(&h, &s, "add_folder", json!({"path": h.dir})).unwrap();
        h.run_steps(4);
        shot(&mut h, &format!("v7-dossier{tag}"));
        press(&mut h, if lang == "fr" { "Refuser" } else { "Decline" });
        h.state().engine.trust(&s, true);
        if !h.state().pane_open(crate::docks::Pane::Activity) {
            run(&mut h, Cmd::Pane(crate::docks::Pane::Activity));
        }
        tool(&h, &s, "show_photos", json!({"photo_ids": ids[..3], "title": if lang == "fr" { "Les plus nettes" } else { "The sharpest ones" }})).unwrap();
        settle(&mut h);
        shot(&mut h, &format!("v7-activite{tag}"));
        h.state_mut().look_at(Scope::All);
        h.state_mut().open_settings(Page::Agents);
        h.run_steps(4);
        shot(&mut h, &format!("v7-pref{tag}"));
        key(&mut h, Key::Escape);
    }
    i18n::set_ui(Lang::FR);
}

// --- V0.8 : grosse bibliothèque --------------------------------------------------------------------

/// Mesure sur de vraies photos : `cargo xtask library <photos> <dossier> 100000`, puis
/// `SHELFCRAFT_GROS=<dossier> cargo test --release -p shelfcraft-ui grosse_bibliotheque -- --ignored --nocapture`.
/// Le catalogue est gardé à côté du dossier : seule la première fois indexe tout.
#[test]
#[ignore = "mesure, à lancer en version optimisée"]
fn grosse_bibliotheque() {
    let Some(photos) = std::env::var_os("SHELFCRAFT_GROS").map(PathBuf::from) else { return };
    let one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let home = photos.with_extension("catalogue");
    let new = !home.join("catalogue.sqlite").exists();
    std::fs::create_dir_all(&home).unwrap();
    // SAFETY: le verrou garantit qu'aucun autre test ne lit l'environnement.
    unsafe {
        std::env::set_var(HOME_VAR, &home);
        std::env::set_var("SHELFCRAFT_LANG", "fr");
    }
    let memory = || {
        let o = std::process::Command::new("ps").args(["-o", "rss=", "-p", &std::process::id().to_string()]).output().unwrap();
        String::from_utf8_lossy(&o.stdout).trim().parse::<u64>().unwrap_or(0) / 1024
    };
    let t = Instant::now();
    let folders = if new { vec![photos.clone()] } else { Vec::new() };
    let h = Harness::builder().with_size(vec2(1440.0, 900.0)).with_pixels_per_point(2.0).with_max_steps(30).with_step_dt(1.0 / 60.0).wgpu().build_eframe(move |cc| {
        let s = Start { platform: platform(), folders: folders.clone(), native_menu: false, wide: None };
        App::new(&cc.egui_ctx, cc.wgpu_render_state.clone(), s).map_err(|e| e.to_string()).unwrap()
    });
    let mut h = H { h, dir: home, _one: one };
    h.state_mut().settings.offer = Offer::Never;
    // Noter tout ne doit pas écrire 100 000 XMP.
    h.state_mut().settings.xmp = XmpMode::Manual;
    h.state_mut().keep_settings();
    h.step();
    let first = t.elapsed();
    let mut seen = (0.0f32, 0);
    while h.state().photos.len() < 1000 || h.state().textures.thumbs.is_empty() {
        h.step();
        assert!(t.elapsed() < Duration::from_secs(60));
    }
    println!("ouverture : première image {first:.2?}, première vignette {:.2?}", t.elapsed());
    let mut last = Instant::now();
    while h.state().engine.progress().is_some() {
        h.step();
        seen = (seen.0.max(h.state().last_dt * 1000.0), seen.1 + (h.state().last_dt > 0.00833) as usize);
        std::thread::sleep(Duration::from_millis(8));
        if last.elapsed() > Duration::from_secs(20) {
            last = Instant::now();
            println!("  … {} photos lues, {} Mo", h.state().engine.library().visible().filter(|p| p.ready).count(), memory());
        }
        assert!(t.elapsed() < Duration::from_secs(540), "indexation trop longue");
    }
    println!("fin du parcours : {:.1?}, image la plus longue {:.1} ms, {} au-delà de 8,3 ms, {} Mo", t.elapsed(), seen.0, seen.1, memory());
    // Une suite d'images d'écran ; `f` agit avant chacune.
    let run_frames = |h: &mut H, name: &str, n: usize, f: &mut dyn FnMut(&mut H, usize)| {
        let mut v = Vec::new();
        for k in 0..n {
            f(h, k);
            let s = Instant::now();
            h.step();
            v.push(h.state().last_dt * 1000.0);
            if let Some(d) = Duration::from_micros(8333).checked_sub(s.elapsed()) {
                std::thread::sleep(d);
            }
        }
        let late = v.iter().filter(|t| **t > 8.33).count();
        v.sort_by(f32::total_cmp);
        println!("{name:<34} médiane {:>5.2} ms, pire {:>6.2} ms, {late} sur {n} au-delà de 8,3 ms", v[n / 2], v[n - 1]);
    };
    let wheel = |h: &mut H, y: f32| {
        h.event(Event::PointerMoved(pos2(700.0, 400.0)));
        h.event(Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, y), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Unknown, modifiers: Modifiers::NONE });
    };
    let blank = std::cell::Cell::new((0usize, 0usize));
    run_frames(&mut h, "au repos", 60, &mut |_, _| {});
    run_frames(&mut h, "défilement, 1 ligne par image", 240, &mut |h, _| {
        wheel(h, -90.0);
        let (a, b) = blank.get();
        blank.set((a + h.state().missing_on_screen(), b + 1));
    });
    println!("  cases sans vignette, en moyenne : {:.1}", blank.get().0 as f32 / blank.get().1 as f32);
    run_frames(&mut h, "défilement très rapide", 240, &mut |h, _| wheel(h, -4000.0));
    let filters = [("note ≥ 4", Filter { rating: Some((Cmp::AtLeast, 4)), ..Default::default() }), ("nom", Filter { text: "0421".into(), ..Default::default() }), ("mot-clé", Filter { keyword: Some("Lieu|Ville 7".into()), ..Default::default() }), ("boîtier", Filter { camera: Some("DC-S5M2".into()), ..Default::default() }), ("partout", Filter { query: "lumix 0421".into(), ..Default::default() }), ("aucun", Filter::default())];
    for (n, f) in filters {
        run_frames(&mut h, &format!("filtre {n}"), 40, &mut |h, k| {
            if k == 0 {
                h.state_mut().filter = f.clone();
                h.state_mut().stale = true;
            }
        });
    }
    let day = h.state().engine.library().folders.values().find(|f| f.path.ends_with("Jour 050")).unwrap().id;
    run_frames(&mut h, "changer de dossier", 40, &mut |h, k| {
        if k % 20 == 0 {
            h.state_mut().look_at(if k == 0 { Scope::Folder(day) } else { Scope::All });
        }
    });
    run_frames(&mut h, "tri par nom, puis par date", 60, &mut |h, k| {
        if k % 30 == 0 {
            run_now(h, Cmd::Sort(if k == 0 { SortKey::Name } else { SortKey::Taken }));
        }
    });
    run_frames(&mut h, "noter en avançant", 120, &mut |h, k| {
        if k % 8 == 0 {
            h.key_press(Key::Num3);
        } else if k % 8 == 4 {
            h.key_press(Key::ArrowRight);
        }
    });
    run_frames(&mut h, "tout sélectionner", 40, &mut |h, k| {
        if k == 0 {
            run_now(h, Cmd::SelectAll);
        }
    });
    run_frames(&mut h, "noter 100 000 photos", 60, &mut |h, k| {
        if k == 0 {
            h.key_press(Key::Num2);
        }
    });
    run_frames(&mut h, "annuler", 60, &mut |h, k| {
        if k == 0 {
            run_now(h, Cmd::Undo);
        }
    });
    run_now(&mut h, Cmd::Deselect);
    run_now(&mut h, Cmd::Loupe);
    run_frames(&mut h, "loupe, photo suivante", 240, &mut |h, k| {
        if k % 20 == 0 {
            h.key_press(Key::ArrowRight);
        }
    });
    // La mémoire se mesure sur la vraie app : ici, rien n'est dessiné, donc la carte graphique ne rend
    // jamais les images.
    h.state().engine.flush();
}

fn run_now(h: &mut H, c: Cmd) {
    let ctx = h.ctx.clone();
    h.state_mut().run(&ctx, c);
}

/// Dans une grosse bibliothèque, la liste et les compteurs se calculent à côté : mêmes résultats.
#[test]
fn calculs_a_cote() {
    let mut h = harness("cote", 12);
    let e = h.state().engine.clone();
    let ids = h.state().photos.clone();
    e.mark(&ids[..5], &shelfcraft_engine::Change::Rating(4), false);
    e.mark(&ids[..3], &shelfcraft_engine::Change::AddKeywords(vec!["Lieu|Mer".into(), "Lieu|Port".into()]), false);
    let smart = e.create_collection("Quatre", None, Content::Smart(Smart { filter: Filter { rating: Some((Cmp::Equal, 4)), ..Default::default() }, folder: None }), &[], false).unwrap();
    settle(&mut h);
    let seen = |h: &H| {
        let f = &h.state().facets;
        (h.state().photos.clone(), f.total, f.folders.clone(), f.keywords.clone(), f.kinds.clone(), h.state().counts.get(&smart).copied())
    };
    let here = seen(&h);
    assert_eq!((here.3.get("Lieu"), here.3.get("Lieu|Mer"), here.5), (Some(&3), Some(&3), Some(5)));
    h.state_mut().big = 0;
    h.state_mut().stale = true;
    h.state_mut().facets = Default::default();
    settle(&mut h);
    assert_eq!(seen(&h), here);
    // La photo notée quitte le filtre : la suivante prend sa place, comme dans une petite bibliothèque.
    h.state_mut().filter = Filter { rating: Some((Cmp::Equal, 4)), ..Default::default() };
    h.state_mut().stale = true;
    settle(&mut h);
    assert_eq!(h.state().photos, ids[..5]);
    h.state_mut().go(1, false);
    key(&mut h, Key::Num1);
    settle(&mut h);
    assert_eq!((h.state().photos.len(), h.state().active, h.state().counts.get(&smart).copied()), (4, Some(ids[2]), Some(4)));
    // Deux demandes coup sur coup : c'est la dernière qui compte.
    h.state_mut().filter = Filter { text: "001".into(), ..Default::default() };
    h.state_mut().stale = true;
    h.step();
    run(&mut h, Cmd::ClearFilters);
    settle(&mut h);
    assert_eq!(h.state().photos.len(), 12);
    // Une liste montrée par un agent, puis la comparaison, qui attend que la liste soit là.
    tool(&h, "s", "show_photos", serde_json::json!({"photo_ids": ids[6..8], "view": "compare"})).unwrap();
    settle(&mut h);
    assert_eq!((h.state().photos.len(), h.state().mode), (2, Mode::Compare));
}

/// Sauvegardes, retour en arrière, et reprise d'un import coupé net.
#[test]
fn catalogue_et_sauvegardes() {
    let mut h = harness("sauvegardes", 3);
    let e = h.state().engine.clone();
    run(&mut h, Cmd::Catalog);
    h.get_by_label("Aucune pour l'instant.");
    press(&mut h, "Sauvegarder maintenant");
    until(&mut h, "sauvegarde", |a| !a.engine.care().busy);
    h.run_steps(3);
    assert_eq!(e.backups().len(), 1);
    press(&mut h, "Vérifier");
    until(&mut h, "vérification", |a| !a.engine.care().busy);
    h.run_steps(3);
    assert_eq!(e.care().checked.unwrap().1, Ok(3));
    shot(&mut h, "v8-catalogue");
    h.query_all_by_label_contains("Restaurer la sauvegarde du").next().unwrap().click();
    h.run_steps(4);
    shot(&mut h, "v8-restaurer");
    h.get_by_label("Restaurer et rouvrir");
    press(&mut h, "Annuler");
    key(&mut h, Key::Escape);
    assert!(h.state().dialogs.is_empty());
    // La restauration demandée se fait à l'ouverture suivante.
    let ids = h.state().photos.clone();
    e.mark(&ids, &shelfcraft_engine::Change::Rating(5), false);
    e.flush();
    shelfcraft_engine::ask_restore(&e.backups()[0].path).unwrap();
    h.state_mut().settings.xmp = XmpMode::Manual;
    h.state_mut().keep_settings();
    drop(e);
    let H { h: old, dir, _one: one } = h;
    drop(old);
    // Un import coupé net au même moment : sa trace est restée.
    let card = dir.join("Carte");
    std::fs::create_dir_all(&card).unwrap();
    std::fs::copy(dir.join("Photos/IMG_002.jpg"), card.join("neuve.jpg")).unwrap();
    let start = serde_json::json!({"Start": {"import": 1, "at": 5, "root": card, "from": "Carte", "volume": "root", "total": 1, "options": ImportOptions { dest: dir.join("Photos"), ..Default::default() }, "to": [volume_of_home(), dir.join("Photos").to_string_lossy().trim_start_matches('/')], "agent": false}});
    std::fs::write(dir.join("home/import-en-cours.jsonl"), format!("{start}\n")).unwrap();
    let mut h = open_again(dir, one);
    until(&mut h, "reprise", |a| !a.dialogs.is_empty());
    shot(&mut h, "v8-reprise");
    assert_eq!(marks(&h, ids[0]).rating, 0, "revenu à la sauvegarde");
    assert_eq!(h.state().engine.backups().iter().filter(|b| b.aside).count(), 1);
    assert!(!h.dir.join("home/import-en-cours.jsonl").exists());
    press(&mut h, "Reprendre…");
    assert!(h.state().import.is_some() && h.state().dialogs.is_empty());
    key(&mut h, Key::Escape);
}

/// Identifiant du disque qui contient le dossier temporaire.
fn volume_of_home() -> String {
    let list = platform().volumes();
    platform::volume_of(&list, &std::env::temp_dir().canonicalize().unwrap()).unwrap().uuid.clone()
}

/// Le catalogue est abîmé : l'app le dit, n'y touche pas, et propose ses sauvegardes.
#[test]
fn catalogue_abime() {
    let mut h = harness("abime", 2);
    h.state().engine.back_up();
    until(&mut h, "sauvegarde", |a| !a.engine.care().busy);
    let H { h: old, dir, _one: one } = h;
    drop(old);
    let file = shelfcraft_catalog::path();
    std::fs::write(&file, "ceci n'est plus un catalogue. ".repeat(100)).unwrap();
    let broken = std::fs::read(&file).unwrap();
    for (tag, theme, lang) in LOOKS {
        i18n::set_ui(Lang::from_code(lang).unwrap());
        let mut h = Harness::builder().with_size(vec2(1100.0, 700.0)).wgpu().build_eframe(move |cc| {
            crate::theme::install(&cc.egui_ctx);
            crate::theme::choose(&cc.egui_ctx, theme);
            let s = Start { platform: platform(), folders: Vec::new(), native_menu: false, wide: None };
            let e = App::new(&cc.egui_ctx, cc.wgpu_render_state.clone(), s).err().unwrap();
            assert!(matches!(e, shelfcraft_engine::OpenError::Broken(_)), "{e}");
            i18n::set_ui(Lang::from_code(lang).unwrap());
            crate::app::Blocked(e, crate::care::Rescue::new(platform()))
        });
        h.run_steps(4);
        if let Ok(d) = std::env::var("SHELFCRAFT_SHOTS") {
            h.render().unwrap().save(format!("{d}/v8-abime{tag}.png")).unwrap();
        }
        h.query_all_by_label_contains(if lang == "fr" { "Restaurer la sauvegarde du" } else { "Restore the backup from" }).next().unwrap().click();
        h.run_steps(4);
        h.get_by_label(if lang == "fr" { "Restaurer et rouvrir" } else { "Restore and reopen" });
    }
    i18n::set_ui(Lang::FR);
    assert_eq!(std::fs::read(&file).unwrap(), broken, "rien n'est changé sans demande");
    drop(one);
    std::fs::remove_dir_all(dir).unwrap();
}
