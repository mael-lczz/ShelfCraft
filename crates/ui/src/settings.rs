//! Fenêtre « Préférences ».

use crate::agents::rows;
use crate::app::App;
use crate::dialogs::Dialog;
use crate::theme;
use crate::widgets::*;
use egui::{DragValue, RichText, Ui, vec2};
use shelfcraft_core::settings::{Theme, XmpMode};
use shelfcraft_core::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Page {
    General,
    Info,
    Folders,
    Import,
    Metadata,
    Keys,
    Agents,
}

impl Page {
    const ALL: [Page; 7] = [Page::General, Page::Info, Page::Folders, Page::Import, Page::Metadata, Page::Keys, Page::Agents];
    fn label(self) -> (&'static str, &'static str) {
        match self {
            Page::General => ("settings", tr("Général")),
            Page::Info => ("info", tr("Infos affichées")),
            Page::Folders => ("sh-folder", tr("Dossiers et cache")),
            Page::Import => ("sh-import", tr("Import")),
            Page::Metadata => ("sh-tag", tr("Métadonnées (XMP)")),
            Page::Keys => ("sc-keys", tr("Raccourcis clavier")),
            Page::Agents => ("sh-agent", tr("Agents IA (MCP)")),
        }
    }
}

fn column(ui: &mut Ui, id: &str, w: f32, h: f32, add: impl FnOnce(&mut Ui)) {
    ui.vertical(|ui| {
        ui.set_width(w);
        egui::ScrollArea::vertical().id_salt(id).max_height(h).min_scrolled_height(h).auto_shrink([false, false]).show(ui, add);
    });
}

impl App {
    pub fn open_settings(&mut self, page: Page) {
        self.open_page(page);
        self.dialogs.push(Dialog::Settings(page));
    }

    fn open_page(&mut self, page: Page) {
        if page == Page::Agents {
            self.agents_asked();
            self.agent_rows = rows();
        }
        self.recording = None;
    }

    pub fn settings_body(&mut self, ui: &mut Ui, page: &mut Page) {
        ui.heading(tr("Préférences"));
        ui.add_space(6.0);
        let h = (ui.ctx().content_rect().height() - 190.0).clamp(260.0, 440.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            let w = ui.available_width() - 194.0;
            column(ui, "settings-pages", 180.0, h, |ui| {
                for p in Page::ALL {
                    let (icon, name) = p.label();
                    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), egui::Sense::click());
                    if *page == p || resp.hovered() {
                        ui.painter().rect_filled(r, 5.0, if *page == p { theme::selected() } else { theme::hover() });
                    }
                    let c = if *page == p { theme::accent() } else { theme::muted() };
                    self.icons.paint(ui.painter(), icon, r.left_center() + vec2(16.0, 0.0), 14.0, c);
                    let t = egui::Rect::from_min_max(r.min + vec2(32.0, 0.0), r.max);
                    text_in(ui, t, name, 13.0, theme::text(), egui::Align2::LEFT_CENTER);
                    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, *page == p, name));
                    if resp.clicked() {
                        *page = p;
                        self.open_page(p);
                    }
                }
            });
            column(ui, &format!("settings-{page:?}"), w, h, |ui| match *page {
                Page::General => self.settings_general(ui),
                Page::Info => self.settings_info(ui),
                Page::Folders => self.settings_folders(ui),
                Page::Import => self.settings_import(ui),
                Page::Metadata => self.settings_metadata(ui),
                Page::Keys => self.settings_keys(ui),
                Page::Agents => self.settings_agents(ui),
            });
        });
    }

    pub fn lang_row(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let now = i18n::ui();
            for l in Lang::all() {
                if ui.selectable_label(now == l, l.name()).clicked() && now != l {
                    self.set_ui_lang(Some(l));
                }
            }
        });
    }

    pub fn theme_row(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            for (t, l) in [(Theme::Dark, tr("Sombre")), (Theme::Light, tr("Clair")), (Theme::System, tr("Comme le système"))] {
                if ui.selectable_label(self.settings.theme == t, l).clicked() && self.settings.theme != t {
                    self.settings.theme = t;
                    theme::choose(ui.ctx(), t);
                    self.keep_settings();
                }
            }
        });
    }

    fn settings_general(&mut self, ui: &mut Ui) {
        section(ui, tr("Langue de l'interface"));
        self.lang_row(ui);
        section(ui, tr("Thème"));
        self.theme_row(ui);
        divider(ui);
        section(ui, tr("Tri au clavier"));
        let mut on = self.settings.auto_advance;
        if ui.checkbox(&mut on, tr("Toujours passer à la photo suivante après une note")).changed() {
            self.settings.auto_advance = on;
            self.keep_settings();
        }
        faint(ui, tr("Sinon, seulement quand Verr. Maj est enclenché, comme dans Lightroom."));
        let mut pairs = self.settings.pairs;
        if ui.checkbox(&mut pairs, tr("Grouper chaque RAW et son JPEG dans une pile")).changed() {
            self.settings.pairs = pairs;
            self.stale = true;
            self.keep_settings();
        }
        divider(ui);
        section(ui, tr("Mises à jour"));
        self.updates_box(ui);
        if ui.button(tr("Vérifier maintenant")).clicked() {
            self.check_updates(&ui.ctx().clone());
        }
    }

    /// Champs du panneau des métadonnées et des deux jeux posés sur la photo.
    fn settings_info(&mut self, ui: &mut Ui) {
        let id = egui::Id::unique("info-list");
        let mut which: usize = ui.data(|d| d.get_temp(id)).unwrap_or(0);
        ui.horizontal(|ui| {
            for (k, l) in [tr("Panneau Métadonnées"), tr("Sur la photo : jeu 1"), tr("Sur la photo : jeu 2")].into_iter().enumerate() {
                if ui.selectable_label(which == k, l).clicked() {
                    which = k;
                }
            }
        });
        ui.data_mut(|d| d.insert_temp(id, which));
        faint(ui, &if which == 0 { tr("Coche ce que tu veux voir ; les flèches changent l'ordre.").to_string() } else { tf!("La touche {touche} passe du jeu 1 au jeu 2, puis à aucune info.", touche = crate::commands::shortcut_text(&crate::commands::Cmd::Overlays)) });
        ui.add_space(4.0);
        let s = &mut self.settings;
        let mut list = if which == 0 { s.fields.clone() } else { s.info_sets[which - 1].clone() };
        let before = list.clone();
        let rest: Vec<Field> = Field::ALL.into_iter().filter(|f| !list.contains(f)).collect();
        for (k, f) in before.iter().enumerate() {
            ui.horizontal(|ui| {
                let mut on = true;
                if ui.checkbox(&mut on, f.name()).changed() {
                    list.retain(|x| x != f);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    for (icon, by, tip) in [("chevron-down", 1, tr("Descendre")), ("chevron-up", -1, tr("Monter"))] {
                        let to = k as isize + by;
                        let ok = (0..before.len() as isize).contains(&to);
                        if ui.add_enabled_ui(ok, |ui| self.icon_button(ui, icon, 12.0, false, &format!("{tip} {}", f.name()))).inner.clicked() {
                            list.swap(k, to as usize);
                        }
                    }
                });
            });
        }
        divider(ui);
        for f in rest {
            let mut on = false;
            if ui.checkbox(&mut on, f.name()).changed() {
                list.push(f);
            }
        }
        if ui.button(tr("Rétablir la liste d'origine")).clicked() {
            list = if which == 0 { field::panel() } else { field::overlays()[which - 1].clone() };
        }
        if list != before {
            if which == 0 { self.settings.fields = list } else { self.settings.info_sets[which - 1] = list }
            self.keep_settings();
        }
    }

    fn settings_folders(&mut self, ui: &mut Ui) {
        section(ui, tr("Dossiers suivis"));
        let list: Vec<(Source, String, bool)> = {
            let lib = self.engine.library();
            let name = |s: &Source| lib.resolve(&s.volume, &s.path).map(|p| p.display().to_string()).unwrap_or_else(|| format!("{} / {}", lib.volumes.get(&s.volume).map_or("?", |v| v.0.as_str()), s.path));
            lib.sources.iter().filter(|s| s.active).map(|s| (s.clone(), name(s), lib.online(&s.volume))).collect()
        };
        if list.is_empty() {
            faint(ui, tr("Aucun dossier pour l'instant."));
        }
        for (s, name, online) in list {
            ui.horizontal(|ui| {
                let w = ui.available_width() - 34.0;
                let (r, resp) = ui.allocate_exact_size(vec2(w, 24.0), egui::Sense::hover());
                let t = if online { name.clone() } else { tf!("{nom} (hors ligne)", nom = name) };
                text_in(ui, r, &t, 13.0, if online { theme::text() } else { theme::faint() }, egui::Align2::LEFT_CENTER);
                resp.on_hover_text(&name);
                if self.icon_button(ui, "x", 12.0, false, tr("Retirer de la bibliothèque…")).clicked() {
                    self.dialogs.push(Dialog::RemoveSource(s.id, s.path.rsplit('/').next().unwrap_or(&s.path).into()));
                }
            });
        }
        if ui.button(tr("Ajouter un dossier…")).clicked() {
            self.add_folder();
        }
        divider(ui);
        section(ui, tr("Cache des vignettes"));
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr("Taille maximale")).color(theme::faint()));
            let mut go = self.settings.cache_mb as f64 / 1000.0;
            let d = ui.add(DragValue::new(&mut go).range(0.2..=200.0).speed(0.1).max_decimals(1).suffix(format!(" {}", tr("Go"))));
            if d.changed() {
                self.settings.cache_mb = (go * 1000.0) as u64;
            }
            if d.drag_stopped() || d.lost_focus() {
                self.keep_settings();
            }
            let used = i18n::ui().number(self.engine.cache_size() as f64 / 1e6, 0);
            faint(ui, &tf!("{n} Mo utilisés", n = used));
            if ui.button(tr("Vider le cache")).clicked() {
                match self.engine.clear_cache() {
                    Ok(()) => self.toast(tr("Cache vidé. Les vignettes seront refaites au besoin.")),
                    Err(e) => self.error(tr("Vider le cache"), e),
                }
            }
        });
        faint(ui, tr("Les vignettes sont dans le dossier Caches de macOS et se refont toutes seules, sauf celles d'un disque débranché : elles reviennent quand il est rebranché."));
    }

    fn settings_import(&mut self, ui: &mut Ui) {
        section(ui, tr("Quand une carte ou un disque est branché"));
        for (o, l) in [(Offer::Window, tr("Ouvrir une fenêtre")), (Offer::Banner, tr("Afficher un bandeau, sans interrompre le tri")), (Offer::Never, tr("Ne rien proposer"))] {
            if ui.radio(self.settings.offer == o, l).clicked() && self.settings.offer != o {
                self.settings.offer = o;
                self.keep_settings();
            }
        }
        faint(ui, tr("Fichier › Importer des photos… reste toujours disponible."));
        divider(ui);
        section(ui, tr("Disques avec un choix particulier"));
        if self.settings.volumes.is_empty() {
            faint(ui, tr("Aucun. Le choix se fait quand un disque est branché, ou d'un clic droit sur son nom."));
        }
        let mut forget = None;
        for (id, r) in &self.settings.volumes.clone() {
            ui.horizontal(|ui| {
                let what = if r.on_plug == OnPlug::Ignore { tr("ignoré") } else { tr("indexé sur place") };
                ui.label(format!("{} : {what}", r.name));
                if self.icon_button(ui, "x", 12.0, false, tr("Proposer à nouveau")).clicked() {
                    forget = Some(id.clone());
                }
            });
        }
        if let Some(id) = forget {
            self.settings.volumes.remove(&id);
            self.keep_settings();
        }
    }

    fn settings_metadata(&mut self, ui: &mut Ui) {
        section(ui, tr("Écriture des fichiers XMP"));
        for (m, l) in [(XmpMode::Auto, tr("Tout de suite, après chaque changement")), (XmpMode::Manual, tr("À la demande, avec « Enregistrer les métadonnées » (⌘S)"))] {
            if ui.radio(self.settings.xmp == m, l).clicked() && self.settings.xmp != m {
                self.settings.xmp = m;
                self.keep_settings();
            }
        }
        faint(ui, tr("Les notes sont toujours dans le catalogue. Le fichier .xmp posé à côté de chaque photo les transmet aux autres apps, sans toucher à leurs propres réglages."));
        divider(ui);
        section(ui, tr("Nom des couleurs"));
        for (fr, l) in [(false, tr("Anglais (Red, Yellow…) : LightCraft, Lightroom en anglais")), (true, tr("Français (Rouge, Jaune…) : Lightroom Classic en français"))] {
            if ui.radio(self.settings.french_labels == fr, l).clicked() && self.settings.french_labels != fr {
                self.settings.french_labels = fr;
                self.keep_settings();
            }
        }
        faint(ui, tr("Les deux sont compris à la lecture. Le changement vaut pour les prochaines couleurs posées."));
        divider(ui);
        section(ui, tr("Notes dans les photos"));
        self.embed_kinds(ui);
    }
}
