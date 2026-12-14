//! Affiche ce que ShelfCraft lit dans des photos : `cargo run -p shelfcraft-media --example regarde -- <fichiers>`.

use shelfcraft_core::{Kind, platform::Neutral};
use std::path::Path;

fn main() {
    for a in std::env::args().skip(1) {
        let p = Path::new(&a);
        let name = p.file_name().unwrap_or_default().to_string_lossy();
        let Some(kind) = Kind::from_name(&name) else { continue };
        match shelfcraft_media::probe(p, kind) {
            Err(e) => println!("{name} : {e}"),
            Ok(i) => {
                let s = &i.shot;
                println!(
                    "{name}\n   {}×{} or.{} | {:?} | {:?} | {} | ev {:?} | {:?} | gps {:?}\n   aperçus {:?} | xmp {:?}",
                    s.width,
                    s.height,
                    s.orientation.get(),
                    s.camera,
                    s.lens,
                    s.summary(),
                    s.ev,
                    s.taken.map(shelfcraft_core::date::iso),
                    s.gps.is_some(),
                    i.previews.iter().map(|p| (p.w, p.h)).collect::<Vec<_>>(),
                    i.xmp.as_deref().map(shelfcraft_media::xmp::parse)
                );
                let t = std::time::Instant::now();
                match shelfcraft_media::load(p, kind, &i, 512, &Neutral) {
                    Ok(x) => println!("   décodé {}×{} en {:.1} ms", x.w, x.h, t.elapsed().as_secs_f64() * 1e3),
                    Err(e) => println!("   {e}"),
                }
            }
        }
    }
}
