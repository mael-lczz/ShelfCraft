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
    fn apply(&self, p: &Photo, synced: Option<&Synced>) -> Marks {
        let mut m = p.marks.clone();
        match self {
            Change::Rating(r) => m.rating = (*r).min(5),
            Change::Flag(f) => m.flag = *f,
            Change::Label(l) => m.label = *l,
            Change::Rotate(right) => {
                let o = if *right { p.orientation().right() } else { p.orientation().left() };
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

    fn label(&self, n: usize) -> String {
        let what = match self {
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
        };
        if n == 1 { what } else { format!("{what} ({})", tn!(n, "{n} photo", "{n} photos")) }
    }
}

impl Engine {
    /// Applique un changement à des photos, en une étape d'historique. Renvoie combien ont changé.
    pub fn mark(&self, ids: &[PhotoId], c: &Change, agent: bool) -> usize {
        let c = match c {
            Change::AddKeywords(k) => Change::AddKeywords(keywords::tidy(k.iter().cloned())),
            c => c.clone(),
        };
        let mut lib = self.inner.write();
        let mut list = Vec::new();
        for id in ids {
            let Some(p) = lib.get(*id) else { continue };
            let new = c.apply(p, lib.synced.get(id));
            if new != p.marks {
                list.push((*id, p.marks.clone(), new));
            }
        }
        for (id, _, new) in &list {
            if let Some(p) = lib.get_mut(*id) {
                p.marks = new.clone();
                p.unsaved = true;
            }
        }
        drop(lib);
        let n = list.len();
        if n > 0 {
            let ids: Vec<PhotoId> = list.iter().map(|l| l.0).collect();
            self.inner.save_photos(&ids);
            self.inner.mark_dirty(&ids);
            lock(&self.inner.history).push(c.label(n), agent, Action::Marks(list));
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
