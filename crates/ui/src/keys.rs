//! Page « Raccourcis » des paramètres.

use crate::app::App;
use crate::commands;
use crate::theme;
use crate::widgets::*;
use egui::{Event, Key, KeyboardShortcut, RichText, Ui, vec2};
use shelfcraft_core::{keywords::fold, tf, tr};

impl App {
    pub fn settings_keys(&mut self, ui: &mut Ui) {
        self.listen(ui.ctx());
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.keys_query).id(egui::Id::unique("keys-search")).hint_text(tr("Rechercher une commande")).desired_width(220.0));
            let any = !self.settings.shortcuts.is_empty();
            if ui.add_enabled(any, egui::Button::new(tr("Tout rétablir"))).clicked() {
                self.settings.shortcuts.clear();
                self.recording = None;
                self.keep_shortcuts();
            }
        });
        faint(ui, tr("Clique sur un raccourci, puis appuie sur les touches. Échap annule, Retour arrière retire le raccourci."));
        ui.add_space(4.0);
        let q = fold(&self.keys_query);
        for c in commands::bindable() {
            let name = commands::label(&c).trim_end_matches('…').to_string();
            let text = commands::shortcut(&c).map(|s| commands::keys_text(&s)).unwrap_or_default();
            if !q.split_whitespace().all(|w| fold(&name).contains(w) || fold(&text).contains(w)) {
                continue;
            }
            let id = commands::id(&c);
            let custom = self.settings.shortcuts.contains_key(&id);
            let recording = self.recording.as_ref() == Some(&c);
            ui.horizontal(|ui| {
                let w = ui.available_width();
                let (r, _) = ui.allocate_exact_size(vec2(w - 210.0, 22.0), egui::Sense::hover());
                text_in(ui, r, &name, 13.0, theme::text(), egui::Align2::LEFT_CENTER);
                let shown = if recording { tr("Appuie sur les touches…").to_string() } else if text.is_empty() { "—".into() } else { text.clone() };
                let color = if recording || custom { theme::accent() } else { theme::text() };
                let b = ui.add(egui::Button::new(RichText::new(shown).color(color)).selected(recording).min_size(vec2(160.0, 22.0)));
                let l = tf!("Raccourci : {nom}", nom = name);
                b.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &l));
                if b.clicked() {
                    self.recording = if recording { None } else { Some(c.clone()) };
                    ui.memory_mut(|m| m.stop_text_input());
                }
                if custom && self.icon_button(ui, "undo-2", 12.0, false, tr("Rétablir")).clicked() {
                    self.settings.shortcuts.remove(&id);
                    // L'ancien raccourci peut avoir été pris entre-temps.
                    if let Some(s) = commands::default_shortcut(&c)
                        && let Some(o) = commands::owner(&s, &c)
                    {
                        self.settings.shortcuts.insert(commands::id(&o), String::new());
                    }
                    self.keep_shortcuts();
                }
            });
        }
        divider(ui);
        for (n, k) in [(tr("Photo précédente ou suivante"), tr("Flèches")), (tr("Première, dernière"), tr("Début, Fin")), (tr("Ouvrir la photo, puis zoomer"), tr("Espace ou Entrée")), (tr("Zoom libre"), tr("Pincement, ⌘ + molette"))] {
            faint(ui, &format!("{n} : {k}"));
        }
        faint(ui, tr("Les chiffres et ⌘[ ⌘] suivent la place des touches : sur un clavier AZERTY, pas besoin de Maj pour les chiffres, et ⌘[ ⌘] sont les deux touches à droite du P."));
    }

    fn keep_shortcuts(&mut self) {
        commands::set_custom(&self.settings.shortcuts);
        if let Err(e) = self.settings.save() {
            self.error(tr("Enregistrement impossible"), e);
        }
    }

    /// Touches pressées pendant l'attente d'un raccourci.
    fn listen(&mut self, ctx: &egui::Context) {
        if self.recording.is_none() {
            return;
        }
        let events = ctx.input(|i| i.events.clone());
        for e in events {
            match e {
                Event::Key { key: Key::Escape, pressed: true, .. } => self.recording = None,
                Event::Key { key: Key::Backspace | Key::Delete, pressed: true, modifiers, .. } if modifiers.is_none() => {
                    if let Some(c) = self.recording.take() {
                        self.settings.shortcuts.insert(commands::id(&c), String::new());
                        self.keep_shortcuts();
                    }
                }
                Event::Key { key, physical_key, pressed: true, modifiers, .. } => {
                    let key = commands::place(key, physical_key);
                    let m = egui::Modifiers { alt: modifiers.alt, shift: modifiers.shift, command: modifiers.command, ..Default::default() };
                    self.record(KeyboardShortcut::new(m, key));
                }
                Event::Copy | Event::Cut | Event::Paste(_) | Event::PasteImage(_) => self.toast(tr("Copier, couper et coller gardent leurs raccourcis.")),
                _ => {}
            }
        }
        // Rien de ces touches ne doit atteindre le reste de la fenêtre.
        ctx.input_mut(|i| i.events.retain(|e| !matches!(e, Event::Key { .. } | Event::Text(_))));
    }

    /// Donne ce raccourci à la commande en attente ; celle qui l'avait le perd.
    pub fn record(&mut self, s: KeyboardShortcut) {
        let Some(c) = self.recording.clone() else { return };
        if commands::reserved(&s) {
            return self.toast(tf!("{touches} est réservé.", touches = commands::keys_text(&s)));
        }
        self.recording = None;
        if let Some(o) = commands::owner(&s, &c) {
            self.settings.shortcuts.insert(commands::id(&o), String::new());
            self.toast(tf!("{touches} n'est plus le raccourci de « {nom} ».", touches = commands::keys_text(&s), nom = commands::label(&o)));
        }
        let id = commands::id(&c);
        if commands::default_shortcut(&c) == Some(s) {
            self.settings.shortcuts.remove(&id);
        } else {
            self.settings.shortcuts.insert(id, commands::write_shortcut(&s));
        }
        self.keep_shortcuts();
    }
}
