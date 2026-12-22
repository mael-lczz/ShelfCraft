//! Informations de prise de vue à recopier dans une image finie : un nouveau bloc EXIF, avec les
//! champs utiles et rien d'autre. Ni vignette, ni notes du fabricant, ni réglages de développement.

use crate::isobmff;
use crate::probe::Preview;
use crate::read::{FileAt, Part, ReadAt};
use crate::tiff::{Ifd, Tiff};
use crate::jpeg;
use shelfcraft_core::Kind;
use std::path::Path;

/// Un champ, tel qu'il est dans le fichier d'origine.
#[derive(Clone, Debug, PartialEq)]
struct Raw {
    tag: u16,
    kind: u16,
    count: u32,
    bytes: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Meta {
    /// Petit-boutiste, comme le fichier d'origine.
    le: bool,
    main: Vec<Raw>,
    exif: Vec<Raw>,
    gps: Vec<Raw>,
}

/// Description, marque, modèle, logiciel, date, auteur, droits.
const MAIN: [u16; 7] = [0x010e, 0x010f, 0x0110, 0x0131, 0x0132, 0x013b, 0x8298];
/// Notes du fabricant, commentaire, interopérabilité ; dimensions et couleurs, écrites à neuf.
const SKIP: [u16; 6] = [0x927c, 0x9286, 0xa005, 0xa001, 0xa002, 0xa003];
/// Une information de prise de vue est courte.
const MAX: usize = 2048;

fn take(t: &Tiff, d: &Ifd, ok: impl Fn(u16) -> bool) -> Vec<Raw> {
    let mut v: Vec<Raw> = d.entries.iter().filter(|e| ok(e.tag) && Tiff::unit(e.kind) > 0).filter_map(|e| Some(Raw { tag: e.tag, kind: e.kind, count: e.count, bytes: t.bytes(e).filter(|b| !b.is_empty() && b.len() <= MAX)? })).collect();
    v.sort_by_key(|r| r.tag);
    v.dedup_by_key(|r| r.tag);
    v
}

fn photo_tag(tag: u16) -> bool {
    (0x829a..=0xa500).contains(&tag) && !SKIP.contains(&tag)
}

impl Meta {
    fn tiff(r: &dyn ReadAt) -> Option<Meta> {
        let t = Tiff::open(r)?;
        let main = t.ifd(t.first)?;
        let sub = |tag: u16| t.uint(&main, tag).and_then(|at| t.ifd(at as u64));
        Some(Meta { le: t.le, main: take(&t, &main, |g| MAIN.contains(&g)), exif: sub(0x8769).map(|d| take(&t, &d, photo_tag)).unwrap_or_default(), gps: sub(0x8825).map(|d| take(&t, &d, |g| g < 0x20)).unwrap_or_default() })
    }

    /// Ce que dit la photo ; vide si elle ne dit rien.
    pub fn read(path: &Path, kind: Kind, previews: &[Preview]) -> Meta {
        Self::find(path, kind, previews).unwrap_or_default()
    }

    fn find(path: &Path, kind: Kind, previews: &[Preview]) -> Option<Meta> {
        let r = FileAt::open(path).ok()?;
        let head = r.bytes(0, 12).ok()?;
        let block = |b: Option<Vec<u8>>| b.and_then(|b| Meta::tiff(&b.as_slice()));
        let own = if head.starts_with(&[0xff, 0xd8]) {
            block(jpeg::info(&r, true)?.exif)
        } else if head.starts_with(b"\x89PNG") {
            block(crate::probe::png_exif(&r))
        } else if &head[4..8] == b"ftyp" {
            if kind == Kind::Cr3 || &head[8..11] == b"crx" { Self::cr3(&r) } else { block(isobmff::heic_exif(&r)) }
        } else {
            Meta::tiff(&r)
        };
        // Chez certains RAW, l'essentiel n'est que dans le JPEG intégré.
        let own = own.unwrap_or_default();
        if own.has(0x829a) || own.has(0x829d) {
            return Some(own);
        }
        let inner = previews.iter().rev().filter_map(|p| block(jpeg::info(&Part { inner: &r, at: p.at, len: p.len.min(r.size().saturating_sub(p.at)) }, true)?.exif)).find(|m| m.has(0x829a) || m.has(0x829d));
        Some(inner.unwrap_or(own))
    }

    /// Un CR3 range chaque répertoire dans un bloc à part.
    fn cr3(r: &dyn ReadAt) -> Option<Meta> {
        let mut out = Meta::default();
        for (k, at, len) in isobmff::cr3_blocks(r) {
            let part = Part { inner: r, at, len };
            let Some(t) = Tiff::open(&part) else { continue };
            let Some(d) = t.ifd(t.first) else { continue };
            out.le = t.le;
            match k {
                1 => out.main = take(&t, &d, |g| MAIN.contains(&g)),
                2 => out.exif = take(&t, &d, photo_tag),
                _ => out.gps = take(&t, &d, |g| g < 0x20),
            }
        }
        Some(out)
    }

    fn has(&self, tag: u16) -> bool {
        self.exif.iter().any(|r| r.tag == tag)
    }
    fn text(&self, tag: u16) -> Option<String> {
        let b = &self.main.iter().find(|r| r.tag == tag && r.kind == 2)?.bytes;
        let end = b.iter().position(|c| *c == 0).unwrap_or(b.len());
        let s = String::from_utf8_lossy(&b[..end]).trim().to_string();
        (!s.is_empty()).then_some(s)
    }
    /// Marque de l'appareil.
    pub fn make(&self) -> Option<String> {
        self.text(0x010f)
    }
    pub fn artist(&self) -> Option<String> {
        self.text(0x013b)
    }
    pub fn is_empty(&self) -> bool {
        self.main.is_empty() && self.exif.is_empty() && self.gps.is_empty()
    }

    /// Bloc EXIF pour une image à l'endroit, de `w` × `h` pixels.
    pub fn block(&self, w: u32, h: u32, wide: bool, gps: bool) -> Vec<u8> {
        let le = self.le;
        let u16b = |v: u16| if le { v.to_le_bytes() } else { v.to_be_bytes() };
        let u32b = |v: u32| if le { v.to_le_bytes() } else { v.to_be_bytes() };
        let short = |tag, v: u16| Raw { tag, kind: 3, count: 1, bytes: u16b(v).to_vec() };
        let long = |tag, v: u32| Raw { tag, kind: 4, count: 1, bytes: u32b(v).to_vec() };
        let mut main = self.main.clone();
        main.extend([short(0x0112, 1), long(0x8769, 0)]);
        let gps = if gps { self.gps.clone() } else { Vec::new() };
        if !gps.is_empty() {
            main.push(long(0x8825, 0));
        }
        main.sort_by_key(|r| r.tag);
        let mut exif = self.exif.clone();
        if !self.has(0x9000) {
            exif.push(Raw { tag: 0x9000, kind: 7, count: 4, bytes: b"0232".to_vec() });
        }
        // Hors sRGB, l'EXIF dit « non calibré » : c'est le profil joint qui compte.
        exif.extend([short(0xa001, if wide { 0xffff } else { 1 }), long(0xa002, w), long(0xa003, h)]);
        exif.sort_by_key(|r| r.tag);
        let size = |d: &[Raw]| 6 + d.len() * 12 + d.iter().filter(|r| r.bytes.len() > 4).map(|r| r.bytes.len().next_multiple_of(2)).sum::<usize>();
        let at_exif = 8 + size(&main);
        let at_gps = at_exif + size(&exif);
        for r in &mut main {
            match r.tag {
                0x8769 => r.bytes = u32b(at_exif as u32).to_vec(),
                0x8825 => r.bytes = u32b(at_gps as u32).to_vec(),
                _ => {}
            }
        }
        let mut out = if le { b"II*\0".to_vec() } else { b"MM\0*".to_vec() };
        out.extend(u32b(8));
        for d in [&main, &exif, &gps].into_iter().filter(|d| !d.is_empty()) {
            let mut far = out.len() + 6 + d.len() * 12;
            let mut tail = Vec::new();
            out.extend(u16b(d.len() as u16));
            for r in d {
                out.extend(u16b(r.tag));
                out.extend(u16b(r.kind));
                out.extend(u32b(r.count));
                if r.bytes.len() <= 4 {
                    out.extend(r.bytes.iter().copied().chain([0; 4]).take(4));
                } else {
                    out.extend(u32b(far as u32));
                    tail.extend(&r.bytes);
                    tail.resize(tail.len().next_multiple_of(2), 0);
                    far = far - far % 2 + r.bytes.len().next_multiple_of(2);
                }
            }
            out.extend(u32b(0));
            out.extend(tail);
        }
        out
    }
}
