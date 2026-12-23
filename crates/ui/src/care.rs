//! Catalogue et sauvegardes : vérifier, sauvegarder, revenir en arrière. Et reprendre un import
//! coupé net.

use crate::app::App;
use crate::dialogs::Dialog;
use crate::theme;
use crate::widgets::*;
use egui::{Align, Align2, Layout, Rect, RichText, ScrollArea, Sense, Ui, pos2, vec2};
use shelfcraft_core::*;
use shelfcraft_engine::{Backup, Interrupted};
use std::time::Duration;

#[derive(Default)]
pub struct CareView {
    list: Vec<Backup>,
    /// Sauvegarde choisie pour une restauration, à confirmer.
    pick: Option<Backup>,
    /// Une sauvegarde ou une vérification tournait à l'image précédente.
    busy: bool,
}

/// « 23/12/2026 11:45 · 12 340 photos · 48 Mo ».
fn line(b: &Backup, offset: i64) -> String {
    let when = date::show(b.at + offset, true);
    let photos = b.photos.map_or_else(|| tr("illisible").to_string(), |n| tn!(n, "{n} photo", "{n} photos"));
    format!("{}  ·  {photos}  ·  {}", &when[..when.len().saturating_sub(3)], crate::import::size_text(b.bytes))
}

/// Liste des sauvegardes ; renvoie celle dont on a cliqué « Restaurer… ».
fn backups(ui: &mut Ui, list: &[Backup], offset: impl Fn(i64) -> i64) -> Option<Backup> {
    let mut hit = None;
    ScrollArea::vertical().id_salt("backups").max_height(210.0).auto_shrink([false, true]).show(ui, |ui| {
        for b in list {
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
            let text = line(b, offset(b.at));
            let kind = if b.aside { format!("{text}  ·  {}", tr("remplacé par une restauration")) } else { text.clone() };
            text_in(ui, Rect::from_min_max(r.min + vec2(4.0, 0.0), pos2(r.max.x - 100.0, r.max.y)), &kind, 12.5, if b.photos.is_some() { theme::text() } else { theme::faint() }, Align2::LEFT_CENTER);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &text));
            if b.photos.is_some() {
                let at = Rect::from_center_size(pos2(r.max.x - 46.0, r.center().y), vec2(88.0, 23.0));
                let e = ui.put(at, egui::Button::new(RichText::new(tr("Restaurer…")).size(12.0)));
                e.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tf!("Restaurer la sauvegarde du {date}", date = text)));
                if e.clicked() {
                    hit = Some(b.clone());
                }
            }
        }
    });
    hit
}

/// Explique ce que fait une restauration ; `Some(true)` : confirmé.
fn confirm(ui: &mut Ui, b: &Backup, offset: i64) -> Option<bool> {
    ui.heading(tr("Revenir à cette sauvegarde ?"));
    ui.label(line(b, offset));
    faint(ui, tr("Le catalogue reviendra à ce jour-là : notes, collections, journal des opérations et activité des agents. ShelfCraft va se fermer puis se rouvrir."));
    faint(ui, tr("Tes photos et leurs fichiers .xmp ne changent pas : les notes écrites dans les .xmp seront relues. Le catalogue actuel est gardé dans la liste, au cas où."));
    ui.add_space(14.0);
    let mut out = None;
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if primary(ui, tr("Restaurer et rouvrir")) {
            out = Some(true);
        }
        if ui.button(tr("Annuler")).clicked() {
            out = Some(false);
        }
    });
    out
}

/// Prépare la restauration et relance l'app ; à l'appelant de fermer la fenêtre.
fn restore(b: &Backup) -> Result<(), String> {
    shelfcraft_engine::ask_restore(&b.path)?;
    shelfcraft_mcp::channel::launch(&["--attendre"])
}

impl App {
    pub fn open_care(&mut self) {
        self.dialogs.push(Dialog::Catalog(CareView { list: self.engine.backups(), ..Default::default() }));
    }

    fn offset(&self, at: i64) -> i64 {
        self.engine.platform().local_offset(at)
    }

    /// `true` : fermer la boîte.
    pub fn care_body(&mut self, ui: &mut Ui, v: &mut CareView, enter: bool) -> bool {
        if let Some(b) = v.pick.clone() {
            match confirm(ui, &b, self.offset(b.at)) {
                Some(true) if self.engine.importing() || self.engine.sorting() || self.engine.framing() => self.toast(tr("Une opération est en cours : attends qu'elle se termine.")),
                Some(true) => match restore(&b) {
                    Ok(()) => {
                        self.leave = true;
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                        return true;
                    }
                    Err(e) => self.error(tr("Restaurer le catalogue"), e),
                },
                Some(false) => v.pick = None,
                None => {}
            }
            return false;
        }
        let care = self.engine.care();
        if v.busy && !care.busy {
            v.list = self.engine.backups();
        }
        v.busy = care.busy;
        ui.heading(tr("Catalogue et sauvegardes"));
        faint(ui, tr("Le catalogue contient tes notes, tes collections et le journal. Il est vérifié et sauvegardé une fois par jour, à l'ouverture de l'app."));
        ui.add_space(4.0);
        if let Some((at, r)) = &care.checked {
            let when = date::show(at + self.offset(*at), true);
            match r {
                Ok(n) => faint(ui, &tf!("Vérifié le {date} : tout va bien, {n} photos.", date = when, n = n)),
                Err(e) => drop(ui.label(RichText::new(tf!("Le catalogue est abîmé : {e}. Choisis une sauvegarde ci-dessous.", e = e)).color(theme::warn()))),
            }
        }
        if let Some(Err(e)) = &care.saved {
            ui.label(RichText::new(tf!("La dernière sauvegarde a échoué : {e}", e = e)).color(theme::warn()));
        }
        ui.horizontal(|ui| {
            if ui.add_enabled(!care.busy, egui::Button::new(tr("Sauvegarder maintenant"))).clicked() {
                self.engine.back_up();
                v.busy = true;
            }
            if ui.add_enabled(!care.busy, egui::Button::new(tr("Vérifier"))).clicked() {
                self.engine.check_catalog();
                v.busy = true;
            }
            if care.busy {
                faint(ui, tr("En cours…"));
                ui.ctx().request_repaint_after(Duration::from_millis(100));
            }
        });
        section(ui, tr("Sauvegardes"));
        if v.list.is_empty() {
            faint(ui, tr("Aucune pour l'instant."));
        }
        let e = self.engine.clone();
        if let Some(b) = backups(ui, &v.list, |t| e.platform().local_offset(t)) {
            v.pick = Some(b);
        }
        ui.horizontal(|ui| {
            faint(ui, tr("Nombre gardé"));
            let d = ui.add(egui::DragValue::new(&mut self.settings.backups).range(1..=60));
            if d.changed() {
                self.keep_settings();
            }
        });
        let mut close = false;
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| close |= primary(ui, tr("Fermer")) || enter && !ui.ctx().text_edit_focused());
        close
    }

    /// Au lancement : ce qu'une fermeture brutale ou une restauration a laissé à dire.
    pub fn watch_care(&mut self) {
        if let Some(i) = self.engine.interrupted_import() {
            self.dialogs.push(Dialog::Resume(Box::new(i)));
        }
        if !std::mem::replace(&mut self.told_restore, true) {
            match self.engine.care().restored {
                Some(Ok(())) => self.toast(tr("Catalogue restauré.")),
                Some(Err(e)) => self.error(tr("Restaurer le catalogue"), tf!("Rien n'a changé. {e}", e = e)),
                None => {}
            }
        }
    }

    /// `true` : fermer.
    pub fn resume_body(&mut self, ui: &mut Ui, i: &Interrupted, enter: bool) -> bool {
        ui.heading(tr("Un import a été interrompu"));
        ui.label(if i.done == 0 { tf!("Aucune des {total} photos venant de « {nom} » n'était encore copiée.", total = i.total, nom = i.from) } else { tf!("{n} photos sur {total} venant de « {nom} » étaient copiées. Elles sont complètes, et déjà dans la bibliothèque.", n = i.done, total = i.total, nom = i.from) });
        let there = i.root.is_dir();
        faint(ui, if there { tr("La fenêtre d'import va s'ouvrir avec les mêmes réglages. Ce qui est déjà copié sera décoché.") } else { tr("Rebranche la carte ou le disque pour copier le reste.") });
        ui.add_space(14.0);
        let mut close = false;
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_enabled_ui(there, |ui| {
                if primary(ui, tr("Reprendre…")) || enter && there {
                    self.resume_import(i);
                    close = true;
                }
            });
            close |= ui.button(tr("Plus tard")).clicked();
        });
        close
    }
}

/// Le catalogue ne s'ouvre pas : ses sauvegardes, depuis la page d'explication.
#[derive(Default)]
pub struct Rescue {
    /// Pour l'heure locale.
    platform: Option<std::sync::Arc<dyn Platform>>,
    list: Option<Vec<Backup>>,
    pick: Option<Backup>,
    error: Option<String>,
}

impl Rescue {
    pub fn new(platform: std::sync::Arc<dyn Platform>) -> Rescue {
        Rescue { platform: Some(platform), ..Default::default() }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        let clock = self.platform.clone();
        let offset = |t: i64| clock.as_ref().map_or(0, |p| p.local_offset(t));
        let list = self.list.get_or_insert_with(shelfcraft_engine::backups);
        if let Some(b) = self.pick.clone() {
            match confirm(ui, &b, offset(b.at)) {
                Some(true) => match restore(&b) {
                    Ok(()) => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close),
                    Err(e) => (self.error, self.pick) = (Some(e), None),
                },
                Some(false) => self.pick = None,
                None => {}
            }
            return;
        }
        if let Some(e) = &self.error {
            ui.label(RichText::new(e).color(theme::warn()));
        }
        if list.is_empty() {
            return faint(ui, tr("Il n'y a aucune sauvegarde. Quitte l'app, puis déplace le fichier « catalogue.sqlite » ailleurs : ShelfCraft en créera un nouveau et relira tes notes dans les fichiers .xmp."));
        }
        section(ui, tr("Sauvegardes"));
        if let Some(b) = backups(ui, list, offset) {
            self.pick = Some(b);
        }
    }
}
