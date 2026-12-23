//! Les catalogues, réglages, règles et cadres de chaque version passée s'ouvrent sans rien perdre.
//!
//! `anciens/<version>/` a été écrit par le code de cette version, puis copié en texte (`.dump` de
//! SQLite). Ces fichiers ne se modifient pas : c'est la promesse faite aux utilisateurs depuis la 1.0.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use rusqlite::Connection;
use shelfcraft_core::settings::{HOME_VAR, Theme};
use shelfcraft_core::*;
use shelfcraft_engine::{Engine, Options};
use std::path::Path;
use std::sync::Arc;

/// Aucun disque branché : tout doit venir du catalogue.
struct Nothing;

impl Platform for Nothing {
    fn volumes(&self) -> Vec<Volume> {
        Vec::new()
    }
    fn decode_heic(&self, _: &Path, _: u32) -> Result<Pixels, String> {
        Err("non".into())
    }
}

fn check(e: &Engine, minor: u32) {
    let lib = e.library();
    let get = |n: &str| lib.visible().find(|p| p.name == n).unwrap_or_else(|| panic!("0.{minor} : {n} absente"));
    let imported = if minor >= 2 { 4 } else { 0 };
    assert_eq!(lib.visible().count(), 5 + imported, "0.{minor}");
    assert!(lib.visible().all(|p| p.ready && !p.missing && p.print != 0), "0.{minor}");
    let (a, b, c, d) = (get("IMG_1.jpg"), get("IMG_2.jpg"), get("IMG_3.jpg"), get("IMG_4.jpg"));
    assert_eq!((a.marks.rating, a.marks.flag, a.shot.width), (5, Flag::Pick, 640));
    assert_eq!((b.marks.flag, b.marks.label), (Flag::Pick, Some(Label::Green)));
    assert_eq!((&a.marks.keywords[..], &b.marks.keywords[..]), (&["Lieu|Besançon".to_string(), "voyage".into()][..], &["Lieu|Besançon".to_string(), "voyage".into()][..]));
    assert_eq!((c.marks.flag, d.marks.flag), (Flag::Reject, Flag::None));
    assert_ne!(d.marks, Marks::default(), "0.{minor} : rotation gardée");
    // Rangée par la 0.4 dans un autre dossier.
    let folder = &lib.folders[&a.folder].path;
    assert_eq!(folder, if minor >= 4 { "Photos/Rangé" } else { "Photos/Été" });
    if minor >= 2 {
        let i = lib.imports.values().next().unwrap();
        assert_eq!((lib.imports.len(), i.photos, i.errors), (1, 4, 0));
        assert_eq!(lib.visible().filter(|p| p.marks.keywords.iter().any(|k| k == "Lieu|Mer")).count(), 4);
    }
    if minor >= 3 {
        let find = |n: &str| lib.collections.values().find(|c| c.name == n).unwrap();
        let (set, album, smart) = (find("Voyages"), find("Rome"), find("Meilleures"));
        assert_eq!((&set.content, album.parent, smart.parent), (&Content::Set, Some(set.id), Some(set.id)));
        let Content::Smart(s) = &smart.content else { panic!("0.{minor} : collection dynamique") };
        assert_eq!(s.filter.rating, Some((Cmp::AtLeast, 4)));
    }
    drop(lib);
    if minor >= 3 {
        let json = e.export_collections().unwrap();
        for n in ["IMG_1.jpg", "IMG_2.jpg", "IMG_3.jpg"] {
            assert!(json.contains(n), "0.{minor} : {n} dans Rome");
        }
        let lib = e.library();
        let id = |n: &str| lib.visible().find(|p| p.name == n).unwrap().id;
        let pile = lib.group(id("IMG_4.jpg"), None).expect("pile");
        assert_eq!(&pile.photos[..], &[id("IMG_4.jpg"), id("IMG_5.jpg")]);
    }
    let ops = e.operations();
    assert_eq!(ops.len(), (minor >= 4) as usize + (minor >= 6) as usize, "0.{minor}");
    assert!(ops.iter().all(|o| o.state == OpState::Done && o.done == 1));
    assert_eq!(e.rule_set("Cinq étoiles").is_some(), minor >= 4);
    assert_eq!(e.frame_preset("Mon site").is_some(), minor >= 5);
    assert!(e.broken_rules().is_empty());
    let acts = e.acts();
    assert_eq!(acts.len(), (minor >= 7) as usize);
    assert!(acts.iter().all(|a| a.agent == "Essai" && a.count == 1));
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for f in std::fs::read_dir(from).unwrap().flatten() {
        let t = to.join(f.file_name());
        if f.path().is_dir() {
            copy(&f.path(), &t);
        } else {
            std::fs::copy(f.path(), t).unwrap();
        }
    }
}

/// Tables et index, tels que SQLite les garde.
fn shape(path: &Path) -> Vec<String> {
    let c = Connection::open(path).unwrap();
    let mut q = c.prepare("SELECT sql FROM sqlite_master WHERE sql IS NOT NULL ORDER BY name").unwrap();
    q.query_map([], |r| r.get::<_, String>(0)).unwrap().map(|s| s.unwrap().split_whitespace().collect::<Vec<_>>().join(" ")).collect()
}

#[test]
fn chaque_version_s_ouvre_sans_perte() {
    let all = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/anciens");
    let mut shapes = Vec::new();
    for minor in 1..=8u32 {
        let home = std::env::temp_dir().join(format!("shelfcraft-anciens-{}-{minor}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        copy(&all.join(format!("0.{minor}")), &home);
        // SAFETY: seul test de ce programme.
        unsafe { std::env::set_var(HOME_VAR, &home) };
        let db = home.join("catalogue.sqlite");
        let c = Connection::open(&db).unwrap();
        c.execute_batch(&std::fs::read_to_string(home.join("catalogue.sql")).unwrap()).unwrap();
        let format: i64 = c.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        drop(c);

        // Un fichier illisible donnerait les réglages d'origine, sans rien dire.
        let s = Settings::load();
        assert_eq!((s.lang, s.theme, s.thumb), (Some(Lang::EN), Theme::Light, 240.0), "0.{minor}");
        // La deuxième ouverture relit ce que la première a converti.
        for _ in 0..2 {
            let e = Engine::open(Arc::new(Nothing), Options::from(&s), || {}).map_err(|e| e.to_string()).unwrap();
            check(&e, minor);
        }
        // Une copie d'avant la conversion est gardée.
        let now = shelfcraft_catalog::VERSION;
        assert_eq!(home.join(format!("catalogue.v{format}.sqlite")).exists(), format < now, "0.{minor}");
        shapes.push(shape(&db));
        std::fs::remove_dir_all(&home).unwrap();
    }
    // Converti ou neuf, le catalogue a la même forme.
    assert!(shapes.iter().all(|s| *s == shapes[7]), "{shapes:#?}");
}
