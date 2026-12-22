//! Collections et piles, pour les agents.

use crate::tools::{Content as Out, Criteria, Reply, Res, brief, ids, known};
use serde::Deserialize;
use serde_json::{Value, json};
use shelfcraft_core::*;
use shelfcraft_engine::{Engine, Library, Request};

pub fn collections(e: &Engine) -> Res<Reply> {
    let lib = e.library();
    let list: Vec<Value> = std::iter::once(Collection::quick()).chain(lib.collections.values().cloned()).map(|c| show(&lib, &c)).collect();
    Ok(vec![Out::Json(json!({"collections": list}))])
}

fn show(lib: &Library, c: &Collection) -> Value {
    let ok = lib.in_collection(c.id);
    let (kind, criteria, folder) = match &c.content {
        Content::Album => ("album", None, None),
        Content::Set => ("set", None, None),
        Content::Smart(s) => ("smart", Some(Criteria::from(&s.filter)), s.folder),
    };
    json!({"id": c.id, "name": c.name, "kind": kind, "parent_id": c.parent, "photos": lib.visible().filter(|p| ok(p)).count(), "criteria": criteria, "folder_id": folder})
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    collection_id: Option<CollectionId>,
    name: Option<String>,
    kind: Option<String>,
    parent_id: Option<CollectionId>,
    criteria: Option<Criteria>,
    folder_id: Option<FolderId>,
}

pub fn edit(e: &Engine, a: Edit) -> Res<Reply> {
    let smart = |old: Smart| -> Res<Smart> {
        if let Some(f) = a.folder_id.filter(|f| !e.library().folders.contains_key(f)) {
            return Err(tf!("dossier {id} inconnu : voir get_library", id = f));
        }
        Ok(Smart { filter: a.criteria.as_ref().map_or(Ok(old.filter), Criteria::filter)?, folder: a.folder_id.or(old.folder) })
    };
    let id = match a.collection_id {
        None => {
            let content = match a.kind.as_deref() {
                None if a.criteria.is_some() => Content::Smart(smart(Smart::default())?),
                None | Some("album") => Content::Album,
                Some("set") => Content::Set,
                Some("smart") => Content::Smart(smart(Smart::default())?),
                Some(k) => return Err(tf!("« {nom} » inconnu ; choix : {liste}", nom = k, liste = "album, set, smart")),
            };
            if a.criteria.is_some() && !matches!(content, Content::Smart(_)) {
                return Err(tr("criteria ne vaut que pour une collection dynamique (smart)").into());
            }
            e.create_collection(a.name.as_deref().unwrap_or_default(), a.parent_id, content, &[], true)?
        }
        Some(id) => {
            let mut c = e.library().collections.get(&id).cloned().ok_or(tr("Collection inconnue."))?;
            if let Some(n) = a.name.clone() {
                c.name = n;
            }
            // 0 : la sortir de son ensemble.
            if let Some(p) = a.parent_id {
                c.parent = (p != 0).then_some(p);
            }
            c.content = match c.content {
                Content::Smart(s) => Content::Smart(smart(s)?),
                _ if a.criteria.is_some() => return Err(tr("criteria ne vaut que pour une collection dynamique (smart)").into()),
                other => other,
            };
            e.edit_collection(c, true)?;
            id
        }
    };
    let lib = e.library();
    let c = lib.collection(id).ok_or(tr("Collection inconnue."))?;
    Ok(vec![Out::Json(show(&lib, &c))])
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fill {
    collection_id: CollectionId,
    #[serde(deserialize_with = "ids")]
    photo_ids: Vec<PhotoId>,
    #[serde(default)]
    remove: bool,
}

pub fn fill(e: &Engine, a: Fill) -> Res<Reply> {
    known(&e.library(), &a.photo_ids)?;
    let n = e.collect(a.collection_id, &a.photo_ids, !a.remove, true)?;
    let total = e.library().members.get(&a.collection_id).map_or(0, |m| m.len());
    Ok(vec![Out::Json(json!({"changed": n, "photos": total}))])
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Drop {
    collection_id: CollectionId,
}

pub fn drop(e: &Engine, a: Drop) -> Res<Reply> {
    if !e.library().collections.contains_key(&a.collection_id) {
        return Err(tr("Collection inconnue.").into());
    }
    e.ask_user(Request::DropCollection(a.collection_id))?;
    Ok(vec![Out::Json(json!({"status": "waiting_for_user", "note": tr("L'utilisateur accepte ou refuse dans l'app : list_collections dira si elle existe encore.")}))])
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stacks {
    #[serde(deserialize_with = "ids")]
    photo_ids: Vec<PhotoId>,
    action: String,
}

pub fn stacks(e: &Engine, a: Stacks, pairs: bool) -> Res<Reply> {
    known(&e.library(), &a.photo_ids)?;
    match a.action.as_str() {
        "stack" => e.stack(&a.photo_ids, pairs, true)?,
        "unstack" if e.unstack(&a.photo_ids, true) == 0 => return Err(tr("aucune de ces photos n'est dans une pile faite à la main").into()),
        "unstack" => {}
        "cover" => e.cover(a.photo_ids[0], pairs, true)?,
        "open" | "close" => e.open_stacks(Some(&a.photo_ids), a.action == "open", pairs),
        k => return Err(tf!("« {nom} » inconnu ; choix : {liste}", nom = k, liste = "stack, unstack, cover, open, close")),
    }
    let lib = e.library();
    let list: Vec<Value> = a.photo_ids.iter().take(50).filter_map(|i| lib.get(*i)).map(|p| brief(&lib, p)).collect();
    Ok(vec![Out::Json(json!({"photos": list}))])
}
