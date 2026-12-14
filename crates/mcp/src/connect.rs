//! Inscription du serveur dans la configuration des agents IA installés (repris de StoryCraft).

use serde_json::{Map, Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use shelfcraft_core::{tf, tr};
use toml_edit::{DocumentMut, Item, Table, value};

const NAME: &str = "shelfcraft";

#[derive(Clone, Copy, PartialEq)]
enum Format {
    /// JSON, serveurs sous cette clé ; `true` : avec `"type": "stdio"`.
    Json(&'static str, bool),
    /// TOML de Codex.
    Toml,
}

/// Un agent IA et son fichier de configuration.
pub struct Agent {
    pub name: &'static str,
    config: PathBuf,
    /// Sa présence montre que l'agent est installé.
    marker: PathBuf,
    format: Format,
}

/// L'exécutable que les agents doivent lancer, s'il est à un endroit durable.
pub fn exe() -> Result<PathBuf, String> {
    let p = std::env::current_exe().map_err(|e| e.to_string())?;
    let s = p.to_string_lossy();
    if cfg!(target_os = "macos") && (s.contains("/AppTranslocation/") || s.starts_with("/Volumes/")) {
        return Err(tr("Déplace d'abord ShelfCraft dans le dossier Applications.").into());
    }
    Ok(p)
}

/// Configuration à coller dans un agent absent de la liste.
pub fn snippet(exe: &Path) -> String {
    let v = json!({"mcpServers": {NAME: {"command": exe, "args": ["mcp"]}}});
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

pub fn agents() -> Vec<Agent> {
    match dirs::home_dir() {
        Some(home) => agents_in(&home, &dirs::config_dir().unwrap_or_else(|| home.join(".config"))),
        None => Vec::new(),
    }
}

/// `conf` : `~/Library/Application Support`, `%APPDATA%` ou `~/.config`.
pub fn agents_in(home: &Path, conf: &Path) -> Vec<Agent> {
    let a = |name, marker: PathBuf, file: &str, format| Agent { name, config: if file.is_empty() { marker.clone() } else { marker.join(file) }, marker, format };
    vec![
        a("Claude", conf.join("Claude"), "claude_desktop_config.json", Format::Json("mcpServers", false)),
        a("Claude Code", home.join(".claude.json"), "", Format::Json("mcpServers", true)),
        a("Codex", home.join(".codex"), "config.toml", Format::Toml),
        a("Cursor", home.join(".cursor"), "mcp.json", Format::Json("mcpServers", false)),
        a("VS Code", conf.join("Code/User"), "mcp.json", Format::Json("servers", true)),
        a("Windsurf", home.join(".codeium/windsurf"), "mcp_config.json", Format::Json("mcpServers", false)),
        a("Gemini CLI", home.join(".gemini"), "settings.json", Format::Json("mcpServers", false)),
        a("LM Studio", home.join(".lmstudio"), "mcp.json", Format::Json("mcpServers", false)),
    ]
}

/// Réinscrit l'app là où elle est déjà connectée mais introuvable (elle a été déplacée).
pub fn repair() {
    let Ok(exe) = exe() else { return };
    for a in agents() {
        if a.command().is_some_and(|c| !Path::new(&c).exists()) {
            let _ = a.connect(&exe);
        }
    }
}

impl Agent {
    pub fn detected(&self) -> bool {
        self.marker.exists()
    }

    /// Commande inscrite pour ShelfCraft.
    pub fn command(&self) -> Option<String> {
        let text = std::fs::read_to_string(&self.config).ok()?;
        match self.format {
            Format::Json(key, _) => Some(serde_json::from_str::<Value>(&text).ok()?.get(key)?.get(NAME)?.get("command")?.as_str()?.into()),
            Format::Toml => Some(text.parse::<DocumentMut>().ok()?.get("mcp_servers")?.get(NAME)?.get("command")?.as_str()?.into()),
        }
    }

    pub fn connect(&self, exe: &Path) -> Result<(), String> {
        let exe = exe.to_str().ok_or(tr("chemin de l'app illisible"))?;
        self.rewrite(Some(exe))
    }

    pub fn disconnect(&self) -> Result<(), String> {
        if self.command().is_none() {
            return Ok(());
        }
        self.rewrite(None)
    }

    /// Ajoute ou retire ShelfCraft ; tout le reste du fichier est conservé.
    fn rewrite(&self, exe: Option<&str>) -> Result<(), String> {
        let fail = |e: &dyn std::fmt::Display| format!("{} : {e}", self.config.display());
        // Un fichier lié reste un lien.
        let path = self.config.canonicalize().unwrap_or_else(|_| self.config.clone());
        let old = match std::fs::read_to_string(&path) {
            Ok(t) => Some(t),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(fail(&e)),
        };
        let text = old.clone().unwrap_or_default();
        let new = match self.format {
            Format::Json(key, typed) => edit_json(&text, key, typed, exe),
            Format::Toml => edit_toml(&text, exe),
        }
        .map_err(|e| fail(&e))?;
        replace(&path, old.as_deref(), &new).map_err(|e| fail(&e))
    }
}

fn edit_json(text: &str, key: &str, typed: bool, exe: Option<&str>) -> Result<String, String> {
    let mut v: Value = if text.trim().is_empty() { json!({}) } else { serde_json::from_str(text).map_err(|e| tf!("fichier non modifié, JSON illisible ({e})", e = e))? };
    let root = v.as_object_mut().ok_or(tr("fichier non modifié, objet JSON attendu"))?;
    let servers = root.entry(key).or_insert_with(|| Value::Object(Map::new()));
    let servers = servers.as_object_mut().ok_or(tf!("fichier non modifié, « {nom} » n'est pas un objet", nom = key))?;
    match exe {
        Some(exe) => {
            let mut s = Map::new();
            if typed {
                s.insert("type".into(), "stdio".into());
            }
            s.insert("command".into(), exe.into());
            s.insert("args".into(), json!(["mcp"]));
            servers.insert(NAME.into(), Value::Object(s));
        }
        None => {
            servers.shift_remove(NAME);
        }
    }
    serde_json::to_string_pretty(&v).map(|s| s + "\n").map_err(|e| e.to_string())
}

fn edit_toml(text: &str, exe: Option<&str>) -> Result<String, String> {
    let mut d: DocumentMut = text.parse().map_err(|e| tf!("fichier non modifié, TOML illisible ({e})", e = e))?;
    let servers = d.entry("mcp_servers").or_insert_with(|| {
        let mut t = Table::new();
        t.set_implicit(true);
        Item::Table(t)
    });
    let servers = servers.as_table_like_mut().ok_or(tr("fichier non modifié, « mcp_servers » n'est pas une table"))?;
    match exe {
        Some(exe) => {
            let mut t = Table::new();
            t["command"] = value(exe);
            t["args"] = value(toml_edit::Array::from_iter(["mcp"]));
            servers.insert(NAME, Item::Table(t));
        }
        None => {
            servers.remove(NAME);
        }
    }
    Ok(d.to_string())
}

/// Écriture atomique, avec les droits d'origine (ces fichiers contiennent parfois des secrets), et
/// seulement si l'agent ne l'a pas modifié entre-temps.
fn replace(path: &Path, old: Option<&str>, new: &str) -> std::io::Result<()> {
    if old == Some(new) {
        return Ok(());
    }
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = path.with_file_name(format!(".{}.shelfcraft-{}.tmp", path.file_name().unwrap_or_default().to_string_lossy(), std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    let res = (|| {
        let mut f = o.open(&tmp)?;
        if old.is_some() {
            f.set_permissions(std::fs::metadata(path)?.permissions())?;
        }
        f.write_all(new.as_bytes())?;
        f.sync_all()?;
        if std::fs::read_to_string(path).ok().as_deref() != old {
            return Err(std::io::Error::other(tr("modifié au même moment par l'agent, réessaie")));
        }
        std::fs::rename(&tmp, path)
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_garde_le_reste() {
        let src = "{\n  \"z\": 1.5,\n  \"mcpServers\": {\"autre\": {\"command\": \"x\"}},\n  \"a\": [12345678901234]\n}";
        let on = edit_json(src, "mcpServers", true, Some("/App/Shelf Craft")).unwrap();
        assert!(on.find("\"z\"").unwrap() < on.find("\"a\"").unwrap(), "ordre conservé");
        let v: Value = serde_json::from_str(&on).unwrap();
        assert_eq!(v["mcpServers"]["shelfcraft"], json!({"type": "stdio", "command": "/App/Shelf Craft", "args": ["mcp"]}));
        assert_eq!(v["mcpServers"]["autre"]["command"], "x");
        let off = edit_json(&on, "mcpServers", true, None).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&off).unwrap(), serde_json::from_str::<Value>(src).unwrap());
        assert!(edit_json("{ // commentaire\n}", "servers", true, Some("x")).is_err());
        assert!(edit_json("{\"mcpServers\": []}", "mcpServers", true, Some("x")).is_err());
    }

    #[test]
    fn toml_garde_le_reste() {
        let src = "# note\nmodel = \"m\"\n\n[mcp_servers.autre]\ncommand = \"x\" # fin\n\n[profil]\na = 1\n";
        let on = edit_toml(src, Some("/App/Shelf Craft")).unwrap();
        for l in src.lines() {
            assert!(on.contains(l), "{l} perdu dans\n{on}");
        }
        let d: DocumentMut = on.parse().unwrap();
        assert_eq!(d["mcp_servers"]["shelfcraft"]["command"].as_str(), Some("/App/Shelf Craft"));
        assert_eq!(edit_toml(&on, None).unwrap().trim(), src.trim());
        assert_eq!(edit_toml(&on, Some("/App/Shelf Craft")).unwrap(), on);
        assert!(edit_toml("", Some("x")).unwrap().starts_with("[mcp_servers.shelfcraft]"));
        assert!(edit_toml("a = ", Some("x")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn connexion_et_retrait() {
        use std::os::unix::fs::PermissionsExt;
        let d = std::env::temp_dir().join(format!("shelfcraft-connect-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join(".codex")).unwrap();
        std::fs::write(d.join("vrai.json"), "{\"secret\": 1}").unwrap();
        std::fs::set_permissions(d.join("vrai.json"), std::fs::Permissions::from_mode(0o600)).unwrap();
        std::os::unix::fs::symlink(d.join("vrai.json"), d.join(".claude.json")).unwrap();
        let list = agents_in(&d, &d.join("conf"));
        let found: Vec<&str> = list.iter().filter(|a| a.detected()).map(|a| a.name).collect();
        assert_eq!(found, ["Claude Code", "Codex"]);
        for a in list.iter().filter(|a| a.detected()) {
            assert_eq!(a.command(), None);
            a.connect(Path::new("/x/ShelfCraft")).unwrap();
            assert_eq!(a.command().as_deref(), Some("/x/ShelfCraft"));
        }
        assert!(d.join(".claude.json").is_symlink());
        assert_eq!(std::fs::metadata(d.join("vrai.json")).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(std::fs::read_to_string(d.join("vrai.json")).unwrap().contains("secret"));
        for a in &list {
            a.disconnect().unwrap();
            assert_eq!(a.command(), None);
        }
        let left: Vec<_> = std::fs::read_dir(&d).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".tmp")).collect();
        assert!(left.is_empty());
        std::fs::remove_dir_all(&d).unwrap();
    }
}
