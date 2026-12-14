//! Intégration à macOS : volumes, HEIC, Finder, clavier, couleurs de l'écran.
#![cfg(target_os = "macos")]

mod image;
mod screen;
mod volumes;

pub use screen::use_display_p3;

use shelfcraft_core::{Pixels, Platform, Volume};
use std::path::Path;

pub struct Mac;

impl Platform for Mac {
    fn volumes(&self) -> Vec<Volume> {
        volumes::list()
    }
    fn decode_heic(&self, path: &Path, max: u32) -> Result<Pixels, String> {
        image::decode(path, max)
    }
    fn reveal(&self, path: &Path) {
        let _ = std::process::Command::new("/usr/bin/open").arg("-R").arg(path).spawn();
    }
    fn caps_lock(&self) -> bool {
        objc2_app_kit::NSEvent::modifierFlags_class().contains(objc2_app_kit::NSEventModifierFlags::CapsLock)
    }
    fn wide_color(&self) -> bool {
        true
    }
}
