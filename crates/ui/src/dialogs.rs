//! Boîtes de dialogue et messages.

use crate::app::App;
use crate::settings::Page;
use crate::theme;
use crate::widgets::*;
use egui::{Align, Frame, Key, Layout, Margin, Modal, Modifiers, RichText, Stroke, Ui, vec2};
use shelfcraft_core::{ImportMode, OnPlug, PhotoId, tf, tn, tr};
use shelfcraft_engine::{Ask, Mounted, Request};
use std::time::Duration;

pub enum Dialog {
    Message { title: String, text: String },
    About,
    /// Proposition, au premier lancement, de connecter les agents installés.
    Agents,
    Settings(Page),
    RemoveSource(i64, String),
    Forget(Vec<PhotoId>),
    /// Un disque vient d'être branché ; que faire la prochaine fois.
    Plugged(Mounted, OnPlug),
    Imports,
    /// Un agent propose un import.
    AgentImport(Box<Ask>),
    QuitImport,
    Collection(Box<crate::collections::Draft>),
    /// Nom de l'espace de travail à enregistrer.
    SaveSpace(String),
    /// Ce rangement va être appliqué.
    Sort(std::sync::Arc<shelfcraft_engine::Sim>),
    UndoSort(crate::sort::UndoAsk),
    Operations(crate::sort::Journal),
    /// Nom d'un préréglage de cadre.
    FramePreset(crate::frames::Naming),
    /// Logos et noms des appareils.
    Logos,
    /// Écrire dans des photos.
    Rewrite(Box<crate::lots::RewriteView>),
    /// Ces doublons vont aller à la Corbeille.
    Trash(Box<shelfcraft_engine::TrashJob>),
    /// Un agent demande une action qui a besoin d'un accord.
    AgentAsk(Request),
}

impl App {
    pub fn show_dialogs(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.dialogs.pop() else { return };
        let frame = Frame::new().fill(theme::panel()).stroke(Stroke::new(1.0, theme::control_edge())).corner_radius(10.0).inner_margin(Margin::same(18));
        // La page des raccourcis reçoit toutes les touches.
        let (enter, esc) = if self.recording.is_some() { (false, false) } else { ctx.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::Enter), i.consume_key(Modifiers::NONE, Key::Escape))) };
        // Les dialogues ouverts pendant l'affichage passent au-dessus de celui-ci.
        let depth = self.dialogs.len();
        let max = ctx.content_rect().width() - 60.0;
        let width = match &d {
            Dialog::Settings(_) => max.min(760.0),
            Dialog::Collection(c) if matches!(c.content, shelfcraft_core::Content::Smart(_)) => max.min(640.0),
            Dialog::Sort(_) | Dialog::Operations(_) | Dialog::AgentAsk(Request::Sort(_)) | Dialog::Rewrite(_) | Dialog::Trash(_) => max.min(620.0),
            _ => max.min(430.0),
        };
        let mut close = esc;
        Modal::new(egui::Id::unique(("dialog", std::mem::discriminant(&d)))).frame(frame).show(ctx, |ui| {
            ui.set_width(width);
            let buttons = |ui: &mut Ui, f: &mut dyn FnMut(&mut Ui)| {
                ui.add_space(14.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| f(ui));
            };
            match &mut d {
                Dialog::Message { title, text } => {
                    ui.heading(title.as_str());
                    ui.label(text.as_str());
                    buttons(ui, &mut |ui| close |= primary(ui, tr("OK")) || enter);
                }
                Dialog::About => {
                    ui.horizontal(|ui| {
                        let brand = self.icons.brand(ui.ctx());
                        ui.image((brand, vec2(64.0, 64.0)));
                        ui.vertical(|ui| {
                            ui.heading("ShelfCraft");
                            faint(ui, &tf!("Version {v}", v = env!("CARGO_PKG_VERSION")));
                            faint(ui, "© 2026 mael_lczz · PolyForm Noncommercial 1.0.0");
                        });
                    });
                    ui.add_space(8.0);
                    ui.label(tr("Une bibliothèque de photos rapide et légère. Rien ne change dans tes fichiers sans que tu le demandes, et tout s'annule."));
                    ui.add_space(4.0);
                    faint(ui, tr("Ne contacte jamais Internet."));
                    buttons(ui, &mut |ui| close |= primary(ui, tr("Fermer")) || enter);
                }
                Dialog::Settings(page) => {
                    self.settings_body(ui, page);
                    buttons(ui, &mut |ui| close |= primary(ui, tr("Fermer")) || enter && !ui.ctx().text_edit_focused());
                }
                Dialog::Agents => {
                    ui.heading(tr("Utiliser ShelfCraft avec Claude ?"));
                    ui.label(tr("Un agent IA installé sur ce Mac peut chercher et noter tes photos dans ShelfCraft. Il ne peut ni déplacer, ni modifier, ni jeter un fichier sans ton accord. Rien n'est connecté sans ton accord."));
                    buttons(ui, &mut |ui| {
                        if primary(ui, tr("Choisir…")) || enter {
                            self.choose_agents();
                            close = true;
                        }
                        close |= ui.button(tr("Plus tard")).clicked();
                    });
                    if close {
                        self.agents_asked();
                    }
                }
                Dialog::RemoveSource(id, name) => {
                    ui.heading(tf!("Retirer « {dossier} » ?", dossier = name));
                    ui.label(tr("Le dossier et ses photos restent sur ton disque. Les notes sont gardées si tu l'ajoutes à nouveau, et ⌘Z annule."));
                    buttons(ui, &mut |ui| {
                        if primary(ui, tr("Retirer")) || enter {
                            self.engine.remove_source(*id);
                            self.look_at(shelfcraft_core::Scope::All);
                            close = true;
                        }
                        close |= ui.button(tr("Annuler")).clicked();
                    });
                }
                Dialog::Forget(ids) => {
                    ui.heading(tr("Oublier les photos manquantes ?"));
                    ui.label(tn!(ids.len(), "{n} photo n'est plus à l'endroit connu. Ses notes seront retirées du catalogue. Si elle a seulement été déplacée, préfère « Localiser le dossier ».", "{n} photos ne sont plus à l'endroit connu. Leurs notes seront retirées du catalogue. Si elles ont seulement été déplacées, préfère « Localiser le dossier »."));
                    buttons(ui, &mut |ui| {
                        if primary(ui, tr("Oublier")) || enter {
                            self.engine.forget_missing(ids);
                            close = true;
                        }
                        close |= ui.button(tr("Annuler")).clicked();
                    });
                }
                Dialog::Plugged(m, next) => {
                    let v = m.volume.clone();
                    ui.horizontal(|ui| {
                        self.icon(ui, if m.card { "sh-card" } else { "sh-drive" }, 20.0, theme::accent());
                        ui.heading(tf!("« {nom} » est branché.", nom = v.name));
                    });
                    ui.label(if m.card { tr("Cette carte vient d'un appareil photo. Tu peux copier ses photos et commencer à les trier tout de suite.") } else { tr("Tu peux suivre les photos de ce disque là où elles sont, ou les copier ailleurs.") });
                    section(ui, tr("Pour ce disque, à l'avenir"));
                    for (r, l) in [(OnPlug::Ask, tr("Toujours proposer")), (OnPlug::Index, tr("Indexer sur place")), (OnPlug::Ignore, tr("Ignorer ce volume"))] {
                        ui.radio_value(next, r, l);
                    }
                    let go = match next {
                        OnPlug::Ask => tr("Importer…"),
                        OnPlug::Index => tr("Indexer sur place"),
                        OnPlug::Ignore => tr("Ignorer"),
                    };
                    buttons(ui, &mut |ui| {
                        if primary(ui, go) || enter {
                            self.set_rule(&v, *next);
                            match next {
                                OnPlug::Ask => self.open_import(Some(&v.mount)),
                                OnPlug::Index => self.add_folders(std::slice::from_ref(&v.mount)),
                                OnPlug::Ignore => {}
                            }
                            close = true;
                        }
                        close |= ui.button(tr("Plus tard")).clicked();
                    });
                }
                Dialog::Imports => {
                    close |= self.imports_body(ui);
                    buttons(ui, &mut |ui| close |= primary(ui, tr("Fermer")) || enter);
                }
                Dialog::AgentImport(ask) => {
                    let (o, n) = (&ask.options, ask.items.len());
                    ui.heading(tr("Un agent IA propose un import"));
                    if o.mode == ImportMode::Copy {
                        let size = crate::import::size_text(ask.items.iter().map(|i| i.size).sum());
                        ui.label(tn!(n, "Copier {n} photo ({taille}) depuis « {nom} » ?", "Copier {n} photos ({taille}) depuis « {nom} » ?", taille = size, nom = ask.from()));
                        faint(ui, &tf!("Dans {dossier}", dossier = o.dest.display()));
                    } else {
                        ui.label(tf!("Suivre sur place les photos de « {nom} » ?", nom = ask.from()));
                        faint(ui, &ask.root.display().to_string());
                    }
                    for (on, t) in [
                        (!o.folders.is_empty(), tf!("Sous-dossiers : {modèle}", modèle = o.folders)),
                        (o.rename.is_some(), tf!("Copies renommées : {modèle}", modèle = o.rename.as_deref().unwrap_or_default())),
                        (!o.keywords.is_empty(), tf!("Mots-clés : {mots}", mots = o.keywords.join(", "))),
                    ] {
                        if on {
                            faint(ui, &t);
                        }
                    }
                    ui.add_space(4.0);
                    faint(ui, tr("Les originaux ne sont ni modifiés ni supprimés."));
                    // Entrée ne suffit pas : l'utilisateur est peut-être en train de trier.
                    let mut done = None;
                    buttons(ui, &mut |ui| {
                        if primary(ui, if o.mode == ImportMode::Copy { tr("Importer") } else { tr("Indexer sur place") }) {
                            done = Some(true);
                        }
                        if ui.button(tr("Refuser")).clicked() || esc {
                            done = Some(false);
                        }
                    });
                    match done {
                        Some(true) => {
                            self.launch_import((**ask).clone());
                            // Refusé par le moteur (destination disparue…) : l'agent doit le savoir.
                            self.engine.refuse_import();
                        }
                        Some(false) => self.engine.refuse_import(),
                        None => {}
                    }
                    close |= done.is_some();
                }
                Dialog::Collection(d) => close |= self.collection_body(ui, d, enter),
                Dialog::SaveSpace(name) => {
                    ui.heading(tr("Enregistrer l'espace de travail"));
                    faint(ui, tr("La place et la taille des panneaux. Le même nom remplace l'ancien."));
                    let e = ui.add(egui::TextEdit::singleline(name).id(egui::Id::unique("space-name")).hint_text(tr("Nom")).desired_width(f32::INFINITY));
                    if !e.has_focus() && !e.lost_focus() {
                        e.request_focus();
                    }
                    buttons(ui, &mut |ui| {
                        if (primary(ui, tr("Enregistrer")) || enter) && !name.trim().is_empty() {
                            self.save_space(name);
                            close = true;
                        }
                        close |= ui.button(tr("Annuler")).clicked();
                    });
                }
                Dialog::AgentAsk(Request::DropCollection(id)) => {
                    let name = self.engine.library().collection(*id).map(|c| c.name);
                    ui.heading(tr("Un agent IA demande ton accord"));
                    ui.label(tf!("Supprimer la collection « {nom} » ?", nom = name.as_deref().unwrap_or("?")));
                    faint(ui, tr("Les photos restent dans la bibliothèque, et ⌘Z annule."));
                    buttons(ui, &mut |ui| {
                        // Entrée ne suffit pas : l'utilisateur est peut-être en train de trier.
                        if primary(ui, tr("Supprimer")) {
                            self.engine.delete_collection(*id, true);
                            close = true;
                        }
                        close |= ui.button(tr("Refuser")).clicked();
                    });
                    close |= name.is_none();
                }
                Dialog::Sort(sim) => {
                    ui.heading(tr("Ranger ces photos ?"));
                    let label = self.sort_summary(ui, sim);
                    buttons(ui, &mut |ui| {
                        if primary(ui, &label) || enter {
                            self.launch_sort(sim.clone(), false);
                            close = true;
                        }
                        close |= ui.button(tr("Annuler")).clicked();
                    });
                }
                Dialog::AgentAsk(Request::Sort(sim)) => {
                    ui.heading(tr("Un agent IA demande ton accord"));
                    ui.label(tf!("Il propose ce rangement : « {nom} »", nom = sim.name));
                    let label = self.sort_summary(ui, sim);
                    // Entrée ne suffit pas : l'utilisateur est peut-être en train de trier.
                    let mut done = None;
                    buttons(ui, &mut |ui| {
                        if primary(ui, &label) {
                            done = Some(true);
                        }
                        if ui.button(tr("Refuser")).clicked() || esc {
                            done = Some(false);
                        }
                    });
                    if done == Some(true) {
                        self.launch_sort(sim.clone(), true);
                    }
                    if done.is_some() {
                        // Sans effet si le rangement a démarré.
                        self.engine.refuse_sort();
                        close = true;
                    }
                }
                // Passe par `UndoSort`.
                Dialog::AgentAsk(Request::UndoOperation(_)) => close = true,
                Dialog::UndoSort(u) => close |= self.undo_sort_body(ui, u, enter, esc),
                Dialog::Operations(j) => {
                    self.journal_body(ui, j);
                    buttons(ui, &mut |ui| close |= primary(ui, tr("Fermer")) || enter);
                }
                Dialog::AgentAsk(Request::Frames(job)) => {
                    ui.heading(tr("Un agent IA demande ton accord"));
                    let n = job.photos.len();
                    ui.label(tn!(n, "Créer {n} image encadrée avec « {nom} » ?", "Créer {n} images encadrées avec « {nom} » ?", nom = job.frame.name));
                    faint(ui, &tf!("Dans {dossier}", dossier = job.folder.display()));
                    faint(ui, tr("Ce sont de nouveaux fichiers. Tes photos ne changent pas."));
                    // Entrée ne suffit pas : l'utilisateur est peut-être en train de trier.
                    let mut done = None;
                    buttons(ui, &mut |ui| {
                        if primary(ui, &tn!(n, "Créer {n} image", "Créer {n} images")) {
                            done = Some(true);
                        }
                        if ui.button(tr("Refuser")).clicked() || esc {
                            done = Some(false);
                        }
                    });
                    if done == Some(true) {
                        self.launch_frames((**job).clone(), true);
                    }
                    if done.is_some() {
                        self.engine.refuse_frames();
                        close = true;
                    }
                }
                Dialog::Rewrite(r) => close |= self.rewrite_body(ui, r, enter),
                Dialog::Trash(job) => {
                    let label = self.trash_summary(ui, job);
                    buttons(ui, &mut |ui| {
                        if primary(ui, &label) || enter {
                            self.launch_trash((**job).clone(), false);
                            close = true;
                        }
                        close |= ui.button(tr("Annuler")).clicked();
                    });
                }
                Dialog::AgentAsk(r @ (Request::Rewrite(_) | Request::Trash(_))) => {
                    ui.heading(tr("Un agent IA demande ton accord"));
                    let label = match &*r {
                        Request::Rewrite(p) => self.rewrite_summary(ui, p),
                        Request::Trash(j) => self.trash_summary(ui, j),
                        _ => String::new(),
                    };
                    // Entrée ne suffit pas : l'utilisateur est peut-être en train de trier.
                    let mut done = None;
                    buttons(ui, &mut |ui| {
                        if primary(ui, &label) {
                            done = Some(true);
                        }
                        if ui.button(tr("Refuser")).clicked() || esc {
                            done = Some(false);
                        }
                    });
                    if done == Some(true) {
                        match &*r {
                            Request::Rewrite(p) => self.launch_rewrite(p, true),
                            Request::Trash(j) => self.launch_trash((**j).clone(), true),
                            _ => {}
                        }
                    }
                    if done.is_some() {
                        // Sans effet si l'opération a démarré.
                        self.engine.refuse_sort();
                        close = true;
                    }
                }
                Dialog::FramePreset(p) => close |= self.preset_body(ui, p, enter),
                Dialog::Logos => {
                    self.logos_body(ui);
                    buttons(ui, &mut |ui| close |= primary(ui, tr("Fermer")) || enter && !ui.ctx().text_edit_focused());
                }
                Dialog::QuitImport if self.engine.framing() => {
                    ui.heading(tr("Un export de cadres est en cours"));
                    ui.label(tr("Quitter l'arrête après les images en cours. Celles déjà écrites sont complètes."));
                    buttons(ui, &mut |ui| {
                        if primary(ui, tr("Continuer l'export")) || enter {
                            close = true;
                        }
                        if ui.button(tr("Arrêter et quitter")).clicked() {
                            self.leave = true;
                            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                            close = true;
                        }
                    });
                }
                Dialog::QuitImport if self.engine.sorting() => {
                    ui.heading(tr("Une opération est en cours"));
                    ui.label(tr("Quitter l'arrête entre deux photos. Ce qui est fait est complet, et le journal des opérations permet de l'annuler plus tard."));
                    buttons(ui, &mut |ui| {
                        if primary(ui, tr("Continuer##opération")) || enter {
                            close = true;
                        }
                        if ui.button(tr("Arrêter et quitter")).clicked() {
                            self.leave = true;
                            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                            close = true;
                        }
                    });
                }
                Dialog::QuitImport => {
                    ui.heading(tr("Un import est en cours"));
                    ui.label(tr("Quitter l'arrête. Les photos déjà copiées sont complètes, et les autres seront proposées la prochaine fois."));
                    buttons(ui, &mut |ui| {
                        if primary(ui, tr("Continuer l'import")) || enter {
                            close = true;
                        }
                        if ui.button(tr("Arrêter et quitter")).clicked() {
                            self.leave = true;
                            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                            close = true;
                        }
                    });
                }
            }
        });
        if close {
            self.recording = None;
        } else {
            self.dialogs.insert(depth, d);
        }
    }

    pub fn show_toast(&mut self, ctx: &egui::Context) {
        let Some((t, at)) = &self.toast else { return };
        // Le temps de lire : les longs messages restent plus longtemps.
        let time = Duration::from_millis(2200 + 25 * t.chars().count() as u64);
        let Some(left) = time.checked_sub(at.elapsed()) else {
            self.toast = None;
            return;
        };
        ctx.request_repaint_after(left);
        let max = (ctx.content_rect().width() - 80.0).min(760.0);
        egui::Area::new(egui::Id::unique(("toast", t))).order(egui::Order::Tooltip).interactable(false).anchor(egui::Align2::CENTER_BOTTOM, vec2(0.0, if self.settings.filmstrip && !self.full { -140.0 } else { -50.0 })).show(ctx, |ui| {
            Frame::new().fill(theme::control()).corner_radius(6.0).inner_margin(Margin::symmetric(14, 8)).stroke(Stroke::new(1.0, theme::outline())).show(ui, |ui| {
                let w = ui.painter().layout_no_wrap(t.clone(), egui::TextStyle::Body.resolve(ui.style()), theme::text()).size().x;
                ui.set_max_width(w.min(max).ceil() + 1.0);
                ui.label(RichText::new(t.as_str()).color(theme::text()));
            });
        });
    }
}
