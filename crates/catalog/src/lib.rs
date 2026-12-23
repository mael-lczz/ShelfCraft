//! Catalogue SQLite : ce que ShelfCraft sait des photos. Les photos elles-mêmes n'y sont pas.
#![forbid(unsafe_code)]

pub mod backup;

use rusqlite::{Connection, ErrorCode, OpenFlags, Transaction, params};
use shelfcraft_core::*;
use std::path::{Path, PathBuf};

/// Version du format. Chaque ajout : une étape dans `MIGRATIONS`.
pub const VERSION: i64 = MIGRATIONS.len() as i64;

const MIGRATIONS: [&str; 6] = ["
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
", "
CREATE TABLE imports(id INTEGER PRIMARY KEY, at INTEGER NOT NULL, volume TEXT NOT NULL, dest TEXT NOT NULL, mode TEXT NOT NULL,
  photos INTEGER NOT NULL, errors INTEGER NOT NULL, agent INTEGER NOT NULL);
CREATE TABLE import_files(import INTEGER NOT NULL, photo INTEGER, print INTEGER NOT NULL);
CREATE INDEX import_files_photo ON import_files(photo);
", "
CREATE TABLE collections(id INTEGER PRIMARY KEY, parent INTEGER, name TEXT NOT NULL, content TEXT NOT NULL);
CREATE TABLE collection_photos(collection INTEGER NOT NULL, photo INTEGER NOT NULL, PRIMARY KEY(collection, photo)) WITHOUT ROWID;
CREATE INDEX collection_photos_photo ON collection_photos(photo);
CREATE TABLE stacks(id INTEGER PRIMARY KEY, open INTEGER NOT NULL);
CREATE TABLE stack_photos(photo INTEGER PRIMARY KEY, stack INTEGER NOT NULL, place INTEGER NOT NULL);
", "
CREATE TABLE operations(id INTEGER PRIMARY KEY, at INTEGER NOT NULL, name TEXT NOT NULL, agent INTEGER NOT NULL, state INTEGER NOT NULL,
  undoes INTEGER, photos INTEGER NOT NULL, done INTEGER NOT NULL, extra TEXT NOT NULL);
CREATE TABLE operation_files(op INTEGER NOT NULL, n INTEGER NOT NULL, grp INTEGER NOT NULL, photo INTEGER, copy INTEGER NOT NULL,
  from_volume TEXT NOT NULL, from_path TEXT NOT NULL, to_volume TEXT NOT NULL, to_path TEXT NOT NULL,
  size INTEGER NOT NULL, done INTEGER NOT NULL, PRIMARY KEY(op, n)) WITHOUT ROWID;
", "
CREATE TABLE rewrites(op INTEGER NOT NULL, n INTEGER NOT NULL, photo INTEGER NOT NULL, volume TEXT NOT NULL, path TEXT NOT NULL,
  before TEXT NOT NULL, after TEXT NOT NULL, mtime INTEGER NOT NULL, back BLOB NOT NULL, turn_from INTEGER, turn_to INTEGER,
  done INTEGER NOT NULL, PRIMARY KEY(op, n)) WITHOUT ROWID;
CREATE TABLE looks(photo INTEGER PRIMARY KEY, print INTEGER NOT NULL, turn INTEGER NOT NULL, full BLOB, look BLOB);
", "
CREATE TABLE agent_acts(id INTEGER PRIMARY KEY, at INTEGER NOT NULL, agent TEXT NOT NULL, session TEXT NOT NULL, tool TEXT NOT NULL,
  label TEXT NOT NULL, photos TEXT NOT NULL, count INTEGER NOT NULL, state TEXT NOT NULL, error TEXT, op INTEGER);
"];

/// Actions d'agents gardées ; les plus anciennes sont oubliées.
pub const ACTS: usize = 2000;

/// Ce que l'analyse des doublons sait d'une photo.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    pub photo: PhotoId,
    /// Contenu et orientation analysés : s'ils changent, tout est à refaire.
    pub print: u64,
    pub turn: u8,
    /// Empreinte BLAKE3 du fichier entier.
    pub full: Option<[u8; 32]>,
    /// Empreinte visuelle ; vide : image illisible.
    pub look: Option<Vec<u8>>,
}

fn pack(back: &[(u64, u64, Vec<u8>)]) -> Vec<u8> {
    let mut v = Vec::new();
    for (at, cut, put) in back {
        v.extend(at.to_le_bytes());
        v.extend(cut.to_le_bytes());
        v.extend((put.len() as u64).to_le_bytes());
        v.extend(put);
    }
    v
}
fn unpack(mut b: &[u8]) -> Vec<(u64, u64, Vec<u8>)> {
    let mut out = Vec::new();
    while let Some((h, rest)) = b.split_at_checked(24) {
        let n = |k: usize| h[k..k + 8].iter().rev().fold(0u64, |v, c| v << 8 | *c as u64);
        let Some((put, next)) = rest.split_at_checked(n(16) as usize) else { break };
        out.push((n(0), n(8), put.to_vec()));
        b = next;
    }
    out
}

#[derive(Debug)]
pub enum OpenError {
    /// Catalogue d'une version plus récente de l'app : il n'est pas touché.
    Newer(i64),
    /// Une autre fenêtre de ShelfCraft l'utilise déjà.
    Busy,
    /// Fichier abîmé : une sauvegarde peut le remplacer.
    Broken(String),
    Other(String),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OpenError::Newer(_) => f.write_str(tr("Ce catalogue vient d'une version plus récente de ShelfCraft. Il n'a pas été modifié : mets l'app à jour pour l'ouvrir.")),
            OpenError::Busy => f.write_str(tr("ShelfCraft est déjà ouvert, et un seul programme à la fois peut utiliser le catalogue.")),
            OpenError::Broken(e) => f.write_str(&shelfcraft_core::tf!("Le catalogue est abîmé ({e}). Tes photos et leurs fichiers .xmp ne sont pas touchés. Une sauvegarde peut le remplacer.", e = e)),
            OpenError::Other(e) => f.write_str(&shelfcraft_core::tf!("Le catalogue n'a pas pu s'ouvrir : {e}", e = e)),
        }
    }
}

impl From<rusqlite::Error> for OpenError {
    fn from(e: rusqlite::Error) -> Self {
        match e.sqlite_error_code() {
            Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase) => OpenError::Broken(e.to_string()),
            _ => OpenError::Other(e.to_string()),
        }
    }
}

#[derive(Default, Debug)]
pub struct Loaded {
    /// UUID et nom.
    pub volumes: Vec<(String, String)>,
    pub sources: Vec<Source>,
    pub folders: Vec<Folder>,
    pub photos: Vec<(Photo, Synced)>,
    pub imports: Vec<Import>,
    /// Import, photo (`None` : oubliée depuis) et empreinte.
    pub imported: Vec<Imported>,
    pub collections: Vec<Collection>,
    pub members: Vec<(CollectionId, PhotoId)>,
    pub stacks: Vec<Stack>,
    pub operations: Vec<Operation>,
    pub acts: Vec<AgentAct>,
}

pub type Imported = (i64, Option<PhotoId>, u64);

#[derive(Debug, Clone)]
#[allow(clippy::large_enum_variant)] // peu nombreux, et de courte vie
pub enum Write {
    Volume(String, String),
    Source(Source),
    Folder(Folder),
    Photo(Box<(Photo, Synced)>),
    Forget(Vec<PhotoId>),
    Import(Import),
    Imported(Vec<Imported>),
    Collection(Collection),
    DropCollection(CollectionId),
    /// Photos ajoutées, puis retirées.
    Members(CollectionId, Vec<PhotoId>, Vec<PhotoId>),
    /// Remplace la pile ; sans photo, elle disparaît.
    Stack(Stack),
    Operation(Box<Operation>),
    OpFiles(Vec<OpFile>),
    Rewrites(Vec<Rewrite>),
    Looks(Vec<Look>),
    Act(Box<AgentAct>),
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
        let mut q = self.c.prepare("SELECT id, at, volume, dest, mode, photos, errors, agent FROM imports ORDER BY id")?;
        let mode = |s: String| if s == "index" { ImportMode::Index } else { ImportMode::Copy };
        for r in q.query_map([], |r| Ok(Import { id: r.get(0)?, at: r.get(1)?, volume: r.get(2)?, dest: r.get(3)?, mode: mode(r.get(4)?), photos: r.get::<_, i64>(5)? as usize, errors: r.get::<_, i64>(6)? as usize, agent: r.get(7)? }))? {
            out.imports.push(r?);
        }
        let mut q = self.c.prepare("SELECT import, photo, print FROM import_files")?;
        for r in q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? as u64)))? {
            out.imported.push(r?);
        }
        let mut q = self.c.prepare("SELECT id, parent, name, content FROM collections ORDER BY id")?;
        for r in q.query_map([], |r| Ok(Collection { id: r.get(0)?, parent: r.get(1)?, name: r.get(2)?, content: serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or_default() }))? {
            out.collections.push(r?);
        }
        let mut q = self.c.prepare("SELECT collection, photo FROM collection_photos")?;
        for r in q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))? {
            out.members.push(r?);
        }
        let mut q = self.c.prepare("SELECT s.id, s.open, p.photo FROM stacks s JOIN stack_photos p ON p.stack = s.id ORDER BY s.id, p.place")?;
        let mut list: Vec<(StackId, bool, Vec<PhotoId>)> = Vec::new();
        for r in q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))? {
            let (id, open, photo) = r?;
            match list.last_mut().filter(|s| s.0 == id) {
                Some(s) => s.2.push(photo),
                None => list.push((id, open, vec![photo])),
            }
        }
        out.stacks = list.into_iter().map(|(id, open, photos)| Stack { id, open, photos: photos.into() }).collect();
        let mut q = self.c.prepare("SELECT id, at, name, agent, state, undoes, photos, done, extra FROM operations ORDER BY id")?;
        for r in q.query_map([], |r| {
            Ok(Operation {
                id: r.get(0)?,
                at: r.get(1)?,
                name: r.get(2)?,
                agent: r.get(3)?,
                state: OpState::from_code(r.get(4)?),
                undoes: r.get(5)?,
                photos: r.get::<_, i64>(6)? as usize,
                done: r.get::<_, i64>(7)? as usize,
                extra: serde_json::from_str(&r.get::<_, String>(8)?).unwrap_or_default(),
            })
        })? {
            out.operations.push(r?);
        }
        let mut q = self.c.prepare("SELECT id, at, agent, session, tool, label, photos, count, state, error, op FROM agent_acts ORDER BY id")?;
        for r in q.query_map([], |r| {
            Ok(AgentAct {
                id: r.get(0)?,
                at: r.get(1)?,
                agent: r.get(2)?,
                session: r.get(3)?,
                tool: r.get(4)?,
                label: r.get(5)?,
                photos: serde_json::from_str(&r.get::<_, String>(6)?).unwrap_or_default(),
                count: r.get::<_, i64>(7)? as usize,
                state: ActState::from_code(&r.get::<_, String>(8)?),
                error: r.get(9)?,
                op: r.get(10)?,
            })
        })? {
            out.acts.push(r?);
        }
        Ok(out)
    }

    /// Fichiers d'une opération, dans l'ordre.
    pub fn op_files(&self, op: i64) -> rusqlite::Result<Vec<OpFile>> {
        let mut q = self.c.prepare("SELECT n, grp, photo, copy, from_volume, from_path, to_volume, to_path, size, done FROM operation_files WHERE op = ?1 ORDER BY n")?;
        q.query_map([op], |r| {
            Ok(OpFile { op, n: r.get(0)?, group: r.get(1)?, photo: r.get(2)?, copy: r.get(3)?, from: (r.get(4)?, r.get(5)?), to: (r.get(6)?, r.get(7)?), size: r.get::<_, i64>(8)? as u64, done: r.get(9)? })
        })?
        .collect()
    }

    /// Photos réécrites par une opération, dans l'ordre.
    pub fn rewrites(&self, op: i64) -> rusqlite::Result<Vec<Rewrite>> {
        let mut q = self.c.prepare("SELECT n, photo, volume, path, before, after, mtime, back, turn_from, turn_to, done FROM rewrites WHERE op = ?1 ORDER BY n")?;
        q.query_map([op], |r| {
            let turn: (Option<u8>, Option<u8>) = (r.get(8)?, r.get(9)?);
            Ok(Rewrite { op, n: r.get(0)?, photo: r.get(1)?, at: (r.get(2)?, r.get(3)?), before: r.get(4)?, after: r.get(5)?, mtime: r.get(6)?, back: unpack(&r.get::<_, Vec<u8>>(7)?), turn: turn.0.zip(turn.1), done: r.get(10)? })
        })?
        .collect()
    }
    fn looks(&self) -> rusqlite::Result<Vec<Look>> {
        let mut q = self.c.prepare("SELECT photo, print, turn, full, look FROM looks")?;
        q.query_map([], |r| Ok(Look { photo: r.get(0)?, print: r.get::<_, i64>(1)? as u64, turn: r.get(2)?, full: r.get::<_, Option<Vec<u8>>>(3)?.and_then(|v| v.try_into().ok()), look: r.get(4)? }))?.collect()
    }

    /// Écrit tout ou rien. Le journal des rangements est sur le disque avant de rendre la main,
    /// même en cas de coupure de courant.
    pub fn write(&mut self, list: &[Write]) -> rusqlite::Result<()> {
        let sure = list.iter().any(|w| matches!(w, Write::Operation(_) | Write::OpFiles(_) | Write::Rewrites(_)));
        if sure {
            self.c.pragma_update(None, "synchronous", "FULL")?;
        }
        let r = (|| {
            let t = self.c.transaction()?;
            for w in list {
                one(&t, w)?;
            }
            t.commit()
        })();
        if sure {
            self.c.pragma_update(None, "synchronous", "NORMAL")?;
        }
        r
    }
}

/// Relit les fichiers d'une opération pendant que l'app tourne.
pub fn op_files(op: i64) -> Result<Vec<OpFile>, String> {
    beside(|db| db.op_files(op))
}
pub fn rewrites(op: i64) -> Result<Vec<Rewrite>, String> {
    beside(|db| db.rewrites(op))
}
/// Analyses déjà faites.
pub fn looks() -> Result<Vec<Look>, String> {
    beside(|db| db.looks())
}

/// Une lecture à côté du fil qui écrit.
fn beside<T>(f: impl FnOnce(&Db) -> rusqlite::Result<T>) -> Result<T, String> {
    let read = || {
        let c = Connection::open_with_flags(path(), OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        c.busy_timeout(std::time::Duration::from_secs(5))?;
        f(&Db { c })
    };
    read().map_err(|e: rusqlite::Error| e.to_string())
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
            for sql in ["DELETE FROM photos WHERE id = ?1", "DELETE FROM collection_photos WHERE photo = ?1", "DELETE FROM stack_photos WHERE photo = ?1", "DELETE FROM looks WHERE photo = ?1"] {
                let mut q = t.prepare_cached(sql)?;
                for id in ids {
                    q.execute([id])?;
                }
            }
            // L'empreinte reste : la photo garde sa mention « déjà importée ».
            let mut q = t.prepare_cached("UPDATE import_files SET photo = NULL WHERE photo = ?1")?;
            for id in ids {
                q.execute([id])?;
            }
        }
        Write::Import(i) => {
            let mode = if i.mode == ImportMode::Index { "index" } else { "copy" };
            t.prepare_cached("INSERT OR REPLACE INTO imports VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)")?.execute(params![i.id, i.at, i.volume, i.dest, mode, i.photos as i64, i.errors as i64, i.agent])?;
        }
        Write::Imported(list) => {
            let mut q = t.prepare_cached("INSERT INTO import_files VALUES(?1, ?2, ?3)")?;
            for (import, photo, print) in list {
                q.execute(params![import, photo, *print as i64])?;
            }
        }
        Write::Collection(c) => {
            let content = serde_json::to_string(&c.content).unwrap_or_default();
            t.prepare_cached("INSERT OR REPLACE INTO collections VALUES(?1, ?2, ?3, ?4)")?.execute(params![c.id, c.parent, c.name, content])?;
        }
        Write::DropCollection(id) => {
            t.execute("DELETE FROM collections WHERE id = ?1", [id])?;
            t.execute("DELETE FROM collection_photos WHERE collection = ?1", [id])?;
        }
        Write::Members(id, add, remove) => {
            let mut q = t.prepare_cached("INSERT OR IGNORE INTO collection_photos VALUES(?1, ?2)")?;
            for p in add {
                q.execute([id, p])?;
            }
            let mut q = t.prepare_cached("DELETE FROM collection_photos WHERE collection = ?1 AND photo = ?2")?;
            for p in remove {
                q.execute([id, p])?;
            }
        }
        Write::Stack(s) => {
            t.prepare_cached("DELETE FROM stack_photos WHERE stack = ?1")?.execute([s.id])?;
            if s.photos.is_empty() {
                t.prepare_cached("DELETE FROM stacks WHERE id = ?1")?.execute([s.id])?;
            } else {
                t.prepare_cached("INSERT OR REPLACE INTO stacks VALUES(?1, ?2)")?.execute(params![s.id, s.open])?;
                let mut q = t.prepare_cached("INSERT OR REPLACE INTO stack_photos VALUES(?1, ?2, ?3)")?;
                for (k, p) in s.photos.iter().enumerate() {
                    q.execute(params![p, s.id, k as i64])?;
                }
            }
        }
        Write::Operation(o) => {
            let extra = serde_json::to_string(&o.extra).unwrap_or_default();
            t.prepare_cached("INSERT OR REPLACE INTO operations VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)")?.execute(params![o.id, o.at, o.name, o.agent, o.state.code(), o.undoes, o.photos as i64, o.done as i64, extra])?;
        }
        Write::OpFiles(list) => {
            let mut q = t.prepare_cached("INSERT OR REPLACE INTO operation_files VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)")?;
            for f in list {
                q.execute(params![f.op, f.n, f.group, f.photo, f.copy, f.from.0, f.from.1, f.to.0, f.to.1, f.size as i64, f.done])?;
            }
        }
        Write::Rewrites(list) => {
            let mut q = t.prepare_cached("INSERT OR REPLACE INTO rewrites VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)")?;
            for r in list {
                q.execute(params![r.op, r.n, r.photo, r.at.0, r.at.1, r.before, r.after, r.mtime, pack(&r.back), r.turn.map(|t| t.0), r.turn.map(|t| t.1), r.done])?;
            }
        }
        Write::Looks(list) => {
            let mut q = t.prepare_cached("INSERT OR REPLACE INTO looks VALUES(?1, ?2, ?3, ?4, ?5)")?;
            for l in list {
                q.execute(params![l.photo, l.print as i64, l.turn, l.full.map(|f| f.to_vec()), l.look])?;
            }
        }
        Write::Act(a) => {
            let photos = serde_json::to_string(&a.photos).unwrap_or_default();
            t.prepare_cached("INSERT OR REPLACE INTO agent_acts VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)")?.execute(params![a.id, a.at, a.agent, a.session, a.tool, a.label, photos, a.count as i64, a.state.code(), a.error, a.op])?;
            t.prepare_cached("DELETE FROM agent_acts WHERE id <= ?1")?.execute([a.id - ACTS as i64])?;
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
        let i = Import { id: 3, at: 9, volume: "CARTE".into(), dest: "/x".into(), mode: ImportMode::Index, photos: 1, errors: 2, agent: true };
        db.write(&[Write::Import(i.clone()), Write::Imported(vec![(3, Some(7), u64::MAX)])]).unwrap();
        let l = db.load().unwrap();
        assert_eq!((l.imports, l.imported), (vec![i], vec![(3, Some(7), u64::MAX)]));
        let c = Collection { id: 4, parent: Some(3), name: "É".into(), content: Content::Smart(Smart { filter: Filter { rating: Some((Cmp::Equal, 5)), labels: vec![None], ..Default::default() }, folder: Some(2) }) };
        let s = Stack { id: 2, open: true, photos: [7, 5].into() };
        db.write(&[Write::Collection(c.clone()), Write::Members(QUICK, vec![7, 8], vec![]), Write::Members(QUICK, vec![7], vec![8]), Write::Stack(s.clone())]).unwrap();
        let l = db.load().unwrap();
        assert_eq!((l.collections, l.members, l.stacks), (vec![c], vec![(QUICK, 7)], vec![s]));
        db.write(&[Write::DropCollection(4), Write::Stack(Stack { id: 2, open: false, photos: [].into() })]).unwrap();
        db.write(&[Write::Forget(vec![7])]).unwrap();
        let l = db.load().unwrap();
        assert!(l.photos.is_empty() && l.collections.is_empty() && l.members.is_empty() && l.stacks.is_empty());
        assert_eq!(l.imported, [(3, None, u64::MAX)]);
        let extra = shelfcraft_core::operation::Extra { kind: OpKind::Rotate, marks: vec![(7, Marks::default(), Marks { rating: 2, ..Default::default() })], members: vec![(4, vec![7])], albums: vec![4], folders: vec![("V".into(), "é".into())] };
        let o = Operation { id: 5, at: 9, name: "Rangement".into(), agent: true, state: OpState::Stopped, undoes: Some(2), photos: 3, done: 1, extra };
        let f = OpFile { op: 5, n: 1, group: 1, photo: Some(7), copy: true, from: ("V".into(), "a".into()), to: ("W".into(), "b".into()), size: 9, done: true };
        db.write(&[Write::Operation(Box::new(o.clone())), Write::OpFiles(vec![f.clone()])]).unwrap();
        assert_eq!((db.load().unwrap().operations, db.op_files(5).unwrap()), (vec![o], vec![f]));
        let r = Rewrite { op: 5, n: 1, photo: 7, at: ("V".into(), "a/é.jpg".into()), before: "aa".into(), after: "bb".into(), mtime: -4, back: vec![(3, 2, vec![1, 2, 3]), (u64::MAX, 0, vec![])], turn: Some((1, 6)), done: true };
        let l = Look { photo: 8, print: u64::MAX, turn: 6, full: Some([7; 32]), look: Some(vec![1, 2]) };
        db.write(&[Write::Rewrites(vec![r.clone()]), Write::Looks(vec![l.clone()])]).unwrap();
        assert_eq!((db.rewrites(5).unwrap(), db.looks().unwrap()), (vec![r], vec![l]));
        let a = AgentAct { id: 3, at: 9, agent: "Claude".into(), session: "s".into(), tool: "mark_photos".into(), label: "4 étoiles".into(), photos: vec![7, 8], count: 2, state: ActState::Refused, error: Some("non".into()), op: Some(5) };
        db.write(&[Write::Act(Box::new(a.clone()))]).unwrap();
        assert_eq!(db.load().unwrap().acts, vec![a.clone()]);
        db.write(&[Write::Act(Box::new(AgentAct { id: 3 + ACTS as i64, ..a }))]).unwrap();
        assert_eq!(db.load().unwrap().acts.len(), 1, "les plus anciennes sont oubliées");
    }

    /// Un catalogue de la V0.6 garde son journal ; l'activité des agents commence vide.
    #[test]
    fn catalogue_de_la_v0_6() {
        let path = temp("v6");
        let c = Connection::open(&path).unwrap();
        MIGRATIONS[..5].iter().for_each(|m| c.execute_batch(m).unwrap());
        c.execute_batch(r#"INSERT INTO operations VALUES(1, 9, 'Rotation', 1, 1, NULL, 3, 3, '{"kind":"rotate"}'); PRAGMA user_version = 5;"#).unwrap();
        drop(c);
        let l = Db::open(&path).unwrap().load().unwrap();
        assert_eq!((l.operations.len(), l.operations[0].extra.kind, l.acts.len()), (1, OpKind::Rotate, 0));
        assert!(path.with_extension("v5.sqlite").exists());
    }

    /// Un catalogue de la V0.4 ou de la V0.5 garde son journal, qui parle de rangements.
    #[test]
    fn catalogue_de_la_v0_5() {
        let path = temp("v5");
        let c = Connection::open(&path).unwrap();
        MIGRATIONS[..4].iter().for_each(|m| c.execute_batch(m).unwrap());
        c.execute_batch(r#"INSERT INTO operations VALUES(1, 9, 'Rangement', 0, 1, NULL, 3, 3, '{"albums":[4]}'); PRAGMA user_version = 4;"#).unwrap();
        drop(c);
        let l = Db::open(&path).unwrap().load().unwrap();
        assert_eq!((l.operations.len(), l.operations[0].extra.kind, l.operations[0].extra.albums.clone()), (1, OpKind::Sort, vec![4]));
        assert!(path.with_extension("v4.sqlite").exists());
    }

    /// Un catalogue de la V0.1 garde tout, et une copie de l'ancien format reste à côté.
    #[test]
    fn catalogue_de_la_v0_1() {
        let path = temp("v1");
        let c = Connection::open(&path).unwrap();
        c.execute_batch(MIGRATIONS[0]).unwrap();
        c.execute_batch(
            "INSERT INTO volumes VALUES('V', 'Disque'); INSERT INTO sources VALUES(1, 'V', 'a', 1); INSERT INTO folders VALUES(2, 'V', 'a');
             INSERT INTO photos VALUES(7,2,'x.RW2','rw2',9,3,1,5,1,0,NULL,5,'X',NULL,35,NULL,NULL,400,NULL,NULL,NULL,6000,4000,1,1920,1280,'{\"rating\":4}',0,NULL,0,0,'{}');
             PRAGMA user_version = 1;",
        )
        .unwrap();
        drop(c);
        let l = Db::open(&path).unwrap().load().unwrap();
        assert_eq!((l.photos.len(), l.photos[0].0.marks.rating, l.sources.len(), l.imports.len()), (1, 4, 1, 0));
        assert!(path.with_extension("v1.sqlite").exists());
    }

    /// Un catalogue de la V0.2 garde ses imports.
    #[test]
    fn catalogue_de_la_v0_2() {
        let path = temp("v2");
        let c = Connection::open(&path).unwrap();
        MIGRATIONS[..2].iter().for_each(|m| c.execute_batch(m).unwrap());
        c.execute_batch("INSERT INTO imports VALUES(1, 9, 'CARTE', '/x', 'copy', 3, 0, 0); INSERT INTO import_files VALUES(1, NULL, 5); PRAGMA user_version = 2;").unwrap();
        drop(c);
        let l = Db::open(&path).unwrap().load().unwrap();
        assert_eq!((l.imports.len(), l.imported, l.collections.len()), (1, vec![(1, None, 5)], 0));
        assert!(path.with_extension("v2.sqlite").exists());
    }

    /// Un catalogue de la V0.3 garde ses collections et ses piles ; le journal commence vide.
    #[test]
    fn catalogue_de_la_v0_3() {
        let path = temp("v3");
        let c = Connection::open(&path).unwrap();
        MIGRATIONS[..3].iter().for_each(|m| c.execute_batch(m).unwrap());
        c.execute_batch("PRAGMA user_version = 3;").unwrap();
        drop(c);
        let album = Collection { id: 4, parent: None, name: "Mer".into(), content: Content::Album };
        let mut db = Db::open(&path).unwrap();
        db.write(&[Write::Collection(album.clone()), Write::Members(4, vec![7], vec![])]).unwrap();
        drop(db);
        let l = Db::open(&path).unwrap().load().unwrap();
        assert_eq!((l.collections, l.operations.len()), (vec![album], 0));
        assert!(path.with_extension("v3.sqlite").exists());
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
