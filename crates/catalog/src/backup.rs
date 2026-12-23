//! Sauvegardes du catalogue : copies datées, vérifiées, dont on garde les dernières ; et retour à
//! l'une d'elles. Le catalogue remplacé n'est jamais effacé : il devient une sauvegarde de plus.

use crate::{OpenError, VERSION, path};
use rusqlite::{Connection, OpenFlags};
use shelfcraft_core::{date, io_text, settings, tf, tr};
use std::path::{Path, PathBuf};

/// Copies automatiques et à la demande.
const AUTO: &str = "catalogue-";
/// Catalogues mis de côté par une restauration.
const ASIDE: &str = "remplace-";
/// Catalogues mis de côté que l'on garde.
const KEEP_ASIDE: usize = 3;

#[derive(Clone, Debug, PartialEq)]
pub struct Backup {
    pub path: PathBuf,
    /// Secondes depuis 1970, heure universelle.
    pub at: i64,
    pub bytes: u64,
    /// Photos qu'elle contient ; `None` : illisible, ou d'une version plus récente.
    pub photos: Option<usize>,
    /// Catalogue remplacé par une restauration.
    pub aside: bool,
}

pub fn dir() -> PathBuf {
    settings::data_dir().join("sauvegardes")
}

/// Une restauration demandée se fait au lancement suivant, avant d'ouvrir le catalogue.
fn order() -> PathBuf {
    settings::data_dir().join("a-restaurer")
}

fn stamp(at: i64) -> String {
    date::iso(at).chars().filter(char::is_ascii_digit).collect()
}
fn unstamp(name: &str) -> Option<i64> {
    let d: String = name.chars().filter(char::is_ascii_digit).take(14).collect();
    if d.len() < 14 {
        return None;
    }
    date::parse(&format!("{}-{}-{} {}:{}:{}", &d[..4], &d[4..6], &d[6..8], &d[8..10], &d[10..12], &d[12..14]))
}

/// Un nom daté encore libre.
fn fresh(prefix: &str) -> PathBuf {
    let base = format!("{prefix}{}", stamp(date::now()));
    let name = |k: usize| dir().join(if k == 0 { format!("{base}.sqlite") } else { format!("{base}_{k}.sqlite") });
    (0..1000).map(name).find(|p| !p.exists()).unwrap_or_else(|| name(1000))
}

fn read_only(p: &Path) -> rusqlite::Result<Connection> {
    let c = Connection::open_with_flags(p, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    c.busy_timeout(std::time::Duration::from_secs(5))?;
    Ok(c)
}

/// Le fichier est entier : structure, index et tables attendues. Renvoie le nombre de photos.
pub fn verify(p: &Path) -> Result<usize, String> {
    let look = || -> rusqlite::Result<(String, i64, i64)> {
        let c = read_only(p)?;
        let v: i64 = c.pragma_query_value(None, "user_version", |r| r.get(0))?;
        let said: String = c.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
        Ok((said, v, c.query_row("SELECT count(*) FROM photos", [], |r| r.get(0))?))
    };
    match look() {
        Ok((_, v, _)) if v > VERSION => Err(OpenError::Newer(v).to_string()),
        Ok((said, _, n)) if said == "ok" => Ok(n as usize),
        Ok((said, ..)) => Err(said),
        Err(e) => Err(e.to_string()),
    }
}

/// Le catalogue en service.
pub fn verify_current() -> Result<usize, String> {
    verify(&path())
}

/// Les sauvegardes, de la plus récente à la plus ancienne.
pub fn list() -> Vec<Backup> {
    let mut v: Vec<Backup> = files()
        .into_iter()
        .map(|(path, at, aside)| {
            let photos = read_only(&path).and_then(|c| {
                let v: i64 = c.pragma_query_value(None, "user_version", |r| r.get(0))?;
                if v > VERSION { Ok(None) } else { c.query_row("SELECT count(*) FROM photos", [], |r| r.get::<_, i64>(0)).map(|n| Some(n as usize)) }
            });
            Backup { at, bytes: std::fs::metadata(&path).map_or(0, |m| m.len()), photos: photos.ok().flatten(), aside, path }
        })
        .collect();
    v.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| b.path.cmp(&a.path)));
    v
}

fn files() -> Vec<(PathBuf, i64, bool)> {
    std::fs::read_dir(dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let aside = name.starts_with(ASIDE);
            (name.ends_with(".sqlite") && (aside || name.starts_with(AUTO))).then_some(())?;
            Some((e.path(), unstamp(&name)?, aside))
        })
        .collect()
}

/// Date de la dernière copie.
pub fn last() -> Option<i64> {
    files().into_iter().filter(|f| !f.2).map(|f| f.1).max()
}

/// Copie le catalogue, vérifie la copie, puis ne garde que les `keep` dernières. Se fait à côté de
/// l'app qui tourne.
pub fn make(keep: usize) -> Result<Backup, String> {
    std::fs::create_dir_all(dir()).map_err(|e| io_text(&e))?;
    let to = fresh(AUTO);
    let tmp = to.with_extension("tmp");
    let _ = std::fs::remove_file(&tmp);
    let copied = read_only(&path()).and_then(|c| c.execute("VACUUM INTO ?1", [tmp.to_string_lossy()])).map_err(|e| e.to_string()).and_then(|_| verify(&tmp));
    let photos = copied.inspect_err(|_| drop(std::fs::remove_file(&tmp)))?;
    std::fs::rename(&tmp, &to).map_err(|e| io_text(&e))?;
    prune(AUTO, keep.max(1));
    Ok(Backup { at: date::now(), bytes: std::fs::metadata(&to).map_or(0, |m| m.len()), photos: Some(photos), aside: false, path: to })
}

fn prune(prefix: &str, keep: usize) {
    let mut v: Vec<(i64, PathBuf)> = files().into_iter().filter(|f| f.2 == (prefix == ASIDE)).map(|f| (f.1, f.0)).collect();
    v.sort_by(|a, b| b.cmp(a));
    for (_, p) in v.into_iter().skip(keep) {
        for f in with_logs(&p) {
            let _ = std::fs::remove_file(f);
        }
    }
}

/// Le fichier et ses deux compagnons, que SQLite nomme d'après lui.
fn with_logs(p: &Path) -> [PathBuf; 3] {
    ["", "-wal", "-shm"].map(|x| {
        let mut s = p.as_os_str().to_owned();
        s.push(x);
        s.into()
    })
}

/// Demande de revenir à cette sauvegarde au prochain lancement. Elle est vérifiée d'abord.
pub fn ask_restore(b: &Path) -> Result<(), String> {
    verify(b).map_err(|e| tf!("Cette sauvegarde est illisible : {e}", e = e))?;
    let name = b.file_name().and_then(|n| n.to_str()).filter(|_| b.parent() == Some(&dir())).ok_or(tr("Sauvegarde inconnue."))?;
    settings::write_atomic(&order(), name.as_bytes()).map_err(|e| io_text(&e))
}

/// Au lancement, avant d'ouvrir : fait la restauration demandée. `None` : rien n'était demandé.
pub fn restore_if_asked() -> Option<Result<(), String>> {
    let name = std::fs::read_to_string(order()).ok()?;
    let from = dir().join(name.trim());
    let go = || -> Result<(), String> {
        let io = |e: std::io::Error| io_text(&e);
        // Un nom seul, dans notre dossier : jamais un chemin venu d'ailleurs.
        if Path::new(name.trim()).components().count() != 1 {
            return Err(tr("Sauvegarde inconnue.").into());
        }
        verify(&from)?;
        let now = path();
        let tmp = now.with_extension("retour");
        std::fs::copy(&from, &tmp).map_err(io)?;
        std::fs::File::options().write(true).open(&tmp).and_then(|f| f.sync_all()).map_err(io)?;
        // L'ancien catalogue part avec son journal : il reste restaurable.
        let aside = with_logs(&fresh(ASIDE));
        for (a, b) in with_logs(&now).iter().zip(&aside).rev() {
            if a.exists() {
                std::fs::rename(a, b).map_err(io)?;
            }
        }
        std::fs::rename(&tmp, &now).map_err(io)?;
        prune(ASIDE, KEEP_ASIDE);
        Ok(())
    };
    let r = go();
    // Une coupure avant cette ligne refait simplement la restauration.
    let _ = std::fs::remove_file(order());
    Some(r)
}
