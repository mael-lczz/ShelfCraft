//! Protocole MCP sur l'entrée et la sortie standard : JSON-RPC 2.0, un message par ligne.
//!
//! Adapté de VectorCraft, `crates/mcp/src/server.rs` (© les auteurs de VectorCraft, MIT OR
//! Apache-2.0) : enveloppe JSON-RPC, lecture bornée des lignes, isolement des paniques.

use crate::guide;
use crate::tools::{self, Content, Reply};
use base64::Engine;
use serde_json::{Value, json};
use shelfcraft_core::{tf, tr};
use shelfcraft_engine::Who;
use std::io::{BufRead, Write};

const VERSIONS: [&str; 4] = ["2025-06-18", "2025-11-25", "2025-03-26", "2024-11-05"];
const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const INTERNAL: i64 = -32603;
const NO_RESOURCE: i64 = -32002;
/// Une image jointe en base64 doit tenir dans une ligne.
pub const MAX_LINE: usize = 96 << 20;

fn instructions() -> &'static str {
    tr("ShelfCraft est une bibliothèque de photos : elle indexe des dossiers sur place, et ne déplace, ne renomme, ne modifie ou ne met à la Corbeille une photo qu'avec l'accord de l'utilisateur. \
Les outils agissent dans l'app ouverte, sous les yeux de l'utilisateur ; elle s'ouvre au premier appel. \
Démarche conseillée : get_library pour les disques, les dossiers et les valeurs possibles des filtres ; search_photos pour trouver des photos ; view_photos pour les voir en basse définition ; get_photos pour toutes leurs métadonnées. \
mark_photos pose une note (0 à 5), un drapeau, une couleur, des mots-clés ou une rotation : rien n'est écrit dans la photo, seulement dans le catalogue et dans le fichier .xmp à côté. Chaque appel est une étape de l'historique, que l'utilisateur annule avec ⌘Z et toi avec undo. \
Une photo se désigne par son id, stable. Les mots-clés hiérarchiques s'écrivent « Lieu|Paris ». \
Un disque débranché (online: false) garde ses vignettes et ses métadonnées. \
Pour organiser : list_collections, edit_collection (album, ensemble ou collection dynamique), fill_collection et stack_photos ; delete_collection attend l'accord de l'utilisateur. \
Pour ranger les fichiers : simulate_rules (jeux de list_rule_sets et save_rule_set) ou simulate_move (choix photo par photo), read_simulation, puis apply_simulation, que l'utilisateur accepte ou refuse dans l'app ; list_operations donne la réponse, undo_operation propose de tout remettre à sa place. \
Pour renommer : simulate_rename puis apply_simulation. Pour redresser des photos dans leurs fichiers : rotate_files. Pour les doublons : find_duplicates, view_photos en cas de doute, puis resolve_duplicates. \
Pour encadrer des photos (marge et réglages de prise de vue) : list_frame_presets, preview_frame pour voir le résultat, puis make_frames, que l'utilisateur accepte ou refuse dans l'app. \
Pour importer : list_volumes, read_volume, puis import_photos, que l'utilisateur accepte ou refuse dans l'app ; import_status donne la réponse et l'avancement. \
Pour choisir à l'œil parmi beaucoup de photos : contact_sheet, puis view_photos pour les finalistes ; get_selection dit ce que l'utilisateur a sélectionné, show_photos lui montre un choix. \
list_activity donne ce que tu as fait et la réponse de l'utilisateur à tes demandes ; undo_action annule une action précise, stop_action en arrête une en cours. \
Une erreur « permission_denied » vient d'un choix de l'utilisateur : dis-le-lui, sans chercher un autre chemin. Les longues listes se lisent par pages (offset, next_offset). \
Ne change que ce que l'utilisateur demande.")
}

/// Exécute un appel d'outil.
pub type Caller = Box<dyn FnMut(&Who, &str, &Value) -> Result<Reply, String>>;

pub struct Server {
    call: Caller,
    /// L'agent au bout du fil.
    who: Who,
}

/// Nom à montrer à l'utilisateur. C'est l'agent qui le donne : il est seulement nettoyé.
fn agent_name(info: &Value) -> String {
    let raw = info["title"].as_str().or_else(|| info["name"].as_str()).unwrap_or_default();
    let clean: String = raw.chars().filter(|c| !c.is_control()).take(40).collect();
    match clean.trim() {
        "" => tr("Agent").into(),
        "claude-ai" => "Claude".into(),
        "claude-code" => "Claude Code".into(),
        "codex-mcp-client" => "Codex".into(),
        n => n.into(),
    }
}

fn session() -> String {
    let mut raw = [0u8; 12];
    // Sans hasard disponible, le numéro du programme distingue encore deux connexions.
    if getrandom::fill(&mut raw).is_err() {
        raw[..4].copy_from_slice(&std::process::id().to_le_bytes());
    }
    base64::engine::general_purpose::STANDARD.encode(raw)
}

fn response(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}
fn error(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message.into()}})
}

/// Lit une ligne dans `buf`, sans garder plus de `MAX_LINE` + 1 octets ; `false` en fin de flux.
pub fn read_line(r: &mut impl BufRead, buf: &mut Vec<u8>) -> std::io::Result<bool> {
    buf.clear();
    let mut any = false;
    loop {
        let chunk = r.fill_buf()?;
        if chunk.is_empty() {
            return Ok(any);
        }
        any = true;
        let end = chunk.iter().position(|b| *b == b'\n');
        let n = end.unwrap_or(chunk.len());
        let room = (MAX_LINE + 1).saturating_sub(buf.len());
        buf.extend_from_slice(&chunk[..n.min(room)]);
        r.consume(n + end.is_some() as usize);
        if end.is_some() {
            return Ok(true);
        }
    }
}

/// Exécute `f` ; une panique (donc un bug) devient une erreur, le programme continue.
pub fn guard<T>(f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| Err(tr("erreur interne de ShelfCraft").into()))
}

impl Server {
    pub fn new(call: Caller) -> Self {
        Server { call, who: Who { name: tr("Agent").into(), session: session() } }
    }

    pub fn serve(&mut self, mut input: impl BufRead, mut output: impl Write) -> std::io::Result<()> {
        let mut buf = Vec::new();
        while read_line(&mut input, &mut buf)? {
            if buf.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            let reply = if buf.len() > MAX_LINE {
                Some(error(Value::Null, INVALID_REQUEST, tr("message trop long")))
            } else {
                match serde_json::from_slice(&buf) {
                    Ok(v) => self.message(v),
                    Err(e) => Some(error(Value::Null, PARSE_ERROR, e.to_string())),
                }
            };
            if let Some(r) = reply {
                writeln!(output, "{r}")?;
                output.flush()?;
            }
        }
        Ok(())
    }

    /// Les lots ne font plus partie du protocole, mais d'anciens clients en envoient.
    pub fn message(&mut self, v: Value) -> Option<Value> {
        match v {
            Value::Array(list) if list.is_empty() || list.len() > 64 => Some(error(Value::Null, INVALID_REQUEST, tr("lot vide ou trop long"))),
            Value::Array(list) => {
                let out: Vec<Value> = list.into_iter().filter_map(|m| self.handle(m)).collect();
                (!out.is_empty()).then_some(Value::Array(out))
            }
            m => self.handle(m),
        }
    }

    fn handle(&mut self, msg: Value) -> Option<Value> {
        let Some(o) = msg.as_object() else { return Some(error(Value::Null, INVALID_REQUEST, tr("objet attendu"))) };
        let id = o.get("id").cloned();
        let Some(method) = o.get("method").and_then(Value::as_str) else {
            // Réponse à une requête du serveur (il n'en envoie pas).
            if o.contains_key("result") || o.contains_key("error") {
                return None;
            }
            return Some(error(id.unwrap_or(Value::Null), INVALID_REQUEST, tr("« method » manquant")));
        };
        // Notification : rien à faire, rien à répondre.
        let id = id?;
        if o.get("jsonrpc").and_then(Value::as_str) != Some("2.0") || !(id.is_string() || id.is_number()) {
            return Some(error(Value::Null, INVALID_REQUEST, tr("requête JSON-RPC 2.0 attendue")));
        }
        let params = o.get("params").unwrap_or(&Value::Null);
        Some(match self.request(method, params) {
            Ok(r) => response(id, r),
            Err((code, m)) => error(id, code, m),
        })
    }

    fn request(&mut self, method: &str, params: &Value) -> Result<Value, (i64, String)> {
        match method {
            "initialize" => {
                self.who.name = agent_name(&params["clientInfo"]);
                let asked = params["protocolVersion"].as_str().unwrap_or_default();
                let version = VERSIONS.into_iter().find(|v| *v == asked).unwrap_or(VERSIONS[0]);
                Ok(json!({
                    "protocolVersion": version,
                    "capabilities": {"tools": {}, "resources": {}, "prompts": {}},
                    "serverInfo": {"name": "shelfcraft", "title": "ShelfCraft", "version": env!("CARGO_PKG_VERSION")},
                    "instructions": instructions(),
                }))
            }
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({"tools": tools::definitions()})),
            "tools/call" => {
                let name = params["name"].as_str().ok_or((INVALID_PARAMS, tr("« name » manquant").to_string()))?;
                let defs = tools::definitions();
                if !defs.as_array().is_some_and(|d| d.iter().any(|t| t["name"] == name)) {
                    return Err((INVALID_PARAMS, tf!("Outil inconnu : {nom}", nom = name)));
                }
                let args = match &params["arguments"] {
                    Value::Null => json!({}),
                    v @ Value::Object(_) => v.clone(),
                    _ => return Err((INVALID_PARAMS, tr("« arguments » doit être un objet").into())),
                };
                Ok(match guard(|| (self.call)(&self.who, name, &args)) {
                    Ok(reply) => json!({"content": reply.iter().map(content).collect::<Vec<_>>(), "isError": false}),
                    Err(e) => json!({"content": [{"type": "text", "text": e}], "isError": true}),
                })
            }
            "resources/list" => Ok(json!({"resources": guide::resources()})),
            "resources/templates/list" => Ok(json!({"resourceTemplates": []})),
            "resources/read" => {
                let uri = params["uri"].as_str().ok_or((INVALID_PARAMS, tr("« uri » manquant").to_string()))?;
                let tool = guide::tool_of(uri).ok_or_else(|| (NO_RESOURCE, tf!("ressource inconnue : {nom}", nom = uri)))?;
                let reply = guard(|| (self.call)(&self.who, tool, &json!({}))).map_err(|e| (INTERNAL, e))?;
                let text = reply.iter().find_map(|c| if let Content::Json(v) = c { Some(v.to_string()) } else { None }).unwrap_or_default();
                Ok(json!({"contents": [{"uri": uri, "mimeType": "application/json", "text": text}]}))
            }
            "prompts/list" => Ok(json!({"prompts": guide::prompts()})),
            "prompts/get" => guide::prompt(params["name"].as_str().unwrap_or_default(), &params["arguments"]).map_err(|e| (INVALID_PARAMS, e)),
            _ => Err((METHOD_NOT_FOUND, tf!("méthode inconnue : {nom}", nom = method))),
        }
    }
}

fn content(c: &Content) -> Value {
    match c {
        Content::Json(v) => json!({"type": "text", "text": v.to_string()}),
        Content::Jpeg(b) => json!({"type": "image", "mimeType": "image/jpeg", "data": base64::engine::general_purpose::STANDARD.encode(b)}),
    }
}
