//! Écriture en JPEG, PNG, WebP et AVIF, avec le profil de couleurs et les informations de prise de vue.

use image::{ExtendedColorType, ImageEncoder};
use rgb::FromSlice;
use shelfcraft_core::frame::Format;
use shelfcraft_core::{Pixels, tr};
use shelfcraft_media::color;

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// `wide` : les pixels sont en Display P3. `exif` : bloc à joindre.
pub fn encode(p: &Pixels, wide: bool, exif: Option<Vec<u8>>, format: Format, quality: u8) -> Result<Vec<u8>, String> {
    let rgb: Vec<u8> = p.rgba.as_chunks::<4>().0.iter().flat_map(|c| [c[0], c[1], c[2]]).collect();
    let quality = quality.clamp(1, 100);
    let mut out = Vec::new();
    match format {
        Format::Jpeg => {
            let mut e = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality);
            e.set_icc_profile(color::icc(wide)).map_err(text)?;
            if let Some(x) = exif {
                e.set_exif_metadata(x).map_err(text)?;
            }
            e.write_image(&rgb, p.w, p.h, ExtendedColorType::Rgb8).map_err(text)?;
        }
        Format::Png => {
            let mut e = image::codecs::png::PngEncoder::new(&mut out);
            e.set_icc_profile(color::icc(wide)).map_err(text)?;
            if let Some(x) = exif {
                e.set_exif_metadata(x).map_err(text)?;
            }
            e.write_image(&rgb, p.w, p.h, ExtendedColorType::Rgb8).map_err(text)?;
        }
        Format::Webp => {
            if p.w.max(p.h) > 16_383 {
                return Err(tr("Le WebP ne dépasse pas 16 383 pixels de côté.").into());
            }
            let data = webp::Encoder::from_rgb(&rgb, p.w, p.h).encode_simple(false, quality as f32).map_err(|e| format!("{e:?}"))?;
            out = webp_with(&data, p.w, p.h, &color::icc(wide), exif.as_deref()).ok_or(tr("Le WebP n'a pas pu être écrit."))?;
        }
        Format::Avif => {
            use avif_serialize::constants::{ColorPrimaries, MatrixCoefficients};
            let e = ravif::Encoder::new().with_quality(quality as f32).with_speed(9).with_bit_depth(ravif::BitDepth::Ten).encode_rgb(imgref::Img::new(rgb.as_rgb(), p.w as usize, p.h as usize)).map_err(text)?;
            // L'encodeur suppose du sRGB : l'image est remise dans un fichier qui dit son vrai espace.
            let image = &e.avif_file[e.avif_file.len() - e.color_byte_size..];
            let mut a = avif_serialize::Aviffy::new();
            a.set_color_primaries(if wide { ColorPrimaries::DisplayP3 } else { ColorPrimaries::Bt709 }).set_matrix_coefficients(MatrixCoefficients::Bt601);
            if let Some(x) = exif {
                a.set_exif(x);
            }
            out = a.to_vec(image, None, p.w, p.h, 10);
        }
    }
    Ok(out)
}

/// Un WebP simple n'a pas de place pour un profil : on le remet dans la forme étendue.
fn webp_with(data: &[u8], w: u32, h: u32, icc: &[u8], exif: Option<&[u8]>) -> Option<Vec<u8>> {
    let image = data.get(12..).filter(|_| data.starts_with(b"RIFF"))?;
    let chunk = |out: &mut Vec<u8>, name: &[u8; 4], body: &[u8]| {
        out.extend(name);
        out.extend((body.len() as u32).to_le_bytes());
        out.extend(body);
        if body.len() % 2 == 1 {
            out.push(0);
        }
    };
    let mut body = b"WEBP".to_vec();
    let mut head = vec![0x20 | if exif.is_some() { 0x08 } else { 0 }, 0, 0, 0];
    head.extend(&(w - 1).to_le_bytes()[..3]);
    head.extend(&(h - 1).to_le_bytes()[..3]);
    chunk(&mut body, b"VP8X", &head);
    chunk(&mut body, b"ICCP", icc);
    body.extend(image);
    if let Some(x) = exif {
        chunk(&mut body, b"EXIF", x);
    }
    let mut out = b"RIFF".to_vec();
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(body);
    Some(out)
}
