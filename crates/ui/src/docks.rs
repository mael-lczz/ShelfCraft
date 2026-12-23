//! Interface modulable, comme dans StoryCraft : panneaux à déplacer, regrouper en onglets, empiler,
//! redimensionner, replier, fermer ou détacher en fenêtre flottante. Espaces de travail enregistrés ;
//! la disposition est gardée d'un lancement à l'autre.

use crate::app::{App, Mode};
use crate::theme;
use egui::{Margin, Rect, ScrollArea, Ui, Vec2, WidgetText, vec2};
use egui_dock::{DockArea, DockState, Node, NodeIndex, SurfaceIndex, TabStyle, TabViewer, Tree};
use serde::{Deserialize, Serialize};
use shelfcraft_core::{settings, tf, tr};

/// Ce qu'un onglet montre. `Workspace` est la zone des photos : elle reste au centre, sans onglet, et
/// ne se ferme pas.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Pane {
    Workspace,
    Folders,
    Collections,
    Rating,
    Keywords,
    Metadata,
    Frame,
    Activity,
}

pub type Dock = DockState<Pane>;

impl Pane {
    pub const PANELS: [Pane; 7] = [Pane::Folders, Pane::Collections, Pane::Rating, Pane::Keywords, Pane::Metadata, Pane::Frame, Pane::Activity];

    pub fn title(self) -> &'static str {
        match self {
            Pane::Workspace => tr("Photos"),
            Pane::Folders => tr("Dossiers"),
            Pane::Collections => tr("Collections"),
            Pane::Rating => tr("Notes"),
            Pane::Keywords => tr("Mots-clés"),
            Pane::Metadata => tr("Métadonnées"),
            Pane::Frame => tr("Cadre"),
            Pane::Activity => tr("Activité des agents"),
        }
    }
    /// Côté habituel : 0 à gauche, 1 à droite.
    fn side(self) -> usize {
        !matches!(self, Pane::Folders | Pane::Collections) as usize
    }
}

/// Version de la disposition enregistrée : une autre revient à celle par défaut.
const LAYOUT_VERSION: u32 = 1;

/// Espaces de travail fournis : identifiant et nom.
pub const BUILTIN: [(&str, &str); 4] = [("default", "Par défaut##espace"), ("cull", "Tri##espace"), ("organize", "Organisation"), ("frames", "Cadres")];

#[derive(Clone, Serialize, Deserialize)]
pub struct UserSpace {
    pub name: String,
    pub dock: Dock,
}

#[derive(Serialize, Deserialize)]
struct Saved {
    version: u32,
    current: Dock,
    /// Côtés masqués.
    #[serde(default)]
    hidden: [bool; 2],
    /// Espace choisi : identifiant d'origine, ou « user:Nom ».
    #[serde(default)]
    active: Option<String>,
    #[serde(default)]
    user: Vec<UserSpace>,
}

pub struct Layout {
    pub dock: Dock,
    /// Disposition entière, quand un côté est masqué.
    full: Option<Dock>,
    pub hidden: [bool; 2],
    pub spaces: Vec<UserSpace>,
    pub space: Option<String>,
    saved: String,
    area: Vec2,
}

impl Default for Layout {
    fn default() -> Self {
        let area = vec2(1440.0, 740.0);
        Layout { dock: builtin("default", area), full: None, hidden: [false; 2], spaces: Vec::new(), space: Some("default".into()), saved: String::new(), area }
    }
}

fn path() -> std::path::PathBuf {
    settings::data_dir().join("disposition.json")
}

/// Disposition d'un espace de travail fourni, pour une zone de cette taille.
pub fn builtin(id: &str, area: Vec2) -> Dock {
    use Pane::*;
    let mut d = DockState::new(vec![Workspace]);
    let t = d.main_surface_mut();
    // Piles de gauche et de droite, de haut en bas, avec leur hauteur en points (0 : le reste).
    let (left, right, widths): (Vec<(Vec<Pane>, f32)>, Vec<(Vec<Pane>, f32)>, [f32; 2]) = match id {
        "cull" => (vec![], vec![(vec![Rating], 200.0), (vec![Metadata, Keywords], 0.0)], [0.0, 272.0]),
        "organize" => (vec![(vec![Folders], area.y * 0.5), (vec![Collections], 0.0)], vec![(vec![Keywords], area.y * 0.4), (vec![Metadata, Rating], 0.0)], [280.0, 290.0]),
        "frames" => (vec![(vec![Folders, Collections], 0.0)], vec![(vec![Frame, Metadata], 0.0)], [220.0, 330.0]),
        _ => (vec![(vec![Folders], area.y * 0.58), (vec![Collections], 0.0)], vec![(vec![Rating], 200.0), (vec![Keywords], 170.0), (vec![Metadata], 0.0)], [236.0, 272.0]),
    };
    let mut ws = NodeIndex::root();
    let mut width = area.x.max(700.0);
    for (k, stacks) in [left, right].into_iter().enumerate() {
        let mut stacks = stacks.into_iter();
        let Some((tabs, mut h)) = stacks.next() else { continue };
        // La part donnée est celle de l'enfant de gauche (ou du haut).
        let mut at = if k == 0 {
            let [w, l] = t.split_left(ws, widths[0] / width, tabs);
            ws = w;
            l
        } else {
            let [w, r] = t.split_right(ws, 1.0 - widths[1] / width, tabs);
            ws = w;
            r
        };
        width -= widths[k];
        let mut left = area.y.max(400.0);
        for (tabs, next) in stacks {
            let [_, below] = t.split_below(at, (h / left).clamp(0.1, 0.9), tabs);
            left -= h;
            (at, h) = (below, next);
        }
    }
    d
}

/// Copie à écrire : le JSON ne sait pas écrire l'infini des zones pas encore mesurées.
fn clean(d: &Dock) -> Dock {
    let mut d = d.clone();
    let fix = |r: &mut Rect| {
        if !r.is_finite() {
            *r = Rect::ZERO;
        }
    };
    for (_, n) in d.iter_all_nodes_mut() {
        match n {
            Node::Leaf(l) => {
                fix(&mut l.rect);
                fix(&mut l.viewport);
            }
            Node::Vertical(s) | Node::Horizontal(s) => fix(&mut s.rect),
            Node::Empty => {}
        }
    }
    d
}

/// Une disposition est utilisable : une seule zone de photos, sur la fenêtre principale, et chaque
/// panneau une fois au plus.
fn valid(d: &Dock) -> bool {
    let mut seen = std::collections::HashSet::new();
    let unique = d.iter_all_tabs().all(|(_, t)| seen.insert(*t));
    unique && d.find_tab(&Pane::Workspace).is_some_and(|p| p.surface == SurfaceIndex::main()) && d.iter_surfaces().count() < 32
}

fn tabs_under(t: &Tree<Pane>, n: NodeIndex, out: &mut Vec<Pane>) {
    if n.0 >= t.len() {
        return;
    }
    if let Some(tabs) = t[n].tabs() {
        out.extend(tabs);
    } else if t[n].is_parent() {
        tabs_under(t, n.left(), out);
        tabs_under(t, n.right(), out);
    }
}

/// Panneaux à gauche et à droite des photos.
fn sides(d: &Dock) -> [Vec<Pane>; 2] {
    let mut out = [Vec::new(), Vec::new()];
    let t = d.main_surface();
    let Some((mut child, _)) = t.find_tab(&Pane::Workspace) else { return out };
    while let Some(parent) = child.parent() {
        if t[parent].is_horizontal() {
            let right = child.is_left();
            tabs_under(t, if right { parent.right() } else { parent.left() }, &mut out[right as usize]);
        }
        child = parent;
    }
    out
}

fn close(d: &mut Dock, p: Pane) {
    if p != Pane::Workspace
        && let Some(path) = d.find_tab(&p)
    {
        d.remove_tab(path);
    }
}

/// Ajoute des panneaux d'un côté : avec un voisin, ou dans une nouvelle pile.
fn add_side(d: &mut Dock, side: usize, friend: Option<Pane>, tabs: Vec<Pane>, width: f32) {
    let t = d.main_surface_mut();
    if let Some((n, _)) = friend.and_then(|f| t.find_tab(&f))
        && let Node::Leaf(l) = &mut t[n]
    {
        return l.tabs.extend(tabs);
    }
    let ws = t.find_tab(&Pane::Workspace).map_or(NodeIndex::root(), |x| x.0);
    let part = |w: f32| (w / width.max(1.0)).min(0.4);
    if side == 0 { t.split_left(ws, part(236.0), tabs) } else { t.split_right(ws, 1.0 - part(272.0), tabs) };
}

/// Les onglets de chaque pile : change quand un panneau est déplacé ou fermé, pas redimensionné.
fn shape(d: &Dock) -> Vec<Vec<Pane>> {
    d.iter_all_nodes().filter_map(|(_, n)| n.tabs().map(<[Pane]>::to_vec)).collect()
}

/// Garde la largeur et la hauteur des panneaux quand la place change : seule la zone des photos
/// s'étire.
fn keep_sizes(d: &mut Dock, area: Vec2) {
    let t = d.main_surface_mut();
    let Some((ws, _)) = t.find_tab(&Pane::Workspace) else { return };
    let mut path = vec![ws];
    while let Some(p) = path.last().and_then(|n| n.parent()) {
        path.push(p);
    }
    path.reverse();
    let mut size = area;
    for k in path.windows(2) {
        let (first, horizontal) = (k[1].is_left(), t[k[0]].is_horizontal());
        let (Node::Horizontal(s) | Node::Vertical(s)) = &mut t[k[0]] else { return };
        let (old, new) = if horizontal { (s.rect.width(), size.x) } else { (s.rect.height(), size.y) };
        if old.is_finite() && old > 1.0 && new > 1.0 && (new - old).abs() > 2.5 {
            // Le côté qui n'est pas celui des photos ne change pas.
            let f = if first { 1.0 - old * (1.0 - s.fraction) / new } else { old * s.fraction / new };
            s.fraction = f.clamp(0.05, 0.95);
        }
        let part = if first { s.fraction } else { 1.0 - s.fraction };
        // Moins la moitié du séparateur ; ce qui reste d'écart est sous le seuil, sinon la largeur
        // glisserait un peu à chaque image.
        if horizontal { size.x = size.x * part - 0.5 } else { size.y = size.y * part - 0.5 }
    }
}

/// Nomme les séparateurs pour VoiceOver : `egui_dock` les laisse sans nom.
pub struct NameSplitters;

impl egui::Plugin for NameSplitters {
    fn debug_name(&self) -> &'static str {
        "separateurs"
    }
    fn output_hook(&mut self, _ctx: &egui::Context, out: &mut egui::FullOutput) {
        for (_, n) in out.platform_output.accesskit_update.iter_mut().flat_map(|u| &mut u.nodes) {
            if n.role() == egui::accesskit::Role::Splitter && n.label().is_none() {
                n.set_label(tr("Séparateur de panneaux"));
            }
        }
    }
}

impl App {
    // --- Disposition enregistrée -----------------------------------------------------------------

    /// Relit la disposition et les espaces ; une disposition abîmée revient à celle par défaut.
    pub fn load_layout(&mut self) {
        let saved: Option<Saved> = std::fs::read(path()).ok().and_then(|b| serde_json::from_slice(&b).ok());
        let mut l = Layout::default();
        if let Some(s) = saved.filter(|s| s.version == LAYOUT_VERSION && valid(&s.current)) {
            l.spaces = s.user.into_iter().filter(|u| valid(&u.dock) && !u.name.trim().is_empty()).collect();
            l.space = s.active;
            l.hidden = s.hidden;
            l.dock = s.current;
        }
        self.layout = l;
        if self.space_index().is_none() {
            self.layout.space = None;
        }
        self.apply_hidden();
        self.layout.saved = self.layout_json();
    }

    fn layout_json(&self) -> String {
        let l = &self.layout;
        let user = l.spaces.iter().map(|u| UserSpace { name: u.name.clone(), dock: clean(&u.dock) }).collect();
        let s = Saved { version: LAYOUT_VERSION, current: clean(self.whole()), hidden: l.hidden, active: l.space.clone(), user };
        serde_json::to_string(&s).unwrap_or_default()
    }

    /// Écrit la disposition si elle a changé.
    pub fn save_layout(&mut self) {
        let json = self.layout_json();
        if json != self.layout.saved && settings::write_atomic(&path(), json.as_bytes()).is_ok() {
            self.layout.saved = json;
        }
    }

    // --- Espaces de travail ----------------------------------------------------------------------

    /// Noms de tous les espaces, fournis d'abord.
    pub fn space_names(&self) -> Vec<String> {
        BUILTIN.iter().map(|b| tr(b.1).to_string()).chain(self.layout.spaces.iter().map(|s| s.name.clone())).collect()
    }
    pub fn space_index(&self) -> Option<usize> {
        let id = self.layout.space.as_deref()?;
        match id.strip_prefix("user:") {
            Some(n) => self.layout.spaces.iter().position(|s| s.name == n).map(|i| i + BUILTIN.len()),
            None => BUILTIN.iter().position(|b| b.0 == id),
        }
    }

    pub fn choose_space(&mut self, k: usize) {
        let l = &mut self.layout;
        let (dock, id) = match (BUILTIN.get(k), k.checked_sub(BUILTIN.len()).and_then(|k| l.spaces.get(k))) {
            (Some(b), _) => (builtin(b.0, l.area), b.0.to_string()),
            (None, Some(s)) => (s.dock.clone(), format!("user:{}", s.name)),
            _ => return,
        };
        l.dock = dock;
        l.full = None;
        l.hidden = [false; 2];
        let frames = id == "frames";
        l.space = Some(id);
        // L'espace « Cadres » montre l'aperçu du cadre ; les autres, les photos.
        if frames {
            self.mode = Mode::Frames;
        } else if self.mode == Mode::Frames {
            self.mode = Mode::Grid;
        }
        self.reveal = [true; 2];
        self.save_layout();
    }

    /// Rétablit l'espace choisi tel qu'il a été enregistré.
    pub fn reset_space(&mut self) {
        let k = self.space_index().unwrap_or(0);
        self.choose_space(k);
        self.toast(tf!("Espace « {nom} » rétabli.", nom = self.space_names()[k]));
    }

    pub fn save_space(&mut self, name: &str) {
        let name = name.trim().to_string();
        if name.is_empty() {
            return;
        }
        let dock = self.whole().clone();
        match self.layout.spaces.iter_mut().find(|s| s.name == name) {
            Some(s) => s.dock = dock,
            None => self.layout.spaces.push(UserSpace { name: name.clone(), dock }),
        }
        self.layout.space = Some(format!("user:{name}"));
        self.save_layout();
        self.toast(tf!("Espace de travail « {nom} » enregistré.", nom = name));
    }

    pub fn delete_space(&mut self, name: &str) {
        self.layout.spaces.retain(|s| s.name != name);
        if self.space_index().is_none() {
            self.layout.space = None;
        }
        self.save_layout();
        self.toast(tf!("Espace de travail « {nom} » supprimé.", nom = name));
    }

    // --- Panneaux --------------------------------------------------------------------------------

    /// Disposition avec les côtés masqués.
    fn whole(&self) -> &Dock {
        self.layout.full.as_ref().unwrap_or(&self.layout.dock)
    }

    fn apply_hidden(&mut self) {
        let l = &mut self.layout;
        let full = l.full.take().unwrap_or_else(|| l.dock.clone());
        l.dock = full.clone();
        if l.hidden != [false; 2] {
            for (k, list) in sides(&full).into_iter().enumerate() {
                if l.hidden[k] {
                    list.into_iter().for_each(|p| close(&mut l.dock, p));
                }
            }
            l.full = Some(full);
        }
        self.reveal = [true; 2];
    }

    /// Un côté est-il visible ?
    pub fn side_on(&self, k: usize) -> bool {
        !self.layout.hidden[k] && !sides(&self.layout.dock)[k].is_empty()
    }

    /// Masque ou montre les panneaux d'un côté.
    pub fn toggle_side(&mut self, k: usize) {
        if !self.layout.hidden[k] && sides(&self.layout.dock)[k].is_empty() {
            return self.show_pane(if k == 0 { Pane::Folders } else { Pane::Metadata });
        }
        self.layout.hidden[k] ^= true;
        self.apply_hidden();
        self.save_layout();
    }

    /// Tab : tous les panneaux, ou aucun.
    pub fn toggle_panels(&mut self) {
        let on = self.side_on(0) || self.side_on(1);
        self.layout.hidden = [on; 2];
        self.apply_hidden();
        self.save_layout();
    }

    pub fn pane_open(&self, p: Pane) -> bool {
        self.layout.dock.find_tab(&p).is_some()
    }

    /// Montre un panneau, à sa place ou à défaut de son côté habituel.
    pub fn show_pane(&mut self, p: Pane) {
        let area = self.layout.area;
        if self.layout.dock.find_tab(&p).is_none() {
            // Tout se fait dans la disposition entière : un côté masqué ne perd rien.
            let mut d = self.layout.full.take().unwrap_or_else(|| self.layout.dock.clone());
            if d.find_tab(&p).is_none() {
                let friend = sides(&d)[p.side()].last().copied();
                add_side(&mut d, p.side(), friend, vec![p], area.x);
            }
            for (k, list) in sides(&d).into_iter().enumerate() {
                self.layout.hidden[k] &= !list.contains(&p);
            }
            self.layout.full = Some(d);
            self.apply_hidden();
        }
        let d = &mut self.layout.dock;
        if let Some(path) = d.find_tab(&p) {
            let _ = d.set_active_tab(path);
        }
        self.save_layout();
    }

    pub fn toggle_pane(&mut self, p: Pane) {
        if self.pane_open(p) {
            close(&mut self.layout.dock, p);
            if let Some(f) = &mut self.layout.full {
                close(f, p);
            }
            self.save_layout();
        } else {
            self.show_pane(p);
        }
    }

    /// La zone des photos reste seule au centre : ce qui y est déposé va à côté, à droite.
    fn normalize_dock(&mut self) {
        let area = self.layout.area;
        let d = &mut self.layout.dock;
        if !valid(d) {
            *d = builtin("default", area);
        }
        let t = d.main_surface_mut();
        let Some((ws, _)) = t.find_tab(&Pane::Workspace) else { return };
        let mut extra = Vec::new();
        if let Node::Leaf(l) = &mut t[ws] {
            if l.tabs.len() > 1 {
                extra = l.tabs.iter().copied().filter(|p| *p != Pane::Workspace).collect();
                l.tabs = vec![Pane::Workspace];
                l.active = egui_dock::TabIndex(0);
            }
            l.tab_bar_hidden = true;
        }
        if !extra.is_empty() {
            t.split_right(ws, 0.78, extra);
        }
        for (_, n) in d.iter_all_nodes_mut() {
            if let Node::Leaf(l) = n
                && !l.tabs.contains(&Pane::Workspace)
            {
                l.tab_bar_hidden = false;
            }
        }
    }

    fn dock_style(&self, ui: &Ui) -> egui_dock::Style {
        let mut s = egui_dock::Style::from_egui(ui.style());
        s.dock_area_padding = None;
        s.main_surface_border_stroke = egui::Stroke::NONE;
        s.separator.width = 1.0;
        s.separator.extra = 60.0;
        s.separator.color_idle = theme::background();
        s.separator.color_hovered = theme::accent();
        s.separator.color_dragged = theme::accent();
        s.tab_bar.bg_fill = theme::panel();
        s.tab_bar.height = 25.0;
        s.tab_bar.corner_radius = egui::CornerRadius::ZERO;
        s.tab.tab_body.corner_radius = egui::CornerRadius::ZERO;
        s.tab_bar.hline_color = theme::divider();
        s.tab.tab_body.bg_fill = theme::panel();
        s.tab.tab_body.inner_margin = Margin::symmetric(8, 6);
        s.tab.tab_body.stroke = egui::Stroke::NONE;
        s.tab.hline_below_active_tab_name = false;
        for (t, bg, fg) in [(&mut s.tab.active, theme::panel(), theme::text()), (&mut s.tab.focused, theme::panel(), theme::text()), (&mut s.tab.inactive, theme::panel(), theme::faint()), (&mut s.tab.hovered, theme::hover(), theme::text())] {
            (t.bg_fill, t.text_color, t.outline_color) = (bg, fg, egui::Color32::TRANSPARENT);
        }
        s.buttons.show_tab_bar_size = 0.0;
        s.overlay.selection_color = theme::accent().gamma_multiply(0.35);
        s.overlay.button_color = theme::control();
        s.overlay.button_border_stroke = egui::Stroke::new(1.0, theme::accent());
        s
    }

    fn translations() -> egui_dock::Translations {
        let mut t = egui_dock::Translations::english();
        t.tab_context_menu.close_button = tr("Fermer").into();
        t.tab_context_menu.eject_button = tr("Détacher en fenêtre").into();
        t.tab_context_menu.hide_tab_bar_button = tr("Masquer les onglets").into();
        t.tab_context_menu.show_tab_bar_button = tr("Afficher les onglets").into();
        t.leaf.minimize_button = tr("Replier").into();
        t
    }

    /// Panneaux et zone des photos.
    pub fn dock_ui(&mut self, ui: &mut Ui) {
        let area = ui.available_rect_before_wrap();
        keep_sizes(&mut self.layout.dock, area.size());
        self.layout.area = area.size();
        self.normalize_dock();
        let style = self.dock_style(ui);
        let mut dock = std::mem::replace(&mut self.layout.dock, DockState::new(Vec::new()));
        dock.translations = Self::translations();
        let before = self.layout.full.is_some().then(|| shape(&dock));
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
            DockArea::new(&mut dock)
                .id(egui::Id::unique("dock"))
                .style(style)
                .show_close_buttons(false)
                .show_leaf_close_all_buttons(false)
                .show_leaf_collapse_buttons(true)
                .hidable_tab_bars(true)
                .tab_context_menus(true)
                .window_bounds(area)
                .show_inside(ui, &mut Viewer { app: self });
        });
        // Un panneau a pu être ouvert depuis l'intérieur : sa demande est rejouée ici.
        self.layout.dock = dock;
        // Un panneau déplacé pendant qu'un côté est masqué : la nouvelle disposition fait foi, et les
        // panneaux masqués la rejoignent de leur côté.
        if before.is_some_and(|b| b != shape(&self.layout.dock))
            && let Some(old) = self.layout.full.take()
        {
            let mut d = self.layout.dock.clone();
            for (k, list) in sides(&old).into_iter().enumerate().filter(|(k, _)| self.layout.hidden[*k]) {
                let list: Vec<Pane> = list.into_iter().filter(|p| d.find_tab(p).is_none()).collect();
                if !list.is_empty() {
                    add_side(&mut d, k, None, list, area.width());
                }
            }
            self.layout.full = Some(d);
        }
        for p in std::mem::take(&mut self.show_panes) {
            self.show_pane(p);
        }
        self.normalize_dock();
        if ui.input(|i| i.pointer.any_released()) {
            self.save_layout();
        }
    }

    fn pane_ui(&mut self, ui: &mut Ui, p: Pane) {
        let scroll = |ui: &mut Ui, id: &str, add: &mut dyn FnMut(&mut Ui)| {
            ScrollArea::vertical().id_salt(id).auto_shrink([false, false]).show(ui, |ui| add(ui));
        };
        match p {
            Pane::Workspace => match self.mode {
                _ if self.photos.is_empty() => self.empty(ui),
                Mode::Grid => self.grid(ui),
                Mode::Loupe => self.loupe(ui),
                Mode::Compare => self.compare_view(ui),
                Mode::Survey => self.survey_view(ui),
                Mode::Frames => self.frames_view(ui),
            },
            Pane::Folders => scroll(ui, "folders", &mut |ui| self.folders_panel(ui)),
            Pane::Collections => scroll(ui, "collections", &mut |ui| self.collections_panel(ui)),
            Pane::Rating => scroll(ui, "rating", &mut |ui| self.rating_panel(ui)),
            Pane::Keywords => scroll(ui, "keywords", &mut |ui| self.keywords_panel(ui)),
            Pane::Metadata => scroll(ui, "metadata", &mut |ui| self.metadata_panel(ui)),
            Pane::Frame => scroll(ui, "frame", &mut |ui| self.frame_panel(ui)),
            Pane::Activity => scroll(ui, "activity", &mut |ui| self.activity_panel(ui)),
        }
    }
}

struct Viewer<'a> {
    app: &'a mut App,
}

impl TabViewer for Viewer<'_> {
    type Tab = Pane;

    fn id(&mut self, tab: &mut Pane) -> egui::Id {
        egui::Id::unique(("pane", *tab as u8))
    }
    fn title(&mut self, tab: &mut Pane) -> WidgetText {
        egui::RichText::new(tab.title()).size(12.0).into()
    }
    fn ui(&mut self, ui: &mut Ui, tab: &mut Pane) {
        self.app.pane_ui(ui, *tab);
    }
    fn is_closeable(&self, tab: &Pane) -> bool {
        *tab != Pane::Workspace
    }
    fn allowed_in_windows(&self, tab: &mut Pane) -> bool {
        *tab != Pane::Workspace
    }
    fn scroll_bars(&self, _tab: &Pane) -> [bool; 2] {
        [false, false]
    }
    fn tab_style_override(&self, tab: &Pane, global: &TabStyle) -> Option<TabStyle> {
        (*tab == Pane::Workspace).then(|| {
            let mut s = global.clone();
            s.tab_body.inner_margin = Margin::ZERO;
            s.tab_body.bg_fill = theme::canvas();
            s.tab_body.hidden_tab_bar_drag_height = Some(0.0);
            s
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn espaces_fournis_valides() {
        for (id, _) in BUILTIN {
            let d = builtin(id, vec2(1440.0, 740.0));
            assert!(valid(&d), "{id}");
            let json = serde_json::to_string(&clean(&d)).unwrap();
            assert!(valid(&serde_json::from_str(&json).unwrap()), "{id} relu");
        }
        assert!(sides(&builtin("frames", vec2(1440.0, 740.0)))[1].contains(&Pane::Frame));
        assert_eq!(sides(&builtin("default", vec2(1440.0, 740.0))).map(|s| s.len()), [2, 3]);
        // Sans zone de photos, ou avec un panneau en double : refusée.
        assert!(!valid(&DockState::new(vec![Pane::Folders])));
        assert!(!valid(&DockState::new(vec![Pane::Workspace, Pane::Rating, Pane::Rating])));
    }
}
