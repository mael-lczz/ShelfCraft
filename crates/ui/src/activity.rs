//! Agents IA au travail : leurs demandes, l'accord de l'utilisateur, et ce qu'ils ont fait.

use crate::app::{App, Mode};
use crate::commands::Cmd;
use crate::dialogs::Dialog;
use crate::docks::Pane;
use crate::theme;
use crate::widgets::*;
use egui::{Align, Align2, Layout, Rect, RichText, Sense, Ui, pos2, vec2};
use shelfcraft_core::*;
use shelfcraft_engine::{CanUndo, Phase, Prefs, Request, Show, View, on_behalf};
use std::collections::{BTreeSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Actions montrées d'abord.
const FIRST: usize = 100;
/// Temps pendant lequel la barre d'état signale une action.
const NEWS: Duration = Duration::from_secs(8);

#[derive(Default)]
pub struct Activity {
    acts: Arc<Vec<AgentAct>>,
    rev: u64,
    /// Montrer aussi les plus anciennes.
    all: bool,
    /// Dernière action signalée dans la barre d'état.
    news: Option<(String, Instant)>,
    last: i64,
    /// Opérations à annuler l'une après l'autre, et celle en cours.
    queue: VecDeque<i64>,
    undoing: Option<i64>,
}

/// Tout ce qu'une connexion d'agent a fait, à annuler d'un bloc.
pub struct UndoAll {
    pub agent: String,
    /// De la plus récente à la plus ancienne.
    steps: Vec<i64>,
    ops: Vec<i64>,
    photos: usize,
}

impl App {
    // --- Demandes ----------------------------------------------------------------------------------

    pub fn watch_agents(&mut self, ctx: &egui::Context) {
        for (r, act) in self.engine.asked() {
            if r.harmless() {
                self.obey(ctx, r, act);
            } else if self.trusted(act) {
                self.grant(&r, act);
            } else {
                match r {
                    Request::UndoOperation(id) => self.ask_undo_sort(id, true, act),
                    r => self.dialogs.push(Dialog::AgentAsk(r, act)),
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational));
            }
        }
        if self.engine.view_wanted() {
            self.engine.tell_view(View { mode: self.mode_code(), place: self.place_name(), shown: self.photos.len(), active: self.active, selected: self.chosen() });
        }
        let rev = self.engine.acts_rev();
        let a = &mut self.activity;
        if a.rev != rev || a.rev == 0 && a.acts.is_empty() {
            let first = a.rev == 0;
            a.rev = rev;
            a.acts = Arc::new(self.engine.acts());
            if let Some(x) = a.acts.last() {
                if x.id > a.last && !first && x.state != ActState::Waiting {
                    a.news = Some((tf!("{agent} : {action}", agent = x.agent, action = x.label), Instant::now()));
                }
                a.last = a.last.max(if x.state == ActState::Waiting { x.id - 1 } else { x.id });
            }
        }
        self.undo_next();
    }

    fn trusted(&self, act: i64) -> bool {
        self.engine.act(act).is_some_and(|a| self.engine.trusts(&a.session))
    }

    /// Ce qui ne risque rien : montrer des photos, changer une préférence.
    fn obey(&mut self, ctx: &egui::Context, r: Request, act: i64) {
        match r {
            Request::Show(s) => self.show_list(s),
            Request::Prefs(p) => self.prefer(ctx, *p),
            _ => {}
        }
        self.engine.settle(act, ActState::Done);
    }

    fn show_list(&mut self, s: Show) {
        self.clear_filters();
        self.active = s.photos.first().copied();
        self.anchor = self.active;
        self.selected = s.photos.iter().copied().collect::<BTreeSet<_>>();
        self.mode = Mode::Grid;
        self.scope = Scope::List(s.title, Arc::new(s.photos.into_iter().collect()));
        self.next = match s.mode.as_str() {
            "loupe" => Some(Cmd::Loupe),
            "compare" => Some(Cmd::Compare),
            "survey" => Some(Cmd::Survey),
            _ => None,
        };
    }

    fn prefer(&mut self, ctx: &egui::Context, p: Prefs) {
        let s = &mut self.settings;
        let set = |to: &mut bool, v: Option<bool>| *to = v.unwrap_or(*to);
        set(&mut s.sort.descending, p.descending);
        set(&mut s.pairs, p.group_raw_jpeg);
        set(&mut s.auto_advance, p.auto_advance);
        set(&mut s.filmstrip, p.filmstrip);
        set(&mut s.filter_bar, p.filter_bar);
        s.sort.key = p.sort.unwrap_or(s.sort.key);
        if let Some(t) = p.thumbnail_size {
            s.thumb = t.clamp(90.0, 480.0);
        }
        if let Some(t) = p.theme {
            s.theme = t;
            theme::choose(ctx, t);
        }
        match p.language.as_deref().and_then(Lang::from_code) {
            Some(l) => self.set_ui_lang(Some(l)),
            None => self.keep_settings(),
        }
        self.stale = true;
        self.reveal = [true; 2];
    }

    fn mode_code(&self) -> &'static str {
        match self.mode {
            Mode::Grid => "grid",
            Mode::Loupe => "loupe",
            Mode::Compare => "compare",
            Mode::Survey => "survey",
            Mode::Frames => "frames",
        }
    }

    fn place_name(&self) -> String {
        let lib = self.engine.library();
        match &self.scope {
            Scope::All => tr("Toutes les photos").into(),
            Scope::Volume(v) => lib.volumes.get(v).map(|v| v.0.clone()).unwrap_or_default(),
            Scope::Folder(f) => lib.folders.get(f).map(|f| f.path.clone()).unwrap_or_default(),
            Scope::Missing => tr("Photos manquantes").into(),
            Scope::Recent => tr("Imports récents").into(),
            Scope::Import(_) => tr("Import").into(),
            Scope::Collection(c) => lib.collection(*c).map(|c| c.name).unwrap_or_default(),
            Scope::List(t, _) => t.clone(),
        }
    }

    /// L'utilisateur accepte, ou a dit qu'il faisait confiance.
    pub fn grant(&mut self, r: &Request, act: i64) {
        match r {
            Request::Sort(s) => on_behalf(act, || self.launch_sort(s.clone(), true)),
            Request::Frames(j) => on_behalf(act, || self.launch_frames((**j).clone(), true)),
            Request::Rewrite(p) => on_behalf(act, || self.launch_rewrite(p, true)),
            Request::Trash(j) => on_behalf(act, || self.launch_trash((**j).clone(), true)),
            Request::UndoOperation(id) => on_behalf(act, || match self.engine.undo_operation(*id, true) {
                Ok(_) => self.sort_phase = Some(Phase::Running),
                Err(e) => self.error(tr("Annuler le rangement"), e),
            }),
            r => {
                if let Err(e) = self.engine.accept(r, act) {
                    self.error(tr("Agents IA"), e);
                }
                self.stale = true;
            }
        }
        self.refuse_leftover(r);
    }

    /// Sans effet si l'opération a démarré ; sinon l'agent doit savoir que rien n'est fait.
    fn refuse_leftover(&mut self, r: &Request) {
        match r {
            Request::Frames(_) => self.engine.refuse_frames(),
            Request::Sort(_) | Request::Rewrite(_) | Request::Trash(_) | Request::UndoOperation(_) => self.engine.refuse_sort(),
            _ => {}
        }
    }

    pub fn refuse(&mut self, r: &Request, act: i64) {
        self.refuse_leftover(r);
        if self.engine.act(act).is_some_and(|a| a.state == ActState::Waiting) {
            self.engine.settle(act, ActState::Refused);
        }
    }

    /// Titre d'une demande : qui demande.
    pub fn ask_heading(&self, ui: &mut Ui, act: i64) {
        match self.engine.act(act) {
            Some(a) => ui.heading(tf!("{agent} demande ton accord", agent = a.agent)),
            None => ui.heading(tr("Un agent IA demande ton accord")),
        };
    }

    /// Case « ne plus demander ». Elle ne vaut que si la demande est acceptée.
    pub fn trust_box(&mut self, ui: &mut Ui, act: i64) {
        let Some(a) = self.engine.act(act) else { return };
        ui.add_space(8.0);
        ui.checkbox(&mut self.trust, tf!("Faire confiance à {agent} pour cette session", agent = a.agent));
        if self.trust {
            faint(ui, tr("Il pourra déplacer, renommer, modifier ou mettre à la Corbeille sans redemander, jusqu'à ce que tu quittes ShelfCraft. Tout reste au journal et s'annule."));
        }
    }

    /// À appeler quand une demande reçoit sa réponse.
    pub fn answered(&mut self, act: i64, yes: bool) {
        if std::mem::take(&mut self.trust) && yes
            && let Some(a) = self.engine.act(act)
        {
            self.engine.trust(&a.session, true);
        }
    }

    /// Ce que propose une demande simple : question, détails et bouton.
    pub fn simple_ask(&self, r: &Request) -> (String, Vec<String>, String) {
        let lib = self.engine.library();
        let folder = |id: &FolderId| lib.folders.get(id).map_or("?".into(), |f| lib.resolve(&f.volume, &f.path).map_or(f.path.clone(), |p| p.display().to_string()));
        match r {
            Request::DropCollection(id) => {
                let n = lib.collection(*id).map(|c| c.name).unwrap_or_default();
                (tf!("Supprimer la collection « {nom} » ?", nom = n), vec![tr("Les photos restent dans la bibliothèque, et ⌘Z annule.").into()], tr("Supprimer").into())
            }
            Request::AddFolder(p) => (tr("Suivre ce dossier et ses sous-dossiers ?").into(), vec![p.display().to_string(), tr("Les photos restent où elles sont. Rien n'est copié ni modifié.").into()], tr("Ajouter").into()),
            Request::RemoveFolder(id) => {
                let s = lib.sources.iter().find(|s| s.id == *id);
                let n = s.map_or(0, |s| lib.visible().filter(|p| lib.folders.get(&p.folder).is_some_and(|f| f.volume == s.volume && path_under(&f.path, &s.path))).count());
                (tf!("Retirer « {dossier} » ?", dossier = s.map_or("?", |s| s.path.rsplit('/').next().unwrap_or_default())), vec![tn!(n, "{n} photo quittera la bibliothèque.", "{n} photos quitteront la bibliothèque."), tr("Le dossier et ses photos restent sur ton disque. Les notes sont gardées si tu l'ajoutes à nouveau, et ⌘Z annule.").into()], tr("Retirer").into())
            }
            Request::Locate(f, p) => (tr("Ce dossier a-t-il été déplacé ici ?").into(), vec![tf!("Avant : {dossier}", dossier = folder(f)), tf!("Maintenant : {dossier}", dossier = p.display()), tr("Les photos reconnues gardent leurs notes et leurs collections. Aucun fichier ne bouge.").into()], tr("Localiser").into()),
            Request::Forget(l) => (tn!(l.len(), "Oublier {n} photo manquante ?", "Oublier {n} photos manquantes ?"), vec![tr("Leur fichier n'est plus à l'endroit connu. Leurs notes quittent le catalogue ; ⌘Z annule.").into()], tr("Oublier").into()),
            Request::DropRules(n) => (tf!("Mettre le jeu de règles « {nom} » à la Corbeille ?", nom = n), vec![tr("Aucune photo ne bouge.").into()], tr("Mettre à la Corbeille").into()),
            Request::DropFrame(n) => (tf!("Mettre le cadre « {nom} » à la Corbeille ?", nom = n), vec![tr("Les images déjà créées restent.").into()], tr("Mettre à la Corbeille").into()),
            Request::Eject(id) => {
                let n = self.engine.plugged().into_iter().find(|m| m.volume.uuid == *id).map(|m| m.volume.name).unwrap_or_default();
                (tf!("Éjecter « {nom} » ?", nom = n), vec![tr("Ses photos restent visibles dans la bibliothèque.").into()], tr("Éjecter").into())
            }
            _ => Default::default(),
        }
    }

    // --- Annuler -----------------------------------------------------------------------------------

    fn undo_one(&mut self, a: &AgentAct) {
        match self.engine.can_undo(a) {
            CanUndo::Files(op) => self.ask_undo_sort(op, false, 0),
            CanUndo::Now => match self.engine.undo_act(a.id) {
                Ok(()) => {
                    self.stale = true;
                    self.toast(tf!("Annulé : {action}", action = a.label));
                }
                Err(e) => self.toast(e),
            },
            _ => {}
        }
    }

    fn undo_all_of(&self, session: &str) -> Option<UndoAll> {
        let mut u = UndoAll { agent: String::new(), steps: Vec::new(), ops: Vec::new(), photos: 0 };
        for a in self.activity.acts.iter().rev().filter(|a| a.session == session) {
            u.agent = a.agent.clone();
            match self.engine.can_undo(a) {
                CanUndo::Now => u.steps.push(a.id),
                CanUndo::Files(op) => {
                    u.ops.push(op);
                    u.photos += self.engine.library().operations.get(&op).map_or(0, |o| o.done);
                }
                _ => {}
            }
        }
        (!u.steps.is_empty() || !u.ops.is_empty()).then_some(u)
    }

    /// `true` : fermer.
    pub fn undo_all_body(&mut self, ui: &mut Ui, u: &UndoAll, enter: bool) -> bool {
        ui.heading(tf!("Annuler tout ce que {agent} a fait ?", agent = u.agent));
        let n = u.steps.len() + u.ops.len();
        ui.label(tn!(n, "{n} action de cette session sera annulée.", "{n} actions de cette session seront annulées."));
        if !u.ops.is_empty() {
            ui.label(RichText::new(tn!(u.photos, "{n} photo est concernée par des opérations sur les fichiers : elle reprendra sa place, son nom et son contenu d'avant.", "{n} photos sont concernées par des opérations sur les fichiers : elles reprendront leur place, leur nom et leur contenu d'avant.")).font(theme::semibold(13.0)));
        }
        faint(ui, tr("Ce que tu as changé depuis est gardé. Les photos importées et les images encadrées restent."));
        let mut close = false;
        ui.add_space(14.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if primary(ui, tr("Tout annuler")) || enter {
                let failed: Vec<String> = u.steps.iter().filter_map(|id| self.engine.undo_act(*id).err()).collect();
                self.activity.queue = u.ops.iter().copied().collect();
                self.stale = true;
                match failed.first() {
                    None => self.toast(tn!(n, "{n} action annulée.", "{n} actions annulées.")),
                    Some(e) => self.error(tr("Tout n'a pas pu être annulé"), format!("{}\n\n{e}", tn!(failed.len(), "{n} action est restée en place.", "{n} actions sont restées en place."))),
                }
                close = true;
            }
            close |= ui.button(tr("Ne rien changer")).clicked();
        });
        close
    }

    /// Les opérations se défont une par une, de la plus récente à la plus ancienne.
    fn undo_next(&mut self) {
        if self.engine.sorting() || self.engine.importing() {
            return;
        }
        if let Some(op) = self.activity.undoing.take()
            && self.engine.library().operations.get(&op).is_some_and(|o| o.state != OpState::Undone)
        {
            // La suivante dépend peut-être de celle-ci : on s'arrête, l'écran a déjà dit pourquoi.
            return self.activity.queue.clear();
        }
        if let Some(op) = self.activity.queue.pop_front() {
            match self.engine.undo_operation(op, false) {
                Ok(_) => {
                    self.activity.undoing = Some(op);
                    self.sort_phase = Some(Phase::Running);
                }
                Err(e) => {
                    self.activity.queue.clear();
                    self.error(tr("Tout n'a pas pu être annulé"), e);
                }
            }
        }
    }

    // --- Panneau -----------------------------------------------------------------------------------

    /// Dernière action d'un agent, un instant dans la barre d'état.
    pub fn agent_news(&mut self, ui: &mut Ui) {
        let Some((t, at)) = self.activity.news.clone() else { return };
        let Some(left) = NEWS.checked_sub(at.elapsed()) else {
            self.activity.news = None;
            return;
        };
        ui.ctx().request_repaint_after(left);
        let short: String = if t.chars().count() > 70 { t.chars().take(69).chain(['…']).collect() } else { t };
        if ui.add(egui::Label::new(RichText::new(short).color(theme::accent()).size(12.0)).sense(Sense::click())).on_hover_text(tr("Voir l'activité des agents")).clicked() {
            self.show_pane(Pane::Activity);
        }
        self.icon(ui, "sh-agent", 13.0, theme::accent());
    }

    pub fn activity_panel(&mut self, ui: &mut Ui) {
        let acts = self.activity.acts.clone();
        if acts.is_empty() {
            faint(ui, tr("Aucun agent IA n'a encore agi ici. Leurs actions apparaîtront dans ce panneau, et pourront s'annuler."));
            if ui.link(RichText::new(tr("Connecter un agent…")).size(12.0)).clicked() {
                self.open_settings(crate::settings::Page::Agents);
            }
            return;
        }
        let max = if self.activity.all { usize::MAX } else { FIRST };
        let mut session: Option<&str> = None;
        let today = self.day(date::now());
        for a in acts.iter().rev().take(max) {
            if session != Some(&a.session) {
                session = Some(&a.session);
                self.session_header(ui, a, &today);
            }
            self.act_row(ui, a, &today);
        }
        if acts.len() > max {
            ui.add_space(6.0);
            if ui.link(RichText::new(tn!(acts.len() - max, "Montrer {n} action plus ancienne", "Montrer {n} actions plus anciennes")).size(12.0)).clicked() {
                self.activity.all = true;
            }
        }
    }

    /// Jour et heure locale.
    fn day(&self, at: i64) -> String {
        date::show(at + self.engine.platform().local_offset(at), false)
    }

    fn session_header(&mut self, ui: &mut Ui, a: &AgentAct, today: &str) {
        ui.add_space(4.0);
        let day = self.day(a.at);
        ui.horizontal(|ui| {
            self.icon(ui, "sh-agent", 14.0, theme::accent());
            ui.label(RichText::new(&a.agent).font(theme::semibold(13.0)).color(theme::text()));
            if day != today {
                faint(ui, &day);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if let Some(u) = self.undo_all_of(&a.session)
                    && ui.add(egui::Button::new(RichText::new(tr("Tout annuler")).size(11.5)).small()).on_hover_text(tr("Annuler tout ce que cet agent a fait dans cette session")).clicked()
                {
                    self.dialogs.push(Dialog::UndoAll(u));
                }
            });
        });
        if self.engine.trusts(&a.session) {
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr("Ne demande plus d'accord.")).color(theme::warn()).size(12.0));
                if ui.link(RichText::new(tr("Redemander")).size(12.0)).clicked() {
                    self.engine.trust(&a.session, false);
                }
            });
        }
    }

    fn act_row(&mut self, ui: &mut Ui, a: &AgentAct, today: &str) {
        let running = self.engine.act_progress(a.id);
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), if running.is_some() { 48.0 } else { 38.0 }), Sense::click());
        if resp.hovered() {
            ui.painter().rect_filled(r, 4.0, theme::hover());
        }
        let undo = self.engine.can_undo(a);
        let button = running.is_some() || matches!(undo, CanUndo::Now | CanUndo::Files(_));
        let text = Rect::from_min_max(r.min + vec2(6.0, 2.0), pos2(r.max.x - if button { 28.0 } else { 6.0 }, r.max.y));
        let gone = undo == CanUndo::Already || matches!(a.state, ActState::Refused | ActState::Failed);
        text_in(ui, Rect::from_min_size(text.min, vec2(text.width(), 18.0)), &a.label, 12.5, if gone { theme::faint() } else { theme::text() }, Align2::LEFT_CENTER);
        let local = date::show(a.at + self.engine.platform().local_offset(a.at), true);
        let mut more = local.get(local.len().saturating_sub(8)..local.len().saturating_sub(3)).unwrap_or_default().to_string();
        if !local.starts_with(today) {
            more = local.get(..local.len().saturating_sub(3)).unwrap_or_default().to_string();
        }
        if a.count > 0 {
            more = format!("{more}  ·  {}", tn!(a.count, "{n} photo", "{n} photos"));
        }
        let (state, color) = match (&undo, a.state) {
            (_, ActState::Waiting) => (tr("attend ton accord"), theme::warn()),
            (_, ActState::Running) => (tr("en cours"), theme::accent()),
            (_, ActState::Refused) => (tr("refusé"), theme::faint()),
            (_, ActState::Failed) => (tr("sans effet"), theme::warn()),
            (CanUndo::Already, _) => (tr("annulé"), theme::faint()),
            (_, ActState::Stopped) => (tr("arrêté avant la fin"), theme::warn()),
            _ => ("", theme::faint()),
        };
        if !state.is_empty() {
            more = format!("{more}  ·  {state}");
        }
        text_in(ui, Rect::from_min_size(text.min + vec2(0.0, 17.0), vec2(text.width(), 16.0)), &more, 11.0, color, Align2::LEFT_CENTER);
        if let Some((done, total)) = running {
            let b = Rect::from_min_size(text.min + vec2(0.0, 37.0), vec2(text.width(), 4.0));
            ui.painter().rect_filled(b, 2.0, theme::control());
            ui.painter().rect_filled(Rect::from_min_size(b.min, vec2(b.width() * (done as f32 / total.max(1) as f32).clamp(0.0, 1.0), 4.0)), 2.0, theme::accent());
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        let name = format!("{}, {more}", a.label);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
        if button {
            let at = Rect::from_center_size(pos2(r.max.x - 14.0, r.min.y + 18.0), vec2(22.0, 22.0));
            let (icon, tip) = if running.is_some() { ("x", tf!("Arrêter : {action}", action = a.label)) } else { ("undo-2", tf!("Annuler : {action}", action = a.label)) };
            // Un enfant à part : la ligne suivante ne doit pas se caler sur le bouton.
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(at));
            if self.icon_button(&mut child, icon, 12.0, false, &tip).clicked() {
                if running.is_some() {
                    self.engine.stop_act(a.id);
                } else {
                    self.undo_one(a);
                }
            }
        }
        let why = a.error.clone().or(if let CanUndo::No(w) = undo { Some(w.to_string()) } else { None });
        let resp = if a.photos.is_empty() { resp } else { resp.on_hover_text(tr("Cliquer pour voir ces photos")) };
        let resp = match why {
            Some(w) => resp.on_hover_text(w),
            None => resp,
        };
        if resp.clicked() && !a.photos.is_empty() {
            self.show_list(Show { photos: a.photos.clone(), title: a.label.clone(), mode: String::new() });
        }
    }
}
