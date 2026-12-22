//! Conteneur ISOBMFF : CR3 de Canon et HEIC.

use crate::read::{Part, ReadAt};
use crate::{exif, probe::Preview, tiff::Tiff};
use shelfcraft_core::Shot;

const CANON: [u8; 16] = [0x85, 0xc0, 0xb6, 0x87, 0x82, 0x0f, 0x11, 0xe0, 0x81, 0x11, 0xf4, 0xce, 0x46, 0x2b, 0x6a, 0x48];
const PREVIEW: [u8; 16] = [0xea, 0xf4, 0x2b, 0x5e, 0x1c, 0x98, 0x4b, 0x88, 0xb9, 0xfb, 0xb7, 0xdc, 0x40, 0x6e, 0x4d, 0x16];
const XMP: [u8; 16] = [0xbe, 0x7a, 0xcf, 0xcb, 0x97, 0xa9, 0x42, 0xe8, 0x9c, 0x71, 0x99, 0x94, 0x91, 0xe3, 0xaf, 0xac];

struct Atom {
    kind: [u8; 4],
    /// Contenu, après l'en-tête (et l'identifiant d'un `uuid`).
    at: u64,
    len: u64,
    uuid: Option<[u8; 16]>,
}

fn atoms(r: &dyn ReadAt, mut at: u64, end: u64) -> Vec<Atom> {
    let mut out = Vec::new();
    while at + 8 <= end && out.len() < 4096 {
        let Ok(h) = r.bytes(at, 8) else { break };
        let (mut head, mut len) = (8, u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as u64);
        let kind = [h[4], h[5], h[6], h[7]];
        if len == 1 {
            let Ok(b) = r.bytes(at + 8, 8) else { break };
            len = b.iter().fold(0, |v, c| v << 8 | *c as u64);
            head = 16;
        } else if len == 0 {
            len = end - at;
        }
        if len < head || at.checked_add(len).is_none_or(|e| e > end) {
            break;
        }
        let mut uuid = None;
        if &kind == b"uuid" && len >= head + 16 {
            uuid = r.bytes(at + head, 16).ok().and_then(|b| b.try_into().ok());
            head += 16;
        }
        out.push(Atom { kind, at: at + head, len: len - head, uuid });
        at += len;
    }
    out
}

fn find<'a>(list: &'a [Atom], kind: &[u8; 4]) -> Option<&'a Atom> {
    list.iter().find(|a| &a.kind == kind)
}

fn inside(r: &dyn ReadAt, a: &Atom, skip: u64) -> Vec<Atom> {
    atoms(r, a.at + skip.min(a.len), a.at + a.len)
}

/// JPEG qui commence dans les premiers octets d'un bloc (`THMB`, `PRVW`).
fn jpeg_in(r: &dyn ReadAt, a: &Atom) -> Option<Preview> {
    let head = r.bytes(a.at, a.len.min(64) as usize).ok()?;
    let skip = head.windows(3).position(|w| w == [0xff, 0xd8, 0xff])? as u64;
    Preview::at(r, a.at + skip, a.len - skip)
}

#[derive(Default)]
pub struct Found {
    pub previews: Vec<Preview>,
    pub xmp: Option<Vec<u8>>,
}

pub fn cr3(r: &dyn ReadAt, s: &mut Shot) -> Option<Found> {
    let top = atoms(r, 0, r.size());
    let moov = inside(r, find(&top, b"moov")?, 0);
    let mut out = Found::default();
    if let Some(c) = moov.iter().find(|a| a.uuid == Some(CANON)) {
        for a in inside(r, c, 0) {
            let part = Part { inner: r, at: a.at, len: a.len };
            match &a.kind {
                b"CMT1" | b"CMT2" | b"CMT4" => {
                    let Some(t) = Tiff::open(&part) else { continue };
                    let Some(d) = t.ifd(t.first) else { continue };
                    match a.kind[3] {
                        b'1' => {
                            exif::read(&t, &d, s);
                            if let (Some(w), Some(h)) = (t.uint(&d, 0x100), t.uint(&d, 0x101)) {
                                exif::grow(s, w, h);
                            }
                        }
                        b'2' => exif::exif_ifd(&t, &d, s),
                        _ => exif::gps_ifd(&t, &d, s),
                    }
                }
                b"THMB" => out.previews.extend(jpeg_in(r, &a)),
                _ => {}
            }
        }
    }
    for a in &top {
        match a.uuid {
            Some(PREVIEW) => {
                // Huit octets précèdent le bloc `PRVW`.
                for p in inside(r, a, 8) {
                    out.previews.extend(jpeg_in(r, &p));
                }
            }
            Some(XMP) if a.len < 4 << 20 => out.xmp = r.bytes(a.at, a.len as usize).ok(),
            _ => {}
        }
    }
    // Le JPEG pleine définition est l'image d'une des pistes.
    for trak in moov.iter().filter(|a| &a.kind == b"trak") {
        out.previews.extend(track_jpeg(r, trak));
    }
    Some(out)
}

fn track_jpeg(r: &dyn ReadAt, trak: &Atom) -> Option<Preview> {
    let mut list = inside(r, trak, 0);
    for k in [b"mdia", b"minf", b"stbl"] {
        list = inside(r, find(&list, k)?, 0);
    }
    let be = |b: &[u8]| b.iter().fold(0u64, |v, c| v << 8 | *c as u64);
    let z = r.bytes(find(&list, b"stsz")?.at, 16).ok()?;
    // Taille commune à toutes les images, sinon la première de la table.
    let len = if be(&z[4..8]) != 0 { be(&z[4..8]) } else { be(&z[12..16]) };
    let at = match (find(&list, b"co64"), find(&list, b"stco")) {
        (Some(c), _) => be(&r.bytes(c.at + 8, 8).ok()?),
        (_, Some(c)) => be(&r.bytes(c.at + 8, 4).ok()?),
        _ => return None,
    };
    Preview::at(r, at, len)
}

/// EXIF, XMP et dimensions d'un HEIC ; l'image elle-même est décodée par le système.
pub fn heic(r: &dyn ReadAt, s: &mut Shot) -> Option<Found> {
    let top = atoms(r, 0, r.size());
    find(&top, b"ftyp")?;
    let meta = inside(r, find(&top, b"meta")?, 4);
    for p in find(&meta, b"iprp").and_then(|p| find(&inside(r, p, 0), b"ipco").map(|c| inside(r, c, 0))).unwrap_or_default() {
        if &p.kind == b"ispe"
            && let Ok(b) = r.bytes(p.at + 4, 8)
        {
            exif::grow(s, u32::from_be_bytes([b[0], b[1], b[2], b[3]]), u32::from_be_bytes([b[4], b[5], b[6], b[7]]));
        }
    }
    let mut out = Found::default();
    let items = items(r, find(&meta, b"iinf")?);
    let places = places(r, find(&meta, b"iloc")?).unwrap_or_default();
    for (id, at, len) in places {
        let Some((_, kind, mime)) = items.iter().find(|i| i.0 == id) else { continue };
        if len > 16 << 20 {
            continue;
        }
        if kind == b"Exif" {
            let Ok(b) = r.bytes(at, len as usize) else { continue };
            let skip = b.get(..4).map_or(0, |h| u32::from_be_bytes([h[0], h[1], h[2], h[3]])) as usize + 4;
            if let Some(b) = b.get(skip..) {
                exif::block(b, s);
            }
        } else if kind == b"mime" && mime.starts_with("application/rdf+xml") {
            out.xmp = r.bytes(at, len as usize).ok();
        }
    }
    Some(out)
}

/// Bloc EXIF d'un HEIC.
pub fn heic_exif(r: &dyn ReadAt) -> Option<Vec<u8>> {
    let meta = inside(r, find(&atoms(r, 0, r.size()), b"meta")?, 4);
    let items = items(r, find(&meta, b"iinf")?);
    let (_, at, len) = places(r, find(&meta, b"iloc")?)?.into_iter().find(|p| p.2 < 16 << 20 && items.iter().any(|i| i.0 == p.0 && &i.1 == b"Exif"))?;
    let b = r.bytes(at, len as usize).ok()?;
    let skip = u32::from_be_bytes(b.get(..4)?.try_into().ok()?) as usize + 4;
    b.get(skip..).map(<[u8]>::to_vec)
}

/// Répertoires d'un CR3 : 1 principal, 2 prise de vue, 4 GPS ; position et longueur.
pub fn cr3_blocks(r: &dyn ReadAt) -> Vec<(u8, u64, u64)> {
    let top = atoms(r, 0, r.size());
    let Some(moov) = find(&top, b"moov").map(|m| inside(r, m, 0)) else { return Vec::new() };
    let Some(c) = moov.iter().find(|a| a.uuid == Some(CANON)) else { return Vec::new() };
    inside(r, c, 0).iter().filter(|a| a.kind.starts_with(b"CMT") && matches!(a.kind[3], b'1' | b'2' | b'4')).map(|a| (a.kind[3] - b'0', a.at, a.len)).collect()
}

/// Identifiant, type et type MIME de chaque élément.
fn items(r: &dyn ReadAt, iinf: &Atom) -> Vec<(u32, [u8; 4], String)> {
    let v = r.bytes(iinf.at, 1).map_or(0, |b| b[0]);
    let mut out = Vec::new();
    for a in inside(r, iinf, if v == 0 { 6 } else { 8 }) {
        let Ok(b) = r.bytes(a.at, a.len.min(512) as usize) else { continue };
        let (id, rest) = match b.first() {
            Some(2) if b.len() >= 12 => (u16::from_be_bytes([b[4], b[5]]) as u32, &b[8..]),
            Some(3) if b.len() >= 14 => (u32::from_be_bytes([b[4], b[5], b[6], b[7]]), &b[10..]),
            _ => continue,
        };
        // Après le type : le nom, puis le type MIME, finis par zéro.
        let mime = rest[4..].split(|c| *c == 0).nth(1).map(|m| String::from_utf8_lossy(m).into_owned()).unwrap_or_default();
        out.push((id, [rest[0], rest[1], rest[2], rest[3]], mime));
    }
    out
}

/// Position et taille de chaque élément rangé d'un seul tenant dans le fichier.
fn places(r: &dyn ReadAt, iloc: &Atom) -> Option<Vec<(u32, u64, u64)>> {
    let b = r.bytes(iloc.at, iloc.len.min(4 << 20) as usize).ok()?;
    let mut at = 0usize;
    let mut take = |n: usize| -> Option<u64> {
        let v = b.get(at..at + n)?.iter().fold(0u64, |v, c| v << 8 | *c as u64);
        at += n;
        Some(v)
    };
    let version = take(4)? >> 24;
    let sizes = take(2)?;
    let (off, len, base, index) = ((sizes >> 12 & 15) as usize, (sizes >> 8 & 15) as usize, (sizes >> 4 & 15) as usize, (sizes & 15) as usize);
    let count = take(if version < 2 { 2 } else { 4 })?;
    let mut out = Vec::new();
    for _ in 0..count.min(100_000) {
        let id = take(if version < 2 { 2 } else { 4 })? as u32;
        let method = if version > 0 { take(2)? & 15 } else { 0 };
        take(2)?;
        let start = take(base)?;
        let extents = take(2)?;
        for k in 0..extents {
            if version > 0 {
                take(index)?;
            }
            let (o, l) = (take(off)?, take(len)?);
            if k == 0 && extents == 1 && method == 0 {
                out.push((id, start.checked_add(o)?, l));
            }
        }
    }
    Some(out)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn atom(kind: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
        let len: usize = 8 + parts.iter().map(|p| p.len()).sum::<usize>();
        let mut v = (len as u32).to_be_bytes().to_vec();
        v.extend(kind);
        parts.iter().for_each(|p| v.extend(*p));
        v
    }

    /// CR3 minimal, selon la structure documentée : aucun vrai CR3 n'était disponible.
    #[test]
    fn cr3_fabrique() {
        let jpg = |w: u16, h: u16| {
            let mut v = vec![0xff, 0xd8, 0xff, 0xc0, 0, 11, 8];
            v.extend(h.to_be_bytes());
            v.extend(w.to_be_bytes());
            v.extend([1, 1, 0x11, 0, 0xff, 0xd9]);
            v
        };
        let mut cmt1 = b"II*\0\x08\0\0\0\x01\0".to_vec();
        cmt1.extend([0x12, 1, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0]);
        let full = jpg(6000, 4000);
        let canon = atom(b"uuid", &[&CANON, &atom(b"CMT1", &[&cmt1]), &atom(b"THMB", &[&[0; 16], &jpg(160, 120)])]);
        let prvw = atom(b"uuid", &[&PREVIEW, &[0; 8], &atom(b"PRVW", &[&[0; 16], &jpg(1620, 1080)])]);
        let build = |at: u64| {
            let z = [&[0u8; 12][..], &(full.len() as u32).to_be_bytes()].concat();
            let c = [&[0, 0, 0, 0, 0, 0, 0, 1][..], &at.to_be_bytes()].concat();
            let stbl = atom(b"stbl", &[&atom(b"stsz", &[&z]), &atom(b"co64", &[&c])]);
            let trak = atom(b"trak", &[&atom(b"mdia", &[&atom(b"minf", &[&stbl])])]);
            [atom(b"ftyp", &[b"crx "]), atom(b"moov", &[&canon, &trak]), prvw.clone()].concat()
        };
        let head = build(0).len() as u64 + 8;
        let file = [build(head), atom(b"mdat", &[&full])].concat();
        let mut s = Shot::default();
        let f = cr3(&file.as_slice(), &mut s).unwrap();
        let mut dims: Vec<_> = f.previews.iter().map(|p| (p.w, p.h)).collect();
        dims.sort();
        assert_eq!(dims, [(160, 120), (1620, 1080), (6000, 4000)]);
        assert_eq!(s.orientation.get(), 6);
    }
}
