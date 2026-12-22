//! Journal des rangements : ce qui a été déplacé, d'où et vers où. Écrit avant d'agir, il permet
//! de tout annuler, même après une panne.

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

/// Ce qu'une opération a changé en plus des fichiers.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Extra {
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
