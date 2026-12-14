//! Petits composants : boutons à icône, titres, textes tronqués.

use crate::app::App;
use crate::theme;
use egui::{Align2, Color32, FontId, Response, Sense, Stroke, Ui, Vec2, pos2, vec2};

impl App {
    pub fn icon_button(&mut self, ui: &mut Ui, icon: &str, size: f32, active: bool, tip: &str) -> Response {
        self.icon_button_at(ui, icon, vec2(size + 10.0, size + 10.0), size, active, tip)
    }

    pub fn icon_button_at(&mut self, ui: &mut Ui, icon: &str, area: Vec2, size: f32, active: bool, tip: &str) -> Response {
        self.icon_button_in(ui, icon, area, size, active, None, tip)
    }

    /// `tint` : couleur de l'icône quand le bouton est actif.
    pub fn icon_button_in(&mut self, ui: &mut Ui, icon: &str, area: Vec2, size: f32, active: bool, tint: Option<Color32>, tip: &str) -> Response {
        let (r, resp) = ui.allocate_exact_size(area, Sense::click());
        let on = ui.is_enabled();
        if active {
            ui.painter().rect_filled(r, 5.0, theme::selected());
        } else if resp.hovered() && on {
            ui.painter().rect_filled(r, 5.0, theme::hover());
        }
        let c = if !on {
            theme::disabled()
        } else if active {
            tint.unwrap_or(theme::accent())
        } else if resp.hovered() {
            theme::text()
        } else {
            theme::muted()
        };
        self.icons.paint(ui.painter(), icon, r.center(), size, c);
        let label = tip.to_string();
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, on, &label));
        if tip.is_empty() { resp } else { resp.on_hover_text(tip) }
    }

    pub fn icon(&mut self, ui: &mut Ui, icon: &str, size: f32, color: Color32) -> Response {
        let (r, resp) = ui.allocate_exact_size(Vec2::splat(size + 2.0), Sense::hover());
        self.icons.paint(ui.painter(), icon, r.center(), size, color);
        resp
    }

    /// Cinq étoiles ; renvoie celle qui est cliquée.
    pub fn stars(&mut self, ui: &mut Ui, n: u8, size: f32, what: &str) -> Option<u8> {
        let mut out = None;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for k in 1..=5u8 {
                let (r, resp) = ui.allocate_exact_size(Vec2::splat(size + 4.0), Sense::click());
                let (icon, c) = if k <= n { ("sh-star-fill", theme::accent()) } else { ("star", if resp.hovered() { theme::text() } else { theme::disabled() }) };
                self.icons.paint(ui.painter(), icon, r.center(), size, c);
                let l = format!("{what} {k}");
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &l));
                if resp.clicked() {
                    out = Some(k);
                }
            }
        });
        out
    }
}

/// Pastille d'étiquette ; `None` : sans couleur.
pub fn label_dot(ui: &mut Ui, c: Option<shelfcraft_core::Label>, on: bool, size: f32) -> Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::splat(size + 6.0), Sense::click());
    let k = size / 2.0;
    let p = ui.painter();
    match c {
        Some(l) => {
            p.circle_filled(r.center(), k, theme::label(l));
        }
        None => {
            p.circle_stroke(r.center(), k - 0.5, Stroke::new(1.2, theme::faint()));
            let d = vec2(k, -k) * 0.6;
            p.line_segment([r.center() - d, r.center() + d], Stroke::new(1.2, theme::faint()));
        }
    }
    if on || resp.hovered() {
        p.circle_stroke(r.center(), k + 2.0, Stroke::new(1.5, if on { theme::text() } else { theme::outline() }));
    }
    let name = c.map_or(shelfcraft_core::tr("Sans couleur"), |l| l.name());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, name));
    resp.on_hover_text(name)
}

pub fn primary(ui: &mut Ui, label: &str) -> bool {
    ui.add(egui::Button::new(egui::RichText::new(label).color(theme::on_accent()).font(theme::semibold(13.0))).fill(theme::accent())).clicked()
}

pub fn section(ui: &mut Ui, title: &str) {
    ui.add_space(6.0);
    ui.label(egui::RichText::new(title).font(theme::semibold(13.0)).color(theme::text()));
    ui.add_space(2.0);
}

pub fn divider(ui: &mut Ui) {
    ui.add_space(6.0);
    let r = ui.available_rect_before_wrap();
    ui.painter().hline(r.x_range(), ui.cursor().min.y, Stroke::new(1.0, theme::divider()));
    ui.add_space(4.0);
}

pub fn faint(ui: &mut Ui, t: &str) {
    ui.label(egui::RichText::new(t).color(theme::faint()).size(12.0));
}

/// Texte d'une ligne dans un rectangle, tronqué avec « … ».
pub fn text_in(ui: &Ui, r: egui::Rect, t: &str, size: f32, color: Color32, align: Align2) {
    paint_text(ui.painter(), r, t, size, color, align);
}

pub fn paint_text(p: &egui::Painter, r: egui::Rect, t: &str, size: f32, color: Color32, align: Align2) {
    let mut job = egui::text::LayoutJob::single_section(t.into(), egui::TextFormat::simple(FontId::proportional(size), color));
    job.wrap = egui::text::TextWrapping { max_width: r.width().max(0.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    let g = p.layout_job(job);
    let pos = align.align_size_within_rect(g.size(), r).min;
    p.galley(pos2(pos.x.round(), pos.y), g, color);
}
