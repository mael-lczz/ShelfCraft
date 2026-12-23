//! L'app tuée net à chaque étape d'une indexation, d'un import ou d'une écriture de XMP. Au lancement
//! suivant : aucun fichier incomplet, aucune note perdue, aucune photo en double.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use shelfcraft_core::settings::{HOME_VAR, XmpMode};
use shelfcraft_core::*;
use shelfcraft_engine::{Ask, Change, Engine, Options, Phase};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

const STEP: &str = "SHELFCRAFT_COUPURE";

/// Une carte et un disque. `simple` : un disque comme l'exFAT, qui ne sait pas renommer sans risque.
struct Disks {
    dir: PathBuf,
    simple: bool,
}

impl Platform for Disks {
    fn volumes(&self) -> Vec<Volume> {
        ["disque", "carte"].map(|n| Volume { uuid: n.into(), name: n.into(), mount: self.dir.join(n), removable: n == "carte", read_only: false }).into()
    }
    fn decode_heic(&self, _: &Path, _: u32) -> Result<Pixels, String> {
        Err("non".into())
    }
    fn rename_new(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        if self.simple {
            return platform::rename_new(from, to);
        }
        // Un lien dur refuse un nom pris, d'un seul coup.
        std::fs::hard_link(from, to)?;
        std::fs::remove_file(from)
    }
}

fn open(dir: &Path, simple: bool) -> Engine {
    let o = Options { xmp: XmpMode::Auto, french_labels: false, cache_mb: 500, access: Access::Full, backups: 3 };
    Engine::open(Arc::new(Disks { dir: dir.into(), simple }), o, || {}).map_err(|e| e.to_string()).unwrap()
}

fn wait(what: &str, mut ok: impl FnMut() -> bool) {
    let t = Instant::now();
    while !ok() {
        assert!(t.elapsed() < Duration::from_secs(30), "trop long : {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn jpeg(p: &Path, seed: u8) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    image::RgbImage::from_fn(160, 120, |x, y| image::Rgb([x as u8 ^ seed, y as u8, seed])).save(p).unwrap();
}

fn xmp(rating: u8) -> Vec<u8> {
    let m = Marks { rating, ..Default::default() };
    shelfcraft_media::xmp::update(None, &m, false, "").unwrap()
}

/// Tous les fichiers d'un dossier, cachés compris, avec leur empreinte.
fn files(d: &Path) -> BTreeMap<String, blake3::Hash> {
    let (mut out, mut todo) = (BTreeMap::new(), vec![d.to_path_buf()]);
    while let Some(x) = todo.pop() {
        for e in std::fs::read_dir(x).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                todo.push(p);
            } else {
                out.insert(p.strip_prefix(d).unwrap().to_string_lossy().into_owned(), blake3::hash(&std::fs::read(&p).unwrap()));
            }
        }
    }
    out
}

/// Prépare les fichiers, une seule fois.
fn prepare(dir: &Path, what: &str) {
    std::fs::create_dir_all(dir.join("disque/Photos")).unwrap();
    std::fs::create_dir_all(dir.join("carte/DCIM")).unwrap();
    if what.starts_with("import") {
        for k in 0..3u8 {
            // Une paire et son XMP, puis des photos seules. Un DNG fabriqué : un JPEG sous un autre nom.
            jpeg(&dir.join(format!("carte/DCIM/P{k}.jpg")), k * 50);
            std::fs::write(dir.join(format!("carte/DCIM/P{k}.xmp")), xmp(k + 1)).unwrap();
        }
        std::fs::write(dir.join("carte/DCIM/P0.RW2"), [7u8; 5000]).unwrap();
        // Un nom déjà pris à l'arrivée.
        jpeg(&dir.join("disque/Photos/P1.jpg"), 200);
    } else {
        for k in 0..4u8 {
            jpeg(&dir.join(format!("disque/Photos/{}/P{k}.jpg", ["a", "é 🦔"][k as usize % 2])), k * 60);
        }
        std::fs::write(dir.join("disque/Photos/a/P0.xmp"), xmp(3)).unwrap();
    }
}

fn import(e: &Engine, dir: &Path) {
    let b = e.browse(&dir.join("carte")).unwrap();
    wait("lecture", || b.shelf().done());
    let ids: HashSet<PhotoId> = b.shelf().items.iter().filter(|p| !p.known).map(|p| p.id).collect();
    b.cancel();
    if ids.is_empty() {
        return;
    }
    let o = ImportOptions { dest: dir.join("disque/Photos"), folders: "Jour".into(), keywords: vec!["mer".into()], ..Default::default() };
    e.start_import(Ask::new(&b, &ids, o, false)).unwrap();
    wait("import", || !e.importing());
    assert_eq!(e.import_state().unwrap().phase, Phase::Done, "{:?}", e.import_state());
}

fn quiet(e: &Engine) {
    let mut n = 0;
    wait("indexation", || {
        let calm = e.progress().is_none() && e.library().visible().all(|p| p.ready);
        n += 1;
        calm && n > 20
    });
}

/// Le scénario ; `k` : l'étape où tout s'arrête, ou -1 pour vérifier après.
#[test]
#[ignore = "processus fils de coupe_partout"]
fn enfant() {
    let Ok(arg) = std::env::var(STEP) else { return };
    let mut a = arg.split('|');
    let (dir, what, k) = (PathBuf::from(a.next().unwrap()), a.next().unwrap().to_string(), a.next().unwrap().parse::<i64>().unwrap());
    // SAFETY: seul test de ce processus.
    unsafe { std::env::set_var(HOME_VAR, dir.join("home")) };
    let simple = what.ends_with("simple");
    if k >= 0 {
        prepare(&dir, &what);
    }
    // Une deuxième coupure, pendant la reprise, ne doit rien changer non plus.
    if k == -1 && what.starts_with("import") && dir.join("home/import-en-cours.jsonl").exists() {
        std::fs::copy(dir.join("home/import-en-cours.jsonl"), dir.join("trace")).unwrap();
        drop(open(&dir, simple));
        std::fs::copy(dir.join("trace"), dir.join("home/import-en-cours.jsonl")).unwrap();
    }
    let e = open(&dir, simple);
    let photos = dir.join("disque/Photos");
    if k >= 0 {
        if what != "index" {
            e.add_source(&photos, false).unwrap();
            quiet(&e);
        }
        e.die_after(k);
        if what.starts_with("import") {
            import(&e, &dir);
        } else {
            if what == "index" {
                e.add_source(&photos, false).unwrap();
                quiet(&e);
            }
            let ids: Vec<PhotoId> = e.library().visible().map(|p| p.id).collect();
            e.mark(&ids, &Change::Rating(5), false);
            // Une note est acquise quand le catalogue l'a écrite, pas avant.
            e.flush();
            std::fs::write(dir.join("noté"), "").unwrap();
            e.save_metadata_now();
        }
        e.flush();
        std::fs::write(dir.join("fini"), "").unwrap();
        return;
    }
    // Après la coupure.
    if e.library().sources.is_empty() {
        e.add_source(&photos, false).unwrap();
    }
    std::thread::sleep(Duration::from_millis(300));
    quiet(&e);
    if what.starts_with("import") {
        import(&e, &dir);
        quiet(&e);
        wait("XMP", || e.library().all().iter().all(|p| !p.unsaved));
        let (card, got) = (files(&dir.join("carte")), files(&photos));
        assert!(got.keys().all(|n| !n.contains(".tmp")), "{:?}", got.keys());
        assert!(got.iter().filter(|f| !f.0.ends_with("xmp")).all(|f| std::fs::metadata(photos.join(f.0)).unwrap().len() > 0), "fichier vide");
        for (n, h) in card.iter().filter(|c| !c.0.ends_with(".xmp")) {
            let copies: Vec<&String> = got.iter().filter(|g| g.1 == h).map(|g| g.0).collect();
            assert_eq!(copies.len(), 1, "{n} : {copies:?}");
            // Sa note, venue du XMP, l'a suivie ; le mot-clé de l'import est posé une fois.
            let lib = e.library();
            let file = copies[0].rsplit('/').next().unwrap();
            let p = lib.visible().find(|p| p.name == file && lib.path(p).unwrap() == photos.join(copies[0])).unwrap();
            assert_eq!(p.marks.keywords, ["mer"], "{n}");
            assert!(lib.imported.contains_key(&p.id), "{n} n'est pas au journal");
            // Le XMP d'une paire appartient au RAW.
            let want = if n.ends_with("P0.jpg") { 0 } else { n.as_bytes()[n.len() - 5] - b'0' + 1 };
            assert_eq!(p.marks.rating, want, "{n}");
        }
        assert_eq!(e.library().visible().count(), 5);
    } else {
        assert_eq!(e.library().visible().count(), 4, "une photo en double ou oubliée");
        let noted = dir.join("noté").exists();
        wait("XMP", || e.library().all().iter().all(|p| !p.unsaved));
        let lib = e.library();
        for p in lib.visible() {
            assert!(p.error.is_none() && p.shot.width == 160, "{p:?}");
            let side = lib.path(p).unwrap().with_extension("xmp");
            let r = std::fs::read(&side).ok().map(|x| shelfcraft_media::xmp::parse(&x).unwrap().rating);
            assert_eq!(r.unwrap_or(0), p.marks.rating, "le XMP et le catalogue se contredisent");
            if noted {
                assert_eq!(p.marks.rating, 5, "note perdue");
            }
        }
    }
    let ok = shelfcraft_catalog::backup::verify_current();
    assert!(ok.is_ok(), "{ok:?}");
}

#[test]
fn coupe_partout() {
    let base = std::env::temp_dir().canonicalize().unwrap().join(format!("shelfcraft-coupure-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let run = |dir: &Path, name: &str, k: i64| {
        let o = Command::new(std::env::current_exe().unwrap()).args(["--exact", "enfant", "--ignored", "--nocapture"]).env(STEP, format!("{}|{name}|{k}", dir.display())).output().unwrap();
        (o.status.code(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    std::thread::scope(|s| {
        for (name, first) in ["import", "import-simple", "index", "xmp"].iter().flat_map(|n| [(*n, 0), (*n, 1)]) {
            let (base, run) = (&base, &run);
            s.spawn(move || {
                for k in (first..400).step_by(2) {
                    let dir = base.join(format!("{name}-{k}"));
                    std::fs::create_dir_all(&dir).unwrap();
                    let (code, log) = run(&dir, name, k);
                    let end = dir.join("fini").exists();
                    assert!(end || code == Some(9), "{name}, étape {k} : {code:?} {log}");
                    let (code, log) = run(&dir, name, -1);
                    assert_eq!(code, Some(0), "{name}, coupé à l'étape {k} : {log}");
                    let _ = std::fs::remove_dir_all(&dir);
                    if end {
                        assert!(k > 5, "{name} : trop peu d'étapes ({k})");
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
