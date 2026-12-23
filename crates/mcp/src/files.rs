//! Travail de masse sur les fichiers, pour les agents : renommer, pivoter, retirer des doublons. Tout
//! ce qui touche à un fichier attend l'accord de l'utilisateur dans l'app.

use crate::sort::{keep, waiting};
use crate::tools::{Content as Out, Reply, Res, allow, brief, ids, known};
use serde::Deserialize;
use serde_json::{Value, json};
use shelfcraft_core::rules::Clash;
use shelfcraft_core::*;
use shelfcraft_engine::{Engine, Naming, Phase, RewriteAsk, SortAsk, SortHow, TrashGroup, TrashJob, Turn, What};
use std::sync::Arc;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rename {
    #[serde(deserialize_with = "ids")]
    photo_ids: Vec<PhotoId>,
    template: String,
    #[serde(default)]
    project: String,
    first: Option<u32>,
    #[serde(default)]
    clash: Clash,
}

pub fn rename(e: &Engine, a: Rename) -> Res<Reply> {
    known(&e.library(), &a.photo_ids)?;
    if a.template.trim().is_empty() {
        return Err(tr("template est vide").into());
    }
    let how = SortHow::Rename(Naming { template: a.template, project: a.project, first: a.first.unwrap_or(1), ..Default::default() }, a.clash);
    keep(e, SortAsk { name: tr("Renommage").into(), photos: a.photo_ids, how })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rotate {
    #[serde(deserialize_with = "ids")]
    photo_ids: Vec<PhotoId>,
    turn: String,
}

pub fn rotate(e: &Engine, a: Rotate) -> Res<Reply> {
    known(&e.library(), &a.photo_ids)?;
    let turn = match a.turn.as_str() {
        "left" => Turn::Left,
        "right" => Turn::Right,
        "half" => Turn::Half,
        "keep" => Turn::Keep,
        t => return Err(tf!("« {nom} » inconnu ; choix : {liste}", nom = t, liste = "left, right, half, keep")),
    };
    e.ask_rewrite(Arc::new(e.plan_rewrite(&RewriteAsk { photos: a.photo_ids, what: What::Rotate(turn) })))?;
    waiting()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Embed {
    #[serde(deserialize_with = "ids")]
    photo_ids: Vec<PhotoId>,
}

pub fn embed(e: &Engine, a: Embed) -> Res<Reply> {
    known(&e.library(), &a.photo_ids)?;
    let kinds = Settings::load().embed;
    if kinds.is_empty() {
        return Err(tr("L'utilisateur n'a activé aucun type de fichier pour l'écriture des notes : Préférences › Métadonnées (XMP).").into());
    }
    e.ask_rewrite(Arc::new(e.plan_rewrite(&RewriteAsk { photos: a.photo_ids, what: What::Embed(kinds) })))?;
    waiting()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Find {
    #[serde(default)]
    start: bool,
    folder_id: Option<FolderId>,
    likeness: Option<u8>,
    #[serde(default)]
    offset: usize,
    limit: Option<usize>,
}

pub fn duplicates(e: &Engine, a: Find) -> Res<Reply> {
    if a.start {
        let photos = {
            let lib = e.library();
            let scope = match a.folder_id {
                Some(f) if !lib.folders.contains_key(&f) => return Err(tf!("dossier {id} inconnu : voir get_library", id = f)),
                Some(f) => Scope::Folder(f),
                None => Scope::All,
            };
            lib.view(&scope, &Filter::default(), Sort::default())
        };
        e.find_duplicates(photos, a.likeness.unwrap_or(4).min(10));
    }
    let s = e.duplicates_state();
    let status = match s.phase {
        None => "never_started",
        Some(Phase::Done) => "done",
        Some(Phase::Stopped) => "stopped",
        Some(_) => "running",
    };
    let (groups, _) = e.duplicates();
    let ready = s.phase == Some(Phase::Done);
    let lib = e.library();
    let list: Vec<Value> = groups.iter().filter(|_| ready).skip(a.offset).take(a.limit.unwrap_or(50).clamp(1, 200)).map(|g| {
        let photos: Vec<Value> = g.photos.iter().filter_map(|p| lib.get(*p)).map(|p| {
            let mut v = brief(&lib, p);
            let (w, h) = p.upright();
            if let Some(o) = v.as_object_mut() {
                o.extend([("bytes".to_string(), json!(p.size)), ("width".into(), json!(w)), ("height".into(), json!(h)), ("folder".into(), json!(lib.folders.get(&p.folder).map(|f| &f.path)))]);
            }
            v
        }).collect();
        json!({"identical": g.exact, "suggested_keep": g.photos[0], "photos": photos, "raw_jpeg_companions_kept": g.pair, "bytes_to_free": g.extra})
    }).collect();
    let next = a.offset + list.len();
    Ok(vec![Out::Json(json!({
        "status": status, "analysed": s.done, "photos": s.total,
        "total_groups": if ready { groups.len() } else { 0 },
        "groups": list,
        "next_offset": (ready && next < groups.len()).then_some(next),
    }))])
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Group {
    keep: PhotoId,
    #[serde(deserialize_with = "ids")]
    remove: Vec<PhotoId>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Resolve {
    groups: Vec<Group>,
    action: String,
    merge: Option<bool>,
}

pub fn resolve(e: &Engine, a: Resolve) -> Res<Reply> {
    let all: Vec<PhotoId> = a.groups.iter().flat_map(|g| g.remove.iter().copied().chain([g.keep])).collect();
    known(&e.library(), &all)?;
    // Identiques seulement si la recherche l'a établi ; le moteur le vérifie encore avant de jeter.
    let (found, _) = e.duplicates();
    let exact = |g: &Group| found.iter().any(|f| f.exact && f.photos.contains(&g.keep) && g.remove.iter().all(|r| f.photos.contains(r)));
    let groups = a.groups.iter().map(|g| TrashGroup { exact: exact(g), keep: g.keep, remove: g.remove.clone() }).collect();
    let job = TrashJob { groups, merge: a.merge.unwrap_or(true) };
    match a.action.as_str() {
        "trash" => {
            allow(e, Access::Full)?;
            e.ask_trash(job)?;
            waiting()
        }
        "reject" => Ok(vec![Out::Json(json!({"rejected": e.reject_duplicates(&job, true)}))]),
        k => Err(tf!("« {nom} » inconnu ; choix : {liste}", nom = k, liste = "trash, reject")),
    }
}
