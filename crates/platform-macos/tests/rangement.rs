//! Ranger entre deux vrais disques (APFS et exFAT) : renommage sans écrasement, copie vérifiée,
//! Corbeille de macOS, annulation.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![cfg(target_os = "macos")]

use shelfcraft_core::Platform;
use shelfcraft_core::rules::*;
use shelfcraft_core::settings::{HOME_VAR, XmpMode};
use shelfcraft_engine::{Change, Engine, Options, Phase, SortAsk, SortHow};
use shelfcraft_platform_macos::Mac;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn hdiutil(args: &[&str]) {
    let o = Command::new("/usr/bin/hdiutil").args(args).output().unwrap();
    assert!(o.status.success(), "{args:?} : {}", String::from_utf8_lossy(&o.stderr));
}

struct Clean(PathBuf, Vec<PathBuf>);
impl Drop for Clean {
    fn drop(&mut self) {
        for m in &self.1 {
            let _ = Command::new("/usr/bin/hdiutil").args(["detach", "-force", "-quiet"]).arg(m).output();
        }
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn disk(dir: &Path, name: &str, format: &str) -> PathBuf {
    let (dmg, at) = (dir.join(format!("{name}.dmg")), dir.join(name));
    hdiutil(&["create", "-size", "200m", "-fs", format, "-volname", name, "-quiet", dmg.to_str().unwrap()]);
    hdiutil(&["attach", dmg.to_str().unwrap(), "-mountpoint", at.to_str().unwrap(), "-quiet"]);
    at
}

/// Fichiers visibles : la Corbeille et les fichiers de service de macOS sont cachés.
fn tree(root: &Path) -> BTreeMap<String, blake3::Hash> {
    let mut out = BTreeMap::new();
    let mut todo = vec![root.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(d).unwrap().flatten().filter(|e| !e.file_name().to_string_lossy().starts_with('.')) {
            let p = e.path();
            if p.is_dir() {
                todo.push(p);
            } else {
                out.insert(p.strip_prefix(root).unwrap().to_str().unwrap().to_string(), blake3::hash(&std::fs::read(&p).unwrap()));
            }
        }
    }
    out
}

#[test]
fn deux_vrais_disques() {
    let dir = std::env::temp_dir().canonicalize().unwrap().join(format!("shelfcraft-tri-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let _clean = Clean(dir.clone(), vec![dir.join("INTERNE"), dir.join("CLE")]);
    let (a, b) = (disk(&dir, "INTERNE", "APFS"), disk(&dir, "CLE", "ExFAT"));
    // Ni l'un ni l'autre n'écrase, quel que soit le format.
    for d in [&a, &b] {
        let (x, y) = (d.join("x"), d.join("y"));
        std::fs::write(&x, "x").unwrap();
        std::fs::write(&y, "y").unwrap();
        assert_eq!(Mac.rename_new(&x, &y).unwrap_err().kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!((std::fs::read(&x).unwrap(), std::fs::read(&y).unwrap()), (b"x".to_vec(), b"y".to_vec()));
        Mac.rename_new(&x, &d.join("z")).unwrap();
        Mac.trash(&d.join("z")).unwrap();
        Mac.trash(&y).unwrap();
        assert!(!d.join("z").exists() && !y.exists());
    }
    for (d, seed) in [(&a, 0u8), (&b, 90)] {
        std::fs::create_dir_all(d.join("Vrac")).unwrap();
        for k in 0..4u8 {
            image::RgbImage::from_fn(300, 200, |x, y| image::Rgb([x as u8, y as u8 ^ (seed + k * 20), k])).save(d.join(format!("Vrac/p{k}.jpg"))).unwrap();
        }
        std::fs::write(d.join("Vrac/p0.RW2"), vec![seed + 1; 3_000_000]).unwrap();
    }
    // SAFETY: ce fichier ne contient qu'un test, seul à toucher l'environnement.
    unsafe { std::env::set_var(HOME_VAR, dir.join("home")) };
    let e = Engine::open(Arc::new(Mac), Options { xmp: XmpMode::Auto, french_labels: false, cache_mb: 1000, access: Default::default(), backups: 3 }, || {}).map_err(|e| e.to_string()).unwrap();
    let wait = |what: &str, ok: &dyn Fn() -> bool| {
        let t = Instant::now();
        while !ok() {
            assert!(t.elapsed() < Duration::from_secs(30), "trop long : {what} {:#?}", e.sort_state());
            std::thread::sleep(Duration::from_millis(30));
        }
    };
    let calm = || wait("calme", &|| !e.sorting() && e.progress().is_none() && e.library().visible().all(|p| p.ready && !p.unsaved));
    e.add_source(&a.join("Vrac"), false).unwrap();
    e.add_source(&b.join("Vrac"), false).unwrap();
    wait("parcours", &|| e.library().visible().count() == 10);
    let ids: Vec<_> = e.library().visible().map(|p| p.id).collect();
    e.mark(&ids, &Change::Rating(3), false);
    calm();
    let before = (tree(&a), tree(&b));
    let act = |disk: &str| Act::Move(Place { disk: disk.into(), folder: "Rangé/{année}".into(), ..Default::default() });
    // Tout vers la clé, puis tout vers l'autre disque : renommer et copier dans les deux sens.
    for (name, from, to) in [("CLE", &a, &b), ("INTERNE", &b, &a)] {
        let set = shelfcraft_core::RuleSet { name: name.into(), rules: vec![Rule { enabled: true, act: act(name), ..Default::default() }], ..Default::default() };
        let sim = e.simulate(&SortAsk { name: name.into(), photos: ids.clone(), how: SortHow::Rules(set) }).unwrap();
        assert_eq!(sim.totals().numbered, 4, "{sim:#?}");
        let op = e.apply_sort(Arc::new(sim), false).unwrap();
        calm();
        let s = e.sort_state().unwrap();
        assert!(s.phase == Phase::Done && s.errors.is_empty() && s.done == 10, "{s:#?}");
        assert!(tree(from).is_empty(), "{:#?}", tree(from));
        assert_eq!(tree(to).len(), before.0.len() + before.1.len());
        e.undo_operation(op, false).unwrap();
        calm();
        let s = e.sort_state().unwrap();
        assert!(s.phase == Phase::Done && s.errors.is_empty(), "{s:#?}");
        assert_eq!((tree(&a), tree(&b)), before);
        assert!(!to.join("Rangé").exists());
    }
    assert!(e.library().visible().count() == 10 && e.library().visible().all(|p| p.marks.rating == 3 && !p.missing));
    drop(e);
}
