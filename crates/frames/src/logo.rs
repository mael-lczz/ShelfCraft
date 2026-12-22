//! Logos importés par l'utilisateur, en SVG ou en PNG.

use crate::Fonts;
use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg;
use shelfcraft_core::tr;
use std::panic::{AssertUnwindSafe, catch_unwind};

pub struct Logo {
    what: What,
    /// Largeur sur hauteur.
    pub aspect: f32,
}

enum What {
    Svg(Box<usvg::Tree>),
    Png(image::RgbaImage),
}

/// Pixels RGBA, transparence à part (non prémultipliés).
pub struct Drawn {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

impl Logo {
    pub fn read(data: &[u8], fonts: &Fonts) -> Result<Logo, String> {
        let bad = || tr("Logo illisible : il faut un SVG ou un PNG.").to_string();
        if data.starts_with(b"\x89PNG") {
            let i = image::load_from_memory_with_format(data, image::ImageFormat::Png).map_err(|_| bad())?.into_rgba8();
            let i = trim(i).ok_or_else(|| tr("Ce logo est vide.").to_string())?;
            return Ok(Logo { aspect: i.width() as f32 / i.height() as f32, what: What::Png(i) });
        }
        let mut o = usvg::Options { fontdb: fonts.db(), font_family: shelfcraft_core::frame::INTER.into(), ..Default::default() };
        // Un SVG venu d'ailleurs ne lit jamais d'autres fichiers.
        o.image_href_resolver.resolve_string = Box::new(|_, _| None);
        let tree = catch_unwind(AssertUnwindSafe(|| usvg::Tree::from_data(data, &o))).map_err(|_| bad())?.map_err(|_| bad())?;
        let s = tree.size();
        if tree.root().children().is_empty() || s.width() <= 0.0 || s.height() <= 0.0 {
            return Err(tr("Ce logo est vide.").into());
        }
        Ok(Logo { aspect: s.width() / s.height(), what: What::Svg(Box::new(tree)) })
    }

    pub(crate) fn draw(&self, w: u32, h: u32) -> Option<Drawn> {
        match &self.what {
            What::Svg(t) => {
                let mut p = Pixmap::new(w, h)?;
                let k = Transform::from_scale(w as f32 / t.size().width(), h as f32 / t.size().height());
                catch_unwind(AssertUnwindSafe(|| resvg::render(t, k, &mut p.as_mut()))).ok()?;
                let rgba = p.pixels().iter().flat_map(|c| {
                    let c = c.demultiply();
                    [c.red(), c.green(), c.blue(), c.alpha()]
                });
                Some(Drawn { w, h, rgba: rgba.collect() })
            }
            What::Png(i) => {
                let r = image::imageops::resize(i, w, h, image::imageops::FilterType::Lanczos3);
                Some(Drawn { w, h, rgba: r.into_raw() })
            }
        }
    }
}

/// Sans les bords transparents, pour que la taille choisie soit celle du dessin.
fn trim(i: image::RgbaImage) -> Option<image::RgbaImage> {
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    for (x, y, p) in i.enumerate_pixels().filter(|p| p.2[3] > 8) {
        let _ = p;
        (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
    }
    (x0 <= x1 && y0 <= y1).then(|| image::imageops::crop_imm(&i, x0, y0, x1 - x0 + 1, y1 - y0 + 1).to_image())
}
