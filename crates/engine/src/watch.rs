//! Veille : disques branchés ou débranchés, fichiers changés hors de l'app.

use crate::{Inner, lock};
use notify::{RecursiveMode, Watcher};
use shelfcraft_catalog::Write;
use shelfcraft_core::*;
use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

const VOLUMES: Duration = Duration::from_millis(1500);
/// Une copie ou un déplacement produit une rafale d'événements : on attend qu'elle se calme.
const CALM: Duration = Duration::from_millis(400);

pub fn run(i: &Inner) {
    let (tx, rx) = channel::<notify::Result<notify::Event>>();
    let mut watcher = notify::recommended_watcher(move |e| drop(tx.send(e))).ok();
    if watcher.is_none() {
        i.notice(tr("Les changements faits hors de l'app ne seront vus qu'au prochain lancement.").into());
    }
    let mut watched: HashSet<PathBuf> = HashSet::new();
    let mut seen = 0;
    let mut polled = Instant::now();
    let mut dirty: BTreeSet<PathBuf> = BTreeSet::new();
    let mut last = Instant::now();
    let mut all = false;
    while !i.stopped() {
        let rev = i.rewatch.load(Ordering::Relaxed);
        if rev != seen {
            seen = rev;
            let lib = i.read();
            let roots: Vec<(PathBuf, String, String)> = lib.sources.iter().filter(|s| s.active).filter_map(|s| Some((lib.resolve(&s.volume, &s.path)?, s.volume.clone(), s.path.clone()))).collect();
            drop(lib);
            watched.retain(|p| {
                let keep = roots.iter().any(|r| r.0 == *p);
                if !keep && let Some(w) = &mut watcher {
                    let _ = w.unwatch(p);
                }
                keep
            });
            for (root, volume, path) in roots {
                if watched.insert(root.clone()) {
                    if let Some(w) = &mut watcher {
                        let _ = w.watch(&root, RecursiveMode::Recursive);
                    }
                    // Après la mise en place de la veille : ce qui change pendant le parcours est vu aussi.
                    i.ask_scan(&volume, &path, true);
                }
            }
        }
        match rx.recv_timeout(Duration::from_millis(150)) {
            Ok(Ok(e)) => {
                if !matches!(e.kind, notify::EventKind::Access(_)) {
                    all |= e.need_rescan();
                    dirty.extend(e.paths.into_iter().filter(|p| interesting(p)));
                    last = Instant::now();
                }
            }
            Ok(Err(_)) => all = true,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => std::thread::sleep(Duration::from_millis(150)),
        }
        if polled.elapsed() >= VOLUMES {
            polled = Instant::now();
            i.poll_volumes();
        }
        if (all || !dirty.is_empty()) && last.elapsed() >= CALM {
            if std::mem::take(&mut all) {
                dirty.clear();
                let lib = i.read();
                for s in lib.sources.iter().filter(|s| s.active && lib.online(&s.volume)) {
                    i.ask_scan(&s.volume, &s.path, true);
                }
            } else {
                i.changed(std::mem::take(&mut dirty));
            }
        }
    }
}

/// Les fichiers cachés (dont nos fichiers temporaires) ne comptent pas.
fn interesting(p: &Path) -> bool {
    !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'))
}

impl Inner {
    /// Reparcourt les dossiers touchés.
    fn changed(&self, paths: BTreeSet<PathBuf>) {
        let mut dirs: BTreeSet<(PathBuf, bool)> = BTreeSet::new();
        for p in paths {
            if p.is_dir() {
                dirs.insert((p.clone(), true));
            }
            // Le plus proche parent qui existe encore.
            if let Some(d) = p.ancestors().skip(1).find(|d| d.is_dir()) {
                dirs.insert((d.into(), false));
            }
        }
        let lib = self.read();
        for (d, deep) in dirs {
            let hit = lib.sources.iter().filter(|s| s.active).find_map(|s| {
                let mount = lib.resolve(&s.volume, "")?;
                let rel = d.strip_prefix(&mount).ok()?.to_str()?.to_string();
                path_under(&rel, &s.path).then(|| (s.volume.clone(), rel))
            });
            match hit {
                Some((v, rel)) => self.ask_scan(&v, &rel, deep),
                // Le dossier suivi lui-même a disparu.
                None => {
                    for s in lib.sources.iter().filter(|s| s.active) {
                        if lib.resolve(&s.volume, &s.path).is_some_and(|r| r.starts_with(&d)) {
                            self.ask_scan(&s.volume, &s.path, true);
                        }
                    }
                }
            }
        }
    }

    pub fn poll_volumes(&self) {
        let now = self.sys.volumes();
        self.plug(&now, false);
        let mut back = Vec::new();
        let mut gone = Vec::new();
        let mut writes = Vec::new();
        {
            let lib = self.read();
            let same = lib.volumes.iter().all(|(u, (n, m))| {
                let v = now.iter().find(|v| v.uuid == *u);
                v.map(|v| &v.mount) == m.as_ref() && v.is_none_or(|v| v.name == *n)
            });
            if same {
                return;
            }
        }
        let mut lib = self.write();
        for (u, (name, mount)) in lib.volumes.iter_mut() {
            match now.iter().find(|v| v.uuid == *u) {
                Some(v) => {
                    if mount.as_ref() != Some(&v.mount) {
                        back.push(v.name.clone());
                        *mount = Some(v.mount.clone());
                    }
                    if *name != v.name {
                        *name = v.name.clone();
                        writes.push(Write::Volume(u.clone(), name.clone()));
                    }
                }
                None => {
                    if mount.take().is_some() && !lock(&self.ejected).remove(u) {
                        gone.push(name.clone());
                    }
                }
            }
        }
        lib.rev += 1;
        // Les XMP en attente partiront maintenant que le disque est là.
        let late: Vec<PhotoId> = if back.is_empty() { Vec::new() } else { lib.all().iter().filter(|p| p.unsaved).map(|p| p.id).collect() };
        drop(lib);
        self.save(writes);
        lock(&self.dirty).extend(late.into_iter().map(|i| (i, Instant::now())));
        self.rewatch.fetch_add(1, Ordering::Relaxed);
        for n in back {
            self.notice(tf!("Disque branché : {nom}", nom = n));
        }
        for n in gone {
            self.notice(tf!("Disque débranché : {nom}. Ses photos restent visibles.", nom = n));
        }
        (self.wake)();
    }
}
