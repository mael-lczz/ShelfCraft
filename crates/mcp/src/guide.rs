//! Ressources à lire et prompts prêts à l'emploi. Les ressources sont des outils de lecture, donnés
//! sous une adresse : rien de plus n'est accessible par ce chemin.

use serde_json::{Value, json};
use shelfcraft_core::{tf, tr};

/// Adresse, outil et arguments.
const RESOURCES: [(&str, &str); 6] = [
    ("shelfcraft://library", "get_library"),
    ("shelfcraft://statistics", "get_statistics"),
    ("shelfcraft://collections", "list_collections"),
    ("shelfcraft://rules", "list_rule_sets"),
    ("shelfcraft://frames", "list_frame_presets"),
    ("shelfcraft://activity", "list_activity"),
];

pub fn resources() -> Value {
    let text = |tool: &str| match tool {
        "get_library" => (tr("État de la bibliothèque"), tr("Disques, dossiers, boîtiers, objectifs et mots-clés.")),
        "get_statistics" => (tr("Statistiques"), tr("Photos par boîtier, par année, par note…")),
        "list_collections" => (tr("Collections"), tr("Albums, ensembles et collections dynamiques.")),
        "list_rule_sets" => (tr("Règles de rangement"), tr("Jeux de règles enregistrés.")),
        "list_frame_presets" => (tr("Cadres"), tr("Modèles et préréglages de cadre.")),
        _ => (tr("Activité des agents"), tr("Dernières actions des agents, et ce qui peut s'annuler.")),
    };
    RESOURCES.iter().map(|(uri, tool)| {
        let (title, about) = text(tool);
        json!({"uri": uri, "name": uri.rsplit('/').next(), "title": title, "description": about, "mimeType": "application/json"})
    }).collect()
}

/// Outil qui donne cette ressource.
pub fn tool_of(uri: &str) -> Option<&'static str> {
    RESOURCES.iter().find(|r| r.0 == uri).map(|r| r.1)
}

pub fn prompts() -> Value {
    let arg = |name: &str, d: &str, required: bool| json!({"name": name, "description": d, "required": required});
    json!([
        {"name": "sort_card", "title": tr("Trier une carte"), "description": tr("Importer une carte, puis repérer les meilleures photos et les ratées."), "arguments": [
            arg("destination", tr("Dossier où copier les photos, chemin complet."), false),
            arg("subject", tr("Ce qui a été photographié, pour les mots-clés."), false),
        ]},
        {"name": "client_selection", "title": tr("Préparer une sélection pour un client"), "description": tr("Choisir les meilleures photos d'un sujet et les réunir dans une collection."), "arguments": [
            arg("client", tr("Nom du client ou du projet."), true),
            arg("count", tr("Nombre de photos, 20 si absent."), false),
            arg("where", tr("Dossier, collection, dates ou mots-clés où chercher."), false),
        ]},
        {"name": "frame_best", "title": tr("Encadrer les 5 étoiles"), "description": tr("Créer une image encadrée de chaque photo à 5 étoiles."), "arguments": [
            arg("preset", tr("Préréglage ou modèle (list_frame_presets) ; polaroid si absent."), false),
            arg("folder", tr("Dossier de sortie, chemin complet ; celui du préréglage si absent."), false),
        ]},
    ])
}

/// Texte d'un prompt ; `Err` : inconnu, ou argument manquant.
pub fn prompt(name: &str, args: &Value) -> Result<Value, String> {
    let get = |k: &str| args[k].as_str().map(str::trim).filter(|t| !t.is_empty());
    let text = match name {
        "sort_card" => {
            let to = get("destination").map_or_else(|| tr("Demande-moi d'abord dans quel dossier copier.").to_string(), |d| tf!("Copie-les dans « {dossier} ».", dossier = d));
            let about = get("subject").map(|s| tf!("Sujet : {sujet}. Propose des mots-clés adaptés.", sujet = s)).unwrap_or_default();
            tf!("Trie la carte photo branchée, avec ShelfCraft.\n\
1. list_volumes puis read_volume : dis-moi combien de photos sont nouvelles, et de quels jours.\n\
2. import_photos avec les nouvelles. {destination} J'accepte dans l'app ; suis l'avancement avec import_status.\n\
3. Une fois l'import fini, regarde toutes les photos avec contact_sheet, par planches de trente, dans l'ordre de prise de vue.\n\
4. Repère les séries : dans chacune, garde la plus réussie. Vérifie la netteté et les yeux avec view_photos, en 1024 pixels, avant de décider.\n\
5. mark_photos : pick pour les meilleures, reject seulement pour les ratées évidentes (floues, noires, déclenchées par erreur). Dans le doute, ne marque rien.\n\
6. Montre-moi les meilleures avec show_photos et résume tes choix en quelques lignes. {sujet}\n\
Ne déplace, ne renomme et ne supprime rien.", destination = to, sujet = about)
        }
        "client_selection" => {
            let client = get("client").ok_or_else(|| tf!("argument manquant : {nom}", nom = "client"))?;
            let n = get("count").unwrap_or("20");
            let place = get("where").map_or_else(|| tr("Demande-moi où chercher si ce n'est pas évident.").to_string(), |w| tf!("Cherche ici : {lieu}.", lieu = w));
            tf!("Prépare une sélection de {n} photos pour « {client} », avec ShelfCraft.\n\
1. {lieu} Utilise get_library puis search_photos. Écarte les photos rejetées.\n\
2. Regarde-les avec contact_sheet, puis les finalistes avec view_photos.\n\
3. Varie les cadrages et les sujets : pas deux photos presque identiques. À qualité égale, préfère celles que j'ai déjà bien notées.\n\
4. edit_collection crée l'album « {client} », fill_collection le remplit. Ne change pas mes notes.\n\
5. Montre-moi le résultat avec show_photos, et dis-moi en une phrase pourquoi tu as gardé chacune des plus importantes.", n = n, client = client, lieu = place)
        }
        "frame_best" => {
            let preset = get("preset").unwrap_or("polaroid");
            let to = get("folder").map_or_else(|| tr("Si le préréglage n'a pas de dossier de sortie, demande-le-moi.").to_string(), |d| tf!("Écris les images dans « {dossier} ».", dossier = d));
            tf!("Encadre mes photos à 5 étoiles, avec ShelfCraft.\n\
1. search_photos avec rating_min 5 : dis-moi combien il y en a. S'il y a un RAW et son JPEG, ne prends que le JPEG.\n\
2. preview_frame avec « {modèle} » sur une photo horizontale et une verticale. Montre-moi ce que cela donne et signale les avertissements.\n\
3. Quand je confirme, make_frames pour toutes. {dossier} J'accepte dans l'app ; frames_status donne l'avancement.\n\
Les originaux ne changent pas.", modèle = preset, dossier = to)
        }
        _ => return Err(tf!("prompt inconnu : {nom}", nom = name)),
    };
    Ok(json!({"messages": [{"role": "user", "content": {"type": "text", "text": text}}]}))
}
