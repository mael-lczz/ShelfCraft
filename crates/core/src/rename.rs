//! Modèles de noms : « {date}_{projet}_{compteur} ». Servent aux sous-dossiers et au renommage à
//! l'import ; le renommage par lots s'appuiera sur le même moteur.

use crate::keywords::fold;
use crate::{date, i18n, tf, tr};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Var {
    Date,
    Time,
    Year,
    Month,
    Day,
    Camera,
    Lens,
    Name,
    Counter,
    Project,
}

impl Var {
    pub const ALL: [Var; 10] = [Var::Date, Var::Time, Var::Year, Var::Month, Var::Day, Var::Camera, Var::Lens, Var::Name, Var::Counter, Var::Project];
    /// Noms français et anglais : les deux sont compris, quelle que soit la langue de l'interface.
    fn names(self) -> (&'static str, &'static str) {
        match self {
            Var::Date => ("date", "date"),
            Var::Time => ("heure", "time"),
            Var::Year => ("année", "year"),
            Var::Month => ("mois", "month"),
            Var::Day => ("jour", "day"),
            Var::Camera => ("boîtier", "camera"),
            Var::Lens => ("objectif", "lens"),
            Var::Name => ("nom d'origine", "original name"),
            Var::Counter => ("compteur", "counter"),
            Var::Project => ("projet", "project"),
        }
    }
    /// Nom dans la langue de l'interface.
    pub fn name(self) -> &'static str {
        let (fr, en) = self.names();
        if i18n::ui() == i18n::Lang::FR { fr } else { en }
    }
    fn find(s: &str) -> Option<Var> {
        let s = fold(s.trim()).replace('’', "'");
        Var::ALL.into_iter().find(|v| fold(v.names().0) == s || v.names().1 == s)
    }
}

/// Écriture de `{date}`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DateStyle {
    #[default]
    Dashes,
    Compact,
    Underscores,
    Short,
    DayFirst,
}

impl DateStyle {
    pub const ALL: [DateStyle; 5] = [DateStyle::Dashes, DateStyle::Compact, DateStyle::Underscores, DateStyle::Short, DateStyle::DayFirst];
    pub fn text(self, secs: i64) -> String {
        let (y, m, d) = date::civil(secs);
        match self {
            DateStyle::Dashes => format!("{y:04}-{m:02}-{d:02}"),
            DateStyle::Compact => format!("{y:04}{m:02}{d:02}"),
            DateStyle::Underscores => format!("{y:04}_{m:02}_{d:02}"),
            DateStyle::Short => format!("{:02}{m:02}{d:02}", y.rem_euclid(100)),
            DateStyle::DayFirst => format!("{d:02}-{m:02}-{y:04}"),
        }
    }
}

/// Ce que les variables remplacent, pour une photo.
#[derive(Clone, Debug, Default)]
pub struct Facts<'a> {
    /// Date locale de prise de vue.
    pub when: i64,
    pub camera: &'a str,
    pub lens: &'a str,
    /// Nom d'origine, sans extension.
    pub stem: &'a str,
    pub counter: u32,
    pub project: &'a str,
    pub date: DateStyle,
    /// Pour `{mot-clé:Client}` : ce qui suit « Client » dans « Client|Dupont ».
    pub keywords: &'a [String],
}

#[derive(Clone, Debug, PartialEq)]
enum Part {
    Text(String),
    /// Variable et, pour le compteur, nombre de chiffres.
    Var(Var, usize),
    /// `{mot-clé:Client}`.
    Keyword(String),
}

fn keyword_name() -> &'static str {
    if i18n::ui() == i18n::Lang::FR { "mot-clé" } else { "keyword" }
}

/// Le niveau juste sous `parent`.
fn below<'a>(list: &'a [String], parent: &str) -> &'a str {
    let want: Vec<String> = parent.split('|').map(fold).collect();
    list.iter()
        .find_map(|k| {
            let levels: Vec<&str> = k.split('|').collect();
            let at = levels.windows(want.len()).position(|w| w.iter().zip(&want).all(|(a, b)| fold(a) == *b))?;
            levels.get(at + want.len()).copied()
        })
        .unwrap_or_default()
}

/// Le même modèle, avec les variables dans la langue de l'interface.
pub fn localize(s: &str) -> String {
    let Ok(t) = Template::parse(s) else { return s.into() };
    t.0.iter()
        .map(|p| match p {
            Part::Text(t) => t.clone(),
            Part::Var(Var::Counter, n) if *n != DIGITS => format!("{{{}:{n}}}", Var::Counter.name()),
            Part::Var(v, _) => format!("{{{}}}", v.name()),
            Part::Keyword(k) => format!("{{{}:{k}}}", keyword_name()),
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Template(Vec<Part>);

const DIGITS: usize = 4;
/// Place gardée pour « -99 », l'extension et « .xmp » : un nom de fichier tient en 255 octets.
const MAX_BYTES: usize = 200;

impl Template {
    pub fn parse(s: &str) -> Result<Template, String> {
        let mut parts = Vec::new();
        let mut rest = s;
        while let Some(a) = rest.find(['{', '}']) {
            if rest[a..].starts_with('}') {
                return Err(tr("Une accolade } n'est pas ouverte.").into());
            }
            if a > 0 {
                parts.push(Part::Text(rest[..a].into()));
            }
            let tail = &rest[a + 1..];
            let b = tail.find('}').ok_or(tr("Une accolade { n'est pas fermée."))?;
            let (name, digits) = tail[..b].split_once(':').map_or((&tail[..b], None), |(n, d)| (n, Some(d)));
            let unknown = || tf!("Variable inconnue : {nom}", nom = format!("{{{}}}", &tail[..b]));
            if matches!(fold(name.trim()).as_str(), "mot-cle" | "keyword") {
                let k = digits.map(crate::keywords::clean).filter(|k| !k.is_empty()).ok_or_else(|| tf!("Précise le mot-clé : {exemple}", exemple = format!("{{{}:Client}}", keyword_name())))?;
                parts.push(Part::Keyword(k));
                rest = &tail[b + 1..];
                continue;
            }
            let v = Var::find(name).ok_or_else(unknown)?;
            let digits = match digits {
                None => DIGITS,
                Some(d) if v == Var::Counter => d.trim().parse().ok().filter(|n| (1..=9).contains(n)).ok_or_else(unknown)?,
                Some(_) => return Err(unknown()),
            };
            parts.push(Part::Var(v, digits));
            rest = &tail[b + 1..];
        }
        if !rest.is_empty() {
            parts.push(Part::Text(rest.into()));
        }
        Ok(Template(parts))
    }

    pub fn uses(&self, v: Var) -> bool {
        self.0.iter().any(|p| matches!(p, Part::Var(x, _) if *x == v))
    }

    /// Première variable sans valeur pour cette photo, telle qu'elle s'écrit.
    pub fn missing(&self, f: &Facts) -> Option<String> {
        self.0.iter().find_map(|p| match p {
            Part::Var(Var::Camera, _) if f.camera.trim().is_empty() => Some(format!("{{{}}}", Var::Camera.name())),
            Part::Var(Var::Lens, _) if f.lens.trim().is_empty() => Some(format!("{{{}}}", Var::Lens.name())),
            Part::Keyword(k) if below(f.keywords, k).is_empty() => Some(format!("{{{}:{k}}}", keyword_name())),
            _ => None,
        })
    }

    /// Une variable qui n'a de sens que pour un import.
    pub fn not_for_rules(&self) -> Option<Var> {
        [Var::Counter, Var::Project].into_iter().find(|v| self.uses(*v))
    }

    /// Début du modèle, avant la première variable : un dossier toujours le même.
    pub fn fixed(&self) -> String {
        match self.0.as_slice() {
            [] => String::new(),
            [Part::Text(t)] => t.trim_matches('/').into(),
            [Part::Text(t), ..] => t.rsplit_once('/').map_or("", |s| s.0).trim_matches('/').into(),
            _ => String::new(),
        }
    }

    /// Texte rempli. Les « / » du modèle restent ; ceux des valeurs disparaissent.
    fn fill(&self, f: &Facts) -> String {
        const SEPS: [char; 4] = ['-', '_', ' ', '.'];
        let mut out = String::new();
        // Une valeur vide emporte le séparateur qui la suit : « 2026-12-13__0001 » serait laid.
        let mut hole = false;
        for p in &self.0 {
            let v = match p {
                Part::Text(t) if hole && (out.is_empty() || out.ends_with(SEPS) || out.ends_with('/')) => t.trim_start_matches(SEPS).to_string(),
                Part::Text(t) => t.clone(),
                Part::Keyword(k) => safe(below(f.keywords, k)),
                Part::Var(v, digits) => {
                    let (y, m, d) = date::civil(f.when);
                    let t = f.when.rem_euclid(86_400);
                    let s = match v {
                        Var::Date => f.date.text(f.when),
                        Var::Time => format!("{:02}{:02}{:02}", t / 3600, t / 60 % 60, t % 60),
                        Var::Year => format!("{y:04}"),
                        Var::Month => format!("{m:02}"),
                        Var::Day => format!("{d:02}"),
                        Var::Camera => f.camera.into(),
                        Var::Lens => f.lens.into(),
                        Var::Name => f.stem.into(),
                        Var::Counter => format!("{:0w$}", f.counter, w = *digits),
                        Var::Project => f.project.into(),
                    };
                    safe(&s)
                }
            };
            hole = v.is_empty();
            out.push_str(&v);
        }
        if hole { out.trim_end_matches(SEPS).into() } else { out }
    }

    /// Nom de fichier sans extension. Jamais vide : à défaut, le nom d'origine.
    pub fn name(&self, f: &Facts) -> String {
        let s = level(&self.fill(f).replace('/', "-"));
        if s.is_empty() { level(&safe(f.stem)) } else { s }
    }

    /// Sous-dossiers, sans niveau vide ni « .. ».
    pub fn folders(&self, f: &Facts) -> Vec<String> {
        self.fill(f).split('/').map(level).filter(|l| !l.is_empty()).collect()
    }
}

/// Retire ce qu'un système de fichiers (macOS, Windows, cartes exFAT) refuse.
fn safe(s: &str) -> String {
    s.trim().chars().map(|c| if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '-' } else { c }).collect()
}

/// Un niveau de chemin : ni caché, ni trop long.
fn level(s: &str) -> String {
    // Le « / » a déjà été traité ; les autres interdits peuvent venir du texte libre.
    let s = safe(s);
    let s = s.trim_start_matches(['.', ' ']);
    let mut end = s.len().min(MAX_BYTES);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].trim_end_matches(['.', ' ']).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> Facts<'static> {
        Facts { when: date::parse("2026-12-13T09:05:07").unwrap(), camera: "DC-S5M2", lens: "LUMIX S 20-60/F3.5", stem: "P1000042", counter: 7, project: "Été : mer", date: DateStyle::Dashes, keywords: &[] }
    }
    fn name(t: &str) -> String {
        Template::parse(t).unwrap().name(&facts())
    }

    #[test]
    fn modele_dans_la_langue() {
        let t = "{year}/{date}-{compteur:3} {original name}_{counter}";
        let l = localize(t);
        assert_eq!(Template::parse(&l), Template::parse(t));
        assert_eq!(localize("{oups"), "{oups");
    }

    #[test]
    fn variables_des_deux_langues() {
        assert_eq!(name("{date}_{heure}_{compteur}"), "2026-12-13_090507_0007");
        assert_eq!(name("{DATE} {time} {counter:2}"), "2026-12-13 090507 07");
        assert_eq!(name("{boitier}-{lens}"), "DC-S5M2-LUMIX S 20-60-F3.5");
        assert_eq!(name("{nom d’origine}-{original name}"), "P1000042-P1000042");
        assert_eq!(name("{projet}"), "Été - mer");
        for v in Var::ALL {
            assert_eq!(Template::parse(&format!("{{{}}}", v.name())).unwrap(), Template::parse(&format!("{{{}}}", v.names().1)).unwrap());
        }
        for s in DateStyle::ALL {
            assert!(!s.text(facts().when).contains('/'));
        }
        assert_eq!(DateStyle::Short.text(facts().when), "261213");
    }

    #[test]
    fn modeles_invalides() {
        for t in ["{date", "date}", "{truc}", "{date:3}", "{compteur:x}", "{compteur:0}", "{}"] {
            assert!(Template::parse(t).is_err(), "{t}");
        }
    }

    #[test]
    fn noms_toujours_utilisables() {
        let none = Facts { stem: "IMG_1", ..Default::default() };
        let n = |t: &str| Template::parse(t).unwrap().name(&none);
        assert_eq!(n(""), "IMG_1");
        assert_eq!(n("{projet}"), "IMG_1");
        assert_eq!(n("{projet}_{nom d'origine}"), "IMG_1");
        assert_eq!(n("a_{projet}_{nom d'origine}"), "a_IMG_1");
        assert_eq!(n("{nom d'origine}_{objectif}"), "IMG_1");
        assert_eq!(n("../{nom d'origine}: a*b"), "-IMG_1- a-b");
        assert!(n(&"é".repeat(400)).len() <= MAX_BYTES);
    }

    #[test]
    fn sous_dossiers() {
        let f = |t: &str, f: &Facts| Template::parse(t).unwrap().folders(f);
        assert_eq!(f("{année}/{année}-{mois}-{jour}", &facts()), ["2026", "2026-12-13"]);
        assert_eq!(f("/../{objectif}//./{projet}/", &facts()), ["LUMIX S 20-60-F3.5", "Été - mer"]);
        assert_eq!(f("{projet}/{année}", &Facts::default()), ["1970"]);
        assert!(f("", &facts()).is_empty());
    }
}
