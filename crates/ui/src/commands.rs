//! Commandes, libellés, raccourcis et arbre des menus (partagé par le menu natif et la fenêtre).

use crate::docks::{BUILTIN, Pane};
use egui::{Key, KeyboardShortcut, Modifiers};
use shelfcraft_core::{Flag, Label, Lang, SortKey, tf, tr};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    AddFolder,
    Import,
    Imports,
    /// Ranger par règles.
    SortFiles,
    MoveTo,
    Operations,
    RenameFiles,
    RotateFiles,
    EmbedNotes,
    Duplicates,
    Frames,
    ExportFrames,
    Rescan,
    Catalog,
    SaveMetadata,
    Reveal,
    ForgetMissing,
    Settings,
    Quit,
    Undo,
    Redo,
    SelectAll,
    Deselect,
    Flag(Flag),
    Rating(u8),
    Label(Option<Label>),
    RotateLeft,
    RotateRight,
    Keywords,
    AutoAdvance,
    Grid,
    Loupe,
    Compare,
    Survey,
    FullScreen,
    Zoom,
    Bigger,
    Smaller,
    Search,
    ClearFilters,
    FilterBar,
    LeftPanel,
    RightPanel,
    /// Tous les panneaux.
    Panels,
    Pane(Pane),
    Space(usize),
    SaveSpace,
    DeleteSpace(String),
    ResetSpace,
    Filmstrip,
    Quick,
    NewCollection,
    NewSmart,
    NewSet,
    ExportCollections,
    ImportCollections,
    Stack,
    Unstack,
    StackToggle,
    StackCover,
    StacksOpen,
    StacksClose,
    Pairs,
    Overlays,
    Sort(SortKey),
    SortReverse,
    Shortcuts,
    /// Aide-mémoire des raccourcis.
    Cheat,
    Welcome,
    /// Le README, dans le navigateur.
    Guide,
    Updates,
    Agents,
    About,
}

pub enum Entry {
    Item { label: String, cmd: Cmd, checked: Option<bool> },
    Sub(String, Vec<Entry>),
    Sep,
}

const CMD: Modifiers = Modifiers::COMMAND;
const CMD_SHIFT: Modifiers = Modifiers { alt: false, ctrl: false, shift: true, mac_cmd: false, command: true };

thread_local! {
    /// Raccourcis modifiés par l'utilisateur (fil de l'interface).
    static CUSTOM: RefCell<HashMap<String, Option<KeyboardShortcut>>> = RefCell::default();
    static REVISION: Cell<u64> = const { Cell::new(0) };
}

/// Nom stable d'une commande dans les réglages.
pub fn id(cmd: &Cmd) -> String {
    format!("{cmd:?}")
}

pub fn set_custom(list: &BTreeMap<String, String>) {
    CUSTOM.with_borrow_mut(|c| *c = list.iter().map(|(k, v)| (k.clone(), read_shortcut(v))).collect());
    REVISION.set(REVISION.get() + 1);
}

/// « Cmd+Shift+S ».
pub fn write_shortcut(s: &KeyboardShortcut) -> String {
    let m = s.modifiers;
    format!("{}{}{}{}", if m.command { "Cmd+" } else { "" }, if m.alt { "Alt+" } else { "" }, if m.shift { "Shift+" } else { "" }, s.logical_key.name())
}

pub fn read_shortcut(t: &str) -> Option<KeyboardShortcut> {
    let mut m = Modifiers::NONE;
    let mut rest = t;
    loop {
        rest = if let Some(r) = rest.strip_prefix("Cmd+") {
            m.command = true;
            r
        } else if let Some(r) = rest.strip_prefix("Alt+") {
            m.alt = true;
            r
        } else if let Some(r) = rest.strip_prefix("Shift+") {
            m.shift = true;
            r
        } else {
            return Key::from_name(rest).map(|k| KeyboardShortcut::new(m, k));
        };
    }
}

/// Touches que l'interface garde pour elle.
pub fn reserved(s: &KeyboardShortcut) -> bool {
    use Key::*;
    let plain = !s.modifiers.command && !s.modifiers.alt;
    let k = s.logical_key;
    plain && matches!(k, Escape | Enter | Tab | Space | Delete | Backspace | ArrowUp | ArrowDown | ArrowLeft | ArrowRight | Home | End)
        || s.modifiers.command && !s.modifiers.alt && matches!(k, C | X | V)
        || s.modifiers.command && matches!(k, Enter | Tab | Escape | Space)
}

/// Utilisable pendant la saisie d'un texte.
pub fn works_while_typing(s: &KeyboardShortcut) -> bool {
    s.modifiers.command || matches!(s.logical_key.name().strip_prefix('F'), Some(n) if n.parse::<u8>().is_ok())
}

fn is_digit(k: Key) -> bool {
    use Key::*;
    matches!(k, Num0 | Num1 | Num2 | Num3 | Num4 | Num5 | Num6 | Num7 | Num8 | Num9)
}

/// Chiffres et crochets comptent par leur place sur le clavier : sur un AZERTY, la touche « 3 »
/// donne un guillemet, et les crochets sont inaccessibles avec ⌘.
pub fn place(key: Key, physical: Option<Key>) -> Key {
    physical.filter(|p| is_digit(*p) || matches!(p, Key::OpenBracket | Key::CloseBracket)).unwrap_or(key)
}

/// Cette frappe est-elle ce raccourci ?
pub fn hit(s: &KeyboardShortcut, key: Key, physical: Option<Key>, m: Modifiers) -> bool {
    let k = place(key, physical);
    let same = k == s.logical_key || s.logical_key == Key::Plus && k == Key::Equals || s.logical_key == Key::Slash && k == Key::Questionmark;
    // Maj ne change rien aux chiffres, ni à « + » et « / », qui en ont besoin sur certains claviers.
    let free = is_digit(k) || matches!(s.logical_key, Key::Plus | Key::Slash);
    same && m.command == s.modifiers.command && m.alt == s.modifiers.alt && (free || m.shift == s.modifiers.shift) && (m.command || !m.ctrl)
}

/// Raccourci en vigueur.
pub fn shortcut(cmd: &Cmd) -> Option<KeyboardShortcut> {
    CUSTOM.with_borrow(|c| if c.is_empty() { None } else { c.get(&id(cmd)).copied() }).unwrap_or_else(|| default_shortcut(cmd))
}

/// Commande, autre que `but`, qui utilise ce raccourci.
pub fn owner(s: &KeyboardShortcut, but: &Cmd) -> Option<Cmd> {
    bindable().into_iter().find(|c| c != but && shortcut(c).as_ref() == Some(s))
}

/// Raccourcis de Lightroom Classic.
pub fn default_shortcut(cmd: &Cmd) -> Option<KeyboardShortcut> {
    const DIGITS: [Key; 10] = [Key::Num0, Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
    const NO: Modifiers = Modifiers::NONE;
    let (m, k) = match cmd {
        Cmd::AddFolder => (CMD, Key::O),
        Cmd::Import => (CMD_SHIFT, Key::I),
        Cmd::SortFiles => (CMD_SHIFT, Key::R),
        Cmd::MoveTo => (CMD_SHIFT, Key::M),
        Cmd::RenameFiles => (NO, Key::F2),
        Cmd::Duplicates => (CMD_SHIFT, Key::D),
        Cmd::Frames => (CMD_SHIFT, Key::F),
        Cmd::ExportFrames => (CMD_SHIFT, Key::E),
        Cmd::SaveMetadata => (CMD, Key::S),
        Cmd::Reveal => (CMD, Key::R),
        Cmd::Settings => (CMD, Key::Comma),
        Cmd::Cheat => (CMD, Key::Slash),
        Cmd::Quit => (CMD, Key::Q),
        Cmd::Undo => (CMD, Key::Z),
        Cmd::Redo => (CMD_SHIFT, Key::Z),
        Cmd::SelectAll => (CMD, Key::A),
        Cmd::Deselect => (CMD, Key::D),
        Cmd::Flag(Flag::Pick) => (NO, Key::P),
        Cmd::Flag(Flag::Reject) => (NO, Key::X),
        Cmd::Flag(Flag::None) => (NO, Key::U),
        Cmd::Rating(n @ 0..=5) => (NO, DIGITS[*n as usize]),
        Cmd::Label(Some(Label::Red)) => (NO, Key::Num6),
        Cmd::Label(Some(Label::Yellow)) => (NO, Key::Num7),
        Cmd::Label(Some(Label::Green)) => (NO, Key::Num8),
        Cmd::Label(Some(Label::Blue)) => (NO, Key::Num9),
        Cmd::RotateLeft => (CMD, Key::OpenBracket),
        Cmd::RotateRight => (CMD, Key::CloseBracket),
        Cmd::Keywords => (CMD, Key::K),
        Cmd::Grid => (NO, Key::G),
        Cmd::Loupe => (NO, Key::E),
        Cmd::Compare => (NO, Key::C),
        Cmd::Survey => (NO, Key::N),
        Cmd::Quick => (NO, Key::B),
        Cmd::NewCollection => (CMD, Key::N),
        Cmd::Stack => (CMD, Key::G),
        Cmd::Unstack => (CMD_SHIFT, Key::G),
        Cmd::StackToggle => (NO, Key::S),
        Cmd::StackCover => (Modifiers::SHIFT, Key::S),
        Cmd::FullScreen => (NO, Key::F),
        Cmd::Zoom => (NO, Key::Z),
        Cmd::Bigger => (NO, Key::Plus),
        Cmd::Smaller => (NO, Key::Minus),
        Cmd::Search => (CMD, Key::F),
        Cmd::FilterBar => (CMD, Key::L),
        Cmd::Overlays => (NO, Key::I),
        Cmd::Filmstrip => (NO, Key::F6),
        Cmd::LeftPanel => (NO, Key::F7),
        Cmd::RightPanel => (NO, Key::F8),
        _ => return None,
    };
    Some(KeyboardShortcut::new(m, k))
}

pub fn shortcut_text(cmd: &Cmd) -> String {
    shortcut(cmd).map(|s| keys_text(&s)).unwrap_or_default()
}

pub fn keys_text(s: &KeyboardShortcut) -> String {
    let m = s.modifiers;
    let key = match s.logical_key {
        Key::ArrowUp => "↑",
        Key::ArrowDown => "↓",
        Key::Plus => "+",
        Key::Minus => "-",
        Key::Comma => ",",
        Key::Slash => "/",
        Key::Backslash => "\\",
        Key::OpenBracket => "[",
        Key::CloseBracket => "]",
        k => k.name(),
    };
    if cfg!(target_os = "macos") {
        format!("{}{}{}{key}", if m.alt { "⌥" } else { "" }, if m.shift { "⇧" } else { "" }, if m.command { "⌘" } else { "" })
    } else {
        format!("{}{}{}{key}", if m.command { "Ctrl+" } else { "" }, if m.alt { "Alt+" } else { "" }, if m.shift { tr("Maj+") } else { "" })
    }
}

/// Toutes les commandes auxquelles on peut donner un raccourci.
pub fn bindable() -> Vec<Cmd> {
    use Cmd::*;
    let mut v = vec![Flag(shelfcraft_core::Flag::Pick), Flag(shelfcraft_core::Flag::Reject), Flag(shelfcraft_core::Flag::None)];
    v.extend((0..=5).map(Rating));
    v.extend(shelfcraft_core::Label::ALL.map(|l| Label(Some(l))));
    v.extend([Label(None), RotateLeft, RotateRight, Keywords, AutoAdvance, Quick, Grid, Loupe, Compare, Survey, FullScreen, Zoom, Bigger, Smaller, Search, ClearFilters, FilterBar, LeftPanel, RightPanel, Panels, Filmstrip, Overlays]);
    v.extend(crate::docks::Pane::PANELS.map(Pane));
    v.extend((0..BUILTIN.len()).map(Space));
    v.extend([SaveSpace, ResetSpace, NewCollection, NewSmart, NewSet, ExportCollections, ImportCollections, Stack, Unstack, StackToggle, StackCover, StacksOpen, StacksClose, Pairs]);
    v.extend([Undo, Redo, SelectAll, Deselect, AddFolder, Import, Imports, SortFiles, MoveTo, Operations, RenameFiles, RotateFiles, EmbedNotes, Duplicates, Frames, ExportFrames, Rescan, Catalog, SaveMetadata, Reveal, ForgetMissing, Settings, Shortcuts, Cheat, Welcome, Guide, Updates, Agents, About, Quit]);
    v.extend(SortKey::ALL.map(Sort));
    v.push(SortReverse);
    v
}

pub fn label(cmd: &Cmd) -> String {
    match cmd {
        Cmd::AddFolder => tr("Ajouter un dossier…"),
        Cmd::Import => tr("Importer des photos…"),
        Cmd::Imports => tr("Historique des imports…"),
        Cmd::SortFiles => tr("Ranger par règles…"),
        Cmd::MoveTo => tr("Déplacer vers un dossier…"),
        Cmd::Operations => tr("Journal des opérations…"),
        Cmd::RenameFiles => tr("Renommer les fichiers…"),
        Cmd::RotateFiles => tr("Pivoter dans les fichiers…"),
        Cmd::EmbedNotes => tr("Écrire les notes dans les photos…"),
        Cmd::Duplicates => tr("Chercher les doublons…"),
        Cmd::Frames => tr("Cadres"),
        Cmd::ExportFrames => tr("Exporter les cadres…"),
        Cmd::Rescan => tr("Actualiser les dossiers"),
        Cmd::Catalog => tr("Catalogue et sauvegardes…"),
        Cmd::SaveMetadata => tr("Enregistrer les métadonnées"),
        Cmd::Reveal => tr("Montrer dans le Finder"),
        Cmd::ForgetMissing => tr("Oublier les photos manquantes…"),
        Cmd::Settings => tr("Préférences…"),
        Cmd::Quit => tr("Quitter ShelfCraft"),
        Cmd::Undo => tr("Annuler##défaire"),
        Cmd::Redo => tr("Rétablir"),
        Cmd::SelectAll => tr("Tout sélectionner"),
        Cmd::Deselect => tr("Désélectionner"),
        Cmd::Flag(Flag::Pick) => tr("Retenir"),
        Cmd::Flag(Flag::Reject) => tr("Rejeter"),
        Cmd::Flag(Flag::None) => tr("Retirer le drapeau"),
        Cmd::Rating(0) => tr("Aucune étoile"),
        Cmd::Rating(n) => return shelfcraft_core::tn!(*n as usize, "{n} étoile", "{n} étoiles"),
        Cmd::Label(Some(l)) => return tf!("Couleur : {nom}", nom = l.name()),
        Cmd::Label(None) => tr("Retirer la couleur"),
        Cmd::RotateLeft => tr("Pivoter à gauche"),
        Cmd::RotateRight => tr("Pivoter à droite"),
        Cmd::Keywords => tr("Ajouter des mots-clés"),
        Cmd::AutoAdvance => tr("Avance automatique"),
        Cmd::Grid => tr("Grille"),
        Cmd::Loupe => tr("Loupe"),
        Cmd::Compare => tr("Comparaison"),
        Cmd::Survey => tr("Ensemble"),
        Cmd::Quick => tr("Ajouter à la collection rapide, ou retirer"),
        Cmd::NewCollection => tr("Nouvelle collection…"),
        Cmd::NewSmart => tr("Nouvelle collection dynamique…"),
        Cmd::NewSet => tr("Nouvel ensemble…"),
        Cmd::ExportCollections => tr("Exporter les collections…"),
        Cmd::ImportCollections => tr("Importer des collections…"),
        Cmd::Stack => tr("Empiler"),
        Cmd::Unstack => tr("Défaire la pile"),
        Cmd::StackToggle => tr("Ouvrir ou fermer la pile"),
        Cmd::StackCover => tr("Mettre sur le dessus de la pile"),
        Cmd::StacksOpen => tr("Ouvrir toutes les piles"),
        Cmd::StacksClose => tr("Fermer toutes les piles"),
        Cmd::Pairs => tr("Grouper les RAW et leurs JPEG"),
        Cmd::Panels => tr("Tous les panneaux"),
        Cmd::Pane(p) => return tf!("Panneau « {nom} »", nom = p.title()),
        Cmd::Space(k) => return tf!("Espace « {nom} »", nom = BUILTIN.get(*k).map_or("?", |b| tr(b.1))),
        Cmd::SaveSpace => tr("Enregistrer l'espace de travail…"),
        Cmd::DeleteSpace(n) => return tf!("Supprimer « {nom} »", nom = n),
        Cmd::ResetSpace => tr("Rétablir cet espace"),
        Cmd::FullScreen => tr("Plein écran"),
        Cmd::Zoom => tr("Zoom ajusté / 100 %"),
        Cmd::Bigger => tr("Agrandir les vignettes"),
        Cmd::Smaller => tr("Réduire les vignettes"),
        Cmd::Search => tr("Rechercher partout"),
        Cmd::ClearFilters => tr("Effacer les filtres"),
        Cmd::FilterBar => tr("Barre de filtres"),
        Cmd::LeftPanel => tr("Panneaux de gauche"),
        Cmd::RightPanel => tr("Panneaux de droite"),
        Cmd::Filmstrip => tr("Pellicule"),
        Cmd::Overlays => tr("Infos sur les photos"),
        Cmd::Sort(k) => return tf!("Trier par {critère}", critère = k.name().to_lowercase()),
        Cmd::SortReverse => tr("Inverser le tri"),
        Cmd::Shortcuts => tr("Modifier les raccourcis…"),
        Cmd::Cheat => tr("Aide-mémoire des raccourcis"),
        Cmd::Welcome => tr("Revoir l'accueil…"),
        Cmd::Guide => tr("Guide sur Internet"),
        Cmd::Updates => tr("Rechercher une mise à jour…"),
        Cmd::Agents => tr("Agents IA…"),
        Cmd::About => tr("À propos de ShelfCraft"),
    }
    .into()
}

/// Ce dont les menus dépendent ; le menu natif est reconstruit quand cela change.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuState {
    pub undo: Option<String>,
    pub redo: Option<String>,
    pub sort: shelfcraft_core::Sort,
    pub filter_bar: bool,
    pub left: bool,
    pub right: bool,
    pub filmstrip: bool,
    pub overlays: bool,
    pub pairs: bool,
    pub panes: Vec<Pane>,
    pub spaces: Vec<String>,
    pub space: Option<usize>,
    pub auto_advance: bool,
    pub lang: Lang,
    /// Change avec les raccourcis.
    pub keys: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Top {
    File,
    Edit,
    Photo,
    View,
    Window,
    Help,
}

pub fn revision() -> u64 {
    REVISION.get()
}

pub fn menus(st: &MenuState) -> Vec<(Top, &'static str, Vec<Entry>)> {
    use Entry::Sep;
    let i = |cmd: Cmd| Entry::Item { label: label(&cmd), cmd, checked: None };
    let chk = |cmd: Cmd, on: bool| Entry::Item { label: label(&cmd), cmd, checked: Some(on) };
    let step = |cmd: Cmd, what: &Option<String>| Entry::Item { label: what.as_ref().map_or_else(|| label(&cmd), |w| format!("{} : {w}", label(&cmd))), cmd, checked: None };
    let mut sort: Vec<Entry> = SortKey::ALL.map(|k| Entry::Item { label: k.name().into(), cmd: Cmd::Sort(k), checked: Some(st.sort.key == k) }).into();
    sort.extend([Sep, chk(Cmd::SortReverse, st.sort.descending)]);
    let panes = Pane::PANELS.map(|p| Entry::Item { label: p.title().into(), cmd: Cmd::Pane(p), checked: Some(st.panes.contains(&p)) });
    let mut spaces: Vec<Entry> = st.spaces.iter().enumerate().map(|(k, n)| Entry::Item { label: n.clone(), cmd: Cmd::Space(k), checked: Some(st.space == Some(k)) }).collect();
    spaces.extend([Sep, i(Cmd::SaveSpace), i(Cmd::ResetSpace)]);
    let own: Vec<Entry> = st.spaces.iter().skip(BUILTIN.len()).map(|n| Entry::Item { label: n.clone(), cmd: Cmd::DeleteSpace(n.clone()), checked: None }).collect();
    if !own.is_empty() {
        spaces.push(Entry::Sub(tr("Supprimer un espace").into(), own));
    }
    vec![
        (Top::File, tr("Fichier"), vec![i(Cmd::Import), i(Cmd::Imports), Sep, i(Cmd::SortFiles), i(Cmd::MoveTo), i(Cmd::RenameFiles), i(Cmd::Duplicates), i(Cmd::Operations), Sep, i(Cmd::Frames), i(Cmd::ExportFrames), Sep, i(Cmd::AddFolder), i(Cmd::Rescan), Sep, i(Cmd::NewCollection), i(Cmd::NewSmart), i(Cmd::NewSet), i(Cmd::ExportCollections), i(Cmd::ImportCollections), Sep, i(Cmd::SaveMetadata), i(Cmd::Catalog), Sep, i(Cmd::Reveal), i(Cmd::ForgetMissing)]),
        (Top::Edit, tr("Édition"), vec![step(Cmd::Undo, &st.undo), step(Cmd::Redo, &st.redo), Sep, i(Cmd::SelectAll), i(Cmd::Deselect), Sep, i(Cmd::Search)]),
        (
            Top::Photo,
            tr("Photo"),
            vec![
                i(Cmd::Flag(Flag::Pick)),
                i(Cmd::Flag(Flag::Reject)),
                i(Cmd::Flag(Flag::None)),
                Sep,
                Entry::Sub(tr("Note").into(), (0..=5).rev().map(|n| i(Cmd::Rating(n))).collect()),
                Entry::Sub(tr("Couleur").into(), Label::ALL.into_iter().map(Some).chain([None]).map(|l| i(Cmd::Label(l))).collect()),
                Sep,
                i(Cmd::RotateLeft),
                i(Cmd::RotateRight),
                i(Cmd::RotateFiles),
                i(Cmd::EmbedNotes),
                Sep,
                i(Cmd::Keywords),
                i(Cmd::Quick),
                Sep,
                Entry::Sub(tr("Piles").into(), vec![i(Cmd::Stack), i(Cmd::Unstack), Sep, i(Cmd::StackToggle), i(Cmd::StackCover), Sep, i(Cmd::StacksOpen), i(Cmd::StacksClose), Sep, chk(Cmd::Pairs, st.pairs)]),
                Sep,
                chk(Cmd::AutoAdvance, st.auto_advance),
            ],
        ),
        (
            Top::View,
            tr("Affichage"),
            vec![
                i(Cmd::Grid),
                i(Cmd::Loupe),
                i(Cmd::Compare),
                i(Cmd::Survey),
                i(Cmd::FullScreen),
                i(Cmd::Zoom),
                Sep,
                Entry::Sub(tr("Trier par").into(), sort),
                i(Cmd::Bigger),
                i(Cmd::Smaller),
                Sep,
                chk(Cmd::FilterBar, st.filter_bar),
                i(Cmd::ClearFilters),
                Sep,
                Entry::Sub(tr("Panneaux").into(), panes.into()),
                Entry::Sub(tr("Espaces de travail").into(), spaces),
                chk(Cmd::LeftPanel, st.left),
                chk(Cmd::RightPanel, st.right),
                i(Cmd::Panels),
                chk(Cmd::Filmstrip, st.filmstrip),
                chk(Cmd::Overlays, st.overlays),
            ],
        ),
        (Top::Window, tr("Fenêtre"), vec![]),
        (Top::Help, tr("Aide"), vec![i(Cmd::Cheat), i(Cmd::Shortcuts), Sep, i(Cmd::Guide), i(Cmd::Welcome), i(Cmd::Agents), Sep, i(Cmd::Updates)]),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raccourcis_uniques_et_relus() {
        set_custom(&Default::default());
        let all = bindable();
        for (k, c) in all.iter().enumerate() {
            let Some(s) = shortcut(c) else { continue };
            assert_eq!(read_shortcut(&write_shortcut(&s)), Some(s));
            assert!(!reserved(&s), "{c:?}");
            assert!(all[k + 1..].iter().all(|o| shortcut(o) != Some(s)), "{c:?} en double");
        }
    }

    #[test]
    fn clavier_azerty() {
        let s = |c| default_shortcut(&c).unwrap();
        // La touche « 3 » d'un AZERTY, sans Maj, donne un guillemet.
        assert!(hit(&s(Cmd::Rating(3)), Key::Quote, Some(Key::Num3), Modifiers::NONE));
        // « ! » sur la touche 8.
        assert!(hit(&s(Cmd::Label(Some(Label::Green))), Key::Exclamationmark, Some(Key::Num8), Modifiers::NONE));
        // ⌘ et la touche à droite du P.
        assert!(hit(&s(Cmd::RotateLeft), Key::OpenBracket, Some(Key::OpenBracket), Modifiers::COMMAND));
        // Z et X suivent la lettre, pas la place.
        assert!(hit(&s(Cmd::Zoom), Key::Z, Some(Key::W), Modifiers::NONE));
        assert!(!hit(&s(Cmd::Zoom), Key::W, Some(Key::Z), Modifiers::NONE));
        assert!(!hit(&s(Cmd::Undo), Key::Z, None, CMD_SHIFT));
        // « / » demande Maj sur un AZERTY, pas sur un QWERTY.
        assert!(hit(&s(Cmd::Cheat), Key::Slash, Some(Key::Period), CMD_SHIFT) && hit(&s(Cmd::Cheat), Key::Slash, None, CMD));
    }

    /// Toute commande se trouve dans un menu, une seule fois.
    #[test]
    fn menus_complets() {
        fn walk(l: &[Entry], out: &mut Vec<String>) {
            for e in l {
                match e {
                    Entry::Item { cmd, .. } => out.push(id(cmd)),
                    Entry::Sub(_, l) => walk(l, out),
                    Entry::Sep => {}
                }
            }
        }
        let st = MenuState { undo: None, redo: None, sort: Default::default(), filter_bar: true, left: true, right: true, filmstrip: true, overlays: true, pairs: true, panes: vec![], spaces: BUILTIN.map(|b| b.1.to_string()).into(), space: None, auto_advance: false, lang: Lang::FR, keys: 0 };
        let mut seen = Vec::new();
        menus(&st).iter().for_each(|m| walk(&m.2, &mut seen));
        // Dans le menu de l'app.
        seen.extend([Cmd::Settings, Cmd::About, Cmd::Quit].map(|c| id(&c)));
        for c in bindable() {
            assert_eq!(seen.iter().filter(|s| **s == id(&c)).count(), 1, "{c:?}");
        }
    }
}
