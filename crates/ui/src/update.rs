//! Mises à jour : demande à GitHub le numéro de la dernière version, une fois par jour au plus.
//!
//! C'est le seul accès au réseau de l'app. Rien n'est envoyé (ni version, ni identifiant), rien n'est
//! téléchargé : la page de la version s'ouvre dans le navigateur, si on le demande.

use crate::app::App;
use crate::dialogs::Dialog;
use crate::theme;
use crate::widgets::*;
use egui::{Align, Layout, RichText, Sense, Ui};
use shelfcraft_core::{date, tf, tr};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

const LATEST: &str = "https://api.github.com/repos/mael-lczz/ShelfCraft/releases/latest";
const PAGE: &str = "https://github.com/mael-lczz/ShelfCraft/releases/tag/v";
const DAY: i64 = 24 * 3600;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(u32, u32, u32);

impl Version {
    /// « 1.2.3 » ou « v1.2.3 », et rien d'autre : ce texte finit dans une adresse.
    pub fn read(t: &str) -> Option<Version> {
        let mut parts = t.strip_prefix('v').unwrap_or(t).split('.');
        let mut n = || parts.next().filter(|p| !p.is_empty() && p.len() < 6 && p.bytes().all(|b| b.is_ascii_digit()))?.parse().ok();
        let v = Version(n()?, n()?, n()?);
        parts.next().is_none().then_some(v)
    }
    pub fn here() -> Version {
        Version::read(env!("CARGO_PKG_VERSION")).unwrap_or(Version(0, 0, 0))
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

/// Numéro de version dans la réponse de GitHub.
pub fn answer(json: &[u8]) -> Option<Version> {
    let v: serde_json::Value = serde_json::from_slice(json).ok()?;
    Version::read(v.get("tag_name")?.as_str()?)
}

/// `curl` est fourni par macOS et Windows : pas de bibliothèque réseau à embarquer.
pub fn ask() -> Result<Version, String> {
    let curl = if cfg!(target_os = "macos") { "/usr/bin/curl" } else { "curl" };
    // `-q` d'abord : les réglages personnels de curl ne s'appliquent pas.
    let out = Command::new(curl).args(["-q", "--silent", "--fail", "--proto", "=https", "--max-time", "15", "--max-filesize", "1000000", "--user-agent", "ShelfCraft", LATEST]).stdin(Stdio::null()).stderr(Stdio::null()).output();
    let failed = || tr("GitHub n'a pas répondu. Vérifie ta connexion, puis réessaie.").to_string();
    let out = out.ok().filter(|o| o.status.success()).ok_or_else(failed)?;
    answer(&out.stdout).ok_or_else(failed)
}

#[derive(Default)]
pub struct Updates {
    /// Vérification automatique permise : la vraie app, pas les tests.
    pub armed: bool,
    waiting: Option<Receiver<Result<Version, String>>>,
    /// Demandée à la main : la réponse s'affiche, même s'il n'y a rien de nouveau.
    by_hand: bool,
    pub found: Option<Version>,
}

impl Updates {
    #[cfg(test)]
    pub fn busy(&self) -> bool {
        self.waiting.is_some()
    }
}

impl App {
    pub fn check_updates(&mut self, ctx: &egui::Context) {
        self.updates.by_hand = true;
        self.ask_updates(ctx);
    }

    fn ask_updates(&mut self, ctx: &egui::Context) {
        if self.updates.waiting.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let (ctx, lang) = (ctx.clone(), shelfcraft_core::i18n::ui());
        let r = std::thread::Builder::new().name("mise à jour".into()).spawn(move || {
            shelfcraft_core::i18n::set_ui(lang);
            let _ = tx.send(ask());
            ctx.request_repaint();
        });
        self.updates.waiting = r.is_ok().then_some(rx);
    }

    /// Une fois par jour, après l'accueil, sauf si c'est coupé.
    pub fn watch_updates(&mut self, ctx: &egui::Context) {
        if self.updates.armed && self.settings.welcomed {
            self.updates.armed = false;
            let since = date::now() - self.settings.updates_at;
            // Une horloge revenue en arrière ne bloque pas la vérification.
            if self.settings.updates && !(0..DAY).contains(&since) {
                self.ask_updates(ctx);
            }
        }
        let Some(rx) = &self.updates.waiting else { return };
        let r = match rx.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => return self.updates.waiting = None,
        };
        self.updates.waiting = None;
        self.told_version(r);
    }

    pub fn told_version(&mut self, r: Result<Version, String>) {
        let by_hand = std::mem::take(&mut self.updates.by_hand);
        match r {
            Ok(v) => {
                self.settings.updates_at = date::now();
                let _ = self.settings.save();
                let new = v > Version::here();
                self.updates.found = (new && (by_hand || self.settings.updates_skip != v.to_string())).then_some(v);
                if by_hand {
                    if new { self.dialogs.push(Dialog::Update(v)) } else { self.toast(tf!("ShelfCraft {v} est la dernière version.", v = Version::here())) }
                }
            }
            // Hors ligne : on ne dérange pas pour ça.
            Err(e) if by_hand => self.error(tr("Rechercher une mise à jour"), e),
            Err(_) => {}
        }
    }

    /// Dans la barre d'état : discret, sans interrompre le tri.
    pub fn update_news(&mut self, ui: &mut Ui) {
        let Some(v) = self.updates.found else { return };
        let l = RichText::new(tf!("ShelfCraft {v} est disponible", v = v)).color(theme::accent()).size(12.0);
        if ui.add(egui::Label::new(l).sense(Sense::click())).on_hover_text(tr("Voir ce que cette version apporte")).clicked() {
            self.dialogs.push(Dialog::Update(v));
        }
    }

    /// `true` : fermer.
    pub fn update_body(&mut self, ui: &mut Ui, v: Version, enter: bool) -> bool {
        ui.heading(tf!("ShelfCraft {v} est disponible", v = v));
        ui.label(tf!("Tu as la version {v}. La page de téléchargement s'ouvre dans ton navigateur : quitte ShelfCraft, puis remplace l'ancienne app par la nouvelle. Ton catalogue et tes réglages sont gardés.", v = Version::here()));
        ui.add_space(14.0);
        let mut close = false;
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if primary(ui, tr("Ouvrir la page")) || enter {
                ui.ctx().open_url(egui::OpenUrl::new_tab(format!("{PAGE}{v}")));
                close = true;
            }
            close |= ui.button(tr("Plus tard")).clicked();
            if ui.button(tr("Ignorer cette version")).clicked() {
                self.settings.updates_skip = v.to_string();
                self.keep_settings();
                self.updates.found = None;
                close = true;
            }
        });
        close
    }

    pub fn updates_box(&mut self, ui: &mut Ui) {
        let mut on = self.settings.updates;
        if ui.checkbox(&mut on, tr("Vérifier une fois par jour s'il existe une nouvelle version")).changed() {
            self.settings.updates = on;
            self.keep_settings();
        }
        faint(ui, tr("Seul accès à Internet de l'app, vers GitHub. Rien n'est envoyé, rien ne s'installe tout seul."));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeros_de_version() {
        let v = |t| Version::read(t);
        assert!(v("v1.10.0") > v("1.9.9") && v("1.0.0") > v("0.9.12"));
        for bad in ["", "1.0", "1.0.0.0", "1.0.0-beta", "1..0", "v1.0.0/../x", "+1.0.0", "999999.0.0", "1.0.0 "] {
            assert_eq!(v(bad), None, "{bad}");
        }
        assert_eq!(answer(br#"{"tag_name":"v1.2.3","html_url":"https://ailleurs.example"}"#), v("1.2.3"));
        for bad in [&b"<html>"[..], b"{}", br#"{"tag_name":7}"#, br#"{"tag_name":"nightly"}"#] {
            assert_eq!(answer(bad), None);
        }
        assert_eq!(Version::here().to_string(), env!("CARGO_PKG_VERSION"));
    }

    #[test]
    #[ignore = "demande vraiment à GitHub"]
    fn vraie_reponse() {
        println!("dernière version publiée : {}", ask().unwrap());
    }
}
