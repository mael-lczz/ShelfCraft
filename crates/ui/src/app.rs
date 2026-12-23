//! L'application : état, boucle, commandes.

use crate::commands::{self, Cmd, MenuState};
use crate::docks::{Layout, Pane};
use crate::dialogs::Dialog;
use crate::icons::Icons;
use crate::loupe::Zoom;
use crate::settings::Page;
use crate::textures::Textures;
use crate::theme;
use egui::{Context, Event, Key};
use crate::compute::{self, Answer, Ask, Look, Shown, Worker};
use shelfcraft_core::ids::IdMap;
use shelfcraft_core::*;
use shelfcraft_engine::{Engine, Loaded, OpenError, Options};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// Vue centrale.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Mode {
    #[default]
    Grid,
    Loupe,
    Compare,
    Survey,
    /// Aperçu du cadre.
    Frames,
}

/// Tab masque les panneaux, comme dans Lightroom, au lieu de promener le focus.
#[derive(Default)]
struct TabKey {
    /// Aucune fenêtre n'est ouverte par-dessus : la touche est à nous.
    free: AtomicBool,
    pressed: AtomicBool,
}

struct TabPlugin(Arc<TabKey>);

impl egui::Plugin for TabPlugin {
    fn debug_name(&self) -> &'static str {
        "tab"
    }
    fn input_hook(&mut self, ctx: &Context, raw: &mut egui::RawInput) {
        if !self.0.free.load(Relaxed) || ctx.text_edit_focused() {
            return;
        }
        raw.events.retain(|e| match e {
            Event::Key { key: Key::Tab, modifiers: m, pressed, repeat, .. } if !m.command && !m.ctrl && !m.alt => {
                if *pressed && !*repeat {
                    self.0.pressed.store(true, Relaxed);
                }
                false
            }
            _ => true,
        });
    }
}

/// Ce que les panneaux et les listes affichent, recalculé quand la bibliothèque change.
#[derive(Default)]
pub struct Facets {
    /// Photos par dossier, sous-dossiers compris.
    pub folders: HashMap<FolderId, usize>,
    pub total: usize,
    pub missing: usize,
    pub recent: usize,
    pub imports: HashMap<i64, usize>,
    pub unsaved: usize,
    /// Pas encore indexées, et qui pourraient l'être.
    pub unready: usize,
    /// Notes faites pendant que le disque était débranché.
    pub waiting: usize,
    pub cameras: BTreeMap<Arc<str>, usize>,
    pub lenses: BTreeMap<Arc<str>, usize>,
    pub kinds: BTreeMap<&'static str, (Kind, usize)>,
    pub keywords: BTreeMap<String, usize>,
    pub days: Option<(i64, i64)>,
    rev: u64,
    at: Option<Instant>,
}

pub struct App {
    pub engine: Arc<Engine>,
    pub settings: Settings,
    pub icons: Icons,
    pub textures: Textures,

    // Ce qui est affiché.
    pub scope: Scope,
    pub filter: Filter,
    /// Dates en cours de saisie dans la barre de filtres.
    pub dates: [String; 2],
    pub photos: Vec<PhotoId>,
    pub place: IdMap<usize>,
    pub worker: Worker,
    /// Au-delà de ce nombre de photos, les calculs se font à côté.
    pub big: usize,
    view_key: u64,
    /// Mots-clés de la sélection, et ce dont ils dépendent.
    pub words: crate::panels::Words,
    /// Défilement de la grille : place précédente, et lignes par image, lissées.
    pub drift: (f32, f32),
    pub told_restore: bool,
    /// Un gros changement de notes est en cours, à côté.
    heavy: Arc<AtomicBool>,
    view_rev: u64,
    view_at: Option<Instant>,
    view_cost: Duration,
    /// Recalculer tout de suite, sans attendre.
    pub stale: bool,
    pub facets: Facets,
    pub closed: HashSet<String>,

    // Sélection. `active` en fait toujours partie, ou il n'y en a pas.
    pub active: Option<PhotoId>,
    pub selected: BTreeSet<PhotoId>,
    pub anchor: Option<PhotoId>,
    /// Sens du dernier déplacement, pour précharger du bon côté.
    pub heading: isize,
    /// La photo active doit être visible dans la grille, la pellicule.
    pub reveal: [bool; 2],
    pub columns: usize,
    pub rows: usize,

    pub mode: Mode,
    pub full: bool,
    pub zoom: Zoom,
    pub compare: crate::views::Compare,

    pub layout: Layout,
    /// Panneaux à montrer dès que la disposition est disponible.
    pub show_panes: Vec<Pane>,
    /// Photos de chaque collection ; les dynamiques se comptent une par image d'écran.
    pub counts: HashMap<CollectionId, usize>,
    counting: Vec<CollectionId>,
    /// Où revenir quand la recherche globale se termine.
    pub search_from: Option<Scope>,
    tab: Arc<TabKey>,

    // Demandes d'images de cette image d'écran.
    pub want_thumbs: Vec<PhotoId>,
    pub want_large: Vec<(PhotoId, u32)>,
    pub visible: HashSet<PhotoId>,
    asked: (Vec<(PhotoId, u32)>, Vec<PhotoId>),
    asked_at: Instant,

    pub keyword: String,
    /// Suggestion choisie aux flèches.
    pub keyword_pick: usize,
    pub focus_keyword: bool,
    pub focus_search: bool,
    pub recording: Option<Cmd>,
    pub keys_query: String,
    pub agents: crate::agents::Agents,
    pub activity: crate::activity::Activity,
    pub updates: crate::update::Updates,
    /// « Faire confiance » est coché dans la demande affichée.
    pub trust: bool,
    /// Fermer les préférences et montrer le panneau d'activité.
    pub show_activity: bool,
    /// Vue à ouvrir dès que la liste demandée par un agent est affichée.
    pub next: Option<Cmd>,
    pub agent_rows: Vec<crate::agents::Row>,
    pub dialogs: Vec<Dialog>,
    /// Fenêtre d'import ; elle remplace la bibliothèque tant qu'elle est ouverte.
    pub import: Option<crate::import::ImportView>,
    pub import_phase: Option<shelfcraft_engine::Phase>,
    /// Fenêtre de rangement, à la place de la bibliothèque elle aussi.
    pub sort: Option<crate::sort::SortView>,
    pub sort_phase: Option<shelfcraft_engine::Phase>,
    pub frames: crate::frames::Desk,
    /// Vue des doublons, à la place de la bibliothèque.
    pub twins: Option<crate::lots::Twins>,
    /// Règles à simuler quand l'import en cours sera fini.
    pub after_import: Option<String>,
    /// Montrer les photos de l'import dès la première.
    pub follow_import: bool,
    /// Disque qui vient d'être branché.
    pub banner: Option<shelfcraft_engine::Mounted>,
    pub toast: Option<(String, Instant)>,
    pub hist_rev: u64,
    tips: (Option<String>, Option<String>),
    title_sent: String,
    quitting: bool,
    /// Quitter malgré l'import en cours.
    pub leave: bool,
    /// Événements à rejouer dans egui (menu natif quand un champ a le focus).
    inject: Vec<Event>,
    /// Barre de menus dans la fenêtre (Windows, Linux, tests).
    pub window_menu: bool,
    /// Préparation de la dernière image, en secondes.
    pub last_dt: f32,
    #[cfg(target_os = "macos")]
    native: Option<crate::mac::NativeMenu>,
}

pub struct Start {
    pub platform: Arc<dyn Platform>,
    /// Dossiers à ajouter.
    pub folders: Vec<PathBuf>,
    pub native_menu: bool,
    /// Rend la fenêtre Display P3 ; appelée à chaque image.
    pub wide: Option<fn() -> bool>,
}

/// L'app, ou une page d'explication si le catalogue ne peut pas s'ouvrir.
pub fn start(cc: &eframe::CreationContext<'_>, s: Start) -> Box<dyn eframe::App> {
    let platform = s.platform.clone();
    match App::new(&cc.egui_ctx, cc.wgpu_render_state.clone(), s) {
        Ok(mut a) => {
            a.first_open();
            a.start_agents();
            a.updates.armed = true;
            Box::new(a)
        }
        Err(e) => Box::new(Blocked(e, crate::care::Rescue::new(platform))),
    }
}

impl App {
    pub fn new(ctx: &Context, gpu: Option<eframe::egui_wgpu::RenderState>, s: Start) -> Result<App, OpenError> {
        theme::install(ctx);
        ctx.add_plugin(crate::docks::NameSplitters);
        let tab = Arc::new(TabKey::default());
        ctx.add_plugin(TabPlugin(tab.clone()));
        // Les flèches et Tab ne promènent pas le focus : elles parcourent les photos.
        let settings = Settings::load();
        i18n::set_ui(settings.ui_lang());
        theme::use_wide(ctx, s.platform.wide_color() && s.wide.is_some());
        theme::choose(ctx, settings.theme);
        commands::set_custom(&settings.shortcuts);
        let c = ctx.clone();
        let engine = Arc::new(Engine::open(s.platform, Options::from(&settings), move || c.request_repaint())?);
        engine.can_confirm(true);
        let worker = Worker::start(&engine, ctx);
        for f in &s.folders {
            let _ = engine.add_source(f, false);
        }
        WIDE.set(s.wide);
        let mut app = App {
            textures: Textures::new(ctx, gpu),
            engine,
            settings,
            icons: Icons::default(),
            scope: Scope::All,
            filter: Filter::default(),
            dates: Default::default(),
            photos: Vec::new(),
            place: IdMap::default(),
            worker,
            big: compute::BIG,
            view_key: 0,
            words: Default::default(),
            drift: (0.0, 0.0),
            told_restore: false,
            heavy: Default::default(),
            view_rev: 0,
            view_at: None,
            view_cost: Duration::ZERO,
            stale: true,
            facets: Facets::default(),
            closed: HashSet::new(),
            active: None,
            selected: BTreeSet::new(),
            anchor: None,
            heading: 1,
            reveal: [true; 2],
            columns: 1,
            rows: 1,
            mode: Mode::Grid,
            full: false,
            zoom: Zoom::default(),
            compare: Default::default(),
            layout: Layout::default(),
            show_panes: Vec::new(),
            counts: HashMap::new(),
            counting: Vec::new(),
            search_from: None,
            tab,
            want_thumbs: Vec::new(),
            want_large: Vec::new(),
            visible: HashSet::new(),
            asked: Default::default(),
            asked_at: Instant::now(),
            keyword: String::new(),
            keyword_pick: 0,
            focus_keyword: false,
            focus_search: false,
            recording: None,
            keys_query: String::new(),
            agents: Default::default(),
            activity: Default::default(),
            updates: Default::default(),
            trust: false,
            show_activity: false,
            next: None,
            agent_rows: Vec::new(),
            dialogs: Vec::new(),
            import: None,
            import_phase: None,
            sort: None,
            sort_phase: None,
            frames: Default::default(),
            twins: None,
            after_import: None,
            follow_import: false,
            banner: None,
            toast: None,
            hist_rev: 0,
            tips: (None, None),
            title_sent: String::new(),
            quitting: false,
            leave: false,
            inject: Vec::new(),
            window_menu: !s.native_menu || !cfg!(target_os = "macos"),
            last_dt: 0.0,
            #[cfg(target_os = "macos")]
            native: s.native_menu.then(|| crate::mac::NativeMenu::new(ctx)),
        };
        app.load_layout();
        // Une recherche de doublons interrompue par la fermeture reprend où elle en était.
        if app.settings.duplicates_running {
            app.search_twins(None);
        }
        Ok(app)
    }

    pub fn toast(&mut self, t: impl Into<String>) {
        self.toast = Some((t.into(), Instant::now()));
    }
    pub fn error(&mut self, title: &str, text: impl Into<String>) {
        self.dialogs.push(Dialog::Message { title: title.into(), text: text.into() });
    }
    pub fn keep_settings(&mut self) {
        self.engine.configure(Options::from(&self.settings));
        if let Err(e) = self.settings.save() {
            self.error(tr("Enregistrement impossible"), e);
        }
    }
    pub fn set_ui_lang(&mut self, lang: Option<Lang>) {
        self.settings.lang = lang;
        i18n::set_ui(self.settings.ui_lang());
        self.keep_settings();
    }

    // --- Vue -------------------------------------------------------------------------------------

    /// Tient à jour la liste affichée et les compteurs. Pendant l'indexation, pas plus de quelques fois
    /// par seconde ; dans une grosse bibliothèque, le calcul se fait à côté.
    fn refresh(&mut self, ctx: &Context) {
        for a in self.worker.answers() {
            match a {
                Answer::View(v) => self.show_view(v),
                Answer::Facets(f) => self.facets = f,
                Answer::Counts(c) => self.counts = c,
                Answer::Words(key, list, n) => self.words.set(key, list, n),
            }
        }
        // Des milliers de notes se posent à côté : relire toute la bibliothèque en même temps ferait
        // attendre l'écran. La liste suit dès que c'est fini.
        if self.heavy.load(Relaxed) {
            return ctx.request_repaint_after(Duration::from_millis(30));
        }
        let engine = self.engine.clone();
        let lib = engine.library();
        let (rev, big) = (lib.rev, lib.len() > self.big);
        if self.stale || rev != self.view_rev {
            let wait = Duration::from_millis(150).max(self.view_cost * 12);
            if !self.stale && self.view_at.is_some_and(|t| t.elapsed() < wait) {
                ctx.request_repaint_after(wait);
            } else if !self.worker.waiting[0] {
                if let Scope::Collection(id) = self.scope
                    && lib.collection(id).is_none()
                {
                    self.scope = Scope::All;
                }
                self.view_key += 1;
                let look = Look { scope: self.scope.clone(), filter: self.filter.clone(), sort: self.settings.sort, pairs: self.settings.pairs };
                if big {
                    self.worker.ask(Ask::View(self.view_key, look));
                    (self.view_rev, self.view_at) = (rev, Some(Instant::now()));
                } else {
                    let v = compute::view(&lib, self.view_key, &look).placed();
                    self.show_view(v);
                }
                self.stale = false;
            }
        }
        let albums: Vec<(CollectionId, bool)> = lib.collections.values().map(|c| (c.id, c.content == Content::Album)).chain([(QUICK, true)]).collect();
        // Les calculs qui suivent la reprennent eux-mêmes, par paquets : la tenir en plus bloquerait tout.
        drop(lib);
        let f = &self.facets;
        let wait = Duration::from_millis(400).max(self.view_cost * 40);
        if (f.at.is_none() || f.rev != rev) && !self.worker.waiting[1] {
            if f.at.is_some_and(|t| t.elapsed() < wait) {
                ctx.request_repaint_after(wait);
            } else if big {
                self.worker.ask(Ask::Facets);
                self.worker.ask(Ask::Counts);
            } else {
                self.facets = facets(&engine);
                self.counting = albums.iter().map(|a| a.0).collect();
                self.counts.retain(|id, _| albums.iter().any(|a| a.0 == *id));
            }
        }
        // Les albums tout de suite ; un seul calcul plus long par image.
        while let Some(id) = self.counting.pop() {
            let Some(n) = compute::count(&engine, id) else { continue };
            self.counts.insert(id, n);
            if albums.contains(&(id, false)) {
                ctx.request_repaint();
                break;
            }
        }
    }

    /// Affiche une liste calculée. Ce qui n'y est plus quitte la sélection.
    fn show_view(&mut self, v: Shown) {
        if v.key != self.view_key {
            return;
        }
        let old = self.active.and_then(|a| self.place.get(&a)).copied();
        // Une note ne change souvent rien à la liste : la sélection n'a pas à être revue.
        let same = v.photos == self.photos;
        (self.photos, self.place, self.view_cost, self.view_rev) = (v.photos, v.place, v.cost, v.rev);
        self.view_at = Some(Instant::now());
        let place = &self.place;
        if !same {
            self.selected.retain(|i| place.contains_key(i));
        }
        if self.active.is_none_or(|a| !place.contains_key(&a)) {
            // La photo active vient de sortir du filtre : la suivante prend sa place.
            let next = old.and_then(|k| self.photos.get(k.min(self.photos.len().saturating_sub(1)))).or(self.photos.first()).copied();
            let keep = next.filter(|_| self.selected.is_empty()).or_else(|| self.selected.first().copied()).or(next);
            self.active = keep;
            self.anchor = keep;
            self.selected.extend(keep);
            self.reveal = [true; 2];
        }
    }

    /// Fait un gros changement de notes sans arrêter l'affichage.
    pub fn beside(&mut self, ctx: &Context, f: impl FnOnce(&Engine) + Send + 'static) {
        let (e, busy, ctx) = (self.engine.clone(), self.heavy.clone(), ctx.clone());
        busy.store(true, Relaxed);
        let r = std::thread::Builder::new().name("notes".into()).spawn(move || {
            /// Même après une panique, l'affichage reprend.
            struct Done(Arc<AtomicBool>, Context);
            impl Drop for Done {
                fn drop(&mut self) {
                    self.0.store(false, Relaxed);
                    self.1.request_repaint();
                }
            }
            let _done = Done(busy, ctx);
            f(&e);
        });
        if r.is_err() {
            self.heavy.store(false, Relaxed);
        }
    }

    /// La liste affichée n'est pas encore celle demandée.
    pub fn view_pending(&self) -> bool {
        self.stale || self.worker.waiting[0] || self.heavy.load(Relaxed)
    }

    /// Change la portée ou les filtres.
    pub fn look_at(&mut self, scope: Scope) {
        if self.scope != scope {
            self.scope = scope;
            self.stale = true;
            self.reveal = [true; 2];
        }
    }

    // --- Sélection -------------------------------------------------------------------------------

    pub fn select_only(&mut self, id: PhotoId) {
        self.active = Some(id);
        self.anchor = Some(id);
        self.selected = BTreeSet::from([id]);
    }

    /// Clic dans la grille ou la pellicule.
    pub fn click(&mut self, id: PhotoId, m: egui::Modifiers) {
        if self.mode == Mode::Compare {
            return self.set_candidate(id);
        }
        if self.mode == Mode::Survey && !m.shift && !m.command && self.selected.contains(&id) {
            self.active = Some(id);
            return;
        }
        if m.shift {
            self.extend_to(id);
        } else if m.command {
            if !self.selected.remove(&id) {
                self.selected.insert(id);
                self.active = Some(id);
            } else if self.active == Some(id) {
                self.active = self.selected.first().copied();
            }
            self.anchor = Some(id);
        } else {
            self.select_only(id);
        }
    }

    fn extend_to(&mut self, id: PhotoId) {
        let from = self.anchor.and_then(|a| self.place.get(&a)).copied();
        let (Some(a), Some(b)) = (from, self.place.get(&id).copied()) else { return self.select_only(id) };
        self.selected = self.photos[a.min(b)..=a.max(b)].iter().copied().collect();
        self.active = Some(id);
    }

    /// Va à la photo numéro `k`.
    pub fn go(&mut self, k: usize, extend: bool) {
        let Some(id) = self.photos.get(k.min(self.photos.len().saturating_sub(1))).copied() else { return };
        if self.mode == Mode::Compare {
            return self.set_candidate(id);
        }
        self.heading = if self.active_place().is_some_and(|a| k < a) { -1 } else { 1 };
        if extend && self.mode == Mode::Grid { self.extend_to(id) } else { self.select_only(id) }
        self.reveal = [true; 2];
    }
    pub fn step(&mut self, by: isize, extend: bool) {
        match self.mode {
            Mode::Compare => return self.next_candidate(by),
            Mode::Survey => return self.survey_step(by),
            _ => {}
        }
        if let Some(k) = self.active_place() {
            let n = self.photos.len() as isize;
            let to = k as isize + by;
            // En bas de la grille, une flèche vers le bas sans ligne dessous ne change rien.
            if by.abs() > 1 && !(0..n).contains(&to) {
                return;
            }
            self.go(to.clamp(0, n - 1) as usize, extend);
        } else if !self.photos.is_empty() {
            self.go(0, false);
        }
    }
    pub fn active_place(&self) -> Option<usize> {
        self.place.get(&self.active?).copied()
    }
    /// Photos que l'on note : celle qui est active quand plusieurs sont regardées ensemble.
    pub fn targets(&self) -> Vec<PhotoId> {
        if matches!(self.mode, Mode::Compare | Mode::Survey) { self.active.into_iter().collect() } else { self.chosen() }
    }
    /// Photos choisies, dans l'ordre affiché.
    pub fn chosen(&self) -> Vec<PhotoId> {
        let mut v: Vec<PhotoId> = self.selected.iter().copied().collect();
        v.sort_by_key(|i| self.place.get(i));
        v
    }

    // --- Commandes -------------------------------------------------------------------------------

    pub fn run(&mut self, ctx: &Context, cmd: Cmd) {
        match cmd {
            Cmd::AddFolder => self.add_folder(),
            Cmd::Import => {
                self.set_full(ctx, false);
                self.open_import(None);
            }
            Cmd::Imports => self.dialogs.push(Dialog::Imports),
            Cmd::SortFiles => {
                self.set_full(ctx, false);
                self.open_sort(None, None);
            }
            Cmd::MoveTo => {
                self.set_full(ctx, false);
                self.move_to(None);
            }
            Cmd::RenameFiles => {
                self.set_full(ctx, false);
                self.rename_files();
            }
            Cmd::RotateFiles => {
                self.set_full(ctx, false);
                self.open_rewrite(shelfcraft_engine::What::Rotate(shelfcraft_engine::Turn::Right));
            }
            Cmd::EmbedNotes => {
                self.set_full(ctx, false);
                let kinds = self.settings.embed.clone();
                self.open_rewrite(shelfcraft_engine::What::Embed(kinds));
            }
            Cmd::Duplicates => {
                self.set_full(ctx, false);
                self.open_twins();
            }
            Cmd::Frames => {
                self.set_full(ctx, false);
                self.open_frames();
            }
            Cmd::ExportFrames => {
                self.set_full(ctx, false);
                self.export_frames();
            }
            Cmd::Catalog => self.open_care(),
            Cmd::Operations => self.dialogs.push(Dialog::Operations(Default::default())),
            Cmd::Rescan => {
                self.engine.rescan();
                self.engine.resume_index();
                self.textures.forget_errors();
            }
            Cmd::SaveMetadata => {
                let n = self.engine.save_metadata();
                self.toast(if n == 0 { tr("Toutes les métadonnées sont déjà enregistrées.").into() } else { tn!(n, "Métadonnées de {n} photo en cours d'enregistrement.", "Métadonnées de {n} photos en cours d'enregistrement.") });
            }
            Cmd::Reveal => match self.active.and_then(|a| self.engine.path(a)) {
                Some(p) => self.engine.platform().reveal(&p),
                None => self.toast(tr("Le disque de cette photo est débranché.")),
            },
            Cmd::ForgetMissing => {
                let ids: Vec<PhotoId> = self.engine.library().visible().filter(|p| p.missing).map(|p| p.id).collect();
                if ids.is_empty() { self.toast(tr("Aucune photo manquante.")) } else { self.dialogs.push(Dialog::Forget(ids)) }
            }
            Cmd::Settings => self.open_settings(Page::General),
            Cmd::Shortcuts => self.open_settings(Page::Keys),
            Cmd::Cheat => {
                self.set_full(ctx, false);
                self.dialogs.push(Dialog::Cheat(false));
            }
            Cmd::Welcome => self.open_welcome(),
            Cmd::Updates => self.check_updates(ctx),
            Cmd::Guide => ctx.open_url(egui::OpenUrl::new_tab(tr("https://github.com/mael-lczz/ShelfCraft/blob/main/README.fr.md"))),
            Cmd::Agents => self.open_settings(Page::Agents),
            Cmd::About => self.dialogs.push(Dialog::About),
            Cmd::Quit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            // Des fichiers vont bouger : on demande, avec leur nombre.
            Cmd::Undo if self.engine.undo_moves_files().is_some() => {
                if let Some(id) = self.engine.undo_moves_files() {
                    self.ask_undo_sort(id, false, 0);
                }
            }
            Cmd::Undo | Cmd::Redo if self.engine.history_weight(cmd == Cmd::Undo) > crate::marks::MANY => {
                let back = cmd == Cmd::Undo;
                let l = if back { self.tips.0.clone() } else { self.tips.1.clone() }.unwrap_or_default();
                self.beside(ctx, move |e| drop(if back { e.undo() } else { e.redo() }));
                self.toast(if back { tf!("Annulé : {action}", action = l) } else { tf!("Rétabli : {action}", action = l) });
            }
            Cmd::Undo => match self.engine.undo() {
                Some(l) => self.toast(tf!("Annulé : {action}", action = l)),
                None => self.toast(tr("Rien à annuler.")),
            },
            Cmd::Redo => match self.engine.redo() {
                Some(l) => self.toast(tf!("Rétabli : {action}", action = l)),
                None => self.toast(tr("Rien à rétablir.")),
            },
            Cmd::SelectAll => self.selected = self.photos.iter().copied().collect(),
            Cmd::Deselect => {
                self.selected = self.active.into_iter().collect();
                self.anchor = self.active;
            }
            Cmd::Flag(f) => self.mark(ctx, shelfcraft_engine::Change::Flag(f)),
            Cmd::Rating(n) => self.mark(ctx, shelfcraft_engine::Change::Rating(n)),
            Cmd::Label(l) => {
                // Comme dans Lightroom : la même couleur une seconde fois la retire.
                let lib = self.engine.library();
                let all = l.is_some() && !self.selected.is_empty() && self.selected.iter().all(|i| lib.get(*i).is_some_and(|p| p.marks.label == l));
                drop(lib);
                self.mark(ctx, shelfcraft_engine::Change::Label(if all { None } else { l }));
            }
            Cmd::RotateLeft => self.mark(ctx, shelfcraft_engine::Change::Rotate(false)),
            Cmd::RotateRight => self.mark(ctx, shelfcraft_engine::Change::Rotate(true)),
            Cmd::Keywords => {
                self.set_full(ctx, false);
                self.show_pane(Pane::Keywords);
                self.focus_keyword = true;
            }
            Cmd::AutoAdvance => self.toggle(|s| &mut s.auto_advance),
            Cmd::Grid => {
                self.set_full(ctx, false);
                self.mode = Mode::Grid;
                self.reveal[0] = true;
            }
            Cmd::Loupe => {
                self.set_full(ctx, false);
                self.open_loupe();
            }
            Cmd::FullScreen => {
                if self.active.is_some() {
                    self.open_loupe();
                    self.set_full(ctx, !self.full);
                }
            }
            Cmd::Compare => {
                self.set_full(ctx, false);
                self.open_compare();
            }
            Cmd::Survey => {
                self.set_full(ctx, false);
                self.open_survey();
            }
            Cmd::Quick => self.quick(),
            Cmd::NewCollection => self.new_collection(Content::Album, None),
            Cmd::NewSmart => self.new_collection(Content::Smart(Smart::default()), None),
            Cmd::NewSet => self.new_collection(Content::Set, None),
            Cmd::ExportCollections => self.export_collections(),
            Cmd::ImportCollections => self.import_collections(),
            Cmd::Stack => {
                // La photo active passe sur le dessus.
                let mut ids = self.chosen();
                ids.sort_by_key(|i| Some(*i) != self.active);
                if let Err(e) = self.engine.stack(&ids, self.settings.pairs, false) {
                    self.toast(e);
                }
                self.selected = self.active.into_iter().collect();
                self.stale = true;
            }
            Cmd::Unstack => {
                if self.engine.unstack(&self.chosen(), false) == 0 {
                    self.toast(tr("Aucune pile faite à la main dans la sélection."));
                }
                self.stale = true;
            }
            Cmd::StackToggle => {
                let lib = self.engine.library();
                let pairs = self.settings.pairs.then(|| lib.pairs());
                let group = self.active.and_then(|a| lib.group(a, pairs.as_deref()));
                drop(lib);
                match group {
                    Some(g) => self.open_stack(&g.photos, !g.open),
                    None => self.toast(tr("Cette photo n'est pas dans une pile.")),
                }
            }
            Cmd::StackCover => {
                if let Some(Err(e)) = self.active.map(|a| self.engine.cover(a, self.settings.pairs, false)) {
                    self.toast(e);
                }
                self.stale = true;
            }
            Cmd::StacksOpen | Cmd::StacksClose => {
                self.engine.open_stacks(None, cmd == Cmd::StacksOpen, self.settings.pairs);
                self.stale = true;
                self.reveal = [true; 2];
            }
            Cmd::Pairs => {
                self.toggle(|s| &mut s.pairs);
                self.stale = true;
            }
            Cmd::Panels => self.toggle_panels(),
            Cmd::Pane(p) => self.toggle_pane(p),
            Cmd::Space(k) => self.choose_space(k),
            Cmd::SaveSpace => {
                let name = self.space_index().filter(|k| *k >= crate::docks::BUILTIN.len()).and_then(|k| self.space_names().get(k).cloned());
                self.dialogs.push(Dialog::SaveSpace(name.unwrap_or_default()));
            }
            Cmd::DeleteSpace(name) => self.delete_space(&name),
            Cmd::ResetSpace => self.reset_space(),
            Cmd::Zoom => {
                if matches!(self.mode, Mode::Grid | Mode::Survey) {
                    self.open_loupe();
                }
                self.zoom.toggle(None);
            }
            Cmd::Bigger => self.resize_thumbs(1.15),
            Cmd::Smaller => self.resize_thumbs(1.0 / 1.15),
            Cmd::Search => {
                self.set_full(ctx, false);
                self.settings.filter_bar = true;
                // Partout, quel que soit le dossier affiché ; Échap y ramène.
                if self.scope != Scope::All {
                    self.search_from = Some(self.scope.clone());
                    self.look_at(Scope::All);
                }
                self.focus_search = true;
            }
            Cmd::ClearFilters => self.clear_filters(),
            Cmd::FilterBar => self.toggle(|s| &mut s.filter_bar),
            Cmd::LeftPanel => self.toggle_side(0),
            Cmd::RightPanel => self.toggle_side(1),
            Cmd::Filmstrip => self.toggle(|s| &mut s.filmstrip),
            Cmd::Overlays if self.mode == Mode::Grid => self.toggle(|s| &mut s.overlays),
            Cmd::Overlays => {
                self.settings.info = (self.settings.info + 1) % 3;
                self.keep_settings();
            }
            Cmd::Sort(key) => {
                self.settings.sort.key = key;
                self.resort();
            }
            Cmd::SortReverse => {
                self.settings.sort.descending ^= true;
                self.resort();
            }
        }
    }

    /// Ouvre ou ferme une pile ; fermée, c'est sa couverture qui reste choisie.
    pub fn open_stack(&mut self, photos: &[PhotoId], open: bool) {
        self.engine.open_stacks(Some(photos), open, self.settings.pairs);
        if let Some(cover) = photos.iter().find(|i| self.place.contains_key(i)).filter(|_| !open) {
            self.select_only(*cover);
        }
        self.stale = true;
        self.reveal = [true; 2];
    }

    pub fn toggle(&mut self, f: impl Fn(&mut Settings) -> &mut bool) {
        let b = f(&mut self.settings);
        *b = !*b;
        self.keep_settings();
        self.reveal = [true; 2];
    }
    pub fn resort(&mut self) {
        self.stale = true;
        self.reveal = [true; 2];
        self.keep_settings();
    }
    pub fn resize_thumbs(&mut self, k: f32) {
        self.settings.thumb = (self.settings.thumb * k).clamp(90.0, 480.0);
        self.reveal[0] = true;
        self.keep_settings();
    }
    pub fn clear_filters(&mut self) {
        self.filter = Filter::default();
        self.dates = Default::default();
        self.stale = true;
        self.reveal = [true; 2];
    }
    pub fn open_loupe(&mut self) {
        if self.active.is_some() {
            if self.mode != Mode::Loupe {
                self.zoom = Zoom::default();
            }
            self.mode = Mode::Loupe;
            self.reveal[1] = true;
        }
    }
    pub fn set_full(&mut self, ctx: &Context, on: bool) {
        if self.full != on {
            self.full = on;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(on));
        }
    }

    pub fn add_folder(&mut self) {
        let Some(list) = rfd::FileDialog::new().set_title(tr("Ajouter un dossier")).pick_folders() else { return };
        self.add_folders(&list);
    }
    pub fn add_folders(&mut self, list: &[PathBuf]) {
        for p in list {
            match self.engine.add_source(p, false) {
                Ok(_) => self.look_at(Scope::All),
                Err(e) => self.error(tr("Ajouter un dossier"), format!("{}\n{e}", p.display())),
            }
        }
    }

    // --- Clavier ---------------------------------------------------------------------------------

    fn shortcuts(&mut self, ctx: &Context) {
        if !self.dialogs.is_empty() || self.covered() {
            return;
        }
        let typing = ctx.text_edit_focused();
        let events = ctx.input(|i| i.events.clone());
        for e in events {
            let Event::Key { key, physical_key, pressed: true, repeat, modifiers } = e else { continue };
            let found = commands::bindable().into_iter().find(|c| commands::shortcut(c).is_some_and(|s| commands::hit(&s, key, physical_key, modifiers) && (!typing || commands::works_while_typing(&s))));
            if let Some(c) = found {
                // Dans un champ, ⌘A et ⌘Z restent ceux du texte.
                if typing && matches!(c, Cmd::SelectAll | Cmd::Undo | Cmd::Redo) {
                    continue;
                }
                if !repeat || matches!(c, Cmd::Undo | Cmd::Redo | Cmd::Bigger | Cmd::Smaller) {
                    self.run(ctx, c);
                }
                continue;
            }
            if !typing && !modifiers.command && !modifiers.alt && !modifiers.ctrl {
                self.plain_key(ctx, key, modifiers.shift);
            }
        }
    }

    fn plain_key(&mut self, ctx: &Context, key: Key, shift: bool) {
        use egui::Key::*;
        let grid = self.mode == Mode::Grid;
        let cols = self.columns as isize;
        if self.mode == Mode::Compare {
            match key {
                ArrowUp => return self.promote(),
                ArrowDown => return self.swap_pair(),
                PageUp | PageDown => return,
                _ => {}
            }
        }
        if self.mode == Mode::Survey && matches!(key, Home | End | PageUp | PageDown) {
            return;
        }
        match key {
            Delete | Backspace => {
                if let Some(id) = self.shown_album() {
                    let ids = self.targets();
                    self.collect(id, &ids, false);
                }
            }
            ArrowLeft => self.step(-1, shift),
            ArrowRight => self.step(1, shift),
            ArrowUp => self.step(if grid { -cols } else { -1 }, shift),
            ArrowDown => self.step(if grid { cols } else { 1 }, shift),
            PageUp | PageDown => {
                let page = if grid { self.columns * self.rows.max(1) } else { 1 };
                let k = self.active_place().unwrap_or(0);
                self.go(if key == PageUp { k.saturating_sub(page) } else { k + page }, shift);
            }
            Home => self.go(0, shift),
            End => self.go(usize::MAX, shift),
            Space | Enter => {
                if grid || self.mode == Mode::Survey { self.open_loupe() } else { self.zoom.toggle(None) }
            }
            Escape => {
                if self.full {
                    self.set_full(ctx, false);
                } else if !grid {
                    self.run(ctx, Cmd::Grid);
                }
            }
            _ => {}
        }
    }

    /// Exécute une commande venue du menu natif : un champ de saisie actif la reçoit d'abord.
    #[cfg(target_os = "macos")]
    fn native_command(&mut self, ctx: &Context, cmd: Cmd) {
        // Le menu prend les touches avant la page des raccourcis.
        if self.recording.is_some() {
            if let Some(s) = commands::shortcut(&cmd) {
                self.record(s);
            }
            return;
        }
        if ctx.text_edit_focused() {
            let (key, shift) = match cmd {
                Cmd::SelectAll => (Key::A, false),
                Cmd::Undo => (Key::Z, false),
                Cmd::Redo => (Key::Z, true),
                _ => return self.run(ctx, cmd),
            };
            let modifiers = egui::Modifiers { command: true, mac_cmd: true, shift, ..Default::default() };
            self.inject.push(Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers });
            return ctx.request_repaint();
        }
        if self.dialogs.is_empty() && !self.covered() || cmd == Cmd::Quit {
            self.run(ctx, cmd);
        }
    }

    pub fn menu_state(&self) -> MenuState {
        let s = &self.settings;
        MenuState { undo: self.tips.0.clone(), redo: self.tips.1.clone(), sort: s.sort, filter_bar: s.filter_bar, left: self.side_on(0), right: self.side_on(1), filmstrip: s.filmstrip, overlays: if self.mode == Mode::Grid { s.overlays } else { s.info > 0 }, pairs: s.pairs, panes: Pane::PANELS.into_iter().filter(|p| self.pane_open(*p)).collect(), spaces: self.space_names(), space: self.space_index(), auto_advance: s.auto_advance, lang: i18n::ui(), keys: commands::revision() }
    }

    // --- Images ----------------------------------------------------------------------------------

    fn receive(&mut self, ctx: &Context) {
        for l in self.engine.loaded() {
            let (id, side, r) = match l {
                Loaded::Thumb(id, r) => (id, None, r),
                Loaded::Large(id, side, r) => (id, Some(side), r),
            };
            let print = self.engine.library().get(id).map_or(0, |p| p.print);
            self.textures.put(id, side, print, r);
        }
        self.textures.begin(ctx);
    }

    /// Des images demandées ne sont pas encore là.
    #[cfg(test)]
    pub fn pending(&self) -> bool {
        self.view_pending() || self.worker.waiting.contains(&true) || !self.counting.is_empty() || !self.asked.0.is_empty() || !self.asked.1.is_empty() || self.textures.busy() || self.frames.busy()
    }

    /// Cases à l'écran, ou presque, encore sans vignette.
    #[cfg(test)]
    pub fn missing_on_screen(&self) -> usize {
        self.asked.1.len()
    }

    /// Envoie au moteur ce que l'écran vient de demander.
    fn ask(&mut self, ctx: &Context) {
        let now = (std::mem::take(&mut self.want_large), std::mem::take(&mut self.want_thumbs));
        let visible = std::mem::take(&mut self.visible);
        let again = Duration::from_millis(120);
        let pending = !now.0.is_empty() || !now.1.is_empty();
        if now != self.asked || pending && self.asked_at.elapsed() >= again {
            self.engine.request(now.0.clone(), now.1.clone(), visible);
            self.asked = now;
            self.asked_at = Instant::now();
        }
        if pending {
            ctx.request_repaint_after(again);
        }
    }
}

/// Compteurs des panneaux. La bibliothèque est rendue entre deux paquets de photos : une note posée
/// pendant ce temps n'attend pas. Si quelque chose change en route, `rev` le dira et tout sera refait.
pub fn facets(e: &Engine) -> Facets {
    let mut f = Facets { rev: e.library().rev, ..Default::default() };
    let mut direct: HashMap<FolderId, usize> = HashMap::new();
    let mut words: HashMap<String, usize> = HashMap::new();
    let mut at = 0;
    loop {
        let lib = e.library();
        let Some(part) = lib.all().get(at..(at + compute::PART).min(lib.len())).filter(|p| !p.is_empty()) else { break };
        at += part.len();
        for p in part.iter().filter(|p| lib.is_active(p.folder)) {
            *direct.entry(p.folder).or_default() += 1;
            f.total += 1;
            f.missing += p.missing as usize;
            if let Some(i) = lib.imported.get(&p.id) {
                *f.imports.entry(*i).or_default() += 1;
            }
            f.unsaved += p.unsaved as usize;
            f.unready += (!p.ready && !p.missing && !lib.is_offline(p)) as usize;
            f.waiting += (p.unsaved && lib.is_offline(p)) as usize;
            for (to, name) in [(&mut f.cameras, &p.shot.camera), (&mut f.lenses, &p.shot.lens)] {
                if let Some(c) = name {
                    match to.get_mut(c) {
                        Some(n) => *n += 1,
                        None => drop(to.insert(c.clone(), 1)),
                    }
                }
            }
            f.kinds.entry(p.kind.name()).or_insert((p.kind, 0)).1 += 1;
            if let Some(t) = p.shot.taken {
                f.days = Some(f.days.map_or((t, t), |(a, b)| (a.min(t), b.max(t))));
            }
            keywords::levels(&p.marks.keywords, |k| match words.get_mut(k) {
                Some(n) => *n += 1,
                None => drop(words.insert(k.into(), 1)),
            });
        }
    }
    f.keywords = words.into_iter().collect();
    let lib = e.library();
    let since = date::now() - import::RECENT;
    f.recent = f.imports.iter().filter(|(i, _)| lib.imports.get(i).is_some_and(|i| i.at >= since)).map(|i| i.1).sum();
    for (id, n) in direct {
        let Some(d) = lib.folders.get(&id) else { continue };
        *f.folders.entry(id).or_default() += n;
        let mut path = d.path.as_str();
        while !path.is_empty() {
            path = path.rsplit_once('/').map_or("", |p| p.0);
            if let Some(up) = lib.folder_id(&d.volume, path) {
                *f.folders.entry(up).or_default() += n;
            }
        }
    }
    f.at = Some(Instant::now());
    f
}

thread_local! {
    static WIDE: std::cell::Cell<Option<fn() -> bool>> = const { std::cell::Cell::new(None) };
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, _ctx: &Context, raw: &mut egui::RawInput) {
        raw.events.append(&mut self.inject);
    }

    fn clear_color(&self, _v: &egui::Visuals) -> [f32; 4] {
        theme::background().to_normalized_gamma_f32()
    }

    fn persist_egui_memory(&self) -> bool {
        false
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let t0 = Instant::now();
        if let Some(f) = WIDE.get() {
            f();
        }
        theme::sync(&ctx);
        self.receive(&ctx);
        for n in self.engine.notices() {
            self.toast(n);
        }
        let (u, r, rev) = self.engine.history_tips();
        if rev != self.hist_rev {
            self.hist_rev = rev;
            self.tips = (u, r);
            self.stale = true;
        }
        #[cfg(target_os = "macos")]
        if let Some(mut n) = self.native.take() {
            n.sync(&self.menu_state());
            for c in n.poll() {
                self.native_command(&ctx, c);
            }
            self.native = Some(n);
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting {
            if (self.engine.importing() || self.engine.sorting() || self.engine.framing()) && !self.leave {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                if !self.dialogs.iter().any(|d| matches!(d, Dialog::QuitImport)) {
                    self.dialogs.push(Dialog::QuitImport);
                }
            } else {
                self.quitting = true;
                self.close_sort();
                self.keep_frame();
                let _ = self.settings.save();
                self.save_layout();
            }
        }
        self.watch_imports(&ctx);
        self.watch_sorts();
        self.watch_frames();
        self.watch_twins();
        self.watch_care();
        self.watch_updates(&ctx);
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| p.is_dir()).collect());
        self.add_folders(&dropped);
        if self.tab.pressed.swap(false, Relaxed) && !self.full {
            self.toggle_panels();
        }
        self.tab.free.store(self.dialogs.is_empty() && !self.covered(), Relaxed);
        self.shortcuts(&ctx);
        self.watch_agents(&ctx);
        self.refresh(&ctx);
        if !self.view_pending()
            && let Some(c) = self.next.take()
        {
            self.run(&ctx, c);
        }

        if self.full {
            self.full_view(ui);
        } else if self.import.is_some() {
            self.import_screen(ui);
        } else if self.sort.is_some() {
            self.sort_screen(ui);
        } else if self.twins.is_some() {
            self.twins_screen(ui);
        } else {
            self.top_bar(ui);
            self.show_banner(ui);
            if self.settings.filter_bar {
                self.filter_bar(ui);
            }
            self.status_bar(ui);
            if self.settings.filmstrip && !self.photos.is_empty() {
                self.filmstrip(ui);
            }
            self.dock_ui(ui);
        }
        self.show_dialogs(&ctx);
        self.show_toast(&ctx);
        self.ask(&ctx);

        let title = self.window_title();
        if title != self.title_sent {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title_sent = title;
        }
        self.last_dt = t0.elapsed().as_secs_f32();
    }
}

impl App {
    /// Une fenêtre remplace la bibliothèque : ses raccourcis dorment.
    fn covered(&self) -> bool {
        self.import.is_some() || self.sort.is_some() || self.twins.is_some()
    }

    fn window_title(&self) -> String {
        let name = self.active.filter(|_| self.mode == Mode::Loupe).and_then(|a| self.engine.library().get(a).map(|p| p.name.clone()));
        name.map_or("ShelfCraft".into(), |n| format!("{n} - ShelfCraft"))
    }
}

/// Le catalogue ne s'ouvre pas : on l'explique, et on n'y touche pas.
pub(crate) struct Blocked(pub OpenError, pub crate::care::Rescue);

impl eframe::App for Blocked {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        theme::sync(ui.ctx());
        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::background())).show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(ui.available_height() * if matches!(self.0, OpenError::Broken(_)) { 0.2 } else { 0.34 });
                ui.heading(match self.0 {
                    OpenError::Newer(_) => tr("Mets ShelfCraft à jour"),
                    OpenError::Busy => tr("Déjà ouvert"),
                    OpenError::Broken(_) | OpenError::Other(_) => tr("Catalogue illisible"),
                });
                ui.add_space(8.0);
                ui.scope(|ui| {
                    ui.set_max_width(460.0);
                    ui.label(self.0.to_string());
                    if matches!(self.0, OpenError::Broken(_)) {
                        ui.add_space(8.0);
                        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| self.1.show(ui));
                    }
                });
                ui.add_space(14.0);
                if matches!(self.0, OpenError::Newer(_)) && crate::widgets::primary(ui, tr("Voir les versions sur GitHub")) {
                    ui.ctx().open_url(egui::OpenUrl::new_tab("https://github.com/mael-lczz/ShelfCraft/releases"));
                }
                if ui.button(tr("Quitter ShelfCraft")).clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
        });
    }
}
