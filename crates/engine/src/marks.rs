//! Notes, drapeaux, couleurs, rotation et mots-clés.

use crate::{Action, Engine, Inner, lock};
use shelfcraft_core::*;
use std::time::Instant;

#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Rating(u8),
    Flag(Flag),
    Label(Option<Label>),
    /// Un quart de tour, vers la droite si `true`.
    Rotate(bool),
    AddKeywords(Vec<String>),
    RemoveKeywords(Vec<String>),
}

impl Change {
    fn apply(&self, p: &Photo, mut m: Marks, synced: Option<&Synced>) -> Marks {
        match self {
            Change::Rating(r) => m.rating = (*r).min(5),
            Change::Flag(f) => m.flag = *f,
            Change::Label(l) => m.label = *l,
            Change::Rotate(right) => {
                let now = m.orientation.unwrap_or(p.shot.orientation);
                let o = if *right { now.right() } else { now.left() };
                // Revenue à celle de l'appareil : plus rien à noter, sauf si le XMP en parle déjà.
                let own = o == p.shot.orientation && synced.is_none_or(|s| s.marks.orientation.is_none());
                m.orientation = (!own).then_some(o);
            }
            Change::AddKeywords(k) => m.keywords = keywords::tidy(m.keywords.into_iter().chain(k.iter().cloned())),
            Change::RemoveKeywords(k) => {
                let gone: Vec<String> = k.iter().map(|k| keywords::fold(&keywords::clean(k))).collect();
                m.keywords.retain(|k| !gone.contains(&keywords::fold(k)));
            }
        }
        m
    }

    fn label(&self) -> String {
        match self {
            Change::Rating(0) => tr("Aucune étoile").to_string(),
            Change::Rating(r) => tn!(*r as usize, "{n} étoile", "{n} étoiles"),
            Change::Flag(Flag::Pick) => tr("Retenir").into(),
            Change::Flag(Flag::Reject) => tr("Rejeter").into(),
            Change::Flag(Flag::None) => tr("Retirer le drapeau").into(),
            Change::Label(Some(l)) => tf!("Couleur : {nom}", nom = l.name()),
            Change::Label(None) => tr("Retirer la couleur").into(),
            Change::Rotate(true) => tr("Pivoter à droite").into(),
            Change::Rotate(false) => tr("Pivoter à gauche").into(),
            Change::AddKeywords(k) => tf!("Ajouter {mots}", mots = k.join(", ")),
            Change::RemoveKeywords(k) => tf!("Retirer {mots}", mots = k.join(", ")),
        }
    }
}

impl Engine {
    /// Applique un changement à des photos, en une étape d'historique. Renvoie combien ont changé.
    pub fn mark(&self, ids: &[PhotoId], c: &Change, agent: bool) -> usize {
        self.mark_all(ids, std::slice::from_ref(c), agent)
    }

    /// Plusieurs changements à la fois, en une seule étape.
    pub fn mark_all(&self, ids: &[PhotoId], changes: &[Change], agent: bool) -> usize {
        let changes: Vec<Change> = changes
            .iter()
            .map(|c| match c {
                Change::AddKeywords(k) => Change::AddKeywords(keywords::tidy(k.iter().cloned())),
                c => c.clone(),
            })
            .collect();
        let mut list = Vec::new();
        for part in ids.chunks(crate::CHUNK) {
            let mut lib = self.inner.write();
            let start = list.len();
            for id in part {
                let Some(p) = lib.get(*id) else { continue };
                let new = changes.iter().fold(p.marks.clone(), |m, c| c.apply(p, m, lib.synced.get(id)));
                if new != p.marks {
                    list.push((*id, p.marks.clone(), new));
                }
            }
            for (id, _, new) in &list[start..] {
                if let Some(p) = lib.get_mut(*id) {
                    p.marks = new.clone();
                    p.unsaved = true;
                }
            }
            drop(lib);
            let done: Vec<PhotoId> = list[start..].iter().map(|l| l.0).collect();
            self.inner.save_photos(&done);
            self.inner.mark_dirty(&done);
            self.inner.breathe(ids.len());
        }
        let n = list.len();
        if n > 0 {
            let what = changes.iter().map(Change::label).collect::<Vec<_>>().join(", ");
            let label = if n == 1 { what } else { format!("{what} ({})", tn!(n, "{n} photo", "{n} photos")) };
            self.inner.record(label, agent, Action::Marks(list));
            if agent {
                (self.inner.wake)();
            }
        }
        n
    }
}

impl Inner {
    pub fn mark_dirty(&self, ids: &[PhotoId]) {
        let now = Instant::now();
        lock(&self.dirty).extend(ids.iter().map(|i| (*i, now)));
    }
}
