# Versions

## 0.5.0, décembre 2026

Encadrer ses photos, pour les réseaux, un site ou un portfolio.

- Espace « Cadres » (`⇧⌘F`) : aperçu en direct, peint par le même moteur que le fichier.
- Six modèles de départ, tout est réglable : marges, fond (choisi ou tiré de la photo), coins, ombre, textes.
- Textes à variables, avec police, graisse, taille et couleur par ligne. Une information absente disparaît proprement.
- Noms d'appareils à votre goût, polices importées, et vos logos, associés à une marque ou à un boîtier.
- Proportions et tailles pour Instagram, les stories et le web. JPEG, PNG, WebP, AVIF, en sRGB ou Display P3.
- Informations de prise de vue conservées ou non, position GPS retirée d'office ; reprise depuis le RAW si l'export les a perdues.
- Préréglages à enregistrer, dupliquer, exporter ; export de toute une sélection (`⇧⌘E`). Toujours de nouveaux fichiers.
- Agents IA : voir un cadre, enregistrer un préréglage, proposer un export.
- Corrigé : la barre d'indexation pouvait rester affichée alors que tout était lu.

## 0.4.0, décembre 2026

Ranger par règles. Première version qui déplace des fichiers, toujours après une confirmation.

- Règles « si… alors… » : 21 critères, cinq actions (déplacer, copier, collection, mot-clé, couleur), dossiers à variables.
- Plusieurs jeux de règles, enregistrés en TOML lisible, à importer et exporter.
- Simulation avant / après : conflits, disques absents et photos non classées à part.
- Déplacement avec les XMP et les paires RAW + JPEG. Vers un autre disque : copie vérifiée, puis original à la Corbeille.
- Journal des rangements : chacun s'annule en entier, même après un redémarrage ou un arrêt brutal.
- Déplacement à la main vers un dossier (`⇧⌘M`), et rangement proposé à la fin d'un import.
- Agents IA : règles, simulations, rangement photo par photo et annulation, après accord dans l'app.

## 0.3.0, décembre 2026

Comparer, regrouper et retrouver.

- Comparaison de deux photos au zoom lié (`C`), ensemble de plusieurs photos (`N`).
- Collections, ensembles, collections dynamiques et collection rapide (`B`), avec export et import en JSON.
- Piles : RAW et JPEG groupés d'office, piles à la main (`⌘G`), couverture au choix.
- Recherche partout (`⌘F`) : nom, mots-clés, boîtier, objectif, dossier, collections.
- Panneaux à déplacer, mettre en onglets, replier ou détacher ; espaces de travail à enregistrer.
- Infos sur la photo en deux jeux (`I`) et panneau des métadonnées à composer.
- `Tab` masque et rend tous les panneaux.
- Agents IA : collections, piles et recherche partout.

## 0.2.0, décembre 2026

Importer depuis les cartes et les disques.

- Cartes et disques détectés quand on les branche : fenêtre, bandeau ou rien, et un choix retenu pour chaque disque. Bouton pour éjecter.
- Fenêtre d'import : photos par jour, déjà importées grisées, sélection par photo, jour ou type.
- Copie vérifiée vers un dossier, avec sous-dossiers facultatifs, ou indexation sur place. Les XMP et les paires RAW + JPEG se suivent.
- Renommage facultatif des copies, avec aperçu des vrais noms et modèles à enregistrer.
- Tri possible pendant l'import, mots-clés à l'import, « Imports récents » et historique.
- Agents IA : voir les disques et le contenu d'une carte, proposer un import, suivre son avancement.
- Corrigé : éjecter un disque pouvait marquer ses photos comme disparues au lieu de débranchées.

## 0.1.0, décembre 2026

Première version.

- Indexation sur place des dossiers et des disques externes, sans jamais modifier une photo.
- RW2, CR2, CR3, DNG, HEIC, JPEG, PNG et TIFF, avec orientation et profil de couleurs.
- Grille, loupe, plein écran, pellicule, panneaux, filtres et tris.
- Tri au clavier avec les raccourcis de Lightroom Classic, avance automatique, annulation.
- Mots-clés hiérarchiques.
- Lecture, fusion et écriture des fichiers XMP.
- Serveur MCP pour Claude et d'autres agents IA.
- Français et anglais, thèmes sombre et clair.
