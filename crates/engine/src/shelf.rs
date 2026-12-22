//! Réglages nommés de l'utilisateur, règles et cadres : un fichier TOML lisible chacun.

use serde::{Serialize, de::DeserializeOwned};
use shelfcraft_core::*;
use std::path::{Path, PathBuf};

pub trait Named: Clone + Serialize + DeserializeOwned {
    /// Dossier, à côté du catalogue.
    const DIR: &'static str;
    fn name(&self) -> &str;
    fn rename(&mut self, n: String);
    fn nameless() -> String;
    fn taken(n: &str) -> String;
}

pub struct Shelf<T> {
    list: Vec<(PathBuf, T)>,
    /// Fichiers illisibles : gardés tels quels, et signalés.
    pub broken: Vec<String>,
    pub rev: u64,
}

fn dir<T: Named>() -> PathBuf {
    settings::data_dir().join(T::DIR)
}

fn same(a: &str, b: &str) -> bool {
    keywords::fold(a.trim()) == keywords::fold(b.trim())
}

impl<T: Named> Shelf<T> {
    pub fn load() -> Self {
        let mut s = Shelf { list: Vec::new(), broken: Vec::new(), rev: 0 };
        for e in std::fs::read_dir(dir::<T>()).into_iter().flatten().flatten() {
            let path = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            if path.extension().is_none_or(|x| x != "toml") || name.starts_with('.') {
                continue;
            }
            match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| read(&t)) {
                Ok(v) => s.list.push((path, v)),
                Err(e) => s.broken.push(format!("{name} : {e}")),
            }
        }
        s.sort();
        s
    }
    fn sort(&mut self) {
        self.list.sort_by(|a, b| filter::natural(a.1.name(), b.1.name()));
        self.rev += 1;
    }
    pub fn all(&self) -> Vec<T> {
        self.list.iter().map(|s| s.1.clone()).collect()
    }
    pub fn get(&self, name: &str) -> Option<T> {
        self.list.iter().map(|s| &s.1).find(|s| same(s.name(), name)).cloned()
    }

    /// `old` : le nom précédent, `None` pour un nouveau.
    pub fn save(&mut self, old: Option<&str>, mut v: T) -> Result<(), String> {
        let name = v.name().split_whitespace().collect::<Vec<_>>().join(" ");
        if name.is_empty() {
            return Err(T::nameless());
        }
        let at = old.and_then(|o| self.list.iter().position(|x| same(x.1.name(), o)));
        if self.list.iter().enumerate().any(|(k, x)| Some(k) != at && same(x.1.name(), &name)) {
            return Err(T::taken(&name));
        }
        let stem: String = keywords::fold(&name).chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).take(60).collect();
        v.rename(name);
        let text = write(&v)?;
        let current = at.map(|k| self.list[k].0.clone());
        let free = |p: &Path| Some(p) == current.as_deref() || !p.exists();
        // Un fichier illisible ou posé là par l'utilisateur n'est jamais remplacé.
        let path = (0..).map(|n| dir::<T>().join(if n == 0 { format!("{stem}.toml") } else { format!("{stem}-{n}.toml") })).find(|p| free(p)).unwrap_or_default();
        settings::write_atomic(&path, text.as_bytes()).map_err(|e| e.to_string())?;
        if let Some(c) = current.filter(|c| *c != path) {
            let _ = std::fs::remove_file(c);
        }
        match at {
            Some(k) => self.list[k] = (path, v),
            None => self.list.push((path, v)),
        }
        self.sort();
        Ok(())
    }

    /// Le fichier va à la Corbeille.
    pub fn delete(&mut self, name: &str, sys: &dyn Platform) -> Result<(), String> {
        let Some(k) = self.list.iter().position(|x| x.1.name() == name) else { return Ok(()) };
        if self.list[k].0.exists() {
            sys.trash(&self.list[k].0)?;
        }
        self.list.remove(k);
        self.rev += 1;
        Ok(())
    }
}

pub fn read<T: DeserializeOwned>(toml: &str) -> Result<T, String> {
    toml_edit::de::from_str(toml).map_err(|e| e.to_string().trim().to_string())
}
pub fn write<T: Serialize>(v: &T) -> Result<String, String> {
    toml_edit::ser::to_string_pretty(v).map_err(|e| e.to_string())
}
