//! Comparaison (deux photos, zoom lié) et ensemble (toutes les photos choisies à l'écran).

use crate::app::{App, Mode};
use crate::grid::{fit, paint_photo};
use crate::loupe::Zoom;
use crate::theme;
use crate::widgets::paint_text;
use egui::{Align2, Color32, Rect, Sense, Stroke, Ui, pos2, vec2};
use shelfcraft_core::*;

/// Ce que compare la vue Comparaison.
#[derive(Default)]
pub struct Compare {
    /// Sélection, puis candidate.
    pub pair: [PhotoId; 2],
    /// Les candidates possibles, si plus de deux photos étaient choisies ; sinon, toutes.
    among: Vec<PhotoId>,
    /// Place de la candidate, pour prendre la suivante si elle disparaît.
    at: usize,
    /// Zooms séparés.
    pub free: bool,
    pub zoom: Zoom,
}

impl App {
    // --- Comparaison -----------------------------------------------------------------------------

    pub fn open_compare(&mut self) {
        let Some(a) = self.active else { return };
        let list = self.chosen();
        self.compare.among = if list.len() > 2 { list.clone() } else { Vec::new() };
        let all = self.candidates();
        let other = if list.len() == 2 { list.into_iter().find(|i| *i != a) } else { neighbour(&all, a, a, 1) };
        let Some(b) = other else { return self.toast(tr("Il faut au moins deux photos à comparer.")) };
        self.mode = Mode::Compare;
        self.zoom = Zoom::default();
        self.compare.zoom = Zoom::default();
        self.set_pair([a, b], 1);
    }

    fn candidates(&self) -> Vec<PhotoId> {
        if self.compare.among.is_empty() { self.photos.clone() } else { self.compare.among.clone() }
    }

    /// `focus` : celle qui reçoit les notes.
    fn set_pair(&mut self, pair: [PhotoId; 2], focus: usize) {
        self.compare.pair = pair;
        self.active = Some(pair[focus]);
        self.anchor = self.active;
        self.selected = pair.into_iter().collect();
        self.reveal[1] = true;
    }

    /// Candidate suivante ou précédente.
    pub fn next_candidate(&mut self, by: isize) {
        let [a, b] = self.compare.pair;
        match neighbour(&self.candidates(), b, a, by) {
            Some(n) => {
                self.heading = by.signum();
                self.set_pair([a, n], 1);
            }
            None => self.toast(if by > 0 { tr("Dernière photo.") } else { tr("Première photo.") }),
        }
    }
    pub fn set_candidate(&mut self, id: PhotoId) {
        let [a, _] = self.compare.pair;
        if id == a {
            self.set_pair(self.compare.pair, 0);
        } else {
            self.set_pair([a, id], 1);
        }
    }
    pub fn swap_pair(&mut self) {
        let [a, b] = self.compare.pair;
        self.set_pair([b, a], 1);
    }
    /// La candidate devient la sélection ; la suivante prend sa place.
    pub fn promote(&mut self) {
        let [a, b] = self.compare.pair;
        let all = self.candidates();
        let next = neighbour(&all, b, b, 1).filter(|n| *n != a).or_else(|| neighbour(&all, b, a, 1)).unwrap_or(a);
        self.set_pair([b, next], 1);
    }

    /// Une photo a pu sortir du filtre. `false` : il n'y a plus rien à comparer.
    fn mend_pair(&mut self) -> bool {
        let place = &self.place;
        let here = |i: &PhotoId| place.contains_key(i);
        self.compare.among.retain(here);
        let all = self.candidates();
        let [a, b] = self.compare.pair;
        if here(&a) && here(&b) {
            self.compare.at = all.iter().position(|i| *i == b).unwrap_or(self.compare.at);
            return true;
        }
        let at = |k: usize, but: Option<PhotoId>| all.iter().skip(k).chain(all[..k.min(all.len())].iter().rev()).copied().find(|i| Some(*i) != but);
        let a = if here(&a) { Some(a) } else if here(&b) { Some(b) } else { at(self.compare.at, None) };
        let next = at(self.compare.at, a);
        let (Some(a), Some(b)) = (a, next) else {
            self.mode = Mode::Loupe;
            return false;
        };
        self.set_pair([a, b], 1);
        true
    }

    pub fn compare_view(&mut self, ui: &mut Ui) {
        if !self.mend_pair() {
            return self.loupe(ui);
        }
        let whole = ui.available_rect_before_wrap();
        let foot = 38.0;
        let area = Rect::from_min_max(whole.min, pos2(whole.max.x, whole.max.y - foot));
        let mid = area.center().x;
        let halves = [Rect::from_min_max(area.min, pos2(mid - 1.0, area.max.y)), Rect::from_min_max(pos2(mid + 1.0, area.min.y), area.max)];
        let pair = self.compare.pair;
        // Celle qu'on manipule d'abord : l'autre la suit dans la même image.
        let over = ui.input(|i| i.pointer.latest_pos()).is_some_and(|p| p.x > mid) as usize;
        for k in [over, 1 - over] {
            let own = self.compare.free && k == 1;
            let mut z = if own { self.compare.zoom } else { self.zoom };
            let before = z;
            let pressed = self.photo_view(ui, halves[k], pair[k], &mut z);
            if own {
                self.compare.zoom = z;
            } else if self.compare.free || k == over && z != before {
                self.zoom = z;
            }
            if pressed && self.active != Some(pair[k]) {
                self.active = Some(pair[k]);
            }
        }
        for k in 0..2 {
            let r = halves[k].shrink(1.0);
            if self.active == Some(pair[k]) {
                ui.painter().rect_stroke(r, 0.0, Stroke::new(2.0, theme::accent()), egui::StrokeKind::Inside);
            }
            self.overlay(ui, r, pair[k], Some(if k == 0 { tr("Sélection") } else { tr("Candidate") }));
        }
        self.preload_candidates(halves[1], ui.ctx().pixels_per_point());
        self.compare_bar(ui, Rect::from_min_max(pos2(whole.min.x, whole.max.y - foot), whole.max));
    }

    fn preload_candidates(&mut self, r: Rect, ppp: f32) {
        let all = self.candidates();
        let [a, b] = self.compare.pair;
        let mut at = b;
        let side = self.side(r, ppp);
        for _ in 0..2 {
            let Some(n) = neighbour(&all, at, a, self.heading) else { return };
            self.want_large(n, side);
            at = n;
        }
    }

    fn compare_bar(&mut self, ui: &mut Ui, r: Rect) {
        ui.painter().rect_filled(r, 0.0, theme::panel());
        ui.scope_builder(egui::UiBuilder::new().max_rect(r.shrink2(vec2(10.0, 0.0))).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
            if self.icon_button(ui, "sh-swap", 15.0, false, &format!("{}  (↓)", tr("Échanger"))).clicked() {
                self.swap_pair();
            }
            if self.icon_button(ui, "sh-promote", 15.0, false, &format!("{}  (↑)", tr("Garder la candidate comme sélection"))).clicked() {
                self.promote();
            }
            if self.icon_button(ui, "sh-link", 15.0, !self.compare.free, tr("Lier les zooms")).clicked() {
                self.compare.free ^= true;
                self.compare.zoom = self.zoom;
            }
            ui.add_space(8.0);
            for (icon, by, tip) in [("chevron-left", -1, tr("Candidate précédente")), ("chevron-right", 1, tr("Candidate suivante"))] {
                if self.icon_button(ui, icon, 14.0, false, tip).clicked() {
                    self.next_candidate(by);
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(tr("Terminé")).clicked() {
                    // La sélection reste choisie, prête pour la suite.
                    let a = self.compare.pair[0];
                    self.select_only(a);
                    self.mode = Mode::Grid;
                    self.reveal = [true; 2];
                }
            });
        });
    }

    // --- Ensemble --------------------------------------------------------------------------------

    pub fn open_survey(&mut self) {
        if self.active.is_none() {
            return;
        }
        if self.selected.len() < 2 {
            self.toast(tr("Choisis plusieurs photos pour les voir ensemble."));
        }
        self.mode = Mode::Survey;
        self.reveal[1] = true;
    }

    /// Photo suivante parmi celles à l'écran.
    pub fn survey_step(&mut self, by: isize) {
        let list = self.chosen();
        let k = list.iter().position(|i| Some(*i) == self.active).unwrap_or(0) as isize;
        if let Some(id) = list.get((k + by).rem_euclid(list.len().max(1) as isize) as usize) {
            self.active = Some(*id);
            self.reveal[1] = true;
        }
    }

    pub fn survey_view(&mut self, ui: &mut Ui) {
        let area = ui.available_rect_before_wrap().shrink(6.0);
        let list = self.chosen();
        let sizes: Vec<(f32, f32)> = {
            let lib = self.engine.library();
            list.iter().map(|i| lib.get(*i).map(|p| p.upright()).filter(|s| s.0 > 0).map_or((3.0, 2.0), |s| (s.0 as f32, s.1 as f32))).collect()
        };
        let foot = if self.settings.info > 0 { 22.0 } else { 0.0 };
        let cols = columns(&sizes, area, foot);
        let rows = list.len().div_ceil(cols).max(1);
        let ppp = ui.ctx().pixels_per_point();
        let mut gone = None;
        for (k, id) in list.iter().enumerate() {
            let line = k / cols;
            // La dernière ligne, plus courte, est centrée.
            let in_row = if line + 1 == rows { list.len() - line * cols } else { cols };
            let (w, h) = (area.width() / cols as f32, area.height() / rows as f32);
            let x = area.min.x + (area.width() - in_row as f32 * w) / 2.0 + (k % cols) as f32 * w;
            let cell = Rect::from_min_size(pos2(x, area.min.y + line as f32 * h), vec2(w, h)).shrink(4.0);
            let inner = Rect::from_min_max(cell.min, pos2(cell.max.x, cell.max.y - foot));
            let resp = ui.interact(cell, egui::Id::unique(("survey", *id)), Sense::click());
            let name = self.engine.library().get(*id).map(|p| p.name.clone()).unwrap_or_default();
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Image, true, self.active == Some(*id), &name));
            let shown = self.still(ui, inner, *id, ppp, sizes[k]);
            if self.active == Some(*id) {
                ui.painter().rect_stroke(shown.expand(2.0), 2.0, Stroke::new(2.0, theme::accent()), egui::StrokeKind::Outside);
            }
            if foot > 0.0 {
                paint_text(ui.painter(), Rect::from_min_max(pos2(cell.min.x, cell.max.y - foot), cell.max), &name, 11.5, theme::faint(), Align2::CENTER_CENTER);
            }
            self.marks_badge(ui, shown, *id);
            if list.len() > 1 && (resp.hovered() || resp.contains_pointer()) {
                let at = Rect::from_center_size(shown.right_top() + vec2(-16.0, 16.0), vec2(24.0, 24.0));
                let tip = tf!("Retirer {nom} de l'ensemble", nom = name);
                let b = ui.interact(at, egui::Id::unique(("survey-x", *id)), Sense::click());
                b.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &tip));
                ui.painter().circle_filled(at.center(), 12.0, Color32::from_black_alpha(if b.hovered() { 220 } else { 150 }));
                self.icons.paint(ui.painter(), "x", at.center(), 13.0, Color32::WHITE);
                if b.on_hover_text(tip).clicked() {
                    gone = Some(*id);
                    continue;
                }
            }
            if resp.clicked() {
                self.active = Some(*id);
            }
            if resp.double_clicked() {
                self.select_only(*id);
                self.open_loupe();
            }
        }
        if let Some(id) = gone {
            self.selected.remove(&id);
            if self.active == Some(id) {
                self.active = list.iter().position(|i| *i == id).and_then(|k| list.get(k + 1).or(list.get(k.wrapping_sub(1)))).copied();
            }
        }
    }

    /// Une photo ajustée, sans geste. Renvoie l'endroit où elle est dessinée.
    fn still(&mut self, ui: &Ui, r: Rect, id: PhotoId, ppp: f32, size: (f32, f32)) -> Rect {
        let f = fit(r, size.0, size.1);
        let lib = self.engine.library();
        let Some((print, o, missing)) = lib.get(id).map(|p| (p.print, p.orientation(), p.missing)) else { return f };
        drop(lib);
        self.visible.insert(id);
        if !self.textures.thumb(id, print).1 && !missing {
            self.want_thumbs.push(id);
        }
        // Une vignette suffit aux petites cases.
        if f.width().max(f.height()) * ppp > 560.0 {
            self.want_large(id, self.side(f, ppp));
        }
        match self.textures.large.get(&id).or_else(|| self.textures.thumbs.get(&id)) {
            Some(t) => {
                let (w, h) = if o.swaps() { (t.h, t.w) } else { (t.w, t.h) };
                let f = fit(r, w as f32, h as f32);
                paint_photo(ui.painter(), t.id(), f, o);
                f
            }
            None => {
                ui.painter().rect_filled(f, 2.0, theme::panel());
                self.icons.paint(ui.painter(), if missing { "sh-missing" } else { "image" }, f.center(), 30.0, theme::disabled());
                f
            }
        }
    }
}

/// Photo voisine dans la liste, en sautant `but`.
fn neighbour(list: &[PhotoId], from: PhotoId, but: PhotoId, by: isize) -> Option<PhotoId> {
    let mut k = list.iter().position(|i| *i == from)? as isize;
    loop {
        k += by.signum();
        let id = *list.get(usize::try_from(k).ok()?)?;
        if id != but && id != from {
            return Some(id);
        }
    }
}

/// Nombre de colonnes qui montre les photos le plus grand possible.
fn columns(sizes: &[(f32, f32)], area: Rect, foot: f32) -> usize {
    let n = sizes.len().max(1);
    let shown = |cols: usize| -> f32 {
        let r = Rect::from_min_size(area.min, vec2(area.width() / cols as f32 - 8.0, (area.height() / n.div_ceil(cols) as f32 - 8.0 - foot).max(1.0)));
        sizes.iter().map(|s| fit(r, s.0, s.1).area()).sum()
    };
    (1..=n).max_by(|a, b| shown(*a).total_cmp(&shown(*b))).unwrap_or(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voisines_et_colonnes() {
        assert_eq!(neighbour(&[1, 2, 3], 1, 2, 1), Some(3));
        assert_eq!(neighbour(&[1, 2, 3], 3, 2, -1), Some(1));
        assert_eq!(neighbour(&[1, 2, 3], 2, 3, 1), None);
        let wide = Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, 700.0));
        assert_eq!(columns(&[(3.0, 2.0); 4], wide, 0.0), 2);
        assert_eq!(columns(&[(2.0, 3.0); 3], wide, 0.0), 3);
        assert_eq!(columns(&[], wide, 0.0), 1);
    }
}
