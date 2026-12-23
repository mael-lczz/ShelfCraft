//! Fichiers coupés ou abîmés : jamais de panique, jamais d'attente sans fin.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use shelfcraft_core::platform::Neutral;
use shelfcraft_core::*;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Hasard reproductible.
struct Dice(u64);
impl Dice {
    fn roll(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % n.max(1)
    }
}

fn try_file(path: &Path, kind: Kind, what: &str) {
    let t = Instant::now();
    let r = std::panic::catch_unwind(|| {
        let _ = shelfcraft_media::fingerprint(path);
        if let Ok(p) = shelfcraft_media::probe(path, kind) {
            // La description peut être fausse : le décodeur ne doit pas la croire.
            if let Ok(x) = shelfcraft_media::load(path, kind, &p, 512, &Neutral) {
                assert_eq!(x.rgba.len(), x.w as usize * x.h as usize * 4);
            }
            if let Some(x) = &p.xmp {
                let _ = shelfcraft_media::xmp::parse(x);
            }
        }
    });
    assert!(r.is_ok(), "panique : {what}");
    assert!(t.elapsed() < Duration::from_secs(8), "trop long : {what}, {:?}", t.elapsed());
}

/// Des photos fabriquées et, sur l'ordinateur de l'auteur, une vraie photo de chaque format.
fn samples(dir: &Path) -> Vec<PathBuf> {
    let img = image::RgbImage::from_fn(900, 600, |x, y| image::Rgb([x as u8, y as u8, (x * y) as u8]));
    let mut v: Vec<PathBuf> = ["a.jpg", "b.png", "c.tif"].iter().map(|n| dir.join(n)).collect();
    v.iter().for_each(|p| img.save(p).unwrap());
    let real = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../photos-test");
    for d in ["RW2", "CR2", "DNG", "HEIC", "JPEG-PNG-TIFF"] {
        let mut l: Vec<PathBuf> = std::fs::read_dir(real.join(d)).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.file_name().and_then(|n| n.to_str()).and_then(Kind::from_name).is_some()).collect();
        l.sort();
        v.extend(l.into_iter().take(1));
    }
    v
}

#[test]
fn coupes_et_abimes() {
    let dir = std::env::temp_dir().join(format!("shelfcraft-abimes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let list = samples(&dir);
    std::thread::scope(|s| {
        for (n, f) in list.iter().enumerate() {
            let dir = &dir;
            s.spawn(move || {
                let name = f.file_name().unwrap().to_string_lossy().into_owned();
                let kind = Kind::from_name(&name).unwrap();
                let whole = std::fs::read(f).unwrap();
                let to = dir.join(format!("essai-{n}.{}", name.rsplit('.').next().unwrap()));
                let mut dice = Dice(n as u64 + 1);
                // Coupé : au début, où sont les en-têtes, puis un peu partout.
                for k in (0..16).map(|k| k * 13).chain((0..14).map(|k| whole.len() * k / 14)) {
                    std::fs::write(&to, &whole[..k.min(whole.len())]).unwrap();
                    try_file(&to, kind, &format!("{name} coupé à {k}"));
                }
                // Des octets changés, surtout dans les en-têtes.
                for k in 0..60 {
                    let mut b = whole.clone();
                    let zone = if k % 3 == 0 { b.len() } else { b.len().min(6000) };
                    for _ in 0..=dice.roll(12) {
                        let at = dice.roll(zone);
                        b[at] = [0, 0xff, dice.roll(256) as u8][k % 3];
                    }
                    std::fs::write(&to, &b).unwrap();
                    try_file(&to, kind, &format!("{name} abîmé, essai {k}"));
                }
            });
        }
    });
    // Le mauvais format sous une extension connue.
    for (ext, kind) in [("RW2", Kind::Rw2), ("CR3", Kind::Cr3), ("HEIC", Kind::Heic), ("DNG", Kind::Dng), ("jpg", Kind::Jpeg)] {
        for (k, data) in [&b""[..], b"\0", b"du texte", &[0xff; 5000], &[0; 5000]].into_iter().enumerate() {
            let p = dir.join(format!("faux-{k}.{ext}"));
            std::fs::write(&p, data).unwrap();
            try_file(&p, kind, &format!("faux {ext} {k}"));
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn xmp_invalides() {
    let good = shelfcraft_media::xmp::update(None, &Marks { rating: 4, keywords: vec!["Lieu|Besançon".into()], ..Default::default() }, false, "RW2").unwrap();
    let mut dice = Dice(9);
    for k in 0..4000 {
        let mut b = good.clone();
        match k % 3 {
            0 => b.truncate(dice.roll(b.len())),
            1 => (0..=dice.roll(6)).for_each(|_| {
                let at = dice.roll(b.len());
                b[at] = b"<>&\"'/ \0\xff\xc3x="[dice.roll(12)];
            }),
            _ => {
                let (a, n) = (dice.roll(b.len()), dice.roll(80));
                b.drain(a..(a + n).min(good.len()));
            }
        }
        // Lu ou refusé ; et si l'on écrit dedans, ce qui sort se relit.
        let _ = shelfcraft_media::xmp::parse(&b);
        let want = Marks { rating: 2, ..Default::default() };
        if let Ok(new) = shelfcraft_media::xmp::update(Some(&b), &want, false, "") {
            assert_eq!(shelfcraft_media::xmp::parse(&new).map(|m| m.rating), Ok(2), "{}", String::from_utf8_lossy(&b));
        }
    }
}
