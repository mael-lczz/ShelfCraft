# Icône de ShelfCraft

**Créature :** un écureuil gravé qui tient une photo instantanée : il met ses images en réserve.

**Style :** celui de la famille ArtCraft. Portrait façon gravure, plein cadre, sans médaillon.

**Palette** (exactement trois couleurs) :

| Couleur | Code | Rôle |
|---|---|---|
| Encre | `#0b0b0c` | traits, ombres et contours |
| Papier | `#efe9dc` | l'animal et la photo |
| Turquoise ShelfCraft | `#19b5ac` | le fond plein cadre |

**Provenance :** dessin original, réalisé pour ShelfCraft par le script `packaging/icon/generate.py`, avec
les outils de tracé de l'icône de StoryCraft. Rien n'est calqué ni repris d'une autre image, aucun
générateur d'images n'a été utilisé.

## Fichiers

| Fichier | Contenu |
|---|---|
| `shelfcraft.svg` | dessin de référence |
| `shelfcraft-small.svg` | variante simplifiée, pour 32 px et moins |
| `shelfcraft-1024.png` | tuile bord à bord, 1024 px |
| `shelfcraft-macos-512.png` | tuile avec la marge d'Apple, 512 px (icône du Dock à l'exécution) |
| `shelfcraft.icns` | icônes macOS de 16 à 1024 px |
| `shelfcraft.ico` | icônes Windows de 16 à 256 px |
| `hicolor/<taille>/apps/shelfcraft.png` | icônes de thème Linux |

## Régénérer

Ne pas retoucher les SVG à la main : ils sont produits par le script.

```sh
python3 -I packaging/icon/generate.py   # écrit les deux SVG
cargo xtask icons                       # écrit PNG, ICO et ICNS (iconutil, macOS)
```
