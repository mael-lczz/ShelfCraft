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
| Texte des cadres | `harfrust` et `skrifa`, tracé par `tiny-skia` | Le texte SVG de `resvg` : ni chiffres tabulaires, ni mesure simple d'une ligne |
| Logos SVG | `resvg` | |
| WebP | `webp`, donc libwebp, en C | L'encodeur Rust de `image` : sans perte seulement, donc des fichiers bien plus lourds |
| AVIF | `ravif`, en Rust | |
| Base | `rusqlite`, SQLite compilé avec l'app | Aucune base Rust n'a la même maturité |
| Surveillance des dossiers | `notify` (FSEvents) | |
| Empreintes | `xxhash-rust` (xxh3) pour reconnaître une photo, `blake3` pour comparer des fichiers entiers | |

**Dépendances C** : SQLite et libwebp, choisies volontairement. Les API d'Apple sont appelées par `objc2`.

## Écrire dans les photos

- **Tri et notes** : les photos ne sont ouvertes qu'en lecture. `⌘[` et `⌘]` ne changent que `tiff:Orientation` dans le XMP.
- **Au plus juste** : on ne réécrit pas un fichier, on remplace quelques octets ou on ajoute à la fin (`media/src/patch.rs`). Une forme inattendue est refusée.
- **Dans l'ordre** : nouvelle version à côté, relue sur le disque sans passer par la mémoire, image décodée comparée à l'originale, journal écrit, puis remplacement d'un seul coup. Dates, droits et étiquettes du Finder sont recopiés avant.
- **Annuler à l'octet près** : le journal (migration 5) garde les octets d'avant et les deux empreintes BLAKE3. Si une autre app a modifié le fichier depuis, seule l'orientation est remise ; le reste n'est pas touché.
- **Après une coupure** : l'empreinte dit si le fichier est l'ancien ou le nouveau. Il est toujours entier.
- **RAW** : jamais modifiés, sauf le DNG, qui est un TIFF documenté. **HEIC** : la rotation va dans le XMP, car il range aussi l'orientation de l'image ailleurs que dans l'EXIF.
- **HEIC d'iPhone** : ils contiennent plusieurs XMP. On lit et on écrit celui de l'image principale ; ceux de la carte HDR et de la profondeur ne changent pas.
- **JPEG d'iPhone** : les images rangées après la première (HDR) sont désignées par leur distance, corrigée quand le fichier grandit.
- **Désactivé au départ, et jamais automatique** : écrire dans la photo à chaque étoile donnée ne permettrait ni confirmation, ni compte. C'est une commande à part.
- **Vérifié** sur 21 vraies photos (JPEG, HEIC, DNG) : macOS y lit la même image, les notes et les mots-clés écrits.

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
- **Cache** : `~/Library/Caches/ShelfCraft`, 5 Go au plus, réglable. macOS peut le vider : les vignettes se refont en arrière-plan, sur deux fils au plus et après tout le reste. Celles d'un disque débranché reviennent quand il est rebranché.
- **Deux tailles**, rangées par empreinte, donc une photo déplacée garde les siennes : une vignette de 512 px pour toutes, un aperçu de 2 048 px seulement pour les photos ouvertes en grand et lentes à lire, ou sur un disque qui peut partir. Un aperçu pour chaque photo prendrait 50 Go à 100 000 photos.
- **Purge** : les aperçus d'abord, puis les vignettes, les moins utilisées en premier, celles d'un disque débranché en dernier.
- **Sauvegardes** : `VACUUM INTO`, qui donne un fichier compact et cohérent pendant que l'app écrit. La copie est vérifiée avant de compter, et un catalogue abîmé n'est jamais sauvegardé : il ne chasse pas les bonnes copies.
- **Restauration** au lancement suivant, avant d'ouvrir le catalogue : le remplacer sous une app ouverte demanderait de tout recharger. L'app se relance et attend que l'ancienne ait fini.
- **Empreinte** : xxh3 de la taille, du début et de la fin du fichier. Elle sert à reconnaître une photo déplacée.
- **Disques** : identifiés par leur UUID, jamais par `/Volumes/Nom`.

## Import

- **Copie** : fichier temporaire à côté de la destination, relu sans passer par la mémoire cache et comparé à l'original, puis renommé. Le nom est réservé d'abord : deux programmes ne peuvent pas écrire le même.
- **Ordre d'écriture** : la photo et ses mots-clés d'abord, le journal d'import ensuite. Une photo au journal est tenue pour finie.
- **Coupure** : un petit fichier où l'on n'ajoute qu'à la fin dit quels noms étaient en train d'être donnés. Un groupe à moitié nommé est fini, une copie inachevée est retirée.
- **Déjà importée** : reconnue par son empreinte, gardée même si la photo est ensuite retirée de la bibliothèque.
- **Rien n'est supprimé sur la carte**, et l'app ne le propose pas.
- **Noms** : modèles dans `core/src/rename.rs`, qui serviront au renommage par lots. Les noms de variables français et anglais sont compris dans les deux langues.
- **Renommage** : décoché à chaque ouverture de la fenêtre, pour ne jamais renommer par habitude.
- **Agents IA** : un import demandé par un agent attend un clic. La touche Entrée ne suffit pas, l'utilisateur est peut-être en train de trier. Sans interface, l'import est refusé.
- **Carte ou disque** : une carte a un dossier `DCIM`. Le lecteur SD d'un MacBook Pro se déclare interne : on regarde aussi si le volume est éjectable.

## Organisation

- **Collections et piles** : dans le catalogue seulement (migration 3). Aucun champ XMP commun à Lightroom et LightCraft n'existe pour elles. L'export JSON désigne les photos par disque, dossier et nom.
- **Collection dynamique** : un filtre enregistré, évalué à l'affichage. Son nombre de photos se calcule une collection par image, pour ne jamais retenir l'interface.
- **RAW + JPEG** : groupés à l'affichage d'après leur nom, sans rien écrire. Une pile faite à la main l'emporte.
- **Pile fermée** : une note ne touche que la couverture, comme dans Lightroom.
- **Comparaison et ensemble** : seule la photo active reçoit les notes, même si plusieurs sont choisies.
- **Panneaux** : `egui_dock`, comme StoryCraft. La disposition est dans `disposition.json` ; abîmée ou d'une autre version, elle revient à celle par défaut. Masquer un côté garde de côté la disposition entière.
- **Recherche partout** : tous les mots sont exigés, sans tenir compte des accents ni de la casse, chacun pouvant se trouver dans un champ différent.
- **Agents IA** : ils créent et remplissent des collections, annulables ; en supprimer une demande un clic dans l'app.

## Rangement

- **Journal d'abord** : chaque déplacement est écrit dans le catalogue (migration 4), sur le disque, avant d'être fait. Au démarrage, un rangement interrompu est remis d'aplomb : chaque photo est à un seul endroit, complète, et l'annulation reste possible. Testé en tuant le processus à chaque étape, 205 fois.
- **Jamais d'écrasement** : `renamex_np` avec `RENAME_EXCL` refuse un nom pris, même s'il vient d'apparaître. Sur un disque qui ne le connaît pas, le nom est d'abord réservé par un fichier vide.
- **Autre disque** : copie, relecture sur le disque, comparaison BLAKE3, puis original à la Corbeille. Une copie incomplète porte un nom provisoire.
- **Annuler** : un rangement s'annule en entier, avec une confirmation, et ne se rétablit pas avec `⇧⌘Z` : il suffit de le relancer. Les copies faites vont à la Corbeille. Les notes posées entre-temps restent.
- **RAW + JPEG** : le groupe suit la règle du RAW, sinon une paire pourrait être séparée.
- **Règles** : un fichier TOML par jeu, clés en anglais, disque désigné par son nom et son identifiant. Un fichier illisible est signalé et laissé tel quel.
- **« Toutes les règles s'appliquent »** : le premier déplacement gagne, les autres actions s'additionnent.
- **Après un import** : la simulation s'ouvre, rien n'est appliqué d'office.
- **Agents IA** : ils simulent librement ; appliquer et annuler demandent un clic. Une simulation remplacée ne peut plus être appliquée.

- **Renommage** : une simulation comme une autre, dans le même dossier. Une photo peut prendre le nom qu'une autre quitte ; un échange passe par un nom provisoire. Après une coupure, la réparation va de la dernière photo à la première.

## Doublons

- **Identiques** : même taille, puis même BLAKE3. Relu juste avant de jeter.
- **Ressemblants** : 256 fréquences basses de la vignette (transformée en cosinus), dont on ne compare que le signe, et 64 couleurs moyennes. Les fréquences presque nulles sont ignorées, et une image unie ne ressemble à rien.
- **Rafales** : deux heures de prise de vue différentes ne sont jamais réunies, même par un export sans date qui ressemble aux deux.
- **Calibrage** : 20 exports réduits et recompressés par macOS, au milieu de 33 photos dont des rafales. Réglage par défaut : 17 retrouvés, aucun faux groupe. Les trois manqués sont des DNG, que macOS développe avec d'autres couleurs que leur aperçu.
- **Pas cochés d'office** : un groupe ressemblant est une supposition.
- **Corbeille** : les photos jetées restent dans le catalogue, hors de vue, pour retrouver notes et collections si on annule.
- **Reprise** : ce que l'analyse apprend de chaque photo est gardé dans le catalogue.

## Cadres

- **Un seul rendu** : l'aperçu et le fichier sortent de la même fonction, à deux tailles. Toutes les mesures sont relatives au petit côté de la photo ; le texte est un tracé, sans ajustement aux pixels. Un test compare les deux.
- **Une seule compression** : la photo est lue une fois, redimensionnée en Lanczos, encodée une fois.
- **Couleurs** : on travaille dans l'espace du fichier final, choisi d'après la photo. L'encodeur AVIF suppose du sRGB : l'image est remise dans un fichier qui annonce son vrai espace. Vérifié en relisant les quatre formats avec macOS.
- **EXIF** : un bloc neuf avec les champs utiles, recopiés tels quels. Pas de vignette ni de notes du fabricant, et pas de position GPS sauf demande.
- **« f/1.8 » avec un point**, même en français : c'est une notation.
- **Valeur absente** : elle emporte son morceau de texte et un séparateur. Une ligne dont aucune variable n'a de valeur ne s'affiche pas, même si elle contient du texte fixe.
- **RAW de même nom** : dans le même dossier d'abord, ailleurs seulement s'il est unique. Jamais repris sans le demander.
- **Logos** : aucun n'est fourni, ce sont des marques. Un SVG importé ne peut lire aucun autre fichier.
- **Agents IA** : ils voient un cadre librement ; écrire des images demande un clic, comme pour un import.

## Première ouverture et stabilité

- **Accueil** : jamais montré à qui se sert déjà de l'app (un dossier suivi, ou la question sur les agents déjà posée). Les agents ne sont pas cochés d'avance.
- **Aide-mémoire** : construit à partir des raccourcis en vigueur, il ne peut pas se périmer.
- **Formats stables** depuis la 1.0 : catalogue, réglages, règles, cadres. `crates/engine/tests/anciens` contient les fichiers écrits par le vrai code de chaque version, de la 0.1 à la 0.8. Un nouveau format demande une migration et un dossier de plus ; les anciens ne se modifient pas.

## Mises à jour

- **Prévenir, sans installer** : l'app lit le numéro de la dernière version publiée et ouvre sa page. VoiceCraft installe tout seul avec Sparkle, mais il faut alors une clé de signature, à garder à vie. Sans notarisation d'Apple, macOS redemanderait de toute façon une autorisation à chaque version.
- **`curl`** du système plutôt qu'une bibliothèque réseau : une seule requête, en HTTPS seulement, limitée en durée et en taille. L'adresse ouverte est construite ici à partir du numéro de version ; celle que donne la réponse est ignorée.
- **Hors ligne** : l'échec d'une vérification automatique ne s'affiche pas.

## Agents IA

- **Identité** : le nom vient de l'agent (`clientInfo`), donc il n'est qu'indicatif. La confiance porte sur la connexion, un numéro tiré au hasard à chaque lancement du serveur, pas sur ce nom.
- **Droits vérifiés dans l'app**, pas dans le serveur que lance l'agent. Un outil oublié dans la liste des droits demande le niveau le plus élevé.
- **Rattachement par fil** : un appel d'outil marque son fil, et tout ce que le moteur fait dessus s'y rattache. Aucune fonction du moteur n'a eu à recevoir l'agent en paramètre.
- **Annuler au milieu** : l'inverse d'une action devient une étape de plus, que `⌘Z` défait. Un champ changé depuis garde sa nouvelle valeur. Si une étape suivante en dépend (un album rempli depuis), l'annulation est refusée avec la raison.
- **Lire n'est pas inscrit** au journal, sauf voir des photos : ces images quittent l'ordinateur.
- **Planche de contact** : trente photos pour le prix d'une image. L'ordre est donné en texte, rien n'est écrit sur les vignettes.
- **Sélection** : demandée à l'interface au moment voulu, plutôt que publiée à chaque image affichée.

## Performance

- Rien de ce qui touche au disque ne passe par le fil de l'interface.
- Ordre de travail : ce qui est à l'écran, puis les photos voisines, puis l'indexation.
- Une grande image jusqu'à deux fois trop grande est envoyée telle quelle à la carte graphique, qui la réduit. En loupe Retina, le changement de photo passe ainsi de 85 à 54 ms sans préchargement.

Mesures de la V0.1, 14 décembre 2026, MacBook Pro 14" M5 Pro, version optimisée, fichiers déjà en mémoire cache :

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

V0.2, 22 décembre 2026 : les deux versions mesurées à la suite, deux fois, sur les mêmes 1 000 RW2. Aucun écart au-delà des variations d'une mesure à l'autre (indexation : 1,02 à 1,15 s en V0.1, 1,06 à 1,19 s en V0.2 ; mémoire : 211 et 214 Mo).

V0.3, 22 décembre 2026, face à la V0.2 dans les mêmes conditions : aucun écart au-delà des variations (indexation : 1,10 à 1,14 s puis 1,08 à 1,10 s ; mémoire : 208 à 213 Mo puis 208 à 215 Mo). Avec 100 000 photos fictives : défilement 1,3 ms en médiane et 3,7 ms au pire ; comparaison 2,0 ms et 3,9 ms ; recherche partout 11 à 14 ms. Après un changement qui touche tout, comme empiler ou filtrer par mot-clé, une image isolée peut prendre jusqu'à 39 ms.

V0.4, 22 décembre 2026, face à la V0.3 dans les mêmes conditions : aucun écart au-delà des variations (indexation : 1,01 à 1,07 s puis 1,00 à 1,01 s ; mémoire : 209 à 216 Mo puis 209 à 211 Mo). Simuler le rangement de 100 000 fichiers par dix règles prend 1,3 s, à côté de l'interface : 3,2 ms au pire par image pendant ce temps, 0,7 ms en médiane en faisant défiler le tableau.

V0.5, 22 décembre 2026, face à la V0.4 dans les mêmes conditions : aucun écart au-delà des variations (indexation : 0,97 à 1,04 s puis 0,97 s ; mémoire : 206 à 211 Mo puis 211 à 212 Mo ; défilement de 100 000 photos : 1,2 ms en médiane, 3,5 ms au pire). Cadres, sur des RW2 de 24 Mpx : aperçu en 167 ms, puis 17 ms à chaque réglage ; export en 2 048 px à 51 ms par photo.

V0.6, 22 décembre 2026, face à la V0.5 dans les mêmes conditions : aucun écart au-delà des variations (indexation : 1,08 à 1,10 s puis 1,01 à 1,04 s ; mémoire : 216 à 220 Mo puis 209 à 211 Mo). Doublons : 1 000 RW2 analysés en 4,1 s, puis 0,01 s les fois suivantes ; comparer 100 000 photos entre elles prend environ 4 s, d'après une mesure sur 2 000. Noter puis tourner 33 photos dans leurs fichiers, vérifications comprises : 1,8 s.

V0.7, 23 décembre 2026, face à la V0.6 dans les mêmes conditions : aucun écart au-delà des variations (indexation : 1,17 à 1,18 s puis 1,12 à 1,18 s ; mémoire : 219 à 223 Mo puis 213 à 215 Mo ; défilement de 100 000 photos : 2,4 à 2,6 ms puis 2,3 à 2,5 ms en médiane). Le défilement était à 1,2 ms la veille : c'est la machine qui était plus lente ce jour-là, pour les deux versions.

V0.8, 23 décembre 2026, sur 1 000 RW2, face à la V0.7 dans les mêmes conditions : aucun écart au-delà des variations (indexation : 1,08 à 1,10 s puis 1,08 s ; mémoire : 218 à 224 Mo puis 215 à 216 Mo). Sur 100 000 vraies photos, le tableau avant / après est dans le CHANGELOG.

V0.9 et V1.0, 23 décembre 2026, face à la V0.8 dans les mêmes conditions : aucun écart au-delà des variations (indexation : 1,01 à 1,02 s puis 1,01 à 1,03 s ; mémoire : 208 à 215 Mo puis 210 à 215 Mo). Avec 100 000 photos fictives : défilement 0,26 ms en médiane pour les deux, 1,2 ms au pire. Les 100 000 vraies photos n'ont pas été remesurées.

- **Grosse bibliothèque** (plus de 8 000 photos) : un fil calcule les listes et les compteurs, l'ancienne liste reste affichée 10 à 30 ms de plus. En dessous, tout est calculé sur-le-champ.
- **Par paquets** : ce qui parcourt ou modifie toutes les photos rend la bibliothèque tous les quelques milliers. Un verrou tenu longtemps bloque l'écran autant qu'un calcul.
- **Jamais deux fois le même verrou** : le reprendre en le tenant déjà bloque tout si une écriture attend entre les deux.
- **Mémoire** mesurée sur la vraie app : 0,65 Go dans la grille, 2,2 Go en loupe, stables après 90 lots de 60 photos. Dans le banc d'essai elle monte sans fin, car rien n'y est dessiné.

## Essais de robustesse

- **Coupures** : un processus est arrêté net à chaque étape d'une indexation, d'un import, d'une écriture de XMP, d'un rangement, d'un renommage, d'une réécriture et d'une mise à la Corbeille. On vérifie après chacune : rien d'incomplet, rien en double, aucune note perdue.
- **Fichiers abîmés** : chaque format coupé à 30 endroits et modifié 60 fois au hasard, 4 000 XMP invalides. Aucune panique, aucune attente sans fin.
- **Noms** : accents composés et décomposés, émojis, chemins de plus de 700 octets, sur APFS ; accents et émojis aussi sur exFAT.
- Ces essais simulent un programme tué, pas une coupure de courant : là, on dépend aussi de ce que le disque a vraiment écrit.

## Limites connues

- Les RAW s'affichent avec leur aperçu intégré. Certains sont petits : 960 × 720 sur des DNG de drone DJI.
- CR3 : testé seulement avec un fichier fabriqué, faute de vraie photo.
- DNG ProRAW d'iPhone : aucun fichier d'origine testé.
- Lightroom Classic n'était pas disponible pour les tests.
- macOS seulement. Le code compile sous Linux et Windows et ses essais communs y passent, mais l'app n'y a jamais été ouverte : ni HEIC, ni Corbeille, ni éjection, ni reconnaissance des disques.
- L'app n'est pas notariée par Apple.
- Deux cartes formatées à la même seconde en exFAT ont le même UUID : ShelfCraft les confond.
- Les vidéos ne sont pas importées.
- Lightroom ne suit pas les photos déplacées ou renommées par ShelfCraft. Les notes écrites dans les photos ont été relues par macOS, pas par Lightroom.
- Un export recadré, tourné ou très retouché n'est pas reconnu comme un doublon.
- Reprendre une photo dans la Corbeille peut être refusé par macOS si l'app n'a pas l'accès complet au disque ; l'app dit alors comment faire depuis le Finder.
- Cadres : pas de réglage de l'espacement des lettres, ni d'emojis en couleur.
- Un rangement ne supprime pas les dossiers vides qu'il laisse derrière lui.
