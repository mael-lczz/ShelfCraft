# ShelfCraft

**Trier ses photos très vite, là où elles sont, sans compte et sans rien envoyer sur Internet.**

ShelfCraft est une application native de bibliothèque photo, écrite surtout en Rust (egui), pour macOS sur puce Apple. Elle indexe les photos dans leurs dossiers, ne les enferme jamais dans une bibliothèque à elle, et permet de les trier, les noter et les étiqueter au clavier. Notes, couleurs et mots-clés sont écrits dans des fichiers XMP à côté des photos, pour que les autres apps les relisent.

*[Read in English](README.md)*

Version 1.0.0. Projet indépendant, dans les conventions de la suite ArtCraft, non affilié à ArtCraft.

---

## Rien ne change sans votre accord

Trier, noter, chercher et comparer ne modifient jamais une photo. Quatre actions touchent à vos fichiers, seulement si vous les demandez : ranger, renommer, écrire dans les photos (rotation ou notes) et mettre des doublons à la Corbeille. Chacune :

- montre ce qu'elle va faire et attend une confirmation, qui dit combien de fichiers sont concernés ;
- est notée dans un journal, et s'annule en entier, même après un redémarrage ;
- ne remplace et n'efface aucun fichier : ce qui doit partir va à la Corbeille ;
- ne recompresse jamais une image.

Pour vos photos, l'app n'écrit qu'ici :

| Quoi | Où |
|---|---|
| Catalogue, sauvegardes et réglages | `~/Library/Application Support/ShelfCraft` |
| Vignettes et aperçus (ils se refont si on les supprime) | `~/Library/Caches/ShelfCraft` |
| Fichiers `.xmp` | à côté des photos notées |
| Copies faites par un import | dans le dossier choisi, sans jamais remplacer un fichier |
| Photos rangées | dans les dossiers donnés par vos règles, ou choisis à la main |
| Orientation et notes, si vous le demandez | dans les photos elles-mêmes (JPEG, TIFF, DNG, HEIC) |
| Images encadrées | dans le dossier choisi à l'export, sous un nom libre |

Les tests automatiques comparent l'empreinte des photos avant et après, et coupent l'app net à chaque étape de chaque opération.

## Ce que fait l'app

- **Formats** : RW2, CR2, CR3, DNG, HEIC, JPEG, PNG, TIFF. Les RAW s'affichent avec l'aperçu JPEG rangé dans le fichier ; ShelfCraft ne les développe pas.
- **Dossiers sur place** : ajoutez un dossier, ses sous-dossiers suivent. Les changements faits dans le Finder ou par une autre app apparaissent tout seuls.
- **Disques externes** : reconnus par leur identifiant, pas par leur nom. Débranché, un disque garde ses photos, ses vignettes et ses notes à l'écran ; les XMP en attente sont écrits quand il revient.
- **Import** : cartes et disques branchés, avec copie vérifiée, sous-dossiers et renommage facultatifs (voir plus bas).
- **Rangement par règles** : « si… alors… », avec simulation, journal et annulation (voir plus bas).
- **Travail de masse** : renommage, rotation et notes dans les fichiers, recherche de doublons (voir plus bas).
- **Cadres** : marge et réglages de prise de vue autour de la photo, pour les réseaux ou un site (voir plus bas).
- **Vues** : grille, loupe avec zoom, comparaison de deux photos au zoom lié, ensemble de plusieurs photos, plein écran, pellicule.
- **Collections** : albums, ensembles, collections dynamiques qui se remplissent seules, collection rapide (voir plus bas).
- **Piles** : un RAW et son JPEG de même nom sont groupés ; `⌘G` empile les photos de votre choix.
- **Panneaux** : à déplacer, empiler, mettre en onglets, replier ou détacher, avec des espaces de travail à enregistrer.
- **Tri au clavier** : les raccourcis de Lightroom Classic, modifiables. Les chiffres marchent sans Maj sur un clavier AZERTY.
- **Filtres et tris** : note, drapeau, couleur, type, boîtier, objectif, mot-clé, dates, et recherche dans tout : nom, mots-clés, boîtier, objectif, dossier, collections.
- **Historique** : les notes, drapeaux, couleurs, rotations et mots-clés s'annulent avec ⌘Z, y compris ceux posés par un agent IA.
- Interface en français et en anglais, thème sombre, clair ou celui du système.

### Raccourcis principaux

Au premier lancement, un court accueil propose la langue, le thème, un premier dossier et ces raccourcis. Il se retrouve dans le menu « Aide ».

| Touche | Action |
|---|---|
| `⌘/` | aide-mémoire de tous les raccourcis |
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
| `⇧⌘R` | ranger par règles |
| `⇧⌘M` | déplacer vers un dossier |
| `F2` | renommer les fichiers |
| `⇧⌘D` | chercher les doublons |
| `⇧⌘F` `⇧⌘E` | cadres, exporter les cadres |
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

## Ranger par règles

« Fichier › Ranger par règles… » (`⇧⌘R`) range la sélection, un dossier, une collection ou toute la bibliothèque. Un clic droit sur un dossier ou une collection ouvre la même fenêtre.

1. À gauche, écrivez vos règles. Une règle a des conditions (boîtier, objectif, date, ISO, note, mot-clé…) et une action : déplacer, copier, ajouter à une collection, ajouter un mot-clé ou mettre une couleur.
2. Le dossier de destination accepte des variables : `Photos/{année}/{boîtier}`, `Clients/{mot-clé:Client}`. Cette dernière prend ce qui suit `Client|` dans les mots-clés de la photo.
3. À droite, le tableau montre où irait chaque photo. **Rien n'a encore bougé.** Les conflits, les photos en attente d'un disque et celles qu'aucune règle ne prend sont dans des onglets à part.
4. Cliquez sur « Appliquer », puis confirmez.

À savoir :

- Les règles s'appliquent dans l'ordre. Soit la première qui correspond gagne, soit toutes s'appliquent ; une photo n'est alors déplacée qu'une fois.
- Un RAW, son JPEG et leurs XMP vont toujours ensemble, d'après le RAW. Notes et collections suivent.
- Si un nom est déjà pris, un numéro est ajouté, ou la photo reste où elle est : à vous de choisir.
- Vers un autre disque, chaque copie est relue et comparée, puis l'original va à la Corbeille. Un disque débranché met la règle en attente.
- Une photo sans date de prise de vue utilise celle du fichier ; le tableau le signale.
- `⌘Z` annule le dernier rangement. « Fichier › Journal des opérations… » annule aussi les anciens, même après avoir quitté l'app ou après un arrêt brutal.
- Pour ranger après chaque import : « Après l'import », dans la fenêtre d'import. La simulation s'ouvre à la fin, et attend votre accord.
- Pour déplacer des photos sans règle : `⇧⌘M`.
- Les règles sont des fichiers TOML lisibles, dans `~/Library/Application Support/ShelfCraft/regles`. Le menu `…` les importe et les exporte.

## Renommer, pivoter, annoter en masse

Choisissez des photos, puis :

- **Renommer** (`F2`) : un modèle comme `{date}_{projet}_{compteur}`, le même qu'à l'import. Le tableau montre chaque nouveau nom. Un RAW, son JPEG et leurs XMP prennent le même nom.
- **Pivoter dans les fichiers** (« Photo › Pivoter dans les fichiers… ») : corrige l'orientation de toute une série, pour toutes les apps. Seule la balise d'orientation des JPEG, TIFF et DNG change. Un RAW n'est jamais modifié : sa rotation va dans son `.xmp`, comme pour un HEIC ou un PNG.
- **Écrire les notes dans les photos** (« Photo › Écrire les notes dans les photos… ») : étoiles, couleurs et mots-clés dans les JPEG, HEIC et DNG. Aucun type n'est coché au départ.

Pour chaque fichier modifié, la nouvelle version est écrite à côté, relue, et son image comparée à l'originale ; elle ne prend sa place qu'ensuite. Les dates et les étiquettes du Finder sont gardées. Annuler rend le fichier d'avant, à l'octet près.

`⌘[` et `⌘]` continuent de n'écrire que dans le `.xmp`. « Inscrire la rotation actuelle » la reporte dans les fichiers.

## Retirer les doublons

« Fichier › Chercher les doublons… » (`⇧⌘D`) réunit les photos en groupes :

- **Identiques** : même contenu, quels que soient le nom et le dossier.
- **Ressemblantes** : la même photo réduite ou recompressée. Un curseur règle la ressemblance. Ces groupes ne sont pas cochés d'office : vérifiez-les.

La photo entourée est celle que l'app propose de garder : le RAW, la plus grande, celle qui a des notes. Cliquez sur une autre pour la garder aussi. Mettez les autres à la Corbeille, ou marquez-les seulement « rejetées ».

À savoir :

- La photo gardée est relue juste avant. Si elle manque, ou si deux copies ne sont plus identiques, rien n'est jeté.
- Un RAW et son JPEG de même nom ne sont pas des doublons. Une rafale non plus : les heures de prise de vue diffèrent.
- Les copies d'un disque débranché sont montrées, mais ne peuvent pas être retirées.
- La recherche tourne en arrière-plan et reprend si vous fermez l'app.
- Un export recadré, tourné ou très retouché n'est pas reconnu.
- `⌘Z` ressort les photos de la Corbeille, tant qu'elle n'est pas vidée. Si macOS refuse, l'app vous dit comment les remettre depuis le Finder.

## Encadrer des photos

« Fichier › Cadres » (`⇧⌘F`) montre la photo dans son cadre. Ce que vous voyez est ce qui sera écrit.

1. Choisissez un modèle : Polaroid, bandeau blanc ou noir, marge uniforme, texte sur la photo, minimal.
2. À droite, réglez les marges, le fond, les coins, l'ombre et les textes. Les mesures sont en pourcentage du petit côté de la photo : le cadre garde ses proportions à toutes les tailles.
3. Dans un texte, les variables prennent les valeurs de la photo : `{boîtier} · {focale} · f/{ouverture} · {vitesse} · ISO {iso}`. Si l'une manque, elle disparaît avec son séparateur ; si toutes manquent, la ligne entière.
4. Choisissez la taille (Instagram, stories, web…), le format et le dossier.
5. Choisissez une ou plusieurs photos, puis « Exporter » (`⇧⌘E`).

À savoir :

- **Rien n'est jamais remplacé** : un export crée de nouveaux fichiers, avec un numéro si le nom est pris.
- La position GPS n'est pas recopiée, sauf si vous le demandez.
- « DC-S5M2 » peut s'afficher « Lumix S5 II » : donnez un nom à chaque appareil dans « Logos et appareils… ».
- ShelfCraft ne fournit aucun logo. Importez les vôtres en SVG ou en PNG, et dites pour quelles marques ou quels boîtiers.
- `{lieu}` vient du mot-clé `Lieu|…` de la photo, ou de ce que vous écrivez.
- Un RAW est encadré à partir de son aperçu intégré ; l'app prévient s'il est petit. Mieux vaut encadrer l'export de Lightroom ou de LightCraft.
- Si cet export a perdu ses informations, l'app propose de reprendre celles du RAW de même nom.
- Le bouton « Enregistrer le préréglage » garde tous les réglages. Les préréglages sont des fichiers TOML, dans `~/Library/Application Support/ShelfCraft/cadres`.

## Sauvegardes et pannes

Une fois par jour, à l'ouverture, ShelfCraft vérifie son catalogue et en garde une copie. Les 7 dernières sont conservées ; ce nombre se règle.

« Fichier › Catalogue et sauvegardes… » permet de vérifier, de sauvegarder tout de suite, et de revenir à une copie. Le catalogue remplacé reste dans la liste. Si le catalogue ne s'ouvre plus, l'app propose ses sauvegardes au lancement.

À savoir :

- **Le catalogue ne contient pas les photos** : elles restent dans vos dossiers. Sauvegardez-les comme d'habitude.
- Si l'app ou le Mac s'arrête d'un coup, le lancement suivant remet tout d'aplomb : une photo n'est jamais à moitié copiée, un XMP jamais à moitié écrit.
- Un import coupé net garde ce qui est copié, et l'app propose de reprendre le reste.
- Un rangement, un renommage ou une réécriture coupés s'annulent depuis « Fichier › Journal des opérations… ».
- Les vignettes effacées par macOS se refont en arrière-plan, sans gêner le tri.
- Les photos déjà ouvertes en grand depuis un disque externe restent visibles en 2 048 pixels quand il est débranché.

## Avec Lightroom, LightCraft et les autres

Les notes vont dans un fichier `.xmp` du même nom que la photo, avec les champs de Lightroom Classic (`xmp:Rating`, `xmp:Label`, `tiff:Orientation`, `dc:subject`, `lr:hierarchicalSubject`). Les XMP existants sont relus, et ce que ShelfCraft ne gère pas, comme les réglages de développement, n'est pas modifié.

À savoir :

- **Lightroom Classic ne lit les fichiers `.xmp` que pour les RAW** (RW2, CR2, CR3). Pour un JPEG, un HEIC ou un DNG, il lit seulement les métadonnées rangées *dans* le fichier. Pour qu'il voie vos notes, utilisez « Photo › Écrire les notes dans les photos… ».
- Si Lightroom connaît déjà la photo, demandez-lui de relire le XMP : « Métadonnées › Lire les métadonnées à partir du fichier ».
- Une photo rejetée a la note `-1`, convention de Lightroom. « Retenue » n'a pas de champ commun : LightCraft la relit, Lightroom non.
- LightCraft ignore la rotation écrite dans un XMP. « Pivoter dans les fichiers… » la lui montre pour les JPEG, TIFF et DNG.
- Lightroom en français attend « Rouge », « Jaune »… : le choix est dans « Préférences › Métadonnées (XMP) ».
- Lightroom ne suit pas une photo déplacée ou renommée par une autre app : il la dit manquante, et il faut lui montrer son nouveau dossier.
- Si un RAW et un JPEG portent le même nom, `IMG_1.xmp` appartient au RAW et `IMG_1.JPG.xmp` au JPEG.

## Installer

Il faut un Mac à puce Apple (M1 ou plus récent) et macOS 11 ou plus récent.

1. Téléchargez `ShelfCraft-<version>.dmg` depuis la **[dernière version](https://github.com/mael-lczz/ShelfCraft/releases/latest)** et ouvrez-le.
2. Glissez **ShelfCraft** sur le dossier **Applications**, à côté.
3. Ouvrez **ShelfCraft** depuis Applications.

L'app n'est pas notariée par Apple. La première fois, macOS refuse donc de l'ouvrir. Pour l'autoriser :

1. Fermez le message de macOS.
2. Ouvrez « Réglages Système › Confidentialité et sécurité » et descendez jusqu'à « Sécurité ».
3. À côté de « ShelfCraft a été bloquée », cliquez sur « Ouvrir quand même », puis confirmez.

Cela ne se fait qu'une fois par version. Le `.zip` contient la même app, sans l'image disque.

**Mettre à jour.** Une fois par jour, ShelfCraft demande à GitHub s'il existe une nouvelle version et l'annonce en bas de la fenêtre. Rien ne se télécharge ni ne s'installe tout seul : quittez ShelfCraft, puis remplacez l'app dans Applications. Le catalogue et les réglages sont gardés. Pour couper cette vérification : « Préférences › Général ».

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

Pour la lancer sans la fabriquer : `cargo run --release`. `packaging/macos/release.sh` fabrique le `.dmg` et le `.zip` publiés dans les versions ; `SHELFCRAFT_DIST=<dossier>` les écrit ailleurs que dans `dist`.

## Brancher Claude (MCP)

ShelfCraft contient un serveur MCP : Claude peut chercher vos photos, les voir en basse définition, les trier et les ranger dans l'app ouverte, sous vos yeux.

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

Vous choisissez jusqu'où vont les agents dans « Préférences › Agents IA (MCP) » :

| Niveau | Ce qu'il permet |
|---|---|
| Lecture seule | chercher, voir, simuler |
| Non destructif | aussi noter, trier, organiser en collections ; rien dans les fichiers photo |
| Tout | aussi importer, déplacer, renommer, réécrire, encadrer et mettre à la Corbeille |

Le signe ✋ marque ce qui attend votre accord dans l'app, à chaque fois. La fenêtre montre ce qui va changer, et la touche Entrée ne suffit pas à accepter. La case « Faire confiance pour cette session » évite les questions suivantes, pour cet agent et jusqu'à la fermeture de ShelfCraft.

Entre parenthèses, le niveau d'un outil quand il diffère de celui de son groupe.

**Chercher et voir** (niveau lecture seule)

| Outil | Rôle | Exemple de demande |
|---|---|---|
| `get_library` | disques, dossiers, boîtiers, objectifs, mots-clés | « Qu'y a-t-il dans ma bibliothèque ? » |
| `get_statistics` | photos par boîtier, année, mois, note… | « Combien de photos par an avec le Lumix ? » |
| `search_photos` | chercher et filtrer, avec les critères de la barre de filtres | « Trouve les 4 étoiles de novembre. » |
| `get_photos` | toutes les métadonnées d'une photo | « À quelle vitesse a été prise celle-ci ? » |
| `contact_sheet` | jusqu'à 30 vignettes en une image | « Repère les séries dans ce dossier. » |
| `view_photos` | voir des photos en basse définition, jusqu'à 1 600 pixels | « Laquelle de ces trois est la plus nette ? » |
| `get_selection` | ce que vous regardez et avez sélectionné | « Que penses-tu de ces photos ? » |

**Montrer et trier** (niveau non destructif)

| Outil | Rôle | Exemple de demande |
|---|---|---|
| `show_photos` | afficher des photos dans l'app | « Montre-moi les plus nettes. » |
| `mark_photos` | note, drapeau, couleur, mots-clés, rotation | Mets 4 étoiles et « Lieu\|Paris ». |
| `save_metadata` | écrire les XMP en attente | « Enregistre les métadonnées. » |
| `stack_photos` | empiler, défaire, ouvrir, fermer, choisir la couverture | « Empile cette rafale. » |
| `set_preferences` | langue, thème, tri, affichage | « Passe en thème clair. » |

**Collections** (niveau non destructif)

| Outil | Rôle | Exemple de demande |
|---|---|---|
| `list_collections` | collections et critères des dynamiques (lecture) | « Quelles collections ai-je ? » |
| `edit_collection` | créer ou modifier un album, un ensemble, une collection dynamique | « Crée une collection des 5 étoiles de 2026. » |
| `fill_collection` | ajouter des photos à un album, ou les en retirer | Ajoute-les à « Portfolio ». |
| `delete_collection` | supprimer une collection ✋ | Supprime « Essais ». |

**Dossiers et disques** (niveau non destructif)

| Outil | Rôle | Exemple de demande |
|---|---|---|
| `add_folder` | suivre un dossier ✋ | « Ajoute mon dossier Photos. » |
| `remove_folder` | ne plus suivre un dossier ✋ | Retire « Archives ». |
| `relocate_folder` | indiquer où un dossier a été déplacé ✋ | « J'ai déplacé Vosges sur le SSD. » |
| `refresh_folders` | relire les dossiers | « Actualise les dossiers. » |
| `forget_missing` | oublier des photos dont le fichier n'existe plus ✋ | « Oublie les photos manquantes. » |
| `list_volumes` | cartes et disques branchés (lecture) | « Quelle carte est branchée ? » |
| `eject_volume` | éjecter une carte ou un disque ✋ (fichiers) | « Éjecte la carte. » |

**Importer** (niveau tout)

| Outil | Rôle | Exemple de demande |
|---|---|---|
| `read_volume` | contenu d'une carte ou d'un dossier (lecture) | « Combien de nouvelles photos sur la carte ? » |
| `import_photos` | importer ✋ | « Importe celles d'hier dans Photos/2026. » |
| `import_status` | réponse, avancement et historique (lecture) | « L'import est-il fini ? » |

**Ranger, renommer, réécrire** (niveau tout)

| Outil | Rôle | Exemple de demande |
|---|---|---|
| `list_rule_sets` | jeux de règles enregistrés (lecture) | « Montre mes règles. » |
| `save_rule_set` | créer ou modifier un jeu de règles (non destructif) | « Écris une règle par année et par boîtier. » |
| `delete_rule_set` | supprimer un jeu de règles ✋ (non destructif) | Supprime la règle « Essai ». |
| `simulate_rules` | simuler un rangement par règles (lecture) | « Où iraient les photos de cet import ? » |
| `simulate_move` | simuler un rangement photo par photo (lecture) | « Sépare portraits et paysages. » |
| `simulate_rename` | simuler un renommage (lecture) | « Renomme en {date}_{compteur}. » |
| `read_simulation` | lire une simulation, page par page (lecture) | « Montre les conflits. » |
| `apply_simulation` | appliquer un rangement ou un renommage ✋ | « Vas-y, applique. » |
| `rotate_files` | corriger l'orientation dans les fichiers ✋ | « Redresse ces photos. » |
| `write_notes_to_files` | écrire les notes dans les photos ✋ | « Écris mes étoiles dans les JPEG. » |
| `find_duplicates` | chercher les doublons et lire les groupes (lecture) | « Ai-je des doublons ? » |
| `resolve_duplicates` | mettre à la Corbeille ✋, ou marquer rejetées (non destructif) | « Garde le RAW, jette les copies. » |
| `list_operations` | réponse, avancement et journal (lecture) | « Qu'est-ce qui a été déplacé hier ? » |
| `undo_operation` | annuler une opération sur les fichiers ✋ | « Remets tout à sa place. » |

**Cadres** (niveau tout)

| Outil | Rôle | Exemple de demande |
|---|---|---|
| `list_frame_presets` | modèles et préréglages (lecture) | « Quels cadres ai-je ? » |
| `preview_frame` | voir une photo encadrée (lecture) | « Montre-la en polaroid. » |
| `save_frame_preset` | créer ou remplacer un préréglage (non destructif) | Enregistre ce cadre sous « Site ». |
| `delete_frame_preset` | supprimer un préréglage ✋ (non destructif) | Supprime le cadre « Essai ». |
| `make_frames` | exporter des images encadrées ✋ | « Encadre mes 5 étoiles pour Instagram. » |
| `frames_status` | réponse, avancement et fichiers créés (lecture) | « L'export est-il fini ? » |

**Suivi** (niveau non destructif)

| Outil | Rôle | Exemple de demande |
|---|---|---|
| `get_preferences` | préférences et droits des agents (lecture) | « Qu'as-tu le droit de faire ? » |
| `catalog_status` | état du catalogue et sauvegardes (lecture) | « Mon catalogue est-il sauvegardé ? » |
| `back_up_catalog` | vérifier et sauvegarder le catalogue | « Sauvegarde avant de commencer. » |
| `list_activity` | ce que les agents ont fait (lecture) | « Qu'as-tu changé aujourd'hui ? » |
| `undo_action` | annuler une action précise, même ancienne | « Annule seulement les mots-clés. » |
| `stop_action` | arrêter ce qui tourne | « Arrête la recherche de doublons. » |
| `undo` | annuler la dernière modification, si elle vient d'un agent | « Annule. » |
**Ressources** : l'agent peut aussi lire `shelfcraft://library`, `statistics`, `collections`, `rules`, `frames` et `activity`.

**Demandes toutes prêtes** (prompts MCP) : « Trier une carte », « Préparer une sélection pour un client », « Encadrer les 5 étoiles ». Dans Claude Code, tapez `/mcp__shelfcraft__` pour les voir.

**Limites** : 500 photos par page de recherche, 30 vignettes par planche, 12 aperçus par appel (4 au-delà de 1 024 pixels).

### Suivre et annuler

Le panneau « Activité des agents » (menu « Affichage › Panneaux ») montre chaque action : l'heure, l'agent, les photos, votre réponse. Un clic affiche les photos concernées. La flèche annule une action, même si d'autres ont suivi ; « Tout annuler » défait toute une session. Ce que vous avez changé depuis est gardé.

À savoir :

- Voir des photos y est inscrit aussi : ces aperçus partent vers le service d'IA de l'agent.
- Le panneau garde les 2 000 dernières actions. Après un redémarrage de l'app, seules les opérations sur les fichiers s'annulent encore.
- Les photos importées et les images encadrées restent : ce sont de nouveaux fichiers.
- Par ces outils, un agent ne peut ni changer ses propres droits, ni se faire confiance lui-même.

Le canal entre l'agent et l'app est local (`127.0.0.1`) et protégé par un jeton. `ShelfCraft mcp --headless` fait marcher les outils sans ouvrir l'app, sauf ce qui demande votre accord.

## Confidentialité

Vos photos et leurs métadonnées ne quittent jamais votre ordinateur. Le seul accès à Internet est la recherche d'une nouvelle version sur GitHub, une fois par jour : elle n'envoie rien sur vous ni sur vos photos (GitHub voit votre adresse IP, comme tout site web) et se coupe dans « Préférences › Général ». Un agent connecté, lui, peut transmettre à son service d'IA les aperçus et les métadonnées qu'il demande, position GPS comprise.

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
| Loupe, image de 1 920 px | 6 ms | < 50 ms |
| Loupe, écran Retina, sans préchargement | 54 ms | < 50 ms |
| Cadre, aperçu à chaque réglage | 18 ms | |
| Cadre exporté en 2 048 px | 49 ms par photo | |
| Mémoire au plus haut | 216 Mo | |

En usage normal, les photos voisines sont préparées d'avance.

Avec 100 000 vraies photos (RAW, JPEG, HEIC) :

| Mesure | Résultat | Cible |
|---|---|---|
| Ouverture de l'app | 0,3 s | < 1 s |
| Défilement, calcul par image | 0,5 ms, 2,1 ms au pire | < 8,3 ms (120 Hz) |
| Filtrer, trier, changer de dossier | 3,3 ms au pire | < 8,3 ms |
| Noter 100 000 photos d'un coup | une image de 23 ms | < 8,3 ms |
| Mémoire dans la grille, puis en loupe | 0,65 Go, puis 2,2 Go | |

Un défilement lancé à toute vitesse peut encore perdre une image de temps en temps (15 à 19 ms). Pour refaire ces mesures, `cargo xtask library <photos> <dossier> 100000` fabrique la bibliothèque. Sur un disque APFS, elle ne prend que quelques gigaoctets.

## Code

| Dossier | Rôle |
|---|---|
| `crates/core` | Modèle, filtres, tris, modèles de noms, règles, réglages, traductions |
| `crates/media` | Lecture des formats, EXIF, aperçus, couleurs, XMP |
| `crates/catalog` | Base SQLite et migrations |
| `crates/frames` | Rendu des cadres : texte, logos, encodage |
| `crates/engine` | Indexation, import, rangement, cadres, surveillance, cache, historique, écriture des XMP |
| `crates/platform-macos` | Disques, Corbeille et HEIC (API d'Apple) |
| `crates/mcp` | Serveur MCP, canal avec l'app, connexion aux agents |
| `crates/ui` | Interface egui et tests de bout en bout |
| `apps/shelfcraft` | Lanceur |
| `xtask` | Icônes, bundle macOS, bench |

Les choix techniques sont expliqués dans [DECISIONS.md](DECISIONS.md), les versions dans [CHANGELOG.md](CHANGELOG.md).

## Licence

ShelfCraft est publié sous licence [PolyForm Noncommercial 1.0.0](LICENSE). Vous pouvez l'utiliser, l'étudier, le modifier et le partager à des fins **non commerciales**. Tout usage commercial demande une autorisation.

Les polices, icônes et portions de code venant de projets tiers gardent leur licence : voir [NOTICE.md](NOTICE.md).

© 2026 mael_lczz
