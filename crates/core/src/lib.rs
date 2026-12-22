//! Modèle de ShelfCraft : photos, marques, filtres, réglages et langues. Aucun accès aux photos ici.
#![forbid(unsafe_code)]

pub mod collection;
pub mod date;
pub mod field;
pub mod filter;
pub mod i18n;
pub mod import;
pub mod keywords;
pub mod model;
pub mod platform;
pub mod rename;
pub mod settings;

pub use collection::{Collection, CollectionId, Content, QUICK, Smart, Stack, StackId};
pub use field::Field;
pub use filter::{Cmp, Filter, Scope, Sort, SortKey};
pub use i18n::{Lang, tr};
pub use import::{Import, ImportMode, ImportOptions, ImportPrefs, NamedTemplate, Offer, OnPlug, VolumeRule};
pub use model::*;
pub use platform::{Pixels, Platform, Volume};
pub use settings::Settings;
