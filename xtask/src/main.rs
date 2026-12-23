//! Tâches de développement de ShelfCraft : `cargo xtask <commande>`.

mod bench;
mod bundle;
mod icons;
mod library;

use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::Command;

pub type Result<T = ()> = std::result::Result<T, Box<dyn Error>>;

const USAGE: &str = "\
Usage : cargo xtask <commande>

  bench <dossier>              mesure l'indexation et la loupe
  library <photos> <dossier> <nombre>
                               remplit un dossier de copies de vraies photos, pour les mesures
  icons                        régénère PNG, ICO et ICNS depuis les SVG de assets/app-icon
  bundle                       construit dist/ShelfCraft.app (macOS)
  render <svg> <png> <taille>  rasterise un SVG carré (aperçu)";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["bench", dir] => bench::run(Path::new(dir)),
        ["library", from, to, n] => library::run(Path::new(from), Path::new(to), n),
        ["icons"] => icons::run(),
        ["bundle"] => bundle::run(),
        ["render", svg, png, size] => render(svg, png, size),
        ["help" | "-h" | "--help"] => {
            println!("{USAGE}");
            Ok(())
        }
        _ => {
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    };
    if let Err(e) = result {
        eprintln!("erreur : {e}");
        std::process::exit(1);
    }
}

fn render(svg: &str, png: &str, size: &str) -> Result {
    let size: u32 = size
        .parse()
        .map_err(|_| format!("taille invalide : {size}"))?;
    let tree = icons::load(Path::new(svg))?;
    icons::write_png(&icons::rasterise(&tree, size, 1.0)?, Path::new(png))
}

/// Racine du workspace (le dossier parent de `xtask/`).
pub fn workspace_root() -> PathBuf {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    manifest.parent().unwrap_or(manifest).to_path_buf()
}

/// Lance une commande et échoue si elle se termine mal.
pub fn run_command(command: &mut Command) -> Result {
    let program = command.get_program().to_string_lossy().into_owned();
    let status = command
        .status()
        .map_err(|e| format!("impossible de lancer {program} : {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{program} a échoué ({status})").into())
    }
}
