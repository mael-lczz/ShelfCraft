//! Réglages et emplacements des fichiers de l'app.

use crate::{Access, Field, ImportPrefs, Lang, Offer, Sort, VolumeRule};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Dossier imposé, pour les tests et les mesures.
pub const HOME_VAR: &str = "SHELFCRAFT_HOME";

fn forced() -> Option<PathBuf> {
    std::env::var_os(HOME_VAR).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// Catalogue et réglages : `~/Library/Application Support/ShelfCraft`.
pub fn data_dir() -> PathBuf {
    forced().unwrap_or_else(|| dirs::data_dir().unwrap_or_else(std::env::temp_dir).join("ShelfCraft"))
}

/// Vignettes : `~/Library/Caches/ShelfCraft`. Le système peut le vider ; tout y est régénérable.
pub fn cache_dir() -> PathBuf {
    forced().map_or_else(|| dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("ShelfCraft"), |h| h.join("cache"))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Dark,
    Light,
    System,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum XmpMode {
    /// Peu après chaque changement.
    #[default]
    Auto,
    /// Avec « Enregistrer les métadonnées ».
    Manual,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// `None` : français.
    pub lang: Option<Lang>,
    pub theme: Theme,
    /// Taille maximale du cache, en Mo.
    pub cache_mb: u64,
    /// Sauvegardes du catalogue que l'on garde.
    pub backups: usize,
    pub xmp: XmpMode,
    /// Noms français des couleurs dans les XMP (Lightroom en français).
    pub french_labels: bool,
    /// Avance toujours après une note, même sans Verr. Maj.
    pub auto_advance: bool,
    /// Raccourcis modifiés : commande → « Cmd+Shift+S », vide pour aucun.
    pub shortcuts: BTreeMap<String, String>,
    pub sort: Sort,
    pub thumb: f32,
    pub filmstrip: bool,
    /// Infos sous les vignettes.
    pub overlays: bool,
    /// Infos posées sur la photo : 0 aucune, 1 ou 2 pour l'un des deux jeux.
    pub info: u8,
    pub info_sets: [Vec<Field>; 2],
    /// Panneau des métadonnées.
    pub fields: Vec<Field>,
    pub filter_bar: bool,
    /// Un RAW et son JPEG forment une pile.
    pub pairs: bool,
    /// L'accueil a été vu, ou passé.
    pub welcomed: bool,
    /// Chercher une nouvelle version chaque jour ; dernière réponse reçue, et version à ne plus proposer.
    pub updates: bool,
    pub updates_at: i64,
    pub updates_skip: String,
    /// La connexion des agents IA a été proposée.
    pub agents_asked: bool,
    /// Ce que les agents peuvent faire.
    pub agent_access: Access,
    /// Quand un disque est branché.
    pub offer: Offer,
    /// Choix par volume (UUID).
    pub volumes: BTreeMap<String, VolumeRule>,
    pub import: ImportPrefs,
    /// Dernier jeu de règles ouvert.
    pub last_rules: String,
    /// Cadre en cours de réglage, et le préréglage dont il vient.
    pub frame: crate::frame::Frame,
    pub frame_preset: String,
    /// Types de fichier dans lesquels les notes peuvent être écrites. Aucun par défaut.
    pub embed: Vec<crate::Kind>,
    /// Dernier modèle du renommage par lots.
    pub rename: String,
    /// Recherche de doublons : ressemblance exigée (0 stricte, 10 large), et analyse à reprendre.
    pub likeness: u8,
    pub duplicates_running: bool,
    pub merge_marks: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            lang: None,
            theme: Theme::Dark,
            cache_mb: 5000,
            backups: 7,
            xmp: XmpMode::Auto,
            french_labels: false,
            auto_advance: false,
            shortcuts: BTreeMap::new(),
            sort: Sort::default(),
            thumb: 190.0,
            filmstrip: true,
            overlays: true,
            info: 1,
            info_sets: crate::field::overlays(),
            fields: crate::field::panel(),
            filter_bar: true,
            pairs: true,
            welcomed: false,
            updates: true,
            updates_at: 0,
            updates_skip: String::new(),
            agents_asked: false,
            agent_access: Access::Full,
            offer: Offer::default(),
            volumes: BTreeMap::new(),
            import: ImportPrefs::default(),
            last_rules: String::new(),
            frame: crate::frame::Frame::default(),
            frame_preset: String::new(),
            embed: Vec::new(),
            rename: "{date}_{compteur}".into(),
            likeness: 4,
            duplicates_running: false,
            merge_marks: true,
        }
    }
}

impl Settings {
    fn path() -> PathBuf {
        data_dir().join("settings.json")
    }
    /// Un fichier absent ou illisible donne les réglages d'origine.
    pub fn load() -> Settings {
        std::fs::read(Self::path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    pub fn save(&self) -> Result<(), String> {
        let json = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        write_atomic(&Self::path(), &json).map_err(|e| format!("{} : {}", Self::path().display(), crate::io_text(&e)))
    }
    pub fn ui_lang(&self) -> Lang {
        self.lang.unwrap_or_else(|| if std::env::var_os("SHELFCRAFT_LANG").is_some() { Lang::system() } else { Lang::FR })
    }
}

/// Fichier temporaire dans le même dossier, synchronisé, puis renommé par-dessus.
pub fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let dir = path.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(".shelfcraft-{}-{}.tmp", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let res = (|| {
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        if let Ok(m) = std::fs::metadata(path) {
            let _ = f.set_permissions(m.permissions());
        }
        drop(f);
        std::fs::rename(&tmp, path)
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}
