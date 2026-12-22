//! Collections : albums virtuels, ensembles et collections dynamiques. Les photos ne bougent pas.

use crate::{Filter, FolderId, PhotoId, tr};
use serde::{Deserialize, Serialize};

pub type CollectionId = i64;

/// La collection rapide existe toujours ; elle n'est pas enregistrée comme les autres.
pub const QUICK: CollectionId = 0;

/// Filtre enregistré, dans toute la bibliothèque ou un seul dossier.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Smart {
    pub filter: Filter,
    pub folder: Option<FolderId>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[allow(clippy::large_enum_variant)] // peu nombreux, et de courte vie
pub enum Content {
    /// Photos choisies une par une.
    #[default]
    Album,
    /// Contient d'autres collections.
    Set,
    Smart(Smart),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Collection {
    pub id: CollectionId,
    /// Ensemble qui la contient.
    pub parent: Option<CollectionId>,
    pub name: String,
    pub content: Content,
}

impl Collection {
    pub fn quick() -> Collection {
        Collection { id: QUICK, name: tr("Collection rapide").into(), ..Default::default() }
    }
}

/// Fichier d'échange, lisible sans ShelfCraft.
#[derive(Debug, Serialize, Deserialize)]
pub struct File {
    /// Toujours « collections ».
    pub shelfcraft: String,
    pub version: u32,
    pub collections: Vec<Entry>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    pub name: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub photos: Vec<PhotoRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter: Option<Filter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<FolderRef>,
    /// Présent pour un ensemble, même vide.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collections: Option<Vec<Entry>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FolderRef {
    pub volume: String,
    pub path: String,
}

/// Une photo, par son emplacement puis, si elle a bougé, par son empreinte.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PhotoRef {
    pub volume: String,
    pub path: String,
    pub print: String,
}

pub type StackId = i64;

/// Pile de photos ; la première est la couverture.
#[derive(Clone, Debug, PartialEq)]
pub struct Stack {
    pub id: StackId,
    pub open: bool,
    pub photos: std::sync::Arc<[PhotoId]>,
}
