# ShelfCraft

**Trier ses photos très vite, là où elles sont, hors ligne et sans compte.**

ShelfCraft est une application native de bibliothèque photo, écrite surtout en Rust (egui), pour macOS sur puce Apple. Elle indexe les photos dans leurs dossiers, ne les enferme jamais dans une bibliothèque à elle, et permet de les trier, les noter et les étiqueter au clavier. Notes, couleurs et mots-clés sont écrits dans des fichiers XMP à côté des photos, pour que les autres apps les relisent.

*[Read in English](README.md)*

Version 0.3.0. Projet indépendant, dans les conventions de la suite ArtCraft, non affilié à ArtCraft.

---

## Vos photos ne sont jamais modifiées

ShelfCraft ne change ni le contenu, ni le nom, ni la date, ni l'emplacement d'une photo, et n'en supprime aucune, sur une carte mémoire non plus. Pour vos photos, l'app n'écrit qu'à quatre endroits :

| Quoi | Où |
|---|---|
| Catalogue et réglages | `~/Library/Application Support/ShelfCraft` |
| Vignettes (elles se refont si on les supprime) | `~/Library/Caches/ShelfCraft` |
| Fichiers `.xmp` | à côté des photos notées |
| Copies faites par un import | dans le dossier choisi, sans jamais remplacer un fichier |

Les tests automatiques comparent l'empreinte des photos avant et après les opérations.

## Ce que fait l'app

- **Formats** : RW2, CR2, CR3, DNG, HEIC, JPEG, PNG, TIFF. Les RAW s'affichent avec l'aperçu JPEG rangé dans le fichier ; ShelfCraft ne les développe pas.
- **Dossiers sur place** : ajoutez un dossier, ses sous-dossiers suivent. Les changements faits dans le Finder ou par une autre app apparaissent tout seuls.
- **Disques externes** : reconnus par leur identifiant, pas par leur nom. Débranché, un disque garde ses photos, ses vignettes et ses notes à l'écran ; les XMP en attente sont écrits quand il revient.
- **Import** : cartes et disques branchés, avec copie vérifiée, sous-dossiers et renommage facultatifs (voir plus bas).
- **Vues** : grille, loupe avec zoom, comparaison de deux photos au zoom lié, ensemble de plusieurs photos, plein écran, pellicule.
- **Collections** : albums, ensembles, collections dynamiques qui se remplissent seules, collection rapide (voir plus bas).
- **Piles** : un RAW et son JPEG de même nom sont groupés ; `⌘G` empile les photos de votre choix.
- **Panneaux** : à déplacer, empiler, mettre en onglets, replier ou détacher, avec des espaces de travail à enregistrer.
- **Tri au clavier** : les raccourcis de Lightroom Classic, modifiables. Les chiffres marchent sans Maj sur un clavier AZERTY.
- **Filtres et tris** : note, drapeau, couleur, type, boîtier, objectif, mot-clé, dates, et recherche dans tout : nom, mots-clés, boîtier, objectif, dossier, collections.
- **Historique** : les notes, drapeaux, couleurs, rotations et mots-clés s'annulent avec ⌘Z, y compris ceux posés par un agent IA.
- Interface en français et en anglais, thème sombre, clair ou celui du système.

### Raccourcis principaux

| Touche | Action |
|---|---|
| `P` `X` `U` | retenir, rejeter, retirer le drapeau |
| `1` à `5`, `0` | étoiles, aucune étoile |
| `6` `7` `8` `9` | rouge, jaune, vert, bleu |
| Verr. Maj | une fois enclenché, passe à la photo suivante après chaque note |
| `G` `E` `C` `N` `F` | grille, loupe, comparaison, ensemble, plein écran |
| Tab, `F7` `F8` | masquer tous les panneaux, ceux de gauche, ceux de droite |
| `I` | infos sur la photo : jeu 1, jeu 2, aucune |
| `B` | ajouter à la collection rapide, ou retirer |
| `⌘G` `⇧⌘G` `S` | empiler, défaire la pile, l'ouvrir ou la fermer |
| Espace, `Z` | ouvrir puis zoomer, zoom 100 % |
| `⌘[` `⌘]` | pivoter (sur AZERTY, les deux touches à droite du P) |
| `⌘K` | ajouter des mots-clés (`Lieu\|Paris` crée une hiérarchie) |
| `⌘F` | rechercher partout (Échap revient où vous étiez) |
| `⇧⌘I` | importer des photos |
| `⌘Z` `⇧⌘Z` | annuler, rétablir |

La liste complète est dans « Aide › Raccourcis clavier… ».

## Organiser

**Collections.** Une photo peut être dans plusieurs collections ; son fichier ne bouge pas. Pour en remplir une, glissez des photos sur son nom, ou passez par le clic droit. `Suppr` retire une photo de la collection affichée, jamais du disque. Une collection dynamique réunit les photos qui remplissent ses critères, par exemple « 5 étoiles, Lumix, depuis janvier » : elle part des filtres en cours. « Fichier › Exporter les collections… » les enregistre dans un fichier JSON, à relire sur un autre Mac.

**Piles.** Une pile fermée montre sa couverture : la noter ne note qu'elle. Ouvrez la pile pour noter les autres. Pour ne pas grouper les RAW et leurs JPEG : « Photo › Piles ».

**Comparaison (`C`).** À gauche la sélection, à droite la candidate. `←` `→` changent la candidate, `↑` la garde comme sélection, `↓` échange les deux. La photo encadrée reçoit les notes.

**Ensemble (`N`).** Toutes les photos choisies à l'écran. La croix en retire une de l'ensemble.

**Panneaux.** Tirez un panneau par son onglet pour le déplacer. Quatre espaces sont fournis : Par défaut, Tri, Organisation, Cadres. Le menu en haut à droite en enregistre d'autres et rétablit celui que vous avez dérangé.

## Importer depuis une carte ou un disque

Branchez une carte ou un disque : ShelfCraft propose l'import. La fenêtre s'ouvre aussi avec `⇧⌘I`, sur n'importe quel dossier.

1. Les photos sont rangées par jour. Celles déjà importées sont grisées et décochées. Cochez par photo, par jour, par type, ou tout ; Maj + clic coche une suite.
2. Choisissez « Copier dans un dossier » (une carte) ou « Indexer sur place » (un disque qui garde ses photos, rien n'est copié).
3. Pour une copie, choisissez la destination et, si vous voulez, des sous-dossiers comme `{année}/{année}-{mois}-{jour}`.
4. « Renommer les copies » est décoché à chaque ouverture. Une fois coché, un modèle comme `{date}_{projet}_{compteur}` s'applique, et l'aperçu montre les vrais noms.
5. Cliquez sur « Importer » : le tri peut commencer dès la première vignette.

À savoir :

- Chaque copie est relue sur le disque et comparée à l'original. Un import interrompu ne laisse aucune photo incomplète ; relancez-le, ce qui est déjà copié est reconnu.
- Si un nom est déjà pris, un numéro est ajouté. Rien n'est remplacé.
- Le fichier XMP et le JPEG de même nom suivent leur RAW et prennent le même nom.
- **Les vidéos ne sont pas importées** : copiez-les avant de formater la carte.
- Le dossier de destination rejoint la bibliothèque, avec les photos qu'il contient déjà.
- « Imports récents », à gauche, garde les imports des 30 derniers jours. L'historique complet est dans « Fichier › Historique des imports… ».
- Pour chaque disque : toujours proposer, indexer sur place ou ignorer (clic droit sur son nom). Fenêtre, bandeau ou rien du tout : « Préférences › Import ».

## Avec Lightroom, LightCraft et les autres

Les notes vont dans un fichier `.xmp` du même nom que la photo, avec les champs de Lightroom Classic (`xmp:Rating`, `xmp:Label`, `tiff:Orientation`, `dc:subject`, `lr:hierarchicalSubject`). Les XMP existants sont relus, et ce que ShelfCraft ne gère pas, comme les réglages de développement, n'est pas modifié.

À savoir :

- **Lightroom Classic ne lit les fichiers `.xmp` que pour les RAW** (RW2, CR2, CR3). Pour un JPEG, un HEIC ou un DNG, il lit seulement les métadonnées rangées *dans* le fichier, que ShelfCraft ne touche pas. Les notes de ces photos restent donc invisibles dans Lightroom Classic jusqu'à la V0.6.
- Si Lightroom connaît déjà la photo, demandez-lui de relire le XMP : « Métadonnées › Lire les métadonnées à partir du fichier ».
- Une photo rejetée a la note `-1`, convention de Lightroom. « Retenue » n'a pas de champ commun : LightCraft la relit, Lightroom non.
- LightCraft ignore la rotation écrite dans un XMP.
- Lightroom en français attend « Rouge », « Jaune »… : le choix est dans « Préférences › Métadonnées (XMP) ».
- Si un RAW et un JPEG portent le même nom, `IMG_1.xmp` appartient au RAW et `IMG_1.JPG.xmp` au JPEG.

## Installer

Il faut un Mac à puce Apple (M1 ou plus récent) et macOS 11 ou plus récent.

1. Téléchargez `ShelfCraft-<version>.zip` depuis la **[dernière version](https://github.com/mael-lczz/ShelfCraft/releases/latest)** et ouvrez-le.
2. Glissez **ShelfCraft** dans **Applications**, puis double-cliquez dessus.
3. L'app n'est pas notariée par Apple. Si macOS la bloque, autorisez-la dans « Réglages Système › Confidentialité et sécurité » (« Ouvrir quand même »).

Au premier accès à certains dossiers ou à un disque externe, macOS demande une autorisation : acceptez-la.

## Compiler soi-même

Les commandes se tapent une par une dans l'app Terminal.

1. Installez les outils d'Apple, si ce n'est pas déjà fait :

   ```bash
   xcode-select --install
   ```

2. Installez Rust 1.95 ou plus récent en suivant [rustup.rs](https://rustup.rs).
3. Téléchargez le code :

   ```bash
   git clone https://github.com/mael-lczz/ShelfCraft.git
   ```

4. Entrez dans son dossier :

   ```bash
   cd ShelfCraft
   ```

5. Fabriquez l'app :

   ```bash
   cargo xtask bundle
   ```

6. Ouvrez le dossier `dist`, glissez **ShelfCraft** dans **Applications**, puis double-cliquez dessus.

Pour la lancer sans la fabriquer : `cargo run --release`. `packaging/macos/release.sh` fabrique le zip publié dans les versions.

## Brancher Claude (MCP)

ShelfCraft contient un serveur MCP : Claude peut chercher vos photos, les voir en basse définition et les noter dans l'app ouverte, sous vos yeux.

### Le plus simple

1. Glissez ShelfCraft dans **Applications** et ouvrez-la : les agents retiennent l'emplacement de l'app.
2. Dans l'app : « Préférences… » (`⌘,`) › « Agents IA (MCP) ». Les agents installés sont listés.
3. Connectez Claude Desktop ou Claude Code.
4. Quittez complètement Claude (`⌘Q`) et rouvrez-le.
5. Demandez par exemple : « Trouve mes photos de novembre dans ShelfCraft et mets 4 étoiles aux plus nettes ».

### À la main, Claude Desktop

1. Dans les réglages de Claude, page « Développeur », cliquez sur « Modifier la configuration ». Ouvrez le fichier `claude_desktop_config.json` avec TextEdit.
2. Ajoutez ShelfCraft. Si le fichier contient déjà `mcpServers`, ajoutez seulement la partie `"shelfcraft"`.

   ```json
   {
     "mcpServers": {
       "shelfcraft": {
         "command": "/Applications/ShelfCraft.app/Contents/MacOS/ShelfCraft",
         "args": ["mcp"]
       }
     }
   }
   ```

3. Enregistrez, quittez Claude (`⌘Q`) et rouvrez-le.

### À la main, Claude Code

```bash
claude mcp add --scope user shelfcraft -- /Applications/ShelfCraft.app/Contents/MacOS/ShelfCraft mcp
```

Puis, dans Claude Code, `/mcp` doit montrer `shelfcraft`.

### Ce que l'agent peut faire

| Outil | Rôle |
|---|---|
| `get_library` | disques, dossiers, boîtiers, objectifs, mots-clés |
| `search_photos` | chercher et filtrer, avec les critères de la barre de filtres |
| `get_photos` | toutes les métadonnées d'une photo |
| `view_photos` | voir les photos en basse définition |
| `mark_photos` | note, drapeau, couleur, mots-clés, rotation |
| `list_collections` | collections et critères des dynamiques |
| `edit_collection` | créer ou modifier un album, un ensemble, une collection dynamique |
| `fill_collection` | ajouter des photos à un album, ou les en retirer |
| `delete_collection` | proposer une suppression, que vous acceptez ou refusez dans l'app |
| `stack_photos` | empiler, défaire, ouvrir, fermer, choisir la couverture |
| `save_metadata` | écrire les XMP en attente |
| `list_volumes` | cartes et disques branchés |
| `read_volume` | contenu d'une carte ou d'un dossier, avant l'import |
| `import_photos` | proposer un import, que vous acceptez ou refusez dans l'app |
| `import_status` | réponse, avancement et historique des imports |
| `undo` | annuler la dernière modification, si elle vient d'un agent |

Aucun outil ne supprime, ne déplace ni ne modifie une photo, et aucun import ne commence sans votre accord dans l'app. Le canal entre l'agent et l'app est local (`127.0.0.1`) et protégé par un jeton. `ShelfCraft mcp --headless` fait marcher les outils sans ouvrir l'app, sauf l'import.

## Confidentialité

ShelfCraft ne contacte jamais Internet. Un agent connecté, lui, peut transmettre à son service d'IA les aperçus et les métadonnées qu'il demande, position GPS comprise.

## Tester et mesurer

```bash
cargo test --workspace
```

```bash
cargo clippy --workspace --all-targets
```

```bash
cargo xtask bench chemin/vers/un/dossier
```

Le bench lit le dossier sans rien y écrire ; son catalogue est temporaire. Mesures sur un MacBook Pro 14" M5 Pro, 1 000 RW2 sur le disque interne, fichiers déjà en mémoire cache :

| Mesure | Résultat | Cible |
|---|---|---|
| Première vignette | 0,02 s | < 1 s |
| 1 000 RAW indexés avec vignettes | 1,1 s | < 20 s |
| Loupe, image de 1 920 px | 7 ms | < 50 ms |
| Loupe, écran Retina, sans préchargement | 54 ms | < 50 ms |
| Mémoire au plus haut | 217 Mo | |

En usage normal, les photos voisines sont préparées d'avance.

## Code

| Dossier | Rôle |
|---|---|
| `crates/core` | Modèle, filtres, tris, modèles de noms, réglages, traductions |
| `crates/media` | Lecture des formats, EXIF, aperçus, couleurs, XMP |
| `crates/catalog` | Base SQLite et migrations |
| `crates/engine` | Indexation, import, surveillance, cache, historique, écriture des XMP |
| `crates/platform-macos` | Disques et HEIC (API d'Apple) |
| `crates/mcp` | Serveur MCP, canal avec l'app, connexion aux agents |
| `crates/ui` | Interface egui et tests de bout en bout |
| `apps/shelfcraft` | Lanceur |
| `xtask` | Icônes, bundle macOS, bench |

Les choix techniques sont expliqués dans [DECISIONS.md](DECISIONS.md), les versions dans [CHANGELOG.md](CHANGELOG.md).

## Licence

ShelfCraft est publié sous licence [PolyForm Noncommercial 1.0.0](LICENSE). Vous pouvez l'utiliser, l'étudier, le modifier et le partager à des fins **non commerciales**. Tout usage commercial demande une autorisation.

Les polices, icônes et portions de code venant de projets tiers gardent leur licence : voir [NOTICE.md](NOTICE.md).

© 2026 mael_lczz
