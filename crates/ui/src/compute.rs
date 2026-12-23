//! Ce que l'écran déduit de la bibliothèque : photos affichées, compteurs des panneaux, collections.
//! Dans une petite bibliothèque, tout de suite ; dans une grosse, à côté, pour que l'affichage ne
//! perde aucune image.

use crate::app::{Facets, facets};
use shelfcraft_core::ids::IdMap;
use shelfcraft_core::*;
use shelfcraft_engine::{Engine, Library};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

/// Au-delà, les calculs se font à côté.
pub const BIG: usize = 8000;
/// Photos lues d'affilée, avant de rendre la bibliothèque aux autres.
pub const PART: usize = 5000;

/// Ce qu'il faut afficher.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub scope: Scope,
    pub filter: Filter,
    pub sort: Sort,
    pub pairs: bool,
}

pub enum Ask {
    /// Numéro de la demande.
    View(u64, Look),
    Facets,
    Counts,
    /// Mots-clés de ces photos.
    Words(WordsKey, Vec<PhotoId>),
}

/// Ce dont dépendent les mots-clés de la sélection.
pub type WordsKey = (u64, Option<PhotoId>, bool, usize, Option<PhotoId>, Option<PhotoId>);

pub struct Shown {
    pub key: u64,
    pub photos: Vec<PhotoId>,
    pub place: IdMap<usize>,
    /// État de la bibliothèque au moment du calcul.
    pub rev: u64,
    pub cost: Duration,
}

pub enum Answer {
    View(Shown),
    Facets(Facets),
    Counts(HashMap<CollectionId, usize>),
    Words(WordsKey, BTreeMap<String, usize>, usize),
}

pub fn view(lib: &Library, key: u64, l: &Look) -> Shown {
    let t = Instant::now();
    // Une liste d'agent montre chaque photo, même au fond d'une pile.
    let photos = if matches!(l.scope, Scope::List(..)) { lib.view(&l.scope, &l.filter, l.sort) } else { lib.view_stacked(&l.scope, &l.filter, l.sort, l.pairs) };
    Shown { key, place: IdMap::default(), rev: lib.rev, cost: t.elapsed(), photos }
}

impl Shown {
    /// La place de chaque photo ; n'a plus besoin de la bibliothèque.
    pub fn placed(mut self) -> Shown {
        let t = Instant::now();
        self.place.reserve(self.photos.len());
        self.place.extend(self.photos.iter().enumerate().map(|(k, id)| (*id, k)));
        self.cost += t.elapsed();
        self
    }
}

/// Photos visibles d'une collection, comptées par paquets.
pub fn count(e: &Engine, id: CollectionId) -> Option<usize> {
    let lib = e.library();
    if lib.collection(id)?.content == Content::Album {
        return Some(lib.members.get(&id).map_or(0, |m| m.iter().filter(|i| lib.get(**i).is_some_and(|p| lib.is_active(p.folder))).count()));
    }
    drop(lib);
    let (mut at, mut n) = (0, 0);
    loop {
        let lib = e.library();
        let Some(part) = lib.all().get(at..(at + 2 * PART).min(lib.len())).filter(|p| !p.is_empty()) else { return Some(n) };
        at += part.len();
        let ok = lib.in_collection(id);
        n += part.iter().filter(|p| lib.is_active(p.folder) && ok(p)).count();
    }
}

/// Mots-clés de ces photos, avec le nombre de photos qui les portent ; et combien elles sont.
pub fn words(e: &Engine, ids: &[PhotoId]) -> (BTreeMap<String, usize>, usize) {
    let (mut out, mut n): (HashMap<String, usize>, usize) = Default::default();
    for part in ids.chunks(PART) {
        let lib = e.library();
        for p in part.iter().filter_map(|i| lib.get(*i)) {
            n += 1;
            for k in &p.marks.keywords {
                match out.get_mut(k) {
                    Some(n) => *n += 1,
                    None => drop(out.insert(k.clone(), 1)),
                }
            }
        }
    }
    (out.into_iter().collect(), n)
}

/// Un fil qui calcule, une demande à la fois.
pub struct Worker {
    tx: Sender<Ask>,
    rx: Receiver<Answer>,
    /// Réponses attendues : vue, compteurs, collections, mots-clés de la sélection.
    pub waiting: [bool; 4],
}

impl Worker {
    pub fn start(engine: &Arc<Engine>, ctx: &egui::Context) -> Worker {
        let (tx, asks) = channel::<Ask>();
        let (done, rx) = channel();
        // Le fil ne garde pas le catalogue ouvert quand l'app se ferme.
        let (weak, ctx) = (Arc::downgrade(engine), ctx.clone());
        let _ = std::thread::Builder::new().name("calcul".into()).spawn(move || {
            for ask in asks {
                let Some(e) = weak.upgrade() else { return };
                // La bibliothèque est relâchée entre deux calculs : une note n'attend jamais longtemps.
                let a = match ask {
                    Ask::View(key, l) => {
                        let v = view(&e.library(), key, &l);
                        Answer::View(v.placed())
                    }
                    Ask::Facets => Answer::Facets(facets(&e)),
                    Ask::Counts => {
                        let ids: Vec<CollectionId> = e.library().collections.keys().copied().chain([QUICK]).collect();
                        Answer::Counts(ids.into_iter().filter_map(|id| Some((id, count(&e, id)?))).collect())
                    }
                    Ask::Words(key, ids) => {
                        let (list, n) = words(&e, &ids);
                        Answer::Words(key, list, n)
                    }
                };
                if done.send(a).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
        Worker { tx, rx, waiting: [false; 4] }
    }
    pub fn ask(&mut self, a: Ask) {
        let k = match a {
            Ask::View(..) => 0,
            Ask::Facets => 1,
            Ask::Counts => 2,
            Ask::Words(..) => 3,
        };
        self.waiting[k] = self.tx.send(a).is_ok();
    }
    pub fn answers(&mut self) -> Vec<Answer> {
        let v: Vec<Answer> = self.rx.try_iter().collect();
        for a in &v {
            self.waiting[match a {
                Answer::View(_) => 0,
                Answer::Facets(_) => 1,
                Answer::Counts(_) => 2,
                Answer::Words(..) => 3,
            }] = false;
        }
        v
    }
}
