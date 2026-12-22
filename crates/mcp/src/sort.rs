//! Rangement par règles, pour les agents : simuler, lire, proposer. Rien ne bouge sans l'accord de
//! l'utilisateur dans l'app.

use crate::tools::{Content as Out, Reply, Res, ids, known};
use serde::Deserialize;
use serde_json::{Value, json};
use shelfcraft_core::rules::Clash;
use shelfcraft_core::*;
use shelfcraft_engine::{Engine, Phase, Sim, SortAsk, SortHow, Status};
use std::path::PathBuf;
use std::sync::Arc;

pub fn sets(e: &Engine) -> Res<Reply> {
    Ok(vec![Out::Json(json!({"rule_sets": e.rule_sets()}))])
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Save {
    rule_set: RuleSet,
    replaces: Option<String>,
}

pub fn save(e: &Engine, a: Save) -> Res<Reply> {
    let old = match &a.replaces {
        Some(n) => Some(e.rule_set(n).ok_or_else(|| tf!("jeu de règles inconnu : {nom} (voir list_rule_sets)", nom = n))?),
        None => None,
    };
    check(e, &a.rule_set)?;
    let name = a.rule_set.name.clone();
    e.save_rule_set(old.as_ref().map(|o| o.name.as_str()), a.rule_set)?;
    Ok(vec![Out::Json(json!({"saved": e.rule_set(&name), "previous": old}))])
}

/// Toutes les règles activées doivent se lire.
fn check(e: &Engine, s: &RuleSet) -> Res<()> {
    let bad: Vec<String> = s.rules.iter().enumerate().filter(|r| r.1.enabled).filter_map(|(k, r)| e.check_rule(r).map(|m| format!("{} : {m}", k + 1))).collect();
    if bad.is_empty() { Ok(()) } else { Err(tf!("règles à corriger : {liste}", liste = bad.join(" ; "))) }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    name: Option<String>,
    rule_set: Option<RuleSet>,
    #[serde(default, deserialize_with = "some_ids")]
    photo_ids: Vec<PhotoId>,
    folder_id: Option<FolderId>,
    collection_id: Option<CollectionId>,
    import_id: Option<i64>,
}

fn some_ids<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<PhotoId>, D::Error> {
    ids(d)
}

pub fn simulate(e: &Engine, a: Rules) -> Res<Reply> {
    let set = match (a.rule_set, &a.name) {
        (Some(s), _) => s,
        (None, Some(n)) => e.rule_set(n).ok_or_else(|| tf!("jeu de règles inconnu : {nom} (voir list_rule_sets)", nom = n))?,
        (None, None) => return Err(tr("donne name, ou rule_set").into()),
    };
    let photos = {
        let lib = e.library();
        let scope = match (a.folder_id, a.collection_id, a.import_id) {
            _ if !a.photo_ids.is_empty() => None,
            (Some(f), _, _) if lib.folders.contains_key(&f) => Some(Scope::Folder(f)),
            (Some(f), _, _) => return Err(tf!("dossier {id} inconnu : voir get_library", id = f)),
            (_, Some(c), _) if lib.collection(c).is_some() => Some(Scope::Collection(c)),
            (_, Some(_), _) => return Err(tr("Collection inconnue.").into()),
            (_, _, Some(i)) => Some(Scope::Import(i)),
            // Toute la bibliothèque se demande en toutes lettres, avec chaque dossier.
            _ => return Err(tr("donne photo_ids, folder_id, collection_id ou import_id").into()),
        };
        match scope {
            Some(s) => lib.view(&s, &Filter::default(), Sort::default()),
            None => {
                known(&lib, &a.photo_ids)?;
                a.photo_ids
            }
        }
    };
    let name = if set.name.trim().is_empty() { tr("Rangement").to_string() } else { set.name.clone() };
    keep(e, SortAsk { name, photos, how: SortHow::Rules(set) })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Step {
    #[serde(deserialize_with = "ids")]
    photo_ids: Vec<PhotoId>,
    folder: PathBuf,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Moves {
    moves: Vec<Step>,
    #[serde(default)]
    clash: Clash,
}

pub fn moves(e: &Engine, a: Moves) -> Res<Reply> {
    let mut photos: Vec<PhotoId> = Vec::new();
    for m in &a.moves {
        known(&e.library(), &m.photo_ids)?;
        if let Some(p) = m.photo_ids.iter().find(|p| photos.contains(p)) {
            return Err(tf!("la photo {id} est demandée deux fois", id = p));
        }
        photos.extend(&m.photo_ids);
    }
    if photos.is_empty() {
        return Err(tr("photo_ids est vide").into());
    }
    let list = a.moves.into_iter().map(|m| (m.photo_ids, m.folder)).collect();
    keep(e, SortAsk { name: tr("Choisi par un agent").into(), photos, how: SortHow::Folders(list, a.clash) })
}

pub fn keep(e: &Engine, ask: SortAsk) -> Res<Reply> {
    let sim = Arc::new(e.simulate(&ask)?);
    let id = e.keep_sim(sim.clone());
    Ok(vec![Out::Json(page(id, &sim, None, 0, 50))])
}

const STATES: [&str; 6] = ["ready", "ready_numbered", "already_there", "waiting_for_disk", "conflict", "unsorted"];

fn state(s: &Status) -> (&'static str, Option<&str>) {
    match s {
        Status::Go => (STATES[0], None),
        Status::Numbered => (STATES[1], None),
        Status::Here => (STATES[2], None),
        Status::Waiting(d) => (STATES[3], Some(d)),
        Status::Blocked(w) => (STATES[4], Some(w)),
        Status::Unsorted(w) => (STATES[5], Some(w)),
    }
}

fn page(id: i64, s: &Sim, only: Option<&str>, offset: usize, limit: usize) -> Value {
    let t = s.totals();
    let all: Vec<_> = s.lines.iter().filter(|l| only.is_none_or(|o| state(&l.status).0 == o)).collect();
    let list: Vec<Value> = all.iter().skip(offset).take(limit).map(|l| {
        let (st, why) = state(&l.status);
        json!({"photo_ids": l.photos, "rule": l.rule.map(|_| &*l.title), "from": l.from, "to": l.to, "status": st, "reason": why, "files": l.files, "uses_file_date": l.file_date})
    }).collect();
    let next = offset + list.len();
    json!({
        "simulation_id": id,
        "name": s.name,
        "nothing_moved_yet": true,
        "totals": {"files_to_move": t.moved, "files_to_copy": t.copied, "photos_to_mark": t.marked, "already_there": t.here, "waiting_for_disk": t.waiting, "conflicts": t.blocked, "unsorted": t.unsorted, "renamed_to_avoid_overwriting": t.numbered},
        "lines": list,
        "next_offset": (next < all.len()).then_some(next),
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadSim {
    simulation_id: i64,
    status: Option<String>,
    #[serde(default)]
    offset: usize,
    limit: Option<usize>,
}

fn kept(e: &Engine, id: i64) -> Res<Arc<Sim>> {
    e.kept_sim(id).ok_or_else(|| tr("Simulation inconnue ou remplacée : relance-la.").into())
}

pub fn read(e: &Engine, a: ReadSim) -> Res<Reply> {
    if let Some(s) = a.status.as_deref().filter(|s| !STATES.contains(s)) {
        return Err(tf!("« {nom} » inconnu ; choix : {liste}", nom = s, liste = STATES.join(", ")));
    }
    Ok(vec![Out::Json(page(a.simulation_id, &*kept(e, a.simulation_id)?, a.status.as_deref(), a.offset, a.limit.unwrap_or(100).clamp(1, 500)))])
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Apply {
    simulation_id: i64,
}

pub fn apply(e: &Engine, a: Apply) -> Res<Reply> {
    let sim = kept(e, a.simulation_id)?;
    if !sim.totals().any() {
        return Err(tr("Il n'y a rien à ranger.").into());
    }
    e.ask_sort(sim)?;
    waiting()
}

pub fn waiting() -> Res<Reply> {
    Ok(vec![Out::Json(json!({"status": "waiting_for_user", "note": tr("L'utilisateur accepte ou refuse dans l'app : list_operations donne la réponse et l'avancement.")}))])
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Undo {
    operation_id: i64,
}

pub fn undo(e: &Engine, a: Undo) -> Res<Reply> {
    e.ask_undo_operation(a.operation_id)?;
    waiting()
}

pub fn operations(e: &Engine) -> Res<Reply> {
    let now = e.sort_state().map(|s| {
        let phase = match s.phase {
            Phase::Waiting => "waiting_for_user",
            Phase::Running => "running",
            Phase::Done => "done",
            Phase::Stopped => "stopped",
            Phase::Refused => "refused_by_user",
        };
        json!({"status": phase, "operation_id": (s.id != 0).then_some(s.id), "kind": s.kind, "name": s.name, "is_undo": s.undo, "photos_done": s.done, "photos_total": s.total, "message": s.message,
            "errors": s.errors.iter().take(50).map(|(f, e)| json!({"file": f, "error": e})).collect::<Vec<_>>()})
    });
    let past: Vec<Value> = e.operations().iter().take(30).map(|o| {
        let state = match o.state {
            OpState::Running => "running",
            OpState::Done => "done",
            OpState::Stopped => "stopped",
            OpState::Undone => "undone",
        };
        json!({"operation_id": o.id, "date": date::iso(o.at), "kind": o.extra.kind, "name": o.name, "status": state, "undoes": o.undoes, "photos": o.done, "by_agent": o.agent})
    }).collect();
    Ok(vec![Out::Json(json!({"current": now, "history": past}))])
}

/// Schéma d'un jeu de règles, le même que dans les fichiers TOML.
pub fn schema() -> Value {
    let s = |d: &str| json!({"type": "string", "description": d});
    let code = |v: Value| v.as_str().unwrap_or_default().to_string();
    let fields: Vec<String> = rules::Subject::ALL.iter().filter_map(|x| serde_json::to_value(x).ok()).map(code).collect();
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["name", "rule"],
        "properties": {
            "name": s(tr("Nom du jeu de règles.")),
            "mode": {"type": "string", "enum": ["first", "all"], "description": tr("first : la première règle qui correspond gagne ; all : toutes s'appliquent, un seul déplacement par photo.")},
            "clash": {"type": "string", "enum": ["number", "stop"], "description": tr("Nom déjà pris : number ajoute -1, -2 ; stop laisse la photo où elle est. Rien n'est jamais remplacé.")},
            "rule": {"type": "array", "items": {
                "type": "object",
                "additionalProperties": false,
                "required": ["then"],
                "properties": {
                    "name": s(tr("Nom de la règle, facultatif")),
                    "enabled": {"type": "boolean"},
                    "match": {"type": "string", "enum": ["all", "any"], "description": tr("Toutes les conditions, ou au moins une.")},
                    "if": {"type": "array", "description": tr("Sans condition : toutes les photos."), "items": {
                        "type": "object",
                        "additionalProperties": false,
                        "required": ["field", "is", "value"],
                        "properties": {
                            "field": {"type": "string", "enum": fields},
                            "is": {"type": "string", "enum": ["is", "not", "contains", "lacks", "min", "max", "between"], "description": tr("Textes (camera, lens, name, folder) : contains, lacks, is, not. Nombres et date : min, max, between, is. hour : between, min, max. Les autres : is, not.")},
                            "value": s(tr("iso 3200, shutter 1/250, date 2026, 2026-03 ou 2026-03-15, hour 18:30, weekday saturday, orientation landscape, flag pick, color red, extension rw2, keyword Lieu|Paris, collection par son nom, gps yes ou no. Plusieurs valeurs séparées par des virgules pour is et not.")),
                            "to": s(tr("Fin de l'intervalle, pour between.")),
                        },
                    }},
                    "then": {"type": "object", "required": ["do"], "additionalProperties": false, "properties": {
                        "do": {"type": "string", "enum": ["move", "copy", "collect", "keyword", "color"]},
                        "disk": s(tr("Pour move et copy : nom du disque.")),
                        "disk_id": s(tr("Disque (id de get_library).")),
                        "folder": s(tr("Dossier depuis la racine du disque, avec des variables : Photos/{year}/{camera}, Clients/{keyword:Client}. Variables : date, year, month, day, camera, lens, original name.")),
                        "collection": s(tr("Pour collect : nom de l'album, créé s'il n'existe pas.")),
                        "keyword": s(tr("Pour keyword : mot-clé à ajouter.")),
                        "color": {"type": "string", "enum": ["red", "yellow", "green", "blue", "purple", "none"]},
                    }},
                },
            }},
        },
    })
}
