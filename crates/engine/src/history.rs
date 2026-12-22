//! Historique : chaque action s'annule et se rétablit, celles des agents aussi.

use crate::organize::Kept;
use shelfcraft_core::*;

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
    pub label: String,
    pub agent: bool,
    pub when: i64,
    pub action: Action,
}

#[derive(Default)]
pub struct History {
    pub steps: Vec<Step>,
    /// Étapes en vigueur ; les suivantes peuvent être rétablies.
    pub done: usize,
    pub rev: u64,
}

impl History {
    pub fn push(&mut self, label: String, agent: bool, action: Action) {
        self.steps.truncate(self.done);
        self.steps.push(Step { label, agent, when: date::now(), action });
        if self.steps.len() > MAX {
            self.steps.remove(0);
        }
        self.done = self.steps.len();
        self.rev += 1;
    }
    pub fn back(&mut self) -> Option<Step> {
        let s = self.steps.get(self.done.checked_sub(1)?)?.clone();
        self.done -= 1;
        self.rev += 1;
        Some(s)
    }
    pub fn forward(&mut self) -> Option<Step> {
        let s = self.steps.get(self.done)?.clone();
        self.done += 1;
        self.rev += 1;
        Some(s)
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
        self.steps.get(self.done.checked_sub(1)?)
    }
}
