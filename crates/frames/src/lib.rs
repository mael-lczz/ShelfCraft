//! Cadres : le même dessin pour l'aperçu et pour le fichier. Les proportions viennent de
//! `shelfcraft_core::frame` ; ici, on ne fait que peindre et encoder.
#![forbid(unsafe_code)]

mod encode;
mod fonts;
mod logo;
mod render;

pub use encode::encode;
pub use fonts::Fonts;
pub use logo::Logo;
pub use render::{Input, dominant, render};
