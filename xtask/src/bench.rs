//! Mesures : première vignette, indexation complète, affichage en loupe, mémoire.

use crate::Result;
use shelfcraft_core::settings::{HOME_VAR, XmpMode};
use shelfcraft_core::*;
use shelfcraft_engine::{Engine, Loaded, Options};
use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn system() -> Arc<dyn Platform> {
    #[cfg(target_os = "macos")]
    return Arc::new(shelfcraft_platform_macos::Mac);
    #[cfg(not(target_os = "macos"))]
    Arc::new(platform::Neutral)
}

fn memory() -> u64 {
    let o = std::process::Command::new("ps").args(["-o", "rss=", "-p", &std::process::id().to_string()]).output();
    o.ok().and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse::<u64>().ok()).unwrap_or(0) / 1024
}

/// Le bureau de l'app est dans un dossier temporaire ; les photos ne sont que lues.
pub fn run(dir: &Path) -> Result {
    let home = std::env::temp_dir().join(format!("shelfcraft-mesure-{}", std::process::id()));
    // SAFETY: aucun autre fil n'existe encore.
    unsafe { std::env::set_var(HOME_VAR, &home) };
    let r = measure(dir);
    let _ = std::fs::remove_dir_all(&home);
    r
}

fn measure(dir: &Path) -> Result {
    let e = Engine::open(system(), Options { xmp: XmpMode::Manual, french_labels: false, cache_mb: 20_000, access: Access::Full, backups: 3 }, || {}).map_err(|e| e.to_string())?;
    let start = Instant::now();
    e.add_source(dir, false)?;
    // Comme l'app : les photos du haut de la grille sont demandées dès qu'elles sont connues.
    let (mut first, mut screen, mut peak, mut visible) = (None, None, 0, HashSet::new());
    let mut got = HashSet::new();
    let total = loop {
        if visible.is_empty() {
            let ids: Vec<PhotoId> = e.library().view(&Scope::All, &Filter::default(), Sort::default()).into_iter().take(40).collect();
            if !ids.is_empty() {
                visible = ids.into_iter().collect();
            }
        }
        if got.len() < visible.len() {
            e.request(Vec::new(), visible.difference(&got).copied().collect(), visible.clone());
        }
        for l in e.loaded() {
            if let Loaded::Thumb(id, Ok(_)) = l {
                first.get_or_insert_with(|| start.elapsed());
                got.insert(id);
                if got.len() == visible.len() {
                    screen.get_or_insert_with(|| start.elapsed());
                }
            }
        }
        peak = peak.max(memory());
        let lib = e.library();
        if !lib.is_empty() && e.progress().is_none() && lib.visible().all(|p| p.ready) {
            break start.elapsed();
        }
        drop(lib);
        if start.elapsed() > Duration::from_secs(3600) {
            return Err("plus d'une heure : abandon".into());
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let lib = e.library();
    let n = lib.visible().count();
    let errors = lib.visible().filter(|p| p.error.is_some()).count();
    let some: Vec<PhotoId> = lib.visible().step_by((n / 40).max(1)).map(|p| p.id).collect();
    drop(lib);
    let s = |d: Option<Duration>| d.map_or("?".into(), |d| format!("{:.2} s", d.as_secs_f64()));
    println!("{n} photos ({errors} illisibles)");
    println!("première vignette        {}", s(first));
    println!("premier écran (40)       {}", s(screen));
    println!("indexation complète      {}  ({:.0} photos/s, soit {:.1} s pour 1 000)", s(Some(total)), n as f64 / total.as_secs_f64(), total.as_secs_f64() * 1000.0 / n as f64);
    println!("mémoire au plus haut     {peak} Mo");
    for (name, side) in [("ajustée", 1920), ("ajustée, écran Retina", 3456), ("100 %", u32::MAX)] {
        let mut t: Vec<f64> = Vec::new();
        for id in &some {
            let at = Instant::now();
            if e.large_now(*id, side).is_ok() {
                t.push(at.elapsed().as_secs_f64() * 1e3);
            }
        }
        t.sort_by(f64::total_cmp);
        if let (Some(m), Some(w)) = (t.get(t.len() / 2), t.get(t.len() * 95 / 100)) {
            println!("loupe {name:<22} {m:.0} ms (95 % sous {w:.0} ms), sans préchargement");
        }
    }
    frames(&e, &some[..some.len().min(8)])?;
    let all: Vec<PhotoId> = e.library().visible().map(|p| p.id).collect();
    for what in ["première fois", "déjà analysées"] {
        let at = Instant::now();
        e.find_duplicates(all.clone(), 4);
        while e.duplicates_state().phase == Some(shelfcraft_engine::Phase::Running) {
            std::thread::sleep(Duration::from_millis(2));
        }
        println!("doublons, {what:<15} {:.2} s, {} groupes", at.elapsed().as_secs_f64(), e.duplicates().0.len());
    }
    let at = Instant::now();
    let v = e.library().view(&Scope::All, &Filter::default(), Sort::default());
    println!("trier et filtrer {}      {:.1} ms", v.len(), at.elapsed().as_secs_f64() * 1e3);
    Ok(())
}

/// Aperçu d'un cadre, puis un curseur qui bouge ; et export de quelques photos.
fn frames(e: &Engine, ids: &[PhotoId]) -> Result {
    use shelfcraft_core::frame::Frame;
    use shelfcraft_engine::{FrameAsk, FrameJob};
    let (mut first, mut again) = (Vec::new(), Vec::new());
    for id in ids {
        for k in 0..4 {
            let at = Instant::now();
            let frame = Frame { bottom: 20.0 + k as f32, ..Default::default() };
            e.frame_picture(&FrameAsk { photo: *id, frame, side: 1400, borrow: false })?;
            if k == 0 { &mut first } else { &mut again }.push(at.elapsed().as_secs_f64() * 1e3);
        }
    }
    let middle = |v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v.get(v.len() / 2).copied().unwrap_or_default()
    };
    println!("cadre, aperçu            {:.0} ms, puis {:.0} ms à chaque réglage", middle(&mut first), middle(&mut again));
    let folder = shelfcraft_core::settings::data_dir().join("cadres-mesure");
    let at = Instant::now();
    e.export_frames(FrameJob { photos: ids.to_vec(), frame: Frame::default(), folder, borrow: false }, false)?;
    while e.framing() {
        std::thread::sleep(Duration::from_millis(2));
    }
    println!("cadre, export 2 048 px   {:.0} ms par photo", at.elapsed().as_secs_f64() * 1e3 / ids.len().max(1) as f64);
    Ok(())
}
