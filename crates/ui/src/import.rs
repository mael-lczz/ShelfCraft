//! Fenêtre d'import : ce que contient une carte, ce qu'on en prend, où cela va.

use crate::app::{App, Mode};
use crate::dialogs::Dialog;
use crate::grid::{fit, paint_photo};
use crate::theme;
use crate::widgets::*;
use egui::{Align, Align2, Color32, Frame, Key, Layout, Margin, Panel, Rect, RichText, ScrollArea, Sense, Stroke, TextEdit, Ui, pos2, vec2};
use shelfcraft_core::rename::{DateStyle, Template, Var, localize};
use shelfcraft_core::*;
use shelfcraft_engine::{Ask, Browse, Engine, Mounted, Phase, Plan, Preview};
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub struct ImportView {
    pub browse: Option<Arc<Browse>>,
    /// Cases changées par l'utilisateur ; sinon, tout sauf ce qui est déjà importé.
    pub over: HashMap<PhotoId, bool>,
    /// Change avec les cases.
    ticks: u64,
    pub mode: ImportMode,
    pub rename: bool,
    pub first: u32,
    pub keywords: String,
    /// Photos par date, et jours : premier numéro et suivant.
    order: Vec<usize>,
    days: Vec<(i64, Range<usize>)>,
    sorted: Option<(u64, Instant)>,
    last: Option<PhotoId>,
    preview: Preview,
    asked: (Vec<PhotoId>, Instant),
    /// Nom d'un modèle en cours de saisie ; `Some(k)` : on renomme le modèle `k`.
    naming: Option<(Option<usize>, String)>,
}

/// Ce qu'une case montre.
struct Cell {
    id: PhotoId,
    name: String,
    orientation: Orientation,
    known: bool,
    read: bool,
    error: bool,
    on: bool,
}

#[derive(Default)]
struct Totals {
    photos: usize,
    on: usize,
    bytes: u64,
    known: usize,
    videos: usize,
    done: bool,
    read: usize,
    error: Option<String>,
}

pub fn size_text(bytes: u64) -> String {
    let l = i18n::ui();
    if bytes < 1_000_000 {
        return tf!("{n} Ko", n = l.number((bytes as f64 / 1e3).ceil(), 0));
    }
    if bytes >= 1_000_000_000 { tf!("{n} Go", n = l.number(bytes as f64 / 1e9, 1)) } else { tf!("{n} Mo", n = l.number(bytes as f64 / 1e6, 0)) }
}

impl ImportView {
    fn on(&self, p: &shelfcraft_engine::Item) -> bool {
        self.over.get(&p.id).copied().unwrap_or(!p.known)
    }
    fn set(&mut self, ids: impl IntoIterator<Item = PhotoId>, on: bool) {
        self.over.extend(ids.into_iter().map(|i| (i, on)));
        self.ticks += 1;
    }
    pub fn chosen(&self) -> HashSet<PhotoId> {
        let Some(b) = &self.browse else { return HashSet::new() };
        b.shelf().items.iter().filter(|p| self.on(p)).map(|p| p.id).collect()
    }
    fn totals(&self) -> Totals {
        let Some(b) = &self.browse else { return Totals::default() };
        let s = b.shelf();
        let mut t = Totals { photos: s.items.len(), videos: s.videos, done: s.done(), read: s.read, error: s.error.clone(), ..Default::default() };
        for p in &s.items {
            t.known += p.known as usize;
            if self.on(p) {
                t.on += 1;
                t.bytes += p.size;
            }
        }
        t
    }
    /// Trie par date ; pendant la lecture, pas plus de quelques fois par seconde.
    fn sort(&mut self) {
        let Some(b) = &self.browse else { return };
        let s = b.shelf();
        if self.sorted.is_some_and(|(r, t)| r == s.rev || !s.done() && t.elapsed() < Duration::from_millis(250)) {
            return;
        }
        self.sorted = Some((s.rev, Instant::now()));
        self.order = (0..s.items.len()).collect();
        self.order.sort_by(|a, b| {
            let (a, b) = (&s.items[*a], &s.items[*b]);
            a.when.cmp(&b.when).then_with(|| filter::natural(&a.name, &b.name)).then(b.id.cmp(&a.id))
        });
        self.days.clear();
        for (k, i) in self.order.iter().enumerate() {
            let d = s.items[*i].when.div_euclid(86_400);
            match self.days.last_mut() {
                Some((day, r)) if *day == d => r.end = k + 1,
                _ => self.days.push((d, k..k + 1)),
            }
        }
    }
    pub fn options(&self, p: &ImportPrefs) -> ImportOptions {
        ImportOptions {
            mode: self.mode,
            dest: p.dest.clone().unwrap_or_default(),
            folders: if p.subfolders { p.folders.clone() } else { String::new() },
            rename: self.rename.then(|| p.rename.clone()),
            date: p.date,
            project: p.project.trim().into(),
            first: self.first,
            keywords: keywords::parse_list(&self.keywords),
        }
    }
    fn plan(&mut self, e: &Arc<Engine>, prefs: &ImportPrefs) -> (Option<Result<Arc<Plan>, String>>, bool) {
        let Some(b) = self.browse.clone() else { return (None, false) };
        if self.mode == ImportMode::Index || prefs.dest.is_none() || !b.shelf().done() {
            return (None, false);
        }
        let o = self.options(prefs);
        let mut h = std::hash::DefaultHasher::new();
        (format!("{o:?}"), self.ticks, b.shelf().rev).hash(&mut h);
        let mut preview = std::mem::take(&mut self.preview);
        let (r, fresh) = preview.get(e, h.finish(), &b, || self.chosen(), &o);
        let r = r.cloned();
        self.preview = preview;
        (r, fresh)
    }
}

impl App {
    // --- Ouvrir et fermer ------------------------------------------------------------------------

    /// Ouvre la fenêtre d'import sur ce dossier ou, à défaut, sur la première carte branchée.
    pub fn open_import(&mut self, root: Option<&Path>) {
        let list = self.engine.plugged();
        let root = root.map(Path::to_path_buf).or_else(|| list.iter().find(|m| m.card).or(list.first()).map(|m| m.volume.mount.clone()));
        self.close_import();
        self.banner = None;
        for t in [&mut self.settings.import.rename, &mut self.settings.import.folders] {
            *t = localize(t);
        }
        for t in &mut self.settings.import.templates {
            t.text = localize(&t.text);
        }
        let mut v = ImportView {
            browse: None,
            over: HashMap::new(),
            ticks: 0,
            mode: ImportMode::Copy,
            rename: false,
            first: 1,
            keywords: String::new(),
            order: Vec::new(),
            days: Vec::new(),
            sorted: None,
            last: None,
            preview: Preview::default(),
            asked: (Vec::new(), Instant::now()),
            naming: None,
        };
        if let Some(r) = root {
            match self.engine.browse(&r) {
                Ok(b) => {
                    // Un disque de stockage garde ses photos ; une carte sera vidée un jour.
                    v.mode = if b.card { ImportMode::Copy } else { ImportMode::Index };
                    v.browse = Some(b);
                }
                Err(e) => self.error(tr("Importer des photos"), e),
            }
        }
        self.import = Some(v);
    }

    /// Rouvre la fenêtre avec les réglages de l'import interrompu ; ce qui est copié est reconnu.
    pub fn resume_import(&mut self, i: &shelfcraft_engine::Interrupted) {
        let (o, p) = (&i.options, &mut self.settings.import);
        p.dest = Some(o.dest.clone());
        p.subfolders = !o.folders.is_empty();
        if p.subfolders {
            p.folders = o.folders.clone();
        }
        if let Some(r) = &o.rename {
            p.rename = r.clone();
        }
        (p.date, p.project) = (o.date, o.project.clone());
        self.open_import(Some(&i.root));
        if let Some(v) = &mut self.import {
            (v.mode, v.rename) = (ImportMode::Copy, o.rename.is_some());
            v.keywords = o.keywords.join(", ");
            // Les numéros reprennent après les photos déjà copiées.
            v.first = o.first + i.done as u32;
        }
    }

    pub fn close_import(&mut self) {
        if let Some(v) = self.import.take() {
            if let Some(b) = v.browse {
                b.cancel();
            }
            self.keep_settings();
        }
    }

    pub fn start_import(&mut self) {
        let Some(v) = &self.import else { return };
        let Some(b) = &v.browse else { return };
        let ids = if v.mode == ImportMode::Index { HashSet::new() } else { v.chosen() };
        let ask = Ask::new(b, &ids, v.options(&self.settings.import), false);
        let rules = self.settings.import.rules.clone();
        self.launch_import(ask);
        self.after_import = (!rules.is_empty() && self.engine.importing()).then_some(rules);
    }

    /// Lance un import, puis montre ses photos dès qu'elles arrivent.
    pub fn launch_import(&mut self, ask: Ask) {
        match self.engine.start_import(ask) {
            Ok(()) => {
                self.close_import();
                self.follow_import = true;
                self.import_phase = Some(Phase::Running);
            }
            Err(e) => self.error(tr("Importer des photos"), e),
        }
    }

    // --- Disques branchés, fin d'un import, demandes des agents ------------------------------------

    pub fn watch_imports(&mut self, ctx: &egui::Context) {
        for m in self.engine.arrivals() {
            self.plugged_in(ctx, m);
        }
        let gone = |a: &App, uuid: &str| !a.engine.plugged().iter().any(|m| m.volume.uuid == uuid);
        if self.banner.as_ref().is_some_and(|m| gone(self, &m.volume.uuid)) {
            self.banner = None;
        }
        let away = self.import.as_ref().and_then(|v| v.browse.as_ref()).filter(|b| b.volume.removable).map(|b| b.volume.clone());
        if let Some(v) = away.filter(|v| gone(self, &v.uuid)) {
            self.close_import();
            self.toast(tf!("Disque débranché : {nom}.", nom = v.name));
        }
        if let Some(a) = self.engine.import_asked() {
            if self.engine.act(a.act).is_some_and(|x| self.engine.trusts(&x.session)) {
                self.launch_import(a);
                self.engine.refuse_import();
                return;
            }
            self.dialogs.push(Dialog::AgentImport(Box::new(a)));
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational));
        }
        let Some(s) = self.engine.import_state() else { return };
        if self.follow_import && s.id != 0 {
            self.follow_import = false;
            self.clear_filters();
            self.look_at(Scope::Import(s.id));
            self.mode = Mode::Grid;
        }
        if self.import_phase == Some(Phase::Running) && matches!(s.phase, Phase::Done | Phase::Stopped) {
            self.follow_import = false;
            self.import_phase = Some(s.phase);
            let n = tn!(s.done, "{n} photo importée", "{n} photos importées");
            // Seulement une simulation : rien ne bouge sans un clic.
            if let Some(rules) = self.after_import.take().filter(|r| s.done > 0 && s.phase == Phase::Done && self.engine.rule_set(r).is_some()) {
                self.set_full(ctx, false);
                self.open_sort(Some(Scope::Import(s.id)), Some(&rules));
            }
            if s.message.is_none() && s.errors.is_empty() {
                let card = s.mode == ImportMode::Copy && s.volume.removable && s.phase == Phase::Done;
                return self.toast(match (s.done, card) {
                    (0, _) if s.phase == Phase::Done => tr("Rien de nouveau : ces photos sont déjà dans la bibliothèque.").into(),
                    (_, true) => tf!("{photos}. Chaque copie a été vérifiée : tu peux éjecter « {nom} ».", photos = n, nom = s.volume.name),
                    _ => format!("{n}."),
                });
            }
            let mut text = format!("{n}.");
            if let Some(m) = &s.message {
                text = format!("{text}\n\n{m}");
            }
            if !s.errors.is_empty() {
                text = format!("{text}\n\n{}", tn!(s.errors.len(), "{n} fichier n'a pas pu être copié :", "{n} fichiers n'ont pas pu être copiés :"));
                for (f, e) in s.errors.iter().take(8) {
                    text = format!("{text}\n{f} : {e}");
                }
                if s.errors.len() > 8 {
                    text.push_str("\n…");
                }
            }
            self.error(tr("Import incomplet"), text);
        } else if s.phase == Phase::Running {
            self.import_phase = Some(Phase::Running);
        }
    }

    pub fn plugged_in(&mut self, ctx: &egui::Context, m: Mounted) {
        let v = &m.volume;
        let rule = self.settings.volumes.get(&v.uuid).map(|r| r.on_plug).unwrap_or_default();
        let followed = self.engine.library().sources.iter().any(|s| s.active && s.volume == v.uuid);
        match rule {
            OnPlug::Ignore => {}
            OnPlug::Index => {
                if !followed {
                    match self.engine.add_source(&v.mount, false) {
                        Ok(_) => self.toast(tf!("« {nom} » est indexé sur place.", nom = v.name)),
                        Err(e) => self.error(&v.name.clone(), e),
                    }
                }
            }
            OnPlug::Ask => {
                // Ni un disque déjà suivi, ni l'image disque d'un logiciel à installer.
                if !m.card && (followed || v.read_only) || self.settings.offer == Offer::Never {
                    return;
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational));
                let calm = self.settings.offer == Offer::Banner || self.full || self.import.is_some() || !self.dialogs.is_empty() || self.engine.importing();
                if calm { self.banner = Some(m) } else { self.dialogs.push(Dialog::Plugged(m, OnPlug::Ask)) }
            }
        }
    }

    pub fn set_rule(&mut self, v: &Volume, on_plug: OnPlug) {
        if on_plug == OnPlug::Ask {
            self.settings.volumes.remove(&v.uuid);
        } else {
            self.settings.volumes.insert(v.uuid.clone(), VolumeRule { name: v.name.clone(), on_plug });
        }
        self.keep_settings();
    }

    pub fn eject(&mut self, uuid: &str) {
        if self.import.as_ref().and_then(|v| v.browse.as_ref()).is_some_and(|b| b.volume.uuid == uuid) {
            self.close_import();
        }
        self.toast(tr("Éjection…"));
        self.engine.eject(uuid);
    }

    /// Bandeau « une carte est branchée ».
    pub fn show_banner(&mut self, ui: &mut Ui) {
        let Some(m) = self.banner.clone() else { return };
        Panel::top("plugged").exact_size(38.0).frame(Frame::new().fill(theme::selected()).inner_margin(Margin::symmetric(12, 0))).show_separator_line(false).show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                self.icon(ui, if m.card { "sh-card" } else { "sh-drive" }, 16.0, theme::accent());
                ui.label(tf!("« {nom} » est branché.", nom = m.volume.name));
                if primary(ui, tr("Importer…")) {
                    self.open_import(Some(&m.volume.mount));
                }
                if ui.button(tr("Plus tard")).clicked() {
                    self.banner = None;
                }
            });
        });
    }

    // --- Fenêtre ---------------------------------------------------------------------------------

    pub fn import_screen(&mut self, ui: &mut Ui) {
        let Some(mut v) = self.import.take() else { return };
        v.sort();
        let t = v.totals();
        let (plan, fresh) = v.plan(&self.engine, &self.settings.import);
        let mut act = Act::None;
        if self.dialogs.is_empty() && !ui.ctx().text_edit_focused() {
            let (esc, all) = ui.input_mut(|i| (i.consume_key(egui::Modifiers::NONE, Key::Escape), i.consume_key(egui::Modifiers::COMMAND, Key::A)));
            if esc {
                act = Act::Close;
            }
            if all && v.mode == ImportMode::Copy {
                self.check_all(&mut v, true);
            }
        }
        self.import_top(ui, &mut v, &t, &mut act);
        self.import_bottom(ui, &v, &t, plan.as_ref(), fresh, &mut act);
        Panel::right("import-options").default_size(330.0).size_range(300.0..=460.0).frame(Frame::new().fill(theme::panel()).inner_margin(Margin::symmetric(14, 8))).show(ui, |ui| {
            ScrollArea::vertical().id_salt("import-options").auto_shrink([false, false]).show(ui, |ui| self.import_options(ui, &mut v, &t, plan.as_ref(), fresh));
        });
        egui::CentralPanel::default().frame(Frame::new().fill(theme::canvas())).show(ui, |ui| self.import_grid(ui, &mut v, &t));
        self.import = Some(v);
        match act {
            Act::None => {}
            Act::Close => self.close_import(),
            Act::Start => self.start_import(),
            Act::Open(p) => self.open_import(Some(&p)),
            Act::Pick => {
                if let Some(p) = rfd::FileDialog::new().set_title(tr("Choisir un dossier de photos")).pick_folder() {
                    self.open_import(Some(&p));
                }
            }
        }
    }

    fn check_all(&mut self, v: &mut ImportView, on: bool) {
        let ids: Vec<PhotoId> = v.browse.iter().flat_map(|b| b.shelf().items.iter().map(|p| p.id).collect::<Vec<_>>()).collect();
        v.set(ids, on);
    }

    fn import_top(&mut self, ui: &mut Ui, v: &mut ImportView, t: &Totals, act: &mut Act) {
        Panel::top("import-bar").exact_size(44.0).frame(Frame::new().fill(theme::background()).inner_margin(Margin::symmetric(12, 0))).show_separator_line(false).show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                self.icon(ui, "sh-import", 17.0, theme::accent());
                ui.label(RichText::new(tr("Importer depuis")).font(theme::semibold(14.0)));
                let now = v.browse.as_ref().map_or(tr("Choisir…").to_string(), |b| if b.root == b.volume.mount { b.volume.name.clone() } else { b.root.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned()) });
                let r = egui::ComboBox::from_id_salt("import-source").width(210.0).selected_text(now).show_ui(ui, |ui| {
                    for m in self.engine.plugged() {
                        let on = v.browse.as_ref().is_some_and(|b| b.root == m.volume.mount);
                        if ui.selectable_label(on, &m.volume.name).clicked() && !on {
                            *act = Act::Open(m.volume.mount.clone());
                        }
                    }
                    ui.separator();
                    if ui.selectable_label(false, tr("Choisir un dossier…")).clicked() {
                        *act = Act::Pick;
                    }
                });
                r.response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, tr("Importer depuis")));
                if v.mode == ImportMode::Copy && t.photos > 0 {
                    ui.add_space(14.0);
                    if ui.button(tr("Tout cocher")).clicked() {
                        self.check_all(v, true);
                    }
                    if ui.button(tr("Tout décocher")).clicked() {
                        self.check_all(v, false);
                    }
                    if t.known > 0 && ui.button(tr("Seulement les nouvelles")).clicked() {
                        v.over.clear();
                        v.ticks += 1;
                    }
                    self.kind_menu(ui, v);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if self.icon_button(ui, "x", 14.0, false, tr("Fermer")).clicked() {
                        *act = Act::Close;
                    }
                    ui.spacing_mut().slider_width = 100.0;
                    ui.visuals_mut().widgets.inactive.bg_fill = theme::control_edge();
                    ui.add(egui::Slider::new(&mut self.settings.thumb, 90.0..=480.0).show_value(false)).on_hover_text(tr("Taille des vignettes"));
                });
            });
        });
    }

    /// Coche ou décoche un type de fichier.
    fn kind_menu(&mut self, ui: &mut Ui, v: &mut ImportView) {
        let mut kinds: Vec<(Kind, usize, usize)> = Vec::new();
        if let Some(b) = &v.browse {
            for p in &b.shelf().items {
                let k = kinds.iter().position(|k| k.0 == p.kind).unwrap_or_else(|| {
                    kinds.push((p.kind, 0, 0));
                    kinds.len() - 1
                });
                kinds[k].1 += 1;
                kinds[k].2 += v.on(p) as usize;
            }
        }
        if kinds.len() < 2 {
            return;
        }
        ui.menu_button(tr("Par type"), |ui| {
            for (kind, n, on) in kinds {
                let mut all = n == on;
                if ui.checkbox(&mut all, format!("{} ({on}/{n})", kind.name())).changed() {
                    let ids: Vec<PhotoId> = v.browse.iter().flat_map(|b| b.shelf().items.iter().filter(|p| p.kind == kind).map(|p| p.id).collect::<Vec<_>>()).collect();
                    v.set(ids, all);
                }
            }
        });
    }

    fn import_bottom(&mut self, ui: &mut Ui, v: &ImportView, t: &Totals, plan: Option<&Result<Arc<Plan>, String>>, fresh: bool, act: &mut Act) {
        Panel::bottom("import-status").exact_size(46.0).frame(Frame::new().fill(theme::background()).inner_margin(Margin::symmetric(12, 0))).show_separator_line(false).show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                let copy = v.mode == ImportMode::Copy;
                if v.browse.is_some() {
                    if !t.done {
                        ui.spinner();
                        faint(ui, &tf!("Lecture : {n} sur {total}", n = t.read, total = t.photos));
                        ui.ctx().request_repaint_after(Duration::from_millis(100));
                    } else if copy {
                        ui.label(RichText::new(tn!(t.on, "{n} photo cochée", "{n} photos cochées")).size(12.5));
                        faint(ui, &format!("· {}", size_text(t.bytes)));
                    } else {
                        ui.label(RichText::new(tn!(t.photos, "{n} photo", "{n} photos")).size(12.5));
                    }
                    if t.known > 0 {
                        faint(ui, &format!("· {}", tn!(t.known, "{n} déjà importée", "{n} déjà importées")));
                    }
                    if t.videos > 0 {
                        faint(ui, &format!("· {}", tn!(t.videos, "{n} vidéo ignorée", "{n} vidéos ignorées")));
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let ready = if copy { t.done && t.on > 0 && fresh && matches!(plan, Some(Ok(p)) if p.fits()) } else { t.photos > 0 };
                    let ready = ready && !self.engine.importing();
                    let label = if copy { tn!(t.on, "Importer {n} photo", "Importer {n} photos") } else { tr("Indexer sur place").to_string() };
                    ui.add_enabled_ui(ready, |ui| {
                        if primary(ui, &label) {
                            *act = Act::Start;
                        }
                    });
                    if ui.button(tr("Annuler")).clicked() {
                        *act = Act::Close;
                    }
                    if self.engine.importing() {
                        faint(ui, tr("Un import est déjà en cours."));
                    } else if copy && t.on > 0 && self.settings.import.dest.is_none() {
                        faint(ui, tr("Choisis un dossier de destination."));
                    }
                });
            });
        });
    }

    fn import_options(&mut self, ui: &mut Ui, v: &mut ImportView, t: &Totals, plan: Option<&Result<Arc<Plan>, String>>, fresh: bool) {
        section(ui, tr("Que faire des photos ?"));
        for (m, l) in [(ImportMode::Copy, tr("Copier dans un dossier")), (ImportMode::Index, tr("Indexer sur place"))] {
            if ui.radio(v.mode == m, l).clicked() {
                v.mode = m;
            }
        }
        if v.mode == ImportMode::Index {
            faint(ui, tr("Rien n'est copié. Les photos restent sur ce disque et ShelfCraft suit tout le dossier."));
            if v.browse.as_ref().is_some_and(|b| b.card) {
                warn(ui, tr("C'est une carte : une fois formatée par l'appareil, ses photos seront perdues. Copie-les plutôt."));
            }
        } else {
            faint(ui, tr("Chaque copie est relue et comparée à l'original. La carte n'est jamais modifiée."));
            divider(ui);
            self.destination(ui, plan);
            divider(ui);
            self.renaming(ui, v);
            if let Some(Ok(p)) = plan
                && !p.groups.is_empty()
            {
                divider(ui);
                section(ui, tr("Aperçu"));
                ui.scope(|ui| {
                    if !fresh {
                        ui.set_opacity(0.5);
                    }
                    examples(ui, p);
                });
            }
        }
        let sets = self.engine.rule_sets();
        if !sets.is_empty() {
            divider(ui);
            section(ui, tr("Après l'import"));
            let now = self.settings.import.rules.clone();
            let known = sets.iter().any(|s| s.name == now);
            let none = tr("Ne pas ranger");
            let r = egui::ComboBox::from_id_salt("import-rules").width(230.0).selected_text(if known { now.as_str() } else { none }).show_ui(ui, |ui| {
                let i = &mut self.settings.import.rules;
                ui.selectable_value(i, String::new(), none);
                for s in &sets {
                    ui.selectable_value(i, s.name.clone(), &s.name);
                }
            });
            r.response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, tr("Après l'import")));
            if self.settings.import.rules != now {
                self.keep_settings();
            }
            faint(ui, tr("Ces règles seront simulées à la fin. Rien ne bouge sans ton accord."));
        }
        divider(ui);
        section(ui, tr("Mots-clés"));
        let e = ui.add(TextEdit::singleline(&mut v.keywords).hint_text(tr("Facultatif : mer, Lieu|Paris")).desired_width(f32::INFINITY));
        e.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, tr("Mots-clés")));
        faint(ui, tr("Ajoutés à toutes les photos importées."));
        if t.videos > 0 {
            divider(ui);
            warn(ui, tr("ShelfCraft n'importe que les photos : pense à copier tes vidéos avant de formater la carte."));
        }
    }

    fn destination(&mut self, ui: &mut Ui, plan: Option<&Result<Arc<Plan>, String>>) {
        section(ui, tr("Destination"));
        let dest = self.settings.import.dest.clone();
        ui.horizontal(|ui| {
            if ui.button(tr("Choisir…")).clicked() {
                let mut d = rfd::FileDialog::new().set_title(tr("Où copier les photos ?"));
                if let Some(p) = &dest {
                    d = d.set_directory(p);
                }
                if let Some(p) = d.pick_folder() {
                    self.settings.import.dest = Some(p);
                    self.keep_settings();
                }
            }
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
            match &dest {
                Some(p) => {
                    let name = p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned());
                    text_in(ui, r, &name, 13.0, theme::text(), Align2::LEFT_CENTER);
                    resp.on_hover_text(p.display().to_string());
                }
                None => text_in(ui, r, tr("Aucun dossier choisi"), 13.0, theme::warn(), Align2::LEFT_CENTER),
            }
        });
        match plan {
            Some(Ok(p)) => {
                if let Some(f) = p.free {
                    let l = tf!("{place} libres", place = size_text(f));
                    if p.fits() { faint(ui, &l) } else { warn(ui, &tf!("Pas assez de place : {place} libres, {besoin} nécessaires.", place = size_text(f), besoin = size_text(p.bytes))) }
                }
            }
            Some(Err(e)) => warn(ui, e),
            None => {}
        }
        if dest.is_some() {
            faint(ui, tr("Ce dossier rejoint la bibliothèque, avec les photos qu'il contient déjà."));
        }
        ui.add_space(4.0);
        let i = &mut self.settings.import;
        ui.checkbox(&mut i.subfolders, tr("Ranger dans des sous-dossiers"));
        if i.subfolders {
            template_field(ui, tr("Modèle des sous-dossiers"), &mut i.folders, &[Var::Year, Var::Month, Var::Day, Var::Date, Var::Project, Var::Camera]);
            faint(ui, tr("« / » sépare deux niveaux."));
        }
    }

    fn renaming(&mut self, ui: &mut Ui, v: &mut ImportView) {
        ui.add_space(4.0);
        ui.checkbox(&mut v.rename, tr("Renommer les copies"));
        let i = &mut self.settings.import;
        let used = |t: &str, x: Var| Template::parse(t).is_ok_and(|t| t.uses(x));
        let on = v.rename;
        let both = move |i: &ImportPrefs, x: Var| on && used(&i.rename, x) || i.subfolders && used(&i.folders, x);
        let mut keep = false;
        if v.rename {
            keep |= saved_templates(ui, &mut v.naming, i);
            template_field(ui, tr("Modèle de nom"), &mut i.rename, &[Var::Date, Var::Time, Var::Counter, Var::Name, Var::Project, Var::Camera, Var::Lens]);
            if used(&i.rename, Var::Counter) {
                ui.horizontal(|ui| {
                    faint(ui, tr("Compteur à partir de"));
                    ui.add(egui::DragValue::new(&mut v.first).range(0..=9_999_999));
                });
            }
        }
        if both(i, Var::Project) {
            ui.horizontal(|ui| {
                faint(ui, tr("Projet"));
                let e = ui.add(TextEdit::singleline(&mut i.project).desired_width(f32::INFINITY));
                e.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, tr("Projet")));
            });
        }
        if both(i, Var::Date) {
            ui.horizontal(|ui| {
                faint(ui, tr("Date"));
                let day = date::days(2026, 12, 31) * 86_400;
                egui::ComboBox::from_id_salt("date-style").selected_text(i.date.text(day)).show_ui(ui, |ui| {
                    for s in DateStyle::ALL {
                        ui.selectable_value(&mut i.date, s, s.text(day));
                    }
                });
            });
        }
        if keep {
            self.keep_settings();
        }
    }

    fn import_grid(&mut self, ui: &mut Ui, v: &mut ImportView, t: &Totals) {
        let Some(b) = v.browse.clone() else {
            return middle(ui, tr("Branche une carte ou un disque, ou choisis un dossier en haut."));
        };
        if t.photos == 0 {
            let text = match &t.error {
                Some(e) => e.as_str(),
                None if t.done => tr("Aucune photo ici."),
                None => tr("Lecture des dossiers…"),
            };
            return middle(ui, text);
        }
        let area = ui.available_rect_before_wrap();
        let (width, pad, head, foot) = (area.width() - 12.0, 5.0, 36.0, 22.0);
        let columns = ((width - pad) / self.settings.thumb).floor().max(1.0) as usize;
        let side = (width - pad) / columns as f32;
        let row = side * 0.8 + foot;
        // Hauteur de chaque jour : un titre, puis ses lignes.
        let mut tops = Vec::with_capacity(v.days.len());
        let mut y = 0.0;
        for (_, r) in &v.days {
            tops.push(y);
            y += head + r.len().div_ceil(columns) as f32 * row;
        }
        let copy = v.mode == ImportMode::Copy;
        let mut want = Vec::new();
        ScrollArea::vertical().id_salt("import-grid").auto_shrink([false, false]).show_viewport(ui, |ui, view| {
            ui.set_height(y + pad);
            ui.set_width(width);
            let top = ui.clip_rect().min.y - view.min.y;
            let first = tops.partition_point(|t| *t <= view.min.y).saturating_sub(1);
            for d in first..v.days.len() {
                if tops[d] > view.max.y {
                    break;
                }
                let (day, range) = v.days[d].clone();
                let at = top + tops[d];
                self.day_head(ui, v, &b, Rect::from_min_size(pos2(area.min.x + pad, at), vec2(width - pad, head)), day, range.clone(), copy);
                let skip = (((view.min.y - tops[d] - head) / row).floor().max(0.0) as usize) * columns;
                let show = ((((view.max.y - tops[d] - head) / row).ceil().max(0.0) as usize) * columns).min(range.len());
                for k in skip..show.max(skip) {
                    let c = {
                        let s = b.shelf();
                        let Some(p) = v.order.get(range.start + k).and_then(|i| s.items.get(*i)) else { continue };
                        Cell { id: p.id, name: p.name.clone(), orientation: p.shot.orientation, known: p.known, read: p.read, error: p.error.is_some(), on: v.on(p) }
                    };
                    let (line, col) = (k / columns, k % columns);
                    let r = Rect::from_min_size(pos2(area.min.x + pad + col as f32 * side, at + head + line as f32 * row), vec2(side - pad, row - pad));
                    self.import_cell(ui, v, r, &c, foot, copy, &mut want);
                }
            }
        });
        let pending = !want.is_empty();
        if want != v.asked.0 || pending && v.asked.1.elapsed() > Duration::from_millis(600) {
            b.want(want.clone());
            v.asked = (want, Instant::now());
        }
        if pending {
            ui.ctx().request_repaint_after(Duration::from_millis(200));
        }
    }

    fn day_head(&mut self, ui: &mut Ui, v: &mut ImportView, b: &Browse, r: Rect, day: i64, range: Range<usize>, copy: bool) {
        let ids: Vec<(PhotoId, bool)> = {
            let s = b.shelf();
            v.order.get(range).unwrap_or_default().iter().filter_map(|i| s.items.get(*i)).map(|p| (p.id, v.on(p))).collect()
        };
        let on = ids.iter().filter(|i| i.1).count();
        let name = date::show(day * 86_400, false);
        let mut x = r.min.x + 4.0;
        if copy {
            let resp = ui.interact(Rect::from_min_size(r.min, vec2(230.0, r.height())), egui::Id::unique(("import-day", day)), Sense::click());
            let l = tf!("Tout le {jour}", jour = name);
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on == ids.len(), &l));
            self.tick(ui, pos2(x + 9.0, r.center().y), on == ids.len(), on > 0, resp.hovered());
            if resp.clicked() {
                v.set(ids.iter().map(|i| i.0), on < ids.len());
            }
            x += 26.0;
        }
        let g = ui.painter().layout_no_wrap(name, theme::semibold(13.5), theme::text());
        let w = g.size().x;
        ui.painter().galley(pos2(x, r.center().y - g.size().y / 2.0), g, theme::text());
        let n = if copy { format!("{on}/{}", ids.len()) } else { ids.len().to_string() };
        text_in(ui, Rect::from_min_max(pos2(x + w + 10.0, r.min.y), r.max), &n, 12.0, theme::faint(), Align2::LEFT_CENTER);
    }

    /// Case à cocher dessinée ; `some` : une partie seulement.
    fn tick(&self, ui: &Ui, c: egui::Pos2, on: bool, some: bool, hover: bool) {
        let r = Rect::from_center_size(c, vec2(17.0, 17.0));
        let p = ui.painter();
        p.rect_filled(r, 4.0, if on { theme::accent() } else { theme::panel() });
        p.rect_stroke(r, 4.0, Stroke::new(1.3, if on || some || hover { theme::accent() } else { theme::outline() }), egui::StrokeKind::Inside);
        if on {
            p.line(vec![c + vec2(-3.8, 0.2), c + vec2(-1.1, 3.0), c + vec2(4.0, -3.2)], Stroke::new(2.0, theme::on_accent()));
        } else if some {
            p.hline(c.x - 4.0..=c.x + 4.0, c.y, Stroke::new(2.0, theme::accent()));
        }
    }

    fn import_cell(&mut self, ui: &mut Ui, v: &mut ImportView, r: Rect, c: &Cell, foot: f32, copy: bool, want: &mut Vec<PhotoId>) {
        let resp = ui.interact(r, egui::Id::unique(("import-cell", c.id)), if copy { Sense::click() } else { Sense::hover() });
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, c.on, &c.name));
        let p = ui.painter().clone();
        p.rect_filled(r, 4.0, if c.on && copy { theme::selected() } else { theme::panel() });
        let inner = Rect::from_min_max(r.min, pos2(r.max.x, r.max.y - foot)).shrink(5.0);
        let (tex, fresh) = self.textures.thumb(c.id, 0);
        match tex {
            Some(t) => {
                let (w, h) = if c.orientation.swaps() { (t.h, t.w) } else { (t.w, t.h) };
                let f = fit(inner, w as f32, h as f32);
                paint_photo(&p, t.id(), f, c.orientation);
                if copy && !c.on {
                    p.rect_filled(f, 0.0, theme::panel().gamma_multiply(if c.known { 0.72 } else { 0.5 }));
                }
            }
            None => {
                let f = fit(inner, 3.0, 2.0);
                p.rect_filled(f, 2.0, theme::canvas());
                if c.error || self.textures.error(c.id).is_some() {
                    self.icons.paint(&p, "image", f.center(), (f.height() * 0.36).clamp(10.0, 40.0), theme::disabled());
                }
            }
        }
        if !fresh && !c.error {
            want.push(c.id);
        }
        if resp.hovered() {
            p.rect_stroke(r, 4.0, Stroke::new(1.0, theme::outline()), egui::StrokeKind::Inside);
        }
        let mut name = Rect::from_min_max(pos2(r.min.x, r.max.y - foot), r.max).shrink2(vec2(7.0, 0.0));
        if copy {
            self.tick(ui, inner.left_top() + vec2(11.0, 11.0), c.on, false, resp.hovered());
        }
        if c.known {
            let l = tr("Déjà importée");
            let w = p.layout_no_wrap(l.into(), egui::FontId::proportional(10.5), theme::faint()).size().x.min(name.width() * 0.6);
            text_in(ui, Rect::from_min_max(pos2(name.max.x - w - 1.0, name.min.y), name.max), l, 10.5, theme::faint(), Align2::RIGHT_CENTER);
            name.max.x -= w + 8.0;
        }
        text_in(ui, name, &c.name, 11.0, if c.read { theme::muted() } else { theme::faint() }, Align2::LEFT_CENTER);
        if resp.clicked() {
            // ⇧ : toute la suite depuis la dernière case touchée prend le même état.
            let from = v.last.filter(|_| ui.input(|i| i.modifiers.shift));
            let range = {
                let s = v.browse.as_ref().map(|b| b.shelf());
                let place = |id: PhotoId| s.as_ref().and_then(|s| v.order.iter().position(|i| s.items.get(*i).is_some_and(|p| p.id == id)));
                match (from.and_then(place), place(c.id), &s) {
                    (Some(a), Some(b), Some(s)) => v.order[a.min(b)..=a.max(b)].iter().filter_map(|i| s.items.get(*i)).map(|p| p.id).collect(),
                    _ => vec![c.id],
                }
            };
            v.set(range, !c.on);
            v.last = Some(c.id);
        }
    }

    // --- Historique ------------------------------------------------------------------------------

    pub fn imports_body(&mut self, ui: &mut Ui) -> bool {
        ui.heading(tr("Historique des imports"));
        ui.add_space(6.0);
        let list: Vec<Import> = self.engine.library().imports.values().rev().cloned().collect();
        if list.is_empty() {
            faint(ui, tr("Aucun import pour l'instant."));
        }
        let mut close = false;
        ScrollArea::vertical().max_height(360.0).auto_shrink([false, true]).show_rows(ui, 46.0, list.len(), |ui, range| {
            for i in &list[range] {
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(r, 5.0, theme::hover());
                }
                let r = r.shrink2(vec2(8.0, 4.0));
                let half = |a: f32, b: f32| Rect::from_min_max(pos2(r.min.x, r.min.y + r.height() * a), pos2(r.max.x, r.min.y + r.height() * b));
                let when = date::show(i.at + self.engine.platform().local_offset(i.at), true);
                let n = tn!(i.photos, "{n} photo", "{n} photos");
                let title = format!("{}  ·  {}  ·  {n}", &when[..when.len().saturating_sub(3)], i.volume);
                text_in(ui, half(0.0, 0.5), &title, 13.0, theme::text(), Align2::LEFT_CENTER);
                let mut more = if i.mode == ImportMode::Index { tf!("Indexé sur place : {dossier}", dossier = i.dest) } else { tf!("Copié dans {dossier}", dossier = i.dest) };
                if i.errors > 0 {
                    more = format!("{more}  ·  {}", tn!(i.errors, "{n} erreur", "{n} erreurs"));
                }
                if i.agent {
                    more = format!("{more}  ·  {}", tr("par un agent"));
                }
                text_in(ui, half(0.5, 1.0), &more, 11.5, theme::faint(), Align2::LEFT_CENTER);
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &title));
                if resp.clicked() {
                    self.close_import();
                    self.clear_filters();
                    self.look_at(Scope::Import(i.id));
                    close = true;
                }
            }
        });
        close
    }
}

enum Act {
    None,
    Close,
    Start,
    Pick,
    Open(std::path::PathBuf),
}

fn middle(ui: &mut Ui, text: &str) {
    let r = ui.available_rect_before_wrap();
    ui.painter().text(r.center(), Align2::CENTER_CENTER, text, egui::FontId::proportional(14.0), theme::faint());
}

pub fn warn(ui: &mut Ui, t: &str) {
    ui.add(egui::Label::new(RichText::new(t).size(12.0).color(theme::warn())).wrap());
}

/// Champ d'un modèle, et ses variables à cliquer.
pub fn template_field(ui: &mut Ui, name: &str, text: &mut String, vars: &[Var]) {
    let e = ui.add(TextEdit::singleline(text).desired_width(f32::INFINITY));
    e.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, name));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
        for v in vars {
            if ui.add(egui::Button::new(RichText::new(v.name()).size(11.5).color(theme::muted())).corner_radius(10.0)).clicked() {
                text.push_str(&format!("{{{}}}", v.name()));
            }
        }
    });
    if let Err(e) = Template::parse(text) {
        warn(ui, &e);
    }
}

/// Modèles enregistrés : choisir, enregistrer, renommer, supprimer. `true` : la liste a changé.
pub fn saved_templates(ui: &mut Ui, naming: &mut Option<(Option<usize>, String)>, i: &mut ImportPrefs) -> bool {
    let mut keep = false;
    let now = i.templates.iter().position(|t| t.text == i.rename);
    if let Some((which, mut name)) = naming.take() {
        let mut open = true;
        ui.horizontal(|ui| {
            let e = ui.add(TextEdit::singleline(&mut name).hint_text(tr("Nom du modèle")).desired_width(150.0));
            e.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, tr("Nom du modèle")));
            let enter = e.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if (ui.button(tr("Enregistrer")).clicked() || enter) && !name.trim().is_empty() {
                let name = name.trim().to_string();
                match which.and_then(|k| i.templates.get_mut(k)) {
                    Some(t) => t.name = name,
                    None => i.templates.push(NamedTemplate { name, text: i.rename.clone(), rules: i.rules.clone() }),
                }
                (open, keep) = (false, true);
            }
            if ui.button(tr("Annuler")).clicked() {
                open = false;
            }
            if open && !e.has_focus() && !e.lost_focus() && name.is_empty() {
                e.request_focus();
            }
        });
        if open {
            *naming = Some((which, name));
        }
        return keep;
    }
    ui.horizontal(|ui| {
        if !i.templates.is_empty() {
            let shown = now.and_then(|k| i.templates.get(k)).map_or(tr("Modèles"), |t| t.name.as_str()).to_string();
            let mut pick = None;
            egui::ComboBox::from_id_salt("templates").width(110.0).selected_text(shown).show_ui(ui, |ui| {
                for t in &i.templates {
                    if ui.selectable_label(t.text == i.rename, &t.name).clicked() {
                        pick = Some((t.text.clone(), t.rules.clone()));
                    }
                }
            });
            if let Some((t, rules)) = pick {
                i.rename = t;
                i.rules = rules;
            }
        }
        match now {
            Some(k) => {
                if ui.button(tr("Renommer")).clicked() {
                    *naming = Some((Some(k), i.templates[k].name.clone()));
                }
                if ui.button(tr("Supprimer")).clicked() {
                    i.templates.remove(k);
                    keep = true;
                }
            }
            None => {
                if ui.add_enabled(Template::parse(&i.rename).is_ok() && !i.rename.trim().is_empty(), egui::Button::new(tr("Enregistrer ce modèle…"))).clicked() {
                    *naming = Some((None, String::new()));
                }
            }
        }
    });
    keep
}

/// Quelques noms avant et après.
fn examples(ui: &mut Ui, p: &Plan) {
    let n = p.groups.len();
    let mut last = usize::MAX;
    for k in [0, 1, n - 1].into_iter().filter(|k| *k < n) {
        if std::mem::replace(&mut last, k) == k || k == 1 && n == 2 {
            continue;
        }
        let g = &p.groups[k];
        let ext = g.files.first().map_or("", |f| f.tail.as_str());
        faint(ui, &format!("{}{ext}", g.old));
        let to = g.folders.iter().map(String::as_str).chain([g.stem.as_str()]).collect::<Vec<_>>().join(" / ");
        ui.add(egui::Label::new(RichText::new(format!("→ {to}{ext}")).size(12.5).color(theme::text())).wrap());
        ui.add_space(3.0);
    }
    if p.clashes > 0 {
        warn(ui, &tn!(p.clashes, "{n} nom est déjà pris : un numéro lui est ajouté. Rien n'est écrasé.", "{n} noms sont déjà pris : un numéro leur est ajouté. Rien n'est écrasé."));
    }
}

/// Avancement d'un import, dans la barre d'état.
pub fn progress_bar(ui: &mut Ui, k: f32, label: &str) {
    let (r, resp) = ui.allocate_exact_size(vec2(150.0, 5.0), Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, true, label));
    ui.painter().rect_filled(r, 2.5, theme::control());
    let c: Color32 = theme::accent();
    ui.painter().rect_filled(Rect::from_min_size(r.min, vec2(r.width() * k.clamp(0.0, 1.0), r.height())), 2.5, c);
}
