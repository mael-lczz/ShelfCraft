//! Barre d'application, barre d'état, panneaux des dossiers et des informations.

use crate::app::{App, Mode};
use crate::commands::{self, Cmd, Entry};
use crate::dialogs::Dialog;
use crate::theme;
use crate::widgets::*;
use egui::{Align, Align2, Color32, Frame, Layout, Margin, Panel, Rect, RichText, Sense, Stroke, TextEdit, Ui, pos2, vec2};
use shelfcraft_core::settings::XmpMode;
use shelfcraft_core::*;
use shelfcraft_engine::Change;

fn bar(fill: Color32) -> Frame {
    Frame::new().fill(fill).inner_margin(Margin::symmetric(8, 0))
}

pub fn menu_entries(ui: &mut Ui, entries: &[Entry], run: &mut Option<Cmd>) {
    for e in entries {
        match e {
            Entry::Sep => drop(ui.separator()),
            Entry::Sub(label, list) => drop(ui.menu_button(label, |ui| menu_entries(ui, list, run))),
            Entry::Item { label, cmd, checked } => {
                let text = if *checked == Some(true) { format!("✔ {label}") } else { label.clone() };
                if ui.add(egui::Button::new(text).shortcut_text(commands::shortcut_text(cmd))).clicked() {
                    *run = Some(cmd.clone());
                    ui.close();
                }
            }
        }
    }
}

/// Mots-clés des photos choisies, avec le nombre de photos qui les portent.
#[derive(Default)]
pub struct Words {
    key: Option<crate::compute::WordsKey>,
    list: std::collections::BTreeMap<String, usize>,
    count: usize,
}

impl Words {
    pub fn set(&mut self, key: crate::compute::WordsKey, list: std::collections::BTreeMap<String, usize>, count: usize) {
        *self = Words { key: Some(key), list, count };
    }
}

impl App {
    fn cmd_button(&mut self, ui: &mut Ui, icon: &str, size: f32, active: bool, cmd: Cmd) {
        let sc = commands::shortcut_text(&cmd);
        let tip = if sc.is_empty() { commands::label(&cmd) } else { format!("{}  ({sc})", commands::label(&cmd)) };
        if self.icon_button(ui, icon, size, active, &tip).clicked() {
            self.run(&ui.ctx().clone(), cmd);
        }
    }

    pub fn top_bar(&mut self, ui: &mut Ui) {
        Panel::top("app-bar").exact_size(38.0).frame(bar(theme::background())).show_separator_line(false).show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                let brand = self.icons.brand(ui.ctx());
                let (r, resp) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
                ui.painter().image(brand, r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                if resp.on_hover_text(tr("À propos de ShelfCraft")).clicked() {
                    self.run(&ui.ctx().clone(), Cmd::About);
                }
                self.cmd_button(ui, "settings", 15.0, false, Cmd::Settings);
                if self.window_menu {
                    ui.scope(|ui| self.window_menus(ui));
                }
                self.cmd_button(ui, "sh-import", 16.0, false, Cmd::Import);
                self.cmd_button(ui, "sh-folder-plus", 16.0, false, Cmd::AddFolder);
                ui.add_space(6.0);
                self.cmd_button(ui, "layout-grid", 15.0, self.mode == Mode::Grid, Cmd::Grid);
                self.cmd_button(ui, "sh-loupe", 16.0, self.mode == Mode::Loupe, Cmd::Loupe);
                self.cmd_button(ui, "sh-compare", 16.0, self.mode == Mode::Compare, Cmd::Compare);
                self.cmd_button(ui, "sh-survey", 16.0, self.mode == Mode::Survey, Cmd::Survey);
                self.cmd_button(ui, "sh-frame", 16.0, self.mode == Mode::Frames, Cmd::Frames);
                self.cmd_button(ui, "maximize-2", 14.0, false, Cmd::FullScreen);
                ui.add_space(6.0);
                self.cmd_button(ui, "undo-2", 14.0, false, Cmd::Undo);
                self.cmd_button(ui, "redo-2", 14.0, false, Cmd::Redo);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    self.cmd_button(ui, "sh-panel-right", 16.0, self.side_on(1), Cmd::RightPanel);
                    self.cmd_button(ui, "sh-strip", 16.0, self.settings.filmstrip, Cmd::Filmstrip);
                    self.cmd_button(ui, "sh-panel-left", 16.0, self.side_on(0), Cmd::LeftPanel);
                    self.cmd_button(ui, "sh-filter", 15.0, self.settings.filter_bar, Cmd::FilterBar);
                    ui.add_space(4.0);
                    let names = self.space_names();
                    let now = self.space_index();
                    let mut space = None;
                    let r = egui::ComboBox::from_id_salt("space").width(110.0).selected_text(RichText::new(now.and_then(|k| names.get(k)).map_or(tr("Espace"), String::as_str)).size(12.5)).show_ui(ui, |ui| {
                        for (k, n) in names.iter().enumerate() {
                            if ui.selectable_label(now == Some(k), n).clicked() {
                                space = Some(Cmd::Space(k));
                            }
                        }
                        ui.separator();
                        for c in [Cmd::SaveSpace, Cmd::ResetSpace] {
                            if ui.selectable_label(false, commands::label(&c)).clicked() {
                                space = Some(c);
                            }
                        }
                    });
                    r.response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, tr("Espace de travail")));
                    if let Some(c) = space {
                        self.run(&ui.ctx().clone(), c);
                    }
                    ui.add_space(4.0);
                    let down = self.settings.sort.descending;
                    if self.icon_button(ui, if down { "sh-sort-down" } else { "sh-sort-up" }, 15.0, false, &commands::label(&Cmd::SortReverse)).clicked() {
                        self.run(&ui.ctx().clone(), Cmd::SortReverse);
                    }
                    let mut pick = None;
                    let now = self.settings.sort.key;
                    let r = egui::ComboBox::from_id_salt("sort").width(150.0).selected_text(RichText::new(now.name()).size(12.5)).show_ui(ui, |ui| {
                        for k in SortKey::ALL {
                            if ui.selectable_label(k == now, k.name()).clicked() {
                                pick = Some(Cmd::Sort(k));
                            }
                        }
                    });
                    r.response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, tr("Trier par")));
                    if let Some(c) = pick {
                        self.run(&ui.ctx().clone(), c);
                    }
                    if self.mode == Mode::Grid {
                        ui.add_space(6.0);
                        ui.spacing_mut().slider_width = 100.0;
                        ui.visuals_mut().widgets.inactive.bg_fill = theme::control_edge();
                        let mut t = self.settings.thumb;
                        let s = ui.add(egui::Slider::new(&mut t, 90.0..=480.0).show_value(false)).on_hover_text(tr("Taille des vignettes"));
                        if s.changed() {
                            self.settings.thumb = t;
                            self.reveal[0] = true;
                        }
                        if s.drag_stopped() {
                            self.keep_settings();
                        }
                    }
                });
            });
        });
    }

    fn window_menus(&mut self, ui: &mut Ui) {
        let mut run = None;
        let menus = commands::menus(&self.menu_state());
        ui.spacing_mut().item_spacing.x = 0.0;
        let w = &mut ui.visuals_mut().widgets;
        w.inactive.weak_bg_fill = Color32::TRANSPARENT;
        w.inactive.bg_stroke = Stroke::NONE;
        for (top, title, entries) in menus.iter().filter(|m| !m.2.is_empty()) {
            ui.menu_button(*title, |ui| {
                ui.set_min_width(230.0);
                menu_entries(ui, entries, &mut run);
                if *top == commands::Top::File {
                    let item = |cmd: Cmd| Entry::Item { label: commands::label(&cmd), cmd, checked: None };
                    ui.separator();
                    menu_entries(ui, &[item(Cmd::Settings), Entry::Sep, item(Cmd::Quit)], &mut run);
                }
            });
        }
        if let Some(c) = run {
            self.run(&ui.ctx().clone(), c);
        }
    }

    pub fn status_bar(&mut self, ui: &mut Ui) {
        Panel::bottom("status").exact_size(26.0).frame(bar(theme::background())).show_separator_line(false).show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                let n = self.photos.len();
                let total = self.facets.total;
                let text = if n == total { tn!(n, "{n} photo", "{n} photos") } else { tf!("{n} sur {total}", n = n, total = total) };
                faint(ui, &text);
                if self.selected.len() > 1 {
                    faint(ui, "·");
                    ui.label(RichText::new(tn!(self.selected.len(), "{n} sélectionnée", "{n} sélectionnées")).color(theme::accent()).size(12.0));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if self.settings.auto_advance || self.engine.platform().caps_lock() {
                        faint(ui, tr("Avance automatique"));
                    }
                    if self.facets.waiting > 0 {
                        faint(ui, &tn!(self.facets.waiting, "{n} XMP attend son disque", "{n} XMP attendent leur disque"));
                    }
                    if self.facets.unsaved > 0 && self.settings.xmp == XmpMode::Manual {
                        let l = RichText::new(tn!(self.facets.unsaved, "{n} XMP à écrire", "{n} XMP à écrire")).color(theme::warn()).size(12.0);
                        if ui.add(egui::Label::new(l).sense(Sense::click())).on_hover_text(tr("Cliquer pour enregistrer les métadonnées")).clicked() {
                            self.run(&ui.ctx().clone(), Cmd::SaveMetadata);
                        }
                    }
                    self.progress(ui);
                    self.agent_news(ui);
                    self.update_news(ui);
                });
            });
        });
    }

    fn progress(&mut self, ui: &mut Ui) {
        if let Some(s) = self.engine.sort_state().filter(|s| s.phase == shelfcraft_engine::Phase::Running) {
            if self.icon_button(ui, "x", 11.0, false, tr("Arrêter après la photo en cours")).clicked() {
                self.engine.cancel_sort();
            }
            crate::import::progress_bar(ui, s.done as f32 / s.total.max(1) as f32, tr("Rangement"));
            faint(ui, &if s.undo { tf!("Annulation : {n} sur {total}", n = s.done, total = s.total) } else if s.kind != shelfcraft_core::OpKind::Sort { format!("{} : {}", s.name, tf!("{n} sur {total}", n = s.done, total = s.total)) } else { tf!("Rangement : {n} sur {total}", n = s.done, total = s.total) });
            return ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
        if let Some(s) = self.engine.frame_state().filter(|s| s.phase == shelfcraft_engine::Phase::Running) {
            if self.icon_button(ui, "x", 11.0, false, tr("Arrêter l'export")).clicked() {
                self.engine.cancel_frames();
            }
            crate::import::progress_bar(ui, s.done as f32 / s.total.max(1) as f32, tr("Cadres"));
            faint(ui, &tf!("Cadres : {n} sur {total}", n = s.done, total = s.total));
            return ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
        if let Some(s) = self.engine.import_state().filter(|s| s.phase == shelfcraft_engine::Phase::Running) {
            if self.icon_button(ui, "x", 11.0, false, tr("Arrêter l'import")).clicked() {
                self.engine.cancel_import();
            }
            let k = s.bytes_done as f32 / s.bytes.max(1) as f32;
            crate::import::progress_bar(ui, k, tr("Import"));
            faint(ui, &if s.mode == ImportMode::Copy { tf!("Import : {n} sur {total}", n = s.done, total = s.total) } else { tr("Import…").into() });
            return ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
        let d = self.engine.duplicates_state();
        if d.phase == Some(shelfcraft_engine::Phase::Running) && self.twins.is_none() {
            if self.icon_button(ui, "x", 11.0, false, tr("Arrêter la recherche")).clicked() {
                self.engine.stop_duplicates();
            }
            crate::import::progress_bar(ui, d.done as f32 / d.total.max(1) as f32, tr("Doublons"));
            faint(ui, &tf!("Doublons : {n} sur {total}", n = d.done, total = d.total));
            return ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
        if let Some(p) = self.engine.progress() {
            if p.total > 0 {
                if self.icon_button(ui, "x", 11.0, false, tr("Arrêter l'indexation")).clicked() {
                    self.engine.cancel_index();
                    self.toast(tr("Indexation arrêtée. Fichier › Actualiser les dossiers la reprend."));
                }
                let k = p.done as f32 / p.total as f32;
                let (r, resp) = ui.allocate_exact_size(vec2(150.0, 5.0), Sense::hover());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, true, tr("Indexation")));
                ui.painter().rect_filled(r, 2.5, theme::control());
                ui.painter().rect_filled(Rect::from_min_size(r.min, vec2(r.width() * k, r.height())), 2.5, theme::accent());
                faint(ui, &tf!("Indexation : {n} sur {total}", n = p.done, total = p.total));
            } else {
                faint(ui, tr("Lecture des dossiers…"));
            }
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        } else {
            let left = self.engine.refilling();
            if left > 0 {
                faint(ui, &tn!(left, "{n} vignette à refaire", "{n} vignettes à refaire"));
            }
            let n = self.facets.unready;
            if n > 0 && ui.link(RichText::new(tn!(n, "Indexer {n} photo en attente", "Indexer {n} photos en attente")).size(12.0)).clicked() {
                self.engine.resume_index();
            }
        }
    }

    // --- Dossiers --------------------------------------------------------------------------------

    pub fn folders_panel(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 1.0;
        let (total, missing) = (self.facets.total, self.facets.missing);
        if self.row(ui, 0, "sh-photos", tr("Toutes les photos"), Some(total), self.scope == Scope::All, None, false).clicked() {
            self.look_at(Scope::All);
        }
        if missing > 0 && self.row(ui, 0, "sh-missing", tr("Photos manquantes"), Some(missing), self.scope == Scope::Missing, None, false).clicked() {
            self.look_at(Scope::Missing);
        }
        if let Scope::List(title, l) = &self.scope {
            let (title, n) = (title.clone(), l.len());
            self.row(ui, 0, "sh-agent", &title, Some(n), true, None, false);
        }
        self.recent_imports(ui);
        let tree = self.tree();
        for v in &tree {
            self.volume(ui, v);
        }
        ui.add_space(8.0);
        if ui.add_sized(vec2(ui.available_width(), 24.0), egui::Button::new(RichText::new(tr("Ajouter un dossier…")).size(12.5))).clicked() {
            self.add_folder();
        }
    }

    /// Volumes, dossiers suivis et leurs sous-dossiers.
    fn tree(&self) -> Vec<VolumeRow> {
        let lib = self.engine.library();
        let mut out: Vec<VolumeRow> = Vec::new();
        for s in lib.sources.iter().filter(|s| s.active) {
            // Un dossier suivi dans un autre n'est montré qu'une fois.
            if lib.sources.iter().any(|o| o.active && o.id != s.id && o.volume == s.volume && path_under(&s.path, &o.path) && s.path != o.path) {
                continue;
            }
            let k = out.iter().position(|v| v.uuid == s.volume).unwrap_or_else(|| {
                let name = lib.volumes.get(&s.volume).map_or(s.volume.clone(), |v| v.0.clone());
                out.push(VolumeRow { uuid: s.volume.clone(), name, online: lib.online(&s.volume), count: 0, roots: Vec::new(), plugged: None });
                out.len() - 1
            });
            let mut paths: Vec<&Folder> = lib.folders.values().filter(|f| f.volume == s.volume && path_under(&f.path, &s.path) && (f.path == s.path || self.facets.folders.get(&f.id).is_some_and(|n| *n > 0))).collect();
            paths.sort_by(|a, b| filter::natural(&a.path, &b.path));
            let name = |p: &str| p.rsplit('/').next().filter(|n| !n.is_empty()).map_or_else(|| out_name(&out[k].name), String::from);
            let count = |id: FolderId| self.facets.folders.get(&id).copied().unwrap_or(0);
            let depth = |p: &str| if p == s.path { 0 } else { p[s.path.len()..].trim_start_matches('/').matches('/').count() + 1 };
            let rows: Vec<FolderRow> = if paths.is_empty() {
                vec![FolderRow { id: None, source: Some(s.id), name: name(&s.path), depth: 0, count: 0, path: s.path.clone() }]
            } else {
                paths.iter().map(|f| FolderRow { id: Some(f.id), source: (f.path == s.path).then_some(s.id), name: name(&f.path), depth: depth(&f.path), count: count(f.id), path: f.path.clone() }).collect()
            };
            out[k].count += rows.iter().find(|r| r.depth == 0).map_or(0, |r| r.count);
            out[k].roots.push(rows);
        }
        // Cartes et disques branchés que la bibliothèque ne suit pas.
        for m in self.engine.plugged() {
            match out.iter_mut().find(|v| v.uuid == m.volume.uuid) {
                Some(v) => v.plugged = Some(m),
                None if m.card || !m.volume.read_only => out.push(VolumeRow { uuid: m.volume.uuid.clone(), name: m.volume.name.clone(), online: true, count: 0, roots: Vec::new(), plugged: Some(m) }),
                None => {}
            }
        }
        out
    }

    /// « Imports récents » et les derniers, un par un.
    fn recent_imports(&mut self, ui: &mut Ui) {
        if self.facets.recent == 0 {
            return;
        }
        const KEY: &str = "imports";
        let closed = self.closed.contains(KEY);
        let r = self.row(ui, 0, "sh-import", tr("Imports récents"), Some(self.facets.recent), self.scope == Scope::Recent, Some(!closed), false);
        if r.clicked() {
            if r.interact_pointer_pos().is_some_and(|p| p.x < r.rect.min.x + 12.0) {
                if !self.closed.remove(KEY) {
                    self.closed.insert(KEY.into());
                }
            } else {
                self.look_at(Scope::Recent);
            }
        }
        if closed {
            return;
        }
        let since = date::now() - shelfcraft_core::import::RECENT;
        let list: Vec<Import> = self.engine.library().imports.values().rev().filter(|i| i.at >= since && self.facets.imports.contains_key(&i.id)).take(5).cloned().collect();
        for i in list {
            let scope = Scope::Import(i.id);
            let day = date::show(i.at + self.engine.platform().local_offset(i.at), false);
            let n = self.facets.imports.get(&i.id).copied();
            if self.row(ui, 1, if i.mode == ImportMode::Index { "sh-drive" } else { "sh-card" }, &format!("{day}  {}", i.volume), n, self.scope == scope, None, false).clicked() {
                self.look_at(scope);
            }
        }
    }

    fn volume(&mut self, ui: &mut Ui, v: &VolumeRow) {
        ui.add_space(5.0);
        let scope = Scope::Volume(v.uuid.clone());
        let icon = if v.online { "sh-drive" } else { "sh-plug-off" };
        let label = if v.online { v.name.clone() } else { tf!("{nom} (hors ligne)", nom = v.name) };
        let card = v.plugged.as_ref().is_some_and(|m| m.card);
        let r = self.row(ui, 0, if card { "sh-card" } else { icon }, &label, (!v.roots.is_empty()).then_some(v.count), self.scope == scope, None, !v.online);
        if let Some(m) = &v.plugged {
            // Par-dessus la ligne, à gauche du nombre de photos.
            let x = r.rect.max.x - if v.roots.is_empty() { 14.0 } else { 22.0 + v.count.to_string().len() as f32 * 7.0 };
            let at = Rect::from_center_size(pos2(x, r.rect.center().y), vec2(22.0, 21.0));
            let tip = tf!("Éjecter « {nom} »", nom = v.name);
            let b = ui.scope_builder(egui::UiBuilder::new().max_rect(at), |ui| self.icon_button_at(ui, "sh-eject", at.size(), 13.0, false, &tip)).inner;
            if b.clicked() {
                self.eject(&v.uuid);
            }
            r.context_menu(|ui| self.volume_menu(ui, m));
        }
        if r.clicked() {
            match &v.plugged {
                Some(m) if v.roots.is_empty() => self.open_import(Some(&m.volume.mount.clone())),
                _ => self.look_at(scope),
            }
        }
        for rows in &v.roots {
            // Profondeur à partir de laquelle les lignes sont repliées.
            let mut hidden = usize::MAX;
            for (k, f) in rows.iter().enumerate() {
                if f.depth > hidden {
                    continue;
                }
                hidden = usize::MAX;
                let key = format!("{}:{}", v.uuid, f.path);
                let parent = rows.get(k + 1).is_some_and(|n| n.depth > f.depth);
                let closed = self.closed.contains(&key);
                if parent && closed {
                    hidden = f.depth;
                }
                let on = f.id.is_some_and(|i| self.scope == Scope::Folder(i));
                let r = self.row(ui, f.depth + 1, "sh-folder", &f.name, Some(f.count), on, parent.then_some(!closed), !v.online);
                if r.clicked() {
                    let arrow = r.interact_pointer_pos().is_some_and(|p| p.x < r.rect.min.x + 14.0 * (f.depth + 1) as f32 + 12.0);
                    if parent && arrow {
                        if !self.closed.remove(&key) {
                            self.closed.insert(key);
                        }
                    } else if let Some(i) = f.id {
                        self.look_at(Scope::Folder(i));
                    }
                }
                r.context_menu(|ui| self.folder_menu(ui, v, f));
            }
        }
    }

    fn volume_menu(&mut self, ui: &mut Ui, m: &shelfcraft_engine::Mounted) {
        ui.set_min_width(220.0);
        if ui.button(tr("Importer…")).clicked() {
            self.open_import(Some(&m.volume.mount));
            ui.close();
        }
        if ui.button(tr("Éjecter")).clicked() {
            self.eject(&m.volume.uuid);
            ui.close();
        }
        ui.separator();
        faint(ui, tr("Quand il est branché"));
        let now = self.settings.volumes.get(&m.volume.uuid).map(|r| r.on_plug).unwrap_or_default();
        for (r, l) in [(OnPlug::Ask, tr("Toujours proposer")), (OnPlug::Index, tr("Indexer sur place")), (OnPlug::Ignore, tr("Ignorer ce volume"))] {
            if ui.radio(now == r, l).clicked() {
                self.set_rule(&m.volume, r);
                ui.close();
            }
        }
    }

    fn folder_menu(&mut self, ui: &mut Ui, v: &VolumeRow, f: &FolderRow) {
        ui.set_min_width(220.0);
        let path = self.engine.library().resolve(&v.uuid, &f.path);
        if ui.add_enabled(path.is_some(), egui::Button::new(tr("Montrer dans le Finder"))).clicked() {
            if let Some(p) = path {
                self.engine.platform().reveal(&p);
            }
            ui.close();
        }
        if let Some(id) = f.id
            && ui.button(tr("Ranger ces photos par règles…")).clicked()
        {
            ui.close();
            self.open_sort(Some(Scope::Folder(id)), None);
        }
        if let Some(id) = f.id
            && ui.button(tr("Localiser le dossier…")).clicked()
        {
            ui.close();
            self.locate(id);
        }
        if let Some(s) = f.source {
            ui.separator();
            if ui.button(tr("Retirer de la bibliothèque…")).clicked() {
                self.dialogs.push(Dialog::RemoveSource(s, f.name.clone()));
                ui.close();
            }
        }
    }

    pub fn locate(&mut self, id: FolderId) {
        let Some(p) = rfd::FileDialog::new().set_title(tr("Où est ce dossier maintenant ?")).pick_folder() else { return };
        if let Err(e) = self.engine.locate(id, &p) {
            self.error(tr("Localiser le dossier…"), e);
        }
    }

    /// Ligne d'arborescence. `open` : flèche de repli.
    pub fn row(&mut self, ui: &mut Ui, depth: usize, icon: &str, name: &str, count: Option<usize>, on: bool, open: Option<bool>, dim: bool) -> egui::Response {
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 23.0), Sense::click());
        if on || resp.hovered() {
            ui.painter().rect_filled(r, 4.0, if on { theme::selected() } else { theme::hover() });
        }
        let x = r.min.x + 14.0 * depth as f32 + 4.0;
        if let Some(o) = open {
            self.icons.paint(ui.painter(), if o { "chevron-down" } else { "chevron-right" }, pos2(x, r.center().y), 11.0, theme::faint());
        }
        let c = if on { theme::accent() } else { theme::faint() };
        self.icons.paint(ui.painter(), icon, pos2(x + 15.0, r.center().y), 14.0, c);
        let n = count.map(|n| n.to_string()).unwrap_or_default();
        let w = 9.0 + n.len() as f32 * 7.0;
        text_in(ui, Rect::from_min_max(pos2(x + 27.0, r.min.y), pos2(r.max.x - w, r.max.y)), name, 12.5, if dim { theme::faint() } else { theme::text() }, Align2::LEFT_CENTER);
        text_in(ui, Rect::from_min_max(pos2(r.max.x - w, r.min.y), pos2(r.max.x - 5.0, r.max.y)), &n, 11.0, theme::faint(), Align2::RIGHT_CENTER);
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, name));
        resp
    }

    // --- Informations ----------------------------------------------------------------------------

    fn shown_photo(&self, ui: &mut Ui) -> Option<Photo> {
        let p = self.active.and_then(|id| self.engine.library().get(id).cloned());
        if p.is_none() {
            faint(ui, tr("Aucune photo choisie."));
        }
        p
    }

    pub fn rating_panel(&mut self, ui: &mut Ui) {
        if let Some(p) = self.shown_photo(ui) {
            self.histogram(ui, &p);
            self.marks_panel(ui, &p);
        }
    }

    pub fn metadata_panel(&mut self, ui: &mut Ui) {
        if let Some(p) = self.shown_photo(ui) {
            self.details(ui, &p);
        }
    }

    fn histogram(&mut self, ui: &mut Ui, p: &Photo) {
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 84.0), Sense::hover());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, tr("Histogramme")));
        ui.painter().rect_filled(r, 4.0, Color32::from_rgb(0x16, 0x19, 0x20));
        if !self.textures.thumb(p.id, p.print).1 && !p.missing && !self.want_thumbs.contains(&p.id) {
            self.want_thumbs.push(p.id);
            self.visible.insert(p.id);
        }
        let Some(h) = self.textures.thumb(p.id, p.print).0.and_then(|t| t.histogram.as_deref()) else { return };
        let a = r.shrink2(vec2(4.0, 5.0));
        // Les trois canaux s'additionnent : gris où ils se recouvrent.
        for (k, c) in [(0, Color32::from_rgb(210, 60, 60)), (1, Color32::from_rgb(60, 180, 80)), (2, Color32::from_rgb(70, 110, 230))] {
            let mut m = egui::Mesh::default();
            let c = Color32::from_rgb_additive(c.r() / 2 + 20, c.g() / 2 + 20, c.b() / 2 + 20);
            for (i, v) in h[k].iter().enumerate() {
                let x = a.min.x + a.width() * i as f32 / 63.0;
                m.colored_vertex(pos2(x, a.max.y - v * a.height()), c);
                m.colored_vertex(pos2(x, a.max.y), c);
                if i > 0 {
                    let b = i as u32 * 2;
                    m.add_triangle(b - 2, b - 1, b);
                    m.add_triangle(b - 1, b, b + 1);
                }
            }
            ui.painter().add(m);
        }
    }

    fn marks_panel(&mut self, ui: &mut Ui, p: &Photo) {
        let ctx = ui.ctx().clone();
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            for (f, icon, tint) in [(Flag::Pick, "sh-flag-fill", theme::accent()), (Flag::Reject, "sh-reject", theme::bad())] {
                let on = p.marks.flag == f;
                let cmd = Cmd::Flag(f);
                let tip = format!("{}  ({})", commands::label(&cmd), commands::shortcut_text(&cmd));
                if self.icon_button_in(ui, icon, vec2(26.0, 24.0), 15.0, on, Some(tint), &tip).clicked() {
                    self.run(&ctx, Cmd::Flag(if on { Flag::None } else { f }));
                }
            }
            ui.add_space(4.0);
            if let Some(n) = self.stars(ui, p.marks.rating, 15.0, tr("Étoile")) {
                self.run(&ctx, Cmd::Rating(if n == p.marks.rating { 0 } else { n }));
            }
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            for l in Label::ALL {
                if label_dot(ui, Some(l), p.marks.label == Some(l), 14.0).clicked() {
                    self.run(&ctx, Cmd::Label(Some(l)));
                }
            }
            ui.add_space(6.0);
            self.cmd_button(ui, "rotate-ccw", 14.0, false, Cmd::RotateLeft);
            self.cmd_button(ui, "rotate-cw", 14.0, false, Cmd::RotateRight);
        });
    }

    /// Recalculés quand la sélection ou les notes changent, pas à chaque image ; à côté pour une grosse
    /// sélection, et les précédents restent affichés en attendant.
    fn words_of_selection(&mut self) -> (std::collections::BTreeMap<String, usize>, usize) {
        let rev = self.engine.library().rev;
        let alone = matches!(self.mode, Mode::Compare | Mode::Survey);
        let key = (rev, self.active, alone, self.selected.len(), self.selected.first().copied(), self.selected.last().copied());
        if self.words.key != Some(key) && !self.view_pending() {
            let chosen = || self.selected.iter().copied().collect::<Vec<PhotoId>>();
            if !alone && self.selected.len() > crate::marks::MANY {
                if !self.worker.waiting[3] {
                    let ids = chosen();
                    self.worker.ask(crate::compute::Ask::Words(key, ids));
                }
            } else {
                let ids = if alone { self.active.into_iter().collect() } else { chosen() };
                let (list, n) = crate::compute::words(&self.engine, &ids);
                self.words.set(key, list, n);
            }
        }
        (self.words.list.clone(), self.words.count)
    }

    pub fn keywords_panel(&mut self, ui: &mut Ui) {
        if self.active.is_none() {
            return faint(ui, tr("Aucune photo choisie."));
        }
        // Mots de la sélection, avec le nombre de photos qui les portent.
        let (words, n) = self.words_of_selection();
        let ctx = ui.ctx().clone();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            for (w, count) in &words {
                let shown = w.replace('|', " › ");
                let t = if *count == n { shown.clone() } else { format!("{shown} ({count})") };
                let c = if *count == n { theme::text() } else { theme::faint() };
                let b = ui.add(egui::Button::new(RichText::new(format!("{t}  ×")).size(12.0).color(c)).corner_radius(10.0));
                let l = tf!("Retirer {mots}", mots = shown);
                b.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &l));
                if b.on_hover_text(&l).clicked() {
                    self.mark(&ctx, Change::RemoveKeywords(vec![w.clone()]));
                }
            }
        });
        if !words.is_empty() {
            ui.add_space(3.0);
        }
        self.keyword_field(ui);
    }

    fn keyword_field(&mut self, ui: &mut Ui) {
        let id = egui::Id::unique("keyword-field");
        // Le dernier mot tapé se complète ; les flèches et Entrée choisissent.
        let last = self.keyword.rsplit([',', ';']).next().unwrap_or("").trim().to_string();
        let q = keywords::fold(&last);
        let known: Vec<String> = if q.is_empty() { Vec::new() } else { self.facets.keywords.keys().filter(|k| keywords::fold(k).split('|').any(|p| p.trim().starts_with(&q)) && keywords::fold(k) != q).take(8).cloned().collect() };
        let open = ui.memory(|m| m.has_focus(id)) && !known.is_empty();
        let mut take = None;
        if open {
            let (down, up) = ui.input_mut(|i| (i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown), i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp)));
            // 0 : rien de choisi, le texte reste tel quel.
            let n = known.len();
            self.keyword_pick = (self.keyword_pick + down as usize + if up { n } else { 0 }) % (n + 1);
            if self.keyword_pick > 0 && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter) || i.consume_key(egui::Modifiers::NONE, egui::Key::Tab)) {
                take = known.get(self.keyword_pick - 1).cloned();
            }
        }
        let e = ui.add(TextEdit::singleline(&mut self.keyword).id(id).hint_text(tr("Ajouter : mer, Lieu|Paris")).desired_width(f32::INFINITY));
        if std::mem::take(&mut self.focus_keyword) {
            e.request_focus();
        }
        if e.changed() {
            self.keyword_pick = 0;
        }
        if open {
            let pick = self.keyword_pick;
            egui::Popup::from_response(&e).open(true).close_behavior(egui::PopupCloseBehavior::IgnoreClicks).gap(2.0).show(|ui| {
                ui.set_width(e.rect.width() - 12.0);
                for (k, w) in known.iter().enumerate() {
                    if ui.selectable_label(pick == k + 1, w.replace('|', " › ")).clicked() {
                        take = Some(w.clone());
                    }
                }
            });
        }
        if let Some(w) = take {
            let head = self.keyword.rfind([',', ';']).map_or(0, |k| k + 1);
            let text = format!("{}{w}", &self.keyword[..head]);
            self.add_keywords(&ui.ctx().clone(), &text);
            self.keyword.clear();
            self.keyword_pick = 0;
            e.request_focus();
        } else if e.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            let t = std::mem::take(&mut self.keyword);
            self.add_keywords(&ui.ctx().clone(), &t);
            e.request_focus();
        }
        let n = self.words.count;
        if n > 1 {
            faint(ui, &tn!(n, "Pour la photo choisie", "Pour les {n} photos choisies"));
        }
    }

    fn details(&mut self, ui: &mut Ui, p: &Photo) {
        let offline = self.engine.library().is_offline(p);
        for (on, icon, text) in [
            (p.missing, "sh-missing", tr("Fichier introuvable à cet endroit.").to_string()),
            (offline, "sh-plug-off", tr("Hors ligne : rebranche son disque pour l'ouvrir.").into()),
            (p.error.is_some(), "sc-warn", p.error.clone().unwrap_or_default()),
            (p.xmp_error.is_some(), "sc-warn", p.xmp_error.clone().unwrap_or_default()),
        ] {
            if on {
                ui.horizontal_top(|ui| {
                    self.icon(ui, icon, 14.0, theme::warn());
                    ui.add(egui::Label::new(RichText::new(text).size(12.0).color(theme::warn())).wrap());
                });
            }
        }
        if p.missing && ui.button(tr("Localiser le dossier…")).clicked() {
            self.locate(p.folder);
        }
        let around = self.around(p.id);
        for f in self.settings.fields.clone() {
            line(ui, f.name(), f.text(p, &around));
        }
        ui.add_space(6.0);
        if ui.add(egui::Button::new(RichText::new(tr("Choisir les infos…")).size(12.0)).min_size(vec2(ui.available_width(), 22.0))).clicked() {
            self.open_settings(crate::settings::Page::Info);
        }
    }
}

fn out_name(v: &str) -> String {
    v.into()
}

/// Une information : intitulé à gauche, valeur à droite.
fn line(ui: &mut Ui, name: &str, value: Option<String>) {
    let Some(v) = value.filter(|v| !v.is_empty()) else { return };
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 2.0);
        let (r, _) = ui.allocate_exact_size(vec2(78.0, 16.0), Sense::hover());
        text_in(ui, r, name, 12.0, theme::faint(), Align2::LEFT_CENTER);
        ui.add(egui::Label::new(RichText::new(v).size(12.0)).wrap().selectable(true));
    });
}

struct VolumeRow {
    uuid: String,
    name: String,
    online: bool,
    count: usize,
    roots: Vec<Vec<FolderRow>>,
    /// Branché, et peut être éjecté.
    plugged: Option<shelfcraft_engine::Mounted>,
}

struct FolderRow {
    id: Option<FolderId>,
    source: Option<i64>,
    name: String,
    depth: usize,
    count: usize,
    path: String,
}
