//! Les outils : définitions et exécution sur le moteur. Aucun n'efface une photo. Toute opération sur
//! les fichiers, son annulation, un import et la suppression d'une collection attendent l'accord de l'utilisateur
//! dans l'app.

use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};
use shelfcraft_core::*;
use shelfcraft_engine::{Change, Engine, Library, Who};

#[derive(Clone, Debug)]
pub enum Content {
    Json(Value),
    Jpeg(Vec<u8>),
}

pub type Reply = Vec<Content>;
pub type Res<T> = Result<T, String>;

/// Photos renvoyées par une recherche ou une lecture, au plus.
pub const MAX_FOUND: usize = 500;
/// Aperçus par appel ; au-delà de `LARGE` pixels, quatre seulement.
const MAX_VIEW: usize = 12;
const LARGE: u32 = 1024;
/// Vignettes d'une planche.
const MAX_SHEET: usize = 30;
/// Dossiers et mots-clés de `get_library`, au plus.
const MAX_LIST: usize = 500;

// --- Définitions ---------------------------------------------------------------------------------

fn tool(name: &str, title: &str, read_only: bool, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "name": name,
        "title": title,
        "description": description,
        "inputSchema": {"type": "object", "properties": properties, "required": required, "additionalProperties": false},
        "annotations": {"title": title, "readOnlyHint": read_only, "destructiveHint": false, "openWorldHint": false},
    })
}

/// Droit nécessaire à un outil. Un outil absent de cette liste demande tous les droits.
pub fn needs(name: &str) -> Access {
    match name {
        "get_library" | "get_statistics" | "search_photos" | "get_photos" | "view_photos" | "contact_sheet" | "get_selection" | "list_collections" | "list_volumes" | "read_volume" | "import_status" | "list_rule_sets" | "simulate_rules" | "simulate_move" | "simulate_rename" | "read_simulation"
        | "find_duplicates" | "list_operations" | "list_frame_presets" | "preview_frame" | "frames_status" | "get_preferences" | "list_activity" | "catalog_status" => Access::Read,
        "mark_photos" | "edit_collection" | "fill_collection" | "delete_collection" | "stack_photos" | "save_metadata" | "save_rule_set" | "delete_rule_set" | "save_frame_preset" | "delete_frame_preset" | "show_photos" | "add_folder" | "remove_folder" | "relocate_folder" | "refresh_folders" | "forget_missing"
        | "set_preferences" | "back_up_catalog" | "undo" | "undo_action" | "stop_action" => Access::Marks,
        // Rejeter des doublons n'est qu'un drapeau : `files::resolve` vérifie la Corbeille.
        "resolve_duplicates" => Access::Marks,
        _ => Access::Full,
    }
}

/// Refus lisible par un agent.
pub fn allow(e: &Engine, need: Access) -> Res<()> {
    if e.access() >= need {
        return Ok(());
    }
    Err(format!(
        "permission_denied: {}",
        match need {
            Access::Full => tr("l'utilisateur ne permet pas aux agents d'agir sur les fichiers. Il peut changer cela dans ShelfCraft : Préférences › Agents IA. N'essaie pas de contourner ce choix."),
            _ => tr("l'utilisateur a limité les agents à la lecture. Il peut changer cela dans ShelfCraft : Préférences › Agents IA. N'essaie pas de contourner ce choix."),
        }
    ))
}

/// Peut faire disparaître un fichier, même si l'utilisateur doit accepter.
fn danger(mut t: Value) -> Value {
    t["annotations"]["destructiveHint"] = json!(true);
    t
}

const FLAGS: [(&str, Flag); 3] = [("pick", Flag::Pick), ("reject", Flag::Reject), ("none", Flag::None)];
const COLORS: [(&str, Option<Label>); 6] = [("red", Some(Label::Red)), ("yellow", Some(Label::Yellow)), ("green", Some(Label::Green)), ("blue", Some(Label::Blue)), ("purple", Some(Label::Purple)), ("none", None)];

pub fn definitions() -> Value {
    let s = |d: &str| json!({"type": "string", "description": d});
    let int = |d: &str| json!({"type": "integer", "description": d});
    let words = |d: &str| json!({"type": "array", "items": {"type": "string"}, "description": d});
    let ids = json!({"type": "array", "items": {"type": "integer"}, "minItems": 1, "description": tr("Identifiants des photos (id de search_photos).")});
    let flags: Vec<&str> = FLAGS.iter().map(|f| f.0).collect();
    let colors: Vec<&str> = COLORS.iter().map(|f| f.0).collect();
    let kinds: Vec<&str> = KINDS.iter().map(|k| k.code()).collect();
    let rating = |d: &str| json!({"type": "integer", "minimum": 0, "maximum": 5, "description": d});
    let criteria = json!({
        "rating_min": rating(tr("Note minimale, en étoiles.")),
        "rating_max": rating(tr("Note maximale, en étoiles.")),
        "flags": {"type": "array", "items": {"type": "string", "enum": flags}, "description": tr("pick : retenue, reject : rejetée, none : sans drapeau.")},
        "colors": {"type": "array", "items": {"type": "string", "enum": colors}, "description": tr("Couleurs acceptées.")},
        "kinds": {"type": "array", "items": {"type": "string", "enum": kinds}, "description": tr("Types de fichier acceptés.")},
        "camera": s(tr("Boîtier, nom exact de get_library.")),
        "lens": s(tr("Objectif, nom exact de get_library.")),
        "from": s(tr("Prise de vue à partir de ce jour, AAAA-MM-JJ.")),
        "to": s(tr("Prise de vue jusqu'à ce jour compris, AAAA-MM-JJ.")),
        "keyword": s(tr("Mot-clé, avec ceux qu'il contient : « Lieu » trouve « Lieu|Paris ».")),
        "name": s(tr("Texte contenu dans le nom du fichier.")),
        "query": s(tr("Mots cherchés partout : nom, mots-clés, boîtier, objectif, dossier, collection. Tous doivent y être.")),
    });
    let change = json!({"type": "object", "description": tr("Réglages à changer, avec les noms de champs de list_frame_presets : {\"bottom\": 30, \"output\": {\"ratio\": {\"fixed\": [4, 5]}}}. La liste lines est remplacée en entier.")});
    let mut search = json!({
        "folder_id": int(tr("Dossier, sous-dossiers compris (id de get_library).")),
        "volume_id": s(tr("Disque (id de get_library).")),
        "import_id": int(tr("Photos de cet import (id de import_status).")),
        "missing": {"type": "boolean", "description": tr("Seulement les photos dont le fichier est introuvable.")},
        "collection_id": int(tr("Photos de cette collection (id de list_collections).")),
        "sort": {"type": "string", "enum": ["taken", "name", "rating", "added"], "description": tr("Tri ; par date de prise de vue si absent.")},
        "descending": {"type": "boolean", "description": tr("Tri décroissant.")},
        "offset": int(tr("Photos à sauter, pour lire la suite.")),
        "limit": int(tr("Photos à renvoyer, 100 si absent, 500 au plus.")),
    });
    if let (Some(a), Value::Object(b)) = (search.as_object_mut(), criteria.clone()) {
        a.extend(b);
    }
    json!([
        tool("get_library", tr("Voir la bibliothèque"), true, tr("Disques (branchés ou non), dossiers avec leur nombre de photos, boîtiers, objectifs, mots-clés et période couverte."), json!({}), &[]),
        tool("get_statistics", tr("Voir les statistiques"), true, tr("Nombre de photos par boîtier, objectif, année, mois, note, drapeau, couleur, type et disque, et place occupée."), json!({}), &[]),
        tool("search_photos", tr("Chercher des photos"), true, tr("Photos qui remplissent tous les critères donnés, avec leurs notes et l'essentiel de la prise de vue. Sans critère : toute la bibliothèque."), search, &[]),
        tool("get_photos", tr("Lire les métadonnées"), true, tr("Toutes les métadonnées de photos : fichier, dimensions, prise de vue, GPS, notes, mots-clés, état du disque et du XMP. 500 photos au plus par appel."), json!({"photo_ids": ids}), &["photo_ids"]),
        tool("view_photos", tr("Voir des photos"), true, tr("Aperçus JPEG en basse définition, à l'endroit : douze photos au plus par appel, quatre au-delà de 1024 pixels. Pour comparer beaucoup de photos, commence par contact_sheet."), json!({
            "photo_ids": ids,
            "size": {"type": "integer", "minimum": 128, "maximum": 1600, "description": tr("Grand côté en pixels, 512 si absent. Au-delà de 512, le disque de la photo doit être branché.")},
        }), &["photo_ids"]),
        tool("contact_sheet", tr("Voir une planche"), true, tr("Une seule image avec jusqu'à trente vignettes, pour trier à l'œil par sujet, par qualité ou par série. rows donne l'identifiant de chaque photo, ligne par ligne, de gauche à droite."), json!({
            "photo_ids": ids,
            "columns": {"type": "integer", "minimum": 1, "maximum": 6, "description": tr("Vignettes par ligne, 6 si absent.")},
        }), &["photo_ids"]),
        tool("get_selection", tr("Voir la sélection"), true, tr("Ce que l'utilisateur regarde dans l'app : vue, dossier ou collection, photo active et photos sélectionnées. À appeler quand il parle de « ces photos »."), json!({}), &[]),
        tool("show_photos", tr("Montrer des photos"), false, tr("Affiche des photos dans l'app et les sélectionne, pour que l'utilisateur les voie. Ne change rien d'autre."), json!({
            "photo_ids": ids,
            "title": s(tr("Titre affiché, par exemple « Les plus nettes ».")),
            "view": {"type": "string", "enum": ["grid", "loupe", "compare", "survey"], "description": tr("grid si absent ; compare : les deux premières côte à côte ; survey : toutes à l'écran.")},
        }), &["photo_ids"]),
        tool("mark_photos", tr("Noter des photos"), false, tr("Note, drapeau, couleur, mots-clés et rotation, en une seule étape d'historique annulable. Seuls les champs donnés changent. Les fichiers photo ne sont pas modifiés."), json!({
            "photo_ids": ids,
            "rating": rating(tr("Étoiles ; 0 les retire.")),
            "flag": {"type": "string", "enum": flags},
            "color": {"type": "string", "enum": colors},
            "add_keywords": words(tr("Mots-clés à ajouter ; « Lieu|Paris » pour une hiérarchie.")),
            "remove_keywords": words(tr("Mots-clés à retirer, tels que renvoyés par get_photos.")),
            "rotate": {"type": "string", "enum": ["left", "right"], "description": tr("Pivote d'un quart de tour, dans les métadonnées seulement.")},
        }), &["photo_ids"]),
        tool("list_collections", tr("Voir les collections"), true, tr("Collections : albums, ensembles qui les contiennent, collections dynamiques et leurs critères. 0 est la collection rapide."), json!({}), &[]),
        tool("edit_collection", tr("Créer ou modifier une collection"), false, tr("Sans collection_id, crée une collection ; avec, change ce qui est donné. album : photos choisies ; set : contient d'autres collections ; smart : se remplit seule selon criteria. Les photos ne bougent pas."), json!({
            "collection_id": int(tr("Collection à modifier (id de list_collections).")),
            "name": s(tr("Nom de la collection.")),
            "kind": {"type": "string", "enum": ["album", "set", "smart"], "description": tr("À la création seulement ; album si absent.")},
            "parent_id": int(tr("Ensemble où la ranger ; 0 pour l'en sortir.")),
            "criteria": {"type": "object", "properties": criteria, "additionalProperties": false, "description": tr("Critères d'une collection dynamique, tous exigés ; remplacent les précédents.")},
            "folder_id": int(tr("Limite une collection dynamique à ce dossier, sous-dossiers compris.")),
        }), &[]),
        tool("fill_collection", tr("Remplir une collection"), false, tr("Ajoute des photos à un album ou à la collection rapide (0), ou les en retire. Annulable."), json!({
            "collection_id": int(tr("Album (id de list_collections).")),
            "photo_ids": ids,
            "remove": {"type": "boolean", "description": tr("Retirer au lieu d'ajouter.")},
        }), &["collection_id", "photo_ids"]),
        tool("delete_collection", tr("Supprimer une collection"), false, tr("Demande à l'utilisateur de supprimer une collection, et ce que contient un ensemble. Il accepte ou refuse dans l'app. Les photos restent."), json!({"collection_id": int(tr("Collection à supprimer (id de list_collections)."))}), &["collection_id"]),
        tool("stack_photos", tr("Gérer les piles"), false, tr("stack : empile, la première en couverture ; unstack : défait les piles de ces photos ; cover : met la première photo sur le dessus de sa pile ; open, close : ouvre ou ferme."), json!({
            "photo_ids": ids,
            "action": {"type": "string", "enum": ["stack", "unstack", "cover", "open", "close"]},
        }), &["photo_ids", "action"]),
        tool("save_metadata", tr("Enregistrer les métadonnées"), false, tr("Écrit les notes en attente dans les fichiers .xmp, quand l'utilisateur a choisi l'écriture à la demande."), json!({}), &[]),
        tool("add_folder", tr("Proposer un dossier"), false, tr("Propose de suivre un dossier de photos là où il est, sous-dossiers compris. L'utilisateur accepte ou refuse dans l'app. Rien n'est copié ni déplacé."), json!({"path": s(tr("Dossier, chemin complet."))}), &["path"]),
        tool("remove_folder", tr("Proposer de retirer un dossier"), false, tr("Propose de ne plus suivre un dossier. Les fichiers restent sur le disque, et les notes sont gardées s'il revient. L'utilisateur accepte ou refuse dans l'app."), json!({"folder_id": int(tr("Dossier suivi (id de get_library, followed: true)."))}), &["folder_id"]),
        tool("relocate_folder", tr("Localiser un dossier"), false, tr("Un dossier a été déplacé hors de l'app et ses photos sont introuvables : propose son nouvel emplacement. Notes et collections suivent. L'utilisateur accepte ou refuse dans l'app."), json!({
            "folder_id": int(tr("Dossier dont les photos manquent (id de get_library).")),
            "path": s(tr("Où il se trouve maintenant, chemin complet.")),
        }), &["folder_id", "path"]),
        tool("refresh_folders", tr("Actualiser les dossiers"), false, tr("Relit les dossiers suivis, et reprend une indexation arrêtée."), json!({}), &[]),
        tool("forget_missing", tr("Proposer d'oublier des photos"), false, tr("Propose de retirer du catalogue des photos dont le fichier n'existe plus, avec leurs notes. L'utilisateur accepte ou refuse dans l'app. Si elles ont seulement été déplacées, préfère relocate_folder."), json!({"photo_ids": ids}), &["photo_ids"]),
        tool("list_volumes", tr("Voir les disques branchés"), true, tr("Cartes et disques externes branchés en ce moment, avec leur place libre."), json!({}), &[]),
        tool("read_volume", tr("Voir le contenu d'une carte"), true, tr("Photos d'une carte, d'un disque ou d'un dossier avant l'import : par jour, par type, et lesquelles sont déjà importées."), json!({
            "volume_id": s(tr("Disque (id de list_volumes).")),
            "path": s(tr("Ou un dossier, chemin complet.")),
            "offset": int(tr("Photos à sauter, pour lire la suite.")),
            "limit": int(tr("Photos à renvoyer, 50 si absent, 500 au plus.")),
        }), &[]),
        tool("import_photos", tr("Proposer un import"), false, tr("Propose de copier des photos vers un dossier, ou de les suivre sur place. L'utilisateur accepte ou refuse dans l'app : suis la réponse et l'avancement avec import_status. Les originaux ne sont jamais modifiés, et aucun fichier existant n'est remplacé."), json!({
            "volume_id": s(tr("Disque (id de list_volumes).")),
            "path": s(tr("Ou un dossier, chemin complet.")),
            "mode": {"type": "string", "enum": ["copy", "index"], "description": tr("copy : copier vers destination (par défaut) ; index : suivre tout le dossier sur place.")},
            "destination": s(tr("Dossier existant où copier, chemin complet.")),
            "subfolders": s(tr("Modèle de sous-dossiers, « / » entre les niveaux : {year}/{date}. Variables : date, time, year, month, day, camera, lens, original name, counter, project.")),
            "rename": s(tr("Modèle de nom, par exemple {date}_{counter}. Absent : les noms d'origine sont gardés.")),
            "project": s(tr("Valeur de {project}.")),
            "keywords": words(tr("Mots-clés à ajouter ; « Lieu|Paris » pour une hiérarchie.")),
            "days": words(tr("Seulement ces jours, AAAA-MM-JJ.")),
            "kinds": {"type": "array", "items": {"type": "string", "enum": kinds}, "description": tr("Types de fichier acceptés.")},
            "names": words(tr("Seulement ces fichiers.")),
            "include_known": {"type": "boolean", "description": tr("Reprendre aussi les photos déjà importées.")},
        }), &[]),
        tool("import_status", tr("Suivre un import"), true, tr("Import en cours ou dernier import, et historique."), json!({}), &[]),
        tool("eject_volume", tr("Proposer d'éjecter un disque"), false, tr("Propose de démonter une carte ou un disque externe pour le retirer. L'utilisateur accepte ou refuse dans l'app."), json!({"volume_id": s(tr("Disque (id de list_volumes)."))}), &["volume_id"]),
        tool("list_rule_sets", tr("Voir les règles de rangement"), true, tr("Jeux de règles « si… alors… » enregistrés."), json!({}), &[]),
        tool("save_rule_set", tr("Enregistrer un jeu de règles"), false, tr("Crée un jeu de règles, ou en remplace un. Enregistrer ne range rien. La réponse contient l'ancienne version."), json!({
            "rule_set": crate::sort::schema(),
            "replaces": s(tr("Nom du jeu à remplacer (list_rule_sets). Absent : un nouveau.")),
        }), &["rule_set"]),
        tool("delete_rule_set", tr("Proposer de supprimer un jeu de règles"), false, tr("Propose de mettre un jeu de règles à la Corbeille. Aucune photo ne bouge. L'utilisateur accepte ou refuse dans l'app."), json!({"name": s(tr("Jeu de règles enregistré."))}), &["name"]),
        tool("simulate_rules", tr("Simuler un rangement"), true, tr("Montre où irait chaque photo selon un jeu de règles, sans rien toucher : conflits, disques absents, photos non classées. Un RAW, son JPEG et leurs XMP vont ensemble."), json!({
            "name": s(tr("Jeu de règles enregistré.")),
            "rule_set": crate::sort::schema(),
            "photo_ids": ids,
            "folder_id": int(tr("Dossier, sous-dossiers compris (id de get_library).")),
            "collection_id": int(tr("Photos de cette collection (id de list_collections).")),
            "import_id": int(tr("Photos de cet import (id de import_status).")),
        }), &[]),
        tool("simulate_move", tr("Simuler un déplacement"), true, tr("Pour ranger toi-même, après avoir vu les photos avec view_photos : quelles photos iraient dans quels dossiers. Rien n'est touché ; apply_simulation propose ensuite le déplacement à l'utilisateur."), json!({
            "moves": {"type": "array", "minItems": 1, "items": {"type": "object", "additionalProperties": false, "required": ["photo_ids", "folder"], "properties": {
                "photo_ids": ids,
                "folder": s(tr("Dossier d'arrivée, chemin complet ; il est créé s'il n'existe pas.")),
            }}},
            "clash": {"type": "string", "enum": ["number", "stop"], "description": tr("Nom déjà pris : number ajoute -1, -2 ; stop laisse la photo où elle est. Rien n'est jamais remplacé.")},
        }), &["moves"]),
        tool("read_simulation", tr("Lire une simulation"), true, tr("Lignes de la dernière simulation, par page et par état."), json!({
            "simulation_id": int(tr("Numéro donné par simulate_rules ou simulate_move.")),
            "status": {"type": "string", "enum": ["ready", "ready_numbered", "already_there", "waiting_for_disk", "conflict", "unsorted"]},
            "offset": int(tr("Photos à sauter, pour lire la suite.")),
            "limit": int(tr("Photos à renvoyer, 100 si absent, 500 au plus.")),
        }), &["simulation_id"]),
        tool("apply_simulation", tr("Proposer un rangement"), false, tr("Propose d'appliquer la dernière simulation. L'utilisateur voit le nombre de fichiers et accepte ou refuse dans l'app ; tout peut être annulé."), json!({"simulation_id": int(tr("Numéro donné par simulate_rules ou simulate_move."))}), &["simulation_id"]),
        tool("simulate_rename", tr("Simuler un renommage"), true, tr("Montre les nouveaux noms qu'aurait chaque photo, sans rien toucher : conflits compris. Un RAW, son JPEG et leurs XMP prennent le même nom. apply_simulation propose ensuite le renommage à l'utilisateur."), json!({
            "photo_ids": ids,
            "template": s(tr("Modèle de nom, par exemple {date}_{counter}. Variables : date, time, year, month, day, camera, lens, original name, counter, project.")),
            "project": s(tr("Valeur de {project}.")),
            "first": int(tr("Premier numéro de {counter} ; les photos se suivent dans l'ordre donné.")),
            "clash": {"type": "string", "enum": ["number", "stop"], "description": tr("Nom déjà pris : number ajoute -1, -2 ; stop laisse la photo où elle est. Rien n'est jamais remplacé.")},
        }), &["photo_ids", "template"]),
        tool("rotate_files", tr("Proposer une rotation"), false, tr("Propose de corriger l'orientation de nombreuses photos. JPEG, TIFF, DNG : la balise d'orientation du fichier, sans recompresser l'image. RAW, HEIC et PNG : le fichier .xmp. L'utilisateur accepte ou refuse dans l'app ; list_operations donne la réponse, undo_operation annule."), json!({
            "photo_ids": ids,
            "turn": {"type": "string", "enum": ["left", "right", "half", "keep"], "description": tr("keep : inscrit dans le fichier la rotation déjà faite dans l'app.")},
        }), &["photo_ids", "turn"]),
        tool("write_notes_to_files", tr("Proposer d'écrire les notes dans les photos"), false, tr("Propose d'écrire étoiles, couleurs et mots-clés dans les fichiers JPEG, HEIC et DNG, pour Lightroom. Seulement pour les types que l'utilisateur a activés dans ses préférences. Il accepte ou refuse dans l'app ; undo_operation rend chaque fichier d'avant."), json!({"photo_ids": ids}), &["photo_ids"]),
        tool("find_duplicates", tr("Chercher les doublons"), true, tr("Cherche les photos identiques ou ressemblantes, sans rien toucher. Tourne en arrière-plan : rappelle-le sans argument pour lire l'avancement et les groupes. Dans chaque groupe, la première photo est celle qu'il est conseillé de garder."), json!({
            "start": {"type": "boolean", "description": tr("Lancer une nouvelle recherche.")},
            "folder_id": int(tr("Dossier, sous-dossiers compris (id de get_library).")),
            "likeness": {"type": "integer", "minimum": 0, "maximum": 10, "description": tr("Ressemblance admise : 0 stricte, 10 large, 4 si absent.")},
            "offset": int(tr("Groupes à sauter, pour lire la suite.")),
            "limit": int(tr("Groupes à renvoyer, 50 si absent, 200 au plus.")),
        }), &[]),
        danger(tool("resolve_duplicates", tr("Proposer de retirer des doublons"), false, tr("Pour chaque groupe, garde une photo et propose de mettre les autres à la Corbeille, ce que l'utilisateur accepte ou refuse dans l'app ; ou les marque rejetées, tout de suite et annulable avec undo. La photo gardée est relue juste avant ; sans elle, rien n'est jeté."), json!({
            "groups": {"type": "array", "minItems": 1, "items": {"type": "object", "additionalProperties": false, "required": ["keep", "remove"], "properties": {
                "keep": int(tr("Photo gardée.")),
                "remove": ids,
            }}},
            "action": {"type": "string", "enum": ["trash", "reject"]},
            "merge": {"type": "boolean", "description": tr("Réunir notes, mots-clés et collections sur la photo gardée ; oui si absent.")},
        }), &["groups", "action"])),
        tool("list_operations", tr("Journal des opérations"), true, tr("Opération en cours ou dernière opération sur les fichiers (rangement, renommage, rotation, doublons), réponse de l'utilisateur, et journal."), json!({}), &[]),
        tool("undo_operation", tr("Annuler une opération"), false, tr("Demande à l'utilisateur de remettre les fichiers d'une opération comme avant, même ancienne."), json!({"operation_id": int(tr("Opération (id de list_operations)."))}), &["operation_id"]),
        tool("list_frame_presets", tr("Voir les cadres"), true, tr("Modèles de cadre fournis et préréglages de l'utilisateur, avec tous leurs réglages. Sert de référence pour changes."), json!({}), &[]),
        tool("preview_frame", tr("Voir un cadre"), true, tr("Montre une photo encadrée, sans rien écrire : pour vérifier avant make_frames."), json!({
            "photo_id": int(tr("Photo (id de search_photos).")),
            "preset": s(tr("Préréglage ou modèle (list_frame_presets) ; polaroid si absent.")),
            "changes": change,
            "author": s(tr("Valeur de {author}.")),
            "place": s(tr("Valeur de {place}.")),
            "text": s(tr("Valeur de {text}, texte libre.")),
            "use_raw_exif": {"type": "boolean", "description": tr("Si la photo n'a plus ses informations de prise de vue, reprend celles du RAW de même nom.")},
        }), &["photo_id"]),
        tool("save_frame_preset", tr("Enregistrer un cadre"), false, tr("Enregistre un préréglage de cadre à partir d'un autre et de changes. N'écrit aucune image."), json!({
            "name": s(tr("Nom du préréglage.")),
            "preset": s(tr("Préréglage ou modèle (list_frame_presets) ; polaroid si absent.")),
            "changes": change,
            "author": s(tr("Valeur de {author}.")),
            "place": s(tr("Valeur de {place}.")),
            "text": s(tr("Valeur de {text}, texte libre.")),
            "replace": {"type": "boolean", "description": tr("Remplacer le préréglage de ce nom. Sans cela, un nom déjà pris est refusé.")},
        }), &["name"]),
        tool("delete_frame_preset", tr("Proposer de supprimer un cadre"), false, tr("Propose de mettre un préréglage de cadre à la Corbeille. L'utilisateur accepte ou refuse dans l'app."), json!({"name": s(tr("Nom du préréglage."))}), &["name"]),
        tool("make_frames", tr("Proposer des cadres"), false, tr("Propose de créer une image encadrée par photo, dans un dossier. L'utilisateur accepte ou refuse dans l'app ; frames_status donne la réponse. Ce sont de nouveaux fichiers : aucun fichier existant n'est remplacé."), json!({
            "photo_ids": ids,
            "preset": s(tr("Préréglage ou modèle (list_frame_presets) ; polaroid si absent.")),
            "changes": change,
            "author": s(tr("Valeur de {author}.")),
            "place": s(tr("Valeur de {place}.")),
            "text": s(tr("Valeur de {text}, texte libre.")),
            "folder": s(tr("Dossier de sortie, chemin complet ; celui du préréglage si absent.")),
            "use_raw_exif": {"type": "boolean", "description": tr("Si la photo n'a plus ses informations de prise de vue, reprend celles du RAW de même nom.")},
        }), &["photo_ids"]),
        tool("frames_status", tr("Suivre les cadres"), true, tr("Réponse de l'utilisateur, avancement et fichiers créés par le dernier export de cadres."), json!({}), &[]),
        tool("get_preferences", tr("Voir les préférences"), true, tr("Préférences de l'app qu'un agent peut changer, et ce que l'utilisateur permet aux agents."), json!({}), &[]),
        tool("set_preferences", tr("Changer des préférences"), false, tr("Change la langue, le thème, le tri ou l'affichage. La réponse donne les anciennes valeurs. Ce que les agents ont le droit de faire ne se change que dans l'app, par l'utilisateur."), json!({
            "language": {"type": "string", "enum": Lang::all().map(Lang::code).collect::<Vec<_>>()},
            "theme": {"type": "string", "enum": ["dark", "light", "system"]},
            "sort": {"type": "string", "enum": ["taken", "name", "rating", "added"]},
            "descending": {"type": "boolean", "description": tr("Tri décroissant.")},
            "thumbnail_size": {"type": "integer", "minimum": 90, "maximum": 480},
            "group_raw_jpeg": {"type": "boolean", "description": tr("Grouper chaque RAW et son JPEG dans une pile")},
            "auto_advance": {"type": "boolean", "description": tr("Toujours passer à la photo suivante après une note")},
            "filmstrip": {"type": "boolean"},
            "filter_bar": {"type": "boolean"},
        }), &[]),
        tool("catalog_status", tr("Voir l'état du catalogue"), true, tr("Dernière vérification du catalogue, sauvegardes gardées, et taille du cache des vignettes."), json!({}), &[]),
        tool("back_up_catalog", tr("Sauvegarder le catalogue"), false, tr("Vérifie le catalogue et en garde une copie : utile avant un gros travail. Revenir à une sauvegarde se fait dans l'app, par l'utilisateur."), json!({}), &[]),
        tool("list_activity", tr("Voir l'activité des agents"), true, tr("Ce que les agents ont fait, du plus récent au plus ancien : outil, photos, réponse de l'utilisateur, avancement, et si l'action peut encore s'annuler."), json!({
            "mine": {"type": "boolean", "description": tr("Seulement les actions de cette connexion.")},
            "offset": int(tr("Actions à sauter, pour lire la suite.")),
            "limit": int(tr("Actions à renvoyer, 30 si absent, 200 au plus.")),
        }), &[]),
        tool("undo_action", tr("Annuler une action"), false, tr("Annule une action d'agent, même si d'autres ont suivi. Ce que l'utilisateur a changé depuis est gardé. Si des fichiers sont concernés, il accepte ou refuse dans l'app."), json!({"action_id": int(tr("Action (id de list_activity)."))}), &["action_id"]),
        tool("stop_action", tr("Arrêter une action"), false, tr("Arrête un import, un rangement, un export ou une recherche lancé par un agent. Ce qui est fait reste complet."), json!({"action_id": int(tr("Action (id de list_activity)."))}), &["action_id"]),
        tool("undo", tr("Annuler"), false, tr("Annule la dernière modification si elle vient d'un agent."), json!({}), &[]),
    ])
}

// --- Exécution -----------------------------------------------------------------------------------

/// Arguments vides acceptés comme absents.
pub fn parse<T: DeserializeOwned>(args: &Value) -> Res<T> {
    let v = if args.is_null() { json!({}) } else { args.clone() };
    serde_json::from_value(v).map_err(|e| tf!("arguments invalides : {e}", e = e))
}

/// Certains agents envoient les nombres en texte.
pub fn ids<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<PhotoId>, D::Error> {
    let v = Vec::<Value>::deserialize(d)?;
    v.iter().map(|v| v.as_i64().or_else(|| v.as_str()?.trim().parse().ok()).ok_or_else(|| serde::de::Error::custom(format!("photo_ids : {v}")))).collect()
}

/// Critères communs à la recherche et aux collections dynamiques.
#[derive(Serialize, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Criteria {
    #[serde(skip_serializing_if = "Option::is_none")]
    rating_min: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rating_max: Option<u8>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    flags: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    colors: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    kinds: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    camera: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    lens: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    from: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    to: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    keyword: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    query: Option<String>,
}

impl Criteria {
    pub fn filter(&self) -> Res<Filter> {
        let day = |d: &Option<String>| -> Res<Option<i64>> {
            match d.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
                None => Ok(None),
                Some(d) => date::parse(&format!("{} 00:00:00", d.get(..10).unwrap_or(d))).map(Some).ok_or_else(|| tf!("date illisible : {date} (attendu : AAAA-MM-JJ)", date = d)),
            }
        };
        let rating = match (self.rating_min, self.rating_max) {
            (None, None) => None,
            (Some(n), None) => Some((Cmp::AtLeast, n)),
            (None, Some(n)) => Some((Cmp::AtMost, n)),
            (Some(a), Some(b)) if a == b => Some((Cmp::Equal, a)),
            _ => return Err(tr("rating_min et rating_max ensemble : seulement la même valeur").into()),
        };
        Ok(Filter {
            rating,
            flags: self.flags.iter().map(|f| named(&FLAGS, f)).collect::<Res<_>>()?,
            labels: self.colors.iter().map(|c| named(&COLORS, c)).collect::<Res<_>>()?,
            kinds: self.kinds.iter().map(|k| Kind::from_code(k).ok_or_else(|| tf!("type inconnu : {nom}", nom = k))).collect::<Res<_>>()?,
            camera: self.camera.clone(),
            lens: self.lens.clone(),
            from: day(&self.from)?,
            to: day(&self.to)?.map(|t| t + 86_399),
            keyword: self.keyword.as_deref().map(keywords::clean).filter(|k| !k.is_empty()),
            text: self.name.clone().unwrap_or_default(),
            query: self.query.clone().unwrap_or_default(),
        })
    }
}

impl From<&Filter> for Criteria {
    fn from(f: &Filter) -> Self {
        let r = |list: &[Cmp]| f.rating.filter(|r| list.contains(&r.0)).map(|r| r.1);
        let text = |t: &str| (!t.trim().is_empty()).then(|| t.to_string());
        Criteria {
            rating_min: r(&[Cmp::AtLeast, Cmp::Equal]),
            rating_max: r(&[Cmp::AtMost, Cmp::Equal]),
            flags: f.flags.iter().map(|f| flag_code(*f).into()).collect(),
            colors: f.labels.iter().map(|c| color_code(*c).into()).collect(),
            kinds: f.kinds.iter().map(|k| k.code().into()).collect(),
            camera: f.camera.clone(),
            lens: f.lens.clone(),
            from: f.from.map(date::iso_day),
            to: f.to.map(date::iso_day),
            keyword: f.keyword.clone(),
            name: text(&f.text),
            query: text(&f.query),
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Search {
    folder_id: Option<FolderId>,
    volume_id: Option<String>,
    import_id: Option<i64>,
    missing: bool,
    collection_id: Option<CollectionId>,
    sort: SortKey,
    descending: bool,
    offset: usize,
    limit: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ids {
    #[serde(deserialize_with = "ids")]
    photo_ids: Vec<PhotoId>,
    size: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mark {
    #[serde(deserialize_with = "ids")]
    photo_ids: Vec<PhotoId>,
    rating: Option<u8>,
    flag: Option<String>,
    color: Option<String>,
    #[serde(default)]
    add_keywords: Vec<String>,
    #[serde(default)]
    remove_keywords: Vec<String>,
    rotate: Option<String>,
}

fn named<T: Copy>(list: &[(&str, T)], name: &str) -> Res<T> {
    list.iter().find(|x| x.0 == name).map(|x| x.1).ok_or_else(|| {
        let all: Vec<&str> = list.iter().map(|x| x.0).collect();
        tf!("« {nom} » inconnu ; choix : {liste}", nom = name, liste = all.join(", "))
    })
}

pub fn flag_code(f: Flag) -> &'static str {
    FLAGS.iter().find(|x| x.1 == f).map_or("none", |x| x.0)
}
pub fn color_code(c: Option<Label>) -> &'static str {
    COLORS.iter().find(|x| x.1 == c).map_or("none", |x| x.0)
}

/// Exécute un outil pour cet agent, si l'utilisateur le permet, et l'inscrit au journal d'activité.
pub fn call(e: &Engine, who: &Who, name: &str, args: &Value) -> Res<Reply> {
    let defs = definitions();
    let def = defs.as_array().and_then(|d| d.iter().find(|t| t["name"] == name)).ok_or_else(|| tf!("Outil inconnu : {nom}", nom = name))?;
    allow(e, needs(name))?;
    // Lire ne laisse pas de trace, sauf voir des photos : elles quittent l'app.
    let seen = matches!(name, "view_photos" | "contact_sheet");
    let keep = seen || def["annotations"]["readOnlyHint"] != true && name != "undo_action" && name != "stop_action" || name == "find_duplicates" && args["start"] == true;
    let photos = if keep { serde_json::from_value::<Ids2>(args.clone()).map(|i| i.photo_ids).unwrap_or_default() } else { Vec::new() };
    e.acting(who, name, def["title"].as_str().unwrap_or(name), &photos, keep, || run(e, who, name, args))
}

#[derive(Deserialize)]
struct Ids2 {
    #[serde(deserialize_with = "ids")]
    photo_ids: Vec<PhotoId>,
}

fn run(e: &Engine, who: &Who, name: &str, args: &Value) -> Res<Reply> {
    match name {
        "get_library" => library(e),
        "get_statistics" => crate::desk::statistics(e),
        "contact_sheet" => sheet(e, parse(args)?),
        "get_selection" => crate::desk::selection(e),
        "show_photos" => crate::desk::show(e, parse(args)?),
        "add_folder" => crate::desk::add_folder(e, parse(args)?),
        "remove_folder" => crate::desk::remove_folder(e, parse(args)?),
        "relocate_folder" => crate::desk::relocate(e, parse(args)?),
        "refresh_folders" => crate::desk::refresh(e),
        "forget_missing" => crate::desk::forget(e, parse(args)?),
        "eject_volume" => crate::desk::eject(e, parse(args)?),
        "delete_rule_set" => crate::desk::drop_rules(e, parse(args)?),
        "delete_frame_preset" => crate::desk::drop_frame(e, parse(args)?),
        "get_preferences" => crate::desk::preferences(e),
        "set_preferences" => crate::desk::prefer(e, parse(args)?),
        "catalog_status" => crate::desk::catalog(e),
        "back_up_catalog" => {
            e.back_up();
            Ok(vec![Content::Json(json!({"status": "running", "note": tr("catalog_status donne le résultat.")}))])
        }
        "list_activity" => crate::desk::activity(e, who, parse(args)?),
        "undo_action" => crate::desk::undo(e, who, parse(args)?),
        "stop_action" => crate::desk::stop(e, parse(args)?),
        "write_notes_to_files" => crate::files::embed(e, parse(args)?),
        "search_photos" => search(e, args),
        "get_photos" => details(e, parse(args)?),
        "view_photos" => view(e, parse(args)?),
        "mark_photos" => mark(e, parse(args)?),
        "list_collections" => crate::organize::collections(e),
        "edit_collection" => crate::organize::edit(e, parse(args)?),
        "fill_collection" => crate::organize::fill(e, parse(args)?),
        "delete_collection" => crate::organize::drop(e, parse(args)?),
        "stack_photos" => crate::organize::stacks(e, parse(args)?, Settings::load().pairs),
        "save_metadata" => {
            let n = e.save_metadata();
            Ok(vec![Content::Json(json!({"photos_to_write": n}))])
        }
        "list_volumes" => crate::import::volumes(e),
        "read_volume" => crate::import::contents(e, parse(args)?),
        "import_photos" => crate::import::import(e, parse(args)?),
        "import_status" => crate::import::status(e),
        "list_rule_sets" => crate::sort::sets(e),
        "save_rule_set" => crate::sort::save(e, parse(args)?),
        "simulate_rules" => crate::sort::simulate(e, parse(args)?),
        "simulate_move" => crate::sort::moves(e, parse(args)?),
        "read_simulation" => crate::sort::read(e, parse(args)?),
        "simulate_rename" => crate::files::rename(e, parse(args)?),
        "rotate_files" => crate::files::rotate(e, parse(args)?),
        "find_duplicates" => crate::files::duplicates(e, parse(args)?),
        "resolve_duplicates" => crate::files::resolve(e, parse(args)?),
        "apply_simulation" => crate::sort::apply(e, parse(args)?),
        "list_operations" => crate::sort::operations(e),
        "undo_operation" => crate::sort::undo(e, parse(args)?),
        "list_frame_presets" => crate::frames::list(e),
        "preview_frame" => crate::frames::preview(e, parse(args)?),
        "save_frame_preset" => crate::frames::save(e, parse(args)?),
        "make_frames" => crate::frames::make(e, parse(args)?),
        "frames_status" => crate::frames::status(e),
        "undo" => Ok(vec![Content::Json(json!({"undone": e.undo_agent()?}))]),
        _ => Err(tf!("Outil inconnu : {nom}", nom = name)),
    }
}

fn library(e: &Engine) -> Res<Reply> {
    let lib = e.library();
    let mut count: std::collections::HashMap<FolderId, usize> = Default::default();
    let (mut cameras, mut lenses) = (Map::new(), Map::new());
    let mut days: Option<(i64, i64)> = None;
    let mut missing = 0;
    let add = |m: &mut Map<String, Value>, k: &Option<std::sync::Arc<str>>| {
        if let Some(k) = k {
            let n = m.get(&**k).and_then(Value::as_u64).unwrap_or(0);
            m.insert(k.to_string(), (n + 1).into());
        }
    };
    for p in lib.visible() {
        *count.entry(p.folder).or_default() += 1;
        missing += p.missing as usize;
        add(&mut cameras, &p.shot.camera);
        add(&mut lenses, &p.shot.lens);
        if let Some(t) = p.shot.taken {
            days = Some(days.map_or((t, t), |(a, b)| (a.min(t), b.max(t))));
        }
    }
    let mut list: Vec<&Folder> = lib.folders.values().filter(|f| lib.is_active(f.id)).collect();
    list.sort_by(|a, b| (&a.volume, &a.path).cmp(&(&b.volume, &b.path)));
    let root = |f: &Folder| lib.sources.iter().any(|s| s.active && s.volume == f.volume && s.path == f.path);
    let folders: Vec<Value> = list.iter().take(MAX_LIST).map(|f| json!({"id": f.id, "volume_id": f.volume, "path": f.path, "photos": count.get(&f.id).copied().unwrap_or(0), "followed": root(f)})).collect();
    // Les plus utilisés d'abord : une bibliothèque peut en avoir des milliers.
    let mut words: Vec<(String, usize)> = lib.keywords().into_iter().collect();
    let all_words = words.len();
    if all_words > MAX_LIST {
        words.sort_by_key(|w| std::cmp::Reverse(w.1));
        words.truncate(MAX_LIST);
    }
    let words: Map<String, Value> = words.into_iter().map(|(k, n)| (k, n.into())).collect();
    let used = |v: &str| list.iter().any(|f| f.volume == v);
    let volumes: Vec<Value> = lib.volumes.iter().filter(|(v, _)| used(v)).map(|(id, (name, mount))| json!({"id": id, "name": name, "online": mount.is_some()})).collect();
    let waiting = e.progress().map(|p| p.total.saturating_sub(p.done));
    Ok(vec![Content::Json(json!({
        "photos": lib.visible().count(),
        "missing": missing,
        "being_indexed": waiting.unwrap_or(0),
        "volumes": volumes,
        "folders": folders,
        "cameras": cameras,
        "lenses": lenses,
        "keywords": words,
        "folders_not_listed": list.len().saturating_sub(MAX_LIST),
        "keywords_not_listed": all_words.saturating_sub(MAX_LIST),
        "first_day": days.map(|d| date::iso_day(d.0)),
        "last_day": days.map(|d| date::iso_day(d.1)),
    }))])
}

fn search(e: &Engine, args: &Value) -> Res<Reply> {
    // Où chercher et comment trier d'un côté, les critères de l'autre.
    const WHERE: [&str; 8] = ["folder_id", "volume_id", "import_id", "collection_id", "missing", "sort", "descending", "offset"];
    let (place, criteria): (Map<String, Value>, Map<String, Value>) = args.as_object().cloned().unwrap_or_default().into_iter().partition(|(k, _)| WHERE.contains(&k.as_str()) || k == "limit");
    let s: Search = parse(&Value::Object(place))?;
    let mut c: Criteria = parse(&Value::Object(criteria))?;
    let max = if c.rating_min.is_some() { c.rating_max.take() } else { None };
    let filter = c.filter()?;
    let lib = e.library();
    let scope = match (s.folder_id, s.volume_id) {
        _ if s.import_id.is_some() => Scope::Import(s.import_id.unwrap_or_default()),
        _ if s.collection_id.is_some_and(|c| lib.collection(c).is_none()) => return Err(tr("Collection inconnue.").into()),
        _ if s.collection_id.is_some() => Scope::Collection(s.collection_id.unwrap_or_default()),
        (Some(f), _) if !lib.folders.contains_key(&f) => return Err(tf!("dossier {id} inconnu : voir get_library", id = f)),
        (Some(f), _) => Scope::Folder(f),
        (None, Some(v)) => Scope::Volume(v),
        _ => Scope::All,
    };
    let mut found = lib.view(&scope, &filter, Sort { key: s.sort, descending: s.descending });
    found.retain(|id| lib.get(*id).is_some_and(|p| (!s.missing || p.missing) && max.is_none_or(|m| p.marks.rating <= m)));
    let list: Vec<Value> = found.iter().skip(s.offset).take(s.limit.unwrap_or(100).clamp(1, MAX_FOUND)).filter_map(|id| lib.get(*id)).map(|p| brief(&lib, p)).collect();
    let next = s.offset + list.len();
    Ok(vec![Content::Json(json!({"total": found.len(), "next_offset": (next < found.len()).then_some(next), "photos": list}))])
}

pub fn brief(lib: &Library, p: &Photo) -> Value {
    json!({
        "id": p.id,
        "name": p.name,
        "folder_id": p.folder,
        "kind": p.kind.code(),
        "taken": p.shot.taken.map(date::iso),
        "camera": p.shot.camera.as_deref(),
        "shot": p.shot.summary(),
        "rating": p.marks.rating,
        "flag": flag_code(p.marks.flag),
        "color": color_code(p.marks.label),
        "keywords": p.marks.keywords,
        "online": !lib.is_offline(p),
        "missing": p.missing,
        "stack": lib.group(p.id, Some(&lib.pairs())).map(|g| json!({"photo_ids": &*g.photos, "open": g.open})),
    })
}

/// Vérifie tous les identifiants avant d'agir.
pub fn known(lib: &Library, ids: &[PhotoId]) -> Res<()> {
    let bad: Vec<String> = ids.iter().filter(|i| lib.get(**i).is_none_or(|p| !lib.is_active(p.folder))).map(|i| i.to_string()).collect();
    if ids.is_empty() {
        return Err(tr("photo_ids est vide").into());
    }
    if bad.is_empty() { Ok(()) } else { {
        let more = if bad.len() > 20 { ", …" } else { "" };
        Err(tf!("photos inconnues : {liste}. Rien n'a été fait.", liste = format!("{}{more}", bad[..bad.len().min(20)].join(", "))))
    } }
}

fn details(e: &Engine, a: Ids) -> Res<Reply> {
    if a.photo_ids.len() > MAX_FOUND {
        return Err(tf!("{n} photos au plus par appel", n = MAX_FOUND));
    }
    let lib = e.library();
    known(&lib, &a.photo_ids)?;
    let list: Vec<Value> = a.photo_ids.iter().filter_map(|i| lib.get(*i)).map(|p| full(&lib, p)).collect();
    Ok(vec![Content::Json(json!({"photos": list}))])
}

fn full(lib: &Library, p: &Photo) -> Value {
    let mut v = brief(lib, p);
    let s = &p.shot;
    let f = lib.folders.get(&p.folder);
    let (w, h) = p.upright();
    let more = json!({
        "path": lib.path(p),
        "volume_id": f.map(|f| &f.volume),
        "folder": f.map(|f| &f.path),
        "bytes": p.size,
        "width": w,
        "height": h,
        "orientation": p.orientation().get(),
        "lens": s.lens.as_deref(),
        "focal_mm": s.focal,
        "aperture": s.aperture,
        "shutter_s": s.shutter,
        "iso": s.iso,
        "exposure_bias": s.ev,
        "gps": s.gps.map(|g| json!({"latitude": g.0, "longitude": g.1})),
        "added": date::iso(p.added),
        "unsaved_metadata": p.unsaved,
        "error": p.error,
        "xmp_error": p.xmp_error,
        "collections": lib.albums_of(p.id),
    });
    if let (Some(a), Value::Object(b)) = (v.as_object_mut(), more) {
        a.extend(b);
    }
    v
}

fn view(e: &Engine, a: Ids) -> Res<Reply> {
    known(&e.library(), &a.photo_ids)?;
    let side = a.size.unwrap_or(512).clamp(128, 1600);
    let max = if side > LARGE { 4 } else { MAX_VIEW };
    if a.photo_ids.len() > max {
        return Err(tf!("{n} photos au plus par appel à cette taille", n = max));
    }
    let mut out = Vec::new();
    for id in a.photo_ids {
        let name = e.library().get(id).map(|p| p.name.clone());
        match e.picture(id, side) {
            Ok(j) => out.extend([Content::Json(json!({"id": id, "name": name})), Content::Jpeg(j)]),
            Err(x) => out.push(Content::Json(json!({"id": id, "name": name, "error": x, "error_code": trouble(e, id)}))),
        }
    }
    Ok(out)
}

/// Pourquoi une photo ne se lit pas, en un mot.
fn trouble(e: &Engine, id: PhotoId) -> &'static str {
    let lib = e.library();
    match lib.get(id) {
        Some(p) if lib.is_offline(p) => "offline",
        Some(p) if p.missing => "missing",
        _ => "unreadable",
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Sheet {
    #[serde(deserialize_with = "ids")]
    photo_ids: Vec<PhotoId>,
    columns: Option<usize>,
}

fn sheet(e: &Engine, a: Sheet) -> Res<Reply> {
    known(&e.library(), &a.photo_ids)?;
    if a.photo_ids.len() > MAX_SHEET {
        return Err(tf!("{n} photos au plus par appel", n = MAX_SHEET));
    }
    let columns = a.columns.unwrap_or(6).clamp(1, 6);
    let (jpeg, blank) = e.contact_sheet(&a.photo_ids, columns, 256)?;
    let blank: Vec<Value> = blank.into_iter().map(|id| json!({"id": id, "error_code": trouble(e, id)})).collect();
    Ok(vec![Content::Json(json!({"rows": a.photo_ids.chunks(columns).collect::<Vec<_>>(), "not_drawn": blank})), Content::Jpeg(jpeg)])
}

fn mark(e: &Engine, a: Mark) -> Res<Reply> {
    known(&e.library(), &a.photo_ids)?;
    let mut list = Vec::new();
    if let Some(r) = a.rating {
        if r > 5 {
            return Err(tr("rating va de 0 à 5").into());
        }
        list.push(Change::Rating(r));
    }
    if let Some(f) = &a.flag {
        list.push(Change::Flag(named(&FLAGS, f)?));
    }
    if let Some(c) = &a.color {
        list.push(Change::Label(named(&COLORS, c)?));
    }
    if !a.add_keywords.is_empty() {
        list.push(Change::AddKeywords(a.add_keywords));
    }
    if !a.remove_keywords.is_empty() {
        list.push(Change::RemoveKeywords(a.remove_keywords));
    }
    if let Some(r) = &a.rotate {
        list.push(Change::Rotate(named(&[("left", false), ("right", true)], r)?));
    }
    if list.is_empty() {
        return Err(tr("aucun changement demandé").into());
    }
    let n = e.mark_all(&a.photo_ids, &list, true);
    let lib = e.library();
    let after: Vec<Value> = a.photo_ids.iter().take(50).filter_map(|i| lib.get(*i)).map(|p| brief(&lib, p)).collect();
    Ok(vec![Content::Json(json!({"changed": n, "photos": after}))])
}

const KINDS: [Kind; 9] = [Kind::Jpeg, Kind::Png, Kind::Tiff, Kind::Heic, Kind::Dng, Kind::Rw2, Kind::Cr2, Kind::Cr3, Kind::Raw];
