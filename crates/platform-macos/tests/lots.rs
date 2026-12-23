//! Le travail de masse avec le vrai macOS : HEIC, étiquettes du Finder, dates, Corbeille, et de
//! vraies photos pour juger la ressemblance.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![cfg(target_os = "macos")]

use shelfcraft_core::settings::{HOME_VAR, XmpMode};
use shelfcraft_core::*;
use shelfcraft_engine::*;
use shelfcraft_platform_macos::Mac;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn samples(dirs: &[&str]) -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../photos-test");
    let mut v: Vec<PathBuf> = dirs.iter().flat_map(|d| std::fs::read_dir(root.join(d)).into_iter().flatten().flatten()).map(|e| e.path()).filter(|p| Kind::from_name(&p.to_string_lossy()).is_some()).collect();
    v.sort();
    v
}
fn state(p: &Path) -> (blake3::Hash, std::time::SystemTime, std::time::SystemTime, String) {
    let m = std::fs::metadata(p).unwrap();
    let tags = Command::new("/usr/bin/xattr").args(["-px", "com.apple.metadata:_kMDItemUserTags"]).arg(p).output().unwrap();
    (blake3::hash(&std::fs::read(p).unwrap()), m.modified().unwrap(), m.created().unwrap(), String::from_utf8_lossy(&tags.stdout).into())
}

#[test]
fn vrai_mac() {
    let dir = std::env::temp_dir().canonicalize().unwrap().join(format!("shelfcraft-mac-{}", std::process::id()));
    let photos = dir.join("Photos");
    std::fs::create_dir_all(&photos).unwrap();
    // SAFETY: seul test de ce programme.
    unsafe { std::env::set_var(HOME_VAR, dir.join("home")) };
    let all = samples(&["JPEG-PNG-TIFF", "HEIC", "RW2", "CR2", "DNG"]);
    if all.is_empty() {
        return;
    }
    for p in &all {
        std::fs::copy(p, photos.join(p.file_name().unwrap())).unwrap();
    }
    let e = Engine::open(Arc::new(Mac), Options { xmp: XmpMode::Auto, french_labels: false, cache_mb: 1000, access: Access::Full, backups: 3 }, || {}).map_err(|e| e.to_string()).unwrap();
    let wait = |what: &str, ok: &dyn Fn() -> bool| {
        let t = Instant::now();
        while !ok() {
            assert!(t.elapsed() < Duration::from_secs(50), "trop long : {what} {:#?}", e.sort_state());
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let calm = || wait("calme", &|| !e.sorting() && e.progress().is_none() && e.library().visible().all(|p| p.ready && !p.unsaved));
    let done = |errors: usize| {
        calm();
        let s = e.sort_state().unwrap();
        assert!(s.phase == Phase::Done && s.errors.len() == errors, "{s:#?}");
    };
    e.add_source(&photos, false).unwrap();
    wait("parcours", &|| e.library().visible().count() == all.len());
    calm();
    let ids = |k: Kind| e.library().visible().filter(|p| p.kind == k).map(|p| p.id).collect::<Vec<_>>();
    let file = |id: PhotoId| e.path(id).unwrap();

    // Étiquette du Finder et date de création anciennes : elles doivent survivre.
    let (jpeg, heic, dng) = (ids(Kind::Jpeg), ids(Kind::Heic), ids(Kind::Dng));
    let mine: Vec<PathBuf> = jpeg.iter().chain(&heic).chain(&dng).map(|i| file(*i)).collect();
    for p in &mine {
        let tag = "62706c6973743030a1015752656420360a080a0000000000000101000000000000000200000000000000000000000000000012";
        assert!(Command::new("/usr/bin/xattr").args(["-wx", "com.apple.metadata:_kMDItemUserTags", tag]).arg(p).status().unwrap().success());
    }
    let every: Vec<PathBuf> = e.library().visible().map(|p| file(p.id)).collect();
    let before: Vec<_> = every.iter().map(|p| state(p)).collect();
    assert!(!before.iter().filter(|b| !b.3.is_empty()).collect::<Vec<_>>().is_empty());
    let list: Vec<PhotoId> = e.library().visible().map(|p| p.id).collect();
    e.mark(&list, &Change::Rating(3), false);
    calm();
    assert_eq!(every.iter().map(|p| state(p)).collect::<Vec<_>>(), before);

    let t = Instant::now();
    let plan = e.plan_rewrite(&RewriteAsk { photos: list.clone(), what: What::Embed(vec![Kind::Jpeg, Kind::Heic, Kind::Dng]) });
    assert_eq!(plan.inside.len(), mine.len(), "{plan:?}");
    let noted = e.apply_rewrite(&plan, false).unwrap();
    done(0);
    let turned = e.apply_rewrite(&e.plan_rewrite(&RewriteAsk { photos: list.clone(), what: What::Rotate(Turn::Right) }), false).unwrap();
    done(0);
    println!("{} photos notées puis tournées en {:?}", list.len(), t.elapsed());
    for (p, b) in every.iter().zip(&before) {
        let s = state(p);
        assert_eq!((s.1, s.2, &s.3), (b.1, b.2, &b.3), "{} : dates et étiquettes", p.display());
        assert_eq!(s.0 != b.0, mine.contains(p), "{}", p.display());
    }
    for id in [turned, noted] {
        e.undo_operation(id, false).unwrap();
        done(0);
    }
    assert_eq!(every.iter().map(|p| state(p)).collect::<Vec<_>>(), before, "tout est rendu à l'octet près");

    // Ressemblance : de vrais exports, réduits et recompressés par macOS, sans date ni appareil.
    let out = photos.join("exports");
    std::fs::create_dir_all(&out).unwrap();
    let sources: Vec<PathBuf> = mine.iter().filter(|p| !p.to_string_lossy().contains("Logo")).cloned().collect();
    for (k, p) in sources.iter().enumerate() {
        let to = out.join(format!("export-{k}.jpg"));
        let (size, quality) = [("1600", "80"), ("900", "45"), ("2048", "60")][k % 3];
        assert!(Command::new("/usr/bin/sips").args(["-Z", size, "-s", "format", "jpeg", "-s", "formatOptions", quality]).arg(p).arg("--out").arg(&to).output().unwrap().status.success());
    }
    e.rescan();
    wait("exports", &|| e.library().visible().count() == all.len() + sources.len());
    calm();
    let everything: Vec<PhotoId> = e.library().visible().map(|p| p.id).collect();
    let name = |id: PhotoId| e.library().get(id).unwrap().name.clone();
    for likeness in [0, 2, 4, 7, 10] {
        e.find_duplicates(everything.clone(), likeness);
        wait("doublons", &|| e.duplicates_state().phase == Some(Phase::Done));
        let groups = e.duplicates().0;
        let (mut good, mut bad) = (0, Vec::new());
        let grouped: std::collections::HashSet<String> = groups.iter().flat_map(|g| &g.photos).map(|p| name(*p)).collect();
        let lost: Vec<String> = sources.iter().enumerate().filter(|(k, _)| !grouped.contains(&format!("export-{k}.jpg"))).map(|(_, p)| p.extension().unwrap().to_string_lossy().into_owned()).collect();
        for g in groups.iter() {
            let names: Vec<String> = g.photos.iter().map(|p| name(*p)).collect();
            let sources_in = names.iter().filter(|n| !n.starts_with("export-")).count();
            let right = names.iter().filter_map(|n| n.strip_prefix("export-")?.strip_suffix(".jpg")?.parse::<usize>().ok()).filter(|k| names.contains(&sources[*k].file_name().unwrap().to_string_lossy().into_owned())).count();
            good += right;
            if sources_in != 1 || right != names.len() - 1 {
                bad.push(names);
            }
        }
        println!("ressemblance {likeness} : {good} exports sur {} retrouvés, {} groupes douteux {bad:?}, manqués : {lost:?}", sources.len(), bad.len());
        // Un export d'une photo ordinaire se retrouve ; aucune autre photo n'est prise pour un double.
        assert!(bad.is_empty() && (likeness < 4 || good >= 16));
    }

    // La vraie Corbeille, puis retour.
    let small = photos.join("a jeter.jpg");
    std::fs::copy(&mine[0], &small).unwrap();
    e.rescan();
    wait("copie", &|| e.library().visible().any(|p| p.name == "a jeter.jpg"));
    calm();
    let copy = e.library().visible().find(|p| p.name == "a jeter.jpg").unwrap().id;
    let was = state(&small);
    let op = e.trash_duplicates(TrashJob { groups: vec![TrashGroup { exact: true, keep: jpeg[0], remove: vec![copy] }], merge: false }, false).unwrap();
    done(0);
    assert!(!small.exists());
    let row = e.operation_files(op).unwrap()[0].clone();
    println!("jetée ici : {}", row.to.1);
    e.undo_operation(op, false).unwrap();
    calm();
    let s = e.sort_state().unwrap();
    println!("reprise : {:?}", s.errors);
    if s.errors.is_empty() {
        assert_eq!(state(&small), was);
    }
    drop(e);
    let _ = std::fs::remove_dir_all(dir);
}
