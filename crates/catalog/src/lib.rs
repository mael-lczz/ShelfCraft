//! Catalogue SQLite : ce que ShelfCraft sait des photos. Les photos elles-mêmes n'y sont pas.
#![forbid(unsafe_code)]

use rusqlite::{Connection, OpenFlags, Transaction, params};
use shelfcraft_core::*;
use std::path::{Path, PathBuf};

/// Version du format. Chaque ajout : une étape dans `MIGRATIONS`.
pub const VERSION: i64 = MIGRATIONS.len() as i64;

const MIGRATIONS: [&str; 1] = ["
CREATE TABLE volumes(uuid TEXT PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE sources(id INTEGER PRIMARY KEY, volume TEXT NOT NULL, path TEXT NOT NULL, active INTEGER NOT NULL);
CREATE TABLE folders(id INTEGER PRIMARY KEY, volume TEXT NOT NULL, path TEXT NOT NULL, UNIQUE(volume, path));
CREATE TABLE photos(
  id INTEGER PRIMARY KEY, folder INTEGER NOT NULL, name TEXT NOT NULL, kind TEXT NOT NULL,
  size INTEGER NOT NULL, mtime INTEGER NOT NULL, added INTEGER NOT NULL, print INTEGER NOT NULL,
  ready INTEGER NOT NULL, missing INTEGER NOT NULL, error TEXT,
  taken INTEGER, camera TEXT, lens TEXT, focal REAL, aperture REAL, shutter REAL, iso INTEGER, ev REAL, lat REAL, lon REAL,
  width INTEGER NOT NULL, height INTEGER NOT NULL, orientation INTEGER NOT NULL, pw INTEGER NOT NULL, ph INTEGER NOT NULL,
  marks TEXT NOT NULL, unsaved INTEGER NOT NULL, xmp_error TEXT,
  xmp_print INTEGER NOT NULL, xmp_mtime INTEGER NOT NULL, xmp_marks TEXT NOT NULL
);
CREATE INDEX photos_folder ON photos(folder);
"];

#[derive(Debug)]
pub enum OpenError {
    /// Catalogue d'une version plus récente de l'app : il n'est pas touché.
    Newer(i64),
    /// Une autre fenêtre de ShelfCraft l'utilise déjà.
    Busy,
    Other(String),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OpenError::Newer(_) => f.write_str(tr("Ce catalogue vient d'une version plus récente de ShelfCraft. Il n'a pas été modifié : mets l'app à jour pour l'ouvrir.")),
            OpenError::Busy => f.write_str(tr("ShelfCraft est déjà ouvert, et un seul programme à la fois peut utiliser le catalogue.")),
            OpenError::Other(e) => f.write_str(&shelfcraft_core::tf!("Le catalogue n'a pas pu s'ouvrir : {e}", e = e)),
        }
    }
}

impl From<rusqlite::Error> for OpenError {
    fn from(e: rusqlite::Error) -> Self {
        OpenError::Other(e.to_string())
    }
}

#[derive(Default, Debug)]
pub struct Loaded {
    /// UUID et nom.
    pub volumes: Vec<(String, String)>,
    pub sources: Vec<Source>,
    pub folders: Vec<Folder>,
    pub photos: Vec<(Photo, Synced)>,
}

#[derive(Debug, Clone)]
pub enum Write {
    Volume(String, String),
    Source(Source),
    Folder(Folder),
    Photo(Box<(Photo, Synced)>),
    Forget(Vec<PhotoId>),
}

pub struct Db {
    c: Connection,
}

pub fn path() -> PathBuf {
    settings::data_dir().join("catalogue.sqlite")
}

impl Db {
    pub fn open(path: &Path) -> Result<Db, OpenError> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).map_err(|e| OpenError::Other(e.to_string()))?;
        }
        if path.exists() {
            // En lecture seule d'abord : un format inconnu ne doit pas changer d'un octet.
            let c = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            let v: i64 = c.pragma_query_value(None, "user_version", |r| r.get(0))?;
            if v > VERSION {
                return Err(OpenError::Newer(v));
            }
            drop(c);
            if v > 0 && v < VERSION {
                let save = path.with_extension(format!("v{v}.sqlite"));
                let c = Connection::open(path)?;
                c.execute("VACUUM INTO ?1", [save.to_string_lossy()])?;
            }
        }
        let mut c = Connection::open(path)?;
        c.pragma_update(None, "journal_mode", "WAL")?;
        c.pragma_update(None, "synchronous", "NORMAL")?;
        c.busy_timeout(std::time::Duration::from_secs(5))?;
        let v: i64 = c.pragma_query_value(None, "user_version", |r| r.get(0))?;
        for (k, sql) in MIGRATIONS.iter().enumerate().skip(v.max(0) as usize) {
            let t = c.transaction()?;
            t.execute_batch(sql)?;
            t.pragma_update(None, "user_version", k as i64 + 1)?;
            t.commit()?;
        }
        Ok(Db { c })
    }

    pub fn load(&self) -> rusqlite::Result<Loaded> {
        let mut out = Loaded::default();
        let mut q = self.c.prepare("SELECT uuid, name FROM volumes")?;
        for r in q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))? {
            out.volumes.push(r?);
        }
        let mut q = self.c.prepare("SELECT id, volume, path, active FROM sources ORDER BY id")?;
        for r in q.query_map([], |r| Ok(Source { id: r.get(0)?, volume: r.get(1)?, path: r.get(2)?, active: r.get(3)? }))? {
            out.sources.push(r?);
        }
        let mut q = self.c.prepare("SELECT id, volume, path FROM folders")?;
        for r in q.query_map([], |r| Ok(Folder { id: r.get(0)?, volume: r.get(1)?, path: r.get(2)? }))? {
            out.folders.push(r?);
        }
        // Appareils et objectifs : le même texte partagé par toutes les photos.
        let mut names: std::collections::HashSet<std::sync::Arc<str>> = Default::default();
        let mut shared = move |s: Option<String>| {
            s.map(|s| match names.get(s.as_str()) {
                Some(a) => a.clone(),
                None => {
                    let a: std::sync::Arc<str> = s.into();
                    names.insert(a.clone());
                    a
                }
            })
        };
        let marks = |s: String| serde_json::from_str::<Marks>(&s).unwrap_or_default();
        let mut q = self.c.prepare(
            "SELECT id, folder, name, kind, size, mtime, added, print, ready, missing, error, taken, camera, lens, focal, aperture, shutter, iso, ev, lat, lon,
             width, height, orientation, pw, ph, marks, unsaved, xmp_error, xmp_print, xmp_mtime, xmp_marks FROM photos ORDER BY id",
        )?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            let name: String = r.get(2)?;
            let Some(kind) = Kind::from_code(&r.get::<_, String>(3)?).or_else(|| Kind::from_name(&name)) else { continue };
            let gps: (Option<f64>, Option<f64>) = (r.get(19)?, r.get(20)?);
            let p = Photo {
                id: r.get(0)?,
                folder: r.get(1)?,
                name,
                kind,
                size: r.get::<_, i64>(4)? as u64,
                mtime: r.get(5)?,
                added: r.get(6)?,
                print: r.get::<_, i64>(7)? as u64,
                ready: r.get(8)?,
                missing: r.get(9)?,
                error: r.get(10)?,
                shot: Shot {
                    taken: r.get(11)?,
                    camera: shared(r.get(12)?),
                    lens: shared(r.get(13)?),
                    focal: r.get(14)?,
                    aperture: r.get(15)?,
                    shutter: r.get(16)?,
                    iso: r.get(17)?,
                    ev: r.get(18)?,
                    gps: gps.0.zip(gps.1),
                    width: r.get(21)?,
                    height: r.get(22)?,
                    orientation: r.get::<_, u8>(23)?.into(),
                    preview: (r.get(24)?, r.get(25)?),
                },
                marks: marks(r.get(26)?),
                unsaved: r.get(27)?,
                xmp_error: r.get(28)?,
            };
            let s = Synced { print: r.get::<_, i64>(29)? as u64, mtime: r.get(30)?, marks: marks(r.get(31)?) };
            out.photos.push((p, s));
        }
        Ok(out)
    }

    /// Écrit tout ou rien.
    pub fn write(&mut self, list: &[Write]) -> rusqlite::Result<()> {
        let t = self.c.transaction()?;
        for w in list {
            one(&t, w)?;
        }
        t.commit()
    }
}

fn one(t: &Transaction, w: &Write) -> rusqlite::Result<()> {
    let json = |m: &Marks| serde_json::to_string(m).unwrap_or_default();
    match w {
        Write::Volume(u, n) => {
            t.prepare_cached("INSERT INTO volumes VALUES(?1, ?2) ON CONFLICT(uuid) DO UPDATE SET name = ?2")?.execute(params![u, n])?;
        }
        Write::Source(s) => {
            t.prepare_cached("INSERT OR REPLACE INTO sources VALUES(?1, ?2, ?3, ?4)")?.execute(params![s.id, s.volume, s.path, s.active])?;
        }
        Write::Folder(f) => {
            t.prepare_cached("INSERT OR REPLACE INTO folders VALUES(?1, ?2, ?3)")?.execute(params![f.id, f.volume, f.path])?;
        }
        Write::Photo(b) => {
            let (p, x) = &**b;
            let s = &p.shot;
            t.prepare_cached(
                "INSERT OR REPLACE INTO photos VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24,?25,?26,?27,?28,?29,?30,?31,?32)",
            )?
            .execute(params![
                p.id,
                p.folder,
                p.name,
                p.kind.code(),
                p.size as i64,
                p.mtime,
                p.added,
                p.print as i64,
                p.ready,
                p.missing,
                p.error,
                s.taken,
                s.camera.as_deref(),
                s.lens.as_deref(),
                s.focal,
                s.aperture,
                s.shutter,
                s.iso,
                s.ev,
                s.gps.map(|g| g.0),
                s.gps.map(|g| g.1),
                s.width,
                s.height,
                s.orientation.get(),
                s.preview.0,
                s.preview.1,
                json(&p.marks),
                p.unsaved,
                p.xmp_error,
                x.print as i64,
                x.mtime,
                json(&x.marks)
            ])?;
        }
        Write::Forget(ids) => {
            let mut q = t.prepare_cached("DELETE FROM photos WHERE id = ?1")?;
            for id in ids {
                q.execute([id])?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("shelfcraft-db-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d.join("c.sqlite")
    }

    #[test]
    fn aller_retour() {
        let path = temp("aller");
        let mut db = Db::open(&path).unwrap();
        let shot = Shot { taken: Some(5), camera: Some("X".into()), lens: None, focal: Some(35.0), shutter: Some(0.004), iso: Some(400), gps: Some((47.2, -6.0)), width: 6000, height: 4000, orientation: 8.into(), preview: (1920, 1280), ..Default::default() };
        let marks = Marks { rating: 4, flag: Flag::Pick, label: Some(Label::Blue), orientation: Some(3.into()), keywords: vec!["Lieu|Besançon".into()] };
        let p = Photo { id: 7, folder: 2, name: "é 🦔.RW2".into(), kind: Kind::Rw2, size: 9, mtime: -3, added: 1, print: u64::MAX - 1, ready: true, missing: false, error: Some("x".into()), shot, marks: marks.clone(), unsaved: true, xmp_error: None };
        let x = Synced { print: u64::MAX, mtime: 12, marks };
        let f = Folder { id: 2, volume: "V".into(), path: "a/b".into() };
        let s = Source { id: 1, volume: "V".into(), path: "a".into(), active: true };
        db.write(&[Write::Volume("V".into(), "Disque".into()), Write::Source(s.clone()), Write::Folder(f.clone()), Write::Photo(Box::new((p.clone(), x.clone())))]).unwrap();
        drop(db);
        let mut db = Db::open(&path).unwrap();
        let l = db.load().unwrap();
        assert_eq!((l.sources, l.folders, l.photos), (vec![s], vec![f], vec![(p, x)]));
        db.write(&[Write::Forget(vec![7])]).unwrap();
        assert!(db.load().unwrap().photos.is_empty());
    }

    #[test]
    fn version_plus_recente_intacte() {
        let path = temp("recente");
        let c = Connection::open(&path).unwrap();
        c.execute_batch("CREATE TABLE futur(x); PRAGMA user_version = 99;").unwrap();
        drop(c);
        let before = std::fs::read(&path).unwrap();
        assert!(matches!(Db::open(&path), Err(OpenError::Newer(99))));
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}
