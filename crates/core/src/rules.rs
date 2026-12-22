//! Tri automatique : des règles « si… alors… », rangées dans des jeux enregistrés en TOML.
//!
//! Tout s'écrit en texte lisible (« 1/250 », « 2026-03 », « samedi, dimanche ») et se vérifie d'un
//! coup avec `Rule::compile`, avant de regarder la moindre photo.

use crate::collection::CollectionId;
use crate::keywords::{self, fold, under};
use crate::rename::{Facts, Template};
use crate::{Flag, Label, Photo, date, tf, tr};
use serde::{Deserialize, Deserializer, Serialize};
use std::ops::RangeInclusive;

/// Ce qu'une condition regarde.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Subject {
    #[default]
    Camera,
    Lens,
    Focal,
    Aperture,
    Shutter,
    Iso,
    Date,
    Hour,
    Weekday,
    Orientation,
    LongEdge,
    Megapixels,
    Extension,
    Name,
    Folder,
    Rating,
    Flag,
    Color,
    Keyword,
    Collection,
    Gps,
}

/// Comment la valeur s'écrit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Text,
    Number,
    Date,
    Hour,
    /// Une ou plusieurs valeurs d'une liste fermée : code et nom.
    Choice,
    /// Une ou plusieurs valeurs libres, séparées par des virgules.
    List,
}

impl Subject {
    pub const ALL: [Subject; 21] = [
        Subject::Camera,
        Subject::Lens,
        Subject::Focal,
        Subject::Aperture,
        Subject::Shutter,
        Subject::Iso,
        Subject::Date,
        Subject::Hour,
        Subject::Weekday,
        Subject::Orientation,
        Subject::LongEdge,
        Subject::Megapixels,
        Subject::Extension,
        Subject::Name,
        Subject::Folder,
        Subject::Rating,
        Subject::Flag,
        Subject::Color,
        Subject::Keyword,
        Subject::Collection,
        Subject::Gps,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Subject::Camera => tr("Boîtier"),
            Subject::Lens => tr("Objectif"),
            Subject::Focal => tr("Focale (mm)"),
            Subject::Aperture => tr("Ouverture (f/)"),
            Subject::Shutter => tr("Vitesse (s)"),
            Subject::Iso => tr("ISO"),
            Subject::Date => tr("Date"),
            Subject::Hour => tr("Heure"),
            Subject::Weekday => tr("Jour de la semaine"),
            Subject::Orientation => tr("Orientation"),
            Subject::LongEdge => tr("Grand côté (px)"),
            Subject::Megapixels => tr("Mégapixels"),
            Subject::Extension => tr("Extension"),
            Subject::Name => tr("Nom du fichier"),
            Subject::Folder => tr("Dossier d'origine"),
            Subject::Rating => tr("Note"),
            Subject::Flag => tr("Drapeau"),
            Subject::Color => tr("Couleur"),
            Subject::Keyword => tr("Mot-clé"),
            Subject::Collection => tr("Collection"),
            Subject::Gps => tr("Position GPS"),
        }
    }
    pub fn input(self) -> Input {
        match self {
            Subject::Camera | Subject::Lens | Subject::Name | Subject::Folder => Input::Text,
            Subject::Focal | Subject::Aperture | Subject::Shutter | Subject::Iso | Subject::LongEdge | Subject::Megapixels | Subject::Rating => Input::Number,
            Subject::Date => Input::Date,
            Subject::Hour => Input::Hour,
            Subject::Weekday | Subject::Orientation | Subject::Flag | Subject::Color | Subject::Gps => Input::Choice,
            Subject::Extension | Subject::Keyword | Subject::Collection => Input::List,
        }
    }
    pub fn tests(self) -> &'static [Test] {
        match self.input() {
            Input::Text => &[Test::Contains, Test::Lacks, Test::Is, Test::Not],
            Input::Number | Input::Date => &[Test::Min, Test::Max, Test::Between, Test::Is],
            Input::Hour => &[Test::Between, Test::Min, Test::Max],
            Input::Choice | Input::List => &[Test::Is, Test::Not],
        }
    }
    /// Valeurs possibles : code enregistré et nom affiché.
    pub fn choices(self) -> Vec<(&'static str, &'static str)> {
        match self {
            Subject::Weekday => DAYS.iter().map(|(en, fr)| (*en, if crate::i18n::ui() == crate::Lang::FR { *fr } else { *en })).collect(),
            Subject::Orientation => vec![("landscape", tr("Paysage")), ("portrait", tr("Portrait")), ("square", tr("Carré"))],
            Subject::Flag => Flag::ALL.iter().map(|f| (f.code(), f.name())).collect(),
            Subject::Color => Label::ALL.iter().map(|l| (l.code(), l.name())).chain([("none", tr("Sans couleur"))]).collect(),
            Subject::Gps => vec![("yes", tr("Présente")), ("no", tr("Absente"))],
            _ => Vec::new(),
        }
    }
}

const DAYS: [(&str, &str); 7] = [("monday", "lundi"), ("tuesday", "mardi"), ("wednesday", "mercredi"), ("thursday", "jeudi"), ("friday", "vendredi"), ("saturday", "samedi"), ("sunday", "dimanche")];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Test {
    #[default]
    Is,
    Not,
    Contains,
    Lacks,
    Min,
    Max,
    Between,
}

impl Test {
    pub fn name(self, s: Subject) -> &'static str {
        let when = matches!(s.input(), Input::Date | Input::Hour);
        match self {
            Test::Is => tr("est"),
            Test::Not => tr("n'est pas"),
            Test::Contains => tr("contient"),
            Test::Lacks => tr("ne contient pas"),
            Test::Min if when => tr("à partir de"),
            Test::Max if when => tr("jusqu'à"),
            Test::Min => tr("au moins"),
            Test::Max => tr("au plus"),
            Test::Between => tr("entre"),
        }
    }
}

/// Un nombre écrit à la main dans le TOML vaut son texte.
fn text<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Any {
        Text(String),
        Int(i64),
        Float(f64),
        Bool(bool),
    }
    Ok(match Any::deserialize(d)? {
        Any::Text(t) => t,
        Any::Int(n) => n.to_string(),
        Any::Float(n) => n.to_string(),
        Any::Bool(b) => if b { "yes" } else { "no" }.into(),
    })
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Condition {
    pub field: Subject,
    #[serde(default)]
    pub is: Test,
    #[serde(default, deserialize_with = "text")]
    pub value: String,
    /// Fin de l'intervalle, pour « entre ».
    #[serde(default, deserialize_with = "text", skip_serializing_if = "String::is_empty")]
    pub to: String,
}

/// Un dossier sur un disque, avec des variables : « Photos/{année}/{boîtier} ».
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Place {
    /// Nom du disque, pour lire le fichier et pour le retrouver sur un autre Mac.
    pub disk: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub disk_id: String,
    /// Depuis la racine du disque.
    pub folder: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "lowercase")]
pub enum Act {
    Move(Place),
    Copy(Place),
    /// Album, créé s'il n'existe pas.
    Collect { collection: String },
    Keyword { keyword: String },
    Color {
        /// `none` : retire la couleur.
        color: String,
    },
}

impl Default for Act {
    fn default() -> Self {
        Act::Move(Place::default())
    }
}

impl Act {
    pub fn name(&self) -> &'static str {
        match self {
            Act::Move(_) => tr("Déplacer vers"),
            Act::Copy(_) => tr("Copier vers"),
            Act::Collect { .. } => tr("Ajouter à la collection"),
            Act::Keyword { .. } => tr("Ajouter le mot-clé"),
            Act::Color { .. } => tr("Mettre la couleur"),
        }
    }
    pub fn place(&self) -> Option<&Place> {
        if let Act::Move(p) | Act::Copy(p) = self { Some(p) } else { None }
    }
}

/// Une règle sans condition prend toutes les photos.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    #[serde(default)]
    pub name: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default, rename = "match")]
    pub how: How,
    #[serde(default, rename = "if")]
    pub conditions: Vec<Condition>,
    #[serde(rename = "then")]
    pub act: Act,
}

fn yes() -> bool {
    true
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum How {
    #[default]
    All,
    Any,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// La première règle qui correspond gagne.
    #[default]
    First,
    /// Toutes les règles s'appliquent.
    All,
}

/// Quand le nom est déjà pris à l'arrivée. Rien n'est jamais remplacé.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Clash {
    /// « -1 », « -2 »…
    #[default]
    Number,
    /// La photo reste où elle est.
    Stop,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleSet {
    pub name: String,
    #[serde(default)]
    pub mode: Mode,
    #[serde(default)]
    pub clash: Clash,
    #[serde(default, rename = "rule")]
    pub rules: Vec<Rule>,
}

/// Ce qu'une condition doit savoir en plus de la photo.
pub struct Around<'a> {
    /// Date locale de prise de vue ou, à défaut, du fichier.
    pub when: i64,
    /// « Disque/Photos/2026 ».
    pub folder: &'a str,
    pub member: &'a dyn Fn(CollectionId) -> bool,
}

enum Check {
    Text(String),
    Range(RangeInclusive<f64>),
    Time(RangeInclusive<i64>),
    /// Minutes ; la fin peut tomber le lendemain.
    Hours(i64, i64),
    OneOf(Vec<String>),
    Members(Vec<CollectionId>),
}

pub struct Compiled {
    any: bool,
    checks: Vec<(Subject, Test, Check)>,
    pub template: Option<Template>,
}

fn number(s: &str) -> Option<f64> {
    let s = s.trim().trim_start_matches("f/").trim_end_matches(['s', '"']).trim().replace(',', ".");
    let n = match s.split_once('/') {
        Some((a, b)) => a.trim().parse::<f64>().ok()? / b.trim().parse::<f64>().ok()?,
        None => s.parse().ok()?,
    };
    n.is_finite().then_some(n)
}

/// « 2026 », « 2026-03 » ou « 2026-03-15 » : du début à la fin. « 15/03/2026 » est compris aussi.
fn period(s: &str) -> Option<RangeInclusive<i64>> {
    let s = s.trim().replace(['/', '.'], "-");
    let mut n: Vec<&str> = s.split('-').map(str::trim).collect();
    if n.len() > 1 && n.last().is_some_and(|y| y.len() == 4) {
        n.reverse();
    }
    if n.len() > 3 || n[0].len() != 4 {
        return None;
    }
    let n: Vec<i64> = n.iter().map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let (y, m) = (n[0], n.get(1).copied().unwrap_or(1));
    if !(1..=12).contains(&m) {
        return None;
    }
    let from = date::days(y, m, n.get(2).copied().unwrap_or(1)) * 86_400;
    if n.get(2).is_some_and(|d| date::civil(from) != (y, m, *d)) {
        return None;
    }
    let next = match n.len() {
        1 => date::days(y + 1, 1, 1),
        2 if m == 12 => date::days(y + 1, 1, 1),
        2 => date::days(y, m + 1, 1),
        _ => from / 86_400 + 1,
    };
    Some(from..=next * 86_400 - 1)
}

/// « 18 », « 18:30 » ou « 18h30 », en minutes.
fn minutes(s: &str) -> Option<i64> {
    let s = s.trim().to_lowercase().replace('h', ":");
    let (h, m) = s.split_once(':').unwrap_or((&s, ""));
    let (h, m): (i64, i64) = (h.trim().parse().ok()?, if m.trim().is_empty() { 0 } else { m.trim().parse().ok()? });
    ((0..=24).contains(&h) && (0..60).contains(&m)).then_some(h * 60 + m)
}

impl Condition {
    fn compile(&self, find: &dyn Fn(&str) -> Option<CollectionId>) -> Result<Check, String> {
        let bad = |v: &str| tf!("{critere} : « {valeur} » n'est pas compris", critere = self.field.name(), valeur = v);
        if !self.field.tests().contains(&self.is) {
            return Err(tf!("{critere} : « {test} » ne s'applique pas", critere = self.field.name(), test = self.is.name(self.field)));
        }
        if self.value.trim().is_empty() || self.is == Test::Between && self.to.trim().is_empty() {
            return Err(tf!("{critere} : il manque une valeur", critere = self.field.name()));
        }
        let end = if self.is == Test::Between { &self.to } else { &self.value };
        Ok(match self.field.input() {
            Input::Text => Check::Text(fold(self.value.trim())),
            Input::Number => {
                let (a, b) = (number(&self.value).ok_or_else(|| bad(&self.value))?, number(end).ok_or_else(|| bad(end))?);
                // Les vitesses et ouvertures lues dans les photos sont arrondies.
                let near = |x: f64| x.abs() * 0.01 + 1e-9;
                Check::Range(match self.is {
                    Test::Min => a - near(a)..=f64::INFINITY,
                    Test::Max => f64::NEG_INFINITY..=a + near(a),
                    _ => a.min(b) - near(a.min(b))..=a.max(b) + near(a.max(b)),
                })
            }
            Input::Date => {
                let (a, b) = (period(&self.value).ok_or_else(|| bad(&self.value))?, period(end).ok_or_else(|| bad(end))?);
                Check::Time(match self.is {
                    Test::Min => *a.start()..=i64::MAX,
                    Test::Max => i64::MIN..=*a.end(),
                    _ => *a.start().min(b.start())..=*a.end().max(b.end()),
                })
            }
            Input::Hour => {
                let (a, b) = (minutes(&self.value).ok_or_else(|| bad(&self.value))?, minutes(end).ok_or_else(|| bad(end))?);
                match self.is {
                    Test::Min => Check::Hours(a, 24 * 60),
                    Test::Max => Check::Hours(0, a),
                    _ => Check::Hours(a, b),
                }
            }
            Input::Choice => {
                let list = self.value.split(',').map(str::trim).filter(|v| !v.is_empty());
                let code = |v: &str| {
                    let f = fold(v);
                    let day = DAYS.iter().find(|d| self.field == Subject::Weekday && f == d.1).map(|d| d.0);
                    day.or_else(|| self.field.choices().iter().find(|c| c.0 == f || fold(c.1) == f).map(|c| c.0)).map(String::from).ok_or_else(|| bad(v))
                };
                Check::OneOf(list.map(code).collect::<Result<_, _>>()?)
            }
            Input::List => {
                let list = self.value.split(',').map(str::trim).filter(|v| !v.is_empty());
                match self.field {
                    Subject::Collection => Check::Members(list.map(|v| find(v).ok_or_else(|| tf!("La collection « {nom} » n'existe pas", nom = v))).collect::<Result<_, _>>()?),
                    Subject::Extension => Check::OneOf(list.map(|v| fold(v.trim_start_matches('.'))).collect()),
                    _ => Check::OneOf(list.map(String::from).collect()),
                }
            }
        })
    }
}

impl Check {
    fn ok(&self, s: Subject, t: Test, p: &Photo, a: &Around) -> bool {
        let shot = &p.shot;
        let hit = match self {
            Check::Text(want) => {
                let have = match s {
                    Subject::Camera => fold(shot.camera.as_deref().unwrap_or_default()),
                    Subject::Lens => fold(shot.lens.as_deref().unwrap_or_default()),
                    Subject::Name => fold(if want.contains('.') { &p.name } else { p.stem() }),
                    _ => fold(a.folder),
                };
                if matches!(t, Test::Is | Test::Not) { have == *want } else { have.contains(want.as_str()) }
            }
            Check::Range(r) => {
                let (w, h) = p.upright();
                let size = |n: f64| (w > 0 && h > 0).then_some(n);
                let have = match s {
                    Subject::Focal => shot.focal.map(f64::from),
                    Subject::Aperture => shot.aperture.map(f64::from),
                    Subject::Shutter => shot.shutter.map(f64::from),
                    Subject::Iso => shot.iso.map(f64::from),
                    Subject::LongEdge => size(f64::from(w.max(h))),
                    Subject::Megapixels => size(f64::from(w) * f64::from(h) / 1e6),
                    _ => Some(f64::from(p.marks.rating)),
                };
                have.is_some_and(|n| r.contains(&n))
            }
            Check::Time(r) => r.contains(&a.when),
            Check::Hours(from, to) => {
                let m = a.when.rem_euclid(86_400) / 60;
                if from <= to { (*from..=*to).contains(&m) } else { m >= *from || m <= *to }
            }
            Check::Members(list) => list.iter().any(|c| (a.member)(*c)),
            Check::OneOf(list) if s == Subject::Keyword => list.iter().any(|k| p.marks.keywords.iter().any(|h| under(h, k))),
            Check::OneOf(list) => {
                let ext;
                let have = match s {
                    Subject::Weekday => DAYS[(a.when.div_euclid(86_400) + 3).rem_euclid(7) as usize].0,
                    Subject::Orientation => match p.upright() {
                        (w, h) if w == 0 || h == 0 => return false,
                        (w, h) if w > h => "landscape",
                        (w, h) if w < h => "portrait",
                        _ => "square",
                    },
                    Subject::Flag => p.marks.flag.code(),
                    Subject::Color => p.marks.label.map_or("none", Label::code),
                    Subject::Gps => if shot.gps.is_some() { "yes" } else { "no" },
                    _ => {
                        ext = fold(p.name.rsplit_once('.').map_or("", |e| e.1));
                        &ext
                    }
                };
                // « jpg » et « jpeg », « tif » et « tiff » : la même chose.
                let same = |a: &str, b: &str| a == b || s == Subject::Extension && [("jpg", "jpeg"), ("tif", "tiff")].iter().any(|(x, y)| (a, b) == (*x, *y) || (a, b) == (*y, *x));
                list.iter().any(|v| same(v, have))
            }
        };
        hit != matches!(t, Test::Not | Test::Lacks)
    }
}

impl Rule {
    /// Vérifie toute la règle. `find` : collection d'après son nom.
    pub fn compile(&self, find: &dyn Fn(&str) -> Option<CollectionId>) -> Result<Compiled, String> {
        let checks = self.conditions.iter().map(|c| Ok((c.field, c.is, c.compile(find)?))).collect::<Result<_, String>>()?;
        let empty = |s: &str, m: &'static str| if s.trim().is_empty() { Err(m.to_string()) } else { Ok(()) };
        let template = match &self.act {
            Act::Move(p) | Act::Copy(p) => {
                empty(&format!("{}{}", p.disk, p.disk_id), tr("Choisis le dossier de destination."))?;
                empty(&p.folder, tr("Choisis le dossier de destination."))?;
                let t = Template::parse(p.folder.trim_matches('/'))?;
                if let Some(v) = t.not_for_rules() {
                    return Err(tf!("{variable} ne sert que pour un import", variable = format!("{{{}}}", v.name())));
                }
                Some(t)
            }
            Act::Collect { collection } => empty(collection, tr("Choisis une collection.")).map(|()| None)?,
            Act::Keyword { keyword } => empty(&keywords::clean(keyword), tr("Écris un mot-clé.")).map(|()| None)?,
            Act::Color { color } => {
                if color != "none" && !Label::ALL.iter().any(|l| l.code() == color) {
                    return Err(tr("Choisis une couleur.").into());
                }
                None
            }
        };
        Ok(Compiled { any: self.how == How::Any, checks, template })
    }

    /// Nom, ou à défaut ce que fait la règle.
    pub fn title(&self) -> String {
        if !self.name.trim().is_empty() {
            return self.name.trim().into();
        }
        match &self.act {
            Act::Move(p) | Act::Copy(p) => format!("{} {}", self.act.name(), p.folder),
            Act::Collect { collection } => format!("{} {collection}", self.act.name()),
            Act::Keyword { keyword } => format!("{} {keyword}", self.act.name()),
            Act::Color { color } => format!("{} {}", self.act.name(), Label::ALL.iter().find(|l| l.code() == color).map_or(tr("Sans couleur"), |l| l.name())),
        }
    }
}

impl Compiled {
    /// Collections citées par les conditions.
    pub fn collections(&self) -> Vec<CollectionId> {
        self.checks.iter().flat_map(|c| if let Check::Members(l) = &c.2 { l.clone() } else { Vec::new() }).collect()
    }
    pub fn matches(&self, p: &Photo, a: &Around) -> bool {
        let mut each = self.checks.iter().map(|(s, t, c)| c.ok(*s, *t, p, a));
        if self.any && !self.checks.is_empty() { each.any(|b| b) } else { each.all(|b| b) }
    }
}

/// Sous-dossiers d'une photo, ou la variable qui n'a pas de valeur pour elle.
pub fn folders(t: &Template, f: &Facts) -> Result<String, String> {
    match t.missing(f) {
        Some(v) => Err(v),
        None => Ok(t.folders(f).join("/")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filter::tests::photo;

    fn cond(field: Subject, is: Test, value: &str, to: &str) -> Condition {
        Condition { field, is, value: value.into(), to: to.into() }
    }

    fn rule(how: How, conditions: Vec<Condition>) -> Rule {
        Rule { how, conditions, enabled: true, act: Act::Color { color: "red".into() }, ..Default::default() }
    }

    #[test]
    fn conditions() {
        let mut p = photo(1, "P1000042.RW2");
        p.shot.camera = Some("DC-S5M2".into());
        p.shot.focal = Some(35.0);
        p.shot.aperture = Some(2.8);
        p.shot.shutter = Some(1.0 / 250.0);
        p.shot.iso = Some(3200);
        (p.shot.width, p.shot.height) = (6000, 4000);
        p.marks.keywords = vec!["Client|Dupont|Mariage".into()];
        p.marks.rating = 4;
        // Samedi 12 décembre 2026, 23 h 30.
        let when = date::parse("2026-12-12T23:30:00").unwrap();
        let a = Around { when, folder: "SSD/Photos/Été", member: &|c| c == 7 };
        let find = |n: &str| (n == "Mer").then_some(7);
        let ok = |c: Condition| rule(How::All, vec![c]).compile(&find).unwrap().matches(&p, &a);
        use Subject::*;
        for c in [
            cond(Camera, Test::Contains, "s5", ""),
            cond(Lens, Test::Lacks, "sigma", ""),
            cond(Focal, Test::Between, "24", "70"),
            cond(Aperture, Test::Is, "f/2,8", ""),
            cond(Shutter, Test::Max, "1/250", ""),
            cond(Iso, Test::Min, "3200", ""),
            cond(Date, Test::Is, "2026", ""),
            cond(Date, Test::Between, "2026-12", "2027-01-15"),
            cond(Date, Test::Is, "12/12/2026", ""),
            cond(Hour, Test::Between, "22:00", "4h"),
            cond(Weekday, Test::Is, "samedi, sunday", ""),
            cond(Orientation, Test::Is, "landscape", ""),
            cond(LongEdge, Test::Min, "6000", ""),
            cond(Megapixels, Test::Is, "24", ""),
            cond(Extension, Test::Is, "jpg, .rw2", ""),
            cond(Name, Test::Contains, "0042", ""),
            cond(Folder, Test::Contains, "photos/ete", ""),
            cond(Rating, Test::Min, "4", ""),
            cond(Flag, Test::Not, "reject", ""),
            cond(Color, Test::Is, "none", ""),
            cond(Keyword, Test::Is, "Dupont", ""),
            cond(Collection, Test::Is, "Mer", ""),
            cond(Gps, Test::Is, "no", ""),
        ] {
            assert!(ok(c.clone()), "{c:?}");
        }
        for c in [cond(Camera, Test::Is, "S5", ""), cond(Iso, Test::Max, "1600", ""), cond(Date, Test::Max, "2026-11", ""), cond(Hour, Test::Max, "18", ""), cond(Weekday, Test::Not, "saturday", ""), cond(Extension, Test::Is, "jpg", "")] {
            assert!(!ok(c.clone()), "{c:?}");
        }
        for c in [cond(Iso, Test::Min, "beaucoup", ""), cond(Date, Test::Is, "2026-02-30", ""), cond(Iso, Test::Contains, "3", ""), cond(Hour, Test::Between, "25", "3"), cond(Collection, Test::Is, "Rien", ""), cond(Camera, Test::Is, " ", ""), cond(Focal, Test::Between, "3", "")] {
            assert!(rule(How::All, vec![c.clone()]).compile(&find).is_err(), "{c:?}");
        }
        let (yes, no) = (cond(Iso, Test::Min, "100", ""), cond(Iso, Test::Min, "9999", ""));
        let m = |h, l: Vec<Condition>| rule(h, l).compile(&find).unwrap().matches(&p, &a);
        assert!(m(How::Any, vec![no.clone(), yes.clone()]) && !m(How::All, vec![no, yes]));
        assert!(m(How::Any, vec![]) && m(How::All, vec![]), "sans condition : toutes les photos");
    }

    #[test]
    fn jpg_ou_jpeg() {
        let p = photo(1, "a.JPEG");
        let a = Around { when: 0, folder: "", member: &|_| false };
        let r = rule(How::All, vec![cond(Subject::Extension, Test::Is, "jpg", "")]);
        assert!(r.compile(&|_| None).unwrap().matches(&p, &a));
    }

    #[test]
    fn dossiers_a_variables() {
        let k = vec!["Client|Dupont|Mariage".to_string()];
        let f = Facts { when: date::parse("2026-12-12T23:30:00").unwrap(), camera: "DC-S5M2", keywords: &k, stem: "a", ..Default::default() };
        let go = |s: &str| folders(&Template::parse(s).unwrap(), &f);
        assert_eq!(go("Photos/{année}/{boîtier}/").unwrap(), "Photos/2026/DC-S5M2");
        assert_eq!(go("Clients/{mot-clé:Client}").unwrap(), "Clients/Dupont");
        assert_eq!(go("Clients/{keyword:client}/{mois}").unwrap(), "Clients/Dupont/12");
        assert_eq!(go("{mot-clé:Lieu}/x").unwrap_err(), "{mot-clé:Lieu}");
        assert!(go("a/{objectif}").is_err());
        assert!(Template::parse("{mot-clé}").is_err());
        let r = Rule { act: Act::Move(Place { disk: "D".into(), folder: "{compteur}".into(), ..Default::default() }), ..Default::default() };
        assert!(r.compile(&|_| None).is_err());
    }
}
