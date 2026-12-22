//! Écrire dans une photo, au plus juste : l'orientation et le XMP, jamais l'image.
//!
//! Une modification est une liste de `Splice` : à tel endroit, tant d'octets remplacés par d'autres.
//! Tout le reste du fichier garde ses octets, et la liste inverse rend le fichier d'origine à
//! l'identique. Une forme de fichier inattendue est refusée, pas devinée.

use crate::jpeg::{EXIF, XMP};
use crate::tiff::Tiff;
use crate::xmp;
use shelfcraft_core::{Kind, Marks, Orientation, tr};

/// `cut` octets à la position `at`, remplacés par `put`. Positions dans le fichier d'avant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Splice {
    pub at: u64,
    pub cut: u64,
    pub put: Vec<u8>,
}

fn odd() -> String {
    tr("Ce fichier a une forme inhabituelle : il n'a pas été modifié.").into()
}

fn tidy(mut list: Vec<Splice>) -> Result<Vec<Splice>, String> {
    // À la même place, les ajouts passent avant ce qui remplace, dans l'ordre où ils sont donnés.
    list.sort_by_key(|s| (s.at, s.cut));
    let clear = list.windows(2).all(|w| w[0].at + w[0].cut <= w[1].at);
    if clear { Ok(list) } else { Err(odd()) }
}

/// Le fichier modifié ; `None` si la liste ne va pas avec lui.
pub fn apply(data: &[u8], list: &[Splice]) -> Option<Vec<u8>> {
    let extra: usize = list.iter().map(|s| s.put.len()).sum();
    let mut out = Vec::with_capacity(data.len() + extra);
    let mut at = 0usize;
    for s in list {
        let from = usize::try_from(s.at).ok()?;
        out.extend(data.get(at..from)?);
        out.extend(&s.put);
        at = from.checked_add(usize::try_from(s.cut).ok()?)?;
    }
    out.extend(data.get(at..)?);
    Some(out)
}

/// La liste qui rend `data` à partir du fichier modifié.
pub fn inverse(data: &[u8], list: &[Splice]) -> Option<Vec<Splice>> {
    let mut shift = 0i64;
    list.iter()
        .map(|s| {
            let old = data.get(s.at as usize..(s.at + s.cut) as usize)?.to_vec();
            let back = Splice { at: (s.at as i64 + shift) as u64, cut: s.put.len() as u64, put: old };
            shift += s.put.len() as i64 - s.cut as i64;
            Some(back)
        })
        .collect()
}

// --- TIFF ----------------------------------------------------------------------------------------

/// Donne une valeur à une étiquette du premier répertoire. Tient dans la place existante, ou s'ajoute
/// à la fin : rien d'autre ne se déplace.
fn tiff_set(d: &[u8], tag: u16, kind: u16, value: &[u8]) -> Result<Vec<Splice>, String> {
    let t = Tiff::open(&d).ok_or_else(odd)?;
    // 42 : le TIFF ordinaire et le DNG. Les RAW des constructeurs ont d'autres nombres.
    let u16b = |v: u16| if t.le { v.to_le_bytes() } else { v.to_be_bytes() };
    let u32b = |v: u32| if t.le { v.to_le_bytes() } else { v.to_be_bytes() };
    if d.get(2..4) != Some(&u16b(42)[..]) {
        return Err(odd());
    }
    let dir = t.ifd(t.first).ok_or_else(odd)?;
    let count = (value.len() as u64 / Tiff::unit(kind).max(1)) as u32;
    let inline = value.len() <= 4;
    let four = |v: &[u8]| -> Vec<u8> { v.iter().copied().chain([0; 4]).take(4).collect() };
    // Deux octets d'alignement au plus, puis la suite.
    let pad = d.len() % 2;
    let end = d.len() + pad;
    let far = |n: usize| u32::try_from(end + n).map_err(|_| odd());
    if let Some(k) = dir.entries.iter().position(|e| e.tag == tag) {
        let e = &dir.entries[k];
        let at = t.first + 2 + k as u64 * 12;
        if inline {
            if e.kind != kind || e.count != count {
                return Err(odd());
            }
            return Ok(vec![Splice { at: at + 8, cut: value.len() as u64, put: value.to_vec() }]);
        }
        if let Some((from, len)) = t.place(e).filter(|p| p.1 >= value.len() as u64 && Tiff::unit(e.kind) == 1) {
            let put = stretch(value, len as usize);
            return Ok(vec![Splice { at: from, cut: len, put }]);
        }
        let mut entry = u16b(kind).to_vec();
        entry.extend(u32b(count));
        entry.extend(u32b(far(0)?));
        let mut tail = vec![0; pad];
        tail.extend(value);
        return tidy(vec![Splice { at: at + 2, cut: 10, put: entry }, Splice { at: d.len() as u64, cut: 0, put: tail }]);
    }
    // Un nouveau répertoire, recopié à la fin avec l'étiquette en plus ; l'ancien reste, inutilisé.
    let n = dir.entries.len();
    let raw = d.get(t.first as usize + 2..t.first as usize + 2 + n * 12).ok_or_else(odd)?;
    let mut rows: Vec<Vec<u8>> = raw.chunks(12).map(<[u8]>::to_vec).collect();
    let size = 2 + (n + 1) * 12 + 4;
    let mut row = u16b(tag).to_vec();
    row.extend(u16b(kind));
    row.extend(u32b(count));
    row.extend(if inline { four(value) } else { u32b(far(size)?).to_vec() });
    let place = dir.entries.iter().position(|e| e.tag > tag).unwrap_or(n);
    rows.insert(place, row);
    let mut tail = vec![0; pad];
    tail.extend(u16b(n as u16 + 1));
    rows.iter().for_each(|r| tail.extend(r));
    tail.extend(u32b(dir.next as u32));
    if !inline {
        tail.extend(value);
    }
    tidy(vec![Splice { at: 4, cut: 4, put: u32b(far(0)?).to_vec() }, Splice { at: d.len() as u64, cut: 0, put: tail }])
}

/// Un XMP plus court que sa place est complété par des espaces, avant sa marque de fin.
fn stretch(v: &[u8], len: usize) -> Vec<u8> {
    let at = v.windows(13).rposition(|w| w == b"<?xpacket end").unwrap_or(v.len());
    let mut out = v[..at].to_vec();
    out.resize(at + len - v.len(), b' ');
    out.extend(&v[at..]);
    out
}

// --- JPEG ----------------------------------------------------------------------------------------

struct Segment {
    marker: u8,
    /// Début du segment, et de son contenu.
    at: usize,
    body: usize,
    end: usize,
}

/// Segments jusqu'à l'image.
fn segments(d: &[u8]) -> Option<Vec<Segment>> {
    if !d.starts_with(&[0xff, 0xd8]) {
        return None;
    }
    let (mut out, mut at) = (Vec::new(), 2);
    loop {
        let start = at;
        while d.get(at) == Some(&0xff) && d.get(at + 1) == Some(&0xff) {
            at += 1;
        }
        let h = d.get(at..at + 4)?;
        if h[0] != 0xff {
            return None;
        }
        if h[1] == 0xda {
            return Some(out);
        }
        let len = u16::from_be_bytes([h[2], h[3]]) as usize;
        let end = at + 2 + len;
        if len < 2 || end > d.len() || matches!(h[1], 0x01 | 0xd0..=0xd9) {
            return None;
        }
        out.push(Segment { marker: h[1], at: start, body: at + 4, end });
        at = end;
    }
}

fn app1(head: &[u8], body: &[u8]) -> Result<Vec<u8>, String> {
    let len = u16::try_from(head.len() + body.len() + 2).map_err(|_| tr("Ces métadonnées sont trop longues pour un JPEG.").to_string())?;
    let mut v = vec![0xff, 0xe1];
    v.extend(len.to_be_bytes());
    v.extend(head);
    v.extend(body);
    Ok(v)
}

/// Remplace le contenu d'un segment APP1, ou en ajoute un en tête du fichier.
fn put_app1(d: &[u8], segs: &[Segment], head: &[u8], body: &[u8]) -> Result<Splice, String> {
    let new = app1(head, body)?;
    Ok(match segs.iter().find(|s| s.marker == 0xe1 && d[s.body..s.end].starts_with(head)) {
        Some(s) => Splice { at: s.at as u64, cut: (s.end - s.at) as u64, put: new },
        None => {
            // L'EXIF tout au début ; le XMP juste après.
            let skip = segs.iter().take_while(|s| s.marker == 0xe0 || head == XMP && s.marker == 0xe1).last().map_or(2, |s| s.end);
            Splice { at: skip as u64, cut: 0, put: new }
        }
    })
}

fn grow(s: &Splice) -> i64 {
    s.put.len() as i64 - s.cut as i64
}

/// Un JPEG d'iPhone contient d'autres images après la première, désignées par leur distance (MPF) :
/// ces distances suivent.
fn follow_mpf(d: &[u8], segs: &[Segment], list: &mut Vec<Splice>) -> Result<(), String> {
    let Some(s) = segs.iter().find(|s| s.marker == 0xe2 && d[s.body..s.end].starts_with(b"MPF\0")) else { return Ok(()) };
    let base = s.body + 4;
    let block = &d[base..s.end];
    let total: i64 = list.iter().map(grow).sum();
    // Ce qui bouge avant l'en-tête MPF déplace tout ensemble.
    let after: i64 = list.iter().filter(|x| x.at as usize >= base).map(grow).sum();
    if total == 0 {
        return Ok(());
    }
    let t = Tiff::open(&block).ok_or_else(odd)?;
    let (at, len) = t.ifd(t.first).and_then(|i| t.place(i.get(0xb002)?)).ok_or_else(odd)?;
    let rows = block.get(at as usize..(at + len) as usize).ok_or_else(odd)?;
    let read = |b: &[u8]| -> i64 { i64::from(if t.le { u32::from_le_bytes([b[0], b[1], b[2], b[3]]) } else { u32::from_be_bytes([b[0], b[1], b[2], b[3]]) }) };
    let write = |v: i64| u32::try_from(v).map(|v| if t.le { v.to_le_bytes() } else { v.to_be_bytes() }.to_vec()).map_err(|_| odd());
    for (k, r) in rows.as_chunks::<16>().0.iter().enumerate() {
        let pos = (base as u64) + at + k as u64 * 16;
        if k == 0 && read(&r[4..]) > 0 {
            list.push(Splice { at: pos + 4, cut: 4, put: write(read(&r[4..]) + total)? });
        } else if k > 0 && after != 0 && read(&r[8..]) > 0 {
            list.push(Splice { at: pos + 8, cut: 4, put: write(read(&r[8..]) + after)? });
        }
    }
    Ok(())
}

fn jpeg_xmp<'a>(d: &'a [u8], segs: &[Segment]) -> Option<&'a [u8]> {
    segs.iter().filter(|s| s.marker == 0xe1).find_map(|s| d[s.body..s.end].strip_prefix(XMP))
}

// --- Orientation ---------------------------------------------------------------------------------

/// L'orientation de ce format peut s'écrire dans le fichier.
pub fn can_orient(k: Kind) -> bool {
    matches!(k, Kind::Jpeg | Kind::Tiff | Kind::Dng)
}

/// Change l'orientation annoncée par le fichier. Liste vide : elle y est déjà.
pub fn orient(d: &[u8], kind: Kind, o: Orientation) -> Result<Vec<Splice>, String> {
    if !can_orient(kind) {
        return Err(odd());
    }
    let short = |d: &[u8]| -> Result<Vec<u8>, String> {
        let t = Tiff::open(&d).ok_or_else(odd)?;
        let v = o.get() as u16;
        Ok(if t.le { v.to_le_bytes() } else { v.to_be_bytes() }.to_vec())
    };
    let mut list = Vec::new();
    if d.starts_with(&[0xff, 0xd8]) {
        let segs = segments(d).ok_or_else(odd)?;
        match segs.iter().find(|s| s.marker == 0xe1 && d[s.body..s.end].starts_with(EXIF)) {
            Some(s) => {
                let at = s.body + EXIF.len();
                let block = &d[at..s.end];
                let inner = tiff_set(block, 0x0112, 3, &short(block)?)?;
                if inner.iter().all(|x| grow(x) == 0) {
                    list.extend(inner.into_iter().map(|x| Splice { at: x.at + at as u64, ..x }));
                } else {
                    let new = apply(block, &inner).ok_or_else(odd)?;
                    list.push(put_app1(d, &segs, EXIF, &new)?);
                }
            }
            None => {
                let mut b = b"MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0".to_vec();
                b.extend([o.get(), 0, 0, 0, 0, 0, 0]);
                list.push(put_app1(d, &segs, EXIF, &b)?);
            }
        }
        // Un XMP intégré peut le dire aussi : les deux doivent s'accorder.
        if let Some(new) = jpeg_xmp(d, &segs).map(|x| xmp::orient(x, o)).transpose()?.flatten() {
            list.push(put_app1(d, &segs, XMP, &new)?);
        }
        follow_mpf(d, &segs, &mut list)?;
    } else {
        list = tiff_set(d, 0x0112, 3, &short(d)?)?;
        if let Some(new) = tiff_xmp(d).map(|x| xmp::orient(&x, o)).transpose()?.flatten() {
            // Deux ajouts à la fin du même fichier : l'un après l'autre.
            let first = apply(d, &list).ok_or_else(odd)?;
            let next = tiff_set(&first, 0x02bc, 1, &new)?;
            list = chain(d, &first, &next)?;
        }
    }
    list.retain(|s| d.get(s.at as usize..(s.at + s.cut) as usize) != Some(&s.put[..]));
    tidy(list)
}

/// Deux modifications successives, en une seule à partir du premier fichier.
fn chain(d: &[u8], first: &[u8], next: &[Splice]) -> Result<Vec<Splice>, String> {
    let last = apply(first, next).ok_or_else(odd)?;
    if last.len() < d.len() {
        return Err(odd());
    }
    // Les ajouts sont à la fin : avant, seuls quelques octets changent sur place.
    let mut list: Vec<Splice> = Vec::new();
    for (k, _) in d.iter().zip(&last).enumerate().filter(|(_, (a, b))| a != b) {
        match list.last_mut() {
            Some(s) if (s.at + s.cut) as usize == k => {
                s.put.push(last[k]);
                s.cut += 1;
            }
            _ => list.push(Splice { at: k as u64, cut: 1, put: vec![last[k]] }),
        }
    }
    if last.len() > d.len() {
        list.push(Splice { at: d.len() as u64, cut: 0, put: last[d.len()..].to_vec() });
    }
    Ok(list)
}

fn tiff_xmp(d: &[u8]) -> Option<Vec<u8>> {
    let t = Tiff::open(&d)?;
    t.bytes(t.ifd(t.first)?.get(0x02bc)?)
}

// --- XMP intégré ---------------------------------------------------------------------------------

/// Notes, couleur et mots-clés peuvent s'écrire dans ce format.
pub fn can_embed(k: Kind) -> bool {
    matches!(k, Kind::Jpeg | Kind::Heic | Kind::Dng)
}

/// XMP rangé dans le fichier.
pub fn embedded(d: &[u8], kind: Kind) -> Option<Vec<u8>> {
    if d.starts_with(&[0xff, 0xd8]) {
        jpeg_xmp(d, &segments(d)?).map(<[u8]>::to_vec)
    } else if kind == Kind::Dng {
        tiff_xmp(d)
    } else {
        crate::isobmff::heic_xmp(&d).map(|x| x.1)
    }
}

/// Écrit ces marques dans le XMP du fichier, sans toucher au reste. L'orientation n'en fait pas
/// partie : `orient` s'en charge. Liste vide : elles y sont déjà.
pub fn embed(d: &[u8], kind: Kind, m: &Marks, french: bool) -> Result<Vec<Splice>, String> {
    if !can_embed(kind) {
        return Err(odd());
    }
    let old = embedded(d, kind);
    let was = old.as_deref().map(xmp::parse).transpose()?.unwrap_or_default();
    let m = Marks { orientation: was.orientation, ..m.clone() };
    if was == m {
        return Ok(Vec::new());
    }
    let new = xmp::update(old.as_deref(), &m, french, "")?;
    let mut list = Vec::new();
    if d.starts_with(&[0xff, 0xd8]) {
        let segs = segments(d).ok_or_else(odd)?;
        list.push(put_app1(d, &segs, XMP, &new)?);
        follow_mpf(d, &segs, &mut list)?;
    } else if kind == Kind::Dng {
        list = tiff_set(d, 0x02bc, 1, &new)?;
    } else {
        list = crate::isobmff::put_xmp(d, &new).ok_or_else(odd)?;
    }
    tidy(list)
}

#[cfg(test)]
mod tests {
    use super::*;
    use shelfcraft_core::{Flag, Label};

    fn marks() -> Marks {
        Marks { rating: 4, flag: Flag::Pick, label: Some(Label::Blue), keywords: vec!["é & <mer>".into(), "Lieu|Besançon".into()], ..Default::default() }
    }
    fn turn(d: &[u8], kind: Kind, o: u8) -> Vec<u8> {
        let list = orient(d, kind, o.into()).unwrap();
        let new = apply(d, &list).unwrap();
        assert_eq!(apply(&new, &inverse(d, &list).unwrap()).unwrap(), d, "retour à l'identique");
        assert!(orient(&new, kind, o.into()).unwrap().is_empty(), "déjà fait");
        new
    }
    fn tag(d: &[u8]) -> Option<u8> {
        let s = |b: &[u8]| {
            let t = Tiff::open(&b)?;
            t.uint(&t.ifd(t.first)?, 0x0112).map(|v| v as u8)
        };
        if d.starts_with(&[0xff, 0xd8]) { s(&crate::jpeg::info(&d, true)?.exif?) } else { s(d) }
    }
    fn jpeg(exif: Option<&[u8]>) -> Vec<u8> {
        use image::ImageEncoder;
        let i = image::RgbImage::from_fn(64, 48, |x, y| image::Rgb([x as u8 * 4, y as u8 * 5, 90]));
        let mut out = Vec::new();
        let mut e = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90);
        if let Some(x) = exif {
            e.set_exif_metadata(x.to_vec()).unwrap();
        }
        e.write_image(&i, 64, 48, image::ExtendedColorType::Rgb8).unwrap();
        out
    }
    /// Répertoire TIFF minimal ; `o` : son orientation, s'il en a une.
    fn block(le: bool, o: Option<u8>) -> Vec<u8> {
        let u16b = |v: u16| if le { v.to_le_bytes() } else { v.to_be_bytes() };
        let u32b = |v: u32| if le { v.to_le_bytes() } else { v.to_be_bytes() };
        let mut b = if le { b"II".to_vec() } else { b"MM".to_vec() };
        b.extend(u16b(42));
        b.extend(u32b(8));
        b.extend(u16b(1 + o.is_some() as u16));
        for (tag, v) in [(0x0100, Some(64u8)), (0x0112, o)].into_iter().filter_map(|(t, v)| Some((t, v?))) {
            b.extend(u16b(tag));
            b.extend(u16b(3));
            b.extend(u32b(1));
            b.extend(u16b(v as u16));
            b.extend([0, 0]);
        }
        b.extend(u32b(0));
        b
    }

    #[test]
    fn orientation_dans_tous_les_cas() {
        for le in [true, false] {
            // Deux octets changent, rien d'autre.
            let d = jpeg(Some(&block(le, Some(1))));
            let new = turn(&d, Kind::Jpeg, 6);
            assert_eq!((tag(&new), new.len()), (Some(6), d.len()));
            assert!(d.iter().zip(&new).filter(|(a, b)| a != b).count() == 1);
            let d = jpeg(Some(&block(le, None)));
            assert_eq!(tag(&turn(&d, Kind::Jpeg, 8)), Some(8));
            for o in [Some(1), None] {
                let d = block(le, o);
                assert_eq!(tag(&turn(&d, Kind::Tiff, 3)), Some(3));
            }
        }
        let d = jpeg(None);
        let new = turn(&d, Kind::Jpeg, 6);
        assert_eq!(tag(&new), Some(6));
        assert_eq!(crate::decode_jpeg(&d, false).unwrap(), crate::decode_jpeg(&new, false).unwrap());
        for k in [Kind::Rw2, Kind::Cr2, Kind::Cr3, Kind::Raw, Kind::Heic, Kind::Png] {
            assert!(orient(&d, k, 6.into()).is_err() && !can_orient(k), "{k:?}");
        }
        assert!(orient(b"\xff\xd8\xff\xe1\0", Kind::Jpeg, 6.into()).is_err());
        assert!(orient(b"IIU\0\x08\0\0\0\0\0", Kind::Dng, 6.into()).is_err(), "un RAW de constructeur renommé");
    }

    #[test]
    fn notes_dans_le_fichier() {
        for (d, kind) in [(jpeg(None), Kind::Jpeg), (jpeg(Some(&block(true, Some(6)))), Kind::Jpeg), (block(false, Some(1)), Kind::Dng), (block(true, None), Kind::Dng)] {
            let list = embed(&d, kind, &marks(), false).unwrap();
            let new = apply(&d, &list).unwrap();
            assert_eq!(xmp::parse(&embedded(&new, kind).unwrap()).unwrap(), marks());
            assert_eq!(apply(&new, &inverse(&d, &list).unwrap()).unwrap(), d);
            assert!(embed(&new, kind, &marks(), false).unwrap().is_empty());
            // Une seconde écriture, plus courte : le fichier garde sa taille quand la place suffit.
            let less = Marks { rating: 1, ..Default::default() };
            let list = embed(&new, kind, &less, false).unwrap();
            let last = apply(&new, &list).unwrap();
            assert_eq!(xmp::parse(&embedded(&last, kind).unwrap()).unwrap(), less);
            assert!(kind == Kind::Jpeg || last.len() == new.len());
            assert_eq!(apply(&last, &inverse(&new, &list).unwrap()).unwrap(), new);
            // L'orientation et le XMP restent d'accord.
            let xo = xmp::update(None, &Marks { orientation: Some(1.into()), ..marks() }, false, "").unwrap();
            if kind == Kind::Dng {
                let d = apply(&d, &tiff_set(&d, 0x02bc, 1, &xo).unwrap()).unwrap();
                let turned = turn(&d, kind, 6);
                assert_eq!((tag(&turned), xmp::parse(&embedded(&turned, kind).unwrap()).unwrap().orientation), (Some(6), Some(6.into())));
            }
        }
        // Trop de mots-clés pour un JPEG : refusé, pas tronqué.
        let many = Marks { keywords: (0..4000).map(|k| format!("mot-clé numéro {k}")).collect(), ..Default::default() };
        assert!(embed(&jpeg(None), Kind::Jpeg, &many, false).is_err());
    }

    /// Un JPEG à plusieurs images : la seconde reste à la distance annoncée.
    #[test]
    fn images_suivantes() {
        let (one, two) = (jpeg(None), jpeg(None));
        let mut mpf = b"MPF\0II*\0\x08\0\0\0\x01\0\x02\xb0\x07\0\x20\0\0\0\x1a\0\0\0\0\0\0\0".to_vec();
        let body = one.len() + 2 + 2 + mpf.len() + 32;
        let base = 2 + 4 + 4;
        mpf.extend([0, 0, 0, 0]);
        mpf.extend((body as u32).to_le_bytes());
        mpf.extend([0; 8]);
        mpf.extend([0, 0, 0, 0]);
        mpf.extend((two.len() as u32).to_le_bytes());
        mpf.extend(((body - base) as u32).to_le_bytes());
        mpf.extend([0; 4]);
        let mut d = vec![0xff, 0xd8, 0xff, 0xe2];
        d.extend((mpf.len() as u16 + 2).to_be_bytes());
        d.extend(&mpf);
        d.extend(&one[2..]);
        assert_eq!(d.len(), body);
        d.extend(&two);
        let list = embed(&d, Kind::Jpeg, &marks(), false).unwrap();
        let new = apply(&d, &list).unwrap();
        let s = segments(&new).unwrap().into_iter().find(|s| s.marker == 0xe2).unwrap();
        let at = s.body + 4;
        let row = &new[at + 26 + 16..];
        let (size, off) = (u32::from_le_bytes(new[at + 30..at + 34].try_into().unwrap()) as usize, u32::from_le_bytes(row[8..12].try_into().unwrap()) as usize);
        assert_eq!(&new[at + off..], &two[..]);
        assert_eq!(size, new.len() - two.len());
        assert_eq!(apply(&new, &inverse(&d, &list).unwrap()).unwrap(), d);
    }
}
