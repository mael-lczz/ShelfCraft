//! Barre de filtres : tout se combine.

use crate::app::App;
use crate::theme;
use crate::widgets::*;
use egui::{Button, ComboBox, Frame, Margin, Panel, RichText, TextEdit, Ui, vec2};
use shelfcraft_core::*;

/// Ajoute ou retire d'une liste.
fn flip<T: PartialEq>(v: &mut Vec<T>, x: T) {
    match v.iter().position(|y| *y == x) {
        Some(k) => drop(v.remove(k)),
        None => v.push(x),
    }
}

impl App {
    pub fn filter_bar(&mut self, ui: &mut Ui) {
        let before = self.filter.clone();
        let frame = Frame::new().fill(theme::panel()).inner_margin(Margin::symmetric(10, 5));
        Panel::top("filters").frame(frame).show_separator_line(false).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
                self.filter_marks(ui);
                self.filter_shot(ui, "bar");
                let hint = tr("Rechercher partout");
                let e = ui.add(TextEdit::singleline(&mut self.filter.query).id(egui::Id::unique("search")).hint_text(hint).desired_width(170.0)).on_hover_text(tr("Dans le nom, les mots-clés, le boîtier, l'objectif, le dossier et les collections. Tous les mots doivent y être."));
                if std::mem::take(&mut self.focus_search) {
                    e.request_focus();
                }
                if (e.has_focus() || e.lost_focus()) && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    self.filter.query.clear();
                    if let Some(s) = self.search_from.take() {
                        self.look_at(s);
                    }
                }
                if !self.filter.is_empty() || self.dates.iter().any(|d| !d.is_empty()) {
                    ui.add_space(4.0);
                    if self.icon_button(ui, "x", 13.0, false, tr("Effacer les filtres")).clicked() {
                        self.clear_filters();
                    }
                }
            });
        });
        if self.filter != before {
            self.stale = true;
            self.reveal = [true; 2];
        }
    }

    pub fn filter_marks(&mut self, ui: &mut Ui) {
        let (cmp, n) = self.filter.rating.unwrap_or_default();
        let on = self.filter.rating.is_some();
        let l = RichText::new(cmp.sign()).size(14.0).color(if on { theme::accent() } else { theme::muted() });
        let b = ui.add(Button::new(l).min_size(vec2(24.0, 22.0))).on_hover_text(tr("Note : au moins, exactement, au plus"));
        if b.clicked() {
            let next = Cmp::ALL[(Cmp::ALL.iter().position(|c| *c == cmp).unwrap_or(0) + 1) % 3];
            self.filter.rating = Some((next, n));
        }
        if let Some(k) = self.stars(ui, if on { n } else { 0 }, 14.0, tr("Filtrer : étoiles")) {
            // Cliquer la même étoile retire le filtre.
            self.filter.rating = if on && n == k { None } else { Some((cmp, k)) };
        }
        ui.add_space(6.0);
        for (f, icon, tint) in [(Flag::Pick, "sh-flag-fill", theme::accent()), (Flag::None, "sh-flag", theme::accent()), (Flag::Reject, "sh-reject", theme::bad())] {
            let on = self.filter.flags.contains(&f);
            if self.icon_button_in(ui, icon, vec2(24.0, 22.0), 14.0, on, Some(tint), &tf!("Filtrer : {nom}", nom = f.name().to_lowercase())).clicked() {
                flip(&mut self.filter.flags, f);
            }
        }
        ui.add_space(6.0);
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.x = 1.0;
            for l in Label::ALL.into_iter().map(Some).chain([None]) {
                if label_dot(ui, l, self.filter.labels.contains(&l), 13.0).clicked() {
                    flip(&mut self.filter.labels, l);
                }
            }
        });
        ui.add_space(6.0);
    }

    pub fn filter_shot(&mut self, ui: &mut Ui, salt: &str) {
        // Type de fichier : plusieurs choix possibles.
        let kinds: Vec<(Kind, usize)> = self.facets.kinds.values().copied().collect();
        let chosen: Vec<&str> = self.filter.kinds.iter().map(|k| k.name()).collect();
        let text = if chosen.is_empty() { tr("Type").into() } else { chosen.join(", ") };
        combo(ui, "kind", tr("Type"), &text, !chosen.is_empty(), 70.0, |ui| {
            for (k, n) in kinds {
                let mut on = self.filter.kinds.contains(&k);
                if ui.checkbox(&mut on, format!("{}  ({n})", k.name())).changed() {
                    flip(&mut self.filter.kinds, k);
                }
            }
        });
        let list = |m: &std::collections::BTreeMap<std::sync::Arc<str>, usize>| m.iter().map(|(k, n)| (k.to_string(), *n)).collect::<Vec<_>>();
        let (cameras, lenses) = (list(&self.facets.cameras), list(&self.facets.lenses));
        pick(ui, "camera", tr("Boîtier"), &mut self.filter.camera, &cameras, 96.0);
        pick(ui, "lens", tr("Objectif"), &mut self.filter.lens, &lenses, 110.0);
        let words: Vec<(String, usize)> = self.facets.keywords.iter().map(|(k, n)| (k.clone(), *n)).collect();
        pick(ui, "keyword", tr("Mot-clé"), &mut self.filter.keyword, &words, 90.0);
        // Dates : « 2026-12-13 » ou « 13/12/2026 », du premier au dernier jour compris.
        for k in 0..2 {
            let hint = if k == 0 { tr("Du") } else { tr("au") };
            let bad = !self.dates[k].trim().is_empty() && day(&self.dates[k]).is_none();
            let mut e = TextEdit::singleline(&mut self.dates[k]).id(egui::Id::unique(("date", salt, k))).hint_text(hint).desired_width(76.0);
            if bad {
                e = e.text_color(theme::bad());
            }
            let range = self.facets.days.map(|(a, b)| tf!("Photos du {début} au {fin}. Exemple : {exemple}", début = date::show(a, false), fin = date::show(b, false), exemple = date::show(b, false)));
            let r = ui.add(e);
            let r = if let Some(t) = range { r.on_hover_text(t) } else { r };
            if r.changed() {
                let d = day(&self.dates[k]);
                if k == 0 { self.filter.from = d } else { self.filter.to = d.map(|d| d + 86_399) }
            }
        }
    }
}

/// Début du jour écrit, dans les deux ordres.
pub fn day(s: &str) -> Option<i64> {
    let p: Vec<i64> = s.trim().split(['-', '/', '.', ' ']).map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let (y, m, d) = match p[..] {
        [y] if y > 1800 => (y, 1, 1),
        [y, m, d] if y > 1800 => (y, m, d),
        [d, m, y] if y > 1800 => (y, m, d),
        _ => return None,
    };
    ((1..=12).contains(&m) && (1..=31).contains(&d)).then(|| date::days(y, m, d) * 86_400)
}

fn combo(ui: &mut Ui, id: &str, title: &str, text: &str, on: bool, width: f32, add: impl FnOnce(&mut Ui)) {
    let t: String = if text.chars().count() > 20 { text.chars().take(19).chain(['…']).collect() } else { text.into() };
    let t = RichText::new(t).size(12.0).color(if on { theme::accent() } else { theme::muted() });
    let r = ComboBox::from_id_salt(id).width(width).selected_text(t).height(320.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show_ui(ui, add);
    r.response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, title));
}

fn pick(ui: &mut Ui, id: &str, title: &str, value: &mut Option<String>, list: &[(String, usize)], width: f32) {
    let shown = value.as_deref().map_or(title.to_string(), |v| v.replace('|', " › "));
    combo(ui, id, title, &shown, value.is_some(), width, |ui| {
        if ui.selectable_label(value.is_none(), tr("Tous")).clicked() {
            *value = None;
            ui.close();
        }
        for (v, n) in list {
            let depth = if id == "keyword" { v.matches('|').count() } else { 0 };
            let name = if depth > 0 { v.rsplit('|').next().unwrap_or(v) } else { v };
            let on = value.as_ref() == Some(v);
            if ui.selectable_label(on, format!("{}{name}  ({n})", "    ".repeat(depth))).clicked() {
                *value = if on { None } else { Some(v.clone()) };
                ui.close();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_dans_les_deux_ordres() {
        let d = Some(date::days(2026, 12, 13) * 86_400);
        assert_eq!((day("13/12/2026"), day(" 2026-12-13 "), day("13.12.2026")), (d, d, d));
        assert_eq!((day("13/12"), day("2026-13-01"), day("demain")), (None, None, None));
    }
}
