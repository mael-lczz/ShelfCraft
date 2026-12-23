//! Santé du catalogue : vérification, sauvegarde quotidienne, retour à une sauvegarde.

use crate::{Engine, Inner, lock};
use shelfcraft_catalog::backup::{self, Backup};
use shelfcraft_core::*;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// L'ouverture passe d'abord.
const LATER: Duration = Duration::from_secs(8);
const DAY: i64 = 86_400;

#[derive(Clone, Debug, Default)]
pub struct Care {
    /// Une vérification ou une sauvegarde est en cours.
    pub busy: bool,
    /// Dernière vérification : quand, et le nombre de photos ou ce qui ne va pas.
    pub checked: Option<(i64, Result<usize, String>)>,
    pub saved: Option<Result<Backup, String>>,
    /// Résultat de la restauration faite à ce lancement.
    pub restored: Option<Result<(), String>>,
}

pub fn run(i: &Inner) {
    let t = Instant::now();
    while t.elapsed() < LATER {
        if i.stopped() {
            return;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    // Une fois par jour, et seulement s'il y a quelque chose à garder.
    if i.read().is_empty() || backup::last().is_some_and(|t| date::now() - t < DAY) {
        return;
    }
    i.check();
    if lock(&i.care).checked.as_ref().is_some_and(|c| c.1.is_ok()) {
        i.back_up();
    }
}

impl Inner {
    fn check(&self) {
        lock(&self.care).busy = true;
        self.save_now(Vec::new());
        let r = backup::verify_current();
        if let Err(e) = &r {
            self.notice(tf!("Le catalogue est abîmé : {e}. « Fichier › Catalogue et sauvegardes… » permet de revenir à une copie saine.", e = e));
        }
        let mut c = lock(&self.care);
        (c.busy, c.checked) = (false, Some((date::now(), r)));
        drop(c);
        (self.wake)();
    }
    fn back_up(&self) {
        lock(&self.care).busy = true;
        self.save_now(Vec::new());
        let r = backup::make(self.options().backups);
        let mut c = lock(&self.care);
        (c.busy, c.saved) = (false, Some(r));
        drop(c);
        (self.wake)();
    }
}

impl Engine {
    pub fn care(&self) -> Care {
        lock(&self.inner.care).clone()
    }
    /// Les sauvegardes, de la plus récente à la plus ancienne. Lit le disque.
    pub fn backups(&self) -> Vec<Backup> {
        backup::list()
    }
    fn aside(&self, f: impl FnOnce(&Inner) + Send + 'static) {
        if std::mem::replace(&mut lock(&self.inner.care).busy, true) {
            return;
        }
        let i: Arc<Inner> = self.inner.clone();
        if std::thread::Builder::new().name("sauvegarde".into()).spawn(move || f(&i)).is_err() {
            lock(&self.inner.care).busy = false;
        }
    }
    /// Vérifie le catalogue, à côté.
    pub fn check_catalog(&self) {
        self.aside(Inner::check);
    }
    /// Sauvegarde maintenant, à côté.
    pub fn back_up(&self) {
        self.aside(Inner::back_up);
    }
}

/// Revenir à cette sauvegarde au prochain lancement.
pub fn ask_restore(p: &Path) -> Result<(), String> {
    backup::ask_restore(p)
}
