# Versions

## 1.0.0, décembre 2026

Première version stable.

- Image disque `.dmg` : l'app se glisse sur Applications. Le `.zip` reste disponible.
- Recherche d'une nouvelle version sur GitHub, une fois par jour, annoncée en bas de la fenêtre. Rien n'est envoyé ni installé tout seul, et cela se coupe dans « Préférences › Général ».
- README en français et en anglais : installation et première ouverture pas à pas.
- Corrigé : si l'app était coupée à un instant précis à la fin d'un import, une photo copiée pouvait ne pas recevoir ses mots-clés à la reprise.

## 0.9.0, décembre 2026

Un premier lancement guidé, et les finitions avant la 1.0.

- Accueil au premier lancement : langue et thème, premier dossier, raccourcis essentiels, agents IA. Il se passe d'un clic et se retrouve dans le menu Aide.
- Aide-mémoire des raccourcis (`⌘/`), qui suit ceux que vous avez modifiés.
- Menu Aide complété. Un test vérifie que chaque commande se trouve dans un menu.
- Erreurs de fichiers dites simplement, en français et en anglais : disque plein, lecture seule, fichier introuvable…
- Format du catalogue, des règles et des cadres désormais stable : les fichiers écrits par chaque version, de la 0.1 à la 0.8, sont rouverts par un test.
- Corrigé : en anglais, « Sélection » s'affichait « Select » dans Ranger et Renommer.
- Corrigé : texte mal centré dans une bibliothèque vide.

## 0.8.0, décembre 2026

Rapide avec 100 000 photos, et solide quand tout s'arrête.

- Listes, compteurs et mots-clés calculés à côté de l'affichage. Mesuré avec 100 000 vraies photos, sur un MacBook Pro M5 Pro :

| Image la plus longue (cible : 8,3 ms) | 0.7 | 0.8 |
|---|---|---|
| Défilement | 8,3 ms | 2,1 ms |
| Changer un filtre | 32 ms | 3,3 ms |
| Changer de dossier | 32 ms | 1,3 ms |
| Changer le tri | 38 ms | 1,5 ms |
| Noter en avançant | 38 ms | 7,9 ms |
| Tout sélectionner, puis à chaque image | 48 ms | 1,2 ms |
| Noter 100 000 photos | 88 ms, puis 48 ms par image | 23 ms, une fois |
| Pendant l'indexation | 958 images en retard | aucune (sur 9 000 photos) |

- Sauvegarde quotidienne du catalogue, vérification, et retour à une copie (« Fichier › Catalogue et sauvegardes… »). Un catalogue abîmé propose ses sauvegardes au lancement.
- Import coupé net : les copies faites sont gardées et inscrites, le reste est proposé.
- Aperçus de 2 048 pixels gardés pour les disques externes et les images lourdes : visibles disque débranché.
- Vignettes perdues refaites en arrière-plan. Le cache retire d'abord ce qui sert le moins.
- Vignettes préparées d'avance dans le sens du défilement.
- Agents IA : état et sauvegarde du catalogue.
- Le code compile aussi sous Linux et Windows, vérifié à chaque envoi. Aucun paquet n'est fourni pour eux.
- Corrigé : l'app tuée pendant l'écriture d'un XMP pouvait laisser un petit fichier caché à côté de la photo.

## 0.7.0, décembre 2026

Des agents IA qui peuvent presque tout faire, et que l'on suit.

- 18 nouveaux outils, 51 en tout : planche de vignettes, sélection en cours, photos à montrer, dossiers, statistiques, préférences, notes dans les fichiers.
- Trois niveaux de permission : lecture seule, non destructif, tout.
- « Faire confiance pour cette session », dans chaque demande d'accord.
- Panneau « Activité des agents » : chaque action, avec ses photos et la réponse donnée. Annulation action par action, même au milieu des autres, ou d'un bloc.
- Avancement et arrêt des opérations lancées par un agent, dans ce panneau.
- Ressources et demandes toutes prêtes (prompts MCP) : trier une carte, préparer une sélection, encadrer les 5 étoiles.
- Corrigé : annuler un rangement pouvait effacer une note ou une couleur changée depuis.
- Corrigé : `get_photos` coupait sa réponse à 500 photos sans le dire.

## 0.6.0, décembre 2026

Travailler en masse, et retirer les doublons. Première version qui peut écrire dans une photo, toujours après une confirmation.

- Rotation dans les fichiers : seule la balise d'orientation des JPEG, TIFF et DNG change. Pour les RAW, HEIC et PNG, elle va dans le XMP.
- Notes, couleurs et mots-clés dans les JPEG, HEIC et DNG, pour Lightroom. Désactivé au départ, à activer par type de fichier.
- Renommage par lots (`F2`), avec les modèles de l'import, l'aperçu des vrais noms, les XMP et les paires RAW + JPEG.
- Doublons (`⇧⌘D`) : copies identiques et exports ressemblants, côte à côte, avec une photo proposée à garder. Corbeille ou simple rejet, notes réunies sur la photo gardée.
- Journal des opérations : tout s'annule. Une photo réécrite redevient identique à l'octet près.
- Agents IA : renommage, rotation et doublons, après accord dans l'app.
- Corrigé : dans un HEIC d'iPhone, les notes lues pouvaient être celles d'une image annexe.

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
