//! Décodage HEIC par ImageIO : aucune bibliothèque Rust n'est à la fois mûre et sous licence compatible.

use objc2_core_foundation::*;
use objc2_core_graphics::*;
use objc2_image_io::*;
use shelfcraft_core::{Pixels, tr};
use std::path::Path;

pub fn decode(path: &Path, max: u32) -> Result<Pixels, String> {
    let bad = || tr("Image illisible : fichier abîmé ou variante inconnue.").to_string();
    let url = CFURL::from_file_path(path).ok_or_else(bad)?;
    // SAFETY: les clés sont des constantes d'ImageIO, avec les types de valeurs attendus ; le contexte
    // écrit dans `rgba`, dont la taille correspond aux dimensions données et qui lui survit.
    unsafe {
        let src = CGImageSource::with_url(&url, None).ok_or_else(bad)?;
        let side = CFNumber::new_i64(max as i64);
        let (yes, no) = (CFBoolean::new(true), CFBoolean::new(false));
        let keys: [&CFString; 4] = [kCGImageSourceThumbnailMaxPixelSize, kCGImageSourceCreateThumbnailFromImageAlways, kCGImageSourceShouldCacheImmediately, kCGImageSourceCreateThumbnailWithTransform];
        let values: [&CFType; 4] = [side.as_ref(), yes.as_ref(), yes.as_ref(), no.as_ref()];
        let o = CFDictionary::from_slices(&keys, &values);
        let img = src.thumbnail_at_index(src.primary_image_index(), Some(o.as_opaque())).ok_or_else(bad)?;
        let (w, h) = (CGImage::width(Some(&img)), CGImage::height(Some(&img)));
        let mut rgba = vec![0u8; w * h * 4];
        let space = CGColorSpace::with_name(Some(kCGColorSpaceDisplayP3)).ok_or_else(bad)?;
        let ctx = CGBitmapContextCreate(rgba.as_mut_ptr().cast(), w, h, 8, w * 4, Some(&space), CGImageAlphaInfo::NoneSkipLast.0).ok_or_else(bad)?;
        CGContext::draw_image(Some(&ctx), CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(w as f64, h as f64)), Some(&img));
        drop(ctx);
        rgba.as_chunks_mut::<4>().0.iter_mut().for_each(|c| c[3] = 255);
        Ok(Pixels { w: w as u32, h: h as u32, rgba })
    }
}
