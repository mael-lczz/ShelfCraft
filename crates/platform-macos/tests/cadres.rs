//! Les cadres écrits, relus par macOS : WebP et AVIF s'ouvrent, à la bonne taille et aux bonnes
//! couleurs. Avec les vraies photos de `photos-test` si elles sont là.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![cfg(target_os = "macos")]

use shelfcraft_core::frame::*;
use shelfcraft_core::*;
use shelfcraft_frames::*;
use shelfcraft_media as media;
use shelfcraft_platform_macos::Mac;
use std::path::Path;

/// `decode_heic` passe par ImageIO, qui lit tous les formats du système, et rend du Display P3.
#[test]
fn relus_par_macos() {
    let dir = std::env::temp_dir().join(format!("shelfcraft-formats-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let colors = [[250, 20, 20], [20, 230, 40], [30, 40, 240], [128, 128, 128]];
    let p = Pixels { w: 400, h: 200, rgba: (0..80_000usize).flat_map(|k| { let c = colors[k % 400 / 100]; [c[0], c[1], c[2], 255] }).collect() };
    for wide in [true, false] {
        let mut want = p.rgba.clone();
        media::color::convert(&mut want, if wide { media::color::Source::P3 } else { media::color::Source::Srgb }, true);
        for f in Format::ALL {
            let path = dir.join(format!("x.{}", f.ext()));
            std::fs::write(&path, encode(&p, wide, None, f, 95).unwrap()).unwrap();
            let back = Mac.decode_heic(&path, 400).unwrap_or_else(|e| panic!("{f:?} : {e}"));
            assert_eq!((back.w, back.h), (400, 200), "{f:?}");
            for k in 0..4 {
                let at = (100 * 400 + k * 100 + 50) * 4;
                let (a, b) = (&back.rgba[at..at + 3], &want[at..at + 3]);
                assert!(a.iter().zip(b).all(|(a, b)| a.abs_diff(*b) <= 6), "{f:?}, P3 {wide} : lu {a:?}, attendu {b:?}");
            }
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn vraies_photos() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../photos-test");
    let list = [("HEIC/20260912_155013_Nancray_iPhoneTournage_IMG_3038.HEIC", Kind::Heic), ("RW2/P1010219.RW2", Kind::Rw2), ("CR2/IMG_1304.CR2", Kind::Cr2), ("DNG/20260911_154323_Citadelle_Drone_DJI_20260911154323_0838_D.DNG", Kind::Dng)];
    let fonts = Fonts::load(Path::new("/nulle/part"));
    for (name, kind) in list {
        let path = root.join(name);
        if !path.exists() {
            continue;
        }
        let before = std::fs::read(&path).unwrap();
        let probe = media::probe(&path, kind).unwrap();
        let meta = media::Meta::read(&path, kind, &probe.previews);
        assert!(meta.make().is_some(), "{name}");
        let (x, wide) = media::load_as(&path, kind, &probe, u32::MAX, &Mac, None).unwrap();
        let x = media::upright(x, probe.shot.orientation);
        let f = model(Model::Polaroid);
        let facts = Facts { shot: probe.shot.clone(), ..Default::default() };
        let plan = f.plan(x.w, x.h, Some(1200));
        let img = render(&Input { frame: &f, facts: &facts, photo: &x, wide, tone: Rgb([0; 3]), logo: None, fonts: &fonts }, &plan).unwrap();
        let out = std::env::temp_dir().join(format!("shelfcraft-vrai-{}.jpg", std::process::id()));
        std::fs::write(&out, encode(&img, wide, Some(meta.block(img.w, img.h, wide, false)), Format::Jpeg, 90).unwrap()).unwrap();
        let s = media::probe(&out, Kind::Jpeg).unwrap().shot;
        assert_eq!((&s.camera, s.iso, s.aperture, s.shutter, s.taken, s.gps), (&probe.shot.camera, probe.shot.iso, probe.shot.aperture, probe.shot.shutter, probe.shot.taken, None), "{name}");
        std::fs::remove_file(out).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), before, "{name} intacte");
    }
}
