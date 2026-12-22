//! Ce qu'un fichier annonce : prise de vue, aperçus embarqués, XMP intégré.

use crate::read::{FileAt, Part, ReadAt};
use crate::{exif, isobmff, jpeg, tiff::Tiff};
use shelfcraft_core::{Kind, Shot, tr};
use std::path::Path;

/// JPEG embarqué.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preview {
    pub at: u64,
    pub len: u64,
    pub w: u32,
    pub h: u32,
}

impl Preview {
    /// `None` si ces octets ne sont pas un JPEG affichable.
    pub fn at(r: &dyn ReadAt, at: u64, len: u64) -> Option<Preview> {
        let i = jpeg::info(&Part { inner: r, at, len: len.min(r.size().saturating_sub(at)) }, false)?;
        i.lossy.then_some(Preview { at, len, w: i.w, h: i.h })
    }
    fn area(&self) -> u64 {
        self.w as u64 * self.h as u64
    }
}

#[derive(Clone, Debug, Default)]
pub struct Probe {
    pub shot: Shot,
    /// Du plus petit au plus grand.
    pub previews: Vec<Preview>,
    pub xmp: Option<Vec<u8>>,
}

impl Probe {
    /// Le plus petit aperçu qui couvre `side` pixels, sinon le plus grand.
    pub fn best(&self, side: u32) -> Option<Preview> {
        self.previews.iter().find(|p| p.w.max(p.h) >= side).or(self.previews.last()).copied()
    }
}

/// Message d'une erreur de lecture.
pub fn io_text(e: &std::io::Error) -> String {
    use std::io::ErrorKind::*;
    match e.kind() {
        NotFound => tr("Fichier introuvable.").into(),
        PermissionDenied => tr("macOS refuse l'accès à ce fichier.").into(),
        UnexpectedEof => tr("Fichier incomplet.").into(),
        _ => e.to_string(),
    }
}

pub fn probe(path: &Path, kind: Kind) -> Result<Probe, String> {
    let r = FileAt::open(path).map_err(|e| io_text(&e))?;
    if r.size() == 0 {
        return Err(tr("Fichier vide.").into());
    }
    // L'extension peut mentir : le contenu décide pour les cas courants.
    let head = r.bytes(0, r.size().min(16) as usize).map_err(|e| io_text(&e))?;
    let mut p = Probe::default();
    let s = &mut p.shot;
    let bad = || tr("Fichier abîmé ou format inconnu.").to_string();
    if head.starts_with(&[0xff, 0xd8]) {
        let i = jpeg::info(&r, true).ok_or_else(bad)?;
        if let Some(b) = &i.exif {
            exif::block(b, s);
        }
        (s.width, s.height) = (i.w, i.h);
        p.xmp = i.xmp;
    } else if head.starts_with(b"\x89PNG") {
        png(&r, &mut p).ok_or_else(bad)?;
    } else if head.get(4..8) == Some(b"ftyp") {
        let f = if kind == Kind::Cr3 || head.get(8..11) == Some(b"crx") { isobmff::cr3(&r, s) } else { isobmff::heic(&r, s) };
        let f = f.ok_or_else(bad)?;
        (p.previews, p.xmp) = (f.previews, f.xmp);
    } else if head.starts_with(b"FUJIFILMCCD-RAW") {
        let b = r.bytes(84, 8).map_err(|e| io_text(&e))?;
        let (at, len) = (u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as u64, u32::from_be_bytes([b[4], b[5], b[6], b[7]]) as u64);
        p.previews.extend(Preview::at(&r, at, len));
        if let Some(b) = jpeg::info(&Part { inner: &r, at, len: len.min(r.size().saturating_sub(at)) }, true).and_then(|i| i.exif) {
            exif::block(&b, s);
        }
    } else {
        let t = Tiff::open(&r).ok_or_else(bad)?;
        let main = t.ifd(t.first).ok_or_else(bad)?;
        exif::read(&t, &main, s);
        p.xmp = main.get(0x02bc).and_then(|e| t.bytes(e));
        for d in t.images() {
            if kind != Kind::Tiff {
                previews(&r, &t, &d, &mut p.previews);
            }
            // Chez Panasonic, les étiquettes 0x100 et 0x101 ont un autre sens.
            if kind != Kind::Rw2
                && let (Some(w), Some(h)) = (t.uint(&d, 0x100), t.uint(&d, 0x101))
            {
                exif::grow(&mut p.shot, w, h);
            }
        }
    }
    p.previews.sort_by_key(Preview::area);
    p.previews.dedup();
    if let Some(b) = p.previews.last() {
        // L'objectif et d'autres champs manquent parfois au RAW, mais pas à son JPEG.
        if p.shot.lens.is_none() || p.shot.camera.is_none() {
            for v in &p.previews {
                if let Some(b) = jpeg::info(&Part { inner: &r, at: v.at, len: v.len }, true).and_then(|i| i.exif) {
                    let o = p.shot.orientation;
                    exif::block(&b, &mut p.shot);
                    p.shot.orientation = o;
                }
            }
        }
        p.shot.preview = (b.w, b.h);
        exif::grow(&mut p.shot, b.w, b.h);
    } else if !kind.is_raw() {
        p.shot.preview = (p.shot.width, p.shot.height);
    }
    Ok(p)
}

/// JPEG embarqués d'un répertoire : étiquettes standard, puis celles de Panasonic.
fn previews(r: &dyn ReadAt, t: &Tiff, d: &crate::tiff::Ifd, out: &mut Vec<Preview>) {
    let pair = |a: u16, b: u16| -> Option<(u64, u64)> {
        let (at, len) = (d.get(a)?, d.get(b)?);
        // Plusieurs bandes : ce n'est pas un JPEG d'un seul tenant.
        (at.count == 1 && len.count == 1).then_some(())?;
        Some((*t.uints(at).first()? as u64, *t.uints(len).first()? as u64))
    };
    let spots = [pair(0x0201, 0x0202), pair(0x0111, 0x0117), d.get(0x002e).and_then(|e| t.place(e)), d.get(0x0127).and_then(|e| t.place(e))];
    out.extend(spots.into_iter().flatten().filter(|s| s.1 > 100).filter_map(|(at, len)| Preview::at(r, at, len)));
}

fn png(r: &dyn ReadAt, p: &mut Probe) -> Option<()> {
    let mut at = 8;
    for _ in 0..1000 {
        let Ok(h) = r.bytes(at, 8) else { break };
        let len = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as usize;
        match &h[4..8] {
            b"IHDR" => {
                let b = r.bytes(at + 8, 8).ok()?;
                p.shot.width = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
                p.shot.height = u32::from_be_bytes([b[4], b[5], b[6], b[7]]);
            }
            b"eXIf" if len < 1 << 20 => {
                let (w, h) = (p.shot.width, p.shot.height);
                exif::block(&r.bytes(at + 8, len).ok()?, &mut p.shot);
                (p.shot.width, p.shot.height) = (w, h);
            }
            b"iTXt" if len < 4 << 20 => {
                let b = r.bytes(at + 8, len).ok()?;
                if b.starts_with(b"XML:com.adobe.xmp\0\0")
                    && let Some(k) = b.windows(2).position(|w| w == b"<?" || w == b"<x" || w == b"<r")
                {
                    p.xmp = Some(b[k..].to_vec());
                }
            }
            b"IEND" => break,
            _ => {}
        }
        at += 12 + len as u64;
    }
    (p.shot.width > 0).then_some(())
}

/// Bloc EXIF d'un PNG.
pub fn png_exif(r: &dyn ReadAt) -> Option<Vec<u8>> {
    let mut at = 8;
    for _ in 0..1000 {
        let h = r.bytes(at, 8).ok()?;
        let len = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as usize;
        if &h[4..8] == b"eXIf" && len < 1 << 20 {
            return r.bytes(at + 8, len).ok();
        }
        at += 12 + len as u64;
    }
    None
}

/// Empreinte rapide : la taille, les 64 premiers Ko et les 64 derniers. Elle suit un fichier déplacé.
pub fn fingerprint(path: &Path) -> std::io::Result<u64> {
    const N: u64 = 64 << 10;
    let r = FileAt::open(path)?;
    let mut h = xxhash_rust::xxh3::Xxh3::new();
    h.update(&r.size().to_le_bytes());
    h.update(&r.bytes(0, r.size().min(N) as usize)?);
    if r.size() > N {
        let n = (r.size() - N).min(N);
        h.update(&r.bytes(r.size() - n, n as usize)?);
    }
    // 0 veut dire « pas calculée ».
    Ok(h.digest().max(1))
}
