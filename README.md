<!-- SPDX-FileCopyrightText: 2026 Cédric COCHART -->
<!-- SPDX-License-Identifier: GPL-2.0-or-later -->

<p align="center">
  <img src="assets/bandeau.svg" alt="Visura" width="440">
</p>

<p align="center">
  <b>Mesurer la route depuis son bureau, sur les photos Panoramax.</b><br>
  Application de bureau pour Linux et Windows, écrite en Rust.
</p>

![Hauteur d'une façade de Semur-en-Auxois mesurée sur la photo : 6,30 m ± 0,33 m, avec la carte à droite](docs/captures/mesure-de-hauteur.jpg)

Visura ouvre les photos de rue de [Panoramax](https://panoramax.fr), à 360° ou classiques, à côté de la carte de l'IGN.
On s'y déplace comme sur le terrain, et on y mesure : la hauteur d'un panneau, la largeur d'une chaussée, le dévers d'un
virage, la profondeur d'un fossé.

> [!WARNING]
> Démonstrateur en pré-version : ne pas l'utiliser pour des cas réels.

## Ce qu'on peut faire

- **Mesurer sur la photo** : hauteur d'un objet visé sur deux photos, largeur de la chaussée. Chaque résultat est donné
  avec son incertitude.
- **Mesurer sur la carte** : longueurs et surfaces.
- **Couper le terrain** : profil en travers et profil en long d'après le LiDAR HD de l'IGN, avec plateforme, dévers,
  accotements, talus et hauteur de chute ; export en PNG et en PDF.
- **Voir du dessus** : la photo à 360° redressée et posée à plat sur la carte.
- **Reconnaître un pont** : son nom, ce qu'il franchit et sa hauteur de chute.
- **Se repérer** : route et PR, commune, cadastre, recherche d'un lieu, photos du même endroit à d'autres dates.
- **Apporter ses données** : import GeoJSON, Shapefile ou CSV, objets affichés sur la carte et sur la photo, recalage,
  fiches PDF.
- **Relever des objets** : un objet visé sur deux photos entre dans la couche SIG, avec sa route, son PR, sa commune et
  son altitude.
- **Garder son travail** : mesures retrouvées au lancement et exportées en CSV ou en GeoJSON ; dossier de travail
  « .visura » avec les mesures, la couche SIG, les favoris et la photo ouverte.

![Profil en travers de la D31 dans la combe Lavaux, à Gevrey-Chambertin, avec la vue du dessus sur la carte](docs/captures/profil-en-travers.jpg)

Le territoire est un département de France continentale, à choisir dans les filtres : la Côte-d'Or par défaut.

## Installer

**Windows 10 et 11** : [télécharger la dernière version portable](https://github.com/medlab-code/visura/releases/latest),
extraire l'archive, puis lancer `visura.exe`. Ni installation, ni droits d'administrateur. Le programme n'est pas signé :
Windows peut afficher un avertissement au premier lancement. L'empreinte SHA-256 de l'archive est jointe.

**Linux** (64 bits, glibc 2.35 ou plus : Ubuntu 22.04, Debian 12, Fedora 36 et suivantes) : télécharger l'AppImage de la
[dernière version](https://github.com/medlab-code/visura/releases/latest), la rendre exécutable
(`chmod +x visura-*.AppImage`), puis la lancer. Son empreinte SHA-256 est jointe.

**Linux, depuis les sources** : compiler avec [Rust](https://rustup.rs) et les bibliothèques système de Wayland, X11 et
xkbcommon.

```
git clone https://github.com/medlab-code/visura.git
cd visura
cargo build --release -p appli
tools/installer-bureau.sh      # facultatif : lanceur et icône dans le menu
target/release/visura
```

Une carte graphique et un accès à Internet sont nécessaires.

## Premiers pas

1. Sur la carte, zoomer et cliquer sur une route photographiée (filaire orange) : la photo la plus proche s'ouvre.
2. Glisser pour tourner la vue, molette pour zoomer.
3. Choisir un outil en haut à gauche de la photo et suivre la consigne affichée.

| Touche | Effet |
|---|---|
| <kbd>↑</kbd>, <kbd>↓</kbd> | photo suivante, photo précédente |
| <kbd>Espace</kbd> | photo suivante, ou précédente en lecture arrière ; tenue : défilement rapide |
| <kbd>←</kbd> <kbd>→</kbd> | tourner la vue |
| <kbd>+</kbd> <kbd>−</kbd> | zoomer |
| <kbd>F11</kbd> | plein écran |
| <kbd>Ctrl</kbd> + <kbd>Z</kbd>, <kbd>Ctrl</kbd> + <kbd>Y</kbd> | annuler, refaire |

## Vie privée

Pas de compte ni de mesure d'audience. Visura n'interroge que les services de l'IGN et de Panoramax, en HTTPS. Les données
importées restent sur l'ordinateur, sauf la position des objets, envoyée à l'IGN pour lire l'altitude du sol.

## Développement

Organisation du code et contrôles : [docs/DEVELOPPEMENT.md](docs/DEVELOPPEMENT.md). Étapes et décisions :
[docs/FEUILLE-DE-ROUTE.md](docs/FEUILLE-DE-ROUTE.md).

## Licence et données

Visura est un logiciel libre, sous licence [GPL-2.0 ou ultérieure](LICENSE). © 2026 Cédric COCHART.

- Cartes, orthophotos, LiDAR HD, BD TOPO et cadastre : © IGN, par la Géoplateforme.
- Photos : Panoramax, selon la licence de chaque photo. Celles des captures ci-dessus sont du conseil départemental de la
  Côte-d'Or, sous Licence Ouverte Etalab 2.0.
- Lettres des panneaux à texte (`assets/simulation/polices/`) : police Typoroute L1, © Gwenaël Jouvin, SIL Open Font
  License 1.1 ; polices L2 et L4 provisoires de `ressources-iisr`, Licence Ouverte Etalab 2.0.
- Rebouchage des objets ôtés et des lignes effacées : code repris de PhotoCraft, licence MIT
  (`crates/coeur/src/simulation/retirer/LICENSE-MIT`).
- Grille du géoïde RAF20 (`crates/coeur/donnees/fr_ign_RAF20.tif`, copie du fichier de PROJ-data) : IGN, Licence Ouverte
  Etalab 2.0, « Dérivé d'un travail de l'IGN France ».
