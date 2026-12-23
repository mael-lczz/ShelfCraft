//! Liste les volumes montés, et décode un HEIC donné en argument.

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    use shelfcraft_core::{Platform, platform::volume_of};
    let l = shelfcraft_platform_macos::Mac.volumes();
    l.iter().for_each(|v| println!("{v:?}"));
    if let Some(p) = std::env::args().nth(1) {
        let p = std::path::PathBuf::from(p);
        println!("{:?}", volume_of(&l, &p));
        println!("{:?}", shelfcraft_platform_macos::Mac.decode_heic(&p, 512));
    }
}
