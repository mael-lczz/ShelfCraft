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
    assert_eq!(names, ["get_library", "get_statistics", "search_photos", "get_photos", "view_photos", "contact_sheet", "get_selection", "show_photos", "mark_photos", "list_collections", "edit_collection", "fill_collection", "delete_collection", "stack_photos", "save_metadata", "add_folder", "remove_folder", "relocate_folder", "refresh_folders", "forget_missing", "list_volumes", "read_volume", "import_photos", "import_status", "eject_volume", "list_rule_sets", "save_rule_set", "delete_rule_set", "simulate_rules", "simulate_move", "read_simulation", "apply_simulation", "simulate_rename", "rotate_files", "write_notes_to_files", "find_duplicates", "resolve_duplicates", "list_operations", "undo_operation", "list_frame_presets", "preview_frame", "save_frame_preset", "delete_frame_preset", "make_frames", "frames_status", "get_preferences", "set_preferences", "catalog_status", "back_up_catalog", "list_activity", "undo_action", "stop_action", "undo"], "liste relue à la main : tout ce qui touche aux fichiers demande un accord");
    // Un outil qui modifie quelque chose n'est jamais permis en lecture seule, et l'inverse.
    for t in list["result"]["tools"].as_array().unwrap() {
        let read = t["annotations"]["readOnlyHint"] == true;
        assert_eq!(tools::needs(t["name"].as_str().unwrap()) == Access::Read, read, "{}", t["name"]);
    }

    let lib = &call(&mut s, "get_library", json!({})).unwrap()[0];
    assert_eq!(lib["photos"], 4);
    assert_eq!(lib["volumes"][0]["online"], true);
    let mer = lib["folders"].as_array().unwrap().iter().find(|f| f["path"].as_str().unwrap().ends_with("/Mer")).unwrap()["id"].clone();
    let found = &call(&mut s, "search_photos", json!({"folder_id": mer})).unwrap()[0];
    assert_eq!((found["total"].as_u64(), found["photos"][0]["name"].as_str()), (Some(1), Some("IMG_3.jpg")));
    let all = &call(&mut s, "search_photos", json!({"sort": "name", "limit": 3})).unwrap()[0];
    assert_eq!((all["total"].as_u64(), all["next_offset"].as_u64()), (Some(4), Some(3)));
    let ids: Vec<Value> = all["photos"].as_array().unwrap().iter().map(|p| p["id"].clone()).collect();

    // Voir beaucoup de photos d'un coup, compter, et lire par adresse.
    let v = call(&mut s, "contact_sheet", json!({"photo_ids": ids, "columns": 2})).unwrap();
    assert_eq!((v[0]["rows"].clone(), v[1]["type"].as_str()), (json!([[ids[0], ids[1]], [ids[2]]]), Some("image")));
    let many: Vec<Value> = (0..31).map(|_| ids[0].clone()).collect();
    assert!(call(&mut s, "contact_sheet", json!({"photo_ids": many})).unwrap_err().contains("30"));
    assert!(call(&mut s, "view_photos", json!({"photo_ids": many})).unwrap_err().contains("12"));
    assert!(call(&mut s, "view_photos", json!({"photo_ids": many[..5], "size": 1600})).unwrap_err().contains('4'));
    let stats = &call(&mut s, "get_statistics", json!({})).unwrap()[0];
    assert_eq!((stats["photos"].as_u64(), stats["by_kind"]["jpeg"].as_u64(), stats["by_rating"]["0"].as_u64()), (Some(4), Some(4), Some(4)), "{stats}");
    let mut ask = |m: &str, p: Value| s.message(json!({"jsonrpc": "2.0", "id": 5, "method": m, "params": p})).unwrap();
    for r in ask("resources/list", json!({}))["result"]["resources"].as_array().unwrap() {
        let v = ask("resources/read", json!({"uri": r["uri"]}));
        let text = v["result"]["contents"][0]["text"].as_str().unwrap_or_else(|| panic!("{v}"));
        assert!(serde_json::from_str::<Value>(text).unwrap().is_object());
    }
    assert!(ask("resources/read", json!({"uri": "file:///etc/passwd"}))["error"].is_object());
    for p in ask("prompts/list", json!({}))["result"]["prompts"].as_array().unwrap() {
        let v = ask("prompts/get", json!({"name": p["name"], "arguments": {"client": "Mairie"}}));
        let text = v["result"]["messages"][0]["content"]["text"].as_str().unwrap_or_else(|| panic!("{v}")).to_string();
        assert!(text.lines().count() > 3 && !text.contains("{dossier}"), "{text}");
    }
    assert!(ask("prompts/get", json!({"name": "client_selection"}))["error"].is_object(), "client est obligatoire");

    // Travail de masse : simuler, chercher, proposer ; rien ne bouge sans accord.
    let sim = &call(&mut s, "simulate_rename", json!({"photo_ids": ids, "template": "Mer-{counter:2}", "first": 5})).unwrap()[0];
    assert_eq!((sim["lines"][0]["to"].as_str(), sim["nothing_moved_yet"].as_bool()), (Some("Mer-05.jpg"), Some(true)));
    assert!(call(&mut s, "simulate_rename", json!({"photo_ids": ids, "template": "{truc}"})).is_err());
    assert!(call(&mut s, "rotate_files", json!({"photo_ids": ids, "turn": "right"})).is_err(), "personne pour accepter");
    engine.can_confirm(true);
    assert_eq!(call(&mut s, "rotate_files", json!({"photo_ids": ids, "turn": "right"})).unwrap()[0]["status"], "waiting_for_user");
    engine.refuse_sort();
    call(&mut s, "find_duplicates", json!({"start": true})).unwrap();
    let t = Instant::now();
    let found = loop {
        let r = call(&mut s, "find_duplicates", json!({})).unwrap().remove(0);
        if r["status"] == "done" {
            break r;
        }
        assert!(t.elapsed() < Duration::from_secs(20), "{r}");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(found["total_groups"], 0, "{found}");
    let pair = json!([{"keep": ids[0], "remove": [ids[1]]}]);
    assert!(call(&mut s, "resolve_duplicates", json!({"groups": [{"keep": ids[0], "remove": [ids[0]]}], "action": "trash"})).is_err());
    assert_eq!(call(&mut s, "resolve_duplicates", json!({"groups": pair, "action": "trash"})).unwrap()[0]["status"], "waiting_for_user");
    engine.refuse_sort();
    engine.requests();
    engine.can_confirm(false);
    assert_eq!(call(&mut s, "resolve_duplicates", json!({"groups": pair, "action": "reject"})).unwrap()[0]["rejected"], 1);
    call(&mut s, "undo", json!({})).unwrap();
    assert_eq!(state(), before, "aucun fichier n'a changé");

    // Cadres : voir, régler, proposer ; rien ne s'écrit sans accord.
    let presets = &call(&mut s, "list_frame_presets", json!({})).unwrap()[0];
    assert_eq!(presets["models"].as_array().unwrap().len(), 6);
    let change = json!({"bottom": 30, "output": {"ratio": {"fixed": [1, 1]}, "long": 800}});
    let v = call(&mut s, "preview_frame", json!({"photo_id": ids[0], "preset": "band", "changes": change, "text": "kato"})).unwrap();
    assert_eq!((v[0]["width"].as_u64(), v[0]["height"].as_u64(), v[1]["type"].as_str()), (Some(800), Some(800), Some("image")));
    assert!(call(&mut s, "preview_frame", json!({"photo_id": ids[0], "changes": {"botom": 3}})).unwrap_err().contains("botom"));
    assert!(call(&mut s, "preview_frame", json!({"photo_id": ids[0], "preset": "absent"})).is_err());
    call(&mut s, "save_frame_preset", json!({"name": "Site", "changes": change, "author": "kato"})).unwrap();
    assert!(call(&mut s, "save_frame_preset", json!({"name": "Site"})).is_err(), "un nom pris n'est pas remplacé sans le dire");
    assert_eq!(engine.frame_preset("Site").unwrap().author, "kato");
    let out = dir.join("Cadres");
    assert!(call(&mut s, "make_frames", json!({"photo_ids": ids, "preset": "Site"})).unwrap_err().contains("folder"));
    assert!(call(&mut s, "make_frames", json!({"photo_ids": ids, "preset": "Site", "folder": out})).is_err(), "personne pour accepter");
    engine.can_confirm(true);
    assert_eq!(call(&mut s, "make_frames", json!({"photo_ids": ids, "preset": "Site", "folder": out})).unwrap()[0]["status"], "waiting_for_user");
    assert_eq!(call(&mut s, "frames_status", json!({})).unwrap()[0]["current"]["status"], "waiting_for_user");
    assert!(!out.exists());
    engine.refuse_frames();
    engine.requests();
    engine.can_confirm(false);
    assert_eq!(call(&mut s, "frames_status", json!({})).unwrap()[0]["current"]["status"], "refused_by_user");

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
    assert!(tools::call(&engine, &Default::default(), "delete_photos", &json!({})).is_err());

    // Collections, recherche partout et piles.
    let id = |v: &Value| v["id"].as_i64().unwrap();
    let set = id(&call(&mut s, "edit_collection", json!({"name": "2026", "kind": "set"})).unwrap()[0]);
    let album = id(&call(&mut s, "edit_collection", json!({"name": "À imprimer", "parent_id": set})).unwrap()[0]);
    let r = &call(&mut s, "fill_collection", json!({"collection_id": album, "photo_ids": [ids[0], ids[1]]})).unwrap()[0];
    assert_eq!((r["changed"].as_u64(), r["photos"].as_u64()), (Some(2), Some(2)));
    let smart = &call(&mut s, "edit_collection", json!({"name": "Deux", "criteria": {"rating_min": 2, "rating_max": 2}})).unwrap()[0];
    assert_eq!((smart["kind"].as_str(), smart["photos"].as_u64(), smart["criteria"]["rating_min"].as_u64()), (Some("smart"), Some(1), Some(2)));
    let r = &call(&mut s, "edit_collection", json!({"collection_id": id(smart), "criteria": {"query": "img"}})).unwrap()[0];
    assert_eq!((r["photos"].as_u64(), r["name"].as_str()), (Some(4), Some("Deux")));
    let list = &call(&mut s, "list_collections", json!({})).unwrap()[0];
    assert_eq!(list["collections"].as_array().unwrap().len(), 4);
    let total = |s: &mut Server, a: Value| call(s, "search_photos", a).unwrap()[0]["total"].as_u64().unwrap();
    assert_eq!(total(&mut s, json!({"collection_id": set})), 2);
    assert_eq!(total(&mut s, json!({"query": "imprimer"})), 2);
    assert_eq!(total(&mut s, json!({"query": "img_3 mer"})), 1);
    let full = &call(&mut s, "get_photos", json!({"photo_ids": [ids[0]]})).unwrap()[0]["photos"][0];
    assert_eq!(full["collections"].as_array().map(Vec::len), Some(1), "{full}");
    let r = &call(&mut s, "stack_photos", json!({"photo_ids": [ids[1], ids[0]], "action": "stack"})).unwrap()[0];
    assert_eq!(r["photos"][0]["stack"]["photo_ids"], json!([ids[1], ids[0]]));
    call(&mut s, "stack_photos", json!({"photo_ids": [ids[0]], "action": "cover"})).unwrap();
    call(&mut s, "stack_photos", json!({"photo_ids": [ids[0]], "action": "unstack"})).unwrap();
    for (tool, args) in [
        ("stack_photos", json!({"photo_ids": [ids[0]], "action": "unstack"})),
        ("stack_photos", json!({"photo_ids": [ids[0], ids[1]], "action": "pile"})),
        ("fill_collection", json!({"collection_id": id(smart), "photo_ids": [ids[0]]})),
        ("fill_collection", json!({"collection_id": 999, "photo_ids": [ids[0]]})),
        ("edit_collection", json!({"name": " "})),
        ("edit_collection", json!({"name": "x", "kind": "album", "criteria": {"rating_min": 1}})),
        ("edit_collection", json!({"collection_id": set, "parent_id": set})),
        ("search_photos", json!({"collection_id": 999})),
        ("delete_collection", json!({"collection_id": album})),
    ] {
        assert!(call(&mut s, tool, args.clone()).is_err(), "{tool} {args}");
    }
    // Supprimer attend l'accord : la demande seule ne fait rien.
    engine.can_confirm(true);
    let r = &call(&mut s, "delete_collection", json!({"collection_id": album})).unwrap()[0];
    assert_eq!(r["status"], "waiting_for_user");
    assert!(engine.library().collection(album).is_some());
    assert_eq!(engine.requests().len(), 1);
    engine.can_confirm(false);

    // Import : l'agent propose, l'utilisateur décide.
    let (card, dest) = (dir.join("Carte"), dir.join("Photos/Import"));
    std::fs::create_dir_all(&card).unwrap();
    std::fs::create_dir_all(&dest).unwrap();
    for k in 0..3u8 {
        image::RgbImage::from_pixel(320, 200, image::Rgb([k, 200, 9])).save(card.join(format!("N{k}.jpg"))).unwrap();
    }
    let r = &call(&mut s, "read_volume", json!({"path": card, "limit": 2})).unwrap()[0];
    assert_eq!((r["photos"].as_u64(), r["new_photos"].as_u64(), r["next_offset"].as_u64(), r["days"].as_array().map(Vec::len)), (Some(3), Some(3), Some(2), Some(1)));
    assert!(call(&mut s, "list_volumes", json!({})).unwrap()[0]["volumes"].is_array());
    let want = json!({"path": card, "destination": dest, "rename": "{project}-{counter:2}", "project": "Mer", "keywords": ["agent"], "names": ["N0.jpg", "N2.jpg"]});
    assert!(call(&mut s, "import_photos", want.clone()).is_err(), "sans interface, personne ne peut donner son accord");
    engine.can_confirm(true);
    for bad in [json!({"path": card, "destination": "Photos"}), json!({"path": card}), json!({"destination": dest}), json!({"path": card, "destination": dest, "rename": "{x}"}), json!({"path": card, "destination": dest, "days": ["1999-01-01"]})] {
        assert!(call(&mut s, "import_photos", bad.clone()).is_err(), "{bad}");
    }
    let status = |s: &mut Server| call(s, "import_status", json!({})).unwrap()[0].clone();
    let r = &call(&mut s, "import_photos", want.clone()).unwrap()[0];
    assert_eq!((r["status"].as_str(), r["photos"].as_u64(), r["first_names"][0].as_str()), (Some("waiting_for_user"), Some(2), Some("Mer-01")));
    assert!(call(&mut s, "import_photos", want.clone()).is_err(), "une demande à la fois");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(std::fs::read_dir(&dest).unwrap().count(), 0, "rien sans accord");
    assert!(engine.import_asked().is_some());
    engine.refuse_import();
    assert_eq!(status(&mut s)["current"]["status"], "refused_by_user");
    call(&mut s, "import_photos", want).unwrap();
    engine.start_import(engine.import_asked().unwrap()).unwrap();
    while status(&mut s)["current"]["status"] == "running" {
        assert!(t.elapsed() < Duration::from_secs(40));
        std::thread::sleep(Duration::from_millis(20));
    }
    let st = status(&mut s);
    assert_eq!((st["current"]["status"].as_str(), st["current"]["photos_done"].as_u64(), st["history"][0]["by_agent"].as_bool()), (Some("done"), Some(2), Some(true)), "{st}");
    assert!(dest.join("Mer-01.jpg").exists() && dest.join("Mer-02.jpg").exists());
    let found = &call(&mut s, "search_photos", json!({"import_id": st["current"]["import_id"]})).unwrap()[0];
    assert_eq!(found["total"], 2);
    assert_eq!(call(&mut s, "read_volume", json!({"path": card})).unwrap()[0]["new_photos"], 1);

    // Rangement : simuler ne touche à rien, appliquer attend l'accord, annuler aussi.
    let set = json!({"name": "Agent", "rule": [{"if": [{"field": "name", "is": "contains", "value": "Mer"}], "then": {"do": "move", "disk_id": "root", "disk": "/", "folder": format!("{}/{{year}}", dest.display())}}]});
    call(&mut s, "save_rule_set", json!({"rule_set": set})).unwrap();
    assert!(call(&mut s, "save_rule_set", json!({"rule_set": set})).is_err(), "le nom est pris");
    assert_eq!(call(&mut s, "save_rule_set", json!({"rule_set": set, "replaces": "agent"})).unwrap()[0]["previous"]["name"], "Agent");
    let broken = json!({"name": "x", "rule": [{"if": [{"field": "iso", "is": "min", "value": "beaucoup"}], "then": {"do": "color", "color": "red"}}]});
    assert!(call(&mut s, "save_rule_set", json!({"rule_set": broken})).is_err());
    assert_eq!(call(&mut s, "list_rule_sets", json!({})).unwrap()[0]["rule_sets"].as_array().unwrap().len(), 1);
    assert!(call(&mut s, "simulate_rules", json!({"name": "Agent"})).is_err(), "sur quelles photos ?");
    while engine.library().visible().any(|p| !p.ready) || engine.progress().is_some() {
        assert!(t.elapsed() < Duration::from_secs(40));
        std::thread::sleep(Duration::from_millis(20));
    }
    engine.save_metadata_now();
    let sim = call(&mut s, "simulate_rules", json!({"name": "Agent", "import_id": st["current"]["import_id"]})).unwrap()[0].clone();
    assert_eq!((sim["totals"]["files_to_move"].as_u64(), sim["lines"][0]["status"].as_str()), (Some(4), Some("ready")), "photos et XMP : {sim}");
    let one = call(&mut s, "simulate_move", json!({"moves": [{"photo_ids": [found["photos"][0]["id"]], "folder": dir.join("Photos/Choix")}]})).unwrap()[0].clone();
    assert!(call(&mut s, "apply_simulation", json!({"simulation_id": sim["simulation_id"]})).is_err(), "remplacée par la suivante");
    assert_eq!(call(&mut s, "read_simulation", json!({"simulation_id": one["simulation_id"], "status": "ready"})).unwrap()[0]["lines"].as_array().unwrap().len(), 1);
    let journal = |s: &mut Server| call(s, "list_operations", json!({})).unwrap()[0].clone();
    let apply = json!({"simulation_id": one["simulation_id"]});
    assert_eq!(call(&mut s, "apply_simulation", apply.clone()).unwrap()[0]["status"], "waiting_for_user");
    assert!(call(&mut s, "apply_simulation", apply.clone()).is_err(), "une demande à la fois");
    std::thread::sleep(Duration::from_millis(200));
    assert!(!dir.join("Photos/Choix").exists(), "rien sans accord");
    engine.requests();
    engine.refuse_sort();
    assert_eq!(journal(&mut s)["current"]["status"], "refused_by_user");
    call(&mut s, "apply_simulation", apply).unwrap();
    let Some(shelfcraft_engine::Request::Sort(ok)) = engine.requests().pop() else { panic!("la demande arrive à l'app") };
    let wait = |s: &mut Server| {
        while journal(s)["current"]["status"] == "running" {
            assert!(t.elapsed() < Duration::from_secs(60));
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let op = engine.apply_sort(ok, true).unwrap();
    wait(&mut s);
    let j = journal(&mut s);
    assert_eq!((j["current"]["status"].as_str(), j["history"][0]["by_agent"].as_bool()), (Some("done"), Some(true)), "{j}");
    assert!(dir.join("Photos/Choix").join(found["photos"][0]["name"].as_str().unwrap()).exists());
    assert!(call(&mut s, "undo", json!({})).unwrap_err().contains("undo_operation"));
    call(&mut s, "undo_operation", json!({"operation_id": op})).unwrap();
    assert!(matches!(engine.requests()[..], [shelfcraft_engine::Request::UndoOperation(id)] if id == op));
    engine.undo_operation(op, true).unwrap();
    wait(&mut s);
    assert!(!dir.join("Photos/Choix").exists() && dest.join("Mer-01.jpg").exists());

    droits_et_activite(&mut s, &engine, &ids, &dir);
    engine.save_metadata_now();
    assert_eq!(state(), before, "les photos n'ont pas changé d'un octet");
    drop(door);
    drop(engine);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Niveaux de permission, journal d'activité, annulation d'une action au milieu des autres.
fn droits_et_activite(s: &mut Server, engine: &Arc<Engine>, ids: &[Value], dir: &std::path::Path) {
    let level = |a: Access| engine.configure(Options { access: a, ..Options::from(&Settings::default()) });
    let rating = |k: usize| engine.library().get(ids[k].as_i64().unwrap()).unwrap().marks.rating;
    s.message(json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"clientInfo": {"name": "claude-code"}}})).unwrap();
    engine.can_confirm(true);
    level(Access::Read);
    let before = engine.acts().len();
    for (t, a) in [("mark_photos", json!({"photo_ids": [ids[0]], "rating": 1})), ("rotate_files", json!({"photo_ids": [ids[0]], "turn": "left"})), ("undo", json!({}))] {
        assert!(call(s, t, a).unwrap_err().starts_with("permission_denied"), "{t}");
    }
    call(s, "search_photos", json!({})).unwrap();
    assert_eq!(engine.acts().len(), before, "un refus et une lecture ne s'inscrivent pas");
    level(Access::Marks);
    let pair = json!([{"keep": ids[0], "remove": [ids[1]]}]);
    for (t, a) in [("rotate_files", json!({"photo_ids": [ids[0]], "turn": "left"})), ("resolve_duplicates", json!({"groups": pair, "action": "trash"})), ("make_frames", json!({"photo_ids": [ids[0]], "folder": dir}))] {
        assert!(call(s, t, a).unwrap_err().contains("permission_denied"), "{t}");
    }
    let first = rating(0);
    call(s, "mark_photos", json!({"photo_ids": [ids[0], ids[1]], "rating": 5})).unwrap();
    call(s, "mark_photos", json!({"photo_ids": [ids[0]], "add_keywords": ["après"]})).unwrap();
    engine.mark(&[ids[1].as_i64().unwrap()], &shelfcraft_engine::Change::Rating(3), false);
    let list = call(s, "list_activity", json!({"mine": true, "limit": 2})).unwrap().remove(0);
    let act = &list["actions"][1];
    assert_eq!((act["agent"].as_str(), act["photos"].as_u64(), act["can_undo"].as_str(), act["tool"].as_str()), (Some("Claude Code"), Some(2), Some("yes"), Some("mark_photos")), "{list}");
    // L'avant-dernière action s'annule seule : la suivante et la note de l'utilisateur restent.
    let undo = json!({"action_id": act["action_id"]});
    call(s, "undo_action", undo.clone()).unwrap();
    assert_eq!((rating(0), rating(1)), (first, 3));
    assert!(engine.library().get(ids[0].as_i64().unwrap()).unwrap().marks.keywords.contains(&"après".to_string()));
    assert!(call(s, "undo_action", undo.clone()).is_err(), "déjà annulée");
    engine.undo();
    assert_eq!(rating(0), 5, "annuler une annulation la défait");
    call(s, "undo_action", undo).unwrap();
    // Un album où l'on a ajouté des photos depuis ne disparaît pas sans le dire.
    let album = call(s, "edit_collection", json!({"name": "Provisoire"})).unwrap()[0]["id"].clone();
    let made = engine.acts().last().unwrap().id;
    call(s, "fill_collection", json!({"collection_id": album, "photo_ids": [ids[2]]})).unwrap();
    let filled = engine.acts().last().unwrap().id;
    assert!(call(s, "undo_action", json!({"action_id": made})).is_err());
    call(s, "undo_action", json!({"action_id": filled})).unwrap();
    call(s, "undo_action", json!({"action_id": made})).unwrap();
    assert!(engine.library().collection(album.as_i64().unwrap()).is_none());
    // Demandes simples : rien sans accord, et la réponse se lit dans l'activité.
    let other = dir.join("Autre");
    std::fs::create_dir_all(&other).unwrap();
    call(s, "add_folder", json!({"path": other})).unwrap();
    let status = |s: &mut Server| call(s, "list_activity", json!({"limit": 1})).unwrap()[0]["actions"][0]["status"].as_str().unwrap().to_string();
    assert_eq!(status(s), "waiting_for_user");
    let (r, a) = engine.asked().pop().unwrap();
    engine.settle(a, ActState::Refused);
    assert_eq!(status(s), "refused_by_user");
    assert_eq!(engine.library().sources.iter().filter(|s| s.active).count(), 1);
    engine.accept(&r, a).unwrap();
    assert_eq!((status(s).as_str(), engine.library().sources.iter().filter(|s| s.active).count()), ("done", 2));
    assert!(call(s, "forget_missing", json!({"photo_ids": [ids[0]]})).is_err(), "elle n'est pas manquante");
    assert!(call(s, "write_notes_to_files", json!({"photo_ids": [ids[0]]})).unwrap_err().contains("permission_denied"));
    level(Access::Full);
    assert!(call(s, "write_notes_to_files", json!({"photo_ids": [ids[0]]})).is_err(), "aucun type activé");
    assert!(call(s, "set_preferences", json!({"agent_access": "full"})).is_err(), "un agent ne change pas ses droits");
    assert_eq!(call(s, "get_preferences", json!({})).unwrap()[0]["agent_access"], "full");
    call(s, "back_up_catalog", json!({})).unwrap();
    let t = Instant::now();
    let c = loop {
        let c = call(s, "catalog_status", json!({})).unwrap().remove(0);
        if c["busy"] == false {
            break c;
        }
        assert!(t.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!((c["backups"].as_array().map(Vec::len), c["last_backup_error"].is_null()), (Some(1), true), "{c}");
    // Le journal survit à la fermeture : il est dans le catalogue.
    engine.flush();
    engine.can_confirm(false);
}
