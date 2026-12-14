//! Ce que ShelfCraft demande au système. `platform-macos` l'implémente ; `Neutral` est le repli.

use std::path::{Path, PathBuf};

/// Image décodée, RGBA 8 bits, dans l'espace de l'écran (Display P3 sur macOS, sRGB ailleurs).
#[derive(Clone, Default, PartialEq)]
pub struct Pixels {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

impl std::fmt::Debug for Pixels {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Pixels({}×{})", self.w, self.h)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Volume {
    /// Identifiant stable du volume : son UUID, jamais son nom ni son point de montage.
    pub uuid: String,
    pub name: String,
    pub mount: PathBuf,
    pub removable: bool,
}

pub trait Platform: Send + Sync {
    /// Volumes montés en ce moment.
    fn volumes(&self) -> Vec<Volume>;
    /// Décode un HEIC, au plus `max` pixels de grand côté, sans appliquer l'orientation EXIF.
    fn decode_heic(&self, path: &Path, max: u32) -> Result<Pixels, String>;
    /// Montre le fichier dans le Finder.
    fn reveal(&self, _path: &Path) {}
    /// Verr. Maj est enclenché.
    fn caps_lock(&self) -> bool {
        false
    }
    /// L'écran attend du Display P3 (sinon du sRGB).
    fn wide_color(&self) -> bool {
        false
    }
}

/// Système sans intégration : un seul volume, la racine.
pub struct Neutral;

impl Platform for Neutral {
    fn volumes(&self) -> Vec<Volume> {
        vec![Volume { uuid: "root".into(), name: "/".into(), mount: PathBuf::from("/"), removable: false }]
    }
    fn decode_heic(&self, _path: &Path, _max: u32) -> Result<Pixels, String> {
        Err(crate::tr("Le format HEIC n'est pas pris en charge sur ce système.").into())
    }
}

/// Volume qui contient `path` : le point de montage le plus long.
pub fn volume_of<'a>(list: &'a [Volume], path: &Path) -> Option<&'a Volume> {
    list.iter().filter(|v| path.starts_with(&v.mount)).max_by_key(|v| v.mount.components().count())
}
