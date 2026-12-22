//! Icônes SVG (Lucide, StoryCraft et originales), rendues à la taille utile puis teintées.

use egui::{Color32, ColorImage, Context, Painter, Rect, TextureHandle, TextureOptions, Vec2};
use std::collections::HashMap;

const ICONS: &[(&str, &str)] = &[
    ("chevron-up", include_str!("../../../assets/icons/chevron-up.svg")),
    ("chevron-left", include_str!("../../../assets/icons/chevron-left.svg")),
    ("chevron-down", include_str!("../../../assets/icons/chevron-down.svg")),
    ("chevron-right", include_str!("../../../assets/icons/chevron-right.svg")),
    ("circle-off", include_str!("../../../assets/icons/circle-off.svg")),
    ("eye", include_str!("../../../assets/icons/eye.svg")),
    ("eye-off", include_str!("../../../assets/icons/eye-off.svg")),
    ("folder-open", include_str!("../../../assets/icons/folder-open.svg")),
    ("history", include_str!("../../../assets/icons/history.svg")),
    ("image", include_str!("../../../assets/icons/image.svg")),
    ("info", include_str!("../../../assets/icons/info.svg")),
    ("layout-grid", include_str!("../../../assets/icons/layout-grid.svg")),
    ("library", include_str!("../../../assets/icons/library.svg")),
    ("maximize-2", include_str!("../../../assets/icons/maximize-2.svg")),
    ("minus", include_str!("../../../assets/icons/minus.svg")),
    ("plus", include_str!("../../../assets/icons/plus.svg")),
    ("redo-2", include_str!("../../../assets/icons/redo-2.svg")),
    ("rotate-ccw", include_str!("../../../assets/icons/rotate-ccw.svg")),
    ("rotate-cw", include_str!("../../../assets/icons/rotate-cw.svg")),
    ("save", include_str!("../../../assets/icons/save.svg")),
    ("sc-check", include_str!("../../../assets/icons/sc-check.svg")),
    ("sc-keys", include_str!("../../../assets/icons/sc-keys.svg")),
    ("sc-warn", include_str!("../../../assets/icons/sc-warn.svg")),
    ("search", include_str!("../../../assets/icons/search.svg")),
    ("settings", include_str!("../../../assets/icons/settings.svg")),
    ("sh-album", include_str!("../../../assets/icons/sh-album.svg")),
    ("sh-compare", include_str!("../../../assets/icons/sh-compare.svg")),
    ("sh-link", include_str!("../../../assets/icons/sh-link.svg")),
    ("sh-more", include_str!("../../../assets/icons/sh-more.svg")),
    ("sh-promote", include_str!("../../../assets/icons/sh-promote.svg")),
    ("sh-quick", include_str!("../../../assets/icons/sh-quick.svg")),
    ("sh-set", include_str!("../../../assets/icons/sh-set.svg")),
    ("sh-smart", include_str!("../../../assets/icons/sh-smart.svg")),
    ("sh-stack", include_str!("../../../assets/icons/sh-stack.svg")),
    ("sh-survey", include_str!("../../../assets/icons/sh-survey.svg")),
    ("sh-swap", include_str!("../../../assets/icons/sh-swap.svg")),
    ("sh-agent", include_str!("../../../assets/icons/sh-agent.svg")),
    ("sh-card", include_str!("../../../assets/icons/sh-card.svg")),
    ("sh-drive", include_str!("../../../assets/icons/sh-drive.svg")),
    ("sh-eject", include_str!("../../../assets/icons/sh-eject.svg")),
    ("sh-filter", include_str!("../../../assets/icons/sh-filter.svg")),
    ("sh-flag", include_str!("../../../assets/icons/sh-flag.svg")),
    ("sh-flag-fill", include_str!("../../../assets/icons/sh-flag-fill.svg")),
    ("sh-folder", include_str!("../../../assets/icons/sh-folder.svg")),
    ("sh-folder-plus", include_str!("../../../assets/icons/sh-folder-plus.svg")),
    ("sh-sort", include_str!("../../../assets/icons/sh-sort.svg")),
    ("sh-frame", include_str!("../../../assets/icons/sh-frame.svg")),
    ("sh-import", include_str!("../../../assets/icons/sh-import.svg")),
    ("sh-loupe", include_str!("../../../assets/icons/sh-loupe.svg")),
    ("sh-missing", include_str!("../../../assets/icons/sh-missing.svg")),
    ("sh-panel-left", include_str!("../../../assets/icons/sh-panel-left.svg")),
    ("sh-panel-right", include_str!("../../../assets/icons/sh-panel-right.svg")),
    ("sh-photos", include_str!("../../../assets/icons/sh-photos.svg")),
    ("sh-plug-off", include_str!("../../../assets/icons/sh-plug-off.svg")),
    ("sh-reject", include_str!("../../../assets/icons/sh-reject.svg")),
    ("sh-sort-down", include_str!("../../../assets/icons/sh-sort-down.svg")),
    ("sh-sort-up", include_str!("../../../assets/icons/sh-sort-up.svg")),
    ("sh-star-fill", include_str!("../../../assets/icons/sh-star-fill.svg")),
    ("sh-strip", include_str!("../../../assets/icons/sh-strip.svg")),
    ("sh-twins", include_str!("../../../assets/icons/sh-twins.svg")),
    ("sh-tag", include_str!("../../../assets/icons/sh-tag.svg")),
    ("star", include_str!("../../../assets/icons/star.svg")),
    ("trash-2", include_str!("../../../assets/icons/trash-2.svg")),
    ("undo-2", include_str!("../../../assets/icons/undo-2.svg")),
    ("x", include_str!("../../../assets/icons/x.svg")),
    ("zoom-in", include_str!("../../../assets/icons/zoom-in.svg")),
];

const APP_ICON: &[u8] = include_bytes!("../../../assets/app-icon/hicolor/128x128/apps/shelfcraft.png");

#[derive(Default)]
pub struct Icons {
    cache: HashMap<(&'static str, u32), TextureHandle>,
    brand: Option<TextureHandle>,
}

fn rasterize(svg: &str, px: u32) -> ColorImage {
    let svg = svg.replace("currentColor", "#ffffff");
    let empty = ColorImage::filled([px as usize, px as usize], Color32::TRANSPARENT);
    let Ok(tree) = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default()) else { return empty };
    let Some(mut pix) = resvg::tiny_skia::Pixmap::new(px, px) else { return empty };
    let k = px as f32 / tree.size().width().max(1.0);
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(k, k), &mut pix.as_mut());
    ColorImage::from_rgba_premultiplied([px as usize, px as usize], pix.data())
}

impl Icons {
    pub fn texture(&mut self, ctx: &Context, name: &str, size: f32) -> Option<egui::TextureId> {
        let (key, svg) = ICONS.iter().find(|i| i.0 == name)?;
        let px = (size * ctx.pixels_per_point()).round().max(1.0) as u32;
        let tex = self
            .cache
            .entry((key, px))
            .or_insert_with(|| ctx.load_texture(format!("icon-{key}-{px}"), rasterize(svg, px), TextureOptions::LINEAR));
        Some(tex.id())
    }

    pub fn paint(&mut self, p: &Painter, name: &str, center: egui::Pos2, size: f32, color: Color32) {
        if let Some(t) = self.texture(p.ctx(), name, size) {
            let ppp = p.pixels_per_point();
            let r = Rect::from_center_size(center, Vec2::splat(size));
            let min = egui::pos2((r.min.x * ppp).round() / ppp, (r.min.y * ppp).round() / ppp);
            p.image(t, Rect::from_min_size(min, r.size()), Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), color);
        }
    }

    pub fn brand(&mut self, ctx: &Context) -> egui::TextureId {
        self.brand
            .get_or_insert_with(|| {
                let img = match resvg::tiny_skia::Pixmap::decode_png(APP_ICON) {
                    Ok(pix) => ColorImage::from_rgba_premultiplied([pix.width() as usize, pix.height() as usize], pix.data()),
                    Err(_) => ColorImage::filled([1, 1], Color32::TRANSPARENT),
                };
                ctx.load_texture("brand", img, TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..TextureOptions::LINEAR })
            })
            .id()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_renders() {
        for (name, svg) in ICONS {
            let img = rasterize(svg, 32);
            assert!(img.pixels.iter().any(|p| p.a() > 60), "{name} est vide");
        }
    }
}
