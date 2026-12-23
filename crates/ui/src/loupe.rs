//! Loupe et plein écran : une photo, ajustée ou à 100 %.

use crate::app::App;
use crate::grid::{fit, paint_photo};
use crate::theme;
use crate::widgets::paint_text;
use egui::{Align2, Color32, FontId, Rect, Sense, Ui, Vec2, pos2, vec2};
use shelfcraft_core::*;

/// Zoom d'une photo. `None` : ajustée à la fenêtre ; sinon, pixels d'écran par pixel d'image.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zoom {
    pub scale: Option<f32>,
    /// Point de l'image au centre de la vue, de 0 à 1.
    pub at: Vec2,
}

impl Default for Zoom {
    fn default() -> Self {
        Zoom { scale: None, at: vec2(0.5, 0.5) }
    }
}

impl Zoom {
    /// Ajusté ↔ 100 %, en visant `at`.
    pub fn toggle(&mut self, at: Option<Vec2>) {
        self.scale = if self.scale.is_some() { None } else { Some(1.0) };
        if let Some(a) = at {
            self.at = a;
        }
    }
}

impl App {
    pub fn loupe(&mut self, ui: &mut Ui) {
        let r = ui.available_rect_before_wrap();
        let Some(id) = self.active else { return };
        let mut z = self.zoom;
        self.photo_view(ui, r, id, &mut z);
        self.zoom = z;
        self.preload(r, ui.ctx().pixels_per_point());
        if self.settings.info > 0 {
            self.overlay(ui, r, id, None);
        }
    }

    pub fn full_view(&mut self, ui: &mut Ui) {
        egui::CentralPanel::default().frame(egui::Frame::new().fill(Color32::BLACK)).show(ui, |ui| {
            let r = ui.available_rect_before_wrap();
            let Some(id) = self.active else { return };
            let mut z = self.zoom;
            self.photo_view(ui, r, id, &mut z);
            self.zoom = z;
            self.preload(r, ui.ctx().pixels_per_point());
            self.marks_badge(ui, r, id);
        });
    }

    /// Côté utile d'une photo ajustée à `r`, par paliers.
    pub fn side(&self, r: Rect, ppp: f32) -> u32 {
        (((r.width().max(r.height()) * ppp / 256.0).ceil() * 256.0) as u32).clamp(512, self.textures.max_side)
    }

    /// Demande les voisines, dans le sens du déplacement d'abord.
    fn preload(&mut self, r: Rect, ppp: f32) {
        let Some(k) = self.active_place() else { return };
        let side = self.side(r, ppp);
        for d in [1, 2, -1, 3] {
            let n = k as isize + d * self.heading;
            let Some(id) = usize::try_from(n).ok().and_then(|n| self.photos.get(n)).copied() else { continue };
            self.want_large(id, side);
            let print = self.engine.library().get(id).map_or(0, |p| p.print);
            if !self.textures.thumb(id, print).1 && !self.want_thumbs.contains(&id) {
                self.want_thumbs.push(id);
            }
        }
    }

    pub fn want_large(&mut self, id: PhotoId, side: u32) {
        let lib = self.engine.library();
        let Some(p) = lib.get(id) else { return };
        // Fichier hors d'atteinte : l'aperçu du cache, s'il y en a un.
        let side = if p.missing || lib.is_offline(p) { side.min(shelfcraft_engine::PREVIEW) } else { side };
        let whole = p.shot.preview.0.max(p.shot.preview.1);
        let print = p.print;
        drop(lib);
        if !self.textures.has_large(id, print, side, if whole == 0 { u32::MAX } else { whole }) {
            self.want_large.push((id, side));
        }
    }

    /// Une photo dans `r`, avec clic pour zoomer, glisser pour déplacer, pincement pour un zoom libre.
    /// Renvoie `true` si on vient d'appuyer dessus.
    pub fn photo_view(&mut self, ui: &mut Ui, r: Rect, id: PhotoId, z: &mut Zoom) -> bool {
        let resp = ui.interact(r, egui::Id::unique(("view", r.min.x as i32, r.min.y as i32)), Sense::click_and_drag());
        let lib = self.engine.library();
        let Some(p) = lib.get(id) else { return false };
        let (print, o, upright, preview) = (p.print, p.orientation(), p.upright(), p.shot.preview);
        let (missing, offline, error, name) = (p.missing, lib.is_offline(p), p.error.clone(), p.name.clone());
        drop(lib);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &name));
        self.visible.insert(id);
        let ppp = ui.ctx().pixels_per_point();
        if !self.textures.thumb(id, print).1 && !missing {
            self.want_thumbs.insert(0, id);
        }
        let side = if z.scale.is_some() { self.textures.max_side } else { self.side(r, ppp) };
        self.want_large(id, side);

        let painter = ui.painter().with_clip_rect(r);
        let large = self.textures.large.get(&id);
        let tex = large.or_else(|| self.textures.thumbs.get(&id));
        let Some(t) = tex else {
            let text = if missing {
                tr("Fichier introuvable. Dans le panneau des dossiers, « Localiser le dossier » permet de le retrouver.").to_string()
            } else if let Some(e) = error.or_else(|| self.textures.error(id).map(String::from)) {
                e
            } else if offline {
                tr("Disque débranché : l'aperçu n'est plus dans le cache.").into()
            } else {
                return false;
            };
            self.icons.paint(&painter, if missing { "sh-missing" } else { "image" }, r.center() - vec2(0.0, 30.0), 44.0, theme::disabled());
            let g = painter.layout(text, FontId::proportional(13.0), theme::faint(), (r.width() - 60.0).clamp(80.0, 420.0));
            painter.galley(pos2(r.center().x - g.size().x / 2.0, r.center().y + 8.0), g, theme::faint());
            return resp.is_pointer_button_down_on();
        };
        let pressed = resp.is_pointer_button_down_on();
        let (tw, th) = if o.swaps() { (t.h, t.w) } else { (t.w, t.h) };
        // Taille de l'image entière : celle de l'aperçu intégré, connue avant qu'elle soit là.
        let long = preview.0.max(preview.1).max(if large.is_some() { tw.max(th) } else { 0 }).max(1) as f32;
        let unit = if upright.0 > 0 && large.is_none() { vec2(upright.0 as f32, upright.1 as f32) } else { vec2(tw as f32, th as f32) };
        let full = unit * (long / unit.x.max(unit.y)) / ppp;
        let fitted = fit(r, full.x, full.y);
        // Une petite image n'est pas agrandie au-delà de deux fois.
        let fitted = if fitted.width() > full.x * 2.0 { Rect::from_center_size(r.center(), full * 2.0) } else { fitted };
        let place = |z: &Zoom| match z.scale {
            None => fitted,
            Some(k) => {
                let s = full * k;
                let c = r.center() - (z.at - vec2(0.5, 0.5)) * s;
                Rect::from_center_size(c, s)
            }
        };

        // Gestes.
        let before = place(z);
        let rel = |p: egui::Pos2, b: Rect| vec2(((p.x - b.min.x) / b.width()).clamp(0.0, 1.0), ((p.y - b.min.y) / b.height()).clamp(0.0, 1.0));
        if resp.hovered() {
            let (pinch, scroll, pos) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta(), i.pointer.hover_pos()));
            if pinch != 1.0
                && let Some(pos) = pos
            {
                let now = before.width() / full.x;
                let min = fitted.width() / full.x;
                let k = (now * pinch).clamp(min * 0.98, 8.0);
                if k <= min * 1.0001 {
                    *z = Zoom::default();
                } else {
                    let q = rel(pos, before);
                    let s = full * k;
                    z.scale = Some(k);
                    z.at = q - (pos - r.center()) / s;
                }
            } else if z.scale.is_some() && scroll != Vec2::ZERO {
                z.at -= scroll / before.size();
            }
        }
        if resp.clicked() {
            match (z.scale, resp.interact_pointer_pos()) {
                (None, Some(pos)) => {
                    // Le point cliqué reste sous le pointeur.
                    let q = rel(pos, before);
                    *z = Zoom { scale: Some(1.0), at: q - (pos - r.center()) / full };
                }
                _ => *z = Zoom { scale: None, ..*z },
            }
        }
        if resp.dragged() && z.scale.is_some() {
            z.at -= resp.drag_delta() / before.size();
        }
        if let Some(k) = z.scale {
            // L'image ne quitte pas la vue ; plus petite qu'elle, elle reste au centre.
            let s = full * k;
            let m = |view: f32, img: f32| if img <= view { 0.5 } else { view / img / 2.0 };
            let (mx, my) = (m(r.width(), s.x), m(r.height(), s.y));
            z.at = vec2(z.at.x.clamp(mx, 1.0 - mx), z.at.y.clamp(my, 1.0 - my));
            resp.on_hover_cursor(egui::CursorIcon::Grab);
        } else {
            resp.on_hover_cursor(egui::CursorIcon::ZoomIn);
        }
        let mut to = place(z);
        if z.scale.is_some() {
            // Pixels de l'image sur ceux de l'écran.
            let snap = |v: f32| (v * ppp).round() / ppp;
            to = Rect::from_min_size(pos2(snap(to.min.x), snap(to.min.y)), to.size());
        }
        paint_photo(&painter, t.id(), to, o);
        if z.scale.is_some() && t.side < self.textures.max_side && !missing && !offline && self.want_large.iter().any(|w| w.0 == id) {
            ui.ctx().request_repaint();
        }
        pressed
    }

    /// Ce que la photo seule ne sait pas : sa place, son dossier, ses collections.
    pub fn around(&self, id: PhotoId) -> field::Around {
        let lib = self.engine.library();
        let folder = lib.get(id).and_then(|p| lib.folder_path(p.folder)).map(|d| d.display().to_string()).unwrap_or_default();
        let place = self.place.get(&id).map(|k| format!("{} / {}", k + 1, self.photos.len())).unwrap_or_default();
        field::Around { place, folder, collections: lib.albums_of(id) }
    }

    /// Infos posées sur la photo, avec un titre en comparaison.
    pub fn overlay(&mut self, ui: &mut Ui, r: Rect, id: PhotoId, title: Option<&str>) {
        let Some(p) = self.engine.library().get(id).cloned() else { return };
        let around = self.around(id);
        let mut lines: Vec<(String, bool)> = title.map(|t| (t.to_string(), true)).into_iter().collect();
        if let Some(set) = usize::from(self.settings.info).checked_sub(1).and_then(|k| self.settings.info_sets.get(k)) {
            lines.extend(set.iter().filter_map(|f| Some((f.text(&p, &around)?.replace('\n', "  "), *f == Field::Name))));
        }
        let painter = ui.painter().with_clip_rect(r);
        let mut at = r.min + vec2(14.0, 12.0);
        for (t, strong) in lines {
            let (size, font) = if strong { (14.0, theme::semibold(14.0)) } else { (12.0, FontId::proportional(12.0)) };
            let g = painter.layout(t, font, Color32::WHITE, (r.width() - 28.0).max(60.0));
            let h = g.size().y.max(size + 3.0);
            painter.rect_filled(Rect::from_min_size(at, g.size()).expand2(vec2(6.0, 2.0)), 4.0, Color32::from_black_alpha(120));
            painter.galley(at, g, Color32::WHITE);
            at.y += h + 6.0;
        }
        self.marks_badge(ui, r, id);
    }

    /// Drapeau, étoiles et couleur, en bas de la photo.
    pub fn marks_badge(&mut self, ui: &mut Ui, r: Rect, id: PhotoId) {
        let Some((m, unsaved)) = self.engine.library().get(id).map(|p| (p.marks.clone(), p.xmp_error.is_some())) else { return };
        let mut w = m.rating as f32 * 18.0;
        w += if m.flag != Flag::None { 24.0 } else { 0.0 };
        w += if m.label.is_some() { 22.0 } else { 0.0 };
        w += if unsaved { 24.0 } else { 0.0 };
        if w == 0.0 {
            return;
        }
        let painter = ui.painter().with_clip_rect(r);
        let b = Rect::from_center_size(pos2(r.center().x, r.max.y - 30.0), vec2(w + 14.0, 28.0));
        painter.rect_filled(b, 14.0, Color32::from_black_alpha(150));
        let mut x = b.min.x + 7.0;
        let y = b.center().y;
        if m.flag != Flag::None {
            let (i, c) = if m.flag == Flag::Pick { ("sh-flag-fill", Color32::WHITE) } else { ("sh-reject", theme::REJECT) };
            self.icons.paint(&painter, i, pos2(x + 12.0, y), 15.0, c);
            x += 24.0;
        }
        for _ in 0..m.rating {
            self.icons.paint(&painter, "sh-star-fill", pos2(x + 9.0, y), 14.0, Color32::WHITE);
            x += 18.0;
        }
        if let Some(l) = m.label {
            painter.circle_filled(pos2(x + 11.0, y), 7.0, theme::label(l));
            x += 22.0;
        }
        if unsaved {
            self.icons.paint(&painter, "sc-warn", pos2(x + 12.0, y), 14.0, theme::warn());
        }
    }

    /// Bibliothèque vide, ou aucun résultat.
    pub fn empty(&mut self, ui: &mut Ui) {
        let r = ui.available_rect_before_wrap();
        let none = self.facets.total == 0;
        let busy = self.engine.progress().is_some();
        let icon = if none { "sh-photos" } else { "sh-filter" };
        self.icons.paint(ui.painter(), icon, r.center() - vec2(0.0, 84.0), 52.0, theme::disabled());
        let (title, text) = if none && busy {
            (tr("Recherche de photos…"), tr("Elles apparaissent ici au fur et à mesure."))
        } else if none {
            (tr("Ta bibliothèque est vide"), tr("Ajoute un dossier de photos. Elles restent où elles sont, et ShelfCraft n'y change rien sans te le demander."))
        } else {
            (tr("Aucune photo ici"), if matches!(self.scope, Scope::Collection(_)) && self.filter.is_empty() { tr("Cette collection est vide. Glisse des photos sur son nom, ou choisis-la dans leur menu.") } else { tr("Aucune photo ne correspond à ce dossier et à ces filtres.") })
        };
        paint_text(ui.painter(), Rect::from_center_size(r.center() - vec2(0.0, 34.0), vec2(r.width(), 24.0)), title, 18.0, theme::text(), Align2::CENTER_CENTER);
        let mut job = egui::text::LayoutJob::simple(text.into(), FontId::proportional(13.0), theme::faint(), 380.0);
        job.halign = egui::Align::Center;
        let g = ui.painter().layout_job(job);
        let h = g.size().y;
        ui.painter().galley(pos2(r.center().x, r.center().y - 14.0), g, theme::faint());
        let b = Rect::from_center_size(r.center() + vec2(0.0, h + 14.0), vec2(230.0, 30.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(b).layout(egui::Layout::centered_and_justified(egui::Direction::TopDown)), |ui| {
            if none && !busy {
                if crate::widgets::primary(ui, tr("Ajouter un dossier…")) {
                    self.add_folder();
                }
            } else if !none && !self.filter.is_empty() && ui.button(tr("Effacer les filtres")).clicked() {
                self.clear_filters();
            }
        });
    }
}
