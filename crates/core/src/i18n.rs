//! Langues de l'interface.
//!
//! Le texte français écrit dans le code sert de clé ; `locales/<code>.json` donne sa traduction.
//! Un texte absent du catalogue s'affiche en français, et les tests le signalent. Deux sens d'un même
//! mot français se distinguent par « ##contexte », jamais affiché : « Annuler##défaire ».
//!
//! Ajouter une langue : créer `locales/<code>.json` (copier `en.json` et traduire les valeurs), puis
//! ajouter une ligne à `LANGS`. Rien d'autre à changer.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::cell::Cell;
use std::collections::HashMap;
use std::fmt::Display;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

struct Info {
    code: &'static str,
    /// Nom de la langue, dans cette langue.
    name: &'static str,
    /// Catalogue ; vide pour le français, langue des clés.
    json: &'static str,
    /// Ce nombre prend-il le singulier ?
    one: fn(usize) -> bool,
    decimal: char,
    /// Séparateur de colonnes habituel des tableurs.
    csv: char,
}

const LANGS: &[Info] = &[
    Info { code: "fr", name: "Français", json: "", one: |n| n < 2, decimal: ',', csv: ';' },
    Info { code: "en", name: "English", json: include_str!("../locales/en.json"), one: |n| n == 1, decimal: '.', csv: ',' },
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Lang(u8);

#[derive(Deserialize, Default)]
#[serde(default)]
struct Catalog {
    strings: HashMap<String, String>,
}

struct Tables {
    strings: HashMap<&'static str, &'static str>,
}

fn tables(l: Lang) -> &'static Tables {
    static T: OnceLock<Vec<OnceLock<Tables>>> = OnceLock::new();
    let all = T.get_or_init(|| LANGS.iter().map(|_| OnceLock::new()).collect());
    all[l.0 as usize].get_or_init(|| {
        let json = LANGS[l.0 as usize].json;
        let c: Catalog = if json.is_empty() { Catalog::default() } else { serde_json::from_str(json).unwrap_or_default() };
        let keep = |m: HashMap<String, String>| m.into_iter().map(|(k, v)| (&*k.leak(), &*v.leak())).collect();
        Tables { strings: keep(c.strings) }
    })
}

impl Lang {
    pub const FR: Lang = Lang(0);
    pub const EN: Lang = Lang(1);

    pub fn all() -> impl Iterator<Item = Lang> {
        (0..LANGS.len() as u8).map(Lang)
    }
    pub fn from_code(code: &str) -> Option<Lang> {
        let code = code.split(['-', '_', '.']).next().unwrap_or_default().to_lowercase();
        Lang::all().find(|l| l.code() == code)
    }
    pub fn code(self) -> &'static str {
        LANGS[self.0 as usize].code
    }
    pub fn name(self) -> &'static str {
        LANGS[self.0 as usize].name
    }
    pub fn decimal(self) -> char {
        LANGS[self.0 as usize].decimal
    }
    pub fn csv(self) -> char {
        LANGS[self.0 as usize].csv
    }
    /// « 2,8 », « 35 » : au plus `digits` décimales, sans zéros inutiles.
    pub fn number(self, v: f64, digits: usize) -> String {
        let s = format!("{v:.digits$}");
        let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.') } else { &s };
        s.replace('.', &self.decimal().to_string())
    }
    pub fn one(self, n: usize) -> bool {
        (LANGS[self.0 as usize].one)(n)
    }
    /// Langue du système, ou l'anglais si elle n'est pas traduite.
    pub fn system() -> Lang {
        if let Some(l) = std::env::var("SHELFCRAFT_LANG").ok().and_then(|c| Lang::from_code(&c)) {
            return l;
        }
        sys_locale::get_locales().find_map(|c| Lang::from_code(&c)).unwrap_or(Lang::EN)
    }
    /// Traduction de `key`, ou `key` s'il n'y en a pas.
    pub fn tr(self, key: &str) -> &str {
        self.find(key).unwrap_or_else(|| {
            #[cfg(debug_assertions)]
            if self != Lang::FR {
                MISSING.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(key.into());
            }
            key.split("##").next().unwrap_or(key)
        })
    }
    /// Traduction de `key`, si elle existe.
    pub fn find(self, key: &str) -> Option<&'static str> {
        tables(self).strings.get(key).copied()
    }
    pub fn strings(self) -> impl Iterator<Item = (&'static str, &'static str)> {
        tables(self).strings.iter().map(|(k, v)| (*k, *v))
    }
    /// Traduction à trous : « {n} photos », avec `n` dans `args`.
    pub fn fill(self, key: &str, args: &[(&str, &dyn Display)]) -> String {
        fill(self.tr(key), args)
    }
}

#[cfg(debug_assertions)]
static MISSING: std::sync::Mutex<std::collections::BTreeSet<String>> = std::sync::Mutex::new(std::collections::BTreeSet::new());

/// Textes demandés sans traduction depuis le lancement (pour les tests).
#[cfg(debug_assertions)]
pub fn missing() -> Vec<String> {
    MISSING.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().cloned().collect()
}

impl Serialize for Lang {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.code())
    }
}
/// Une langue inconnue (version plus récente) se lit comme du français, la langue des clés.
impl<'de> Deserialize<'de> for Lang {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Lang::from_code(&String::deserialize(d)?).unwrap_or_default())
    }
}

// --- Langue de l'interface -----------------------------------------------------------------------

static UI: AtomicU8 = AtomicU8::new(0);
thread_local! {
    static HERE: Cell<Option<Lang>> = const { Cell::new(None) };
}

/// Change la langue de l'interface, pour ce fil et ceux qui n'en ont pas choisi.
pub fn set_ui(l: Lang) {
    UI.store(l.0, Ordering::Relaxed);
    HERE.set(Some(l));
}

pub fn ui() -> Lang {
    HERE.get().unwrap_or_else(|| Lang(UI.load(Ordering::Relaxed)))
}

/// Texte dans la langue de l'interface.
pub fn tr(key: &str) -> &str {
    ui().tr(key)
}

pub fn fill(text: &str, args: &[(&str, &dyn Display)]) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut rest = text;
    while let Some(a) = rest.find('{') {
        out.push_str(&rest[..a]);
        let tail = &rest[a + 1..];
        match tail.find('}').and_then(|b| args.iter().find(|x| x.0 == &tail[..b]).map(|x| (b, x.1))) {
            Some((b, v)) => {
                out.push_str(&v.to_string());
                rest = &tail[b + 1..];
            }
            None => {
                out.push('{');
                rest = tail;
            }
        }
    }
    out + rest
}

/// `tf!("Photo {n}", n = 3)` : texte à trous, dans la langue de l'interface.
#[macro_export]
macro_rules! tf {
    ($key:literal $(, $name:ident = $v:expr)+ $(,)?) => {
        $crate::i18n::ui().fill($key, &[$((stringify!($name), &$v as &dyn std::fmt::Display)),+])
    };
}

/// `tn!(n, "{n} photo", "{n} photos")` : accord en nombre ; `n` est toujours disponible.
#[macro_export]
macro_rules! tn {
    ($n:expr, $one:literal, $many:literal $(, $name:ident = $v:expr)* $(,)?) => {{
        let (n, l) = ($n, $crate::i18n::ui());
        l.fill(if l.one(n) { $one } else { $many }, &[("n", &n as &dyn std::fmt::Display) $(, (stringify!($name), &$v as &dyn std::fmt::Display))*])
    }};
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn langues() {
        assert_eq!(Lang::from_code("en-GB"), Some(Lang::EN));
        assert_eq!(Lang::from_code("fr_FR.UTF-8"), Some(Lang::FR));
        assert_eq!(Lang::from_code("xx"), None);
        assert_eq!(serde_json::from_str::<Lang>("\"xx\"").unwrap(), Lang::FR);
        assert!(Lang::FR.one(0) && !Lang::EN.one(0) && Lang::EN.one(1));
        assert_eq!((Lang::FR.tr("Annuler##défaire"), Lang::EN.tr("Annuler##défaire"), Lang::EN.tr("Annuler")), ("Annuler", "Undo", "Cancel"));
        assert_eq!(fill("{a} {b} {a} {", &[("a", &1)]), "1 {b} 1 {");
    }

    /// Les trous d'un texte se retrouvent dans sa traduction, et aucune n'est vide.
    #[test]
    fn trous_et_vides() {
        let holes = |s: &str| {
            let mut v: Vec<String> = s.split('{').skip(1).filter_map(|p| p.split_once('}')).map(|p| p.0.to_string()).collect();
            v.sort();
            v
        };
        for l in Lang::all() {
            for (k, v) in l.strings() {
                assert_eq!(holes(k), holes(v), "{} : « {k} »", l.code());
                assert!(!v.trim().is_empty(), "{} : « {k} »", l.code());
            }
        }
    }

    /// Chaque texte écrit dans le code est traduit dans chaque langue.
    #[test]
    fn tout_est_traduit() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut keys: Vec<String> = Vec::new();
        for dir in ["core/src", "media/src", "catalog/src", "frames/src", "engine/src", "mcp/src", "ui/src", "platform-macos/src"] {
            for f in std::fs::read_dir(root.join(dir)).unwrap().flatten() {
                let p = f.path();
                if p.ends_with("tests.rs") || p.ends_with("i18n.rs") {
                    continue;
                }
                collect(&std::fs::read_to_string(p).unwrap(), &mut keys);
            }
        }
        assert!(keys.len() > 100, "{} textes trouvés", keys.len());
        for l in Lang::all().filter(|l| *l != Lang::FR) {
            let mut miss: Vec<&String> = keys.iter().filter(|k| l.find(k).is_none()).collect();
            miss.sort();
            miss.dedup();
            assert!(miss.is_empty(), "{} textes sans traduction en {} :\n{}", miss.len(), l.code(), miss.iter().map(|k| format!("{k:?}")).collect::<Vec<_>>().join("\n"));
        }
    }

    /// Littéraux donnés à `tr(`, `.tr(`, `tf!(`, `tn!(` et `.fill(`.
    fn collect(src: &str, out: &mut Vec<String>) {
        let code = src.split("#[cfg(test)]\nmod tests").next().unwrap();
        for (open, n) in [("tr(", 1), ("tf!(", 1), ("fill(", 1), ("tn!(", 2)] {
            for (i, _) in code.match_indices(open) {
                if code[..i].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
                    continue;
                }
                let mut rest = code[i + open.len()..].trim_start();
                if open == "tn!(" {
                    // Le nombre d'abord : jusqu'à la première virgule hors parenthèses.
                    let mut depth = 0;
                    let Some(end) = rest.char_indices().find(|(_, c)| {
                        depth += matches!(c, '(' | '[') as i32 - matches!(c, ')' | ']') as i32;
                        *c == ',' && depth == 0
                    }) else { continue };
                    rest = rest[end.0 + 1..].trim_start();
                }
                for _ in 0..n {
                    let Some((lit, after)) = literal(rest) else { break };
                    out.push(lit);
                    rest = after.trim_start().trim_start_matches(',').trim_start();
                }
            }
        }
    }

    fn literal(s: &str) -> Option<(String, &str)> {
        let body = s.strip_prefix('"')?;
        let mut esc = false;
        let end = body.char_indices().find(|(_, c)| {
            let stop = *c == '"' && !esc;
            esc = *c == '\\' && !esc;
            stop
        })?;
        let raw = body[..end.0].replace("\\u{a0}", "\u{a0}").replace("\\n", "\n").replace("\\\"", "\"").replace("\\\\", "\\");
        // Fin de ligne échappée : la suite reprend au premier caractère visible.
        let mut lines = raw.split("\\\n");
        let mut out = lines.next().unwrap_or_default().to_string();
        lines.for_each(|l| out.push_str(l.trim_start()));
        Some((out, &body[end.0 + 1..]))
    }
}
