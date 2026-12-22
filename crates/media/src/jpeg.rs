//! Segments d'un JPEG, sans le décoder.

use crate::read::ReadAt;

#[derive(Default, Debug)]
pub struct Info {
    pub w: u32,
    pub h: u32,
    /// Compression avec perte, celle d'un aperçu (le RAW d'un CR2 est un JPEG sans perte).
    pub lossy: bool,
    pub exif: Option<Vec<u8>>,
    pub xmp: Option<Vec<u8>>,
}

pub const EXIF: &[u8] = b"Exif\0\0";
pub const XMP: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";

/// Lit les segments jusqu'aux dimensions ; `meta` : avec l'EXIF et le XMP.
pub fn info(r: &dyn ReadAt, meta: bool) -> Option<Info> {
    if r.bytes(0, 2).ok()? != [0xff, 0xd8] {
        return None;
    }
    let mut out = Info::default();
    let mut at = 2u64;
    for _ in 0..2000 {
        let Ok(h) = r.bytes(at, 4) else { break };
        if h[0] != 0xff {
            break;
        }
        let m = h[1];
        // Octets de remplissage et marqueurs sans contenu.
        if m == 0xff {
            at += 1;
            continue;
        }
        if m == 0x01 || (0xd0..=0xd8).contains(&m) {
            at += 2;
            continue;
        }
        if m == 0xd9 || m == 0xda {
            break;
        }
        let len = u16::from_be_bytes([h[2], h[3]]) as usize;
        if len < 2 {
            break;
        }
        if (0xc0..=0xcf).contains(&m) && !matches!(m, 0xc4 | 0xc8 | 0xcc) {
            let b = r.bytes(at + 5, 4).ok()?;
            out.h = u16::from_be_bytes([b[0], b[1]]) as u32;
            out.w = u16::from_be_bytes([b[2], b[3]]) as u32;
            out.lossy = matches!(m, 0xc0..=0xc2);
            if !meta {
                break;
            }
        } else if m == 0xe1
            && meta
            && let Ok(b) = r.bytes(at + 4, len - 2)
        {
            if let Some(e) = b.strip_prefix(EXIF) {
                out.exif.get_or_insert_with(|| e.to_vec());
            } else if let Some(x) = b.strip_prefix(XMP) {
                out.xmp.get_or_insert_with(|| x.to_vec());
            }
        }
        at += 2 + len as u64;
    }
    (out.w > 0 && out.h > 0).then_some(out)
}
