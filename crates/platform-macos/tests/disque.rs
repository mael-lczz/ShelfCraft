//! Un vrai disque externe : une image disque branchée, éjectée, puis rebranchée ailleurs.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![cfg(target_os = "macos")]

use shelfcraft_core::PhotoId;
use shelfcraft_core::settings::{HOME_VAR, XmpMode};
use shelfcraft_engine::{Change, Engine, Naming, Options, SortAsk, SortHow};
use shelfcraft_platform_macos::Mac;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn hdiutil(args: &[&str]) {
    let o = Command::new("/usr/bin/hdiutil").args(args).output().unwrap();
    assert!(o.status.success(), "{args:?} : {}", String::from_utf8_lossy(&o.stderr));
}

/// Ejecte et nettoie, même si le test échoue.
struct Clean(PathBuf, Vec<PathBuf>);
impl Drop for Clean {
    fn drop(&mut self) {
        for m in &self.1 {
            let _ = Command::new("/usr/bin/hdiutil").args(["detach", "-force", "-quiet"]).arg(m).output();
        }
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn wait(what: &str, ok: impl Fn() -> bool) {
    let t = Instant::now();
    while !ok() {
        assert!(t.elapsed() < Duration::from_secs(20), "trop long : {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn cycle(format: &str) {
    let dir = std::env::temp_dir().canonicalize().unwrap().join(format!("shelfcraft-disque-{}-{format}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (first, second) = (dir.join("premier"), dir.join("second"));
    let _clean = Clean(dir.clone(), vec![first.clone(), second.clone()]);
    let dmg = dir.join("d.dmg");
    let (dmg, s) = (dmg.to_str().unwrap(), |p: &Path| p.to_str().unwrap().to_string());
    hdiutil(&["create", "-size", "40m", "-fs", format, "-volname", "ESSAI", "-quiet", dmg]);
    hdiutil(&["attach", dmg, "-mountpoint", &s(&first), "-quiet"]);
    std::fs::create_dir(first.join("Photos")).unwrap();
    for k in 0..3u8 {
        image::RgbImage::from_fn(800, 600, |x, y| image::Rgb([x as u8, y as u8 ^ (k * 60), 7])).save(first.join(format!("Photos/p{k}.jpg"))).unwrap();
    }
    let hash = |m: &Path| (0..3).map(|k| blake3::hash(&std::fs::read(m.join(format!("Photos/p{k}.jpg"))).unwrap())).collect::<Vec<_>>();
    let before = hash(&first);

    // SAFETY: ce fichier ne contient qu'un test, seul à toucher l'environnement.
    unsafe { std::env::set_var(HOME_VAR, dir.join("home")) };
    let e = Engine::open(Arc::new(Mac), Options { xmp: XmpMode::Auto, french_labels: false, cache_mb: 1000, access: Default::default(), backups: 3 }, || {}).map_err(|e| e.to_string()).unwrap();
    e.add_source(&first.join("Photos"), false).unwrap();
    wait("indexation", || e.progress().is_none() && e.library().visible().filter(|p| p.ready).count() == 3);
    let id = e.library().visible().next().unwrap().id;

    // Des noms étranges, renommés puis remis, sur un disque qui ne sait pas forcément renommer sans risque.
    image::RgbImage::from_pixel(300, 200, image::Rgb([3, 9, 27])).save(first.join("Photos/Été 🦔.jpg")).unwrap();
    wait("photo ajoutée", || e.progress().is_none() && e.library().visible().filter(|p| p.ready).count() == 4);
    let all: Vec<PhotoId> = e.library().visible().map(|p| p.id).collect();
    let names = || e.library().visible().map(|p| p.name.clone()).collect::<std::collections::BTreeSet<_>>();
    let was = names();
    let how = SortHow::Rename(Naming { template: "Mer 🌊 {counter:2}".into(), first: 1, ..Default::default() }, Default::default());
    let op = e.apply_sort(Arc::new(e.simulate(&SortAsk { name: "x".into(), photos: all, how }).unwrap()), false).unwrap();
    wait("renommage", || !e.sorting());
    assert!(e.sort_state().unwrap().errors.is_empty() && names().iter().all(|n| n.starts_with("Mer 🌊 0")), "{:?}", names());
    e.undo_operation(op, false).unwrap();
    wait("retour", || !e.sorting());
    assert_eq!((names(), hash(&first)), (was, before.clone()));
    let odd = e.library().visible().find(|p| p.name.contains('🦔')).unwrap().id;
    std::fs::remove_file(e.path(odd).unwrap()).unwrap();
    wait("retirée", || e.library().get(odd).is_some_and(|p| p.missing));
    e.forget_missing(&[odd]);

    // L'app ne doit pas empêcher l'éjection : sans `-force`, elle échouerait sur un fichier ouvert.
    hdiutil(&["detach", &s(&first), "-quiet"]);
    wait("débranché", || e.path(id).is_none());
    assert!(e.library().visible().all(|p| !p.missing));
    e.mark(&[id], &Change::Rating(4), false);

    hdiutil(&["attach", dmg, "-mountpoint", &s(&second), "-quiet"]);
    wait("rebranché", || e.path(id).is_some_and(|p| p.starts_with(&second)));
    wait("XMP", || e.library().all().iter().all(|p| !p.unsaved));
    let x = e.path(id).unwrap().with_extension("xmp");
    assert_eq!(shelfcraft_media::xmp::parse(&std::fs::read(x).unwrap()).unwrap().rating, 4);
    assert_eq!(e.library().all().len(), 3);
    assert_eq!(hash(&second), before);
    drop(e);
}

#[test]
fn disque_externe() {
    cycle("APFS");
    cycle("ExFAT");
}
