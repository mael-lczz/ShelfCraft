//! Première ouverture, et aide-mémoire des raccourcis.

use crate::app::App;
use crate::commands::{self, Cmd};
use crate::dialogs::Dialog;
use crate::theme;
use crate::widgets::*;
use egui::{Align, Align2, Layout, Rect, ScrollArea, Sense, Ui, pos2, vec2};
use shelfcraft_core::{Flag, Label, tr};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Look,
    Folder,
    Keys,
    Agents,
}

pub struct Welcome {
    steps: Vec<Step>,
    at: usize,
}

/// Une ligne : ce que ça fait, et les touches.
type Line = (String, String);

/// Touches de plusieurs commandes à la suite ; celles qui n'en ont plus sont passées.
fn keys(list: &[Cmd]) -> String {
    list.iter().map(commands::shortcut_text).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("  ")
}

fn stars() -> Vec<Cmd> {
    (0..=5).map(Cmd::Rating).collect()
}
fn colors() -> Vec<Cmd> {
    Label::ALL.into_iter().map(|l| Cmd::Label(Some(l))).collect()
}

/// L'essentiel, pour l'accueil.
fn essentials() -> Vec<Line> {
    vec![
        (tr("Retenir, rejeter, retirer le drapeau").into(), keys(&[Cmd::Flag(Flag::Pick), Cmd::Flag(Flag::Reject), Cmd::Flag(Flag::None)])),
        (tr("Étoiles").into(), keys(&stars())),
        (tr("Couleurs").into(), keys(&colors())),
        (tr("Photo précédente ou suivante").into(), "←  →".into()),
        (tr("Grille, loupe, plein écran").into(), keys(&[Cmd::Grid, Cmd::Loupe, Cmd::FullScreen])),
        (tr("Comparer deux photos, ou plusieurs").into(), keys(&[Cmd::Compare, Cmd::Survey])),
        (tr("Annuler, rétablir").into(), keys(&[Cmd::Undo, Cmd::Redo])),
        (tr("Tous les raccourcis").into(), keys(&[Cmd::Cheat])),
    ]
}

/// Tout l'aide-mémoire, en trois colonnes. Il suit les raccourcis modifiés.
pub fn sheet() -> [Vec<(&'static str, Vec<Line>)>; 3] {
    let one = |c: Cmd| (commands::label(&c).trim_end_matches('…').to_string(), commands::shortcut_text(&c));
    let all = |l: &[Cmd]| l.iter().cloned().map(one).collect::<Vec<_>>();
    let said = |t: &str, k: &str| (t.to_string(), k.to_string());
    let mut sort = all(&[Cmd::Flag(Flag::Pick), Cmd::Flag(Flag::Reject), Cmd::Flag(Flag::None)]);
    sort.extend([(tr("Étoiles").into(), keys(&stars())), (tr("Couleurs").into(), keys(&colors()))]);
    sort.extend(all(&[Cmd::RotateLeft, Cmd::RotateRight, Cmd::Keywords, Cmd::Quick]));
    sort.push(said(tr("Avance automatique"), tr("Verr. Maj")));
    let go = vec![
        said(tr("Photo précédente ou suivante"), "←  →"),
        said(tr("Première, dernière"), tr("Début, Fin")),
        said(tr("Ouvrir la photo, puis zoomer"), tr("Espace##touche")),
        said(tr("Étendre la sélection"), "⇧ ←  ⇧ →"),
        said(tr("Zoom libre"), tr("Pincement")),
        said(tr("Masquer les panneaux"), "Tab"),
        said(tr("Revenir à la grille"), tr("Échap")),
    ];
    let view = all(&[Cmd::Grid, Cmd::Loupe, Cmd::Compare, Cmd::Survey, Cmd::FullScreen, Cmd::Zoom, Cmd::Bigger, Cmd::Smaller, Cmd::Overlays, Cmd::FilterBar, Cmd::Filmstrip, Cmd::LeftPanel, Cmd::RightPanel]);
    let edit = all(&[Cmd::Undo, Cmd::Redo, Cmd::SelectAll, Cmd::Deselect, Cmd::Search]);
    let files = all(&[Cmd::Import, Cmd::AddFolder, Cmd::SortFiles, Cmd::MoveTo, Cmd::RenameFiles, Cmd::Duplicates, Cmd::SaveMetadata, Cmd::Reveal, Cmd::Frames, Cmd::ExportFrames]);
    let group = all(&[Cmd::NewCollection, Cmd::Stack, Cmd::Unstack, Cmd::StackToggle, Cmd::StackCover]);
    let app = all(&[Cmd::Cheat, Cmd::Settings, Cmd::Quit]);
    let mut out = [vec![(tr("Trier"), sort), (tr("Parcourir"), go)], vec![(tr("Affichage"), view), (tr("Édition"), edit)], vec![(tr("Fichiers"), files), (tr("Collections et piles"), group), ("ShelfCraft", app)]];
    // Une commande dont on a retiré le raccourci n'a rien à faire ici.
    out.iter_mut().flatten().for_each(|g| g.1.retain(|l| !l.1.is_empty()));
    out
}

fn lines(ui: &mut Ui, list: &[Line]) {
    for (name, keys) in list {
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 21.0), Sense::hover());
        let g = ui.painter().layout_no_wrap(keys.clone(), theme::semibold(12.5), theme::accent());
        let cut = r.max.x - g.size().x;
        ui.painter().galley(pos2(cut, r.center().y - g.size().y / 2.0), g, theme::accent());
        text_in(ui, Rect::from_min_max(r.min, pos2(cut - 8.0, r.max.y)), name, 12.5, theme::text(), Align2::LEFT_CENTER);
        let said = format!("{name} : {keys}");
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &said));
    }
}

impl App {
    /// Au lancement : l'accueil, une seule fois, et jamais à qui se sert déjà de l'app.
    pub fn first_open(&mut self) {
        if self.settings.welcomed {
            return;
        }
        let used = self.settings.agents_asked || !self.engine.library().sources.is_empty();
        if used { self.end_welcome() } else { self.open_welcome() }
    }

    pub fn open_welcome(&mut self) {
        self.agent_rows = crate::agents::rows();
        let mut steps = vec![Step::Look, Step::Folder, Step::Keys];
        if !self.agent_rows.is_empty() && shelfcraft_mcp::connect::exe().is_ok() {
            steps.push(Step::Agents);
        }
        self.dialogs.push(Dialog::Welcome(Welcome { steps, at: 0 }));
    }

    /// Passé ou fini : ni l'accueil ni la question sur les agents ne reviennent d'eux-mêmes.
    pub fn end_welcome(&mut self) {
        (self.settings.welcomed, self.settings.agents_asked) = (true, true);
        let _ = self.settings.save();
    }

    /// `true` : fermer.
    pub fn welcome_body(&mut self, ui: &mut Ui, w: &mut Welcome, enter: bool) -> bool {
        let step = w.steps[w.at];
        ui.horizontal(|ui| {
            let brand = self.icons.brand(ui.ctx());
            ui.image((brand, vec2(40.0, 40.0)));
            ui.vertical(|ui| {
                ui.heading(match step {
                    Step::Look => tr("Bienvenue dans ShelfCraft"),
                    Step::Folder => tr("Tes photos restent où elles sont"),
                    Step::Keys => tr("Trie au clavier"),
                    Step::Agents => tr("Utiliser ShelfCraft avec Claude ?"),
                });
                faint(ui, match step {
                    Step::Look => tr("Trier ses photos très vite, là où elles sont."),
                    Step::Folder => tr("ShelfCraft lit tes dossiers sans rien copier ni déplacer."),
                    Step::Keys => tr("Ce sont les raccourcis de Lightroom, et tous se changent."),
                    Step::Agents => tr("Facultatif, et modifiable plus tard dans les préférences."),
                });
            });
        });
        ui.add_space(10.0);
        // Même hauteur à chaque étape : les boutons ne bougent pas sous la souris.
        let top = ui.cursor().min.y;
        match step {
            Step::Look => {
                section(ui, "Langue · Language");
                self.lang_row(ui);
                section(ui, tr("Thème"));
                self.theme_row(ui);
                section(ui, tr("Mises à jour"));
                self.updates_box(ui);
            }
            Step::Folder => self.welcome_folder(ui),
            Step::Keys => drop(ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                lines(ui, &essentials());
            })),
            Step::Agents => {
                ui.label(tr("Un agent IA installé sur ce Mac peut chercher et noter tes photos dans ShelfCraft. Il ne peut ni déplacer, ni modifier, ni jeter un fichier sans ton accord. Rien n'est connecté sans ton accord."));
                ui.add_space(4.0);
                for r in &mut self.agent_rows {
                    ui.checkbox(&mut r.on, r.agent.name);
                }
            }
        }
        ui.add_space((206.0 - (ui.cursor().min.y - top)).max(0.0));
        let last = w.at + 1 == w.steps.len();
        let mut close = false;
        ui.horizontal(|ui| {
            for k in 0..w.steps.len() {
                let (r, _) = ui.allocate_exact_size(vec2(9.0, 9.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 3.5, if k == w.at { theme::accent() } else { theme::control_edge() });
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if primary(ui, if last { tr("Commencer") } else { tr("Suivant") }) || enter {
                    if last {
                        self.end_welcome();
                        let list = std::mem::take(&mut self.agent_rows);
                        if step == Step::Agents && list.iter().any(|r| r.on != r.was) {
                            self.connect_agents(&list);
                        }
                        close = true;
                    } else {
                        w.at += 1;
                    }
                }
                if w.at > 0 && !close && ui.button(tr("Retour")).clicked() {
                    w.at -= 1;
                }
                if !last && ui.button(tr("Passer")).clicked() {
                    self.end_welcome();
                    close = true;
                }
            });
        });
        close
    }

    fn welcome_folder(&mut self, ui: &mut Ui) {
        ui.label(tr("Choisis un dossier de photos, sur ce Mac ou sur un disque externe. Ses sous-dossiers sont lus aussi."));
        ui.add_space(6.0);
        let list: Vec<String> = {
            let lib = self.engine.library();
            lib.sources.iter().filter(|s| s.active).map(|s| lib.resolve(&s.volume, &s.path).map_or_else(|| s.path.clone(), |p| p.display().to_string())).collect()
        };
        for p in list.iter().rev().take(3) {
            ui.horizontal(|ui| {
                self.icon(ui, "sc-check", 14.0, theme::accent());
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
                text_in(ui, r, p, 12.5, theme::text(), Align2::LEFT_CENTER);
                resp.on_hover_text(p);
            });
        }
        if ui.button(if list.is_empty() { tr("Choisir un dossier…") } else { tr("Ajouter un autre dossier…") }).clicked() {
            self.add_folder();
        }
        ui.add_space(4.0);
        faint(ui, tr("Pour copier une carte mémoire, branche-la : ShelfCraft proposera l'import."));
    }

    /// `true` : fermer.
    pub fn cheat_body(&mut self, ui: &mut Ui, seen: bool) -> bool {
        ui.heading(tr("Raccourcis clavier"));
        ui.add_space(4.0);
        let h = (ui.ctx().content_rect().height() - 170.0).clamp(240.0, 560.0);
        ScrollArea::vertical().id_salt("cheat").max_height(h).min_scrolled_height(h).auto_shrink([false, true]).show(ui, |ui| {
            let gap = 28.0;
            let w = (ui.available_width() - 2.0 * gap - 10.0) / 3.0;
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for col in sheet() {
                    ui.vertical(|ui| {
                        ui.set_width(w);
                        ui.spacing_mut().item_spacing.y = 1.0;
                        for (title, list) in col.iter().filter(|g| !g.1.is_empty()) {
                            section(ui, title);
                            lines(ui, list);
                            ui.add_space(8.0);
                        }
                    });
                }
            });
        });
        let mut close = false;
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            close |= primary(ui, tr("Fermer"));
            if ui.button(tr("Modifier les raccourcis…")).clicked() {
                self.open_settings(crate::settings::Page::Keys);
                close = true;
            }
        });
        // La même touche ouvre et ferme ; pas deux fois pour une seule frappe.
        close | seen & ui.input(|i| {
            i.events.iter().any(|e| matches!(e, egui::Event::Key { key, physical_key, pressed: true, modifiers, .. } if commands::shortcut(&Cmd::Cheat).is_some_and(|s| commands::hit(&s, *key, *physical_key, *modifiers))))
        })
    }
}
