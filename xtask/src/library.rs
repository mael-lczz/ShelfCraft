//! Une grosse bibliothèque pour les mesures : de vraies photos, copiées autant de fois qu'il le faut.
//!
//! Sur un disque APFS, une copie partage les octets de l'original : 100 000 RAW ne prennent presque
//! pas de place. Quelques octets ajoutés à la fin rendent chaque fichier différent, donc chaque photo
//! a sa propre empreinte et sa propre vignette.

use crate::Result;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Photos par dossier, comme une journée de prise de vue.
const DAY: usize = 1000;

fn photos(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for e in fs::read_dir(dir)? {
        let p = e?.path();
        if p.is_dir() {
            photos(&p, out)?;
        } else if p.file_name().and_then(|n| n.to_str()).and_then(shelfcraft_core::Kind::from_name).is_some() {
            out.push(p);
        }
    }
    Ok(())
}

pub fn run(from: &Path, to: &Path, n: &str) -> Result {
    let n: usize = n.parse().map_err(|_| format!("nombre invalide : {n}"))?;
    if to.exists() && fs::read_dir(to)?.next().is_some() {
        return Err(format!("{} n'est pas vide : choisis un autre dossier", to.display()).into());
    }
    let mut list = Vec::new();
    photos(from, &mut list)?;
    list.sort();
    if list.is_empty() {
        return Err(format!("aucune photo dans {}", from.display()).into());
    }
    for d in 0..n.div_ceil(DAY) {
        fs::create_dir_all(to.join(format!("Jour {d:03}")))?;
    }
    let next = AtomicUsize::new(0);
    let one = |k: usize| -> std::io::Result<()> {
        let src = &list[k % list.len()];
        let ext = src.extension().unwrap_or_default().to_string_lossy();
        let path = to.join(format!("Jour {:03}/IMG_{k:06}.{ext}", k / DAY));
        fs::copy(src, &path)?;
        File::options().append(true).open(path)?.write_all(&(k as u64).to_le_bytes())
    };
    let work = || -> std::io::Result<()> {
        loop {
            let k = next.fetch_add(1, Ordering::Relaxed);
            if k >= n {
                return Ok(());
            }
            one(k)?;
        }
    };
    std::thread::scope(|s| {
        let all: Vec<_> = (0..8).map(|_| s.spawn(work)).collect();
        all.into_iter().try_for_each(|t| t.join().unwrap_or_else(|_| Err(std::io::Error::other("copie interrompue"))))
    })?;
    println!("{n} photos dans {}, à partir de {}", to.display(), list.len());
    Ok(())
}
