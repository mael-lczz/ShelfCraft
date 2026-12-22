//! Panneau des collections, et fenêtre qui en crée ou en modifie une.

use crate::app::App;
use crate::dialogs::Dialog;
use crate::filters::day;
use crate::theme;
use crate::widgets::*;
use egui::{ComboBox, RichText, TextEdit, Ui, vec2};
use shelfcraft_core::*;

/// Photos qu'on est en train de glisser.
pub struct Dragged(pub Vec<PhotoId>);

/// Collection en cours d'écriture.
pub struct Draft {
    /// `None` : une nouvelle.
    id: Option<CollectionId>,
    pub name: String,
    parent: Option<CollectionId>,
    pub content: Content,
    dates: [String; 2],
    /// Y mettre les photos choisies.
    with: bool,
    fresh: bool,
}

impl App {
    pub fn new_collection(&mut self, content: Content, parent: Option<CollectionId>) {
        let content = match content {
            // Les filtres en cours sont un bon point de départ.
            Content::Smart(_) => Content::Smart(Smart { filter: self.filter.clone(), folder: if let Scope::Folder(f) = self.scope { Some(f) } else { None } }),
            c => c,
        };
        let dates = self.dates.clone();
        self.dialogs.push(Dialog::Collection(Box::new(Draft { id: None, name: String::new(), parent, content, dates, with: self.selected.len() > 1, fresh: true })));
    }

    fn edit_collection(&mut self, id: CollectionId) {
        let Some(c) = self.engine.library().collections.get(&id).cloned() else { return };
        let dates = if let Content::Smart(s) = &c.content { [s.filter.from, s.filter.to].map(|d| d.map(|d| date::show(d, false)).unwrap_or_default()) } else { Default::default() };
        self.dialogs.push(Dialog::Collection(Box::new(Draft { id: Some(id), name: c.name, parent: c.parent, content: c.content, dates, with: false, fresh: true })));
    }

    fn delete_collection(&mut self, id: CollectionId) {
        let name = self.engine.library().collection(id).map(|c| c.name).unwrap_or_default();
        if self.engine.delete_collection(id, false) {
            self.toast(tf!("« {nom} » supprimée. Les photos restent ; ⌘Z annule.", nom = name));
        }
    }

    /// Ajoute les photos à un album, et le dit.
    pub fn collect(&mut self, id: CollectionId, photos: &[PhotoId], add: bool) {
        let name = self.engine.library().collection(id).map(|c| c.name).unwrap_or_default();
        match self.engine.collect(id, photos, add, false) {
            Ok(0) => self.toast(tr("Rien à changer.")),
            Ok(n) if add => self.toast(tn!(n, "{n} photo ajoutée à « {nom} »", "{n} photos ajoutées à « {nom} »", nom = name)),
            Ok(n) => self.toast(tn!(n, "{n} photo retirée de « {nom} »", "{n} photos retirées de « {nom} »", nom = name)),
            Err(e) => self.toast(e),
        }
        self.stale = true;
    }

    /// B : ajoute à la collection rapide, ou retire si tout y est déjà.
    pub fn quick(&mut self) {
        let ids = self.targets();
        let all = self.engine.library().members.get(&QUICK).is_some_and(|m| ids.iter().all(|i| m.contains(i)));
        if !ids.is_empty() {
            self.collect(QUICK, &ids, !all);
        }
    }

    /// Album affiché, dont on peut retirer des photos.
    pub fn shown_album(&self) -> Option<CollectionId> {
        let Scope::Collection(id) = self.scope else { return None };
        (self.engine.library().collection(id)?.content == Content::Album).then_some(id)
    }

    // --- Échange ---

    pub fn export_collections(&mut self) {
        let Some(p) = rfd::FileDialog::new().set_title(tr("Exporter les collections")).set_file_name("Collections ShelfCraft.json").save_file() else { return };
        match self.engine.export_collections().and_then(|j| settings::write_atomic(&p, j.as_bytes()).map_err(|e| e.to_string())) {
            Ok(()) => self.toast(tr("Collections exportées.")),
            Err(e) => self.error(tr("Exporter les collections"), e),
        }
    }
    pub fn import_collections(&mut self) {
        let Some(p) = rfd::FileDialog::new().set_title(tr("Importer des collections")).add_filter("JSON", &["json"]).pick_file() else { return };
        match std::fs::read_to_string(&p).map_err(|e| e.to_string()).and_then(|j| self.engine.import_collections(&j)) {
            Ok((n, 0)) => self.toast(tn!(n, "{n} collection importée.", "{n} collections importées.")),
            Ok((n, lost)) => self.error(tr("Importer des collections"), format!("{}\n{}", tn!(n, "{n} collection importée.", "{n} collections importées."), tn!(lost, "{n} photo n'est pas dans la bibliothèque : elle a été laissée de côté.", "{n} photos ne sont pas dans la bibliothèque : elles ont été laissées de côté."))),
            Err(e) => self.error(tr("Importer des collections"), e),
        }
    }

    // --- Panneau ---

    pub fn collections_panel(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 1.0;
        let quick = Collection::quick();
        self.collection_row(ui, &quick, 0);
        self.collection_rows(ui, None, 0);
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let label = RichText::new(tr("Nouvelle collection…")).size(12.5);
            if ui.add(egui::Button::new(label).min_size(vec2((ui.available_width() - 32.0).max(60.0), 24.0))).clicked() {
                self.new_collection(Content::Album, None);
            }
            let r = self.icon_button(ui, "sh-more", 14.0, false, tr("Autres actions"));
            egui::Popup::menu(&r).show(|ui| {
                ui.set_min_width(230.0);
                self.new_menu(ui, None);
                ui.separator();
                if ui.button(tr("Exporter les collections…")).clicked() {
                    self.export_collections();
                }
                if ui.button(tr("Importer des collections…")).clicked() {
                    self.import_collections();
                }
            });
        });
    }

    fn new_menu(&mut self, ui: &mut Ui, parent: Option<CollectionId>) {
        for (l, c) in [(tr("Nouvelle collection…"), Content::Album), (tr("Nouvelle collection dynamique…"), Content::Smart(Smart::default())), (tr("Nouvel ensemble…"), Content::Set)] {
            if ui.button(l).clicked() {
                self.new_collection(c, parent);
                ui.close();
            }
        }
    }

    fn collection_rows(&mut self, ui: &mut Ui, parent: Option<CollectionId>, depth: usize) {
        let list: Vec<Collection> = self.engine.library().children(parent).into_iter().cloned().collect();
        for c in list {
            self.collection_row(ui, &c, depth);
            if c.content == Content::Set && !self.closed.contains(&format!("set:{}", c.id)) {
                self.collection_rows(ui, Some(c.id), depth + 1);
            }
        }
    }

    fn collection_row(&mut self, ui: &mut Ui, c: &Collection, depth: usize) {
        let icon = match c.content {
            _ if c.id == QUICK => "sh-quick",
            Content::Album => "sh-album",
            Content::Set => "sh-set",
            Content::Smart(_) => "sh-smart",
        };
        let key = format!("set:{}", c.id);
        let open = (c.content == Content::Set).then(|| !self.closed.contains(&key));
        let scope = Scope::Collection(c.id);
        let n = self.counts.get(&c.id).copied();
        let r = self.row(ui, depth, icon, &c.name, n, self.scope == scope, open, false);
        if c.content == Content::Album {
            if r.dnd_hover_payload::<Dragged>().is_some() {
                ui.painter().rect_stroke(r.rect, 4.0, egui::Stroke::new(1.5, theme::accent()), egui::StrokeKind::Inside);
            }
            if let Some(d) = r.dnd_release_payload::<Dragged>() {
                self.collect(c.id, &d.0, true);
            }
        }
        if r.clicked() {
            let arrow = r.interact_pointer_pos().is_some_and(|p| p.x < r.rect.min.x + 14.0 * depth as f32 + 12.0);
            if open.is_some() && arrow {
                if !self.closed.remove(&key) {
                    self.closed.insert(key);
                }
            } else {
                self.look_at(scope);
            }
        }
        if r.double_clicked() && c.id != QUICK {
            self.edit_collection(c.id);
        }
        r.context_menu(|ui| {
            ui.set_min_width(230.0);
            if c.id == QUICK {
                let all: Vec<PhotoId> = self.engine.library().members.get(&QUICK).into_iter().flatten().copied().collect();
                if ui.add_enabled(!all.is_empty(), egui::Button::new(tr("Vider la collection rapide"))).clicked() {
                    self.collect(QUICK, &all, false);
                    ui.close();
                }
                return;
            }
            if c.content == Content::Set {
                self.new_menu(ui, Some(c.id));
                ui.separator();
            }
            if ui.button(tr("Ranger ces photos par règles…")).clicked() {
                self.open_sort(Some(Scope::Collection(c.id)), None);
                ui.close();
            }
            if ui.button(tr("Modifier…")).clicked() {
                self.edit_collection(c.id);
                ui.close();
            }
            if ui.button(tr("Supprimer")).clicked() {
                self.delete_collection(c.id);
                ui.close();
            }
        });
    }

    // --- Fenêtre ---

    /// Renvoie `true` quand la fenêtre peut se fermer.
    pub fn collection_body(&mut self, ui: &mut Ui, d: &mut Draft, enter: bool) -> bool {
        ui.heading(match (&d.content, d.id) {
            (_, Some(_)) => tr("Modifier la collection"),
            (Content::Album, _) => tr("Nouvelle collection"),
            (Content::Set, _) => tr("Nouvel ensemble"),
            (Content::Smart(_), _) => tr("Nouvelle collection dynamique"),
        });
        let field = |ui: &mut Ui, l: &str| {
            let (r, _) = ui.allocate_exact_size(vec2(64.0, 22.0), egui::Sense::hover());
            text_in(ui, r, l, 13.0, theme::faint(), egui::Align2::LEFT_CENTER);
        };
        ui.horizontal(|ui| {
            field(ui, tr("Nom"));
            let e = ui.add(TextEdit::singleline(&mut d.name).id(egui::Id::unique("collection-name")).desired_width(f32::INFINITY));
            if std::mem::take(&mut d.fresh) {
                e.request_focus();
            }
        });
        // Ensembles où la ranger.
        let sets: Vec<(CollectionId, String)> = {
            let lib = self.engine.library();
            let inside = d.id.map(|i| lib.below(i)).unwrap_or_default();
            lib.collections.values().filter(|c| c.content == Content::Set && !inside.contains(&c.id)).map(|c| (c.id, c.name.clone())).collect()
        };
        if !sets.is_empty() {
            ui.horizontal(|ui| {
                field(ui, tr("Dans"));
                let now = sets.iter().find(|s| Some(s.0) == d.parent).map_or(tr("Aucun ensemble"), |s| s.1.as_str());
                ComboBox::from_id_salt("collection-parent").width(220.0).selected_text(now).show_ui(ui, |ui| {
                    ui.selectable_value(&mut d.parent, None, tr("Aucun ensemble"));
                    for (id, n) in &sets {
                        ui.selectable_value(&mut d.parent, Some(*id), n);
                    }
                });
            });
        }
        match &mut d.content {
            Content::Smart(s) => {
                ui.add_space(4.0);
                faint(ui, tr("Elle réunit, à tout moment, les photos qui remplissent ces critères :"));
                self.criteria(ui, "smart", &mut s.filter, &mut d.dates);
                let here = s.folder.or(if let Scope::Folder(f) = self.scope { Some(f) } else { None });
                let name = here.and_then(|f| self.engine.library().folders.get(&f).map(|f| f.path.rsplit('/').next().unwrap_or_default().to_string()));
                if let (Some(f), Some(name)) = (here, name) {
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut s.folder, None, tr("Dans toute la bibliothèque"));
                        ui.radio_value(&mut s.folder, Some(f), tf!("Dans « {dossier} »", dossier = name));
                    });
                }
            }
            Content::Album if d.id.is_none() && !self.selected.is_empty() => {
                let l = tn!(self.selected.len(), "Y mettre la photo choisie", "Y mettre les {n} photos choisies");
                ui.checkbox(&mut d.with, l);
            }
            _ => {}
        }
        let mut close = false;
        ui.add_space(14.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if primary(ui, if d.id.is_some() { tr("Enregistrer") } else { tr("Créer") }) || enter {
                let photos = if d.with { self.chosen() } else { Vec::new() };
                let r = match d.id {
                    Some(id) => self.engine.edit_collection(Collection { id, parent: d.parent, name: d.name.clone(), content: d.content.clone() }, false).map(|()| id),
                    None => self.engine.create_collection(&d.name, d.parent, d.content.clone(), &photos, false),
                };
                match r {
                    Ok(id) => {
                        if d.content != Content::Set {
                            self.look_at(Scope::Collection(id));
                        }
                        self.stale = true;
                        close = true;
                    }
                    Err(e) => self.toast(e),
                }
            }
            close |= ui.button(tr("Annuler")).clicked();
        });
        close
    }

    /// Critères d'un filtre, avec les mêmes boutons que la barre.
    pub fn criteria(&mut self, ui: &mut Ui, id: &str, f: &mut Filter, dates: &mut [String; 2]) {
        std::mem::swap(&mut self.filter, f);
        std::mem::swap(&mut self.dates, dates);
        ui.push_id(id, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(5.0, 6.0);
                self.filter_marks(ui);
                self.filter_shot(ui, id);
                ui.add(TextEdit::singleline(&mut self.filter.query).hint_text(tr("Mots cherchés partout")).desired_width(180.0));
            });
        });
        self.filter.from = day(&self.dates[0]);
        self.filter.to = day(&self.dates[1]).map(|d| d + 86_399);
        std::mem::swap(&mut self.filter, f);
        std::mem::swap(&mut self.dates, dates);
    }
}
