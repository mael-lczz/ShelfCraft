//! Espace « Cadres » : l'aperçu en direct au centre, les réglages à droite. L'aperçu est peint par le
//! même moteur que le fichier exporté.

use crate::app::{App, Mode};
use crate::dialogs::Dialog;
use crate::docks::Pane;
use crate::grid::fit;
use crate::import::warn;
use crate::sort::label;
use crate::theme;
use crate::widgets::*;
use egui::{Align as Side, Align2, Color32, ColorImage, ComboBox, Frame as Box2, Layout, Margin, Panel, Popup, Rect, RichText, ScrollArea, Slider, Stroke, TextEdit, TextureHandle, TextureOptions, Ui, pos2, vec2};
use shelfcraft_core::frame::*;
use shelfcraft_core::*;
use shelfcraft_engine::{FrameAsk, FrameJob, FrameLater, Phase};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

/// État de l'espace « Cadres ». Le réglage lui-même est dans `settings.frame`.
#[derive(Default)]
pub struct Desk {
    later: FrameLater,
    /// Aperçu sur la carte graphique, et son numéro.
    tex: Option<(u64, TextureHandle)>,
    /// Reprendre la prise de vue du RAW.
    pub borrow: bool,
    open: Option<usize>,
    font_query: String,
    phase: Option<Phase>,
    /// Dernière image écrite, à montrer dans le Finder.
    last: Option<(usize, PathBuf)>,
    /// Nom d'appareil en cours de saisie : nom du fichier, nom choisi.
    camera: Option<(String, String)>,
    extras_rev: u64,
}

impl Desk {
    #[cfg(test)]
    pub fn busy(&self) -> bool {
        self.later.busy()
    }
}

/// Préréglage à nommer.
pub struct Naming {
    pub name: String,
    /// Renommer celui-ci, au lieu d'en créer un.
    pub old: Option<String>,
}

fn slider(ui: &mut Ui, name: &str, v: &mut f32, range: std::ops::RangeInclusive<f32>, unit: &str) {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(vec2(96.0, 22.0), Layout::left_to_right(Side::Center), |ui| {
            ui.set_min_width(96.0);
            ui.label(RichText::new(name).size(12.5));
        });
        ui.spacing_mut().slider_width = (ui.available_width() - 74.0).max(60.0);
        label(ui.add(Slider::new(v, range).suffix(unit).max_decimals(1)), egui::Role::Slider, name);
    });
}

fn pick<T: PartialEq + Copy>(ui: &mut Ui, id: &str, name: &str, v: &mut T, all: &[T], text: impl Fn(T) -> String) {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(vec2(96.0, 22.0), Layout::left_to_right(Side::Center), |ui| {
            ui.set_min_width(96.0);
            ui.label(RichText::new(name).size(12.5));
        });
        let r = ComboBox::from_id_salt(id).width(ui.available_width() - 4.0).truncate().selected_text(text(*v)).show_ui(ui, |ui| {
            for x in all {
                ui.selectable_value(v, *x, text(*x));
            }
        });
        label(r.response, egui::Role::ComboBox, name);
    });
}

fn field(ui: &mut Ui, name: &str, v: &mut String, hint: &str) {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(vec2(96.0, 22.0), Layout::left_to_right(Side::Center), |ui| {
            ui.set_min_width(96.0);
            ui.label(RichText::new(name).size(12.5));
        });
        label(ui.add(TextEdit::singleline(v).hint_text(hint).desired_width(f32::INFINITY)), egui::Role::TextInput, name);
    });
}

fn color(ui: &mut Ui, name: &str, c: &mut Rgb) {
    label(ui.color_edit_button_srgb(&mut c.0), egui::Role::ColorWell, name);
}

fn swatch(m: Model) -> (Color32, bool) {
    match m {
        Model::BandDark => (Color32::from_rgb(17, 17, 17), false),
        Model::Over => (Color32::from_rgb(0x6f, 0x86, 0x98), true),
        _ => (Color32::WHITE, false),
    }
}

impl App {
    /// Entre dans l'espace « Cadres ».
    pub fn open_frames(&mut self) {
        if self.photos.is_empty() {
            return self.toast(tr("Choisis d'abord des photos."));
        }
        let k = crate::docks::BUILTIN.iter().position(|b| b.0 == "frames").unwrap_or(0);
        if self.space_index() != Some(k) {
            self.choose_space(k);
        }
        self.mode = Mode::Frames;
        self.show_pane(Pane::Frame);
        for e in self.engine.broken_frames() {
            self.error(tr("Un préréglage de cadre est illisible"), tf!("Il est laissé tel quel.\n\n{e}", e = e));
        }
    }

    /// Le réglage en cours est gardé d'un lancement à l'autre.
    pub fn keep_frame(&mut self) {
        let _ = self.settings.save();
    }

    /// Le préréglage choisi, tel qu'il est enregistré ou fourni.
    fn frame_origin(&self) -> Option<Frame> {
        let name = &self.settings.frame_preset;
        self.engine.frame_preset(name).or_else(|| Model::ALL.into_iter().map(model).find(|m| m.name == *name))
    }

    fn use_frame(&mut self, f: Frame) {
        self.settings.frame_preset = f.name.clone();
        // La sortie est un choix à part : un modèle fourni ne la change pas.
        let own = self.engine.frame_preset(&f.name).is_some();
        let output = if own { f.output.clone() } else { self.settings.frame.output.clone() };
        let old = &self.settings.frame;
        let texts = (old.author.clone(), old.place.clone(), old.words.clone());
        let mut f = Frame { output, ..f };
        if !own {
            (f.author, f.place, f.words) = texts;
        }
        f.lines.iter_mut().for_each(|l| l.text = localize(&l.text));
        self.settings.frame = f;
        self.frames.open = None;
        self.keep_settings();
    }

    // --- Aperçu ------------------------------------------------------------------------------------

    pub fn frames_view(&mut self, ui: &mut Ui) {
        let Some(id) = self.active else { return };
        self.frames_bar(ui);
        let area = ui.available_rect_before_wrap();
        let ppp = ui.ctx().pixels_per_point();
        let twin = self.engine.library().raw_twin(id);
        let bare = self.engine.library().get(id).is_some_and(|p| p.ready && Facts::bare(&p.shot));
        let mut top = area.min.y;
        if bare {
            let r = Rect::from_min_size(area.min, vec2(area.width(), 34.0));
            top = r.max.y;
            ui.scope_builder(egui::UiBuilder::new().max_rect(r.shrink2(vec2(12.0, 5.0))), |ui| {
                ui.horizontal_centered(|ui| match twin.and_then(|t| self.engine.library().get(t).map(|p| p.name.clone())) {
                    Some(n) => {
                        ui.label(RichText::new(tr("Cette photo n'a plus ses informations de prise de vue.")).size(12.5));
                        ui.checkbox(&mut self.frames.borrow, tf!("Reprendre celles de {nom}", nom = n));
                    }
                    None => faint(ui, tr("Cette photo n'a pas d'informations de prise de vue.")),
                });
            });
        }
        let room = Rect::from_min_max(pos2(area.min.x, top), area.max).shrink(18.0);
        let side = ((room.width().max(room.height()) * ppp / 128.0).ceil() * 128.0).clamp(256.0, 2400.0) as u32;
        let (print, turn, words) = self.engine.library().get(id).map_or_else(Default::default, |p| (p.print, p.orientation().get(), p.marks.keywords.clone()));
        let mut h = std::hash::DefaultHasher::new();
        (id, print, turn, words, side, self.frames.borrow, self.frames.extras_rev, format!("{:?}", self.settings.frame)).hash(&mut h);
        i18n::ui().code().hash(&mut h);
        let (frame, borrow) = (self.settings.frame.clone(), self.frames.borrow);
        let mut later = std::mem::take(&mut self.frames.later);
        let fresh = later.get(&self.engine, h.finish(), || FrameAsk { photo: id, frame, side, borrow }).1;
        match later.shown() {
            Some(Ok(v)) => {
                if self.frames.tex.as_ref().is_none_or(|t| t.0 != later.rev) {
                    let v = v.pixels.clone();
                    let img = ColorImage::from_rgba_unmultiplied([v.w as usize, v.h as usize], &v.rgba);
                    self.frames.tex = Some((later.rev, ui.ctx().load_texture("cadre", img, TextureOptions::LINEAR)));
                }
                if let Some((_, t)) = &self.frames.tex {
                    let s = t.size_vec2() / ppp;
                    let mut r = fit(room, s.x, s.y);
                    if r.width() > s.x {
                        r = Rect::from_center_size(room.center(), s);
                    }
                    let same = v.photo == id;
                    // Une marge blanche sur un fond clair doit se voir.
                    ui.painter().rect_filled(r.expand(1.0), 0.0, theme::outline().gamma_multiply(0.5));
                    ui.painter().image(t.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), if same { Color32::WHITE } else { Color32::from_white_alpha(110) });
                    let resp = ui.interact(r, egui::Id::unique("frame-view"), egui::Sense::hover());
                    label(resp, egui::Role::Image, tr("Aperçu du cadre"));
                }
            }
            Some(Err(e)) if fresh => {
                let g = ui.painter().layout(e.clone(), egui::FontId::proportional(13.0), theme::faint(), 420.0);
                ui.painter().galley(room.center() - g.size() / 2.0, g, theme::faint());
            }
            _ => drop(ui.put(Rect::from_center_size(room.center(), vec2(24.0, 24.0)), egui::Spinner::new())),
        }
        self.frames.later = later;
        // La pellicule et les notes gardent leur vignette.
        self.visible.insert(id);
    }

    /// Barre du bas : ce qui sera écrit, et le bouton pour l'écrire.
    fn frames_bar(&mut self, ui: &mut Ui) {
        let key = self.active;
        let view = self.frames.later.shown().and_then(|v| v.as_ref().ok()).filter(|v| Some(v.photo) == key).cloned();
        Panel::bottom("frames-bar").exact_size(46.0).frame(Box2::new().fill(theme::background()).inner_margin(Margin::symmetric(12, 0))).show_separator_line(false).show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.with_layout(Layout::right_to_left(Side::Center), |ui| {
                    let n = self.chosen().len();
                    ui.add_enabled_ui(n > 0 && !self.engine.framing(), |ui| {
                        if primary(ui, &tn!(n, "Exporter {n} cadre", "Exporter {n} cadres")) {
                            self.export_frames();
                        }
                    });
                    if let Some((n, p)) = self.frames.last.clone()
                        && ui.link(RichText::new(tn!(n, "Montrer l'image créée", "Montrer les {n} images créées")).size(12.0)).clicked()
                    {
                        self.engine.platform().reveal(&p);
                    }
                    ui.with_layout(Layout::left_to_right(Side::Center), |ui| {
                        if let Some(v) = &view {
                            faint(ui, &format!("{} × {} px · {}", v.size.0, v.size.1, self.settings.frame.output.format.name()));
                            if let Some(w) = v.warnings.first() {
                                self.icon(ui, "sc-warn", 13.0, theme::warn());
                                ui.add(egui::Label::new(RichText::new(w).size(12.0).color(theme::warn())).truncate()).on_hover_text(v.warnings.join("\n"));
                            }
                        }
                    });
                });
            });
        });
    }

    // --- Export ------------------------------------------------------------------------------------

    pub fn export_frames(&mut self) {
        let photos = self.chosen();
        if photos.is_empty() {
            return self.toast(tr("Choisis d'abord des photos."));
        }
        let folder = self.settings.frame.output.folder.clone().filter(|f| f.is_dir());
        let Some(folder) = folder.or_else(|| rfd::FileDialog::new().set_title(tr("Où enregistrer les cadres ?")).pick_folder()) else { return };
        self.settings.frame.output.folder = Some(folder.clone());
        self.keep_settings();
        self.launch_frames(FrameJob { photos, frame: self.settings.frame.clone(), folder, borrow: self.frames.borrow }, false);
    }

    pub fn launch_frames(&mut self, job: FrameJob, agent: bool) {
        match self.engine.export_frames(job, agent) {
            Ok(()) => self.frames.phase = Some(Phase::Running),
            Err(e) => self.error(tr("Exporter les cadres…"), e),
        }
    }

    pub fn watch_frames(&mut self) {
        let Some(s) = self.engine.frame_state() else { return };
        if self.frames.phase != Some(Phase::Running) || !matches!(s.phase, Phase::Done | Phase::Stopped) {
            return;
        }
        self.frames.phase = Some(s.phase);
        let n = s.written.len();
        self.frames.last = s.written.last().map(|p| (n, p.clone()));
        let done = tn!(n, "{n} cadre créé dans « {dossier} ».", "{n} cadres créés dans « {dossier} ».", dossier = s.folder.file_name().unwrap_or_default().to_string_lossy());
        if s.errors.is_empty() && s.message.is_none() {
            return self.toast(if s.phase == Phase::Stopped { tf!("Arrêté : {n}", n = done) } else { done });
        }
        let mut text = done;
        if let Some(m) = &s.message {
            text = format!("{text}\n\n{m}");
        }
        for (f, e) in s.errors.iter().take(8) {
            text = format!("{text}\n{f} : {e}");
        }
        if s.errors.len() > 8 {
            text.push_str("\n…");
        }
        self.error(tr("Export incomplet"), text);
    }

    // --- Panneau -----------------------------------------------------------------------------------

    pub fn frame_panel(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 5.0;
        self.preset_row(ui);
        let mut f = self.settings.frame.clone();
        divider(ui);
        section(ui, tr("Modèle"));
        self.model_row(ui);
        if self.settings.frame != f {
            // Un modèle vient d'être choisi.
            f = self.settings.frame.clone();
        }

        divider(ui);
        section(ui, tr("Marges et fond"));
        slider(ui, tr("Haut"), &mut f.top, 0.0..=60.0, " %");
        slider(ui, tr("Côtés"), &mut f.sides, 0.0..=60.0, " %");
        slider(ui, tr("Bas"), &mut f.bottom, 0.0..=80.0, " %");
        pick(ui, "fill", tr("Fond"), &mut f.fill, &Fill::ALL, |x| x.name().into());
        if f.fill == Fill::Color {
            ui.horizontal(|ui| {
                ui.add_space(102.0);
                color(ui, tr("Couleur du fond"), &mut f.color);
                for c in [Rgb([255, 255, 255]), Rgb([244, 240, 232]), Rgb([17, 17, 17])] {
                    let (r, resp) = ui.allocate_exact_size(vec2(18.0, 18.0), egui::Sense::click());
                    ui.painter().rect(r, 4.0, Color32::from_rgb(c.0[0], c.0[1], c.0[2]), Stroke::new(1.0, theme::outline()), egui::StrokeKind::Inside);
                    if label(resp, egui::Role::Button, &String::from(c)).clicked() {
                        f.color = c;
                    }
                }
            });
        }
        slider(ui, tr("Coins arrondis"), &mut f.radius, 0.0..=20.0, " %");
        slider(ui, tr("Ombre"), &mut f.shadow, 0.0..=100.0, " %");
        if f.shadow > 0.0 {
            slider(ui, tr("Étendue"), &mut f.shadow_size, 0.5..=15.0, " %");
        }

        divider(ui);
        section(ui, tr("Texte"));
        pick(ui, "spot", tr("Position"), &mut f.spot, &Spot::ALL, |x| x.name().into());
        slider(ui, tr("Retrait"), &mut f.inset, 0.0..=30.0, " %");
        if f.spot.over() {
            slider(ui, tr("Voile"), &mut f.shade, 0.0..=100.0, " %");
        }
        self.lines(ui, &mut f);
        ui.add_space(4.0);
        faint(ui, tr("Valeurs des variables"));
        field(ui, &format!("{{{}}}", Var::Author.name()), &mut f.author, tr("Celui de la photo"));
        field(ui, &format!("{{{}}}", Var::Place.name()), &mut f.place, tr("Mot-clé Lieu|…"));
        field(ui, &format!("{{{}}}", Var::Words.name()), &mut f.words, "");
        pick(ui, "when", &format!("{{{}}}", Var::Date.name()), &mut f.when, &When::ALL, |w| w.text(date::days(2026, 12, 13) * 86_400));
        self.camera_row(ui);

        divider(ui);
        section(ui, tr("Logo"));
        pick(ui, "logo", tr("Place"), &mut f.logo, &LogoSpot::ALL, |x| x.name().into());
        if f.logo != LogoSpot::None {
            slider(ui, tr("Taille"), &mut f.logo_size, 1.0..=30.0, " %");
            ui.checkbox(&mut f.logo_tint, tr("De la couleur du texte"));
            if self.engine.logos().is_empty() {
                faint(ui, tr("Aucun logo pour l'instant : ShelfCraft n'en fournit pas. Importe les tiens, en SVG ou en PNG."));
            }
        }
        if ui.button(tr("Logos et appareils…")).clicked() {
            self.dialogs.push(Dialog::Logos);
        }

        divider(ui);
        self.output(ui, &mut f);
        if f != self.settings.frame {
            self.settings.frame = f;
        }
        if ui.input(|i| i.pointer.any_released()) {
            self.keep_frame();
        }
    }

    fn preset_row(&mut self, ui: &mut Ui) {
        let mine = self.engine.frame_presets();
        let now = self.settings.frame_preset.clone();
        let saved = mine.iter().any(|m| m.name == now);
        let changed = saved && self.frame_origin().is_some_and(|o| Frame { name: String::new(), ..o } != Frame { name: String::new(), ..self.settings.frame.clone() });
        let mut choose = None;
        ui.horizontal(|ui| {
            let shown = if !saved { tr("Sans préréglage").to_string() } else if changed { tf!("{nom} (modifié)", nom = now) } else { now.clone() };
            let r = ComboBox::from_id_salt("frame-preset").width(ui.available_width() - 66.0).truncate().selected_text(shown).show_ui(ui, |ui| {
                if mine.is_empty() {
                    faint(ui, tr("Aucun préréglage enregistré."));
                }
                for m in &mine {
                    if ui.selectable_label(m.name == now, &m.name).clicked() {
                        choose = Some(m.clone());
                    }
                }
            });
            label(r.response, egui::Role::ComboBox, tr("Préréglage"));
            if self.icon_button(ui, "save", 14.0, false, tr("Enregistrer le préréglage")).clicked() {
                if saved { self.save_frame(Some(&now), &now) } else { self.dialogs.push(Dialog::FramePreset(Naming { name: String::new(), old: None })) }
            }
            let r = self.icon_button(ui, "sh-more", 15.0, false, tr("Autres actions"));
            Popup::menu(&r).show(|ui| {
                ui.set_min_width(230.0);
                self.preset_menu(ui, saved, changed, &now);
            });
        });
        if let Some(c) = choose {
            self.use_frame(c);
        }
    }

    fn preset_menu(&mut self, ui: &mut Ui, saved: bool, changed: bool, now: &str) {
        if ui.button(tr("Enregistrer sous…")).clicked() {
            self.dialogs.push(Dialog::FramePreset(Naming { name: String::new(), old: None }));
        }
        ui.add_enabled_ui(saved, |ui| {
            if ui.add_enabled(changed, egui::Button::new(tr("Revenir au préréglage enregistré"))).clicked()
                && let Some(o) = self.frame_origin()
            {
                self.use_frame(o);
            }
            if ui.button(tr("Renommer…")).clicked() {
                self.dialogs.push(Dialog::FramePreset(Naming { name: now.into(), old: Some(now.into()) }));
            }
            if ui.button(tr("Dupliquer")).clicked() {
                let name = self.free_preset(now);
                self.save_frame(None, &name);
            }
        });
        ui.separator();
        if ui.button(tr("Importer un préréglage…")).clicked()
            && let Some(p) = rfd::FileDialog::new().set_title(tr("Importer un préréglage…")).add_filter("TOML", &["toml"]).pick_file()
        {
            self.import_frame(&p);
        }
        if ui.button(tr("Exporter ce préréglage…")).clicked() {
            let name = if saved { now } else { tr("Cadre") };
            if let Some(p) = rfd::FileDialog::new().set_title(tr("Exporter ce préréglage…")).set_file_name(format!("{}.toml", name.replace('/', "-"))).save_file() {
                self.export_preset(name, &p);
            }
        }
        ui.separator();
        ui.add_enabled_ui(saved, |ui| {
            if ui.button(tr("Supprimer ce préréglage")).clicked() {
                match self.engine.delete_frame_preset(now) {
                    Ok(()) => self.toast(tr("Préréglage mis à la Corbeille.")),
                    Err(e) => self.error(tr("Supprimer ce préréglage"), e),
                }
                self.settings.frame_preset.clear();
            }
        });
    }

    fn free_preset(&self, base: &str) -> String {
        std::iter::once(base.to_string()).chain((2..).map(|k| format!("{base} {k}"))).find(|n| self.engine.frame_preset(n).is_none()).unwrap_or_default()
    }

    fn save_frame(&mut self, old: Option<&str>, name: &str) {
        let f = Frame { name: name.into(), ..self.settings.frame.clone() };
        match self.engine.save_frame_preset(old, f) {
            Ok(()) => {
                let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
                self.toast(tf!("Préréglage « {nom} » enregistré.", nom = name));
                self.settings.frame.name = name.clone();
                self.settings.frame_preset = name;
                self.keep_settings();
            }
            Err(e) => self.error(tr("Enregistrer le préréglage"), e),
        }
    }

    pub fn export_preset(&mut self, name: &str, to: &Path) {
        // Le dossier de sortie est celui de ce Mac.
        let mut f = Frame { name: name.into(), ..self.settings.frame.clone() };
        f.output.folder = None;
        match shelfcraft_engine::write_frame(&f).and_then(|t| settings::write_atomic(to, t.as_bytes()).map_err(|e| e.to_string())) {
            Ok(()) => self.toast(tr("Préréglage exporté.")),
            Err(e) => self.error(tr("Exporter ce préréglage…"), e),
        }
    }

    pub fn import_frame(&mut self, p: &Path) {
        let r = std::fs::read_to_string(p).map_err(|e| e.to_string()).and_then(|t| shelfcraft_engine::parse_frame(&t)).and_then(|mut f| {
            f.name = self.free_preset(if f.name.trim().is_empty() { tr("Cadre") } else { f.name.trim() });
            self.engine.save_frame_preset(None, f.clone()).map(|_| f)
        });
        match r {
            Ok(f) => self.use_frame(f),
            Err(e) => self.error(tr("Ce préréglage est illisible"), e),
        }
    }

    /// `true` : fermer.
    pub fn preset_body(&mut self, ui: &mut Ui, n: &mut Naming, enter: bool) -> bool {
        ui.heading(if n.old.is_some() { tr("Renommer le préréglage") } else { tr("Enregistrer le préréglage") });
        faint(ui, tr("Tout est gardé : modèle, textes, logo et sortie."));
        let e = ui.add(TextEdit::singleline(&mut n.name).id(egui::Id::unique("preset-name")).hint_text(tr("Nom")).desired_width(f32::INFINITY));
        if !e.has_focus() && !e.lost_focus() {
            e.request_focus();
        }
        let mut close = false;
        ui.add_space(14.0);
        ui.with_layout(Layout::right_to_left(Side::Center), |ui| {
            if (primary(ui, tr("Enregistrer")) || enter) && !n.name.trim().is_empty() {
                self.save_frame(n.old.as_deref(), &n.name);
                close = true;
            }
            close |= ui.button(tr("Annuler")).clicked();
        });
        close
    }

    fn model_row(&mut self, ui: &mut Ui) {
        let mut choose = None;
        let w = (ui.available_width() - 12.0) / 3.0;
        for pair in Model::ALL.chunks(3) {
            ui.horizontal(|ui| {
                for m in pair {
                    let (r, resp) = ui.allocate_exact_size(vec2(w, 62.0), egui::Sense::click());
                    let on = self.settings.frame.name == m.name() && self.settings.frame_preset.is_empty() || self.settings.frame_preset == m.name();
                    let edge = if on { theme::accent() } else if resp.hovered() { theme::outline() } else { theme::divider() };
                    let p = ui.painter();
                    p.rect(r, 5.0, theme::background(), Stroke::new(if on { 1.5 } else { 1.0 }, edge), egui::StrokeKind::Inside);
                    // Le modèle en miniature.
                    let f = model(*m);
                    let plan = f.plan(300, 200, Some(300));
                    let area = Rect::from_min_max(r.min + vec2(6.0, 5.0), r.max - vec2(6.0, 20.0));
                    let c = fit(area, plan.w as f32, plan.h as f32);
                    let k = c.width() / plan.w as f32;
                    let (bg, over) = swatch(*m);
                    p.rect_filled(c, 1.0, bg);
                    let photo = Rect::from_min_size(c.min + vec2(plan.photo[0] as f32, plan.photo[1] as f32) * k, vec2(plan.photo[2] as f32, plan.photo[3] as f32) * k);
                    p.rect_filled(photo, f.radius * 0.3, Color32::from_rgb(0x6f, 0x86, 0x98));
                    let y = if over { photo.max.y - 5.0 } else { (photo.max.y + c.max.y) / 2.0 };
                    let ink = if over || *m == Model::BandDark { Color32::WHITE } else { Color32::from_gray(70) };
                    p.hline(c.center().x - c.width() * 0.22..=c.center().x + c.width() * 0.22, y, Stroke::new(1.4, ink));
                    text_in(ui, Rect::from_min_max(pos2(r.min.x + 3.0, r.max.y - 18.0), pos2(r.max.x - 3.0, r.max.y - 2.0)), m.name(), 10.5, theme::muted(), Align2::CENTER_CENTER);
                    if label(resp, egui::Role::Button, m.name()).on_hover_text(m.name()).clicked() {
                        choose = Some(model(*m));
                    }
                }
            });
        }
        if let Some(m) = choose {
            self.use_frame(m);
        }
    }

    fn lines(&mut self, ui: &mut Ui, f: &mut Frame) {
        enum Act {
            Up(usize),
            Down(usize),
            Drop(usize),
        }
        let mut act = None;
        let count = f.lines.len();
        for (k, l) in f.lines.iter_mut().enumerate() {
            let shown = self.frames.open == Some(k);
            let error = check(&l.text);
            ui.push_id(("line", k), |ui| {
                Box2::new().fill(theme::background()).stroke(Stroke::new(1.0, if error.is_some() { theme::warn() } else { theme::divider() })).corner_radius(5.0).inner_margin(Margin::symmetric(7, 6)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Side::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 1.0;
                            if self.icon_button(ui, "x", 11.0, false, &tf!("Supprimer la ligne {n}", n = k + 1)).clicked() {
                                act = Some(Act::Drop(k));
                            }
                            if self.icon_button(ui, if shown { "chevron-up" } else { "settings" }, 12.0, shown, &tf!("Régler la ligne {n}", n = k + 1)).clicked() {
                                self.frames.open = (!shown).then_some(k);
                            }
                            ui.add_space(3.0);
                            label(ui.add(TextEdit::singleline(&mut l.text).desired_width(f32::INFINITY)), egui::Role::TextInput, &tf!("Ligne {n}", n = k + 1));
                        });
                    });
                    if shown {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(3.0, 3.0);
                            for v in Var::ALL {
                                if ui.add(egui::Button::new(RichText::new(v.name()).size(11.0).color(theme::muted())).corner_radius(9.0)).clicked() {
                                    let sep = if l.text.trim().is_empty() || l.text.ends_with([' ', '/']) { "" } else { " · " };
                                    l.text.push_str(&format!("{sep}{{{}}}", v.name()));
                                }
                            }
                        });
                        self.font_pick(ui, &mut l.font);
                        let weights: [(u16, &str); 9] = [(100, tr("Très fin")), (200, tr("Extra-fin")), (300, tr("Fin")), (400, tr("Normal")), (500, tr("Moyen")), (600, tr("Demi-gras")), (700, tr("Gras")), (800, tr("Extra-gras")), (900, tr("Noir"))];
                        pick(ui, "weight", tr("Graisse"), &mut l.weight, &weights.map(|w| w.0), |w| weights.iter().find(|x| x.0 == w).map_or_else(|| w.to_string(), |x| x.1.into()));
                        ui.checkbox(&mut l.italic, tr("Italique"));
                        slider(ui, tr("Taille"), &mut l.size, 0.5..=20.0, " %");
                        slider(ui, tr("Interligne"), &mut l.leading, 0.8..=3.0, "");
                        ui.horizontal(|ui| {
                            let mut auto = l.color.is_none();
                            if ui.checkbox(&mut auto, tr("Couleur automatique")).changed() {
                                l.color = (!auto).then_some(Rgb([90, 90, 90]));
                            }
                            if let Some(c) = &mut l.color {
                                color(ui, tr("Couleur du texte"), c);
                            }
                        });
                        slider(ui, tr("Opacité"), &mut l.opacity, 5.0..=100.0, " %");
                        pick(ui, "align", tr("Alignement"), &mut l.align, &Align::ALL, |a| a.name().into());
                        ui.horizontal(|ui| {
                            ui.add_enabled_ui(k > 0, |ui| ui.checkbox(&mut l.beside, tr("Sur la ligne précédente")));
                            ui.with_layout(Layout::right_to_left(Side::Center), |ui| {
                                if k + 1 < count && self.icon_button(ui, "chevron-down", 12.0, false, tr("Descendre")).clicked() {
                                    act = Some(Act::Down(k));
                                }
                                if k > 0 && self.icon_button(ui, "chevron-up", 12.0, false, tr("Monter")).clicked() {
                                    act = Some(Act::Up(k));
                                }
                            });
                        });
                    }
                    if let Some(e) = error {
                        warn(ui, &e);
                    }
                });
            });
        }
        match act {
            Some(Act::Up(k)) => {
                f.lines.swap(k, k - 1);
                self.frames.open = Some(k - 1);
            }
            Some(Act::Down(k)) => {
                f.lines.swap(k, k + 1);
                self.frames.open = Some(k + 1);
            }
            Some(Act::Drop(k)) => {
                f.lines.remove(k);
                self.frames.open = None;
            }
            None => {}
        }
        if ui.button(tr("Ajouter une ligne")).clicked() {
            let like = f.lines.last().cloned().unwrap_or_default();
            f.lines.push(Line { text: String::new(), beside: false, ..like });
            self.frames.open = Some(f.lines.len() - 1);
        }
    }

    fn font_pick(&mut self, ui: &mut Ui, font: &mut String) {
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(vec2(96.0, 22.0), Layout::left_to_right(Side::Center), |ui| {
                ui.set_min_width(96.0);
                ui.label(RichText::new(tr("Police")).size(12.5));
            });
            let r = ComboBox::from_id_salt("font").width(ui.available_width() - 4.0).truncate().height(320.0).selected_text(font.as_str()).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show_ui(ui, |ui| {
                ui.set_min_width(230.0);
                label(ui.add(TextEdit::singleline(&mut self.frames.font_query).hint_text(tr("Chercher une police"))), egui::Role::TextInput, tr("Chercher une police"));
                if ui.button(tr("Importer une police…")).clicked()
                    && let Some(p) = rfd::FileDialog::new().set_title(tr("Importer une police…")).add_filter("TTF, OTF", &["ttf", "otf"]).pick_file()
                {
                    match self.engine.import_font(&p) {
                        Ok(f) => *font = f,
                        Err(e) => self.error(tr("Importer une police…"), e),
                    }
                    self.frames.extras_rev += 1;
                }
                ui.separator();
                let Some(all) = self.engine.font_families() else {
                    ui.spinner();
                    return;
                };
                let q = keywords::fold(&self.frames.font_query);
                let list: Vec<&String> = all.iter().filter(|n| q.is_empty() || keywords::fold(n).contains(&q)).collect();
                ScrollArea::vertical().id_salt("fonts").max_height(230.0).show_rows(ui, 22.0, list.len(), |ui, range| {
                    for n in &list[range] {
                        if ui.selectable_label(*n == font, n.as_str()).clicked() {
                            *font = n.to_string();
                            ui.close();
                        }
                    }
                });
            });
            label(r.response, egui::Role::ComboBox, tr("Police"));
        });
    }

    /// Nom affiché pour l'appareil de la photo active.
    fn camera_row(&mut self, ui: &mut Ui) {
        let lib = self.engine.library();
        let model = self.active.and_then(|a| if self.frames.borrow { lib.raw_twin(a).or(Some(a)) } else { Some(a) }).and_then(|a| lib.get(a)?.shot.camera.as_deref().map(String::from));
        drop(lib);
        let Some(model) = model else { return };
        if self.frames.camera.as_ref().is_none_or(|c| c.0 != model) {
            let name = self.engine.camera_names().get(&model).cloned().unwrap_or_default();
            self.frames.camera = Some((model.clone(), name));
        }
        let Some((_, name)) = &mut self.frames.camera else { return };
        let mut done = false;
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(vec2(96.0, 22.0), Layout::left_to_right(Side::Center), |ui| {
                ui.set_min_width(96.0);
                ui.add(egui::Label::new(RichText::new(&model).size(12.5)).truncate()).on_hover_text(tr("Nom de l'appareil dans le fichier. À droite, le nom à afficher pour toutes ses photos."));
            });
            done = label(ui.add(TextEdit::singleline(name).hint_text(tr("Afficher un autre nom")).desired_width(f32::INFINITY)), egui::Role::TextInput, tr("Nom de l'appareil")).changed();
        });
        if done {
            let name = name.clone();
            if let Err(e) = self.engine.name_camera(&model, &name) {
                self.error(tr("Nom de l'appareil"), e);
            }
            self.frames.extras_rev += 1;
        }
    }

    fn output(&mut self, ui: &mut Ui, f: &mut Frame) {
        section(ui, tr("Image finale"));
        let o = &mut f.output;
        let now = SIZES.iter().position(|s| Some(s.2) == o.long && s.1.map_or(Ratio::Photo, |r| Ratio::Fixed(r.0, r.1)) == o.ratio);
        let mut size = now.unwrap_or(usize::MAX);
        pick(ui, "size", tr("Réseaux et web"), &mut size, &[0, 1, 2, 3, 4], |k| if k == usize::MAX { tr("Personnalisé").into() } else { size_name(k).into() });
        if let Some(s) = SIZES.get(size).filter(|_| Some(size) != now) {
            o.long = Some(s.2);
            o.ratio = s.1.map_or(Ratio::Photo, |r| Ratio::Fixed(r.0, r.1));
        }
        let named = |r: Ratio| match r {
            Ratio::Photo => usize::MAX,
            Ratio::Fixed(a, b) => RATIOS.iter().position(|x| (x.1, x.2) == (a, b)).unwrap_or(RATIOS.len()),
        };
        let was = named(o.ratio);
        let mut k = was;
        pick(ui, "ratio", tr("Proportions"), &mut k, &[usize::MAX, 0, 1, 2, 3, 4, 5, 6], |k| if k == usize::MAX { tr("Celles de la photo").into() } else { RATIOS.get(k).map_or_else(|| tr("Autres…").into(), |r| r.0.into()) });
        if k != was {
            o.ratio = match RATIOS.get(k) {
                Some(r) => Ratio::Fixed(r.1, r.2),
                None if k == usize::MAX => Ratio::Photo,
                None => Ratio::Fixed(5.0, 7.0),
            };
        }
        if let Ratio::Fixed(a, b) = &mut o.ratio {
            if k == RATIOS.len() {
                ui.horizontal(|ui| {
                    ui.add_space(102.0);
                    label(ui.add(egui::DragValue::new(a).range(0.1..=100.0).speed(0.1)), egui::Role::SpinButton, tr("Largeur"));
                    ui.label(":");
                    label(ui.add(egui::DragValue::new(b).range(0.1..=100.0).speed(0.1)), egui::Role::SpinButton, tr("Hauteur"));
                });
            }
            ui.checkbox(&mut o.crop, tr("Recadrer la photo pour remplir"));
        }
        ui.horizontal(|ui| {
            let mut whole = o.long.is_none();
            if ui.checkbox(&mut whole, tr("Pleine définition")).changed() {
                o.long = (!whole).then_some(2048);
            }
            if let Some(n) = &mut o.long {
                label(ui.add(egui::DragValue::new(n).range(200..=MAX_SIDE).suffix(" px")), egui::Role::SpinButton, tr("Grand côté"));
            }
        });
        pick(ui, "format", tr("Format"), &mut o.format, &Format::ALL, |x| x.name().into());
        if o.format.lossy() {
            let mut q = o.quality as f32;
            slider(ui, tr("Qualité"), &mut q, 40.0..=100.0, "");
            o.quality = q.round() as u8;
        }
        pick(ui, "space", tr("Couleurs"), &mut o.space, &Space::ALL, |x| x.name().into());
        ui.checkbox(&mut o.exif, tr("Garder les informations de prise de vue"));
        ui.add_enabled_ui(o.exif, |ui| ui.checkbox(&mut o.gps, tr("Avec la position GPS")));
        field(ui, tr("Nom"), &mut o.name, "{nom d'origine}_cadre");
        if let Err(e) = rename::Template::parse(&o.name) {
            warn(ui, &e);
        }
        ui.horizontal(|ui| {
            let shown = o.folder.as_ref().map_or_else(|| tr("Dossier demandé à l'export").to_string(), |d| d.display().to_string());
            ui.with_layout(Layout::right_to_left(Side::Center), |ui| {
                if ui.button(tr("Dossier…")).clicked()
                    && let Some(d) = rfd::FileDialog::new().set_title(tr("Où enregistrer les cadres ?")).pick_folder()
                {
                    o.folder = Some(d);
                }
                ui.add(egui::Label::new(RichText::new(&shown).size(12.0).color(theme::faint())).truncate()).on_hover_text(&shown);
            });
        });
        ui.add_space(8.0);
    }

    // --- Logos -------------------------------------------------------------------------------------

    pub fn logos_body(&mut self, ui: &mut Ui) {
        ui.heading(tr("Logos et appareils"));
        faint(ui, tr("Un logo s'affiche pour les photos dont la marque ou le boîtier contient un de ces mots. Sans mot, il vaut pour toutes les autres."));
        ui.add_space(6.0);
        let mut gone = None;
        ScrollArea::vertical().id_salt("logos").max_height(200.0).auto_shrink([false, true]).show(ui, |ui| {
            for l in self.engine.logos() {
                ui.push_id(&l.file, |ui| {
                    ui.horizontal(|ui| {
                        ui.allocate_ui_with_layout(vec2(130.0, 22.0), Layout::left_to_right(Side::Center), |ui| {
                            ui.set_min_width(130.0);
                            ui.add(egui::Label::new(&l.file).truncate());
                        });
                        ui.with_layout(Layout::right_to_left(Side::Center), |ui| {
                            if self.icon_button(ui, "trash-2", 13.0, false, &tf!("Retirer « {nom} »", nom = l.file)).clicked() {
                                gone = Some(l.file.clone());
                            }
                            let mut t = l.cameras.clone();
                            if label(ui.add(TextEdit::singleline(&mut t).hint_text(tr("Toutes les photos")).desired_width(f32::INFINITY)), egui::Role::TextInput, &tf!("Marques de « {nom} »", nom = l.file)).changed() {
                                let r = self.engine.set_logo_cameras(&l.file, &t);
                                self.after_extras(r);
                            }
                        });
                    });
                });
            }
        });
        if let Some(g) = gone {
            let r = self.engine.remove_logo(&g);
            self.after_extras(r);
        }
        if ui.button(tr("Importer un logo…")).clicked()
            && let Some(list) = rfd::FileDialog::new().set_title(tr("Importer un logo…")).add_filter("SVG, PNG", &["svg", "png"]).pick_files()
        {
            for p in list {
                let r = self.engine.import_logo(&p);
                self.after_extras(r);
            }
        }
        section(ui, tr("Noms des appareils"));
        let names = self.engine.camera_names();
        let cameras: Vec<String> = self.facets.cameras.keys().map(|c| c.to_string()).collect();
        ScrollArea::vertical().id_salt("cameras").max_height(180.0).auto_shrink([false, true]).show(ui, |ui| {
            for c in cameras {
                let mut n = names.get(&c).cloned().unwrap_or_default();
                ui.push_id(&c, |ui| {
                    ui.horizontal(|ui| {
                        ui.allocate_ui_with_layout(vec2(150.0, 22.0), Layout::left_to_right(Side::Center), |ui| {
                            ui.set_min_width(150.0);
                            ui.add(egui::Label::new(&c).truncate());
                        });
                        if label(ui.add(TextEdit::singleline(&mut n).hint_text(&c).desired_width(f32::INFINITY)), egui::Role::TextInput, &tf!("Nom affiché pour {nom}", nom = c)).changed() {
                            let r = self.engine.name_camera(&c, &n);
                            self.frames.camera = None;
                            self.after_extras(r);
                        }
                    });
                });
            }
        });
    }

    fn after_extras(&mut self, r: Result<(), String>) {
        self.frames.extras_rev += 1;
        if let Err(e) = r {
            self.error(tr("Logos et appareils"), e);
        }
    }
}
