//! Agents IA : canal vers l'app ouverte, et connexion à ceux qui sont installés.

use crate::app::App;
use crate::dialogs::Dialog;
use crate::settings::Page;
use crate::theme;
use crate::widgets::*;
use egui::{RichText, Ui};
use shelfcraft_core::{Access, tf, tr};
use shelfcraft_mcp::channel::Listener;
use shelfcraft_mcp::connect;

#[derive(Default)]
pub struct Agents {
    listener: Option<Listener>,
}

/// Agent installé, et le choix en cours.
pub struct Row {
    pub agent: connect::Agent,
    pub was: bool,
    pub on: bool,
}

pub fn rows() -> Vec<Row> {
    let list = connect::agents().into_iter().filter(connect::Agent::detected);
    list.map(|agent| (agent.command().is_some(), agent)).map(|(was, agent)| Row { agent, was, on: was }).collect()
}

impl App {
    /// Au lancement : ouvre le canal et propose, une seule fois, la connexion.
    pub fn start_agents(&mut self) {
        match Listener::start(self.engine.clone()) {
            Ok(l) => self.agents.listener = Some(l),
            Err(e) => eprintln!("ShelfCraft : canal des agents IA indisponible ({e})"),
        }
        connect::repair();
        if !self.settings.agents_asked && connect::exe().is_ok() {
            let list = rows();
            if list.iter().any(|r| r.was) {
                self.agents_asked();
            } else if !list.is_empty() && self.dialogs.is_empty() {
                self.dialogs.push(Dialog::Agents);
            }
        }
    }

    pub fn agents_asked(&mut self) {
        if !self.settings.agents_asked {
            self.settings.agents_asked = true;
            let _ = self.settings.save();
        }
    }

    /// Proposition du premier lancement.
    pub fn choose_agents(&mut self) {
        self.open_settings(Page::Agents);
    }

    pub fn settings_agents(&mut self, ui: &mut Ui) {
        ui.label(tr("Claude, Codex et d'autres agents peuvent chercher tes photos, les voir en basse définition et les trier avec toi dans ShelfCraft. Tu décides jusqu'où ils vont."));
        section(ui, tr("Ce que les agents peuvent faire"));
        for (a, l, d) in [
            (Access::Read, tr("Lecture seule"), tr("Chercher, voir les photos, simuler. Rien ne change.")),
            (Access::Marks, tr("Non destructif"), tr("Aussi les notes, mots-clés, collections et piles. Tout s'annule.")),
            (Access::Full, tr("Tout"), tr("Aussi importer, déplacer, renommer, réécrire et mettre à la Corbeille, chaque fois avec ton accord.")),
        ] {
            if ui.radio(self.settings.agent_access == a, l).clicked() && self.settings.agent_access != a {
                self.settings.agent_access = a;
                self.keep_settings();
            }
            faint(ui, d);
        }
        if ui.link(RichText::new(tr("Voir l'activité des agents")).size(12.0)).clicked() {
            self.show_activity = true;
        }
        divider(ui);
        section(ui, tr("Agents installés"));
        let mut list = std::mem::take(&mut self.agent_rows);
        for r in &mut list {
            ui.horizontal(|ui| {
                ui.checkbox(&mut r.on, r.agent.name);
                let (t, c) = if r.was { (tr("connecté"), theme::accent()) } else { (tr("pas connecté"), theme::faint()) };
                ui.label(RichText::new(t).size(11.5).color(c));
            });
        }
        if list.is_empty() {
            faint(ui, tr("Aucun agent connu n'est installé sur cet ordinateur."));
        }
        ui.add_space(4.0);
        if ui.add_enabled(list.iter().any(|r| r.on != r.was), egui::Button::new(tr("Appliquer"))).clicked() {
            self.connect_agents(&list);
            list = rows();
        }
        self.agent_rows = list;
        divider(ui);
        section(ui, tr("Autre agent"));
        faint(ui, tr("Pour un agent absent de la liste : à coller dans ses réglages MCP."));
        if ui.button(tr("Copier la configuration")).clicked() {
            match connect::exe() {
                Ok(exe) => {
                    ui.ctx().copy_text(connect::snippet(&exe));
                    self.toast(tr("Configuration copiée."));
                }
                Err(e) => self.toast(e),
            }
        }
        divider(ui);
        section(ui, tr("Connexion"));
        match connect::exe() {
            Ok(p) => faint(ui, &tf!("Application : {chemin}", chemin = p.display())),
            Err(e) => drop(ui.label(RichText::new(e).color(theme::warn()))),
        }
        faint(ui, if self.agents.listener.is_some() { tr("Canal local ouvert : les agents connectés peuvent agir dans l'app.") } else { tr("Canal local fermé.") });
        faint(ui, tr("ShelfCraft n'envoie jamais tes photos sur le réseau. Un agent connecté peut transmettre à son service d'IA les aperçus et les métadonnées qu'il demande."));
    }

    pub fn connect_agents(&mut self, list: &[Row]) {
        let (mut done, mut failed) = (Vec::new(), Vec::new());
        for r in list.iter().filter(|r| r.on != r.was) {
            let res = if r.on { connect::exe().and_then(|exe| r.agent.connect(&exe)) } else { r.agent.disconnect() };
            match res {
                Ok(()) if r.on => done.push(r.agent.name),
                Ok(()) => {}
                Err(e) => failed.push(format!("{} : {e}", r.agent.name)),
            }
        }
        let mut text = Vec::new();
        if !done.is_empty() {
            text.push(tf!("Connecté : {agents}.\nRedémarre ces agents pour qu'ils voient ShelfCraft, puis demande-leur par exemple : « Trouve mes photos de coucher de soleil et mets-leur 4 étoiles ».", agents = done.join(", ")));
        }
        text.extend(failed);
        if text.is_empty() {
            self.toast(tr("Agents IA déconnectés."));
        } else {
            self.error(tr("Agents IA"), text.join("\n\n"));
        }
    }
}
