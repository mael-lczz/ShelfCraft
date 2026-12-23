//! Trace d'un import en cours, pour le reprendre proprement si l'app est coupée net.
//!
//! Un petit fichier où l'on n'ajoute qu'à la fin. Au lancement suivant, il dit quels noms étaient
//! en train d'être donnés et quelles photos n'étaient pas encore au journal des imports.

use crate::import::{Ask, Job, TEMP};
use crate::{Inner, lock};
use serde::{Deserialize, Serialize};
use shelfcraft_core::*;
use std::collections::HashSet;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Un import coupé net, à proposer de reprendre.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Interrupted {
    pub import: i64,
    pub at: i64,
    /// Dossier ou carte d'où viennent les photos, et son nom.
    pub root: PathBuf,
    pub from: String,
    pub volume: String,
    pub total: usize,
    pub options: ImportOptions,
    /// Disque de destination, et chemin dessus.
    to: (String, String),
    agent: bool,
    /// Photos copiées avant la coupure.
    #[serde(default)]
    pub done: usize,
}

#[derive(Serialize, Deserialize)]
enum Line {
    Start(Box<Interrupted>),
    /// Un dossier où l'on va écrire.
    Dir(PathBuf),
    /// Copies complètes et vérifiées, et le nom qu'elles vont prendre.
    Names(Vec<(PathBuf, PathBuf)>),
    /// Photos arrivées : dossier relatif, nom, empreinte.
    Done(Vec<(String, String, u64)>),
}

fn path() -> PathBuf {
    settings::data_dir().join("import-en-cours.jsonl")
}

/// Trace mise de côté pendant la reprise : un nouvel import peut commencer la sienne.
fn aside() -> PathBuf {
    settings::data_dir().join("import-a-reprendre.jsonl")
}

pub struct Trace(Option<File>);

impl Trace {
    pub fn start(ask: &Ask, id: i64, at: i64, to: &(Volume, String)) -> Trace {
        let s = Interrupted { import: id, at, root: ask.root.clone(), from: ask.from(), volume: ask.volume.uuid.clone(), total: ask.items.len(), options: ask.options.clone(), to: (to.0.uuid.clone(), to.1.clone()), agent: ask.agent, done: 0 };
        // Sans trace, l'import marche quand même ; seule la reprise serait moins précise.
        let mut t = Trace(File::create(path()).ok());
        t.add(&Line::Start(Box::new(s)), true);
        t
    }
    fn add(&mut self, l: &Line, sure: bool) {
        let Some(f) = &mut self.0 else { return };
        let Ok(mut b) = serde_json::to_vec(l) else { return };
        b.push(b'\n');
        let _ = f.write_all(&b);
        if sure {
            let _ = f.sync_data();
        }
    }
    pub fn dir(&mut self, d: &Path) {
        self.add(&Line::Dir(d.into()), false);
    }
    /// À écrire avant de renommer : un groupe à moitié nommé sera fini.
    pub fn names(&mut self, list: Vec<(PathBuf, PathBuf)>) {
        let sure = list.len() > 1;
        self.add(&Line::Names(list), sure);
    }
    pub fn done(&mut self, list: &[(String, String, u64)]) {
        self.add(&Line::Done(list.to_vec()), false);
    }
    pub fn end(self) {
        let _ = std::fs::remove_file(path());
    }
}

impl Inner {
    /// Après une coupure : finit de nommer ce qui était copié, efface les copies inachevées, inscrit
    /// les photos arrivées. Un disque débranché remet cela à plus tard.
    pub fn recover_import(&self) {
        let _ = std::fs::rename(path(), aside());
        let Ok(text) = std::fs::read_to_string(aside()) else { return };
        let mut lines = text.lines().map_while(|l| serde_json::from_str::<Line>(l).ok());
        let Some(Line::Start(mut s)) = lines.next() else { return drop(std::fs::remove_file(aside())) };
        let (mut dirs, mut names, mut fresh) = (HashSet::new(), Vec::new(), Vec::new());
        for l in lines {
            match l {
                Line::Start(_) => {}
                Line::Dir(d) => drop(dirs.insert(d)),
                Line::Names(n) => names = n,
                Line::Done(d) => {
                    names.clear();
                    fresh.extend(d);
                }
            }
        }
        let volume = self.sys.volumes().into_iter().find(|v| v.uuid == s.to.0);
        let Some(volume) = volume.filter(|_| s.options.dest.is_dir()) else { return };
        // Les copies étaient vérifiées quand on a commencé à les nommer.
        for (tmp, to) in &names {
            if tmp.exists() && self.sys.rename_new(tmp, to).is_err() && std::fs::metadata(to).is_ok_and(|m| m.len() == 0) && std::fs::metadata(tmp).is_ok_and(|m| m.len() > 0) {
                // Nom réservé par un fichier vide, sur un disque qui ne sait pas faire mieux : le nôtre.
                let _ = std::fs::rename(tmp, to);
            }
        }
        for (_, to) in &names {
            if let (Some(d), Some(n)) = (to.parent().and_then(|d| d.strip_prefix(&volume.mount).ok()).and_then(Path::to_str), to.file_name().and_then(|n| n.to_str()))
                && Kind::from_name(n).is_some()
                && to.exists()
            {
                fresh.push((d.replace(std::path::MAIN_SEPARATOR, "/"), n.to_string(), shelfcraft_media::fingerprint(to).unwrap_or(0)));
            }
        }
        for d in &dirs {
            for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
                let n = e.file_name();
                let n = n.to_string_lossy();
                if n.starts_with(TEMP) && n.ends_with(".tmp") {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
        s.done = fresh.len();
        let ask = Ask { root: s.root.clone(), volume: Volume { uuid: s.volume.clone(), name: s.from.clone(), mount: s.root.clone(), ..Default::default() }, card: false, items: Vec::new(), options: s.options.clone(), agent: s.agent, act: 0 };
        let done = self.read().imported.iter().filter(|(_, i)| **i == s.import).map(|(p, _)| *p).collect();
        Job::resume(self, &ask, (volume, s.to.1.clone()), s.import, s.at, fresh, done);
        self.save_now(Vec::new());
        self.step();
        let _ = std::fs::remove_file(aside());
        if s.done < s.total {
            *lock(&self.interrupted) = Some(*s);
        }
        (self.wake)();
    }
}
