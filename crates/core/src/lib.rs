//! Modèle de ShelfCraft : photos, marques, filtres, réglages et langues. Aucun accès aux photos ici.
#![forbid(unsafe_code)]

pub mod date;
pub mod filter;
pub mod i18n;
pub mod keywords;
pub mod model;
pub mod platform;
pub mod settings;

pub use filter::{Cmp, Filter, Scope, Sort, SortKey};
pub use i18n::{Lang, tr};
pub use model::*;
pub use platform::{Pixels, Platform, Volume};
pub use settings::Settings;
