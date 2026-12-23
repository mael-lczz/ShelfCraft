//! Filtres, portée et tri : les mêmes pour la barre de filtres et pour les agents.

use crate::keywords::{fold, under};
use crate::collection::CollectionId;
use crate::ids::IdMap;
use crate::model::*;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cmp {
    #[default]
    #[serde(rename = ">=")]
    AtLeast,
    #[serde(rename = "=")]
    Equal,
    #[serde(rename = "<=")]
    AtMost,
}

impl Cmp {
    pub const ALL: [Cmp; 3] = [Cmp::AtLeast, Cmp::Equal, Cmp::AtMost];
    pub fn sign(self) -> &'static str {
        match self {
            Cmp::AtLeast => "≥",
            Cmp::Equal => "=",
            Cmp::AtMost => "≤",
        }
    }
}

/// Tous les critères renseignés doivent correspondre ; une liste vide n'en est pas un.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Filter {
    pub rating: Option<(Cmp, u8)>,
    pub flags: Vec<Flag>,
    /// `None` : sans couleur.
    pub labels: Vec<Option<Label>>,
    pub kinds: Vec<Kind>,
    pub camera: Option<String>,
    pub lens: Option<String>,
    /// Bornes de la date de prise de vue, comprises.
    pub from: Option<i64>,
    pub to: Option<i64>,
    pub keyword: Option<String>,
    /// Dans le nom du fichier.
    pub text: String,
    /// Partout : nom, mots-clés, boîtier, objectif, dossier, collection. Tous les mots comptent.
    pub query: String,
}

/// Mots de `query` trouvés ailleurs que dans la photo, un bit par mot.
#[derive(Default)]
pub struct Elsewhere {
    pub folders: IdMap<u32>,
    pub photos: IdMap<u32>,
}

static NOWHERE: std::sync::LazyLock<Elsewhere> = std::sync::LazyLock::new(Elsewhere::default);

impl Filter {
    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty() && self.query.trim().is_empty() && Filter { text: String::new(), query: String::new(), ..self.clone() } == Filter::default()
    }

    /// Mots cherchés partout, comparables.
    pub fn query_words(&self) -> Vec<String> {
        fold(&self.query).split_whitespace().take(32).map(String::from).collect()
    }

    /// Prépare le texte cherché une seule fois pour toutes les photos.
    pub fn matcher(&self) -> impl Fn(&Photo) -> bool + '_ {
        self.matcher_with(&NOWHERE)
    }

    pub fn matcher_with<'a>(&'a self, e: &'a Elsewhere) -> impl Fn(&Photo) -> bool + 'a {
        self.matcher_over(e)
    }
    /// Comme `matcher_with`, en gardant `e` avec la fonction rendue.
    pub fn matcher_owned(&self, e: Elsewhere) -> impl Fn(&Photo) -> bool + '_ {
        self.matcher_over(e)
    }

    fn matcher_over<'a, E: std::borrow::Borrow<Elsewhere> + 'a>(&'a self, e: E) -> impl Fn(&Photo) -> bool + 'a {
        let words: Vec<String> = fold(&self.text).split_whitespace().map(String::from).collect();
        let query = self.query_words();
        let every = query.iter().enumerate().fold(0u32, |m, (k, _)| m | 1 << k);
        // Boîtiers et mots-clés se répètent : chacun n'est comparé qu'une fois.
        let seen: RefCell<HashMap<String, u32>> = RefCell::default();
        let query2 = query.clone();
        let mask = move |t: &str| found(&query, &fold(t));
        let shared = move |t: &str, mask: &dyn Fn(&str) -> u32| {
            if let Some(m) = seen.borrow().get(t) {
                return *m;
            }
            let m = mask(t);
            seen.borrow_mut().insert(t.into(), m);
            m
        };
        // Un mot-clé cherché se compare une fois à chaque mot-clé différent, pas à chaque photo.
        let wanted: RefCell<HashMap<String, bool>> = RefCell::default();
        let tagged = move |h: &str, k: &str| {
            if let Some(b) = wanted.borrow().get(h) {
                return *b;
            }
            let b = under(h, k);
            wanted.borrow_mut().insert(h.into(), b);
            b
        };
        let everywhere = move |p: &Photo| {
            let e: &Elsewhere = e.borrow();
            let mut m = e.folders.get(&p.folder).copied().unwrap_or(0) | e.photos.get(&p.id).copied().unwrap_or(0);
            for t in [&p.shot.camera, &p.shot.lens].into_iter().flatten() {
                m |= shared(t, &mask);
            }
            for k in &p.marks.keywords {
                m |= shared(k, &mask);
            }
            m == every || m | (if p.name.is_ascii() { query2.iter().enumerate().fold(0, |m, (k, w)| if has_ascii(&p.name, w) { m | 1 << k } else { m }) } else { mask(&p.name) }) == every
        };
        move |p| {
            let m = &p.marks;
            if let Some((c, n)) = self.rating {
                let ok = match c {
                    Cmp::AtLeast => m.rating >= n,
                    Cmp::Equal => m.rating == n,
                    Cmp::AtMost => m.rating <= n,
                };
                if !ok {
                    return false;
                }
            }
            let same = |a: &Option<String>, b: &Option<std::sync::Arc<str>>| a.as_ref().is_none_or(|a| b.as_deref() == Some(a.as_str()));
            let date = |t: i64| self.from.is_none_or(|f| t >= f) && self.to.is_none_or(|e| t <= e);
            (self.flags.is_empty() || self.flags.contains(&m.flag))
                && (self.labels.is_empty() || self.labels.contains(&m.label))
                && (self.kinds.is_empty() || self.kinds.contains(&p.kind))
                && same(&self.camera, &p.shot.camera)
                && same(&self.lens, &p.shot.lens)
                && (self.from.is_none() && self.to.is_none() || p.shot.taken.is_some_and(date))
                && self.keyword.as_ref().is_none_or(|k| m.keywords.iter().any(|h| tagged(h, k)))
                && (words.is_empty() || {
                    // Un nom sans accent, le cas courant, se compare sans rien copier.
                    if p.name.is_ascii() { words.iter().all(|w| has_ascii(&p.name, w)) } else {
                        let name = fold(&p.name);
                        words.iter().all(|w| name.contains(w))
                    }
                })
                && (every == 0 || everywhere(p))
        }
    }
}

/// `word`, déjà en minuscules, est-il dans ce nom ?
fn has_ascii(name: &str, word: &str) -> bool {
    let (n, w) = (name.as_bytes(), word.as_bytes());
    w.is_empty() || n.windows(w.len()).any(|x| x.eq_ignore_ascii_case(w))
}

/// Un bit par mot trouvé dans `text`, déjà comparable (`fold`).
pub fn found(words: &[String], text: &str) -> u32 {
    words.iter().enumerate().fold(0, |m, (k, w)| if text.contains(w.as_str()) { m | 1 << k } else { m })
}

/// Photos regardées.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Scope {
    #[default]
    All,
    Volume(String),
    /// Un dossier et ses sous-dossiers.
    Folder(FolderId),
    Missing,
    /// Photos des imports des 30 derniers jours.
    Recent,
    Import(i64),
    /// Une collection ; un ensemble réunit tout ce qu'il contient.
    Collection(CollectionId),
    /// Des photos choisies, sous ce titre : celles d'une action d'agent, par exemple.
    List(String, std::sync::Arc<std::collections::HashSet<PhotoId>>),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SortKey {
    #[default]
    Taken,
    Name,
    Rating,
    Added,
}

impl SortKey {
    pub const ALL: [SortKey; 4] = [SortKey::Taken, SortKey::Name, SortKey::Rating, SortKey::Added];
    pub fn name(self) -> &'static str {
        match self {
            SortKey::Taken => crate::tr("Date de prise de vue"),
            SortKey::Name => crate::tr("Nom du fichier"),
            SortKey::Rating => crate::tr("Note"),
            SortKey::Added => crate::tr("Date d'ajout"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sort {
    pub key: SortKey,
    pub descending: bool,
}

impl Sort {
    /// Ce qui se compare d'abord, tenu à côté de la photo pendant un tri.
    pub fn rank(self, p: &Photo) -> i64 {
        match self.key {
            SortKey::Taken => when(p),
            SortKey::Name => 0,
            SortKey::Rating => p.marks.rating as i64,
            SortKey::Added => p.added,
        }
    }
    /// Comme `compare`, avec les rangs déjà connus.
    pub fn compare_ranked(self, a: (i64, &Photo), b: (i64, &Photo)) -> Ordering {
        if self.key != SortKey::Name && a.0 != b.0 {
            let o = a.0.cmp(&b.0);
            return if self.descending { o.reverse() } else { o };
        }
        self.compare(a.1, b.1)
    }

    /// Ordre total : à égalité, le nom puis l'identifiant, pour que la grille ne bouge jamais seule.
    pub fn compare(self, a: &Photo, b: &Photo) -> Ordering {
        let o = match self.key {
            // Sans date de prise de vue : celle du fichier.
            SortKey::Taken => when(a).cmp(&when(b)),
            SortKey::Name => Ordering::Equal,
            SortKey::Rating => a.marks.rating.cmp(&b.marks.rating),
            SortKey::Added => a.added.cmp(&b.added),
        };
        let o = if self.key == SortKey::Name { natural(&a.name, &b.name) } else { o };
        let o = if self.descending { o.reverse() } else { o };
        o.then_with(|| natural(&a.name, &b.name)).then(a.id.cmp(&b.id))
    }
}

/// Date de prise de vue ou, à défaut, celle du fichier.
pub fn when(p: &Photo) -> i64 {
    p.shot.taken.unwrap_or(p.mtime / 1_000_000_000)
}

/// Ordre du Finder : « IMG_9 » avant « IMG_10 », sans tenir compte de la casse.
pub fn natural(a: &str, b: &str) -> Ordering {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i].is_ascii_digit() && b[j].is_ascii_digit() {
            let run = |s: &[u8], k: usize| {
                let end = s[k..].iter().position(|c| !c.is_ascii_digit()).map_or(s.len(), |n| k + n);
                let first = s[k..end].iter().position(|c| *c != b'0').map_or(end, |n| k + n);
                (first, end)
            };
            let ((x, ie), (y, je)) = (run(a, i), run(b, j));
            let o = (ie - x).cmp(&(je - y)).then_with(|| a[x..ie].cmp(&b[y..je]));
            if o != Ordering::Equal {
                return o;
            }
            (i, j) = (ie, je);
        } else {
            let o = a[i].to_ascii_lowercase().cmp(&b[j].to_ascii_lowercase());
            if o != Ordering::Equal {
                return o;
            }
            (i, j) = (i + 1, j + 1);
        }
    }
    (a.len() - i).cmp(&(b.len() - j))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn photo(id: i64, name: &str) -> Photo {
        Photo {
            id,
            folder: 1,
            name: name.into(),
            kind: Kind::from_name(name).unwrap(),
            size: 1,
            mtime: 0,
            added: 0,
            print: 0,
            ready: true,
            missing: false,
            error: None,
            shot: Shot::default(),
            marks: Marks::default(),
            unsaved: false,
            xmp_error: None,
        }
    }

    #[test]
    fn filtres_combines() {
        let mut p = photo(1, "Été_01.RW2");
        p.marks = Marks { rating: 3, flag: Flag::Pick, label: Some(Label::Red), keywords: vec!["Lieu|Paris".into()], ..Default::default() };
        p.shot.camera = Some("DC-S5M2".into());
        p.shot.taken = Some(1000);
        let ok = |f: Filter| f.matcher()(&p);
        assert!(ok(Filter::default()));
        assert!(ok(Filter { rating: Some((Cmp::AtLeast, 3)), flags: vec![Flag::Pick], labels: vec![Some(Label::Red), None], text: "ete rw2".into(), ..Default::default() }));
        assert!(!ok(Filter { rating: Some((Cmp::AtMost, 2)), ..Default::default() }));
        assert!(!ok(Filter { rating: Some((Cmp::AtLeast, 3)), flags: vec![Flag::Reject], ..Default::default() }));
        assert!(ok(Filter { keyword: Some("paris".into()), camera: Some("DC-S5M2".into()), ..Default::default() }));
        assert!(!ok(Filter { lens: Some("x".into()), ..Default::default() }));
        assert!(ok(Filter { from: Some(1000), to: Some(1000), ..Default::default() }) && !ok(Filter { to: Some(999), ..Default::default() }));
        let q = |q: &str| ok(Filter { query: q.into(), ..Default::default() });
        assert!(q("paris s5m2 ete") && q("LIEU") && !q("paris lyon") && q("  "));
        let f = Filter { query: "vacances paris".into(), ..Default::default() };
        assert!(!f.matcher()(&p) && !f.is_empty());
        assert!(f.matcher_with(&Elsewhere { folders: [(1, 1)].into_iter().collect(), ..Default::default() })(&p));
        assert!(f.matcher_with(&Elsewhere { photos: [(1, 1)].into_iter().collect(), ..Default::default() })(&p));
        assert!(Filter { text: "  ".into(), ..Default::default() }.is_empty() && !Filter { text: "a".into(), ..Default::default() }.is_empty());
    }

    #[test]
    fn ordre_naturel() {
        let mut v = vec!["IMG_10.JPG", "img_9.jpg", "IMG_009b.jpg", "A.jpg", "IMG_1.JPG"];
        v.sort_by(|a, b| natural(a, b));
        assert_eq!(v, ["A.jpg", "IMG_1.JPG", "img_9.jpg", "IMG_009b.jpg", "IMG_10.JPG"]);
    }

    #[test]
    fn tri_stable() {
        let (mut a, b) = (photo(1, "b.jpg"), photo(2, "a.jpg"));
        let s = Sort { key: SortKey::Rating, descending: true };
        assert_eq!(s.compare(&a, &b), Ordering::Greater);
        a.marks.rating = 2;
        assert_eq!(s.compare(&a, &b), Ordering::Less);
    }
}
