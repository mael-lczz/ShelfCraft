//! Prise de vue : les champs EXIF affichés et filtrés.

use crate::tiff::{Ifd, Tiff};
use shelfcraft_core::{Orientation, Shot, date};

fn set<T>(dst: &mut Option<T>, v: Option<T>) {
    if dst.is_none() {
        *dst = v;
    }
}

/// Complète `s` avec un répertoire principal et ses répertoires EXIF et GPS.
pub fn read(t: &Tiff, main: &Ifd, s: &mut Shot) {
    set(&mut s.camera, t.text(main, 0x0110).map(Into::into));
    if let Some(o) = t.uint(main, 0x0112)
        && s.orientation == Orientation::default()
    {
        s.orientation = (o as u8).into();
    }
    set(&mut s.taken, t.text(main, 0x9003).and_then(|d| date::parse(&d)));
    if let Some(d) = t.uint(main, 0x8769).and_then(|at| t.ifd(at as u64)) {
        exif_ifd(t, &d, s);
    }
    if let Some(d) = t.uint(main, 0x8825).and_then(|at| t.ifd(at as u64)) {
        gps_ifd(t, &d, s);
    }
    set(&mut s.taken, t.text(main, 0x0132).and_then(|d| date::parse(&d)));
}

pub fn exif_ifd(t: &Tiff, d: &Ifd, s: &mut Shot) {
    set(&mut s.taken, t.text(d, 0x9003).or_else(|| t.text(d, 0x9004)).and_then(|d| date::parse(&d)));
    set(&mut s.lens, t.text(d, 0xa434).filter(|l| l.chars().any(char::is_alphanumeric)).map(Into::into));
    let f = |tag| t.float(d, tag).map(|v| v as f32).filter(|v| *v > 0.0);
    set(&mut s.focal, f(0x920a));
    set(&mut s.aperture, f(0x829d));
    set(&mut s.shutter, f(0x829a));
    set(&mut s.ev, t.float(d, 0x9204).map(|v| v as f32));
    set(&mut s.iso, t.uint(d, 0x8827).filter(|i| *i > 0 && *i < 65_535).or_else(|| t.uint(d, 0x8832)).or_else(|| t.uint(d, 0x8833)));
    if let (Some(w), Some(h)) = (t.uint(d, 0xa002), t.uint(d, 0xa003)) {
        grow(s, w, h);
    }
}

pub fn gps_ifd(t: &Tiff, d: &Ifd, s: &mut Shot) {
    let angle = |tag: u16, side: u16, neg: &str| -> Option<f64> {
        let v = t.floats(d.get(tag)?);
        let deg = v.first()? + v.get(1).unwrap_or(&0.0) / 60.0 + v.get(2).unwrap_or(&0.0) / 3600.0;
        Some(if t.text(d, side).is_some_and(|r| r.eq_ignore_ascii_case(neg)) { -deg } else { deg })
    };
    if let (Some(la), Some(lo)) = (angle(2, 1, "S"), angle(4, 3, "W"))
        && la.abs() <= 90.0
        && lo.abs() <= 180.0
        // Beaucoup d'appareils écrivent 0, 0 sans signal.
        && (la, lo) != (0.0, 0.0)
    {
        set(&mut s.gps, Some((la, lo)));
    }
}

/// Garde la plus grande définition annoncée.
pub fn grow(s: &mut Shot, w: u32, h: u32) {
    if w as u64 * h as u64 > s.width as u64 * s.height as u64 {
        (s.width, s.height) = (w, h);
    }
}

/// Bloc EXIF isolé (JPEG, HEIC, PNG).
pub fn block(b: &[u8], s: &mut Shot) -> Option<Option<Vec<u8>>> {
    let t = Tiff::open(&b)?;
    let d = t.ifd(t.first)?;
    read(&t, &d, s);
    Some(d.get(0x02bc).and_then(|e| t.bytes(e)))
}

/// Image en Adobe RGB annoncée par l'EXIF seul, sans profil ICC.
pub fn is_adobe_rgb(b: &[u8]) -> bool {
    (|| {
        let t = Tiff::open(&b)?;
        let e = t.ifd(t.uint(&t.ifd(t.first)?, 0x8769)? as u64)?;
        let i = t.ifd(t.uint(&e, 0xa005)? as u64)?;
        Some(t.text(&i, 1)? == "R03")
    })()
    .unwrap_or(false)
}
