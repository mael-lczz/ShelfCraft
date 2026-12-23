//! Une vraie carte (image disque exFAT) : détection, import, éjection, disque plein.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![cfg(target_os = "macos")]

use shelfcraft_core::settings::{HOME_VAR, XmpMode};
use shelfcraft_core::*;
use shelfcraft_engine::{Ask, Engine, Options, Phase};
use shelfcraft_platform_macos::Mac;
use std::collections::HashSet;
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

fn wait(what: &str, ok: impl Fn() -> bool) {
    let t = Instant::now();
    while !ok() {
        assert!(t.elapsed() < Duration::from_secs(20), "trop long : {what}");
        std::thread::sleep(Duration::from_millis(30));
    }
}

/// macOS, mais sans la place libre : l'import doit survivre à un disque qui se remplit en route.
struct Blind;
impl Platform for Blind {
    fn volumes(&self) -> Vec<Volume> {
        Mac.volumes()
    }
    fn decode_heic(&self, p: &Path, max: u32) -> Result<Pixels, String> {
        Mac.decode_heic(p, max)
    }
    fn uncached(&self, f: &std::fs::File) {
        Mac.uncached(f);
    }
}

fn disk(dir: &Path, name: &str, size: &str) -> PathBuf {
    let (dmg, at) = (dir.join(format!("{name}.dmg")), dir.join(name));
    hdiutil(&["create", "-size", size, "-fs", "ExFAT", "-volname", name, "-quiet", dmg.to_str().unwrap()]);
    hdiutil(&["attach", dmg.to_str().unwrap(), "-mountpoint", at.to_str().unwrap(), "-quiet"]);
    at
}

#[test]
fn carte_exfat() {
    let dir = std::env::temp_dir().canonicalize().unwrap().join(format!("shelfcraft-carte-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("Photos")).unwrap();
    let _clean = Clean(dir.clone(), vec![dir.join("CARTE"), dir.join("PETIT")]);
    // SAFETY: ce fichier ne contient qu'un test, seul à toucher l'environnement.
    unsafe { std::env::set_var(HOME_VAR, dir.join("home")) };
    let options = Options { xmp: XmpMode::Auto, french_labels: false, cache_mb: 1000, access: Access::Full, backups: 3 };
    let e = Engine::open(Arc::new(Mac), options, || {}).map_err(|e| e.to_string()).unwrap();
    let card = {
        let c = disk(&dir, "CARTE", "60m");
        std::fs::create_dir_all(c.join("DCIM/100_PANA")).unwrap();
        for k in 0..12u8 {
            std::fs::write(c.join(format!("DCIM/100_PANA/P{k:04}.RW2")), vec![k; 2_500_000]).unwrap();
        }
        c
    };
    wait("arrivée", || e.plugged().iter().any(|m| m.volume.mount == card));
    let m = e.plugged().into_iter().find(|m| m.volume.mount == card).unwrap();
    assert!(m.volume.removable && !m.volume.uuid.starts_with("nom:"), "{m:?}");
    assert!(e.arrivals().iter().any(|a| a.volume.uuid == m.volume.uuid));
    assert!(!Mac.volumes().iter().any(|v| v.mount == Path::new("/") && v.removable));

    let x = e.browse(&card).unwrap();
    wait("lecture", || x.shelf().done());
    let all: HashSet<PhotoId> = x.shelf().items.iter().map(|p| p.id).collect();
    assert_eq!(all.len(), 12);
    // Trop petit : refusé avant de commencer.
    let small = disk(&dir, "PETIT", "20m");
    let o = ImportOptions { dest: small.clone(), ..Default::default() };
    assert!(!e.plan(&x.pick(&all), &o).unwrap().fits());
    e.start_import(Ask::new(&x, &all, o.clone(), false)).unwrap();
    wait("refus", || !e.importing());
    let s = e.import_state().unwrap();
    assert!(s.phase == Phase::Stopped && s.done == 0 && s.message.is_some(), "{s:?}");
    // Assez grand.
    let dest = dir.join("Photos");
    e.start_import(Ask::new(&x, &all, ImportOptions { dest: dest.clone(), ..Default::default() }, false)).unwrap();
    wait("import", || !e.importing());
    let s = e.import_state().unwrap();
    assert_eq!((s.phase, s.done, s.errors.len()), (Phase::Done, 12, 0), "{s:?}");
    for k in 0..12u8 {
        let n = format!("P{k:04}.RW2");
        let (a, b) = (card.join("DCIM/100_PANA").join(&n), dest.join(&n));
        assert_eq!(std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap());
        let t = |p: &Path| p.metadata().unwrap().modified().unwrap();
        assert_eq!(t(&a), t(&b), "la date suit");
    }
    x.cancel();
    // L'éjection passe, même juste après une lecture.
    e.notices();
    e.eject(&m.volume.uuid);
    wait("éjection", || !e.plugged().iter().any(|p| p.volume.uuid == m.volume.uuid));
    assert!(!card.join("DCIM").exists());
    drop(e);

    // Un disque qui se remplit pendant la copie.
    hdiutil(&["attach", dir.join("CARTE.dmg").to_str().unwrap(), "-mountpoint", card.to_str().unwrap(), "-quiet"]);
    let e = Engine::open(Arc::new(Blind), options, || {}).map_err(|e| e.to_string()).unwrap();
    let x = e.browse(&card).unwrap();
    wait("relecture", || x.shelf().done());
    assert!(x.shelf().items.iter().all(|p| p.known), "reconnues après une relance");
    let all: HashSet<PhotoId> = x.shelf().items.iter().map(|p| p.id).collect();
    e.start_import(Ask::new(&x, &all, o, false)).unwrap();
    wait("plein", || !e.importing());
    let s = e.import_state().unwrap();
    assert!(s.phase == Phase::Stopped && s.done > 2 && s.done < 12 && s.message.is_some(), "{s:?}");
    let left: Vec<String> = std::fs::read_dir(&small).unwrap().flatten().map(|f| f.file_name().into_string().unwrap()).filter(|n| n.contains("import") || n.ends_with(".RW2") && !n.starts_with("._")).collect();
    assert_eq!(left.len(), s.done, "ni copie inachevée ni fichier vide : {left:?}");
    for n in left {
        assert_eq!(std::fs::read(small.join(&n)).unwrap(), std::fs::read(card.join("DCIM/100_PANA").join(&n)).unwrap());
    }
    x.cancel();
}
