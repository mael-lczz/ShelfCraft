//! Répertoires TIFF : la base de RW2, CR2, DNG, NEF, ARW… et des blocs EXIF.

use crate::read::ReadAt;

/// Une valeur plus longue n'est jamais une métadonnée utile ici.
const MAX_VALUE: u64 = 32 << 20;

#[derive(Clone, Debug)]
pub struct Entry {
    pub tag: u16,
    pub kind: u16,
    pub count: u32,
    /// Les quatre octets de l'entrée : la valeur, ou sa position.
    raw: [u8; 4],
}

pub struct Tiff<'a> {
    r: &'a dyn ReadAt,
    pub le: bool,
    pub first: u64,
}

#[derive(Clone, Debug, Default)]
pub struct Ifd {
    pub entries: Vec<Entry>,
    pub next: u64,
}

impl Ifd {
    pub fn get(&self, tag: u16) -> Option<&Entry> {
        self.entries.iter().find(|e| e.tag == tag)
    }
}

impl<'a> Tiff<'a> {
    /// Les RAW changent souvent le nombre magique (« IIU » chez Panasonic, « IIRO » chez Olympus).
    pub fn open(r: &'a dyn ReadAt) -> Option<Self> {
        let h = r.bytes(0, 8).ok()?;
        let le = match &h[..2] {
            b"II" => true,
            b"MM" => false,
            _ => return None,
        };
        let mut t = Tiff { r, le, first: 0 };
        t.first = t.u32([h[4], h[5], h[6], h[7]]) as u64;
        Some(t)
    }

    fn u16(&self, b: [u8; 2]) -> u16 {
        if self.le { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) }
    }
    fn u32(&self, b: [u8; 4]) -> u32 {
        if self.le { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) }
    }

    pub fn ifd(&self, at: u64) -> Option<Ifd> {
        if at < 8 {
            return None;
        }
        let n = self.r.bytes(at, 2).ok()?;
        let n = self.u16([n[0], n[1]]) as usize;
        if n == 0 || n > 4096 {
            return None;
        }
        let b = self.r.bytes(at + 2, n * 12).ok()?;
        let entries = b
            .as_chunks::<12>().0.iter()
            .map(|e| Entry { tag: self.u16([e[0], e[1]]), kind: self.u16([e[2], e[3]]), count: self.u32([e[4], e[5], e[6], e[7]]), raw: [e[8], e[9], e[10], e[11]] })
            .collect();
        // Le dernier répertoire peut finir le fichier sans pointeur.
        let next = self.r.bytes(at + 2 + n as u64 * 12, 4).map_or(0, |b| self.u32([b[0], b[1], b[2], b[3]]) as u64);
        Some(Ifd { entries, next })
    }

    pub fn unit(kind: u16) -> u64 {
        match kind {
            1 | 2 | 6 | 7 => 1,
            3 | 8 => 2,
            4 | 9 | 11 | 13 => 4,
            5 | 10 | 12 => 8,
            _ => 0,
        }
    }

    /// Position et longueur de la valeur dans le fichier ; `None` si elle tient dans l'entrée.
    pub fn place(&self, e: &Entry) -> Option<(u64, u64)> {
        let len = Self::unit(e.kind) * e.count as u64;
        (len > 4).then(|| (self.u32(e.raw) as u64, len))
    }

    pub fn bytes(&self, e: &Entry) -> Option<Vec<u8>> {
        match self.place(e) {
            Some((at, len)) if len <= MAX_VALUE => self.r.bytes(at, len as usize).ok(),
            Some(_) => None,
            None => Some(e.raw[..(Self::unit(e.kind) * e.count as u64) as usize].to_vec()),
        }
    }

    pub fn uints(&self, e: &Entry) -> Vec<u32> {
        let Some(b) = self.bytes(e) else { return Vec::new() };
        match e.kind {
            1 | 7 => b.iter().map(|v| *v as u32).collect(),
            3 => b.as_chunks::<2>().0.iter().map(|c| self.u16([c[0], c[1]]) as u32).collect(),
            4 | 13 => b.as_chunks::<4>().0.iter().map(|c| self.u32([c[0], c[1], c[2], c[3]])).collect(),
            _ => Vec::new(),
        }
    }

    /// Nombres de tout type, fractions comprises ; une division par zéro disparaît.
    pub fn floats(&self, e: &Entry) -> Vec<f64> {
        let Some(b) = self.bytes(e) else { return Vec::new() };
        let quad = |c: &[u8]| self.u32([c[0], c[1], c[2], c[3]]);
        match e.kind {
            5 => b.as_chunks::<8>().0.iter().map(|c| quad(c) as f64 / quad(&c[4..]) as f64).filter(|v| v.is_finite()).collect(),
            10 => b.as_chunks::<8>().0.iter().map(|c| quad(c) as i32 as f64 / quad(&c[4..]) as i32 as f64).filter(|v| v.is_finite()).collect(),
            _ => self.uints(e).into_iter().map(f64::from).collect(),
        }
    }

    pub fn uint(&self, d: &Ifd, tag: u16) -> Option<u32> {
        self.uints(d.get(tag)?).first().copied()
    }
    pub fn float(&self, d: &Ifd, tag: u16) -> Option<f64> {
        self.floats(d.get(tag)?).first().copied()
    }
    /// Texte, sans les zéros ni les espaces de remplissage.
    pub fn text(&self, d: &Ifd, tag: u16) -> Option<String> {
        let e = d.get(tag).filter(|e| e.count < 4096)?;
        let b = self.bytes(e)?;
        let end = b.iter().position(|c| *c == 0).unwrap_or(b.len());
        let s = String::from_utf8_lossy(&b[..end]).trim().to_string();
        (!s.is_empty()).then_some(s)
    }

    /// Tous les répertoires d'images : la chaîne principale et les sous-répertoires.
    pub fn images(&self) -> Vec<Ifd> {
        let mut todo = vec![self.first];
        let (mut seen, mut out) = (Vec::new(), Vec::new());
        while let Some(at) = todo.pop() {
            if seen.contains(&at) || seen.len() > 64 {
                continue;
            }
            seen.push(at);
            let Some(d) = self.ifd(at) else { continue };
            if d.next != 0 {
                todo.push(d.next);
            }
            if let Some(e) = d.get(0x014a) {
                todo.extend(self.uints(e).into_iter().take(16).map(u64::from));
            }
            out.push(d);
        }
        out
    }
}
