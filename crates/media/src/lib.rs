//! Lecture des photos : conteneurs, EXIF, aperçus, couleurs, XMP. Rien n'écrit dans une photo.
#![forbid(unsafe_code)]

pub mod color;
mod decode;
mod exif;
mod isobmff;
mod jpeg;
mod meta;
mod probe;
pub mod read;
mod tiff;
pub mod xmp;

pub use decode::{decode_jpeg, encode_thumb, load, load_as, resize, shrink, upright};
pub use meta::Meta;
pub use probe::{Preview, Probe, fingerprint, probe};
