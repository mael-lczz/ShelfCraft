//! Journal des opérations sur les fichiers : ce qui a été déplacé, réécrit ou jeté. Écrit avant
//! d'agir, il permet de tout annuler, même après une panne.

use crate::{CollectionId, Marks, PhotoId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OpState {
    /// En cours ou, à l'ouverture de l'app, coupée net.
    #[default]
    Running,
    Done,
    /// Arrêtée avant la fin ; ce qui est fait reste, et s'annule.
    Stopped,
    Undone,
}

impl OpState {
    pub fn code(self) -> i64 {
        self as i64
    }
    pub fn from_code(n: i64) -> OpState {
        [OpState::Running, OpState::Done, OpState::Stopped, OpState::Undone].get(n as usize).copied().unwrap_or(OpState::Stopped)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OpKind {
    /// Déplacer et copier.
    #[default]
    Sort,
    Rename,
    /// Orientation, dans le fichier ou dans le XMP.
    Rotate,
    /// Notes et mots-clés écrits dans le fichier.
    Embed,
    /// Doublons mis à la Corbeille.
    Trash,
}

impl OpKind {
    /// Change le contenu des fichiers, pas leur place.
    pub fn rewrites(self) -> bool {
        matches!(self, OpKind::Rotate | OpKind::Embed)
    }
}

/// Ce qu'une opération a changé en plus des fichiers.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Extra {
    pub kind: OpKind,
    /// Mots-clés et couleurs : avant et après.
    pub marks: Vec<(PhotoId, Marks, Marks)>,
    /// Photos ajoutées à des albums.
    pub members: Vec<(CollectionId, Vec<PhotoId>)>,
    /// Albums créés pour l'occasion.
    pub albums: Vec<CollectionId>,
    /// Dossiers créés : disque et chemin.
    pub folders: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Operation {
    pub id: i64,
    /// Secondes depuis 1970, heure universelle.
    pub at: i64,
    pub name: String,
    pub agent: bool,
    pub state: OpState,
    /// Annule cette autre opération.
    pub undoes: Option<i64>,
    /// Photos concernées, et photos faites.
    pub photos: usize,
    pub done: usize,
    pub extra: Extra,
}

/// Une photo réécrite par une opération.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rewrite {
    pub op: i64,
    pub n: i64,
    pub photo: PhotoId,
    /// Disque et chemin.
    pub at: (String, String),
    /// Empreintes BLAKE3 du fichier entier, avant et après.
    pub before: String,
    pub after: String,
    /// Date de modification, gardée.
    pub mtime: i64,
    /// Ce qui rend le fichier d'avant à partir de celui d'après : position, longueur, octets.
    pub back: Vec<(u64, u64, Vec<u8>)>,
    /// Orientation d'avant et d'après, si elle change.
    pub turn: Option<(u8, u8)>,
    pub done: bool,
}

/// Un fichier d'une opération : une photo ou un XMP.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OpFile {
    pub op: i64,
    pub n: i64,
    /// Un RAW, son JPEG et leurs XMP vont ensemble.
    pub group: i64,
    pub photo: Option<PhotoId>,
    pub copy: bool,
    /// Disque et chemin.
    pub from: (String, String),
    pub to: (String, String),
    pub size: u64,
    pub done: bool,
}
