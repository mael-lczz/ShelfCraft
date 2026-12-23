//! Suivi des agents IA : qui agit, avec quel droit, ce qui a été fait, et comment l'annuler.
//!
//! Un appel d'outil ouvre une action (`Engine::acting`) et la retient sur son fil. Tout ce que le
//! moteur fait sur ce fil, ou sur un fil lancé pour elle (`on_behalf`), s'y rattache.

use crate::history::Action;
use crate::{Engine, Inner, Phase, Request, lock};
use shelfcraft_catalog::{ACTS, Write};
use shelfcraft_core::*;
use std::cell::Cell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Condvar, Mutex};
use std::time::Duration;

/// Au-delà, seul le nombre de photos est gardé.
const PHOTOS: usize = 5000;
/// Des photos vues à la suite ne font qu'une ligne.
const TOGETHER: i64 = 600;

thread_local! {
    static NOW: Cell<i64> = const { Cell::new(0) };
}

/// Action d'agent en cours sur ce fil ; 0 : c'est l'utilisateur.
pub(crate) fn now() -> i64 {
    NOW.get()
}

/// Exécute `f` au nom de cette action.
pub fn on_behalf<T>(act: i64, f: impl FnOnce() -> T) -> T {
    /// Rétablit même après une panique.
    struct Back(i64);
    impl Drop for Back {
        fn drop(&mut self) {
            NOW.set(self.0);
        }
    }
    let _back = Back(NOW.replace(act));
    f()
}

/// Un agent connecté.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Who {
    pub name: String,
    /// Change à chaque connexion.
    pub session: String,
}

/// Une demande et l'action dont elle vient.
pub type Asked = (Request, i64);

/// Ce que l'app montre en ce moment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    pub mode: &'static str,
    pub place: String,
    pub shown: usize,
    pub active: Option<PhotoId>,
    /// Dans l'ordre affiché.
    pub selected: Vec<PhotoId>,
}

/// Des photos à mettre sous les yeux de l'utilisateur.
#[derive(Clone, Debug, PartialEq)]
pub struct Show {
    pub photos: Vec<PhotoId>,
    pub title: String,
    /// Grille, loupe, comparaison ou ensemble.
    pub mode: String,
}

/// Préférences qu'un agent peut changer. Ses propres droits n'en font pas partie.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Prefs {
    pub language: Option<String>,
    pub theme: Option<settings::Theme>,
    pub sort: Option<SortKey>,
    pub descending: Option<bool>,
    pub thumbnail_size: Option<f32>,
    pub group_raw_jpeg: Option<bool>,
    pub auto_advance: Option<bool>,
    pub filmstrip: Option<bool>,
    pub filter_bar: Option<bool>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum CanUndo {
    /// Tout de suite, sans toucher aux fichiers.
    Now,
    /// Des fichiers vont bouger ou changer : à confirmer.
    Files(i64),
    Already,
    No(&'static str),
}

#[derive(Default)]
pub struct Desk {
    acts: Mutex<Vec<AgentAct>>,
    rev: std::sync::atomic::AtomicU64,
    /// Connexions pour lesquelles l'utilisateur ne veut plus de question.
    trust: Mutex<HashSet<String>>,
    view: Mutex<(bool, Option<View>)>,
    told: Condvar,
}

impl Desk {
    pub fn load(mut acts: Vec<AgentAct>) -> Desk {
        for a in &mut acts {
            // L'app a été fermée avant la fin.
            a.state = match a.state {
                ActState::Waiting => ActState::Refused,
                ActState::Running => ActState::Stopped,
                s => s,
            };
        }
        Desk { acts: Mutex::new(acts), ..Default::default() }
    }
}

impl Request {
    fn photos(&self) -> Vec<PhotoId> {
        match self {
            Request::Sort(s) => s.lines.iter().filter(|l| l.status.goes()).flat_map(|l| l.photos.iter().chain(l.chosen.iter().filter(|c| !l.photos.contains(c))).copied()).collect(),
            Request::Frames(j) => j.photos.clone(),
            Request::Rewrite(p) => p.inside.iter().chain(&p.beside).copied().collect(),
            Request::Trash(j) => j.groups.iter().flat_map(|g| g.remove.iter().copied()).collect(),
            Request::Forget(l) => l.clone(),
            Request::Show(s) => s.photos.clone(),
            _ => Vec::new(),
        }
    }
    /// L'app s'en charge tout de suite : rien n'est perdu, il n'y a rien à demander.
    pub fn harmless(&self) -> bool {
        matches!(self, Request::Show(_) | Request::Prefs(_))
    }
}

impl Inner {
    /// Change une action et l'enregistre.
    pub(crate) fn act(&self, id: i64, f: impl FnOnce(&mut AgentAct)) {
        let mut list = lock(&self.desk.acts);
        let Some(a) = list.iter_mut().rev().find(|a| a.id == id) else { return };
        f(a);
        let a = a.clone();
        drop(list);
        self.desk.rev.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.save(vec![Write::Act(Box::new(a))]);
        (self.wake)();
    }
    pub(crate) fn act_state(&self, id: i64, s: ActState) {
        if id != 0 {
            self.act(id, |a| a.state = s);
        }
    }
    /// L'opération lancée par cette action vient de finir.
    pub(crate) fn act_over(&self, id: i64, p: Phase, error: Option<String>) {
        if id != 0 {
            self.act(id, |a| {
                a.state = if p == Phase::Done { ActState::Done } else { ActState::Stopped };
                a.error = error;
            });
        }
    }

    /// Inscrit une étape à l'historique ; rattachée à l'action en cours, s'il y en a une.
    pub(crate) fn record(&self, label: String, agent: bool, action: Action) {
        let by = now();
        if by != 0 {
            let photos: Vec<PhotoId> = match &action {
                Action::Marks(l) => l.iter().map(|m| m.0).collect(),
                Action::Members(_, l, _) => l.clone(),
                Action::Stacks(l) => l.iter().filter_map(|s| s.2.as_ref()).flat_map(|s| s.photos.iter().copied()).collect(),
                _ => Vec::new(),
            };
            // Un import ou un rangement a déjà un nom ; ses mots-clés n'en changent pas.
            self.act(by, |a| {
                if a.state != ActState::Running && !matches!(action, Action::Operation(_)) {
                    a.label = label.clone();
                    keep_photos(a, photos);
                }
            });
        }
        lock(&self.history).push(label, agent || by != 0, by, action);
    }
}

fn keep_photos(a: &mut AgentAct, photos: Vec<PhotoId>) {
    if !photos.is_empty() {
        a.count = photos.len();
        a.photos = photos;
        a.photos.truncate(PHOTOS);
    }
}

impl Engine {
    pub fn access(&self) -> Access {
        self.inner.options().access
    }

    /// Exécute un outil au nom d'un agent. `keep` : l'action va au journal d'activité.
    pub fn acting<T>(&self, who: &Who, tool: &str, title: &str, photos: &[PhotoId], keep: bool, f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        if !keep {
            return f();
        }
        let id = {
            let mut list = lock(&self.inner.desk.acts);
            let at = date::now();
            let same = list.last_mut().filter(|a| a.tool == tool && a.session == who.session && at - a.at < TOGETHER && a.state == ActState::Done && matches!(tool, "view_photos" | "contact_sheet"));
            match same {
                Some(a) => {
                    let new: Vec<PhotoId> = photos.iter().copied().filter(|p| !a.photos.contains(p)).collect();
                    a.count += new.len();
                    a.photos.extend(new);
                    a.photos.truncate(PHOTOS);
                    a.id
                }
                None => {
                    let id = list.last().map_or(0, |a| a.id) + 1;
                    let mut a = AgentAct { id, at, agent: who.name.clone(), session: who.session.clone(), tool: tool.into(), label: title.into(), ..Default::default() };
                    keep_photos(&mut a, photos.to_vec());
                    list.push(a);
                    if list.len() > ACTS {
                        list.remove(0);
                    }
                    id
                }
            }
        };
        let r = on_behalf(id, f);
        self.inner.act(id, |a| {
            if let Err(e) = &r {
                a.state = ActState::Failed;
                a.error = Some(e.clone());
            }
        });
        r
    }

    /// Actions des agents, de la plus ancienne à la plus récente.
    pub fn acts(&self) -> Vec<AgentAct> {
        lock(&self.inner.desk.acts).clone()
    }
    pub fn acts_rev(&self) -> u64 {
        self.inner.desk.rev.load(std::sync::atomic::Ordering::Relaxed)
    }
    pub fn act(&self, id: i64) -> Option<AgentAct> {
        lock(&self.inner.desk.acts).iter().rev().find(|a| a.id == id).cloned()
    }
    /// L'action a sa réponse.
    pub fn settle(&self, id: i64, s: ActState) {
        self.inner.act_state(id, s);
    }

    // --- Confiance ---

    pub fn trust(&self, session: &str, on: bool) {
        let mut t = lock(&self.inner.desk.trust);
        if on { t.insert(session.into()) } else { t.remove(session) };
        self.inner.desk.rev.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    pub fn trusts(&self, session: &str) -> bool {
        !session.is_empty() && lock(&self.inner.desk.trust).contains(session)
    }

    // --- Demandes ---

    pub fn ask_user(&self, r: Request) -> Result<(), String> {
        if !self.inner.confirm.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(tr("Cette action demande l'accord de l'utilisateur : ouvre l'app ShelfCraft.").into());
        }
        let id = now();
        if id != 0 {
            let photos = r.photos();
            self.inner.act(id, |a| {
                a.state = ActState::Waiting;
                keep_photos(a, photos);
            });
        }
        let mut list = lock(&self.inner.requests);
        if !list.iter().any(|x| x.0 == r) {
            list.push((r, id));
        }
        drop(list);
        (self.inner.wake)();
        Ok(())
    }
    /// Demandes à soumettre à l'utilisateur, à prendre une fois, avec l'action dont elles viennent.
    pub fn asked(&self) -> Vec<Asked> {
        std::mem::take(&mut *lock(&self.inner.requests))
    }
    pub fn requests(&self) -> Vec<Request> {
        self.asked().into_iter().map(|r| r.0).collect()
    }

    /// L'utilisateur accepte une demande qui se règle ici, sans opération en arrière-plan.
    pub fn accept(&self, r: &Request, act: i64) -> Result<(), String> {
        let res = on_behalf(act, || match r {
            Request::DropCollection(id) => self.delete_collection(*id, true).then_some(()).ok_or_else(|| tr("Collection inconnue.").to_string()),
            Request::AddFolder(p) => self.add_source(p, true).map(drop),
            Request::RemoveFolder(id) => {
                self.remove_source(*id);
                Ok(())
            }
            Request::Locate(f, p) => self.locate(*f, p),
            Request::Forget(ids) => {
                self.forget_missing(ids);
                Ok(())
            }
            Request::DropRules(n) => self.delete_rule_set(n),
            Request::DropFrame(n) => self.delete_frame_preset(n),
            Request::Eject(id) => {
                self.eject(id);
                Ok(())
            }
            _ => Ok(()),
        });
        if act != 0 {
            self.inner.act(act, |a| {
                a.state = if res.is_ok() { ActState::Done } else { ActState::Failed };
                a.error = res.as_ref().err().cloned();
            });
        }
        res
    }

    // --- Ce que l'app montre ---

    /// Demande à l'interface ce qu'elle montre. Attend sa réponse un instant.
    pub fn view(&self) -> Option<View> {
        if !self.inner.confirm.load(std::sync::atomic::Ordering::Relaxed) {
            return None;
        }
        let mut v = lock(&self.inner.desk.view);
        *v = (true, None);
        (self.inner.wake)();
        let r = self.inner.desk.told.wait_timeout_while(v, Duration::from_secs(3), |v| v.1.is_none());
        r.map_or_else(|e| e.into_inner().0, |r| r.0).1.take()
    }
    pub fn view_wanted(&self) -> bool {
        lock(&self.inner.desk.view).0
    }
    pub fn tell_view(&self, v: View) {
        *lock(&self.inner.desk.view) = (false, Some(v));
        self.inner.desk.told.notify_all();
    }

    // --- Annuler ---

    pub fn can_undo(&self, a: &AgentAct) -> CanUndo {
        match a.state {
            ActState::Waiting | ActState::Running => return CanUndo::No(tr("Pas encore terminée.")),
            ActState::Refused | ActState::Failed => return CanUndo::No(tr("Rien n'a été fait.")),
            _ if a.tool == "undo_action" => return CanUndo::No(tr("C'est déjà une annulation.")),
            _ => {}
        }
        if let Some(op) = a.op {
            return match self.inner.read().operations.get(&op) {
                Some(o) if o.state == OpState::Undone => CanUndo::Already,
                Some(o) if o.undoes.is_some() => CanUndo::No(tr("C'est déjà une annulation.")),
                Some(o) if o.done == 0 => CanUndo::No(tr("Rien n'a été fait.")),
                Some(_) => CanUndo::Files(op),
                None => CanUndo::No(tr("Cette opération n'est plus au journal.")),
            };
        }
        let h = lock(&self.inner.history);
        // Seuls les mots-clés d'un import s'annuleraient : ce serait trompeur.
        let whole = a.tool != "import_photos" && !h.steps.iter().any(|s| s.by == a.id && matches!(s.action, Action::Forget(_)));
        if whole && (h.steps.iter().any(|s| s.by == a.id) || h.gone(a.id)) {
            return if h.standing(a.id).is_empty() { CanUndo::Already } else { CanUndo::Now };
        }
        drop(h);
        CanUndo::No(match a.tool.as_str() {
            "import_photos" | "make_frames" => tr("Ce sont de nouveaux fichiers : ils restent où ils sont."),
            "mark_photos" | "edit_collection" | "fill_collection" | "stack_photos" | "delete_collection" | "add_folder" | "remove_folder" | "forget_missing" | "resolve_duplicates" => tr("Trop ancienne : l'historique garde 500 étapes, et repart de zéro à chaque lancement de l'app."),
            _ => tr("Cette action ne s'annule pas."),
        })
    }

    /// Annule les étapes d'une action, même si d'autres ont suivi. Ce qui a changé depuis est gardé.
    /// Une opération sur les fichiers s'annule à part, avec `undo_operation`.
    pub fn undo_act(&self, id: i64) -> Result<(), String> {
        let a = self.act(id).ok_or_else(|| tr("Action inconnue.").to_string())?;
        match self.can_undo(&a) {
            CanUndo::Now => {}
            CanUndo::Already => return Err(tr("Cette action est déjà annulée.").into()),
            CanUndo::Files(_) => return Err(tr("Des fichiers sont concernés : l'annulation se confirme dans l'app.").into()),
            CanUndo::No(why) => return Err(why.into()),
        }
        let steps = lock(&self.inner.history).standing(id);
        for s in steps.into_iter().rev() {
            self.undo_step(s)?;
        }
        Ok(())
    }

    fn undo_step(&self, id: i64) -> Result<(), String> {
        let step = {
            let h = lock(&self.inner.history);
            if h.needed(id) {
                return Err(tr("Une modification plus récente en dépend : annule-la d'abord.").into());
            }
            h.steps.iter().find(|s| s.id == id).cloned().ok_or_else(|| tr("Action inconnue.").to_string())?
        };
        // L'inverse devient une étape comme une autre : ⌘Z la défait.
        let back = match &step.action {
            Action::Marks(list) => {
                let lib = self.inner.read();
                Action::Marks(list.iter().filter_map(|(p, a, b)| lib.get(*p).map(|x| (*p, x.marks.clone(), x.marks.merge(b, a).0))).collect())
            }
            Action::Source(s, on) => Action::Source(*s, !on),
            Action::Members(c, l, add) => Action::Members(*c, l.clone(), !add),
            Action::Collections(l) => Action::Collections(l.iter().map(|(i, a, b)| (*i, b.clone(), a.clone())).collect()),
            Action::Stacks(l) => Action::Stacks(l.iter().map(|(i, a, b)| (*i, b.clone(), a.clone())).collect()),
            Action::Forget(_) | Action::Operation(_) => {
                return Err(tr("Cette action ne s'annule pas ici : utilise ⌘Z.").into());
            }
        };
        self.apply(&back, false);
        lock(&self.inner.history).push_back(tf!("Annuler : {action}", action = step.label), now(), back, id);
        self.inner.desk.rev.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        (self.inner.wake)();
        Ok(())
    }

    /// Arrête ce qu'une action a lancé. `false` : elle ne tourne pas.
    pub fn stop_act(&self, id: i64) -> bool {
        let mut hit = false;
        if self.sort_state().is_some_and(|s| s.act == id && s.phase == Phase::Running) {
            self.cancel_sort();
            hit = true;
        }
        if self.frame_state().is_some_and(|s| s.act == id && s.phase == Phase::Running) {
            self.cancel_frames();
            hit = true;
        }
        if self.import_state().is_some_and(|s| s.act == id && s.phase == Phase::Running) {
            self.cancel_import();
            hit = true;
        }
        let d = self.duplicates_state();
        if d.act == id && d.phase == Some(Phase::Running) {
            self.stop_duplicates();
            hit = true;
        }
        hit
    }

    /// Avancement de ce qu'une action a lancé.
    pub fn act_progress(&self, id: i64) -> Option<(usize, usize)> {
        if id == 0 {
            return None;
        }
        let d = self.duplicates_state();
        self.sort_state()
            .filter(|s| s.act == id && s.phase == Phase::Running)
            .map(|s| (s.done, s.total))
            .or_else(|| self.frame_state().filter(|s| s.act == id && s.phase == Phase::Running).map(|s| (s.done, s.total)))
            .or_else(|| self.import_state().filter(|s| s.act == id && s.phase == Phase::Running).map(|s| (s.done, s.total)))
            .or_else(|| (d.act == id && d.phase == Some(Phase::Running)).then_some((d.done, d.total)))
    }
}

/// Nouveau dossier, à vérifier avant de déranger l'utilisateur.
pub fn full_folder(p: &std::path::Path) -> Result<PathBuf, String> {
    p.canonicalize().ok().filter(|p| p.is_dir()).ok_or_else(|| tf!("dossier introuvable : {dossier}", dossier = p.display()))
}
