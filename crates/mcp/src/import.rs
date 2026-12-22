//! Outils d'import : disques branchés, contenu d'une carte, import soumis à l'accord de l'utilisateur.

use crate::tools::{Content, Reply};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use shelfcraft_core::rename::Template;
use shelfcraft_core::*;
use shelfcraft_engine::{Ask, Browse, Engine, Item, Phase};
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

type Res<T> = Result<T, String>;

/// Un appel d'outil dure une minute au plus.
const WAIT: Duration = Duration::from_secs(45);

/// Dernière lecture, avec le nombre d'imports faits à ce moment : elle sert pour la suite d'une liste
/// ou pour reprendre une carte trop longue à lire en un seul appel.
static LAST: Mutex<Option<(Arc<Browse>, usize, Instant)>> = Mutex::new(None);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Read {
    volume_id: Option<String>,
    path: Option<PathBuf>,
    #[serde(default)]
    offset: usize,
    limit: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    volume_id: Option<String>,
    path: Option<PathBuf>,
    #[serde(default)]
    mode: ImportMode,
    destination: Option<PathBuf>,
    #[serde(default)]
    subfolders: String,
    rename: Option<String>,
    #[serde(default)]
    project: String,
    #[serde(default)]
    keywords: Vec<String>,
    #[serde(default)]
    days: Vec<String>,
    #[serde(default)]
    kinds: Vec<String>,
    #[serde(default)]
    names: Vec<String>,
    #[serde(default)]
    include_known: bool,
}

pub fn volumes(e: &Engine) -> Res<Reply> {
    let list: Vec<Value> = e
        .plugged()
        .iter()
        .map(|m| {
            let v = &m.volume;
            let followed = e.library().sources.iter().any(|s| s.active && s.volume == v.uuid);
            json!({"id": v.uuid, "name": v.name, "path": v.mount, "camera_card": m.card, "read_only": v.read_only, "in_library": followed, "free_bytes": e.platform().free_space(&v.mount)})
        })
        .collect();
    Ok(vec![Content::Json(json!({"volumes": list}))])
}

fn read(e: &Engine, volume: &Option<String>, path: &Option<PathBuf>) -> Res<Arc<Browse>> {
    let root = match (path, volume) {
        (Some(p), _) => p.canonicalize().ok().filter(|p| p.is_dir()).ok_or_else(|| tf!("dossier introuvable : {dossier}", dossier = p.display()))?,
        (None, Some(id)) => e.plugged().into_iter().find(|m| m.volume.uuid == *id).map(|m| m.volume.mount).ok_or_else(|| tf!("disque {id} absent : voir list_volumes", id = id))?,
        (None, None) => return Err(tr("donne volume_id ou path").into()),
    };
    let imports = e.library().imports.len();
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    let b = match last.as_ref().filter(|(b, n, t)| b.root == root && *n == imports && t.elapsed() < Duration::from_secs(300)) {
        Some((b, ..)) => b.clone(),
        None => {
            if let Some((old, ..)) = last.take() {
                old.cancel();
            }
            let b = e.browse(&root)?;
            *last = Some((b.clone(), imports, Instant::now()));
            b
        }
    };
    drop(last);
    let t = Instant::now();
    while !b.shelf().done() {
        if t.elapsed() > WAIT {
            let s = b.shelf();
            return Err(tf!("Lecture en cours : {n} photos sur {total}. Rappelle le même outil dans un instant.", n = s.read, total = s.items.len()));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    b.cancel();
    match &b.shelf().error {
        Some(x) => Err(x.clone()),
        None => Ok(b.clone()),
    }
}

pub fn contents(e: &Engine, a: Read) -> Res<Reply> {
    let b = read(e, &a.volume_id, &a.path)?;
    let s = b.shelf();
    let mut days: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let mut kinds = Map::new();
    for p in &s.items {
        let d = days.entry(date::iso_day(p.when)).or_default();
        d.0 += 1;
        d.1 += !p.known as usize;
        let n = kinds.get(p.kind.code()).and_then(Value::as_u64).unwrap_or(0);
        kinds.insert(p.kind.code().into(), (n + 1).into());
    }
    let mut items: Vec<&Item> = s.items.iter().collect();
    items.sort_by(|a, b| a.when.cmp(&b.when).then_with(|| filter::natural(&a.name, &b.name)));
    let list: Vec<Value> = items.iter().skip(a.offset).take(a.limit.unwrap_or(50).clamp(1, 500)).map(|p| json!({"name": p.name, "taken": date::iso(p.when), "kind": p.kind.code(), "bytes": p.size, "camera": p.shot.camera.as_deref(), "already_imported": p.known})).collect();
    let next = a.offset + list.len();
    Ok(vec![Content::Json(json!({
        "path": b.root,
        "camera_card": b.card,
        "photos": s.items.len(),
        "new_photos": s.items.iter().filter(|p| !p.known).count(),
        "videos_not_imported": s.videos,
        "days": days.iter().map(|(d, (n, new))| json!({"day": d, "photos": n, "new": new})).collect::<Vec<_>>(),
        "kinds": kinds,
        "list": list,
        "next_offset": (next < s.items.len()).then_some(next),
    }))])
}

pub fn import(e: &Engine, a: Request) -> Res<Reply> {
    let kinds = a.kinds.iter().map(|k| Kind::from_code(k).ok_or_else(|| tf!("type inconnu : {nom}", nom = k))).collect::<Res<Vec<_>>>()?;
    let days: HashSet<i64> = a.days.iter().map(|d| date::parse(d).map(|t| t.div_euclid(86_400)).ok_or_else(|| tf!("date illisible : {date} (attendu : AAAA-MM-JJ)", date = d))).collect::<Res<_>>()?;
    let copy = a.mode == ImportMode::Copy;
    let dest = a.destination.clone().unwrap_or_default();
    if copy && !(dest.is_absolute() && dest.is_dir()) {
        return Err(tr("destination doit être le chemin complet d'un dossier qui existe").into());
    }
    Template::parse(&a.subfolders)?;
    a.rename.as_deref().map(Template::parse).transpose()?;
    let b = read(e, &a.volume_id, &a.path)?;
    let ids: HashSet<PhotoId> = if copy {
        let s = b.shelf();
        s.items.iter().filter(|p| (a.include_known || !p.known) && (kinds.is_empty() || kinds.contains(&p.kind)) && (days.is_empty() || days.contains(&p.when.div_euclid(86_400))) && (a.names.is_empty() || a.names.contains(&p.name))).map(|p| p.id).collect()
    } else {
        HashSet::new()
    };
    if copy && ids.is_empty() {
        return Err(tr("Aucune photo ne correspond, ou elles sont toutes déjà importées (include_known les reprend).").into());
    }
    let o = ImportOptions { mode: a.mode, dest, folders: a.subfolders, rename: a.rename, project: a.project, keywords: keywords::tidy(a.keywords), ..Default::default() };
    let mut out = json!({"status": "waiting_for_user", "photos": if copy { ids.len() } else { b.shelf().items.len() }});
    if copy {
        let p = e.plan(&b.pick(&ids), &o)?;
        if !p.fits() {
            return Err(tr("Il n'y a pas assez de place sur le disque de destination. Rien n'a été copié.").into());
        }
        out["bytes"] = p.bytes.into();
        out["renamed_to_avoid_overwriting"] = p.clashes.into();
        out["first_names"] = p.groups.iter().take(3).map(|g| g.folders.iter().chain([&g.stem]).cloned().collect::<Vec<_>>().join("/")).collect();
    }
    e.ask_import(Ask::new(&b, &ids, o, true))?;
    Ok(vec![Content::Json(out)])
}

pub fn status(e: &Engine) -> Res<Reply> {
    let now = e.import_state().map(|s| {
        let phase = match s.phase {
            Phase::Waiting => "waiting_for_user",
            Phase::Running => "running",
            Phase::Done => "done",
            Phase::Stopped => "stopped",
            Phase::Refused => "refused_by_user",
        };
        json!({"status": phase, "import_id": (s.id != 0).then_some(s.id), "from": s.volume.name, "photos_done": s.done, "photos_total": s.total, "bytes_done": s.bytes_done, "bytes_total": s.bytes, "message": s.message,
            "errors": s.errors.iter().take(50).map(|(f, e)| json!({"file": f, "error": e})).collect::<Vec<_>>()})
    });
    let past: Vec<Value> = e.library().imports.values().rev().take(20).map(|i| json!({"import_id": i.id, "date": date::iso(i.at), "from": i.volume, "to": i.dest, "mode": i.mode, "photos": i.photos, "errors": i.errors, "by_agent": i.agent})).collect();
    Ok(vec![Content::Json(json!({"current": now, "history": past}))])
}
