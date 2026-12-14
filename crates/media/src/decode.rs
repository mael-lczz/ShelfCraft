//! Décodage, réduction et vignettes.

use crate::color::{self, Source};
use crate::probe::{Probe, io_text};
use crate::read::{FileAt, Part, ReadAt};
use crate::{exif, jpeg};
use fast_image_resize as fir;
use image::{DynamicImage, ImageDecoder};
use shelfcraft_core::{Kind, Pixels, Platform, tr};
use std::path::Path;
use zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};

/// Au-delà, une image est refusée plutôt que de remplir la mémoire.
const MAX_AREA: u64 = 400_000_000;

fn unreadable() -> String {
    tr("Image illisible : fichier abîmé ou variante inconnue.").into()
}

pub fn decode_jpeg(data: &[u8], wide: bool) -> Result<Pixels, String> {
    let o = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA).set_max_width(65_535).set_max_height(65_535).set_strict_mode(false);
    let mut d = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(data), o);
    d.decode_headers().map_err(|_| unreadable())?;
    let (w, h) = d.dimensions().ok_or_else(unreadable)?;
    if w as u64 * h as u64 > MAX_AREA {
        return Err(tr("Image trop grande.").into());
    }
    let mut rgba = d.decode().map_err(|_| unreadable())?;
    if rgba.len() != w * h * 4 {
        return Err(unreadable());
    }
    let icc = d.icc_profile();
    let adobe = icc.is_none() && jpeg::info(&data, true).and_then(|i| i.exif).is_some_and(|e| exif::is_adobe_rgb(&e));
    color::convert(&mut rgba, icc.as_deref().map_or(if adobe { Source::Adobe } else { Source::Srgb }, Source::Icc), wide);
    Ok(Pixels { w: w as u32, h: h as u32, rgba })
}

/// Image d'au moins `side` pixels de grand côté si le fichier le permet (elle peut être plus grande),
/// sans orientation appliquée.
pub fn load(path: &Path, kind: Kind, p: &Probe, side: u32, sys: &dyn Platform) -> Result<Pixels, String> {
    if let Some(v) = p.best(side) {
        let r = FileAt::open(path).map_err(|e| io_text(&e))?;
        let b = Part { inner: &r, at: 0, len: r.size() }.bytes(v.at, v.len.min(r.size().saturating_sub(v.at)) as usize).map_err(|e| io_text(&e))?;
        return decode_jpeg(&b, sys.wide_color());
    }
    if kind.is_raw() {
        return Err(tr("Ce RAW ne contient pas d'aperçu JPEG.").into());
    }
    let head = FileAt::open(path).and_then(|r| r.bytes(0, r.size().min(12) as usize)).map_err(|e| io_text(&e))?;
    if head.starts_with(&[0xff, 0xd8]) {
        return decode_jpeg(&std::fs::read(path).map_err(|e| io_text(&e))?, sys.wide_color());
    }
    if head.get(4..8) == Some(b"ftyp") {
        return sys.decode_heic(path, side);
    }
    let mut d = image::ImageReader::open(path).and_then(|r| r.with_guessed_format()).map_err(|e| io_text(&e))?.into_decoder().map_err(|_| unreadable())?;
    let (w, h) = d.dimensions();
    if w as u64 * h as u64 > MAX_AREA {
        return Err(tr("Image trop grande.").into());
    }
    let icc = d.icc_profile().ok().flatten();
    let mut rgba = DynamicImage::from_decoder(d).map_err(|_| unreadable())?.into_rgba8().into_raw();
    color::convert(&mut rgba, icc.as_deref().map_or(Source::Srgb, Source::Icc), sys.wide_color());
    // La transparence est posée sur du gris.
    for c in rgba.as_chunks_mut::<4>().0.iter_mut().filter(|c| c[3] != 255) {
        let a = c[3] as u32;
        (0..3).for_each(|k| c[k] = ((c[k] as u32 * a + 128 * (255 - a)) / 255) as u8);
        c[3] = 255;
    }
    Ok(Pixels { w, h, rgba })
}

/// Réduit au plus à `side` pixels de grand côté ; n'agrandit jamais.
pub fn shrink(p: Pixels, side: u32) -> Pixels {
    let long = p.w.max(p.h);
    if long <= side || p.w == 0 || p.h == 0 {
        return p;
    }
    let scale = |v: u32| ((v as u64 * side as u64 + long as u64 / 2) / long as u64).max(1) as u32;
    let (w, h) = (scale(p.w), scale(p.h));
    let out = (|| {
        let src = fir::images::ImageRef::new(p.w, p.h, &p.rgba, fir::PixelType::U8x4).ok()?;
        let mut dst = fir::images::Image::new(w, h, fir::PixelType::U8x4);
        let o = fir::ResizeOptions::new().resize_alg(fir::ResizeAlg::Convolution(fir::FilterType::CatmullRom)).use_alpha(false);
        fir::Resizer::new().resize(&src, &mut dst, &o).ok()?;
        Some(Pixels { w, h, rgba: dst.into_vec() })
    })();
    out.unwrap_or(p)
}

/// JPEG d'une vignette.
pub fn encode_thumb(p: &Pixels, quality: u8) -> Result<Vec<u8>, String> {
    let rgb: Vec<u8> = p.rgba.as_chunks::<4>().0.iter().flat_map(|c| [c[0], c[1], c[2]]).collect();
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality).encode(&rgb, p.w, p.h, image::ExtendedColorType::Rgb8).map_err(|e| e.to_string())?;
    Ok(out)
}
