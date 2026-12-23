//! Fenêtre de rangement : les règles à gauche, ce qu'elles feraient à droite. Rien ne bouge avant
//! « Appliquer » et sa confirmation. Et le journal, qui permet de tout remettre à sa place.

use crate::app::App;
use crate::dialogs::Dialog;
use crate::grid::{fit, paint_photo};
use crate::import::{size_text, warn};
use crate::theme;
use crate::widgets::*;
use egui::{Align, Align2, Color32, ComboBox, Frame, Key, Layout, Margin, Panel, Popup, Rect, Response, RichText, ScrollArea, Sense, Stroke, TextEdit, Ui, pos2, vec2};
use shelfcraft_core::rename::{Var, localize};
use shelfcraft_core::rules::*;
use shelfcraft_core::*;
use shelfcraft_engine::{Later, Phase, Sim, SortAsk, SortHow, Status, Totals, on_behalf};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Photos à ranger, et comment les appeler.
type Choice = (String, Vec<PhotoId>);

pub struct SortView {
    choices: Vec<Choice>,
    choice: usize,
    pub set: RuleSet,
    /// Nom enregistré ; `None` : nouveau jeu.
    old: Option<String>,
    dirty: bool,
    /// Vers un dossier choisi, sans règle.
    folder: Option<PathBuf>,
    /// De nouveaux noms, sans changer de dossier.
    pub names: Option<crate::lots::Names>,
    later: Later,
    pub tab: Tab,
    /// Lignes de l'onglet, pour cette simulation.
    rows: (usize, Tab, Vec<usize>),
    open: Option<usize>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Tab {
    #[default]
    Go,
    Trouble,
    Waiting,
    Unsorted,
    Here,
}

impl Tab {
    const ALL: [Tab; 5] = [Tab::Go, Tab::Trouble, Tab::Waiting, Tab::Unsorted, Tab::Here];
    fn of(s: &Status) -> Tab {
        match s {
            Status::Go | Status::Numbered => Tab::Go,
            Status::Blocked(_) => Tab::Trouble,
            Status::Waiting(_) => Tab::Waiting,
            Status::Unsorted(_) => Tab::Unsorted,
            Status::Here => Tab::Here,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Tab::Go => tr("À ranger"),
            Tab::Trouble => tr("Conflits"),
            Tab::Waiting => tr("En attente d'un disque"),
            Tab::Unsorted => tr("Non classées"),
            Tab::Here => tr("Déjà en place"),
        }
    }
}

/// Annulation demandée d'un rangement.
pub struct UndoAsk {
    id: i64,
    name: String,
    moved: usize,
    copied: usize,
    kind: OpKind,
    pub agent: bool,
    act: i64,
}

#[derive(Default)]
pub struct Journal {
    open: Option<(i64, Vec<OpFile>)>,
}

enum Move {
    Up(usize),
    Down(usize),
    Drop(usize),
}

pub fn label(r: Response, role: egui::Role, name: &str) -> Response {
    r.widget_info(|| egui::WidgetInfo::labeled(role, true, name));
    r
}

/// Libellé du bouton qui applique : il dit toujours combien.
fn apply_label(t: &Totals) -> String {
    if t.moved + t.copied > 0 { tn!(t.moved + t.copied, "Appliquer ({n} fichier)", "Appliquer ({n} fichiers)") } else { tn!(t.marked, "Appliquer ({n} photo)", "Appliquer ({n} photos)") }
}

fn new_name(taken: &[RuleSet], base: &str) -> String {
    let used = |n: &str| taken.iter().any(|s| keywords::fold(&s.name) == keywords::fold(n));
    std::iter::once(base.to_string()).chain((2..).map(|k| format!("{base} {k}"))).find(|n| !used(n)).unwrap_or_default()
}

fn localized(mut s: RuleSet) -> RuleSet {
    for r in &mut s.rules {
        if let Act::Move(p) | Act::Copy(p) = &mut r.act {
            p.folder = localize(&p.folder);
        }
    }
    s
}

impl App {
    // --- Ouvrir et fermer ------------------------------------------------------------------------

    /// La fenêtre, sur ces photos ou, à défaut, sur la sélection et ce qui est affiché.
    pub fn open_sort(&mut self, scope: Option<Scope>, rules: Option<&str>) {
        self.close_sort();
        let mut choices: Vec<Choice> = Vec::new();
        {
            let lib = self.engine.library();
            let all = |s: &Scope, f: &Filter| lib.view(s, f, self.settings.sort);
            match &scope {
                Some(s) => {
                    let name = match s {
                        Scope::Folder(f) => lib.folders.get(f).map(|f| tf!("Dossier « {nom} »", nom = f.path.rsplit('/').next().unwrap_or_default())),
                        Scope::Collection(c) => lib.collection(*c).map(|c| tf!("Collection « {nom} »", nom = c.name)),
                        Scope::Import(_) => Some(tr("Dernier import").into()),
                        _ => None,
                    };
                    choices.push((name.unwrap_or_else(|| tr("Toute la bibliothèque").into()), all(s, &Filter::default())));
                }
                None => {
                    if self.selected.len() > 1 {
                        choices.push((tr("Sélection##photos").into(), self.chosen()));
                    }
                    if self.scope != Scope::All || self.filter != Filter::default() {
                        choices.push((tr("Photos affichées").into(), all(&self.scope, &self.filter)));
                    }
                }
            }
            if scope != Some(Scope::All) {
                choices.push((tr("Toute la bibliothèque").into(), all(&Scope::All, &Filter::default())));
            }
        }
        choices.retain(|c| !c.1.is_empty());
        if choices.is_empty() {
            return self.toast(tr("Il n'y a aucune photo à ranger ici."));
        }
        let sets = self.engine.rule_sets();
        let want = rules.map(str::to_string).or_else(|| Some(self.settings.last_rules.clone()));
        let set = sets.iter().find(|s| Some(&s.name) == want.as_ref()).or(sets.first()).cloned();
        let old = set.as_ref().map(|s| s.name.clone());
        let set = set.map(localized).unwrap_or_else(|| self.fresh_set(&choices[0].1));
        let open = (set.rules.len() == 1).then_some(0);
        self.sort = Some(SortView { choices, choice: 0, set, old, dirty: false, folder: None, names: None, later: Later::default(), tab: Tab::Go, rows: Default::default(), open });
        for e in self.engine.broken_rules() {
            self.error(tr("Un fichier de règles est illisible"), tf!("Il est laissé tel quel.\n\n{e}", e = e));
        }
    }

    /// Déplacer la sélection vers un dossier, avec la même simulation et le même journal.
    pub fn move_to(&mut self, dir: Option<PathBuf>) {
        let ids = self.targets();
        if ids.is_empty() {
            return self.toast(tr("Choisis d'abord des photos."));
        }
        let Some(dir) = dir.or_else(|| rfd::FileDialog::new().set_title(tr("Déplacer les photos vers…")).pick_folder()) else { return };
        self.sort = Some(SortView { choices: vec![(tr("Sélection##photos").into(), ids)], choice: 0, set: RuleSet::default(), old: None, dirty: false, folder: Some(dir), names: None, later: Later::default(), tab: Tab::Go, rows: Default::default(), open: None });
    }

    /// Renommer la sélection, avec la même simulation et le même journal.
    pub fn rename_files(&mut self) {
        let ids = self.targets();
        if ids.is_empty() {
            return self.toast(tr("Choisis d'abord des photos."));
        }
        let names = crate::lots::Names::new(&self.settings);
        self.sort = Some(SortView { choices: vec![(tr("Sélection##photos").into(), ids)], choice: 0, set: RuleSet::default(), old: None, dirty: false, folder: None, names: Some(names), later: Later::default(), tab: Tab::Go, rows: Default::default(), open: None });
    }

    /// Un premier jeu : tout ranger par année et par mois, là où sont déjà les photos.
    fn fresh_set(&self, ids: &[PhotoId]) -> RuleSet {
        RuleSet { name: new_name(&self.engine.rule_sets(), tr("Rangement par date")), rules: vec![self.fresh_rule(ids)], ..Default::default() }
    }
    fn fresh_rule(&self, ids: &[PhotoId]) -> Rule {
        let lib = self.engine.library();
        let folder = ids.first().and_then(|i| lib.get(*i)).and_then(|p| lib.folders.get(&p.folder));
        let place = folder.map(|f| {
            let root = lib.sources.iter().filter(|s| s.active && s.volume == f.volume && path_under(&f.path, &s.path)).map(|s| s.path.as_str()).min_by_key(|p| p.len()).unwrap_or(&f.path);
            let vars = format!("{{{}}}/{{{}}}", Var::Year.name(), Var::Month.name());
            Place { disk: lib.volumes.get(&f.volume).map(|v| v.0.clone()).unwrap_or_default(), disk_id: f.volume.clone(), folder: if root.is_empty() { vars } else { format!("{root}/{vars}") } }
        });
        Rule { enabled: true, act: Act::Move(place.unwrap_or_default()), ..Default::default() }
    }

    pub fn close_sort(&mut self) {
        if let Some(mut v) = self.sort.take() {
            self.keep_set(&mut v);
        }
    }

    /// Les règles s'enregistrent toutes seules.
    fn keep_set(&mut self, v: &mut SortView) {
        if let Some(n) = &v.names {
            n.keep(&mut self.settings);
            return self.keep_settings();
        }
        if v.folder.is_some() {
            return;
        }
        if v.dirty {
            if v.set.name.trim().is_empty() {
                v.set.name = v.old.clone().unwrap_or_else(|| new_name(&self.engine.rule_sets(), tr("Nouveau jeu")));
            }
            match self.engine.save_rule_set(v.old.as_deref(), v.set.clone()) {
                Ok(()) => {
                    v.old = Some(v.set.name.split_whitespace().collect::<Vec<_>>().join(" "));
                    v.dirty = false;
                }
                Err(e) => self.error(tr("Règles non enregistrées"), e),
            }
        }
        if let Some(o) = v.old.clone().filter(|o| *o != self.settings.last_rules) {
            self.settings.last_rules = o;
            self.keep_settings();
        }
    }

    fn choose_set(&mut self, v: &mut SortView, set: Option<RuleSet>) {
        self.keep_set(v);
        v.old = set.as_ref().map(|s| s.name.clone());
        v.set = set.map(localized).unwrap_or_else(|| {
            let ids = v.choices.get(v.choice).map(|c| c.1.as_slice()).unwrap_or_default();
            RuleSet { name: new_name(&self.engine.rule_sets(), tr("Nouveau jeu")), rules: vec![self.fresh_rule(ids)], ..Default::default() }
        });
        v.dirty = v.old.is_none();
        v.open = (v.set.rules.len() == 1).then_some(0);
    }

    pub fn launch_sort(&mut self, sim: Arc<Sim>, agent: bool) {
        match self.engine.apply_sort(sim, agent) {
            Ok(_) => {
                // Un jeu tout prêt, qui vient de servir, mérite d'être gardé.
                if let Some(v) = &mut self.sort {
                    v.dirty |= v.old.is_none();
                }
                self.close_sort();
                self.sort_phase = Some(Phase::Running);
            }
            Err(e) => self.error(tr("Ranger les photos"), e),
        }
    }

    // --- Suivre ------------------------------------------------------------------------------------

    pub fn watch_sorts(&mut self) {
        let Some(s) = self.engine.sort_state() else { return };
        if s.phase == Phase::Running {
            self.sort_phase = Some(Phase::Running);
        }
        if self.sort_phase != Some(Phase::Running) || !matches!(s.phase, Phase::Done | Phase::Stopped) {
            return;
        }
        self.sort_phase = Some(s.phase);
        self.stale = true;
        if s.kind != OpKind::Sort {
            return self.lot_done(&s);
        }
        let n = if s.undo { tn!(s.done, "{n} photo est revenue à sa place", "{n} photos sont revenues à leur place") } else { tn!(s.done, "{n} photo rangée", "{n} photos rangées") };
        if s.errors.is_empty() && s.message.is_none() {
            return self.toast(match (s.undo, s.phase) {
                (true, _) if s.done == 0 => tr("Rangement annulé.").into(),
                (true, _) => format!("{n}."),
                (_, Phase::Stopped) => tf!("Arrêté : {n}. ⌘Z les remet à leur place.", n = n),
                _ => tf!("{n}. ⌘Z annule.", n = n),
            });
        }
        let mut text = format!("{n}.");
        if let Some(m) = &s.message {
            text = format!("{text}\n\n{m}");
        }
        if !s.errors.is_empty() {
            text = format!("{text}\n\n{}", tn!(s.errors.len(), "{n} photo est restée à sa place :", "{n} photos sont restées à leur place :"));
            for (f, e) in s.errors.iter().take(8) {
                text = format!("{text}\n{f} : {e}");
            }
            if s.errors.len() > 8 {
                text.push_str("\n…");
            }
        }
        self.error(if s.undo { tr("Annulation incomplète") } else { tr("Rangement incomplet") }, text);
    }

    // --- Fenêtre ---------------------------------------------------------------------------------

    pub fn sort_screen(&mut self, ui: &mut Ui) {
        let Some(mut v) = self.sort.take() else { return };
        let ids = v.choices.get(v.choice).map(|c| c.1.as_slice()).unwrap_or_default();
        let mut h = std::hash::DefaultHasher::new();
        (format!("{:?}{:?}{:?}", v.set, v.folder, v.names), v.choice, self.engine.library().rev).hash(&mut h);
        let ask = || SortAsk {
            name: if v.names.is_some() { tr("Renommage").into() } else { v.folder.as_ref().map_or_else(|| v.set.name.clone(), |d| tf!("Vers « {dossier} »", dossier = file_name(d))) },
            photos: ids.to_vec(),
            how: match &v.folder {
                _ if v.names.is_some() => SortHow::Rename(v.names.as_ref().map(crate::lots::Names::ask).unwrap_or_default(), v.set.clash),
                Some(d) => SortHow::Folders(vec![(ids.to_vec(), d.clone())], v.set.clash),
                None => SortHow::Rules(v.set.clone()),
            },
        };
        let (sim, fresh) = v.later.get(&self.engine, h.finish(), ask);
        let sim = sim.cloned();
        let mut close = false;
        if self.dialogs.is_empty() && !ui.ctx().text_edit_focused() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            close = true;
        }
        self.sort_top(ui, &mut v, &mut close);
        let mut go = None;
        self.sort_bottom(ui, sim.as_ref(), fresh, &mut go, &mut close);
        Panel::left("sort-rules").default_size(440.0).size_range(360.0..=620.0).frame(Frame::new().fill(theme::panel()).inner_margin(Margin::symmetric(12, 6))).show(ui, |ui| {
            ScrollArea::vertical().id_salt("sort-rules").auto_shrink([false, false]).show(ui, |ui| {
                let before = v.set.clone();
                if v.names.is_some() { self.names_side(ui, &mut v) } else if v.folder.is_some() { self.folder_side(ui, &mut v) } else { self.rules_side(ui, &mut v, sim.as_ref().and_then(|s| s.as_ref().ok())) }
                v.dirty |= before != v.set;
            });
        });
        egui::CentralPanel::default().frame(Frame::new().fill(theme::canvas())).show(ui, |ui| match &sim {
            Some(Ok(s)) => {
                if !fresh {
                    ui.set_opacity(0.6);
                }
                self.sort_table(ui, &mut v, s);
            }
            Some(Err(e)) => message(ui, e),
            None => {
                ui.centered_and_justified(|ui| ui.spinner());
            }
        });
        self.sort = Some(v);
        if let Some(s) = go {
            self.dialogs.push(Dialog::Sort(s));
        }
        if close {
            self.close_sort();
        }
    }

    fn sort_top(&mut self, ui: &mut Ui, v: &mut SortView, close: &mut bool) {
        Panel::top("sort-bar").exact_size(44.0).frame(Frame::new().fill(theme::background()).inner_margin(Margin::symmetric(12, 0))).show_separator_line(false).show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                self.icon(ui, "sh-sort", 17.0, theme::accent());
                ui.label(RichText::new(if v.names.is_some() { tr("Renommer##photos") } else { tr("Ranger##photos") }).font(theme::semibold(14.0)));
                let text = |c: &Choice| format!("{} ({})", c.0, c.1.len());
                let r = ComboBox::from_id_salt("sort-what").width(230.0).selected_text(v.choices.get(v.choice).map(text).unwrap_or_default()).show_ui(ui, |ui| {
                    for (k, c) in v.choices.iter().enumerate() {
                        ui.selectable_value(&mut v.choice, k, text(c));
                    }
                });
                label(r.response, egui::Role::ComboBox, tr("Photos à ranger"));
                if v.folder.is_none() && v.names.is_none() {
                    ui.add_space(10.0);
                    ui.label(tr("avec"));
                    let sets = self.engine.rule_sets();
                    let mut pick = None;
                    let r = ComboBox::from_id_salt("sort-set").width(210.0).selected_text(&v.set.name).show_ui(ui, |ui| {
                        for s in &sets {
                            if ui.selectable_label(v.old.as_ref() == Some(&s.name), &s.name).clicked() {
                                pick = Some(Some(s.clone()));
                            }
                        }
                        if !sets.is_empty() {
                            ui.separator();
                        }
                        if ui.selectable_label(false, tr("Nouveau jeu de règles…")).clicked() {
                            pick = Some(None);
                        }
                    });
                    label(r.response, egui::Role::ComboBox, tr("Jeu de règles"));
                    if let Some(p) = pick {
                        self.choose_set(v, p);
                    }
                    let r = self.icon_button(ui, "sh-more", 15.0, false, tr("Autres actions"));
                    Popup::menu(&r).show(|ui| {
                        ui.set_min_width(230.0);
                        self.set_menu(ui, v);
                    });
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if self.icon_button(ui, "x", 14.0, false, tr("Fermer")).clicked() {
                        *close = true;
                    }
                });
            });
        });
    }

    fn set_menu(&mut self, ui: &mut Ui, v: &mut SortView) {
        if ui.button(tr("Dupliquer")).clicked() {
            let copy = RuleSet { name: new_name(&self.engine.rule_sets(), &v.set.name), ..v.set.clone() };
            self.keep_set(v);
            (v.set, v.old, v.dirty) = (copy, None, true);
            self.keep_set(v);
        }
        if ui.button(tr("Importer un fichier de règles…")).clicked()
            && let Some(p) = rfd::FileDialog::new().set_title(tr("Importer un fichier de règles…")).add_filter("TOML", &["toml"]).pick_file()
        {
            self.import_set(v, &p);
        }
        if ui.button(tr("Exporter ces règles…")).clicked()
            && let Some(p) = rfd::FileDialog::new().set_title(tr("Exporter ces règles…")).set_file_name(format!("{}.toml", v.set.name.replace('/', "-"))).save_file()
        {
            match shelfcraft_engine::write_rules(&v.set).and_then(|t| settings::write_atomic(&p, t.as_bytes()).map_err(|e| io_text(&e))) {
                Ok(()) => self.toast(tr("Règles exportées.")),
                Err(e) => self.error(tr("Exporter ces règles…"), e),
            }
        }
        ui.separator();
        if ui.button(tr("Supprimer ce jeu")).clicked() {
            let gone = v.old.take();
            v.dirty = false;
            match gone.as_deref().map(|n| self.engine.delete_rule_set(n)) {
                Some(Err(e)) => self.error(tr("Supprimer ce jeu"), e),
                Some(Ok(())) => self.toast(tr("Jeu de règles mis à la Corbeille.")),
                None => {}
            }
            let next = self.engine.rule_sets().into_iter().next();
            self.choose_set(v, next);
        }
    }

    pub fn import_set(&mut self, v: &mut SortView, p: &Path) {
        match std::fs::read_to_string(p).map_err(|e| io_text(&e)).and_then(|t| shelfcraft_engine::parse_rules(&t)) {
            Ok(mut s) => {
                self.keep_set(v);
                s.name = new_name(&self.engine.rule_sets(), if s.name.trim().is_empty() { tr("Nouveau jeu") } else { s.name.trim() });
                (v.set, v.old, v.dirty, v.open) = (localized(s), None, true, None);
                self.keep_set(v);
            }
            Err(e) => self.error(tr("Ce fichier de règles est illisible"), e),
        }
    }

    fn sort_bottom(&mut self, ui: &mut Ui, sim: Option<&Result<Arc<Sim>, String>>, fresh: bool, go: &mut Option<Arc<Sim>>, close: &mut bool) {
        Panel::bottom("sort-status").exact_size(46.0).frame(Frame::new().fill(theme::background()).inner_margin(Margin::symmetric(12, 0))).show_separator_line(false).show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                let sim = sim.and_then(|s| s.as_ref().ok());
                let t = sim.map(|s| s.totals()).unwrap_or_default();
                if !fresh {
                    ui.spinner();
                    faint(ui, tr("Simulation…"));
                } else {
                    faint(ui, tr("Simulation : rien n'a encore bougé."));
                    if t.numbered > 0 {
                        faint(ui, &format!("· {}", tn!(t.numbered, "{n} nom complété d'un numéro", "{n} noms complétés d'un numéro")));
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let busy = self.engine.sorting() || self.engine.importing();
                    ui.add_enabled_ui(fresh && t.any() && !busy, |ui| {
                        if primary(ui, &apply_label(&t)) {
                            *go = sim.cloned();
                        }
                    });
                    if ui.button(tr("Fermer")).clicked() {
                        *close = true;
                    }
                    if busy {
                        faint(ui, tr("Un import ou un rangement est en cours."));
                    }
                });
            });
        });
    }

    fn names_side(&mut self, ui: &mut Ui, v: &mut SortView) {
        if let Some(n) = &mut v.names {
            n.side(ui);
        }
        divider(ui);
        clash_choice(ui, &mut v.set.clash, tr("Garder l'ancien nom"));
        divider(ui);
        faint(ui, tr("Un RAW, son JPEG et leurs XMP prennent le même nom. Le compteur suit l'ordre affiché dans la grille."));
    }

    fn folder_side(&mut self, ui: &mut Ui, v: &mut SortView) {
        section(ui, tr("Déplacer vers"));
        if let Some(d) = v.folder.clone() {
            ui.label(file_name(&d));
            faint(ui, &d.display().to_string());
        }
        ui.add_space(4.0);
        if ui.button(tr("Changer de dossier…")).clicked()
            && let Some(d) = rfd::FileDialog::new().set_title(tr("Déplacer les photos vers…")).pick_folder()
        {
            v.folder = Some(d);
        }
        divider(ui);
        clash_choice(ui, &mut v.set.clash, tr("Laisser la photo où elle est"));
        divider(ui);
        faint(ui, tr("Un RAW, son JPEG et leurs XMP bougent toujours ensemble."));
    }

    fn rules_side(&mut self, ui: &mut Ui, v: &mut SortView, sim: Option<&Arc<Sim>>) {
        ui.horizontal(|ui| {
            section(ui, tr("Nom"));
            label(ui.add(TextEdit::singleline(&mut v.set.name).desired_width(f32::INFINITY)), egui::Role::TextInput, tr("Nom du jeu de règles"));
        });
        ui.add_space(4.0);
        for (m, l) in [(Mode::First, tr("La première règle qui correspond gagne")), (Mode::All, tr("Toutes les règles s'appliquent"))] {
            ui.radio_value(&mut v.set.mode, m, l);
        }
        divider(ui);
        section(ui, tr("Règles, dans l'ordre"));
        let hits = sim.map(|s| shelfcraft_engine::Engine::rule_hits(s)).unwrap_or_default();
        let mut act = None;
        let count = v.set.rules.len();
        for k in 0..count {
            let mut r = std::mem::take(&mut v.set.rules[k]);
            self.rule_card(ui, &mut r, (k, count), hits.get(&k).copied().unwrap_or(0), &mut v.open, &mut act);
            v.set.rules[k] = r;
            ui.add_space(6.0);
        }
        match act {
            Some(Move::Up(k)) => v.set.rules.swap(k, k - 1),
            Some(Move::Down(k)) => v.set.rules.swap(k, k + 1),
            Some(Move::Drop(k)) => drop(v.set.rules.remove(k)),
            None => {}
        }
        if act.is_some() {
            v.open = None;
        }
        if ui.button(tr("Ajouter une règle")).clicked() {
            let ids = v.choices.get(v.choice).map(|c| c.1.as_slice()).unwrap_or_default();
            let mut r = self.fresh_rule(ids);
            r.conditions.push(Condition { field: Subject::Camera, is: Test::Contains, ..Default::default() });
            v.set.rules.push(r);
            v.open = Some(v.set.rules.len() - 1);
        }
        divider(ui);
        clash_choice(ui, &mut v.set.clash, tr("Laisser la photo où elle est"));
        divider(ui);
        faint(ui, tr("Un RAW, son JPEG et leurs XMP bougent toujours ensemble, d'après le RAW. Les règles s'enregistrent toutes seules."));
    }

    fn rule_card(&mut self, ui: &mut Ui, r: &mut Rule, (k, count): (usize, usize), hits: usize, open: &mut Option<usize>, act: &mut Option<Move>) {
        let shown = *open == Some(k);
        let error = self.engine.check_rule(r).filter(|_| r.enabled);
        let edge = if error.is_some() { theme::warn() } else if shown { theme::outline() } else { theme::divider() };
        ui.push_id(("rule", k), |ui| {
            Frame::new().fill(theme::background()).stroke(Stroke::new(1.0, edge)).corner_radius(6.0).inner_margin(Margin::symmetric(10, 7)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let title = r.title();
                    let c = ui.checkbox(&mut r.enabled, "");
                    label(c, egui::Role::CheckBox, &tf!("Activer « {nom} »", nom = title)).on_hover_text(tr("Activer ou non cette règle"));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        if self.icon_button(ui, "x", 11.0, false, &tf!("Supprimer « {nom} »", nom = title)).clicked() {
                            *act = Some(Move::Drop(k));
                        }
                        if k + 1 < count && self.icon_button(ui, "chevron-down", 12.0, false, tr("Descendre")).clicked() {
                            *act = Some(Move::Down(k));
                        }
                        if k > 0 && self.icon_button(ui, "chevron-up", 12.0, false, tr("Monter")).clicked() {
                            *act = Some(Move::Up(k));
                        }
                        if r.enabled {
                            faint(ui, &hits.to_string());
                        }
                        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click());
                        text_in(ui, rect, &format!("{}. {title}", k + 1), 13.0, if r.enabled { theme::text() } else { theme::disabled() }, Align2::LEFT_CENTER);
                        if label(resp, egui::Role::Button, &tf!("Règle {n} : {nom}", n = k + 1, nom = title)).clicked() {
                            *open = (!shown).then_some(k);
                        }
                    });
                });
                if shown {
                    self.rule_body(ui, r);
                } else if !r.conditions.is_empty() {
                    let list: Vec<String> = r.conditions.iter().map(sentence).collect();
                    faint(ui, &list.join(if r.how == How::All { tr(" et ") } else { tr(" ou ") }));
                }
                if let Some(e) = error {
                    warn(ui, &e);
                }
            });
        });
    }

    fn rule_body(&mut self, ui: &mut Ui, r: &mut Rule) {
        ui.add_space(2.0);
        label(ui.add(TextEdit::singleline(&mut r.name).hint_text(tr("Nom de la règle, facultatif")).desired_width(f32::INFINITY)), egui::Role::TextInput, tr("Nom de la règle"));
        ui.add_space(6.0);
        if r.conditions.is_empty() {
            faint(ui, tr("Sans condition : toutes les photos."));
        } else {
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr("Si##règle")).font(theme::semibold(13.0)));
                let text = |h: How| if h == How::All { tr("toutes les conditions sont remplies") } else { tr("au moins une condition est remplie") };
                let c = ComboBox::from_id_salt("how").width(270.0).selected_text(text(r.how)).show_ui(ui, |ui| {
                    for h in [How::All, How::Any] {
                        ui.selectable_value(&mut r.how, h, text(h));
                    }
                });
                label(c.response, egui::Role::ComboBox, tr("Combinaison des conditions"));
            });
        }
        let mut gone = None;
        for (j, c) in r.conditions.iter_mut().enumerate() {
            ui.push_id(j, |ui| {
                if self.condition(ui, c, j) {
                    gone = Some(j);
                }
            });
        }
        if let Some(j) = gone {
            r.conditions.remove(j);
        }
        if ui.button(tr("Ajouter une condition")).clicked() {
            r.conditions.push(Condition { field: Subject::Rating, is: Test::Min, value: "3".into(), ..Default::default() });
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr("Alors")).font(theme::semibold(13.0)));
            let place = r.act.place().cloned();
            let c = ComboBox::from_id_salt("act").width(200.0).selected_text(r.act.name()).show_ui(ui, |ui| {
                let p = || place.clone().unwrap_or_else(|| self.fresh_rule(&self.chosen()).act.place().cloned().unwrap_or_default());
                for a in [Act::Move(p()), Act::Copy(p()), Act::Collect { collection: String::new() }, Act::Keyword { keyword: String::new() }, Act::Color { color: "red".into() }] {
                    let on = std::mem::discriminant(&a) == std::mem::discriminant(&r.act);
                    if ui.selectable_label(on, a.name()).clicked() && !on {
                        r.act = a;
                    }
                }
            });
            label(c.response, egui::Role::ComboBox, tr("Action"));
        });
        match &mut r.act {
            Act::Move(p) | Act::Copy(p) => self.place(ui, p),
            Act::Collect { collection } => {
                let all: Vec<String> = self.engine.library().collections.values().filter(|c| c.content == Content::Album).map(|c| c.name.clone()).collect();
                suggest(ui, tr("Collection"), collection, &all, tr("Créée si elle n'existe pas"), false);
            }
            Act::Keyword { keyword } => {
                let all: Vec<String> = self.facets.keywords.keys().cloned().collect();
                suggest(ui, tr("Mot-clé"), keyword, &all, tr("Lieu|Paris"), false);
            }
            Act::Color { color } => {
                ui.horizontal(|ui| {
                    for l in Label::ALL.into_iter().map(Some).chain([None]) {
                        let code = l.map_or("none", Label::code);
                        if label_dot(ui, l, color == code, 18.0).clicked() {
                            *color = code.into();
                        }
                    }
                });
            }
        }
    }

    /// Disque et dossier d'arrivée.
    fn place(&mut self, ui: &mut Ui, p: &mut Place) {
        ui.horizontal(|ui| {
            let disks: Vec<(String, String)> = self.engine.library().volumes.iter().filter(|v| v.1.1.is_some()).map(|(id, v)| (id.clone(), v.0.clone())).collect();
            let c = ComboBox::from_id_salt("disk").width(150.0).selected_text(if p.disk.is_empty() { tr("Disque…") } else { &p.disk }).show_ui(ui, |ui| {
                for (id, name) in disks {
                    if ui.selectable_label(p.disk_id == id, &name).clicked() {
                        (p.disk, p.disk_id) = (name, id);
                    }
                }
            });
            label(c.response, egui::Role::ComboBox, tr("Disque de destination"));
            if ui.button(tr("Choisir un dossier…")).clicked()
                && let Some(d) = rfd::FileDialog::new().set_title(tr("Où ranger ces photos ?")).pick_folder()
            {
                let list = self.engine.platform().volumes();
                let d = d.canonicalize().unwrap_or(d);
                if let Some(v) = platform::volume_of(&list, &d) {
                    let rel = d.strip_prefix(&v.mount).map(|r| r.to_string_lossy().into_owned()).unwrap_or_default();
                    *p = Place { disk: v.name.clone(), disk_id: v.uuid.clone(), folder: rel };
                }
            }
        });
        label(ui.add(TextEdit::singleline(&mut p.folder).desired_width(f32::INFINITY).hint_text("Photos/2026")), egui::Role::TextInput, tr("Dossier de destination"));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            let chip = |ui: &mut Ui, t: &str| ui.add(egui::Button::new(RichText::new(t).size(11.5).color(theme::muted())).corner_radius(10.0)).clicked();
            let mut add = None;
            for v in [Var::Year, Var::Month, Var::Day, Var::Date, Var::Camera, Var::Lens] {
                if chip(ui, v.name()) {
                    add = Some(v.name().to_string());
                }
            }
            if chip(ui, tr("mot-clé")) {
                add = Some(format!("{}:Client", tr("mot-clé")));
            }
            if let Some(a) = add {
                let sep = if p.folder.is_empty() || p.folder.ends_with(['/', ' ', '-', '_']) { "" } else { "/" };
                p.folder.push_str(&format!("{sep}{{{a}}}"));
            }
        });
    }

    /// Une condition ; `true` : la retirer.
    fn condition(&mut self, ui: &mut Ui, c: &mut Condition, j: usize) -> bool {
        let mut gone = false;
        ui.horizontal(|ui| {
            let r = ComboBox::from_id_salt("field").width(122.0).height(420.0).selected_text(c.field.name()).show_ui(ui, |ui| {
                for s in Subject::ALL {
                    if ui.selectable_label(c.field == s, s.name()).clicked() && c.field != s {
                        let value = s.choices().first().map(|c| c.0.to_string()).unwrap_or_default();
                        *c = Condition { field: s, is: s.tests()[0], value, to: String::new() };
                    }
                }
            });
            label(r.response, egui::Role::ComboBox, &tf!("Critère {n}", n = j + 1));
            let r = ComboBox::from_id_salt("test").width(96.0).selected_text(c.is.name(c.field)).show_ui(ui, |ui| {
                for t in c.field.tests() {
                    ui.selectable_value(&mut c.is, *t, t.name(c.field));
                }
            });
            label(r.response, egui::Role::ComboBox, &tf!("Comparaison {n}", n = j + 1));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                gone = self.icon_button(ui, "x", 11.0, false, &tf!("Retirer la condition {n}", n = j + 1)).clicked();
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| self.value(ui, c, j));
            });
        });
        gone
    }

    fn value(&mut self, ui: &mut Ui, c: &mut Condition, j: usize) {
        let name = tf!("Valeur {n}", n = j + 1);
        if c.field.input() == Input::Choice {
            let choices = c.field.choices();
            let on: Vec<String> = c.value.split(',').map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).collect();
            let shown: Vec<&str> = choices.iter().filter(|x| on.iter().any(|o| o == x.0)).map(|x| x.1).collect();
            let shown = if shown.is_empty() { tr("Choisir…").to_string() } else { shown.join(", ") };
            let r = ComboBox::from_id_salt("value").width(ui.available_width()).truncate().selected_text(shown).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show_ui(ui, |ui| {
                for (code, name) in &choices {
                    let mut set = on.iter().any(|o| o == code);
                    if ui.checkbox(&mut set, *name).changed() {
                        let list: Vec<&str> = choices.iter().map(|x| x.0).filter(|x| if x == code { set } else { on.iter().any(|o| o == x) }).collect();
                        c.value = list.join(", ");
                    }
                }
            });
            label(r.response, egui::Role::ComboBox, &name);
            return;
        }
        let known: Vec<String> = match c.field {
            Subject::Camera => self.facets.cameras.keys().map(|k| k.to_string()).collect(),
            Subject::Lens => self.facets.lenses.keys().map(|k| k.to_string()).collect(),
            Subject::Keyword => self.facets.keywords.keys().cloned().collect(),
            Subject::Collection => self.engine.library().collections.values().map(|c| c.name.clone()).collect(),
            _ => Vec::new(),
        };
        let hint = match c.field {
            Subject::Shutter => "1/250",
            Subject::Aperture => "2.8",
            Subject::Iso => "3200",
            Subject::Focal => "35",
            Subject::Date => tr("2026-03 ou 15/03/2026"),
            Subject::Hour => "18:30",
            Subject::Extension => "rw2, jpg",
            Subject::LongEdge => "4000",
            Subject::Megapixels => "24",
            _ => "",
        };
        if c.is == Test::Between {
            let w = (ui.available_width() - 26.0) / 2.0;
            label(ui.add(TextEdit::singleline(&mut c.value).hint_text(hint).desired_width(w - 8.0)), egui::Role::TextInput, &name);
            ui.label(tr("et"));
            label(ui.add(TextEdit::singleline(&mut c.to).desired_width(w - 8.0)), egui::Role::TextInput, &tf!("Fin {n}", n = j + 1));
        } else {
            suggest(ui, &name, &mut c.value, &known, hint, c.field.input() == Input::List);
        }
    }

    // --- Tableau -----------------------------------------------------------------------------------

    fn sort_table(&mut self, ui: &mut Ui, v: &mut SortView, sim: &Arc<Sim>) {
        let mut counts = [0usize; 5];
        for l in &sim.lines {
            counts[Tab::of(&l.status) as usize] += 1;
        }
        if counts[v.tab as usize] == 0 {
            v.tab = Tab::ALL.into_iter().find(|t| counts[*t as usize] > 0).unwrap_or_default();
        }
        Frame::new().inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
            ui.horizontal(|ui| {
                for t in Tab::ALL.into_iter().filter(|t| counts[*t as usize] > 0) {
                    let name = if v.names.is_some() && t == Tab::Go { tr("À renommer") } else { t.name() };
                    let text = RichText::new(format!("{name}  {}", counts[t as usize])).size(12.5);
                    if ui.selectable_label(v.tab == t, text).clicked() {
                        v.tab = t;
                    }
                }
            });
        });
        let key = Arc::as_ptr(sim) as usize;
        if (v.rows.0, v.rows.1) != (key, v.tab) {
            v.rows = (key, v.tab, sim.lines.iter().enumerate().filter(|l| Tab::of(&l.1.status) == v.tab).map(|l| l.0).collect());
        }
        let width = ui.available_width();
        // Vignette et chemin de départ, arrivée, règle.
        let cols = [0.0, width * 0.42, width * 0.82, width].map(|x| x + ui.max_rect().min.x);
        let head = ui.allocate_exact_size(vec2(width, 22.0), Sense::hover()).0;
        let last = if !matches!(v.tab, Tab::Go | Tab::Here) { tr("Raison") } else if v.names.is_some() { "" } else { tr("Règle") };
        let split = if last == tr("Raison") { [cols[0], cols[1], width * 0.62 + cols[0], cols[3]] } else { cols };
        for (k, t) in [tr("Maintenant"), tr("Après"), last].into_iter().enumerate() {
            text_in(ui, Rect::from_min_max(pos2(split[k] + 12.0, head.min.y), pos2(split[k + 1] - 6.0, head.max.y)), t, 11.5, theme::faint(), Align2::LEFT_CENTER);
        }
        ScrollArea::vertical().id_salt(("sort-table", v.tab as usize)).auto_shrink([false, false]).show_rows(ui, 44.0, v.rows.2.len(), |ui, range| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for l in v.rows.2.get(range).unwrap_or_default().iter().filter_map(|k| sim.lines.get(*k)) {
                let (r, resp) = ui.allocate_exact_size(vec2(width, 44.0 + ui.spacing().item_spacing.y), Sense::hover());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, format!("{} → {}", l.from, l.to)));
                if resp.hovered() {
                    ui.painter().rect_filled(r, 0.0, theme::hover());
                }
                ui.painter().hline(r.x_range(), r.max.y, Stroke::new(1.0, theme::divider()));
                let cell = |k: usize| Rect::from_min_max(pos2(split[k] + 12.0, r.min.y + 4.0), pos2(split[k + 1] - 6.0, r.max.y - 4.0));
                let thumb = Rect::from_min_size(cell(0).min, vec2(48.0, cell(0).height()));
                self.small_thumb(ui, l.photos[0], thumb);
                let from = Rect::from_min_max(pos2(thumb.max.x + 8.0, cell(0).min.y), cell(0).max);
                let extra = if l.files > 1 { tn!(l.files - 1, "+ {n} fichier", "+ {n} fichiers") } else { String::new() };
                two_lines(ui, from, &l.from, &extra, theme::text());
                let new = if l.status == Status::Numbered { theme::warn() } else { theme::text() };
                if l.dest_folder().is_some() || !l.to.contains('/') { two_lines(ui, cell(1), &l.to, if l.status == Status::Numbered { tr("numéro ajouté") } else { "" }, new) } else { two_lines(ui, cell(1), &l.to, "", theme::faint()) }
                let (text, color) = match &l.status {
                    Status::Waiting(d) => (tf!("« {nom} » est débranché : la règle attend", nom = d), theme::muted()),
                    Status::Blocked(w) => (w.clone(), theme::warn()),
                    Status::Unsorted(w) => (w.clone(), theme::muted()),
                    _ => (l.title.to_string(), theme::muted()),
                };
                let c = cell(2);
                if l.file_date {
                    let half = c.center().y;
                    text_in(ui, Rect::from_min_max(c.min, pos2(c.max.x, half)), &text, 12.0, color, Align2::LEFT_CENTER);
                    text_in(ui, Rect::from_min_max(pos2(c.min.x, half), c.max), tr("date du fichier"), 11.0, theme::faint(), Align2::LEFT_CENTER);
                } else {
                    text_in(ui, c, &text, 12.0, color, Align2::LEFT_CENTER);
                }
                resp.on_hover_ui(|ui| {
                    ui.label(&l.from);
                    if !l.to.is_empty() {
                        ui.label(format!("→ {}", l.to));
                    }
                    faint(ui, &format!("{text} · {}", size_text(l.bytes)));
                    if l.file_date {
                        faint(ui, tr("Sans date de prise de vue : celle du fichier est utilisée."));
                    }
                });
            }
        });
    }

    fn small_thumb(&mut self, ui: &Ui, id: PhotoId, r: Rect) {
        let Some((print, o)) = self.engine.library().get(id).map(|p| (p.print, p.orientation())) else { return };
        let (tex, fresh) = self.textures.thumb(id, print);
        match tex {
            Some(t) => {
                let (w, h) = if o.swaps() { (t.h, t.w) } else { (t.w, t.h) };
                paint_photo(ui.painter(), t.id(), fit(r, w as f32, h as f32), o);
            }
            None => drop(ui.painter().rect_filled(fit(r, 3.0, 2.0), 2.0, theme::panel())),
        }
        if !fresh && !self.want_thumbs.contains(&id) {
            self.want_thumbs.push(id);
        }
        self.visible.insert(id);
    }

    // --- Dialogues ---------------------------------------------------------------------------------

    /// Ce que fera un rangement, en clair. Renvoie le libellé du bouton.
    pub fn sort_summary(&mut self, ui: &mut Ui, sim: &Sim) -> String {
        let t = sim.totals();
        for (n, l) in [
            (t.moved, tn!(t.moved, "{n} fichier sera déplacé, XMP compris.", "{n} fichiers seront déplacés, XMP compris.")),
            (t.copied, tn!(t.copied, "{n} fichier sera copié, XMP compris.", "{n} fichiers seront copiés, XMP compris.")),
            (t.marked, tn!(t.marked, "{n} photo recevra un mot-clé, une couleur ou une collection.", "{n} photos recevront un mot-clé, une couleur ou une collection.")),
        ] {
            if n > 0 {
                ui.label(l);
            }
        }
        let left = t.blocked + t.waiting + t.unsorted;
        if left > 0 {
            faint(ui, &tn!(left, "{n} photo reste où elle est.", "{n} photos restent où elles sont."));
        }
        ui.add_space(4.0);
        let lines: Vec<&shelfcraft_engine::Line> = sim.lines.iter().filter(|l| l.status.goes()).collect();
        Frame::new().fill(theme::background()).corner_radius(5.0).inner_margin(Margin::symmetric(8, 6)).show(ui, |ui| {
            ScrollArea::vertical().id_salt("sort-summary").max_height(150.0).auto_shrink([false, true]).show_rows(ui, 17.0, lines.len(), |ui, range| {
                for l in &lines[range] {
                    let r = ui.allocate_exact_size(vec2(ui.available_width(), 17.0), Sense::hover()).0;
                    let half = r.center().x;
                    text_in(ui, Rect::from_min_max(r.min, pos2(half - 6.0, r.max.y)), l.from.rsplit('/').next().unwrap_or_default(), 11.5, theme::muted(), Align2::LEFT_CENTER);
                    text_tail(ui, Rect::from_min_max(pos2(half, r.min.y), r.max), &l.to, 11.5, theme::text());
                }
            });
        });
        let other = sim.lines.iter().any(|l| l.status.goes() && matches!(l.act.as_deref(), Some(Act::Move(_))) && l.leaves_disk());
        if other {
            faint(ui, tr("Vers un autre disque : chaque copie est vérifiée, puis l'original va à la Corbeille."));
        }
        for (v, p) in &sim.follow {
            let disk = self.engine.library().volumes.get(v).map(|v| v.0.clone()).unwrap_or_default();
            faint(ui, &tf!("« {dossier} » rejoindra la bibliothèque.", dossier = format!("{disk}/{p}")));
        }
        faint(ui, tr("Tout est noté dans le journal des opérations, et ⌘Z annule."));
        apply_label(&t)
    }

    /// Demande avant de remettre les fichiers à leur place.
    pub fn ask_undo_sort(&mut self, id: i64, agent: bool, act: i64) {
        let (name, kind) = self.engine.library().operations.get(&id).map(|o| (o.name.clone(), o.extra.kind)).unwrap_or_default();
        if kind.rewrites() {
            match self.engine.operation_rewrites(id) {
                Ok(list) => self.dialogs.push(Dialog::UndoSort(UndoAsk { id, name, moved: list.iter().filter(|r| r.done).count(), copied: 0, kind, agent, act })),
                Err(e) => {
                    self.error(tr("Journal des opérations"), e);
                    self.engine.refuse_sort();
                }
            }
            return;
        }
        match self.engine.operation_files(id) {
            Ok(files) => {
                let n = |copy: bool| files.iter().filter(|f| f.done && f.copy == copy).count();
                self.dialogs.push(Dialog::UndoSort(UndoAsk { id, name, moved: n(false), copied: n(true), kind, agent, act }));
            }
            Err(e) => {
                self.error(tr("Journal des opérations"), e);
                self.engine.refuse_sort();
            }
        }
    }

    /// `true` : fermer.
    pub fn undo_sort_body(&mut self, ui: &mut Ui, u: &UndoAsk, enter: bool, esc: bool) -> bool {
        if u.agent {
            self.ask_heading(ui, u.act);
        } else {
            ui.heading(if u.kind == OpKind::Sort { tr("Annuler ce rangement ?") } else { tr("Annuler cette opération ?") });
        }
        ui.label(tf!("« {nom} »", nom = u.name));
        if u.moved > 0 && u.kind != OpKind::Sort {
            ui.label(match u.kind {
                OpKind::Rename => tn!(u.moved, "{n} fichier reprendra son ancien nom, XMP compris.", "{n} fichiers reprendront leur ancien nom, XMP compris."),
                OpKind::Trash => tn!(u.moved, "{n} fichier sortira de la Corbeille et reprendra sa place.", "{n} fichiers sortiront de la Corbeille et reprendront leur place."),
                _ => tn!(u.moved, "{n} fichier redeviendra exactement comme avant.", "{n} fichiers redeviendront exactement comme avant."),
            });
        } else if u.moved > 0 {
            ui.label(tn!(u.moved, "{n} fichier reviendra à sa place, XMP compris.", "{n} fichiers reviendront à leur place, XMP compris."));
        }
        if u.copied > 0 {
            ui.label(tn!(u.copied, "{n} copie ira à la Corbeille.", "{n} copies iront à la Corbeille."));
        }
        if u.kind == OpKind::Sort || u.kind == OpKind::Trash {
            faint(ui, tr("Les mots-clés, couleurs et collections ajoutés sont retirés. Les notes posées depuis restent."));
        }
        if u.agent {
            self.trust_box(ui, u.act);
        }
        ui.add_space(14.0);
        let mut done = None;
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let l = if u.kind != OpKind::Sort { tr("Annuler l'opération").to_string() } else if u.moved + u.copied > 0 { tn!(u.moved + u.copied, "Annuler le rangement ({n} fichier)", "Annuler le rangement ({n} fichiers)") } else { tr("Annuler le rangement").to_string() };
            // Entrée ne suffit pas pour un agent : l'utilisateur est peut-être en train de trier.
            if primary(ui, &l) || enter && !u.agent {
                done = Some(true);
            }
            if ui.button(if u.agent { tr("Refuser") } else { tr("Ne rien changer") }).clicked() || esc {
                done = Some(false);
            }
        });
        if done == Some(true) {
            match on_behalf(u.act, || self.engine.undo_operation(u.id, u.agent)) {
                Ok(_) => self.sort_phase = Some(Phase::Running),
                Err(e) => self.error(tr("Annuler le rangement"), e),
            }
        }
        if let Some(yes) = done.filter(|_| u.agent) {
            self.answered(u.act, yes);
            self.engine.refuse_sort();
        }
        done.is_some()
    }

    pub fn journal_body(&mut self, ui: &mut Ui, j: &mut Journal) {
        ui.heading(tr("Journal des opérations"));
        ui.add_space(6.0);
        let list = self.engine.operations();
        if list.is_empty() {
            faint(ui, tr("Aucune opération pour l'instant."));
        }
        let busy = self.engine.sorting();
        ScrollArea::vertical().id_salt("journal").max_height(270.0).auto_shrink([false, true]).show_rows(ui, 46.0, list.len(), |ui, range| {
            for o in &list[range] {
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::click());
                let on = j.open.as_ref().is_some_and(|x| x.0 == o.id);
                if on || resp.hovered() {
                    ui.painter().rect_filled(r, 5.0, if on { theme::selected() } else { theme::hover() });
                }
                let can = o.undoes.is_none() && matches!(o.state, OpState::Done | OpState::Stopped | OpState::Running) && !busy;
                let r = r.shrink2(vec2(8.0, 4.0));
                let text = Rect::from_min_max(r.min, pos2(r.max.x - if can { 90.0 } else { 0.0 }, r.max.y));
                let half = |a: f32, b: f32| Rect::from_min_max(pos2(text.min.x, text.min.y + text.height() * a), pos2(text.max.x, text.min.y + text.height() * b));
                let when = date::show(o.at + self.engine.platform().local_offset(o.at), true);
                let name = if o.undoes.is_some() { tf!("Annulation de « {nom} »", nom = o.name) } else { o.name.clone() };
                let title = format!("{}  ·  {name}", &when[..when.len().saturating_sub(3)]);
                text_in(ui, half(0.0, 0.5), &title, 13.0, theme::text(), Align2::LEFT_CENTER);
                let mut more = tf!("{n} sur {total}", n = tn!(o.done, "{n} photo", "{n} photos"), total = o.photos);
                let state = match o.state {
                    OpState::Running if busy => tr("en cours"),
                    OpState::Running => tr("interrompu, en attente de son disque"),
                    OpState::Done => tr("terminé"),
                    OpState::Stopped => tr("arrêté avant la fin"),
                    OpState::Undone => tr("annulé"),
                };
                more = format!("{more}  ·  {state}");
                if o.agent {
                    more = format!("{more}  ·  {}", tr("par un agent"));
                }
                text_in(ui, half(0.5, 1.0), &more, 11.5, theme::faint(), Align2::LEFT_CENTER);
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &title));
                if can {
                    let b = Rect::from_center_size(pos2(r.max.x - 40.0, r.center().y), vec2(80.0, 24.0));
                    if label(ui.put(b, egui::Button::new(tr("Annuler…"))), egui::Role::Button, &tf!("Annuler « {nom} »", nom = o.name)).clicked() {
                        self.ask_undo_sort(o.id, false, 0);
                    }
                }
                if resp.clicked() {
                    j.open = if on { None } else { Some((o.id, self.journal_files(o))) };
                }
            }
        });
        if let Some((_, files)) = &j.open {
            divider(ui);
            let lib = self.engine.library();
            let full = |p: &(String, String)| if p.1.is_empty() || !lib.volumes.contains_key(&p.0) { p.1.clone() } else { format!("{}/{}", lib.volumes.get(&p.0).map_or("?", |v| v.0.as_str()), p.1) };
            ScrollArea::vertical().id_salt("journal-files").max_height(160.0).auto_shrink([false, true]).show_rows(ui, 18.0, files.len(), |ui, range| {
                for f in &files[range] {
                    let r = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover()).0;
                    let c = if f.done { theme::text() } else { theme::disabled() };
                    let half = r.center().x;
                    text_tail(ui, Rect::from_min_max(r.min, pos2(half - 20.0, r.max.y)), &full(&f.from), 11.5, c);
                    text_in(ui, Rect::from_min_max(pos2(half - 14.0, r.min.y), pos2(half + 6.0, r.max.y)), if f.copy { "+" } else { "→" }, 11.5, theme::faint(), Align2::LEFT_CENTER);
                    text_tail(ui, Rect::from_min_max(pos2(half + 8.0, r.min.y), r.max), &full(&f.to), 11.5, c);
                }
            });
            if files.is_empty() {
                faint(ui, tr("Aucun fichier touché : seules les notes ont changé."));
            }
        }
    }
}

impl App {
    /// Fichiers d'une opération, pour le journal. Une photo réécrite reste où elle est.
    fn journal_files(&self, o: &Operation) -> Vec<OpFile> {
        if !o.extra.kind.rewrites() {
            let mut v = self.engine.operation_files(o.id).unwrap_or_default();
            if o.extra.kind == OpKind::Trash {
                v.iter_mut().for_each(|f| f.to = (String::new(), tr("Corbeille").into()));
            }
            return v;
        }
        let what = if o.extra.kind == OpKind::Rotate { tr("orientation changée") } else { tr("notes écrites") };
        self.engine.operation_rewrites(o.id).unwrap_or_default().into_iter().map(|r| OpFile { from: r.at, to: (String::new(), what.into()), done: r.done, ..Default::default() }).collect()
    }
}

fn file_name(d: &Path) -> String {
    d.file_name().map_or_else(|| d.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// « ISO au moins 3200 ».
fn sentence(c: &Condition) -> String {
    let value = if c.field.input() == Input::Choice {
        let all = c.field.choices();
        c.value.split(',').map(str::trim).map(|v| all.iter().find(|x| x.0 == v).map_or(v, |x| x.1)).collect::<Vec<_>>().join(", ")
    } else {
        c.value.clone()
    };
    let end = if c.is == Test::Between { format!(" {} {}", tr("et"), c.to) } else { String::new() };
    format!("{} {} {value}{end}", c.field.name(), c.is.name(c.field))
}

fn clash_choice(ui: &mut Ui, c: &mut Clash, stay: &str) {
    section(ui, tr("Si un nom est déjà pris"));
    for (k, l) in [(Clash::Number, tr("Ajouter un numéro : photo-1, photo-2…")), (Clash::Stop, stay)] {
        ui.radio_value(c, k, l);
    }
    faint(ui, tr("Aucun fichier n'est jamais remplacé."));
}

/// Champ libre avec les valeurs connues dans un menu ; `many` : elles s'ajoutent à la suite.
fn suggest(ui: &mut Ui, name: &str, text: &mut String, known: &[String], hint: &str, many: bool) {
    let menu = if known.is_empty() { 0.0 } else { 26.0 };
    ui.horizontal(|ui| {
        label(ui.add(TextEdit::singleline(text).hint_text(hint).desired_width(ui.available_width() - menu - 10.0)), egui::Role::TextInput, name);
        if !known.is_empty() {
            let r = label(ui.button("…"), egui::Role::Button, &tf!("{nom} : valeurs connues", nom = name));
            Popup::menu(&r).show(|ui| {
                ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                    for k in known {
                        if ui.button(k).clicked() {
                            if many && !text.trim().is_empty() {
                                text.push_str(", ");
                                text.push_str(k);
                            } else {
                                *text = k.clone();
                            }
                        }
                    }
                });
            });
        }
    });
}

/// Nom du fichier, puis son dossier et un complément.
fn two_lines(ui: &Ui, r: Rect, path: &str, extra: &str, color: Color32) {
    let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
    if dir.is_empty() && extra.is_empty() {
        return text_in(ui, r, name, 12.5, color, Align2::LEFT_CENTER);
    }
    let half = r.center().y;
    let first = Rect::from_min_max(r.min, pos2(r.max.x, half));
    let w = ui.painter().layout_no_wrap(extra.into(), egui::FontId::proportional(11.0), theme::faint()).size().x;
    text_in(ui, Rect::from_min_max(first.min, pos2(first.max.x - w - 6.0, half)), name, 12.5, color, Align2::LEFT_CENTER);
    text_in(ui, first, extra, 11.0, if color == theme::warn() { color } else { theme::faint() }, Align2::RIGHT_CENTER);
    text_tail(ui, Rect::from_min_max(pos2(r.min.x, half), r.max), dir, 11.0, theme::faint());
}

/// Texte tronqué au début : la fin d'un chemin est ce qui compte.
fn text_tail(ui: &Ui, r: Rect, t: &str, size: f32, color: Color32) {
    let font = egui::FontId::proportional(size);
    let wide = |s: &str| ui.painter().layout_no_wrap(s.into(), font.clone(), color).size().x;
    let total = wide(t);
    if total <= r.width() {
        return text_in(ui, r, t, size, color, Align2::LEFT_CENTER);
    }
    // D'abord une estimation, puis un ajustement.
    let n = t.chars().count();
    let mut keep = ((r.width() / total) * n as f32) as usize;
    loop {
        let s: String = std::iter::once('…').chain(t.chars().skip(n - keep.min(n))).collect();
        if keep == 0 || wide(&s) <= r.width() {
            return text_in(ui, r, &s, size, color, Align2::LEFT_CENTER);
        }
        keep -= 1;
    }
}

fn message(ui: &mut Ui, t: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space(ui.available_height() * 0.4);
        ui.set_max_width(520.0);
        ui.label(RichText::new(t).size(14.0).color(theme::muted()));
    });
}
