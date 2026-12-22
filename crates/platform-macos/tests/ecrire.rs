//! Écrire dans de vraies photos (celles de `photos-test`, en copie) : macOS y lit la même image, les
//! nouvelles informations, et l'inverse rend le fichier d'origine à l'octet près.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![cfg(target_os = "macos")]

use shelfcraft_core::*;
use shelfcraft_media::{self as media, patch};
use shelfcraft_platform_macos::Mac;
use std::path::{Path, PathBuf};

fn samples(dirs: &[&str]) -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../photos-test");
    let mut v: Vec<PathBuf> = dirs.iter().flat_map(|d| std::fs::read_dir(root.join(d)).into_iter().flatten().flatten()).map(|e| e.path()).filter(|p| Kind::from_name(&p.to_string_lossy()).is_some_and(|k| k != Kind::Png)).collect();
    v.sort();
    v
}

/// Ce que macOS voit : l'image, sans appliquer l'orientation.
fn seen(path: &Path) -> blake3::Hash {
    blake3::hash(&Mac.decode_heic(path, 1200).unwrap().rgba)
}
fn sips(path: &Path) -> String {
    let o = std::process::Command::new("/usr/bin/sips").args(["-g", "pixelWidth", "-g", "pixelHeight", "-g", "make", "-g", "model"]).arg(path).output().unwrap();
    String::from_utf8_lossy(&o.stdout).lines().skip(1).collect::<Vec<_>>().join("\n")
}

#[test]
fn vraies_photos_modifiees_puis_rendues() {
    let marks = Marks { rating: 4, flag: Flag::Pick, label: Some(Label::Green), keywords: vec!["Lieu|Besançon".into(), "voyage".into()], ..Default::default() };
    let dir = std::env::temp_dir().join(format!("shelfcraft-ecrire-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut counts = [0; 2];
    for path in samples(&["JPEG-PNG-TIFF", "DNG", "HEIC"]) {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let kind = Kind::from_name(&name).unwrap();
        let old = std::fs::read(&path).unwrap();
        let copy = dir.join(&name);
        std::fs::write(&copy, &old).unwrap();
        let (image, info, shot) = (seen(&copy), sips(&copy), media::probe(&copy, kind).unwrap());
        let check = |list: &[patch::Splice], what: &str| -> Vec<u8> {
            let new = patch::apply(&old, list).unwrap();
            assert_eq!(patch::apply(&new, &patch::inverse(&old, list).unwrap()).unwrap(), old, "{name} : retour");
            std::fs::write(&copy, &new).unwrap();
            assert_eq!(seen(&copy), image, "{name}, {what} : l'image a changé");
            new
        };
        // Notes et mots-clés.
        let list = patch::embed(&old, kind, &marks, false).unwrap_or_else(|e| panic!("{name} : {e}"));
        let new = check(&list, "notes");
        assert_eq!(sips(&copy), info, "{name}");
        let after = media::probe(&copy, kind).unwrap();
        assert_eq!(after.shot, shot.shot, "{name} : prise de vue");
        let back = media::xmp::parse(&after.xmp.unwrap()).unwrap();
        assert_eq!(Marks { orientation: None, ..back }, marks, "{name}");
        // Une deuxième fois, par-dessus la première.
        let less = Marks { rating: 2, ..Default::default() };
        let list = patch::embed(&new, kind, &less, false).unwrap();
        let twice = patch::apply(&new, &list).unwrap();
        std::fs::write(&copy, &twice).unwrap();
        assert_eq!(seen(&copy), image, "{name}, deux fois");
        assert_eq!(media::xmp::parse(&media::probe(&copy, kind).unwrap().xmp.unwrap()).unwrap().rating, 2, "{name}");
        counts[0] += 1;
        if patch::can_orient(kind) {
            let o = shot.shot.orientation.right();
            check(&patch::orient(&old, kind, o).unwrap(), "rotation");
            assert_eq!(media::probe(&copy, kind).unwrap().shot, Shot { orientation: o, ..shot.shot.clone() }, "{name}");
            counts[1] += 1;
        }
        std::fs::remove_file(&copy).unwrap();
    }
    println!("{} photos annotées, {} tournées", counts[0], counts[1]);
    std::fs::remove_dir_all(dir).unwrap();
}
