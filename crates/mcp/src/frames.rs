//! Cadres, pour les agents : voir, régler, proposer. Rien ne s'écrit sans l'accord de l'utilisateur.

use crate::tools::{Content as Out, Reply, Res, ids, known};
use serde::Deserialize;
use serde_json::{Value, json};
use shelfcraft_core::frame::{Frame, LogoSpot, Model, Var, model};
use shelfcraft_core::*;
use shelfcraft_engine::{Engine, FrameAsk, FrameJob, Phase};
use std::path::PathBuf;

pub fn list(e: &Engine) -> Res<Reply> {
    let models: Vec<Value> = Model::ALL.iter().map(|m| json!({"preset": m.code(), "settings": model(*m)})).collect();
    let mine: Vec<Value> = e.frame_presets().iter().map(|f| json!({"preset": f.name, "settings": f})).collect();
    Ok(vec![Out::Json(json!({
        "models": models,
        "user_presets": mine,
        "variables": Var::ALL.map(|v| format!("{{{}}}", v.name())),
        "units": tr("Marges, tailles, coins et ombre : en centièmes du petit côté de la photo."),
        "logos": e.logos(),
        "camera_names": e.camera_names(),
        "logo_places": LogoSpot::ALL,
    }))])
}

/// Réglage de départ et ce que l'agent y change.
fn frame(e: &Engine, preset: Option<&str>, changes: Option<Value>, texts: [Option<String>; 3]) -> Res<Frame> {
    let name = preset.unwrap_or(Model::Polaroid.code());
    let base = e.frame_preset(name).or_else(|| Model::ALL.into_iter().find(|m| m.code() == name).map(model)).ok_or_else(|| tf!("préréglage inconnu : {nom} (voir list_frame_presets)", nom = name))?;
    let mut v = serde_json::to_value(&base).map_err(|e| e.to_string())?;
    if let Some(c) = changes {
        merge(&mut v, c, "")?;
    }
    let mut f: Frame = serde_json::from_value(v).map_err(|e| tf!("arguments invalides : {e}", e = e))?;
    if let Some(l) = f.lines.iter().find_map(|l| frame::check(&l.text)) {
        return Err(l);
    }
    let [author, place, words] = texts;
    for (to, from) in [(&mut f.author, author), (&mut f.place, place), (&mut f.words, words)] {
        if let Some(t) = from {
            *to = t;
        }
    }
    Ok(f)
}

/// Un nom de champ inconnu est refusé : sinon, la faute de frappe passerait inaperçue.
fn merge(to: &mut Value, from: Value, at: &str) -> Res<()> {
    match (to, from) {
        // `ratio` et `long` changent de forme : ils se remplacent en entier.
        (Value::Object(a), Value::Object(b)) if !at.ends_with("ratio") => {
            for (k, v) in b {
                let path = if at.is_empty() { k.clone() } else { format!("{at}.{k}") };
                let old = a.get_mut(&k).ok_or_else(|| tf!("champ inconnu : {nom} (voir list_frame_presets)", nom = path))?;
                merge(old, v, &path)?;
            }
        }
        (a, b) => *a = b,
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preview {
    photo_id: PhotoId,
    preset: Option<String>,
    changes: Option<Value>,
    author: Option<String>,
    place: Option<String>,
    text: Option<String>,
    #[serde(default)]
    use_raw_exif: bool,
}

pub fn preview(e: &Engine, a: Preview) -> Res<Reply> {
    known(&e.library(), &[a.photo_id])?;
    let frame = frame(e, a.preset.as_deref(), a.changes, [a.author, a.place, a.text])?;
    let twin = e.library().raw_twin(a.photo_id);
    let (jpeg, v) = e.frame_picture(&FrameAsk { photo: a.photo_id, frame, side: 1000, borrow: a.use_raw_exif })?;
    Ok(vec![Out::Json(json!({"width": v.size.0, "height": v.size.1, "warnings": v.warnings, "raw_with_exif": twin})), Out::Jpeg(jpeg)])
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Save {
    name: String,
    preset: Option<String>,
    changes: Option<Value>,
    author: Option<String>,
    place: Option<String>,
    text: Option<String>,
    #[serde(default)]
    replace: bool,
}

pub fn save(e: &Engine, a: Save) -> Res<Reply> {
    let f = Frame { name: a.name.clone(), ..frame(e, a.preset.as_deref(), a.changes, [a.author, a.place, a.text])? };
    let old = e.frame_preset(&a.name).filter(|_| a.replace);
    e.save_frame_preset(old.as_ref().map(|o| o.name.as_str()), f)?;
    Ok(vec![Out::Json(json!({"saved": e.frame_preset(&a.name), "previous": old}))])
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Make {
    #[serde(deserialize_with = "ids")]
    photo_ids: Vec<PhotoId>,
    preset: Option<String>,
    changes: Option<Value>,
    author: Option<String>,
    place: Option<String>,
    text: Option<String>,
    folder: Option<PathBuf>,
    #[serde(default)]
    use_raw_exif: bool,
}

pub fn make(e: &Engine, a: Make) -> Res<Reply> {
    known(&e.library(), &a.photo_ids)?;
    let frame = frame(e, a.preset.as_deref(), a.changes, [a.author, a.place, a.text])?;
    let folder = a.folder.or_else(|| frame.output.folder.clone()).ok_or(tr("donne folder : ce préréglage n'a pas de dossier de sortie"))?;
    if !folder.is_absolute() {
        return Err(tr("folder doit être un chemin complet").into());
    }
    e.ask_frames(FrameJob { photos: a.photo_ids, frame, folder, borrow: a.use_raw_exif })?;
    Ok(vec![Out::Json(json!({"status": "waiting_for_user", "note": tr("L'utilisateur accepte ou refuse dans l'app : frames_status donne la réponse et l'avancement.")}))])
}

pub fn status(e: &Engine) -> Res<Reply> {
    let now = e.frame_state().map(|s| {
        let phase = match s.phase {
            Phase::Waiting => "waiting_for_user",
            Phase::Running => "running",
            Phase::Done => "done",
            Phase::Stopped => "stopped",
            Phase::Refused => "refused_by_user",
        };
        json!({"status": phase, "done": s.done, "total": s.total, "folder": s.folder, "files": s.written.iter().take(200).collect::<Vec<_>>(), "message": s.message,
            "errors": s.errors.iter().take(50).map(|(f, e)| json!({"file": f, "error": e})).collect::<Vec<_>>()})
    });
    Ok(vec![Out::Json(json!({"current": now}))])
}
