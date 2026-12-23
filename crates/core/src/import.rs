//! Import : ce que l'utilisateur choisit, et le journal des imports faits.

use crate::rename::DateStyle;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImportMode {
    /// Copier vers un dossier, puis l'indexer.
    #[default]
    Copy,
    /// Suivre les photos là où elles sont.
    Index,
}

/// Que faire quand un disque inconnu est branché.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Offer {
    #[default]
    Window,
    /// Un bandeau, qui n'interrompt pas le tri.
    Banner,
    Never,
}

/// Choix retenu pour un volume.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OnPlug {
    #[default]
    Ask,
    Index,
    Ignore,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VolumeRule {
    /// Dernier nom connu, pour la liste des préférences.
    pub name: String,
    pub on_plug: OnPlug,
}

/// Modèle de nom enregistré.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NamedTemplate {
    pub name: String,
    pub text: String,
    /// Jeu de règles proposé après l'import ; vide : aucun.
    pub rules: String,
}

/// Derniers choix de la fenêtre d'import. Le renommage n'en fait pas partie : il se coche à chaque fois.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ImportPrefs {
    pub dest: Option<PathBuf>,
    pub subfolders: bool,
    pub folders: String,
    pub rename: String,
    pub date: DateStyle,
    pub project: String,
    pub templates: Vec<NamedTemplate>,
    /// Jeu de règles à simuler à la fin de l'import ; vide : aucun.
    pub rules: String,
}

impl Default for ImportPrefs {
    fn default() -> Self {
        ImportPrefs { dest: None, subfolders: true, folders: "{année}/{année}-{mois}-{jour}".into(), rename: "{date}_{compteur}".into(), date: DateStyle::default(), project: String::new(), templates: Vec::new(), rules: String::new() }
    }
}

/// Une copie à faire.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImportOptions {
    pub mode: ImportMode,
    pub dest: PathBuf,
    /// Modèle des sous-dossiers ; vide : aucun.
    pub folders: String,
    /// `None` : les noms d'origine sont gardés.
    pub rename: Option<String>,
    pub date: DateStyle,
    pub project: String,
    /// Premier numéro de `{compteur}`.
    pub first: u32,
    pub keywords: Vec<String>,
}

impl Default for ImportOptions {
    fn default() -> Self {
        ImportOptions { mode: ImportMode::Copy, dest: PathBuf::new(), folders: String::new(), rename: None, date: DateStyle::default(), project: String::new(), first: 1, keywords: Vec::new() }
    }
}

/// Un import fait.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Import {
    pub id: i64,
    /// Secondes depuis 1970, heure universelle.
    pub at: i64,
    /// Nom du disque d'origine.
    pub volume: String,
    /// Dossier de destination, ou dossier indexé sur place.
    pub dest: String,
    pub mode: ImportMode,
    pub photos: usize,
    pub errors: usize,
    pub agent: bool,
}

/// Un import de moins de 30 jours est « récent ».
pub const RECENT: i64 = 30 * 86_400;
