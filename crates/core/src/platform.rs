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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Volume {
    /// Identifiant stable du volume : son UUID, jamais son nom ni son point de montage.
    pub uuid: String,
    pub name: String,
    pub mount: PathBuf,
    /// Peut être débranché ou éjecté : carte, disque externe, image disque. Pas un partage réseau.
    pub removable: bool,
    /// Image disque d'un logiciel, carte verrouillée…
    pub read_only: bool,
}

pub trait Platform: Send + Sync {
    /// Volumes montés en ce moment.
    fn volumes(&self) -> Vec<Volume>;
    /// Décode un HEIC, au plus `max` pixels de grand côté, sans appliquer l'orientation EXIF.
    fn decode_heic(&self, path: &Path, max: u32) -> Result<Pixels, String>;
    /// Montre le fichier dans le Finder.
    fn reveal(&self, _path: &Path) {}
    /// Démonte le disque pour qu'on puisse le retirer. Peut prendre plusieurs secondes.
    fn eject(&self, _mount: &Path) -> Result<(), String> {
        Err(crate::tr("Ce système ne permet pas d'éjecter un disque depuis ShelfCraft.").into())
    }
    /// Met un fichier à la Corbeille. Jamais de suppression définitive.
    fn trash(&self, _path: &Path) -> Result<(), String> {
        Err(crate::tr("Ce système n'a pas de Corbeille accessible.").into())
    }
    /// Comme `trash`, et dit où le fichier se trouve maintenant, pour pouvoir le reprendre.
    fn trash_to(&self, path: &Path) -> Result<Option<PathBuf>, String> {
        self.trash(path).map(|_| None)
    }
    /// Donne à `to` les dates, les droits et les étiquettes du Finder de `from`.
    fn copy_attributes(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        let m = std::fs::metadata(from)?;
        let f = std::fs::File::options().write(true).open(to)?;
        f.set_times(std::fs::FileTimes::new().set_modified(m.modified()?))?;
        f.set_permissions(m.permissions())
    }
    /// Renomme ou déplace sur le même disque, sans jamais remplacer un fichier.
    fn rename_new(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        rename_new(from, to)
    }
    /// Place libre sur le disque qui contient `path`.
    fn free_space(&self, _path: &Path) -> Option<u64> {
        None
    }
    /// Demande que ce fichier se lise et s'écrive sans passer par la mémoire du système : relire une
    /// copie doit relire le disque.
    fn uncached(&self, _file: &std::fs::File) {}
    /// Empêche la mise en veille tant que la valeur existe.
    fn keep_awake(&self) -> Option<Box<dyn Send>> {
        None
    }
    /// Écart entre l'heure locale et l'heure universelle à cette date, en secondes.
    fn local_offset(&self, _secs: i64) -> i64 {
        0
    }
    /// Verr. Maj est enclenché.
    fn caps_lock(&self) -> bool {
        false
    }
    /// L'écran attend du Display P3 (sinon du sRGB).
    fn wide_color(&self) -> bool {
        false
    }
}

/// Système sans intégration : un seul volume, la racine ; sous Windows, un par lettre.
pub struct Neutral;

impl Platform for Neutral {
    #[cfg(windows)]
    fn volumes(&self) -> Vec<Volume> {
        // Les chemins complets y commencent par « \\\\?\\ » : c'est la forme que rend `canonicalize`.
        ('A'..='Z').map(|l| (l, PathBuf::from(format!("{l}:\\")))).filter_map(|(l, p)| Some((l, p.canonicalize().ok()?))).map(|(l, mount)| Volume { uuid: format!("lettre-{l}"), name: format!("{l}:"), mount, removable: false, read_only: false }).collect()
    }
    #[cfg(not(windows))]
    fn volumes(&self) -> Vec<Volume> {
        vec![Volume { uuid: "root".into(), name: "/".into(), mount: PathBuf::from("/"), removable: false, read_only: false }]
    }
    fn decode_heic(&self, _path: &Path, _max: u32) -> Result<Pixels, String> {
        Err(crate::tr("Le format HEIC n'est pas pris en charge sur ce système.").into())
    }
}

/// Réserve le nom avec un fichier vide, que l'on ne peut créer que s'il n'existe pas, puis le
/// remplace : rien d'autre n'est écrasé.
pub fn rename_new(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::symlink_metadata(from)?;
    std::fs::File::options().write(true).create_new(true).open(to)?;
    std::fs::rename(from, to).inspect_err(|_| drop(std::fs::remove_file(to)))
}

/// Volume qui contient `path` : le point de montage le plus long.
pub fn volume_of<'a>(list: &'a [Volume], path: &Path) -> Option<&'a Volume> {
    list.iter().filter(|v| path.starts_with(&v.mount)).max_by_key(|v| v.mount.components().count())
}
