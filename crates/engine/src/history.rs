//! Historique : chaque action s'annule et se rétablit, celles des agents aussi.

use crate::organize::Kept;
use shelfcraft_core::*;
use std::sync::Arc;

/// Au-delà, les plus anciennes étapes sont oubliées.
const MAX: usize = 500;

#[derive(Clone, Debug)]
pub enum Action {
    /// Avant et après, pour chaque photo.
    Marks(Vec<(PhotoId, Marks, Marks)>),
    /// Source ajoutée (`true`) ou retirée.
    Source(i64, bool),
    /// Photos manquantes retirées de la bibliothèque.
    Forget(Vec<(Photo, Synced)>),
    /// Avant et après, pour chaque collection.
    Collections(Vec<(CollectionId, Option<Kept>, Option<Kept>)>),
    /// Photos ajoutées à un album (`true`) ou retirées.
    Members(CollectionId, Vec<PhotoId>, bool),
    Stacks(Vec<(StackId, Option<Stack>, Option<Stack>)>),
    /// Rangement de fichiers, annulé à part.
    Operation(i64),
}

#[derive(Clone, Debug)]
pub struct Step {
    pub id: i64,
    /// Action d'agent dont elle vient ; 0 : l'utilisateur.
    pub by: i64,
    /// Annule cette autre étape.
    pub undoes: Option<i64>,
    pub label: String,
    pub agent: bool,
    pub when: i64,
    pub action: Action,
}

#[derive(Default)]
pub struct History {
    /// Partagées : une étape peut porter les notes de 100 000 photos.
    pub steps: Vec<Arc<Step>>,
    /// Étapes en vigueur ; les suivantes peuvent être rétablies.
    pub done: usize,
    pub rev: u64,
    last: i64,
    /// Actions d'agents dont des étapes ont été annulées puis remplacées.
    dropped: std::collections::HashSet<i64>,
}

impl History {
    pub fn push(&mut self, label: String, agent: bool, by: i64, action: Action) {
        self.add(label, agent, by, None, action);
    }
    /// L'inverse d'une étape, qui peut elle-même s'annuler.
    pub fn push_back(&mut self, label: String, by: i64, action: Action, undoes: i64) {
        self.add(label, by != 0, by, Some(undoes), action);
    }
    fn add(&mut self, label: String, agent: bool, by: i64, undoes: Option<i64>, action: Action) {
        let lost: Vec<i64> = self.steps.drain(self.done..).map(|s| s.by).filter(|b| *b != 0).collect();
        self.dropped.extend(lost);
        self.last += 1;
        self.steps.push(Arc::new(Step { id: self.last, by, undoes, label, agent, when: date::now(), action }));
        if self.steps.len() > MAX {
            self.steps.remove(0);
        }
        self.done = self.steps.len();
        self.rev += 1;
    }
    pub fn back(&mut self) -> Option<Arc<Step>> {
        let s = self.steps.get(self.done.checked_sub(1)?)?.clone();
        self.done -= 1;
        self.rev += 1;
        Some(s)
    }
    pub fn forward(&mut self) -> Option<Arc<Step>> {
        let s = self.steps.get(self.done)?.clone();
        self.done += 1;
        self.rev += 1;
        Some(s)
    }
    /// Étapes en vigueur, sans celles qu'une autre annule.
    fn alive(&self) -> Vec<&Step> {
        let mut undone = std::collections::HashSet::new();
        // De la plus récente à la plus ancienne : une annulation annulée ne compte plus.
        let mut out: Vec<&Step> = Vec::new();
        for s in self.steps[..self.done].iter().rev() {
            if undone.contains(&s.id) {
                continue;
            }
            match s.undoes {
                Some(u) => drop(undone.insert(u)),
                None => out.push(s),
            }
        }
        out.reverse();
        out
    }
    /// Étapes de cette action encore en vigueur.
    pub fn standing(&self, by: i64) -> Vec<i64> {
        self.alive().iter().filter(|s| s.by == by).map(|s| s.id).collect()
    }
    /// Annulée, et son étape a quitté l'historique.
    pub fn gone(&self, by: i64) -> bool {
        self.dropped.contains(&by)
    }
    /// Une étape suivante, en vigueur, part de ce que celle-ci a créé.
    pub fn needed(&self, id: i64) -> bool {
        let list = self.alive();
        let Some(k) = list.iter().position(|s| s.id == id) else { return false };
        let albums = |a: &Action| -> Vec<CollectionId> {
            match a {
                Action::Collections(l) => l.iter().flat_map(|x| [Some(x.0), x.1.as_ref().and_then(|c| c.0.parent), x.2.as_ref().and_then(|c| c.0.parent)]).flatten().collect(),
                Action::Members(c, ..) => vec![*c],
                _ => Vec::new(),
            }
        };
        let piles = |a: &Action| -> Vec<PhotoId> { if let Action::Stacks(l) = a { l.iter().flat_map(|x| [&x.1, &x.2]).flatten().flat_map(|s| s.photos.iter().copied()).collect() } else { Vec::new() } };
        match &list[k].action {
            Action::Collections(l) => {
                let mine: Vec<CollectionId> = l.iter().map(|x| x.0).collect();
                list[k + 1..].iter().any(|s| albums(&s.action).iter().any(|c| mine.contains(c)))
            }
            a @ Action::Stacks(_) => {
                let mine: std::collections::HashSet<PhotoId> = piles(a).into_iter().collect();
                list[k + 1..].iter().any(|s| piles(&s.action).iter().any(|p| mine.contains(p)))
            }
            _ => false,
        }
    }
    /// Un rangement annulé quitte l'historique ; il reste dans le journal.
    pub fn drop_operation(&mut self, id: i64) {
        if let Some(k) = self.steps.iter().position(|s| matches!(s.action, Action::Operation(o) if o == id)) {
            self.steps.remove(k);
            self.done -= (k < self.done) as usize;
            self.rev += 1;
        }
    }
    pub fn last(&self) -> Option<&Step> {
        self.steps.get(self.done.checked_sub(1)?).map(|s| &**s)
    }
}
