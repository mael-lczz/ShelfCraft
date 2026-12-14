# Décisions

Les choix techniques de ShelfCraft et leur raison. Modèle suivi : StoryCraft (structure, style, traductions, serveur MCP, bundle).

## Structure

| Sujet | Choix | Pourquoi |
|---|---|---|
| Langage | Rust partout, sauf le script de l'icône (Python) | Pas de service ni de moteur web à embarquer. Le Rust n'est pas un but en soi : SQLite est en C, et le HEIC passe par macOS |
| Interface | egui et eframe 0.37, rendu wgpu | Comme StoryCraft. Seul ce qui est visible est dessiné |
| `egui_dock` | Pas en V0.1 | La disposition est fixe (dossiers, photos, informations, pellicule) : des panneaux qui s'affichent et se masquent suffisent |
| Moteur commun | L'interface et les agents IA appellent le même `Engine` | Même historique, mêmes règles, et un agent n'attend pas l'interface |
| Un seul programme à la fois | Verrou sur le dossier de données | Deux ShelfCraft sur le même catalogue se contrediraient |
| Erreurs | `unwrap`, `expect` et `panic` refusés par clippy hors des tests | Un fichier abîmé ne doit jamais fermer l'app |

## Bibliothèques

| Besoin | Choix | Écarté |
|---|---|---|
| RAW (RW2, CR2, CR3, DNG) | Lecteurs maison de l'EXIF et de l'aperçu JPEG intégré | `rawler` : licence LGPL, et le développement des RAW est inutile en V0.1 |
| EXIF | Lecteur maison, commun à tous les formats | `kamadak-exif` ne donne pas les aperçus des RAW : il aurait fallu deux lecteurs du même fichier |
| JPEG | `zune-jpeg` | `turbojpeg` : bibliothèque C et outils de compilation en plus |
| PNG, TIFF | `image` | |
| HEIC | ImageIO de macOS, dans `platform-macos` | Le crate `heic` : licence AGPL |
| XMP | `quick-xml` pour repérer nos champs, puis remplacement sur place | `xmp_toolkit` : bibliothèque C++ d'Adobe. Reconstruire le fichier risquerait d'abîmer les données des autres apps |
| Couleurs | `moxcms` | |
| Réduction d'image | `fast_image_resize` | |
| Base | `rusqlite`, SQLite compilé avec l'app | Aucune base Rust n'a la même maturité |
| Surveillance des dossiers | `notify` (FSEvents) | |
| Empreintes | `xxhash-rust` (xxh3), `blake3` dans les tests | |

**Dépendance C** : SQLite est la seule choisie volontairement. Les API d'Apple sont appelées par `objc2`.

## Photos jamais modifiées

- Les photos ne sont ouvertes qu'en lecture. Aucune fonction de l'app ne supprime, ne renomme ni ne déplace une photo.
- Les tests comparent le contenu (blake3) et la date des photos avant et après l'indexation, les notes, la rotation, les mots-clés et l'annulation.
- La rotation ne change que `tiff:Orientation` dans le XMP.

## XMP

- **Seuls nos champs changent.** Leur place est repérée dans le texte, puis eux seuls sont remplacés : le reste garde ses octets. Un XMP illisible ou de forme inattendue n'est pas touché, et l'app le signale.
- **Écriture** dans un fichier temporaire, puis renommage.
- **Fusion** : le catalogue garde la dernière version lue. Si une autre app a changé le XMP entre-temps, chaque champ modifié d'un seul côté est repris, et l'app le signale.
- **RAW et JPEG du même nom** : `IMG_1.xmp` appartient au RAW, comme dans Lightroom ; le JPEG utilise `IMG_1.JPG.xmp`.
- **Drapeaux** : rejetée = `xmp:Rating` à -1, avec les étoiles gardées dans `shelfcraft:rating`. Retenue = `shelfcraft:flag`, et `lc:flag` pour LightCraft.
- **Couleurs** : en anglais par défaut, en français au choix. Les deux sont comprises à la lecture.

### Ce que LightCraft relit

Lu dans son code source. ShelfCraft a aussi complété un XMP écrit par LightCraft : ses réglages de développement sont restés identiques à l'octet près.

| Champ | Relu par LightCraft |
|---|---|
| `xmp:Rating`, -1 compris | oui |
| `lc:flag` | oui |
| `xmp:Label` | oui, noms anglais |
| `dc:subject`, `lr:hierarchicalSubject` | oui |
| `tiff:Orientation` | non : il garde sa propre rotation |
| `shelfcraft:*` | non, mais il les conserve |

La relecture dans la fenêtre de LightCraft et dans Lightroom Classic reste à vérifier à la main.

## Catalogue et cache

- **Catalogue** : `~/Library/Application Support/ShelfCraft/catalogue.sqlite`, en mode WAL, avec des migrations numérotées. Un catalogue venu d'une version plus récente est refusé sans être modifié.
- **Cache** : `~/Library/Caches/ShelfCraft`, 5 Go au plus, réglable. macOS peut le vider : les vignettes se refont. Celles d'un disque débranché reviennent quand il est rebranché.
- **Vignettes** : JPEG de 512 px, rangés par empreinte : une photo déplacée garde la sienne.
- **Empreinte** : xxh3 de la taille, du début et de la fin du fichier. Elle sert à reconnaître une photo déplacée.
- **Disques** : identifiés par leur UUID, jamais par `/Volumes/Nom`.

## Performance

- Rien de ce qui touche au disque ne passe par le fil de l'interface.
- Ordre de travail : ce qui est à l'écran, puis les photos voisines, puis l'indexation.
- Une grande image jusqu'à deux fois trop grande est envoyée telle quelle à la carte graphique, qui la réduit. En loupe Retina, le changement de photo passe ainsi de 85 à 54 ms sans préchargement.

Mesures du 14 décembre 2026, MacBook Pro 14" M5 Pro, version optimisée, fichiers déjà en mémoire cache :

| Mesure | 1 000 RW2 |
|---|---|
| Première vignette | 0,02 s |
| Premier écran de 40 vignettes | 0,07 s |
| Indexation complète | 1,11 s |
| Loupe ajustée, 1 920 px | 7 ms |
| Loupe ajustée, Retina, sans préchargement | 54 ms |
| Loupe 100 %, sans préchargement | 52 ms |
| Mémoire au plus haut | 217 Mo |

Avec 100 000 photos fictives : ouverture en 0,4 s, 1,4 ms de calcul par image au défilement en médiane, 4,8 ms au pire (il faut rester sous 8,3 ms pour 120 Hz). Ce calcul ne compte pas l'affichage par la carte graphique.

## Limites connues

- Les RAW s'affichent avec leur aperçu intégré. Certains sont petits : 960 × 720 sur des DNG de drone DJI.
- CR3 : testé seulement avec un fichier fabriqué, faute de vraie photo.
- DNG ProRAW d'iPhone : aucun fichier d'origine testé.
- Lightroom Classic n'était pas disponible pour les tests.
- macOS seulement. Le code commun est séparé de `platform-macos`, mais rien n'a été essayé sous Windows ou Linux.
- L'app n'est pas notariée par Apple.
