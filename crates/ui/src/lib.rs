//! Interface de ShelfCraft (egui), dans les conventions de la suite ArtCraft.

mod activity;
mod agents;
mod app;
mod collections;
mod commands;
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
mod views;
mod widgets;

pub use app::{App, Start, start};
pub use commands::Cmd;

#[cfg(test)]
mod tests;
