//! Photos, marques, dossiers.

use crate::tr;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub type PhotoId = i64;
pub type FolderId = i64;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Flag {
    #[default]
    None,
    Pick,
    Reject,
}

impl Flag {
    pub const ALL: [Flag; 3] = [Flag::Pick, Flag::None, Flag::Reject];
    /// Valeur de `shelfcraft:flag` et de `lc:flag` (LightCraft).
    pub fn code(self) -> &'static str {
        match self {
            Flag::None => "none",
            Flag::Pick => "pick",
            Flag::Reject => "reject",
        }
    }
    pub fn from_code(s: &str) -> Option<Flag> {
        match s.trim().to_ascii_lowercase().as_str() {
            "none" | "unflagged" | "" => Some(Flag::None),
            "pick" | "picked" | "flagged" => Some(Flag::Pick),
            "reject" | "rejected" => Some(Flag::Reject),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Flag::None => tr("Sans drapeau"),
            Flag::Pick => tr("Retenue"),
            Flag::Reject => tr("Rejetée"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Label {
    Red,
    Yellow,
    Green,
    Blue,
    Purple,
}

impl Label {
    pub const ALL: [Label; 5] = [Label::Red, Label::Yellow, Label::Green, Label::Blue, Label::Purple];
    pub fn code(self) -> &'static str {
        match self {
            Label::Red => "red",
            Label::Yellow => "yellow",
            Label::Green => "green",
            Label::Blue => "blue",
            Label::Purple => "purple",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Label::Red => tr("Rouge"),
            Label::Yellow => tr("Jaune"),
            Label::Green => tr("Vert"),
            Label::Blue => tr("Bleu"),
            Label::Purple => tr("Violet"),
        }
    }
    /// Texte de `xmp:Label` : celui de Lightroom dans la langue voulue.
    pub fn xmp(self, french: bool) -> &'static str {
        match (self, french) {
            (Label::Red, false) => "Red",
            (Label::Yellow, false) => "Yellow",
            (Label::Green, false) => "Green",
            (Label::Blue, false) => "Blue",
            (Label::Purple, false) => "Purple",
            (Label::Red, true) => "Rouge",
            (Label::Yellow, true) => "Jaune",
            (Label::Green, true) => "Vert",
            (Label::Blue, true) => "Bleu",
            (Label::Purple, true) => "Violet",
        }
    }
    pub fn from_xmp(s: &str) -> Option<Label> {
        let s = s.trim().to_lowercase();
        Label::ALL.into_iter().find(|l| s == l.xmp(false).to_lowercase() || s == l.xmp(true).to_lowercase())
    }
}

/// Orientation EXIF, de 1 à 8.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "u8", into = "u8")]
pub struct Orientation(u8);

impl Default for Orientation {
    fn default() -> Self {
        Orientation(1)
    }
}
impl From<u8> for Orientation {
    fn from(v: u8) -> Self {
        Orientation(if (1..=8).contains(&v) { v } else { 1 })
    }
}
impl From<Orientation> for u8 {
    fn from(o: Orientation) -> u8 {
        o.0
    }
}

impl Orientation {
    pub fn get(self) -> u8 {
        self.0
    }
    /// Un quart de tour : la largeur et la hauteur s'échangent.
    pub fn swaps(self) -> bool {
        self.0 >= 5
    }
    /// Un quart de tour de plus, vers la droite.
    pub fn right(self) -> Self {
        Orientation([6, 7, 8, 5, 2, 3, 4, 1][self.0 as usize - 1])
    }
    pub fn left(self) -> Self {
        self.right().right().right()
    }
    /// Coin de l'image enregistrée (0 ou 1 sur chaque axe) montré au coin `(u, v)` de l'image droite.
    pub fn source(self, u: f32, v: f32) -> (f32, f32) {
        match self.0 {
            2 => (1.0 - u, v),
            3 => (1.0 - u, 1.0 - v),
            4 => (u, 1.0 - v),
            5 => (v, u),
            6 => (v, 1.0 - u),
            7 => (1.0 - v, 1.0 - u),
            8 => (1.0 - v, u),
            _ => (u, v),
        }
    }
}

/// Ce que l'utilisateur décide : tout ce qui va dans le XMP.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Marks {
    /// De 0 à 5.
    pub rating: u8,
    pub flag: Flag,
    pub label: Option<Label>,
    /// Remplace l'orientation de l'appareil ; `None` : celle du fichier.
    pub orientation: Option<Orientation>,
    /// Triés, sans doublon (`keywords::tidy`).
    pub keywords: Vec<String>,
}

impl Marks {
    /// Fusion à trois : `self` et `theirs` partent de `base`. Un champ changé des deux côtés garde
    /// la valeur de `self`. Renvoie le résultat et s'il y a eu conflit.
    pub fn merge(&self, base: &Marks, theirs: &Marks) -> (Marks, bool) {
        let mut conflict = false;
        fn pick<T: Clone + PartialEq>(ours: &T, base: &T, theirs: &T, conflict: &mut bool) -> T {
            if theirs == base || ours == theirs {
                return ours.clone();
            }
            if ours == base {
                return theirs.clone();
            }
            *conflict = true;
            ours.clone()
        }
        let c = &mut conflict;
        let mut out = Marks {
            rating: pick(&self.rating, &base.rating, &theirs.rating, c),
            flag: pick(&self.flag, &base.flag, &theirs.flag, c),
            label: pick(&self.label, &base.label, &theirs.label, c),
            orientation: pick(&self.orientation, &base.orientation, &theirs.orientation, c),
            keywords: Vec::new(),
        };
        // Les ajouts et les retraits de chaque côté se cumulent.
        let mut k: Vec<String> = theirs.keywords.iter().filter(|k| !base.keywords.contains(k) || self.keywords.contains(k)).cloned().collect();
        k.extend(self.keywords.iter().filter(|k| !base.keywords.contains(k)).cloned());
        out.keywords = crate::keywords::tidy(k);
        (out, conflict)
    }
}

/// Famille de format, d'après l'extension.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Jpeg,
    Png,
    Tiff,
    Heic,
    Dng,
    Rw2,
    Cr2,
    Cr3,
    /// Les autres RAW, lus de la même façon mais sans fichier de test.
    Raw,
}

impl Kind {
    pub const ALL: [Kind; 9] = [Kind::Jpeg, Kind::Png, Kind::Tiff, Kind::Heic, Kind::Dng, Kind::Rw2, Kind::Cr2, Kind::Cr3, Kind::Raw];
    pub fn from_name(name: &str) -> Option<Kind> {
        let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
        Some(match ext.as_str() {
            "jpg" | "jpeg" | "jpe" => Kind::Jpeg,
            "png" => Kind::Png,
            "tif" | "tiff" => Kind::Tiff,
            "heic" | "heif" | "hif" => Kind::Heic,
            "dng" => Kind::Dng,
            "rw2" | "raw" | "rwl" => Kind::Rw2,
            "cr2" => Kind::Cr2,
            "cr3" => Kind::Cr3,
            "nef" | "nrw" | "arw" | "sr2" | "srf" | "orf" | "raf" | "pef" | "srw" | "3fr" | "iiq" | "erf" | "mrw" | "x3f" | "mef" | "mos" => Kind::Raw,
            _ => return None,
        })
    }
    pub fn code(self) -> &'static str {
        match self {
            Kind::Jpeg => "jpeg",
            Kind::Png => "png",
            Kind::Tiff => "tiff",
            Kind::Heic => "heic",
            Kind::Dng => "dng",
            Kind::Rw2 => "rw2",
            Kind::Cr2 => "cr2",
            Kind::Cr3 => "cr3",
            Kind::Raw => "raw",
        }
    }
    pub fn from_code(c: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.code() == c)
    }
    pub fn name(self) -> &'static str {
        match self {
            Kind::Raw => tr("Autres RAW"),
            Kind::Jpeg => "JPEG",
            Kind::Png => "PNG",
            Kind::Tiff => "TIFF",
            Kind::Heic => "HEIC",
            Kind::Dng => "DNG",
            Kind::Rw2 => "RW2",
            Kind::Cr2 => "CR2",
            Kind::Cr3 => "CR3",
        }
    }
    /// Un RAW d'appareil : Lightroom lit le `.xmp` posé à côté.
    pub fn is_raw(self) -> bool {
        matches!(self, Kind::Dng | Kind::Rw2 | Kind::Cr2 | Kind::Cr3 | Kind::Raw)
    }
}

/// Prise de vue, lue dans le fichier.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shot {
    /// Date locale de l'appareil (`date`).
    pub taken: Option<i64>,
    pub camera: Option<Arc<str>>,
    pub lens: Option<Arc<str>>,
    pub focal: Option<f32>,
    pub aperture: Option<f32>,
    /// Temps de pose en secondes.
    pub shutter: Option<f32>,
    pub iso: Option<u32>,
    pub ev: Option<f32>,
    pub gps: Option<(f64, f64)>,
    /// Dimensions enregistrées, avant orientation.
    pub width: u32,
    pub height: u32,
    pub orientation: Orientation,
    /// Dimensions de la plus grande image lisible (JPEG embarqué pour un RAW).
    pub preview: (u32, u32),
}

impl Shot {
    pub fn shutter_text(&self) -> Option<String> {
        let s = self.shutter.filter(|s| *s > 0.0)?;
        Some(if s < 0.3 { format!("1/{} s", (1.0 / s).round()) } else { format!("{} s", crate::i18n::ui().number(s as f64, 1)) })
    }
    pub fn aperture_text(&self) -> Option<String> {
        self.aperture.filter(|a| *a > 0.0).map(|a| format!("f/{}", crate::i18n::ui().number(a as f64, 1)))
    }
    pub fn focal_text(&self) -> Option<String> {
        self.focal.filter(|a| *a > 0.0).map(|a| format!("{} mm", crate::i18n::ui().number(a as f64, 1)))
    }
    pub fn iso_text(&self) -> Option<String> {
        self.iso.filter(|a| *a > 0).map(|i| format!("ISO {i}"))
    }
    /// « 35 mm  f/1.8  1/250 s  ISO 400 ».
    pub fn summary(&self) -> String {
        [self.focal_text(), self.aperture_text(), self.shutter_text(), self.iso_text()].into_iter().flatten().collect::<Vec<_>>().join("  ")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Photo {
    pub id: PhotoId,
    pub folder: FolderId,
    pub name: String,
    pub kind: Kind,
    pub size: u64,
    /// Date de modification, en nanosecondes : elle dit si le fichier a changé.
    pub mtime: i64,
    pub added: i64,
    /// Empreinte rapide : taille, début et fin du fichier. 0 : pas encore calculée.
    pub print: u64,
    /// Lue, avec sa vignette.
    pub ready: bool,
    /// Le fichier n'est plus à sa place, alors que son disque est branché.
    pub missing: bool,
    /// Pourquoi l'image ne s'affiche pas.
    pub error: Option<String>,
    pub shot: Shot,
    pub marks: Marks,
    /// Marques pas encore écrites dans le XMP.
    pub unsaved: bool,
    /// Le XMP ne peut être ni lu ni écrit.
    pub xmp_error: Option<String>,
}

impl Photo {
    pub fn orientation(&self) -> Orientation {
        self.marks.orientation.unwrap_or(self.shot.orientation)
    }
    /// Dimensions affichées, orientation comprise.
    pub fn upright(&self) -> (u32, u32) {
        if self.orientation().swaps() { (self.shot.height, self.shot.width) } else { (self.shot.width, self.shot.height) }
    }
    /// Nom sans extension.
    pub fn stem(&self) -> &str {
        self.name.rsplit_once('.').map_or(self.name.as_str(), |p| p.0)
    }
}

/// Dossier qui contient des photos. `path` est relatif au point de montage du volume.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    pub id: FolderId,
    /// UUID du volume.
    pub volume: String,
    pub path: String,
}

/// `path` est `root` ou se trouve dessous (chemins relatifs, « / » entre les niveaux).
pub fn path_under(path: &str, root: &str) -> bool {
    root.is_empty() || path.strip_prefix(root).is_some_and(|r| r.is_empty() || r.starts_with('/'))
}

/// État du XMP à la dernière lecture ou écriture : la base des fusions.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Synced {
    /// Empreinte du fichier ; 0 : pas de XMP à côté de la photo.
    pub print: u64,
    pub mtime: i64,
    pub marks: Marks,
}

/// Dossier ajouté par l'utilisateur, suivi avec ses sous-dossiers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub id: i64,
    pub volume: String,
    pub path: String,
    /// `false` : retirée de la bibliothèque ; gardée pour pouvoir annuler.
    pub active: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quatre_quarts_de_tour() {
        for o in 1..=8u8 {
            let o = Orientation::from(o);
            assert_eq!(o.right().right().right().right(), o);
            assert_eq!(o.right().left(), o);
            assert_ne!(o.right().swaps(), o.swaps());
            // Tourner à droite : le coin haut gauche montre ce qui était en bas à gauche.
            assert_eq!(o.right().source(0.0, 0.0), o.source(0.0, 1.0), "{o:?}");
            assert_eq!(o.right().source(1.0, 0.0), o.source(0.0, 0.0), "{o:?}");
        }
        assert_eq!(Orientation::from(1).right().get(), 6);
    }

    #[test]
    fn fusion_a_trois() {
        let m = |rating, label, k: &[&str]| Marks { rating, label, keywords: k.iter().map(|s| s.to_string()).collect(), ..Default::default() };
        let base = m(1, None, &["a", "b"]);
        let ours = m(3, None, &["a", "c"]);
        let theirs = m(1, Some(Label::Red), &["a", "b", "d"]);
        assert_eq!(ours.merge(&base, &theirs), (m(3, Some(Label::Red), &["a", "c", "d"]), false));
        let both = m(5, None, &["a", "b"]);
        assert_eq!(ours.merge(&base, &both), (m(3, None, &["a", "c"]), true));
        assert_eq!(base.merge(&base, &theirs).0, theirs);
    }

    #[test]
    fn couleurs_des_deux_langues() {
        for l in Label::ALL {
            assert_eq!(Label::from_xmp(l.xmp(true)), Some(l));
            assert_eq!(Label::from_xmp(&l.xmp(false).to_uppercase()), Some(l));
        }
        assert_eq!(Label::from_xmp("À retoucher"), None);
    }
}
