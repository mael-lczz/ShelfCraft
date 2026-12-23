//! Autour des photos : ce que l'app montre, dossiers suivis, préférences, statistiques et activité des
//! agents.

use crate::tools::{Content as Out, Reply, Res, color_code, flag_code, ids, known};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use shelfcraft_core::*;
use shelfcraft_engine::{CanUndo, Engine, Prefs, Request, Show, Who, full_folder};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Attend l'accord de l'utilisateur ; `list_activity` donne sa réponse.
fn ask(e: &Engine, r: Request) -> Res<Reply> {
    e.ask_user(r)?;
    Ok(vec![Out::Json(json!({"status": "waiting_for_user", "note": tr("L'utilisateur accepte ou refuse dans l'app : list_activity donne la réponse.")}))])
}

pub fn statistics(e: &Engine) -> Res<Reply> {
    let lib = e.library();
    let mut by: BTreeMap<&str, BTreeMap<String, usize>> = BTreeMap::new();
    let (mut n, mut bytes, mut offline, mut gps) = (0usize, 0u64, 0usize, 0usize);
    for p in lib.visible() {
        n += 1;
        bytes += p.size;
        offline += lib.is_offline(p) as usize;
        gps += p.shot.gps.is_some() as usize;
        let mut add = |what: &'static str, key: String| *by.entry(what).or_default().entry(key).or_default() += 1;
        if let Some(c) = &p.shot.camera {
            add("by_camera", c.to_string());
        }
        if let Some(c) = &p.shot.lens {
            add("by_lens", c.to_string());
        }
        if let Some(t) = p.shot.taken {
            let d = date::iso_day(t);
            add("by_year", d.get(..4).unwrap_or_default().into());
            add("by_month", d.get(..7).unwrap_or_default().into());
        }
        add("by_rating", p.marks.rating.to_string());
        add("by_flag", flag_code(p.marks.flag).into());
        add("by_color", color_code(p.marks.label).into());
        add("by_kind", p.kind.code().into());
        if let Some(f) = lib.folders.get(&p.folder) {
            add("by_volume", lib.volumes.get(&f.volume).map_or("?", |v| v.0.as_str()).into());
        }
    }
    let mut out = json!({"photos": n, "bytes": bytes, "offline": offline, "with_gps": gps});
    if let Some(o) = out.as_object_mut() {
        o.extend(by.into_iter().map(|(k, m)| (k.to_string(), json!(m))));
    }
    Ok(vec![Out::Json(out)])
}

pub fn selection(e: &Engine) -> Res<Reply> {
    /// Le reste se lit avec search_photos ; dix mille identifiants noieraient l'agent.
    const MAX: usize = 1000;
    let v = e.view().ok_or(tr("L'app ne répond pas : sa fenêtre est peut-être fermée ou masquée. Demande à l'utilisateur de l'afficher."))?;
    Ok(vec![Out::Json(json!({
        "view": v.mode,
        "place": v.place,
        "photos_shown": v.shown,
        "active_photo_id": v.active,
        "selected": v.selected.len(),
        "selected_photo_ids": v.selected.iter().take(MAX).collect::<Vec<_>>(),
        "not_listed": v.selected.len().saturating_sub(MAX),
    }))])
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShowArgs {
    #[serde(deserialize_with = "ids")]
    photo_ids: Vec<PhotoId>,
    #[serde(default)]
    title: String,
    view: Option<String>,
}

pub fn show(e: &Engine, a: ShowArgs) -> Res<Reply> {
    known(&e.library(), &a.photo_ids)?;
    let mode = a.view.unwrap_or_else(|| "grid".into());
    if !["grid", "loupe", "compare", "survey"].contains(&mode.as_str()) {
        return Err(tf!("« {nom} » inconnu ; choix : {liste}", nom = mode, liste = "grid, loupe, compare, survey"));
    }
    let title = if a.title.trim().is_empty() { tr("Choisies par un agent").into() } else { a.title.trim().chars().take(80).collect() };
    let n = a.photo_ids.len();
    e.ask_user(Request::Show(Show { photos: a.photo_ids, title, mode }))?;
    Ok(vec![Out::Json(json!({"shown": n}))])
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Path {
    path: PathBuf,
}

pub fn add_folder(e: &Engine, a: Path) -> Res<Reply> {
    let p = full_folder(&a.path)?;
    let lib = e.library();
    if lib.sources.iter().any(|s| s.active && lib.resolve(&s.volume, &s.path).is_some_and(|r| p.starts_with(r))) {
        return Err(tr("Ce dossier est déjà dans la bibliothèque.").into());
    }
    drop(lib);
    ask(e, Request::AddFolder(p))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FolderArg {
    folder_id: FolderId,
}

pub fn remove_folder(e: &Engine, a: FolderArg) -> Res<Reply> {
    let lib = e.library();
    let f = lib.folders.get(&a.folder_id).ok_or_else(|| tf!("dossier {id} inconnu : voir get_library", id = a.folder_id))?;
    let s = lib.sources.iter().find(|s| s.active && s.volume == f.volume && s.path == f.path).map(|s| s.id);
    drop(lib);
    ask(e, Request::RemoveFolder(s.ok_or(tr("Seul un dossier suivi se retire (followed: true dans get_library), pas un sous-dossier."))?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Move {
    folder_id: FolderId,
    path: PathBuf,
}

pub fn relocate(e: &Engine, a: Move) -> Res<Reply> {
    if !e.library().folders.contains_key(&a.folder_id) {
        return Err(tf!("dossier {id} inconnu : voir get_library", id = a.folder_id));
    }
    ask(e, Request::Locate(a.folder_id, full_folder(&a.path)?))
}

pub fn refresh(e: &Engine) -> Res<Reply> {
    e.rescan();
    e.resume_index();
    Ok(vec![Out::Json(json!({"status": "running", "note": tr("get_library dit combien de photos restent à indexer (being_indexed).")}))])
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Photos {
    #[serde(deserialize_with = "ids")]
    photo_ids: Vec<PhotoId>,
}

pub fn forget(e: &Engine, a: Photos) -> Res<Reply> {
    let lib = e.library();
    known(&lib, &a.photo_ids)?;
    if let Some(p) = a.photo_ids.iter().filter_map(|p| lib.get(*p)).find(|p| !p.missing) {
        return Err(tf!("« {nom} » n'est pas une photo manquante : seules celles-là s'oublient (search_photos, missing: true)", nom = p.name));
    }
    drop(lib);
    ask(e, Request::Forget(a.photo_ids))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VolumeArg {
    volume_id: String,
}

pub fn eject(e: &Engine, a: VolumeArg) -> Res<Reply> {
    if !e.plugged().iter().any(|m| m.volume.uuid == a.volume_id) {
        return Err(tf!("disque {id} absent : voir list_volumes", id = a.volume_id));
    }
    ask(e, Request::Eject(a.volume_id))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Named {
    name: String,
}

pub fn drop_rules(e: &Engine, a: Named) -> Res<Reply> {
    let s = e.rule_set(&a.name).ok_or_else(|| tf!("jeu de règles inconnu : {nom} (voir list_rule_sets)", nom = a.name))?;
    ask(e, Request::DropRules(s.name))
}
pub fn drop_frame(e: &Engine, a: Named) -> Res<Reply> {
    let f = e.frame_preset(&a.name).ok_or_else(|| tf!("préréglage inconnu : {nom} (voir list_frame_presets)", nom = a.name))?;
    ask(e, Request::DropFrame(f.name))
}

// --- Préférences ---------------------------------------------------------------------------------

fn prefs() -> Prefs {
    let s = Settings::load();
    Prefs {
        language: Some(s.ui_lang().code().into()),
        theme: Some(s.theme),
        sort: Some(s.sort.key),
        descending: Some(s.sort.descending),
        thumbnail_size: Some(s.thumb.round()),
        group_raw_jpeg: Some(s.pairs),
        auto_advance: Some(s.auto_advance),
        filmstrip: Some(s.filmstrip),
        filter_bar: Some(s.filter_bar),
    }
}

pub fn preferences(e: &Engine) -> Res<Reply> {
    let s = Settings::load();
    let writes: Vec<&str> = s.embed.iter().map(|k| k.code()).collect();
    Ok(vec![Out::Json(json!({
        "preferences": prefs(),
        "agent_access": e.access(),
        "agent_access_meaning": match e.access() {
            Access::Read => tr("lecture seule"),
            Access::Marks => tr("notes, mots-clés et collections, mais pas les fichiers"),
            Access::Full => tr("tout, avec un accord dans l'app pour ce qui touche aux fichiers"),
        },
        "notes_can_be_written_to": writes,
        "xmp_files_written": s.xmp,
    }))])
}

pub fn prefer(e: &Engine, a: Prefs) -> Res<Reply> {
    if a == Prefs::default() {
        return Err(tr("aucun changement demandé").into());
    }
    if let Some(l) = a.language.as_deref().filter(|l| Lang::from_code(l).is_none()) {
        return Err(tf!("« {nom} » inconnu ; choix : {liste}", nom = l, liste = Lang::all().map(Lang::code).collect::<Vec<_>>().join(", ")));
    }
    let old = prefs();
    e.ask_user(Request::Prefs(Box::new(a)))?;
    Ok(vec![Out::Json(json!({"changed": true, "previous": old}))])
}

pub fn catalog(e: &Engine) -> Res<Reply> {
    let c = e.care();
    let checked = c.checked.as_ref().map(|(at, r)| json!({"date": date::iso(*at), "healthy": r.is_ok(), "problem": r.as_ref().err()}));
    let list: Vec<Value> = e.backups().iter().map(|b| json!({"date": date::iso(b.at), "photos": b.photos, "bytes": b.bytes, "replaced_by_a_restore": b.aside})).collect();
    Ok(vec![Out::Json(json!({
        "busy": c.busy,
        "last_check": checked,
        "last_backup_error": c.saved.and_then(Result::err),
        "backups": list,
        "thumbnail_cache_bytes": e.cache_size(),
        "thumbnails_to_rebuild": e.refilling(),
    }))])
}

// --- Activité ------------------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Activity {
    #[serde(default)]
    mine: bool,
    #[serde(default)]
    offset: usize,
    limit: Option<usize>,
}

pub fn activity(e: &Engine, who: &Who, a: Activity) -> Res<Reply> {
    let all: Vec<AgentAct> = e.acts().into_iter().rev().filter(|x| !a.mine || x.session == who.session).collect();
    let list: Vec<Value> = all
        .iter()
        .skip(a.offset)
        .take(a.limit.unwrap_or(30).clamp(1, 200))
        .map(|x| {
            let (undo, why) = match e.can_undo(x) {
                CanUndo::Now => ("yes", None),
                CanUndo::Files(_) => ("needs_user", None),
                CanUndo::Already => ("already_undone", None),
                CanUndo::No(w) => ("no", Some(w)),
            };
            let mut o = Map::new();
            o.extend([
                ("action_id".to_string(), json!(x.id)),
                ("date".into(), json!(date::iso(x.at))),
                ("agent".into(), json!(x.agent)),
                ("mine".into(), json!(x.session == who.session)),
                ("tool".into(), json!(x.tool)),
                ("label".into(), json!(x.label)),
                ("status".into(), json!(x.state.code())),
                ("photos".into(), json!(x.count)),
                ("first_photo_ids".into(), json!(x.photos.iter().take(20).collect::<Vec<_>>())),
                ("progress".into(), json!(e.act_progress(x.id).map(|(done, total)| json!({"done": done, "total": total})))),
                ("message".into(), json!(x.error)),
                ("operation_id".into(), json!(x.op)),
                ("can_undo".into(), json!(undo)),
                ("why_not".into(), json!(why)),
            ]);
            Value::Object(o)
        })
        .collect();
    let next = a.offset + list.len();
    Ok(vec![Out::Json(json!({"total": all.len(), "next_offset": (next < all.len()).then_some(next), "actions": list}))])
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionArg {
    action_id: i64,
}

fn action(e: &Engine, id: i64) -> Res<AgentAct> {
    e.act(id).ok_or_else(|| tf!("action {id} inconnue : voir list_activity", id = id))
}

pub fn undo(e: &Engine, who: &Who, a: ActionArg) -> Res<Reply> {
    let x = action(e, a.action_id)?;
    // L'annulation est elle-même une action, sauf si elle attend l'accord de l'utilisateur.
    let title = tf!("Annuler : {action}", action = x.label);
    e.acting(who, "undo_action", &title, &x.photos, true, || match e.can_undo(&x) {
        CanUndo::Files(op) => {
            crate::tools::allow(e, Access::Full)?;
            e.ask_undo_operation(op)?;
            crate::sort::waiting()
        }
        _ => {
            e.undo_act(x.id)?;
            Ok(vec![Out::Json(json!({"undone": x.label}))])
        }
    })
}

pub fn stop(e: &Engine, a: ActionArg) -> Res<Reply> {
    let x = action(e, a.action_id)?;
    if !e.stop_act(x.id) {
        return Err(tr("Cette action n'est pas en cours.").into());
    }
    Ok(vec![Out::Json(json!({"stopping": x.label}))])
}
