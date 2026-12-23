//! Interface de ShelfCraft (egui), dans les conventions de la suite ArtCraft.

mod activity;
mod agents;
mod app;
mod care;
mod collections;
mod commands;
mod compute;
mod dialogs;
mod docks;
mod filters;
mod frames;
mod fonts;
mod grid;
mod icons;
mod import;
mod keys;
mod lots;
mod loupe;
#[cfg(target_os = "macos")]
mod mac;
mod marks;
mod panels;
mod settings;
mod sort;
mod textures;
mod theme;
mod update;
mod views;
mod welcome;
mod widgets;

pub use app::{App, Start, start};
pub use commands::Cmd;
pub use shelfcraft_engine::wait_for_catalog;

#[cfg(test)]
mod tests;
