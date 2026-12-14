//! Rasterisation de l'icône de l'application.

use crate::{Result, run_command, workspace_root};
use image::codecs::ico::{IcoEncoder, IcoFrame};
use image::{ExtendedColorType, RgbaImage};
use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{Options, Tree};
use std::fs;
use std::path::Path;
use std::process::Command;

/// Part du canevas occupée par la tuile dans la grille d'icônes d'Apple.
const APPLE_TILE: f32 = 824.0 / 1024.0;
/// Jusqu'à cette taille (en pixels), on rasterise le dessin simplifié.
const SMALL_MAX: u32 = 32;

const ICO_SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];
const HICOLOR_SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];

struct Artwork {
    full: Tree,
    small: Tree,
}

impl Artwork {
    fn rasterise(&self, size: u32, tile: f32) -> Result<RgbaImage> {
        let tree = if size <= SMALL_MAX {
            &self.small
        } else {
            &self.full
        };
        rasterise(tree, size, tile)
    }
}

pub fn run() -> Result {
    let dir = workspace_root().join("assets/app-icon");
    let art = Artwork {
        full: load(&dir.join("shelfcraft.svg"))?,
        small: load(&dir.join("shelfcraft-small.svg"))?,
    };

    write_png(&art.rasterise(1024, 1.0)?, &dir.join("shelfcraft-1024.png"))?;
    write_png(
        &art.rasterise(512, APPLE_TILE)?,
        &dir.join("shelfcraft-macos-512.png"),
    )?;

    for size in HICOLOR_SIZES.into_iter().chain([512]) {
        let apps = dir.join(format!("hicolor/{size}x{size}/apps"));
        fs::create_dir_all(&apps)?;
        write_png(&art.rasterise(size, 1.0)?, &apps.join("shelfcraft.png"))?;
    }

    write_ico(&art, &dir.join("shelfcraft.ico"))?;

    if cfg!(target_os = "macos") {
        write_icns(&art, &dir.join("shelfcraft.icns"))?;
    } else {
        eprintln!("iconutil n'existe que sur macOS : shelfcraft.icns n'a pas été régénéré");
    }
    println!("icônes écrites dans {}", dir.display());
    Ok(())
}

pub fn load(path: &Path) -> Result<Tree> {
    let data = fs::read(path).map_err(|e| format!("{} : {e}", path.display()))?;
    Ok(Tree::from_data(&data, &Options::default())?)
}

/// Dessine `tree` sur un canevas carré de `size` pixels, centré et réduit à la fraction `tile`.
pub fn rasterise(tree: &Tree, size: u32, tile: f32) -> Result<RgbaImage> {
    let mut pixmap = Pixmap::new(size, size).ok_or("taille d'image invalide")?;
    let scale = size as f32 * tile / tree.size().width().max(tree.size().height());
    let margin = size as f32 * (1.0 - tile) / 2.0;
    let transform = Transform::from_row(scale, 0.0, 0.0, scale, margin, margin);
    resvg::render(tree, transform, &mut pixmap.as_mut());

    // tiny-skia travaille en alpha prémultiplié, le PNG non.
    let straight = pixmap.pixels().iter().flat_map(|p| {
        let c = p.demultiply();
        [c.red(), c.green(), c.blue(), c.alpha()]
    });
    RgbaImage::from_raw(size, size, straight.collect()).ok_or_else(|| "image incohérente".into())
}

pub fn write_png(image: &RgbaImage, path: &Path) -> Result {
    image
        .save(path)
        .map_err(|e| format!("{} : {e}", path.display()).into())
}

fn write_ico(art: &Artwork, path: &Path) -> Result {
    let mut frames = Vec::with_capacity(ICO_SIZES.len());
    for size in ICO_SIZES {
        let image = art.rasterise(size, 1.0)?;
        let color = ExtendedColorType::Rgba8;
        frames.push(if size < 256 {
            IcoFrame::with_encoded(ico_bitmap(&image), size, size, color)?
        } else {
            IcoFrame::as_png(image.as_raw(), size, size, color)?
        });
    }
    IcoEncoder::new(fs::File::create(path)?).encode_images(&frames)?;
    Ok(())
}

/// Bitmap d'une image ICO : en-tête, BGRA de bas en haut, puis masque AND. C'est le format que
/// tous les lecteurs de ressources Windows acceptent sous 256 px.
fn ico_bitmap(image: &RgbaImage) -> Vec<u8> {
    let (width, height) = image.dimensions();
    let mut out = Vec::new();
    out.extend(40u32.to_le_bytes());
    out.extend(width.to_le_bytes());
    out.extend((height * 2).to_le_bytes()); // couleur + masque
    out.extend(1u16.to_le_bytes());
    out.extend(32u16.to_le_bytes());
    out.extend([0; 24]); // sans compression ni palette
    for row in image.rows().rev() {
        out.extend(row.flat_map(|p| [p[2], p[1], p[0], p[3]]));
    }
    let stride = width.div_ceil(32) as usize * 4;
    for row in image.rows().rev() {
        let start = out.len();
        out.resize(start + stride, 0);
        for (x, pixel) in row.enumerate() {
            if pixel[3] == 0 {
                out[start + x / 8] |= 0x80 >> (x % 8);
            }
        }
    }
    out
}

fn write_icns(art: &Artwork, path: &Path) -> Result {
    let iconset = std::env::temp_dir().join(format!("shelfcraft-{}.iconset", std::process::id()));
    fs::create_dir_all(&iconset)?;
    let result = fill_iconset(art, &iconset).and_then(|()| {
        run_command(
            Command::new("iconutil")
                .args(["-c", "icns", "-o"])
                .arg(path)
                .arg(&iconset),
        )
    });
    fs::remove_dir_all(&iconset)?;
    result
}

fn fill_iconset(art: &Artwork, iconset: &Path) -> Result {
    for points in [16, 32, 128, 256, 512] {
        for (scale, suffix) in [(1, ""), (2, "@2x")] {
            let image = art.rasterise(points * scale, APPLE_TILE)?;
            write_png(
                &image,
                &iconset.join(format!("icon_{points}x{points}{suffix}.png")),
            )?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn ico_bitmap_survives_decoding() {
        // 24 px : la ligne du masque AND doit être complétée à 32 bits.
        let image = RgbaImage::from_fn(24, 24, |x, y| {
            let alpha = if x == 0 { 0 } else { 255 };
            Rgba([x as u8 * 10, y as u8 * 10, 7, alpha])
        });
        let color = ExtendedColorType::Rgba8;
        let frame = IcoFrame::with_encoded(ico_bitmap(&image), 24, 24, color).unwrap();
        let mut file = Vec::new();
        IcoEncoder::new(&mut file).encode_images(&[frame]).unwrap();

        let decoded = image::load_from_memory(&file).unwrap().to_rgba8();
        for (x, y, pixel) in image.enumerate_pixels().filter(|(x, ..)| *x > 0) {
            assert_eq!(decoded.get_pixel(x, y), pixel);
        }
        assert_eq!(decoded.get_pixel(0, 5)[3], 0);
    }
}
