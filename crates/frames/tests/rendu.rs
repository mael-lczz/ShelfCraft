//! Le rendu : fidèle d'une taille à l'autre, aux bonnes couleurs, et relisible dans chaque format.
//! `SHELFCRAFT_SHOTS=<dossier>` et `SHELFCRAFT_PHOTOS=<dossier>` : une planche avec de vraies photos.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use shelfcraft_core::frame::*;
use shelfcraft_core::platform::Neutral;
use shelfcraft_core::*;
use shelfcraft_frames::*;
use shelfcraft_media as media;
use std::path::{Path, PathBuf};

fn fonts() -> Fonts {
    Fonts::load(Path::new("/nulle/part"))
}
fn facts() -> Facts {
    let shot = Shot { camera: Some("Lumix S5 II".into()), lens: Some("LUMIX S 35/F1.8".into()), focal: Some(35.0), aperture: Some(1.8), shutter: Some(0.004), iso: Some(400), taken: date::parse("2026-12-13 09:05:07"), ..Default::default() };
    Facts { shot, ..Default::default() }
}
/// Une photo sans détail trop fin, pour comparer deux tailles.
fn photo(w: u32, h: u32) -> Pixels {
    let rgba = (0..w * h).flat_map(|k| [((k % w) * 255 / w) as u8, ((k / w) * 200 / h) as u8, 120, 255]).collect();
    Pixels { w, h, rgba }
}
fn draw(f: &Frame, x: &Facts, p: &Pixels, fonts: &Fonts, long: Option<u32>, logo: Option<&Logo>) -> (Pixels, Plan) {
    let f = &Frame { output: Output { long, ..f.output.clone() }, ..f.clone() };
    let plan = f.plan(p.w, p.h, None);
    (render(&Input { frame: f, facts: x, photo: p, wide: false, tone: Rgb([40, 90, 160]), logo, fonts }, &plan).unwrap(), plan)
}
fn at(p: &Pixels, x: u32, y: u32) -> [u8; 3] {
    let k = ((y * p.w + x) * 4) as usize;
    [p.rgba[k], p.rgba[k + 1], p.rgba[k + 2]]
}
const SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 300 100"><rect width="300" height="100" fill="#e00000"/></svg>"##;

/// L'aperçu est le fichier en plus petit : même dessin, réduit.
#[test]
fn apercu_fidele() {
    let (f, p, x) = (fonts(), photo(3000, 2000), facts());
    let logo = Logo::read(SVG, &f).unwrap();
    for m in Model::ALL {
        for ratio in [Ratio::Photo, Ratio::Fixed(4.0, 5.0)] {
            let mut frame = model(m);
            frame.logo = LogoSpot::Right;
            frame.output.ratio = ratio;
            let (big, _) = draw(&frame, &x, &p, &f, Some(3000), Some(&logo));
            let (small, _) = draw(&frame, &x, &p, &f, Some(1000), Some(&logo));
            let down = media::resize(&big, [0.0, 0.0, 1.0, 1.0], small.w, small.h).unwrap();
            let gap: f64 = small.rgba.iter().zip(&down.rgba).map(|(a, b)| a.abs_diff(*b) as f64).sum::<f64>() / small.rgba.len() as f64;
            let far = small.rgba.iter().zip(&down.rgba).filter(|(a, b)| a.abs_diff(**b) > 70).count();
            assert!(gap < 0.6 && far * 400 < small.rgba.len(), "{m:?} {ratio:?} : écart moyen {gap:.2}, {far} valeurs éloignées");
        }
    }
}

#[test]
fn marges_coins_et_texte() {
    let (f, p, x) = (fonts(), photo(1200, 800), facts());
    let mut frame = Frame { radius: 6.0, color: Rgb([250, 240, 230]), ..model(Model::Polaroid) };
    let (img, plan) = draw(&frame, &x, &p, &f, None, None);
    let [px, py, pw, ph] = plan.photo;
    assert_eq!((pw, ph), (1200, 800));
    assert_eq!(at(&img, 2, 2), [250, 240, 230]);
    assert_eq!(at(&img, px, py), [250, 240, 230], "coin arrondi");
    assert_eq!(at(&img, px + pw / 2, py + ph / 2), at(&p, 600, 400), "la photo n'est pas touchée");
    // Du texte sombre sous la photo, et plus rien quand les informations manquent.
    let dark = |i: &Pixels| (py + ph..i.h).flat_map(|y| (0..i.w).map(move |x| (x, y))).filter(|(x, y)| at(i, *x, *y)[0] < 90).count();
    assert!(dark(&img) > 500);
    let (none, _) = draw(&frame, &Facts::default(), &p, &f, None, None);
    assert_eq!(dark(&none), 0);
    // Un texte beaucoup trop long rétrécit au lieu de sortir.
    frame.lines = vec![Line { text: "Un titre vraiment interminable ".repeat(8), size: 9.0, ..Default::default() }];
    let (long, _) = draw(&frame, &x, &p, &f, None, None);
    assert!(dark(&long) > 300 && (0..long.h).all(|y| at(&long, 1, y)[0] > 200 && at(&long, long.w - 2, y)[0] > 200));
    // Fond noir : texte clair.
    let (night, plan) = draw(&model(Model::BandDark), &x, &p, &f, None, None);
    let below = plan.photo[1] + plan.photo[3];
    assert!((below..night.h).flat_map(|y| (0..night.w).map(move |x| (x, y))).filter(|(x, y)| at(&night, *x, *y)[1] > 200).count() > 500);
}

#[test]
fn logos() {
    let f = fonts();
    let l = Logo::read(SVG, &f).unwrap();
    assert_eq!(l.aspect, 3.0);
    let (p, x) = (photo(1200, 800), facts());
    let red = |i: &Pixels| i.rgba.as_chunks::<4>().0.iter().filter(|c| c[0] > 200 && c[1] < 20 && c[2] < 20).count();
    let mut frame = Frame { logo: LogoSpot::Right, ..model(Model::Band) };
    let (img, _) = draw(&frame, &x, &p, &f, None, Some(&l));
    // Sept centièmes de 800 pixels de haut, trois fois plus large.
    assert!(red(&img).abs_diff(56 * 168) < 400, "{}", red(&img));
    frame.logo_tint = true;
    assert_eq!(red(&draw(&frame, &x, &p, &f, None, Some(&l)).0), 0);
    // Un PNG perd ses bords transparents.
    let mut png = Vec::new();
    let i = image::RgbaImage::from_fn(100, 100, |x, y| image::Rgba([0, 0, 0, if (20..60).contains(&x) && (40..60).contains(&y) { 255 } else { 0 }]));
    i.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
    assert_eq!(Logo::read(&png, &f).unwrap().aspect, 2.0);
    // Ni fichier extérieur, ni contenu douteux.
    assert!(Logo::read(b"pas un logo", &f).is_err() && Logo::read(b"<svg xmlns='http://www.w3.org/2000/svg'/>", &f).is_err());
    let out = br#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"><image href="/etc/hosts" width="9" height="9"/></svg>"#;
    let _ = Logo::read(out, &f);
}

/// Profil de couleurs, dimensions et prise de vue se relisent ; la position GPS part si on le demande.
#[test]
fn formats_relus() {
    let dir = std::env::temp_dir().join(format!("shelfcraft-cadres-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let real = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../photos-test/JPEG-PNG-TIFF/20260912_161625_Nancray_iPhoneCoco_IMG_019671.JPG");
    let p = photo(640, 480);
    for (format, name) in [(Format::Jpeg, "a.jpg"), (Format::Png, "a.png")] {
        for wide in [false, true] {
            let path = dir.join(name);
            std::fs::write(&path, encode(&p, wide, None, format, 95).unwrap()).unwrap();
            let kind = Kind::from_name(name).unwrap();
            let (back, w) = media::load_as(&path, kind, &media::probe(&path, kind).unwrap(), u32::MAX, &Neutral, None).unwrap();
            assert_eq!((back.w, back.h, w), (640, 480, wide), "{format:?}");
            let gap = back.rgba.iter().zip(&p.rgba).map(|(a, b)| a.abs_diff(*b) as u64).sum::<u64>() / p.rgba.len() as u64;
            assert!(gap <= 1, "{format:?} : {gap}");
        }
    }
    for (format, head) in [(Format::Webp, &b"RIFF"[..]), (Format::Avif, &b"\0\0\0"[..])] {
        assert!(encode(&p, true, None, format, 80).unwrap().starts_with(head));
    }
    if real.exists() {
        let from = media::probe(&real, Kind::Jpeg).unwrap();
        let meta = media::Meta::read(&real, Kind::Jpeg, &from.previews);
        assert_eq!(meta.make().as_deref(), Some("Apple"));
        assert!(from.shot.gps.is_some());
        for gps in [false, true] {
            for (format, name) in [(Format::Jpeg, "b.jpg"), (Format::Png, "b.png")] {
                let path = dir.join(name);
                std::fs::write(&path, encode(&p, false, Some(meta.block(640, 480, false, gps)), format, 90).unwrap()).unwrap();
                let s = media::probe(&path, Kind::from_name(name).unwrap()).unwrap().shot;
                assert_eq!((s.width, s.height, s.orientation.get()), (640, 480, 1));
                assert_eq!((&s.camera, &s.lens, s.focal, s.aperture, s.shutter, s.iso, s.taken), (&from.shot.camera, &from.shot.lens, from.shot.focal, from.shot.aperture, from.shot.shutter, from.shot.iso, from.shot.taken));
                assert_eq!(s.gps, from.shot.gps.filter(|_| gps), "{format:?}");
            }
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn planche() {
    let (Some(out), Some(from)) = (std::env::var_os("SHELFCRAFT_SHOTS").map(PathBuf::from), std::env::var_os("SHELFCRAFT_PHOTOS").map(PathBuf::from)) else { return };
    let f = fonts();
    let mut files: Vec<PathBuf> = std::fs::read_dir(from).unwrap().flatten().map(|e| e.path()).filter(|p| Kind::from_name(&p.to_string_lossy()).is_some_and(|k| k != Kind::Heic)).collect();
    files.sort();
    let logo = Logo::read(br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><circle cx="50" cy="50" r="48" fill="#0a7d75"/><path d="M25 65 45 35 58 52 66 42 80 65Z" fill="#fff"/></svg>"##, &f).unwrap();
    for (n, path) in files.iter().take(4).enumerate() {
        let kind = Kind::from_name(&path.to_string_lossy()).unwrap();
        let probe = media::probe(path, kind).unwrap();
        let (p, wide) = media::load_as(path, kind, &probe, 2000, &Neutral, Some(false)).unwrap();
        let p = media::upright(p, probe.shot.orientation);
        let x = Facts { shot: probe.shot.clone(), ..Default::default() };
        let tone = dominant(&media::shrink(p.clone(), 256));
        for (k, m) in Model::ALL.into_iter().enumerate() {
            let mut frame = model(m);
            if n % 2 == 1 {
                frame.output.ratio = Ratio::Fixed(4.0, 5.0);
                frame.fill = if k % 2 == 0 { Fill::Pale } else { Fill::Deep };
            }
            let plan = frame.plan(p.w, p.h, Some(900));
            let img = render(&Input { frame: &frame, facts: &x, photo: &p, wide, tone, logo: Some(&logo), fonts: &f }, &plan).unwrap();
            std::fs::write(out.join(format!("cadre-{n}-{}.jpg", m.code())), encode(&img, wide, None, Format::Jpeg, 90).unwrap()).unwrap();
        }
    }
}
