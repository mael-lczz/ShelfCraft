//! Conteneur ISOBMFF : CR3 de Canon et HEIC.

use crate::read::{Part, ReadAt};
use crate::patch::Splice;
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
    let described = main_xmp(r, &meta);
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
        } else if kind == b"mime" && mime.starts_with("application/rdf+xml") && described == Some(id) {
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

// --- Écrire un XMP dans un HEIC --------------------------------------------------------------------

/// Un élément de `iloc`, avec la place de chaque nombre.
struct Spot {
    id: u32,
    method: u64,
    base: (usize, u64),
    /// Place et valeur : position, longueur.
    extents: Vec<((usize, u64), (usize, u64))>,
}

struct Iloc {
    version: u8,
    /// Octets de chaque nombre : position, longueur, base, numéro.
    sizes: [usize; 4],
    /// Place du nombre d'éléments, et sa taille.
    count: (usize, usize),
    list: Vec<Spot>,
}

fn number(b: &[u8]) -> u64 {
    b.iter().fold(0, |v, c| v << 8 | *c as u64)
}
/// `None` si le nombre n'y tient pas.
fn digits(v: u64, size: usize) -> Option<Vec<u8>> {
    (size == 8 || size < 8 && v >> (size * 8) == 0).then(|| v.to_be_bytes()[8 - size..].to_vec())
}

fn iloc(d: &[u8], a: &Atom) -> Option<Iloc> {
    let mut at = a.at as usize;
    let end = (a.at + a.len) as usize;
    let mut take = |n: usize| -> Option<(usize, u64)> {
        let v = (at, number(d.get(at..at + n).filter(|_| at + n <= end)?));
        at += n;
        Some(v)
    };
    let version = (take(4)?.1 >> 24) as u8;
    let s = take(2)?.1;
    let sizes = [12, 8, 4, 0].map(|k| (s >> k & 15) as usize);
    let wide = if version < 2 { 2 } else { 4 };
    let count = take(wide)?;
    let mut list = Vec::new();
    for _ in 0..count.1 {
        let id = take(wide)?.1 as u32;
        let method = if version > 0 { take(2)?.1 & 15 } else { 0 };
        take(2)?;
        let base = take(sizes[2])?;
        let mut extents = Vec::new();
        for _ in 0..take(2)?.1 {
            if version > 0 {
                take(sizes[3])?;
            }
            extents.push((take(sizes[0])?, take(sizes[1])?));
        }
        list.push(Spot { id, method, base, extents });
    }
    (version <= 2 && at == end).then_some(Iloc { version, sizes, count: (count.0, wide), list })
}

/// Élément XMP qui décrit l'image principale. Un HEIC d'iPhone en a d'autres, pour la carte HDR ou la
/// profondeur : les lire ou les écrire à sa place serait faux.
fn main_xmp(r: &dyn ReadAt, meta: &[Atom]) -> Option<u32> {
    let list: Vec<u32> = items(r, find(meta, b"iinf")?).into_iter().filter(|i| &i.1 == b"mime" && i.2.starts_with("application/rdf+xml")).map(|i| i.0).collect();
    let main = primary(r, meta)?;
    let mut linked = Vec::new();
    if let Some(a) = find(meta, b"iref") {
        let n = if r.bytes(a.at, 1).ok()?[0] == 0 { 2 } else { 4 };
        for l in inside(r, a, 4).iter().filter(|l| &l.kind == b"cdsc") {
            let b = r.bytes(l.at, l.len as usize).ok()?;
            let from = number(b.get(..n)?) as u32;
            let to = b.get(n + 2..)?.chunks_exact(n).map(|c| number(c) as u32);
            linked.extend(to.map(|t| (from, t)));
        }
    }
    let of = |id: u32| linked.iter().filter(move |l| l.0 == id).map(|l| l.1);
    list.iter().copied().find(|id| of(*id).any(|t| t == main)).or_else(|| list.iter().copied().find(|id| of(*id).next().is_none()))
}

fn primary(r: &dyn ReadAt, meta: &[Atom]) -> Option<u32> {
    let a = find(meta, b"pitm")?;
    let n = if r.bytes(a.at, 1).ok()?[0] == 0 { 2 } else { 4 };
    r.bytes(a.at + 4, n).ok().map(|b| number(&b) as u32)
}

/// XMP d'un HEIC : son élément, et ses octets.
pub fn heic_xmp(r: &dyn ReadAt) -> Option<(u32, Vec<u8>)> {
    let meta = inside(r, find(&atoms(r, 0, r.size()), b"meta")?, 4);
    let id = main_xmp(r, &meta)?;
    let (_, at, len) = places(r, find(&meta, b"iloc")?)?.into_iter().find(|p| p.0 == id)?;
    Some((id, r.bytes(at, len as usize).ok()?))
}

/// Pose `new` comme XMP du fichier. Les données vont à la fin ; les images ne changent pas, et leurs
/// positions suivent. `None` : forme inattendue.
pub fn put_xmp(d: &[u8], new: &[u8]) -> Option<Vec<Splice>> {
    let top = atoms(&d, 0, d.len() as u64);
    // Des blocs qui remplissent tout le fichier, sans séquence d'images, et une longueur écrite pour
    // chacun : c'est ce que font les appareils photo.
    let last = top.last()?;
    let sized = |a: &Atom| -> bool { (a.at as usize).checked_sub(8).and_then(|k| d.get(k..k + 4)).is_some_and(|b| number(b) == a.len + 8) };
    if last.at + last.len != d.len() as u64 || find(&top, b"moov").is_some() || d.get(last.at as usize - 8..last.at as usize - 4) == Some(&[0; 4]) {
        return None;
    }
    let meta = find(&top, b"meta").filter(|m| sized(m))?;
    let kids = inside(&d, meta, 4);
    let (info, loc) = (find(&kids, b"iinf").filter(|a| sized(a))?, find(&kids, b"iloc").filter(|a| sized(a))?);
    let table = iloc(d, loc)?;
    let mut tail = (new.len() as u32 + 8).to_be_bytes().to_vec();
    tail.extend(b"mdat");
    tail.extend(new);
    let eof = d.len() as u64;
    let mut out = Vec::new();

    if let Some((id, old)) = heic_xmp(&d) {
        let s = table.list.iter().find(|s| s.id == id && s.method == 0 && s.extents.len() == 1)?;
        let (off, len) = s.extents[0];
        out.push(Splice { at: len.0 as u64, cut: table.sizes[1] as u64, put: digits(new.len() as u64, table.sizes[1])? });
        if new.len() <= old.len() {
            // Il tient dans l'ancienne place ; le reste devient des espaces, hors de l'élément.
            let mut put = new.to_vec();
            put.resize(old.len(), b' ');
            out.push(Splice { at: s.base.1 + off.1, cut: old.len() as u64, put });
        } else {
            out.push(Splice { at: off.0 as u64, cut: table.sizes[0] as u64, put: digits((eof + 8).checked_sub(s.base.1)?, table.sizes[0])? });
            out.push(Splice { at: eof, cut: 0, put: tail });
        }
        return Some(out);
    }

    // Un nouvel élément : sa fiche, sa place, et son lien avec l'image principale.
    let id = items(&d, info).iter().map(|i| i.0).chain(table.list.iter().map(|s| s.id)).max()? + 1;
    let short = u16::try_from(id).ok()?;
    let main = primary(&d, &kids)? as u64;
    let boxed = |kind: &[u8; 4], body: &[u8]| -> Vec<u8> {
        let mut v = (body.len() as u32 + 8).to_be_bytes().to_vec();
        v.extend(kind);
        v.extend(body);
        v
    };
    let mut body = vec![2, 0, 0, 1];
    body.extend(short.to_be_bytes());
    body.extend(b"\0\0mime\0application/rdf+xml\0");
    let card = boxed(b"infe", &body);

    let many = if d.get(info.at as usize)? == &0 { 2 } else { 4 };
    let at = info.at as usize + 4;
    out.push(Splice { at: at as u64, cut: many as u64, put: digits(number(d.get(at..at + many)?) + 1, many)? });
    out.push(Splice { at: table.count.0 as u64, cut: table.count.1 as u64, put: digits(table.list.len() as u64 + 1, table.count.1)? });

    let link = |wide: bool| {
        let mut b = Vec::new();
        for (v, small) in [(id as u64, false), (1, true), (main, false)] {
            b.extend(&v.to_be_bytes()[if wide && !small { 4 } else { 6 }..]);
        }
        boxed(b"cdsc", &b)
    };
    let (refs, refs_at, refs_grow) = match find(&kids, b"iref") {
        Some(a) if sized(a) => {
            let b = link(d.get(a.at as usize)? != &0);
            let n = b.len();
            (b, a.at + a.len, Some((a, n)))
        }
        Some(_) => return None,
        None => {
            let mut b = vec![0; 4];
            b.extend(link(false));
            (boxed(b"iref", &b), meta.at + meta.len, None)
        }
    };
    // Une place de plus dans `iloc`, au même format que les autres.
    let row = |offset: u64| -> Option<Vec<u8>> {
        let mut r = digits(id as u64, if table.version < 2 { 2 } else { 4 })?;
        if table.version > 0 {
            r.extend([0, 0]);
        }
        r.extend([0, 0]);
        r.extend(vec![0; table.sizes[2]]);
        r.extend([0, 1]);
        if table.version > 0 {
            r.extend(vec![0; table.sizes[3]]);
        }
        r.extend(digits(offset, table.sizes[0]).filter(|o| !o.is_empty())?);
        r.extend(digits(new.len() as u64, table.sizes[1]).filter(|o| !o.is_empty())?);
        Some(r)
    };
    let entry = row(0)?.len();
    let delta = (card.len() + entry + refs.len()) as u64;
    let after = meta.at + meta.len;
    for s in table.list.iter().filter(|s| s.method == 0) {
        let starts: Vec<bool> = s.extents.iter().map(|e| s.base.1 + e.0.1 >= after).collect();
        if starts.iter().all(|m| !m) {
            continue;
        }
        if s.base.1 > 0 {
            if !starts.iter().all(|m| *m) {
                return None;
            }
            out.push(Splice { at: s.base.0 as u64, cut: table.sizes[2] as u64, put: digits(s.base.1 + delta, table.sizes[2])? });
        } else {
            for (e, _) in s.extents.iter().zip(&starts).filter(|x| *x.1) {
                out.push(Splice { at: e.0.0 as u64, cut: table.sizes[0] as u64, put: digits(e.0.1 + delta, table.sizes[0]).filter(|o| !o.is_empty())? });
            }
        }
    }
    for (a, n) in [(info, card.len()), (loc, entry), (meta, delta as usize)].into_iter().chain(refs_grow) {
        out.push(Splice { at: a.at - 8, cut: 4, put: digits(a.len + 8 + n as u64, 4)? });
    }
    out.push(Splice { at: info.at + info.len, cut: 0, put: card });
    out.push(Splice { at: loc.at + loc.len, cut: 0, put: row(eof + delta + 8)? });
    out.push(Splice { at: refs_at, cut: 0, put: refs });
    out.push(Splice { at: eof, cut: 0, put: tail });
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
