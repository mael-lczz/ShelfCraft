//! Polices du système et importées, et mise en forme d'une ligne de texte : crénage, ligatures et
//! chiffres tabulaires. Le texte devient un tracé, sans ajustement à la grille des pixels : il a la
//! même forme à toutes les tailles.

use harfrust::{Feature, ShapeOptions, ShaperFont, Tag, Buffer};
use resvg::tiny_skia::{Path, PathBuilder};
use resvg::usvg::fontdb::{Database, Family, ID, Query, Stretch, Style, Weight};
use shelfcraft_core::frame::INTER;
use shelfcraft_core::tr;
use skrifa::DrawMemory;
use skrifa::font::Variation;
use skrifa::font::glyph::outline::{DrawOptions, PathSink};
use std::collections::{BTreeSet, HashMap};
use std::path::Path as FilePath;
use std::sync::{Arc, Mutex, PoisonError};

const REGULAR: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");
const MEDIUM: &[u8] = include_bytes!("../../../assets/fonts/Inter-Medium.ttf");
const SEMIBOLD: &[u8] = include_bytes!("../../../assets/fonts/Inter-SemiBold.ttf");

/// Essayées dans l'ordre pour un caractère que la police choisie n'a pas.
const SPARE: [&str; 6] = [INTER, "Helvetica Neue", "Arial Unicode MS", "Apple Symbols", "Hiragino Sans", "Noto Sans"];

pub struct Fonts {
    db: Arc<Database>,
    /// Une police déjà ouverte, à une graisse donnée.
    open: Mutex<HashMap<(ID, u16), Option<skrifa::Font>>>,
}

/// Une ligne prête à peindre : son tracé part de l'origine, sur la ligne de base.
#[derive(Default)]
pub struct Shaped {
    pub path: Option<Path>,
    pub width: f32,
    /// Hauteur des capitales.
    pub cap: f32,
}

struct Pen<'a> {
    out: &'a mut PathBuilder,
    x: f32,
    y: f32,
    k: f32,
}

impl Pen<'_> {
    fn at(&self, x: f32, y: f32) -> (f32, f32) {
        (self.x + x * self.k, self.y - y * self.k)
    }
}

impl PathSink for Pen<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        let a = self.at(x, y);
        self.out.move_to(a.0, a.1);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let a = self.at(x, y);
        self.out.line_to(a.0, a.1);
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let (c, a) = (self.at(cx, cy), self.at(x, y));
        self.out.quad_to(c.0, c.1, a.0, a.1);
    }
    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        let (a, b, c) = (self.at(ax, ay), self.at(bx, by), self.at(x, y));
        self.out.cubic_to(a.0, a.1, b.0, b.1, c.0, c.1);
    }
    fn close(&mut self) {
        self.out.close();
    }
}

impl Fonts {
    /// Polices de l'app, du système, et celles de `dir`. Prend une fraction de seconde.
    pub fn load(dir: &FilePath) -> Fonts {
        let mut db = Database::new();
        for f in [REGULAR, MEDIUM, SEMIBOLD] {
            db.load_font_data(f.to_vec());
        }
        db.load_system_fonts();
        db.load_fonts_dir(dir);
        db.set_sans_serif_family(INTER);
        Fonts { db: Arc::new(db), open: Mutex::default() }
    }

    /// Familles utilisables, par ordre alphabétique.
    pub fn families(&self) -> Vec<String> {
        let all: BTreeSet<(String, String)> = self.db.faces().filter_map(|f| f.families.first()).map(|f| f.0.clone()).filter(|n| !n.starts_with('.')).map(|n| (n.to_lowercase(), n)).collect();
        all.into_iter().map(|n| n.1).collect()
    }
    pub fn has(&self, family: &str) -> bool {
        self.db.faces().any(|f| f.families.iter().any(|n| n.0 == family))
    }

    /// Nom de famille d'un fichier de police.
    pub fn family_of(data: &[u8]) -> Result<String, String> {
        let mut db = Database::new();
        db.load_font_data(data.to_vec());
        let name = db.faces().next().and_then(|f| f.families.first()).map(|f| f.0.clone());
        name.ok_or_else(|| tr("Ce fichier n'est pas une police TTF ou OTF lisible.").into())
    }

    pub(crate) fn db(&self) -> Arc<Database> {
        self.db.clone()
    }

    fn find(&self, family: &str, weight: u16, italic: bool) -> Option<ID> {
        let q = Query { families: &[Family::Name(family)], weight: Weight(weight), stretch: Stretch::Normal, style: if italic { Style::Italic } else { Style::Normal } };
        self.db.query(&q)
    }

    fn font(&self, id: ID, weight: u16) -> Option<skrifa::Font> {
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        open.entry((id, weight))
            .or_insert_with(|| {
                let f = self.db.with_face_data(id, |d, k| skrifa::Font::new(d.to_vec(), k)).flatten()?;
                // Une police variable a toutes les graisses en une.
                let axis = f.axes().iter().any(|a| a.tag() == skrifa::Tag::new(b"wght"));
                Some(if axis { f.instance_builder().variations([Variation::new(skrifa::Tag::new(b"wght"), weight as f32)]).build() } else { f })
            })
            .clone()
    }

    /// Met `text` en forme, à `size` pixels.
    pub fn shape(&self, text: &str, family: &str, weight: u16, italic: bool, size: f32) -> Shaped {
        let mut out = Shaped::default();
        let faces: Vec<skrifa::Font> = std::iter::once(family).chain(SPARE).filter_map(|f| self.font(self.find(f, weight, italic)?, weight)).collect();
        let Some(first) = faces.first() else { return out };
        let m = first.metrics();
        out.cap = m.cap_height.map(|c| c.to_f32()).filter(|c| *c > 0.0).unwrap_or(m.units_per_em as f32 * 0.7) * size / m.units_per_em.max(1) as f32;
        // Suites de caractères que la même police sait dessiner.
        let pick = |c: char| faces.iter().position(|f| f.charmap().map_unicode(c as u32).is_some()).unwrap_or(0);
        let mut runs: Vec<(usize, String)> = Vec::new();
        for c in text.chars().map(|c| if c.is_control() { ' ' } else { c }) {
            match runs.last_mut() {
                // Un accent ou une espace reste avec ce qui précède.
                Some((k, s)) if *k == pick(c) || c == ' ' || ('\u{300}'..='\u{36f}').contains(&c) => s.push(c),
                _ => runs.push((pick(c), c.to_string())),
            }
        }
        let features = [Feature::new(Tag::new(b"tnum"), 1, ..)];
        let mut pen = PathBuilder::new();
        for (k, s) in runs {
            let font = &faces[k];
            let scale = size / font.metrics().units_per_em.max(1) as f32;
            let mut b = Buffer::new();
            b.push_str(&s);
            b.guess_segment_properties();
            if harfrust::shape(&ShaperFont::new(font), &mut b, ShapeOptions::new().features(&features)).is_err() {
                continue;
            }
            let glyphs = font.outline_glyphs();
            for (g, p) in b.glyph_infos().iter().zip(b.glyph_positions()) {
                if let Some(o) = glyphs.get(g.glyph_id.into()) {
                    let mut sink = Pen { out: &mut pen, x: out.width + p.x_offset as f32 * scale, y: -(p.y_offset as f32) * scale, k: scale };
                    let _ = o.draw(&DrawOptions::default(), DrawMemory::Scratch, &mut sink);
                }
                out.width += p.x_advance as f32 * scale;
            }
        }
        out.path = pen.finish();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chiffres_tabulaires_et_accents() {
        let f = Fonts::load(FilePath::new("/nulle/part"));
        let w = |t: &str| f.shape(t, INTER, 400, false, 100.0).width;
        assert!((w("1111") - w("8888")).abs() < 0.01, "{} {}", w("1111"), w("8888"));
        assert!((w("é") - w("e\u{301}")).abs() < 0.5);
        // Deux fois plus grand : exactement les mêmes proportions.
        let (a, b) = (f.shape("Lumix S5 II · f/1.8", INTER, 600, false, 20.0), f.shape("Lumix S5 II · f/1.8", INTER, 600, false, 200.0));
        assert!((b.width / a.width - 10.0).abs() < 1e-3 && (b.cap / a.cap - 10.0).abs() < 1e-3);
        assert!(f.shape("gras", INTER, 600, false, 50.0).width > f.shape("gras", INTER, 400, false, 50.0).width);
        assert!(f.has(INTER) && f.families().contains(&INTER.to_string()));
        assert!(f.shape("", INTER, 400, false, 10.0).path.is_none());
        assert_eq!(Fonts::family_of(REGULAR), Ok("Inter".into()));
        assert!(Fonts::family_of(b"pas une police").is_err());
        // Une police absente laisse la place à Inter.
        assert_eq!(f.shape("abc", "Police absente", 400, false, 30.0).width, f.shape("abc", INTER, 400, false, 30.0).width);
    }
}
