//! Travail de masse : nouveaux noms, rotation et notes dans les fichiers, doublons côte à côte. Rien
//! ne change avant une confirmation, qui dit combien de fichiers sont concernés.

use crate::app::App;
use crate::dialogs::Dialog;
use crate::grid::{fit, paint_photo};
use crate::import::{saved_templates, size_text, template_field, warn};
use crate::sort::label;
use crate::theme;
use crate::widgets::*;
use egui::{Align, Align2, ComboBox, Frame, Key, Layout, Margin, Panel, Rect, RichText, ScrollArea, Sense, Slider, Stroke, TextEdit, Ui, pos2, vec2};
use shelfcraft_core::rename::{DateStyle, Template, Var, localize};
use shelfcraft_core::*;
use shelfcraft_engine::{DupGroup, Naming, Phase, RewriteAsk, RewriteLater, RewritePlan, SortState, TrashGroup, TrashJob, Turn, What};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

// --- Renommage -----------------------------------------------------------------------------------

/// Modèle du renommage par lots ; les modèles enregistrés sont ceux de l'import.
#[derive(Clone, Debug)]
pub struct Names {
    prefs: ImportPrefs,
    pub first: u32,
    naming: Option<(Option<usize>, String)>,
}

impl Names {
    pub fn new(s: &Settings) -> Names {
        Names { prefs: ImportPrefs { rename: localize(&s.rename), ..s.import.clone() }, first: 1, naming: None }
    }
    pub fn ask(&self) -> Naming {
        Naming { template: self.prefs.rename.clone(), date: self.prefs.date, project: self.prefs.project.clone(), first: self.first }
    }
    pub fn keep(&self, s: &mut Settings) {
        s.rename = self.prefs.rename.clone();
        s.import.templates = self.prefs.templates.clone();
    }
    #[cfg(test)]
    pub fn set(&mut self, template: &str) {
        self.prefs.rename = template.into();
    }

    pub fn side(&mut self, ui: &mut Ui) {
        section(ui, tr("Nouveaux noms"));
        saved_templates(ui, &mut self.naming, &mut self.prefs);
        template_field(ui, tr("Modèle de nom"), &mut self.prefs.rename, &[Var::Date, Var::Time, Var::Counter, Var::Name, Var::Project, Var::Camera, Var::Lens]);
        let used = |x: Var| Template::parse(&self.prefs.rename).is_ok_and(|t| t.uses(x));
        let (counter, project, date) = (used(Var::Counter), used(Var::Project), used(Var::Date));
        if counter {
            ui.horizontal(|ui| {
                faint(ui, tr("Compteur à partir de"));
                label(ui.add(egui::DragValue::new(&mut self.first).range(0..=9_999_999)), egui::Role::SpinButton, tr("Compteur à partir de"));
            });
        }
        if project {
            ui.horizontal(|ui| {
                faint(ui, tr("Projet"));
                label(ui.add(TextEdit::singleline(&mut self.prefs.project).desired_width(f32::INFINITY)), egui::Role::TextInput, tr("Projet"));
            });
        }
        if date {
            ui.horizontal(|ui| {
                faint(ui, tr("Date"));
                let day = date::days(2026, 12, 31) * 86_400;
                let r = ComboBox::from_id_salt("rename-date").selected_text(self.prefs.date.text(day)).show_ui(ui, |ui| {
                    for s in DateStyle::ALL {
                        ui.selectable_value(&mut self.prefs.date, s, s.text(day));
                    }
                });
                label(r.response, egui::Role::ComboBox, tr("Date"));
            });
        }
    }
}

// --- Écrire dans les photos ----------------------------------------------------------------------

/// Rotation ou notes à écrire : le choix, puis ce que cela toucherait.
pub struct RewriteView {
    photos: Vec<PhotoId>,
    what: What,
    asked: Option<What>,
    later: RewriteLater,
    plan: Option<Arc<RewritePlan>>,
}

const EMBED: [(Kind, &str); 3] = [(Kind::Jpeg, "JPEG"), (Kind::Heic, "HEIC"), (Kind::Dng, "DNG")];

impl App {
    pub fn open_rewrite(&mut self, what: What) {
        let photos = self.targets();
        if photos.is_empty() {
            return self.toast(tr("Choisis d'abord des photos."));
        }
        self.dialogs.push(Dialog::Rewrite(Box::new(RewriteView { photos, what, asked: None, later: RewriteLater::default(), plan: None })));
    }

    /// Types de fichier où les notes peuvent s'écrire. Renvoie `true` si le choix change.
    pub fn embed_kinds(&mut self, ui: &mut Ui) -> bool {
        let mut changed = false;
        ui.horizontal(|ui| {
            for (k, name) in EMBED {
                let mut on = self.settings.embed.contains(&k);
                if ui.checkbox(&mut on, name).changed() {
                    self.settings.embed.retain(|x| *x != k);
                    if on {
                        self.settings.embed.push(k);
                    }
                    changed = true;
                }
            }
        });
        faint(ui, tr("Lightroom ignore les fichiers .xmp de ces formats : il ne lit que ce qui est dans la photo. Désactivé au départ. Une fois un type coché, « Photo › Écrire les notes dans les photos… » y écrit étoiles, couleurs et mots-clés, après confirmation. L'image n'est jamais recompressée."));
        if changed {
            self.keep_settings();
        }
        changed
    }

    /// `true` : fermer.
    pub fn rewrite_body(&mut self, ui: &mut Ui, v: &mut RewriteView, enter: bool) -> bool {
        match &mut v.what {
            What::Rotate(t) => {
                ui.heading(tr("Pivoter dans les fichiers"));
                for x in [Turn::Right, Turn::Left, Turn::Half, Turn::Keep] {
                    ui.radio_value(t, x, x.name());
                }
                faint(ui, tr("« Inscrire » reprend la rotation déjà faite avec ⌘[ et ⌘], pour que les autres apps la voient."));
            }
            What::Embed(kinds) => {
                ui.heading(tr("Écrire les notes dans les photos"));
                self.embed_kinds(ui);
                kinds.clone_from(&self.settings.embed);
            }
        }
        if v.asked.as_ref() != Some(&v.what) {
            v.asked = Some(v.what.clone());
            (v.plan, v.later) = (None, RewriteLater::default());
            v.later.start(&self.engine, RewriteAsk { photos: v.photos.clone(), what: v.what.clone() });
        }
        if let Some(p) = v.later.take() {
            v.plan = Some(Arc::new(p));
        }
        divider(ui);
        let mut close = false;
        let text = match &v.plan {
            Some(p) => self.rewrite_summary(ui, p),
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    faint(ui, tr("Lecture des photos…"));
                });
                String::new()
            }
        };
        ui.add_space(14.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if let Some(p) = v.plan.clone().filter(|p| p.count() > 0) {
                ui.add_enabled_ui(!self.engine.sorting() && !self.engine.importing(), |ui| {
                    if primary(ui, &text) || enter && ui.is_enabled() {
                        self.launch_rewrite(&p, false);
                        close = true;
                    }
                });
            }
            close |= ui.button(tr("Annuler")).clicked();
        });
        close
    }

    /// Ce qui serait écrit, en clair. Renvoie le libellé du bouton.
    pub fn rewrite_summary(&mut self, ui: &mut Ui, p: &RewritePlan) -> String {
        let (inside, beside) = (p.inside.len(), p.beside.len());
        let turn = matches!(p.what, What::Rotate(_));
        if let What::Rotate(t) = p.what {
            ui.label(t.name());
        }
        if inside > 0 {
            ui.label(RichText::new(if turn { tn!(inside, "{n} fichier sera modifié : seule sa balise d'orientation change.", "{n} fichiers seront modifiés : seule leur balise d'orientation change.") } else { tn!(inside, "{n} fichier sera modifié : étoiles, couleur et mots-clés y seront écrits.", "{n} fichiers seront modifiés : étoiles, couleurs et mots-clés y seront écrits.") }).font(theme::semibold(13.0)));
            faint(ui, tr("L'image est comparée avant et après, sans recompression. Les dates des fichiers sont gardées."));
        }
        if beside > 0 {
            ui.label(tn!(beside, "{n} photo (RAW, HEIC ou PNG) : la rotation va dans son fichier .xmp, la photo n'est pas touchée.", "{n} photos (RAW, HEIC ou PNG) : la rotation va dans leur fichier .xmp, les photos ne sont pas touchées."));
        }
        if p.same > 0 {
            faint(ui, &tn!(p.same, "{n} photo est déjà comme il faut.", "{n} photos sont déjà comme il faut."));
        }
        if !p.left.is_empty() {
            let mut why: Vec<(&str, usize)> = Vec::new();
            for (_, w) in &p.left {
                match why.iter_mut().find(|x| x.0 == w) {
                    Some(x) => x.1 += 1,
                    None => why.push((w, 1)),
                }
            }
            for (w, n) in why.into_iter().take(4) {
                faint(ui, &format!("{} : {w}", tn!(n, "{n} photo laissée de côté", "{n} photos laissées de côté")));
            }
        }
        if p.count() == 0 {
            ui.label(tr("Il n'y a rien à changer."));
        } else {
            faint(ui, tr("Tout est noté dans le journal des opérations, et ⌘Z annule."));
        }
        if inside > 0 { tn!(inside, "Modifier {n} fichier", "Modifier {n} fichiers") } else { tn!(beside, "Pivoter {n} photo", "Pivoter {n} photos") }
    }

    pub fn launch_rewrite(&mut self, p: &RewritePlan, agent: bool) {
        match self.engine.apply_rewrite(p, agent) {
            Ok(_) => self.sort_phase = Some(Phase::Running),
            Err(e) => self.error(&p.name(), e),
        }
    }

    /// Fin d'un renommage, d'une écriture ou d'un passage à la Corbeille.
    pub fn lot_done(&mut self, s: &SortState) {
        self.textures.forget_errors();
        if s.kind == OpKind::Trash {
            // Les groupes ont changé ; l'analyse, elle, est déjà faite.
            let scope = self.twins.as_ref().and_then(|v| v.scopes.get(v.scope)).map(|s| s.1.clone());
            self.search_twins(scope);
        }
        let n = match (s.undo, s.kind) {
            (true, _) => tn!(s.done, "{n} photo est redevenue comme avant", "{n} photos sont redevenues comme avant"),
            (_, OpKind::Rename) => tn!(s.done, "{n} photo renommée", "{n} photos renommées"),
            (_, OpKind::Rotate) => tn!(s.done, "{n} photo tournée", "{n} photos tournées"),
            (_, OpKind::Embed) => tn!(s.done, "Notes écrites dans {n} photo", "Notes écrites dans {n} photos"),
            _ => tn!(s.done, "{n} doublon mis à la Corbeille", "{n} doublons mis à la Corbeille"),
        };
        if s.errors.is_empty() && s.message.is_none() {
            return self.toast(if s.undo { format!("{n}.") } else { tf!("{n}. ⌘Z annule.", n = n) });
        }
        let mut text = format!("{n}.");
        if let Some(m) = &s.message {
            text = format!("{text}\n\n{m}");
        }
        if !s.errors.is_empty() {
            text = format!("{text}\n\n{}", tn!(s.errors.len(), "{n} photo n'a pas changé :", "{n} photos n'ont pas changé :"));
            for (f, e) in s.errors.iter().take(8) {
                text = format!("{text}\n{f} : {e}");
            }
            if s.errors.len() > 8 {
                text.push_str("\n…");
            }
        }
        self.error(if s.undo { tr("Annulation incomplète") } else { tr("Opération incomplète") }, text);
    }
}

// --- Doublons ------------------------------------------------------------------------------------

/// Vue des doublons.
pub struct Twins {
    scopes: Vec<(String, Scope)>,
    scope: usize,
    likeness: u8,
    pub exact: bool,
    rev: u64,
    groups: Arc<Vec<DupGroup>>,
    /// Choix de l'utilisateur, par groupe (sa première photo) : pris en compte, et photos gardées.
    choice: HashMap<PhotoId, Choice>,
    /// Curseur bougé : relancer quand il est lâché.
    moved: bool,
}

#[derive(Clone, Debug)]
struct Choice {
    on: bool,
    keep: HashSet<PhotoId>,
}

/// Ce que la vue montre d'une photo.
struct Card {
    id: PhotoId,
    print: u64,
    o: Orientation,
    name: String,
    path: String,
    lines: Vec<String>,
    rating: u8,
    online: bool,
}

impl Twins {
    fn choice(&self, g: &DupGroup) -> Choice {
        self.choice.get(&g.photos[0]).cloned().unwrap_or_else(|| Choice { on: g.exact, keep: HashSet::from([g.photos[0]]) })
    }
    fn shown(&self) -> Vec<&DupGroup> {
        self.groups.iter().filter(|g| g.exact == self.exact).collect()
    }
}

impl App {
    pub fn open_twins(&mut self) {
        let mut scopes = vec![(tr("Toute la bibliothèque").to_string(), Scope::All)];
        if self.scope != Scope::All {
            scopes.push((tr("Photos affichées").into(), self.scope.clone()));
        }
        let (groups, rev) = self.engine.duplicates();
        let exact = groups.is_empty() || groups.iter().any(|g| g.exact);
        self.twins = Some(Twins { scopes, scope: 0, likeness: self.settings.likeness, exact, rev, groups, choice: HashMap::new(), moved: false });
        if self.engine.duplicates_state().phase != Some(Phase::Running) {
            self.search_twins(None);
        }
    }

    pub fn close_twins(&mut self) {
        self.twins = None;
    }

    /// Lance la recherche ; elle reprend seule si l'app se ferme avant la fin.
    pub fn search_twins(&mut self, scope: Option<Scope>) {
        let lib = self.engine.library();
        let photos: Vec<PhotoId> = lib.view(&scope.unwrap_or_default(), &Filter::default(), Sort::default());
        drop(lib);
        self.settings.duplicates_running = true;
        self.keep_settings();
        self.engine.find_duplicates(photos, self.settings.likeness);
    }

    pub fn watch_twins(&mut self) {
        let s = self.engine.duplicates_state();
        if self.settings.duplicates_running && matches!(s.phase, Some(Phase::Done)) {
            self.settings.duplicates_running = false;
            self.keep_settings();
        }
        let (groups, rev) = self.engine.duplicates();
        if let Some(v) = self.twins.as_mut().filter(|v| v.rev != rev) {
            (v.groups, v.rev) = (groups, rev);
            v.choice.clear();
            if v.shown().is_empty() {
                v.exact = !v.exact;
                if v.shown().is_empty() {
                    v.exact = true;
                }
            }
        }
    }

    /// Ce que l'utilisateur a choisi, dans l'onglet affiché.
    pub fn twins_job(&self) -> TrashJob {
        let Some(v) = &self.twins else { return TrashJob::default() };
        let lib = self.engine.library();
        let online = |id: &PhotoId| lib.get(*id).is_some_and(|p| !lib.is_offline(p) && !p.missing);
        let groups = v.shown().into_iter().filter_map(|g| {
            let c = v.choice(g);
            let keep = g.photos.iter().copied().find(|p| c.keep.contains(p) && online(p)).filter(|_| c.on)?;
            let remove: Vec<PhotoId> = g.photos.iter().copied().filter(|p| !c.keep.contains(p) && online(p)).collect();
            (!remove.is_empty()).then_some(TrashGroup { exact: g.exact, keep, remove })
        });
        TrashJob { groups: groups.collect(), merge: self.settings.merge_marks }
    }

    pub fn twins_screen(&mut self, ui: &mut Ui) {
        let Some(mut v) = self.twins.take() else { return };
        let mut close = self.dialogs.is_empty() && !ui.ctx().text_edit_focused() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
        let state = self.engine.duplicates_state();
        let running = state.phase == Some(Phase::Running);
        let mut search = false;
        Panel::top("twins-bar").exact_size(44.0).frame(Frame::new().fill(theme::background()).inner_margin(Margin::symmetric(12, 0))).show_separator_line(false).show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                self.icon(ui, "sh-twins", 17.0, theme::accent());
                ui.label(RichText::new(tr("Doublons")).font(theme::semibold(14.0)));
                let r = ComboBox::from_id_salt("twins-scope").width(180.0).selected_text(v.scopes.get(v.scope).map(|s| s.0.clone()).unwrap_or_default()).show_ui(ui, |ui| {
                    for (k, s) in v.scopes.iter().enumerate() {
                        search |= ui.selectable_value(&mut v.scope, k, &s.0).changed();
                    }
                });
                label(r.response, egui::Role::ComboBox, tr("Où chercher"));
                ui.add_space(8.0);
                for (exact, name) in [(true, tr("Identiques")), (false, tr("Ressemblantes"))] {
                    let n = v.groups.iter().filter(|g| g.exact == exact).count();
                    if ui.selectable_label(v.exact == exact, RichText::new(format!("{name}  {n}")).size(12.5)).clicked() {
                        v.exact = exact;
                    }
                }
                if !v.exact {
                    ui.add_space(8.0);
                    faint(ui, tr("Ressemblance"));
                    ui.spacing_mut().slider_width = 120.0;
                    let r = label(ui.add(Slider::new(&mut v.likeness, 0..=10).show_value(false)), egui::Role::Slider, tr("Ressemblance")).on_hover_text(tr("À gauche, seulement des copies presque parfaites. À droite, aussi des versions un peu retouchées."));
                    v.moved |= r.changed();
                    if v.moved && !r.dragged() {
                        v.moved = false;
                        self.settings.likeness = v.likeness;
                        search = true;
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if self.icon_button(ui, "x", 14.0, false, tr("Fermer")).clicked() {
                        close = true;
                    }
                    if running {
                        if self.icon_button(ui, "x", 11.0, false, tr("Arrêter la recherche")).clicked() {
                            self.engine.stop_duplicates();
                            self.settings.duplicates_running = false;
                            self.keep_settings();
                        }
                        crate::import::progress_bar(ui, state.done as f32 / state.total.max(1) as f32, tr("Recherche des doublons"));
                        faint(ui, &tf!("{n} sur {total}", n = state.done, total = state.total));
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                    } else if ui.button(tr("Relancer")).clicked() {
                        search = true;
                    }
                });
            });
        });
        self.twins = Some(v);
        let job = self.twins_job();
        let Some(mut v) = self.twins.take() else { return };
        self.twins_bottom(ui, &job, &mut close);
        egui::CentralPanel::default().frame(Frame::new().fill(theme::canvas()).inner_margin(Margin::symmetric(12, 8))).show(ui, |ui| self.twins_groups(ui, &mut v, running, state.blind));
        if search {
            let scope = v.scopes.get(v.scope).map(|s| s.1.clone());
            self.search_twins(scope);
        }
        self.twins = Some(v);
        if close {
            self.close_twins();
        }
    }

    fn twins_bottom(&mut self, ui: &mut Ui, job: &TrashJob, close: &mut bool) {
        let n = job.count();
        let bytes: u64 = {
            let lib = self.engine.library();
            job.groups.iter().flat_map(|g| &g.remove).filter_map(|p| lib.get(*p)).map(|p| p.size).sum()
        };
        Panel::bottom("twins-status").exact_size(46.0).frame(Frame::new().fill(theme::background()).inner_margin(Margin::symmetric(12, 0))).show_separator_line(false).show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                if ui.checkbox(&mut self.settings.merge_marks, tr("Réunir notes, mots-clés et collections sur la photo gardée")).changed() {
                    self.keep_settings();
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let busy = self.engine.sorting() || self.engine.importing();
                    ui.add_enabled_ui(n > 0 && !busy, |ui| {
                        if primary(ui, &tn!(n, "Mettre {n} photo à la Corbeille…", "Mettre {n} photos à la Corbeille…")) {
                            self.dialogs.push(Dialog::Trash(Box::new(job.clone())));
                        }
                        if ui.button(tr("Seulement marquer « rejetée »")).clicked() {
                            let k = self.engine.reject_duplicates(job, false);
                            self.toast(tn!(k, "{n} photo rejetée. ⌘Z annule.", "{n} photos rejetées. ⌘Z annule."));
                        }
                    });
                    if ui.button(tr("Fermer")).clicked() {
                        *close = true;
                    }
                    if n > 0 {
                        faint(ui, &size_text(bytes));
                    }
                });
            });
        });
    }

    fn cards(&self, g: &DupGroup) -> Vec<Card> {
        let lib = self.engine.library();
        g.photos
            .iter()
            .filter_map(|id| lib.get(*id))
            .map(|p| {
                let f = lib.folders.get(&p.folder);
                let disk = f.and_then(|f| lib.volumes.get(&f.volume)).map_or("?", |v| v.0.as_str());
                let (w, h) = p.upright();
                let mut last = Vec::new();
                if let Some(l) = p.marks.label {
                    last.push(l.name().to_string());
                }
                if p.marks.flag != Flag::None {
                    last.push(p.marks.flag.name().into());
                }
                if !p.marks.keywords.is_empty() {
                    last.push(tn!(p.marks.keywords.len(), "{n} mot-clé", "{n} mots-clés"));
                }
                let mut size = format!("{w} × {h}  ·  {}", size_text(p.size));
                if g.pair.contains(&p.id) || p.kind.is_raw() {
                    size = format!("{}  ·  {size}", p.kind.name());
                }
                // La fin du chemin dit de quelle copie il s'agit.
                let full = format!("{disk}/{}", f.map_or("", |f| f.path.as_str()));
                let parts: Vec<&str> = full.split('/').collect();
                let short = if parts.len() > 2 { format!("…/{}", parts[parts.len() - 2..].join("/")) } else { full.clone() };
                let lines = vec![short, size, date::show(filter::when(p), true), last.join("  ·  ")];
                Card { path: full, id: p.id, print: p.print, o: p.orientation(), name: p.name.clone(), lines, rating: p.marks.rating, online: !lib.is_offline(p) }
            })
            .collect()
    }

    fn twins_groups(&mut self, ui: &mut Ui, v: &mut Twins, running: bool, blind: usize) {
        let groups: Vec<DupGroup> = v.shown().into_iter().cloned().collect();
        if groups.is_empty() {
            ui.vertical_centered(|ui| {
                ui.add_space(ui.available_height() * 0.38);
                if running {
                    ui.spinner();
                    ui.label(RichText::new(tr("Recherche des doublons…")).size(14.0).color(theme::muted()));
                    faint(ui, tr("Tu peux fermer cette vue, et même l'app : la recherche reprendra où elle en est."));
                } else {
                    ui.label(RichText::new(if v.exact { tr("Aucune photo en double.") } else { tr("Aucune photo ressemblante.") }).size(14.0).color(theme::muted()));
                    if blind > 0 && !v.exact {
                        faint(ui, &tn!(blind, "{n} photo n'a pas pu être comparée : illisible, ou trop unie.", "{n} photos n'ont pas pu être comparées : illisibles, ou trop unies."));
                    }
                }
            });
            return;
        }
        const H: f32 = 268.0;
        let all = groups.iter().all(|g| v.choice(g).on);
        ui.horizontal(|ui| {
            let mut on = all;
            if ui.checkbox(&mut on, tr("Tous les groupes")).changed() {
                for g in &groups {
                    let c = Choice { on, ..v.choice(g) };
                    v.choice.insert(g.photos[0], c);
                }
            }
            faint(ui, if v.exact { tr("Même contenu, à l'octet près. Clique sur une photo pour la garder ou non.") } else { tr("Même photo, réduite ou recompressée. Vérifie avant de cocher un groupe.") });
        });
        ScrollArea::vertical().id_salt(("twins", v.exact)).auto_shrink([false, false]).show_rows(ui, H, groups.len(), |ui, range| {
            for g in &groups[range] {
                let cards = self.cards(g);
                let mut c = v.choice(g);
                let before = (c.on, c.keep.clone());
                ui.push_id(g.photos[0], |ui| {
                    ui.allocate_ui(vec2(ui.available_width(), H), |ui| {
                        Frame::new().fill(theme::panel()).corner_radius(6.0).inner_margin(Margin::symmetric(10, 7)).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let name = cards.first().map(|c| c.name.clone()).unwrap_or_default();
                                label(ui.checkbox(&mut c.on, ""), egui::Role::CheckBox, &tf!("Traiter le groupe de {nom}", nom = name));
                                ui.label(RichText::new(tn!(cards.len(), "{n} photo", "{n} photos")).font(theme::semibold(13.0)));
                                faint(ui, &tf!("{taille} en trop", taille = size_text(g.extra)));
                                if !g.pair.is_empty() {
                                    faint(ui, tr("· la paire RAW + JPEG de la première est gardée"));
                                }
                            });
                            ScrollArea::horizontal().id_salt("cards").auto_shrink([false, true]).show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    for k in &cards {
                                        self.twin_card(ui, k, &mut c);
                                    }
                                });
                            });
                        });
                    });
                });
                if before != (c.on, c.keep.clone()) {
                    v.choice.insert(g.photos[0], c);
                }
            }
        });
    }

    fn twin_card(&mut self, ui: &mut Ui, k: &Card, c: &mut Choice) {
        let keep = c.keep.contains(&k.id);
        let (r, resp) = ui.allocate_exact_size(vec2(206.0, 212.0), Sense::click());
        let state = if !k.online {
            tr("Disque débranché : reste")
        } else if keep || !c.on {
            tr("Gardée")
        } else {
            tr("À la Corbeille")
        };
        let gone = k.online && !keep && c.on;
        let edge = if keep { theme::accent() } else if resp.hovered() { theme::outline() } else { theme::divider() };
        let p = ui.painter().with_clip_rect(ui.clip_rect());
        p.rect(r, 5.0, theme::background(), Stroke::new(if keep { 1.5 } else { 1.0 }, edge), egui::StrokeKind::Inside);
        let photo = Rect::from_min_size(r.min + vec2(6.0, 6.0), vec2(r.width() - 12.0, 112.0));
        let (tex, fresh) = self.textures.thumb(k.id, k.print);
        match tex {
            Some(t) => {
                let (w, h) = if k.o.swaps() { (t.h, t.w) } else { (t.w, t.h) };
                let f = fit(photo, w as f32, h as f32);
                paint_photo(&p, t.id(), f, k.o);
                if gone {
                    p.rect_filled(f, 0.0, theme::background().gamma_multiply(0.55));
                }
            }
            None => drop(p.rect_filled(fit(photo, 3.0, 2.0), 2.0, theme::panel())),
        }
        if !fresh && !self.want_thumbs.contains(&k.id) {
            self.want_thumbs.push(k.id);
        }
        self.visible.insert(k.id);
        let row = |n: usize| Rect::from_min_size(pos2(r.min.x + 8.0, photo.max.y + 4.0 + n as f32 * 14.5), vec2(r.width() - 16.0, 14.0));
        paint_text(&p, row(0), &k.name, 12.0, theme::text(), Align2::LEFT_CENTER);
        for (n, l) in k.lines.iter().enumerate() {
            paint_text(&p, row(n + 1), l, 11.0, theme::faint(), Align2::LEFT_CENTER);
        }
        if k.rating > 0 {
            paint_text(&p, row(4), &"★".repeat(k.rating as usize), 11.0, theme::accent(), Align2::RIGHT_CENTER);
        }
        let tag = Rect::from_min_size(pos2(r.min.x + 8.0, r.max.y - 17.0), vec2(r.width() - 16.0, 14.0));
        paint_text(&p, tag, state, 11.5, if gone { theme::warn() } else if keep { theme::accent() } else { theme::muted() }, Align2::LEFT_CENTER);
        let resp = label(resp, egui::Role::Button, &format!("{} : {state}", k.name)).on_hover_text(format!("{}/{}", k.path, k.name));
        if resp.clicked() && k.online {
            if !keep {
                c.keep.insert(k.id);
            } else if c.keep.len() > 1 {
                c.keep.remove(&k.id);
            } else {
                // Il en reste toujours une.
                self.toast(tr("Il faut garder au moins une photo de chaque groupe."));
            }
        }
    }

    /// Ce qui irait à la Corbeille, en clair. Renvoie le libellé du bouton.
    pub fn trash_summary(&mut self, ui: &mut Ui, job: &TrashJob) -> String {
        let n = job.count();
        ui.heading(tr("Mettre ces doublons à la Corbeille ?"));
        ui.label(tn!(n, "{n} photo ira à la Corbeille de macOS, avec son fichier .xmp.", "{n} photos iront à la Corbeille de macOS, avec leurs fichiers .xmp."));
        ui.label(tn!(job.groups.len(), "{n} photo est gardée : elle est relue juste avant, et sans elle rien n'est jeté.", "{n} photos sont gardées : elles sont relues juste avant, et sans elles rien n'est jeté."));
        if job.groups.iter().any(|g| !g.exact) {
            warn(ui, tr("Certaines ne sont que ressemblantes, pas identiques."));
        }
        if job.merge {
            faint(ui, tr("Leurs notes, mots-clés et collections rejoignent la photo gardée."));
        }
        ui.add_space(4.0);
        let lines: Vec<(String, String)> = {
            let lib = self.engine.library();
            let name = |id: PhotoId| lib.get(id).map(|p| format!("{}/{}", lib.folders.get(&p.folder).map_or("", |f| f.path.rsplit('/').next().unwrap_or_default()), p.name)).unwrap_or_default();
            job.groups.iter().flat_map(|g| g.remove.iter().map(|r| (name(*r), name(g.keep))).collect::<Vec<_>>()).collect()
        };
        Frame::new().fill(theme::background()).corner_radius(5.0).inner_margin(Margin::symmetric(8, 6)).show(ui, |ui| {
            ScrollArea::vertical().id_salt("trash-list").max_height(150.0).auto_shrink([false, true]).show_rows(ui, 17.0, lines.len(), |ui, range| {
                for (gone, keep) in &lines[range] {
                    let r = ui.allocate_exact_size(vec2(ui.available_width(), 17.0), Sense::hover()).0;
                    let half = r.center().x;
                    text_in(ui, Rect::from_min_max(r.min, pos2(half - 6.0, r.max.y)), gone, 11.5, theme::text(), Align2::LEFT_CENTER);
                    text_in(ui, Rect::from_min_max(pos2(half, r.min.y), r.max), &tf!("gardée : {nom}", nom = keep), 11.5, theme::faint(), Align2::LEFT_CENTER);
                }
            });
        });
        faint(ui, tr("Tout est noté dans le journal des opérations, et ⌘Z annule tant que la Corbeille n'est pas vidée."));
        tn!(n, "Mettre {n} photo à la Corbeille", "Mettre {n} photos à la Corbeille")
    }

    pub fn launch_trash(&mut self, job: TrashJob, agent: bool) {
        match self.engine.trash_duplicates(job, agent) {
            Ok(_) => self.sort_phase = Some(Phase::Running),
            Err(e) => self.error(tr("Doublons à la Corbeille"), e),
        }
    }
}
