//! Grille et pellicule : seules les cases visibles existent.

use crate::app::{App, Mode};
use crate::commands::{self, Cmd, Entry};
use crate::theme;
use crate::widgets::paint_text;
use egui::{Align2, Color32, Mesh, Painter, Panel, Rect, ScrollArea, Sense, Shape, Stroke, Ui, pos2, vec2};
use shelfcraft_core::settings::XmpMode;
use shelfcraft_core::*;

/// Dessine une texture à l'endroit dans `r`.
pub fn paint_photo(p: &Painter, id: egui::TextureId, r: Rect, o: Orientation) {
    let mut m = Mesh::with_texture(id);
    for (u, v) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
        let (tu, tv) = o.source(u, v);
        m.vertices.push(egui::epaint::Vertex { pos: r.lerp_inside(vec2(u, v)), uv: pos2(tu, tv), color: Color32::WHITE });
    }
    m.indices.extend([0, 1, 2, 0, 2, 3]);
    p.add(Shape::mesh(m));
}

/// Le plus grand rectangle de proportions `w`:`h` au centre de `r`.
pub fn fit(r: Rect, w: f32, h: f32) -> Rect {
    let k = (r.width() / w.max(1.0)).min(r.height() / h.max(1.0));
    Rect::from_center_size(r.center(), vec2(w, h) * k)
}

/// Ce qu'une case montre.
pub struct Cell {
    pub id: PhotoId,
    name: String,
    print: u64,
    o: Orientation,
    size: (u32, u32),
    marks: Marks,
    ready: bool,
    missing: bool,
    offline: bool,
    error: bool,
    unsaved: bool,
    raw: bool,
}

impl App {
    fn cells(&self, range: std::ops::Range<usize>) -> Vec<Cell> {
        let lib = self.engine.library();
        // En écriture immédiate, l'attente ne dure qu'un instant : rien à signaler.
        let manual = self.settings.xmp == XmpMode::Manual;
        let Some(ids) = self.photos.get(range) else { return Vec::new() };
        ids.iter()
            .filter_map(|id| lib.get(*id))
            .map(|p| Cell { id: p.id, name: p.name.clone(), print: p.print, o: p.orientation(), size: p.upright(), marks: p.marks.clone(), ready: p.ready, missing: p.missing, offline: lib.is_offline(p), error: p.error.is_some(), unsaved: p.unsaved && manual || p.xmp_error.is_some(), raw: p.kind.is_raw() })
            .collect()
    }

    pub fn grid(&mut self, ui: &mut Ui) {
        let area = ui.available_rect_before_wrap();
        let width = area.width() - 12.0;
        let pad = 5.0;
        self.columns = ((width - pad) / self.settings.thumb).floor().max(1.0) as usize;
        let side = (width - pad) / self.columns as f32;
        let foot = if self.settings.overlays { 24.0 } else { 0.0 };
        let row = side * 0.8 + foot;
        let lines = self.photos.len().div_ceil(self.columns);
        self.rows = (area.height() / row).floor().max(1.0) as usize;
        let mut scroll = ScrollArea::vertical().id_salt("grid").auto_shrink([false, false]);
        let offset_id = egui::Id::unique("grid-offset");
        if std::mem::take(&mut self.reveal[0])
            && let Some(k) = self.active_place()
        {
            let now = ui.data(|d| d.get_temp::<f32>(offset_id)).unwrap_or(0.0);
            let top = (k / self.columns) as f32 * row;
            let h = area.height() - pad;
            if top < now || top + row > now + h {
                let to = if top < now { top } else { top + row - h };
                scroll = scroll.vertical_scroll_offset(to.max(0.0));
            }
        }
        let out = scroll.show_viewport(ui, |ui, view| {
            ui.set_height(lines as f32 * row + pad);
            ui.set_width(width);
            let first = (view.min.y / row).floor().max(0.0) as usize;
            let last = ((view.max.y / row).ceil().max(0.0) as usize).min(lines);
            let cells = self.cells(first * self.columns..(last * self.columns).min(self.photos.len()));
            // Les positions partent du haut de l'écran : à 100 000 photos, la précision d'un
            // décalage depuis le début de la liste ne suffirait plus.
            let top = ui.clip_rect().min.y;
            for (k, c) in cells.iter().enumerate() {
                let (line, col) = (first + k / self.columns, k % self.columns);
                let y = top + (line as f64 * row as f64 - view.min.y as f64) as f32 + pad;
                let r = Rect::from_min_size(pos2(area.min.x + pad + col as f32 * side, y), vec2(side - pad, row - pad));
                self.cell(ui, r, c, foot);
            }
            // Une ligne d'avance de chaque côté.
            let near = first.saturating_sub(2) * self.columns..((last + 2) * self.columns).min(self.photos.len());
            for c in self.cells(near) {
                self.want_thumb(&c);
            }
        });
        ui.data_mut(|d| d.insert_temp(offset_id, out.state.clamped_offset().y));
    }

    fn want_thumb(&mut self, c: &Cell) {
        self.visible.insert(c.id);
        if !self.textures.thumb(c.id, c.print).1 && !c.missing && !self.want_thumbs.contains(&c.id) && (c.ready || !c.offline) {
            self.want_thumbs.push(c.id);
        }
    }

    fn cell(&mut self, ui: &mut Ui, r: Rect, c: &Cell, foot: f32) {
        self.want_thumb(c);
        let resp = ui.interact(r, egui::Id::unique(("cell", c.id, foot > 0.0)), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Image, true, self.selected.contains(&c.id), &c.name));
        let (sel, active) = (self.selected.contains(&c.id), self.active == Some(c.id));
        let p = ui.painter();
        let bg = if active { theme::hover() } else if sel { theme::selected() } else { theme::panel() };
        p.rect_filled(r, 4.0, bg);
        let inner = Rect::from_min_max(r.min, pos2(r.max.x, r.max.y - foot)).shrink(5.0);
        self.picture(p, inner, c);
        if sel {
            p.rect_stroke(r, 4.0, Stroke::new(if active { 2.0 } else { 1.2 }, theme::accent()), egui::StrokeKind::Inside);
        } else if resp.hovered() {
            p.rect_stroke(r, 4.0, Stroke::new(1.0, theme::outline()), egui::StrokeKind::Inside);
        }
        if self.settings.overlays || foot > 0.0 {
            self.badges(p, inner, c);
        }
        if foot > 0.0 {
            self.footer(p, Rect::from_min_max(pos2(r.min.x, r.max.y - foot), r.max).shrink2(vec2(7.0, 0.0)), c);
        }
        if resp.clicked() {
            self.click(c.id, ui.input(|i| i.modifiers));
        }
        if resp.double_clicked() {
            self.select_only(c.id);
            self.open_loupe();
        }
        if resp.secondary_clicked() && !self.selected.contains(&c.id) {
            self.select_only(c.id);
        }
        resp.context_menu(|ui| self.photo_menu(ui));
    }

    /// La vignette, ou ce qui la remplace.
    fn picture(&mut self, p: &Painter, r: Rect, c: &Cell) {
        let (tex, _) = self.textures.thumb(c.id, c.print);
        if let Some(t) = tex {
            let (w, h) = if c.o.swaps() { (t.h, t.w) } else { (t.w, t.h) };
            let f = fit(r, w as f32, h as f32);
            paint_photo(p, t.id(), f, c.o);
            if c.marks.flag == Flag::Reject {
                p.rect_filled(f, 0.0, theme::panel().gamma_multiply(0.6));
            }
            if c.offline || c.missing {
                p.rect_filled(f, 0.0, theme::panel().gamma_multiply(0.45));
            }
            return;
        }
        // Emplacement aux bonnes proportions, pour que rien ne bouge à l'arrivée de l'image.
        let (w, h) = if c.size.0 > 0 { (c.size.0 as f32, c.size.1 as f32) } else { (3.0, 2.0) };
        let f = fit(r, w, h);
        p.rect_filled(f, 2.0, theme::canvas());
        let failed = c.error || c.missing || self.textures.error(c.id).is_some();
        if failed || c.offline {
            let s = (f.width().min(f.height()) * 0.36).clamp(10.0, 40.0);
            self.icons.paint(p, if c.missing { "sh-missing" } else { "image" }, f.center(), s, theme::disabled());
        }
    }

    fn badges(&mut self, p: &Painter, r: Rect, c: &Cell) {
        let small = r.width() < 70.0;
        let s = if small { 11.0 } else { 14.0 };
        let at = r.left_top() + vec2(s * 0.5 + 1.0, s * 0.5 + 1.0);
        let chip = |p: &Painter, at| p.circle_filled(at, s * 0.72, Color32::from_black_alpha(150));
        match c.marks.flag {
            Flag::Pick => {
                chip(p, at);
                self.icons.paint(p, "sh-flag-fill", at, s * 0.8, Color32::WHITE);
            }
            Flag::Reject => {
                chip(p, at);
                self.icons.paint(p, "sh-reject", at, s * 0.8, theme::REJECT);
            }
            Flag::None => {}
        }
        let mut at = r.right_top() + vec2(-s * 0.5 - 1.0, s * 0.5 + 1.0);
        for (on, icon, color) in [(c.missing, "sh-missing", theme::warn()), (c.offline, "sh-plug-off", Color32::WHITE), (c.error, "sc-warn", theme::warn())] {
            if on {
                chip(p, at);
                self.icons.paint(p, icon, at, s * 0.85, color);
                at.x -= s * 1.5;
            }
        }
    }

    fn footer(&mut self, p: &Painter, r: Rect, c: &Cell) {
        let mut x = r.min.x;
        if let Some(l) = c.marks.label {
            p.circle_filled(pos2(x + 5.0, r.center().y - 1.0), 5.0, theme::label(l));
            x += 15.0;
        }
        for _ in 0..c.marks.rating {
            self.icons.paint(p, "sh-star-fill", pos2(x + 5.0, r.center().y - 1.0), 10.0, theme::accent());
            x += 10.5;
        }
        let name = Rect::from_min_max(pos2(x + if x > r.min.x { 5.0 } else { 0.0 }, r.min.y - 2.0), r.max);
        let t = format!("{}{}", c.name, if c.unsaved { " •" } else { "" });
        let align = if x > r.min.x { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER };
        if name.width() > 24.0 {
            paint_text(p, name, &t, 11.0, if c.raw { theme::muted() } else { theme::faint() }, align);
        }
    }

    pub fn filmstrip(&mut self, ui: &mut Ui) {
        let frame = egui::Frame::new().fill(theme::background()).inner_margin(egui::Margin::symmetric(4, 4));
        Panel::bottom("filmstrip").exact_size(96.0).frame(frame).show_separator_line(false).show(ui, |ui| {
            let area = ui.available_rect_before_wrap();
            let (w, h) = (108.0, 78.0);
            // La molette verticale fait aussi défiler la pellicule.
            ui.style_mut().always_scroll_the_only_direction = true;
            let mut scroll = ScrollArea::horizontal().id_salt("strip").auto_shrink([false, false]);
            if std::mem::take(&mut self.reveal[1])
                && let Some(k) = self.active_place()
            {
                scroll = scroll.horizontal_scroll_offset((k as f32 * w - area.width() / 2.0 + w / 2.0).max(0.0));
            }
            scroll.show_viewport(ui, |ui, view| {
                ui.set_width(self.photos.len() as f32 * w);
                ui.set_height(h);
                let first = (view.min.x / w).floor().max(0.0) as usize;
                let last = ((view.max.x / w).ceil().max(0.0) as usize).min(self.photos.len());
                let left = ui.clip_rect().min.x;
                for (k, c) in self.cells(first..last).iter().enumerate() {
                    let x = left + ((first + k) as f64 * w as f64 - view.min.x as f64) as f32;
                    self.cell(ui, Rect::from_min_size(pos2(x, area.min.y), vec2(w - 4.0, h)), c, 0.0);
                }
                for c in self.cells(last..(last + 6).min(self.photos.len())) {
                    self.want_thumb(&c);
                }
            });
        });
    }

    pub fn photo_menu(&mut self, ui: &mut Ui) {
        ui.set_min_width(210.0);
        let i = |cmd: Cmd| Entry::Item { label: commands::label(&cmd), cmd, checked: None };
        let mut list = vec![i(Cmd::Flag(Flag::Pick)), i(Cmd::Flag(Flag::Reject)), i(Cmd::Flag(Flag::None)), Entry::Sep];
        list.push(Entry::Sub(tr("Note").into(), (0..=5).rev().map(|n| i(Cmd::Rating(n))).collect()));
        list.push(Entry::Sub(tr("Couleur").into(), Label::ALL.into_iter().map(Some).chain([None]).map(|l| i(Cmd::Label(l))).collect()));
        list.extend([Entry::Sep, i(Cmd::RotateLeft), i(Cmd::RotateRight), Entry::Sep, i(Cmd::Keywords), Entry::Sep]);
        list.push(i(if self.mode == Mode::Grid { Cmd::Loupe } else { Cmd::Grid }));
        let online = self.active.is_some_and(|a| self.engine.path(a).is_some());
        let mut run = None;
        crate::panels::menu_entries(ui, &list, &mut run);
        if ui.add_enabled(online, egui::Button::new(commands::label(&Cmd::Reveal)).shortcut_text(commands::shortcut_text(&Cmd::Reveal))).clicked() {
            run = Some(Cmd::Reveal);
            ui.close();
        }
        if let Some(c) = run {
            self.run(&ui.ctx().clone(), c);
        }
    }
}
