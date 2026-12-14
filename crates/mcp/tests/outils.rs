//! Le serveur MCP sur un vrai catalogue : recherche, vue, notes, annulation, et aucun outil dangereux.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::{Value, json};
use shelfcraft_core::settings::HOME_VAR;
use shelfcraft_core::platform::Neutral;
use shelfcraft_core::*;
use shelfcraft_engine::{Engine, Options};
use shelfcraft_mcp::channel::{Listener, Remote};
use shelfcraft_mcp::{Server, tools};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

/// Réponse d'un appel `tools/call` : contenus texte lus comme du JSON, images telles quelles.
fn call(s: &mut Server, name: &str, args: Value) -> Result<Vec<Value>, String> {
    let r = s.message(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}})).unwrap();
    let res = &r["result"];
    let list = res["content"].as_array().unwrap_or_else(|| panic!("{r}"));
    if res["isError"] == true {
        return Err(list[0]["text"].as_str().unwrap().into());
    }
    Ok(list.iter().map(|c| if c["type"] == "text" { serde_json::from_str(c["text"].as_str().unwrap()).unwrap() } else { c.clone() }).collect())
}

#[test]
fn par_le_canal_de_l_app() {
    let dir = std::env::temp_dir().canonicalize().unwrap().join(format!("shelfcraft-mcp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("Photos/Mer")).unwrap();
    // SAFETY: seul test de ce programme.
    unsafe { std::env::set_var(HOME_VAR, dir.join("home")) };
    let files: Vec<_> = (0..4).map(|k| dir.join(if k == 3 { "Photos/Mer" } else { "Photos" }).join(format!("IMG_{k}.jpg"))).collect();
    for (k, f) in files.iter().enumerate() {
        image::RgbImage::from_pixel(640, 400, image::Rgb([60 * k as u8, 90, 120])).save(f).unwrap();
    }
    let state = || -> Vec<(Vec<u8>, SystemTime)> { files.iter().map(|f| (std::fs::read(f).unwrap(), f.metadata().unwrap().modified().unwrap())).collect() };
    let before = state();
    let engine = Arc::new(Engine::open(Arc::new(Neutral), Options::from(&Settings::default()), || {}).map_err(|e| e.to_string()).unwrap());
    engine.add_source(&dir.join("Photos"), false).unwrap();
    let t = Instant::now();
    while engine.library().visible().filter(|p| p.ready).count() < 4 {
        assert!(t.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(20));
    }
    // Un deuxième programme ne peut pas prendre le catalogue.
    assert!(matches!(Engine::open(Arc::new(Neutral), Options::from(&Settings::default()), || {}), Err(shelfcraft_engine::OpenError::Busy)));
    let door = Listener::start(engine.clone()).unwrap();
    let mut s = Server::new(Remote.into());

    let hello = s.message(json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}})).unwrap();
    assert_eq!(hello["result"]["serverInfo"]["name"], "shelfcraft");
    let list = s.message(json!({"jsonrpc": "2.0", "id": 0, "method": "tools/list"})).unwrap();
    let names: Vec<&str> = list["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["get_library", "search_photos", "get_photos", "view_photos", "mark_photos", "save_metadata", "undo"], "aucun outil ne supprime ni ne déplace");

    let lib = &call(&mut s, "get_library", json!({})).unwrap()[0];
    assert_eq!(lib["photos"], 4);
    assert_eq!(lib["volumes"][0]["online"], true);
    let mer = lib["folders"].as_array().unwrap().iter().find(|f| f["path"].as_str().unwrap().ends_with("/Mer")).unwrap()["id"].clone();
    let found = &call(&mut s, "search_photos", json!({"folder_id": mer})).unwrap()[0];
    assert_eq!((found["total"].as_u64(), found["photos"][0]["name"].as_str()), (Some(1), Some("IMG_3.jpg")));
    let all = &call(&mut s, "search_photos", json!({"sort": "name", "limit": 3})).unwrap()[0];
    assert_eq!((all["total"].as_u64(), all["next_offset"].as_u64()), (Some(4), Some(3)));
    let ids: Vec<Value> = all["photos"].as_array().unwrap().iter().map(|p| p["id"].clone()).collect();

    let seen = call(&mut s, "view_photos", json!({"photo_ids": [ids[0]], "size": 200})).unwrap();
    assert_eq!((seen[1]["type"].as_str(), seen[1]["mimeType"].as_str()), (Some("image"), Some("image/jpeg")));

    // Plusieurs changements : une seule étape, annulable.
    let r = &call(&mut s, "mark_photos", json!({"photo_ids": [ids[0], ids[1]], "rating": 4, "flag": "pick", "color": "blue", "add_keywords": ["Lieu|Paris"], "rotate": "right"})).unwrap()[0];
    assert_eq!(r["changed"], 2);
    let full = &call(&mut s, "get_photos", json!({"photo_ids": [ids[0]]})).unwrap()[0]["photos"][0];
    assert_eq!((full["rating"].as_u64(), full["width"].as_u64(), full["color"].as_str()), (Some(4), Some(400), Some("blue")));
    let (history, done) = engine.history();
    assert!(history[done - 1].agent);
    let picked = &call(&mut s, "search_photos", json!({"rating_min": 3, "rating_max": 4, "flags": ["pick"], "colors": ["blue"], "keyword": "lieu"})).unwrap()[0];
    assert_eq!(picked["total"], 2);
    call(&mut s, "undo", json!({})).unwrap();
    let full = &call(&mut s, "get_photos", json!({"photo_ids": [ids[0]]})).unwrap()[0]["photos"][0];
    assert_eq!((full["rating"].as_u64(), full["flag"].as_str(), full["keywords"].as_array().map(Vec::len)), (Some(0), Some("none"), Some(0)));
    // Une action de l'utilisateur ne s'annule pas depuis un agent.
    engine.mark(&[ids[0].as_i64().unwrap()], &shelfcraft_engine::Change::Rating(2), false);
    assert!(call(&mut s, "undo", json!({})).is_err());

    // Demandes invalides : message clair, rien de fait.
    for (tool, args) in [
        ("mark_photos", json!({"photo_ids": [ids[0], 999_999], "rating": 5})),
        ("mark_photos", json!({"photo_ids": [ids[0]], "rating": 9})),
        ("mark_photos", json!({"photo_ids": [ids[0]]})),
        ("mark_photos", json!({"photo_ids": [ids[0]], "delete": true})),
        ("search_photos", json!({"from": "hier"})),
        ("search_photos", json!({"colors": ["rose"]})),
    ] {
        assert!(call(&mut s, tool, args.clone()).is_err(), "{tool} {args}");
    }
    assert_eq!(engine.library().get(ids[0].as_i64().unwrap()).unwrap().marks.rating, 2);
    let r = s.message(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "delete_photos", "arguments": {}}})).unwrap();
    assert!(r["error"].is_object());
    assert!(tools::call(&engine, "delete_photos", &json!({})).is_err());

    engine.save_metadata_now();
    assert_eq!(state(), before, "les photos n'ont pas changé d'un octet");
    drop(door);
    drop(engine);
    std::fs::remove_dir_all(&dir).unwrap();
}
