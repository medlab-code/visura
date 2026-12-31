<!-- SPDX-FileCopyrightText: 2026 Cédric COCHART -->
<!-- SPDX-License-Identifier: GPL-2.0-or-later -->

<p align="center">
  <img src="assets/bandeau.svg" alt="Visura" width="440">
</p>

<p align="center">
  <b>Visionneuse 360° native pour <a href="https://panoramax.fr">Panoramax</a>, sous Windows et Linux.</b><br>
  Avec des outils pour mesurer la route, tracer des profils et simuler un aménagement.
</p>

<p align="center">
  <a href="https://github.com/medlab-code/visura/releases/latest"><b>Télécharger pour Windows ou Linux</b></a>
  &nbsp;·&nbsp; <a href="#premiers-pas">Premiers pas</a>
  &nbsp;·&nbsp; <a href="#installer">Installer</a>
</p>

<p align="center">
  <a href="https://www.rust-lang.org/fr"><picture><source media="(prefers-color-scheme: dark)" srcset="assets/logos/rust.svg"><img src="assets/logos/rust-noir.svg" alt="Rust" title="Rust" height="44"></picture></a>
  &nbsp;&nbsp;&nbsp;&nbsp;
  <a href="https://wgpu.rs"><picture><source media="(prefers-color-scheme: dark)" srcset="assets/logos/wgpu-sombre.svg"><img src="assets/logos/wgpu-clair.svg" alt="wgpu" title="wgpu" height="44"></picture></a>
  &nbsp;&nbsp;&nbsp;&nbsp;
  <a href="https://www.egui.rs"><picture><source media="(prefers-color-scheme: dark)" srcset="assets/logos/egui.svg"><img src="assets/logos/egui-noir.svg" alt="egui" title="egui" height="32"></picture></a>
</p>

![Le Clos Vougeot, le véhicule masqué, puis les photos qui défilent jusqu'à la falaise d'Orches et au pont de France, à Auxonne](docs/captures/visionneuse.webp)

## Visionneuse

Visura affiche les photos à 360° de Panoramax à côté de la carte de l'IGN. C'est un programme de bureau, écrit en
[Rust](https://www.rust-lang.org/fr), qui dessine avec la carte graphique grâce à [wgpu](https://wgpu.rs) et
[egui](https://www.egui.rs).

On avance en cliquant sur la route ou avec les flèches du clavier. La lecture fait défiler la séquence, de 1 à 16 photos
par seconde. Quand un endroit a été photographié à plusieurs dates, on passe de l'une à l'autre.

Pour les gestionnaires de routes, la recherche accepte un numéro de route, un PR et une abscisse : D31, PR 5, 602 m, et la
photo prise à cet endroit s'ouvre. Sur les routes qui ont des PR, chaque photo affiche aussi le sien, avec
l'abscisse. Les PR viennent de la BD TOPO de l'IGN.

La touche <kbd>V</kbd> masque le véhicule de prise de vue : le sol qu'il cache est repris des photos précédente et
suivante. Cela ne marche que sur les photos du conseil départemental de la Côte-d'Or.

Les ponts sont détectés automatiquement. Quand la photo est prise sur un pont, Visura affiche son nom, la rivière, la
route ou la voie ferrée qu'il franchit, et la hauteur de chute maximale, calculée d'après les relevés d'altitude de l'IGN.

Visura s'ouvre sur la Côte-d'Or. Les autres départements de France continentale se choisissent dans les filtres, un à la
fois.

> [!WARNING]
> Démonstrateur en pré-version : ne pas l'utiliser pour des cas réels.

## Hauteurs et largeurs

![À Châtillon-sur-Seine : panneau directionnel de 3,80 m, bloc de 0,50 m et chaussée de 10,60 m, mesurés sur la même photo](docs/captures/mesures.webp)

Pour une hauteur, on vise le pied de l'objet sur deux photos, puis on règle le sommet. Pour une largeur, une seule photo
suffit. Chaque valeur est donnée avec son incertitude.

## Profils en travers

![Profil en travers de la D31 dans la combe Lavaux, à Gevrey-Chambertin](docs/captures/profil-en-travers.jpg)

Le profil est calculé à l'endroit de la photo, d'après le LiDAR HD de l'IGN. On y lit la largeur de la plateforme, le
dévers, les accotements, la pente du talus et la hauteur de chute. Le profil en long est tracé dessous.

L'export PDF tient sur une page A4 : profils, photo, plan de situation, tableau des mesures et QR code vers la photo. Un
export PNG existe aussi. Cliquer sur l'image ouvre le PDF.

[![Fiche PDF du profil en travers de l'A38 à Remilly-en-Montagne](docs/captures/profil-en-travers-pdf.webp)](docs/captures/profil-en-travers.pdf)

## SIG et cadastre

![À Commarin : arbres, panneaux, avaloir et passage piéton d'une couche SIG, avec le cadastre, dans la photo et sur la carte](docs/captures/sig-cadastre.webp)

Une couche GeoJSON, Shapefile ou CSV s'affiche sur la carte et dans la photo, jusqu'à 100 m. Un objet mal placé se recale
à la souris, dans la photo.

Avec le cadastre, la section et le numéro de la parcelle regardée s'affichent au centre de la vue.

## Simulation d'aménagements

Avant :

![La D36 à Maligny, avec son axe d'origine](docs/captures/simulation-avant.webp)

Après :

![La même route sans axe, avec une bande cyclable et un panneau de passage d'animaux sauvages](docs/captures/simulation-apres.webp)

On efface une ligne existante, on en peint une autre, on ajoute une bande cyclable ou des panneaux. Les dimensions sont en
mètres et suivent la perspective de la route. Le résultat s'exporte en images : avant, après, ou côte à côte.

Les panneaux se choisissent dans un catalogue et se posent d'un clic, le long de la route ou au carrefour. Pour une flèche
de direction, une entrée d'agglomération ou un lieu-dit, on saisit le texte et Visura dessine le panneau.

![À Painblanc, une flèche de direction posée au carrefour de la D970, et la saisie de son texte à droite](docs/captures/panneaux.webp)

## Autres fonctions

- Vue du dessus : la photo redressée, posée à plat sur la carte, avec export GeoTIFF.
- Relevé : un objet visé sur deux photos est ajouté à la couche SIG, avec sa route, son PR, sa commune et son altitude.
- Longueurs et surfaces sur la carte.
- Export des mesures en CSV ou en GeoJSON.
- Dossier de travail « .visura » : mesures, couche SIG et favoris dans un seul fichier.

## Installer

**Windows 10 et 11** : télécharger l'archive de la [dernière version](https://github.com/medlab-code/visura/releases/latest),
l'extraire et lancer `visura.exe`. Ni installation, ni droits d'administrateur.

**Linux 64 bits** : télécharger l'AppImage de la [dernière version](https://github.com/medlab-code/visura/releases/latest), la
rendre exécutable (`chmod +x visura-*.AppImage`) et la lancer. Il faut glibc 2.35 ou plus : Ubuntu 22.04, Debian 12,
Fedora 36 et suivantes.

Une carte graphique et un accès à Internet sont nécessaires. Le programme Windows n'est pas signé : un avertissement peut
s'afficher au premier lancement. L'empreinte SHA-256 de chaque fichier est jointe.

<details>
<summary><b>Compiler depuis les sources (Linux)</b></summary>

Il faut [Rust](https://rustup.rs) et les bibliothèques système de Wayland, X11 et xkbcommon.

```
git clone https://github.com/medlab-code/visura.git
cd visura
cargo build --release -p appli
tools/installer-bureau.sh      # facultatif : lanceur et icône dans le menu
target/release/visura
```

</details>

## Premiers pas

1. Sur la carte, zoomer et cliquer sur une route photographiée (filaire orange) : la photo la plus proche s'ouvre.
2. Glisser pour tourner la vue, molette pour zoomer.
3. Choisir un outil en haut à gauche de la photo et suivre la consigne affichée.

<details>
<summary><b>Raccourcis clavier</b></summary>

| Touche | Effet |
|---|---|
| <kbd>↑</kbd>, <kbd>↓</kbd> | photo suivante, photo précédente |
| <kbd>Espace</kbd> | photo suivante, ou précédente en lecture arrière ; tenue : défilement rapide |
| <kbd>←</kbd> <kbd>→</kbd> | tourner la vue |
| <kbd>+</kbd> <kbd>−</kbd> | zoomer |
| <kbd>V</kbd> | masquer ou montrer le véhicule |
| <kbd>F11</kbd> | plein écran |
| <kbd>Ctrl</kbd> + <kbd>Z</kbd>, <kbd>Ctrl</kbd> + <kbd>Y</kbd> | annuler, refaire |

</details>

## Vie privée

Pas de compte ni de mesure d'audience. Visura n'interroge que les services de l'IGN et de Panoramax, en HTTPS. Les données
importées restent sur l'ordinateur, sauf la position des objets, envoyée à l'IGN pour lire l'altitude du sol.

## Développement

Organisation du code et contrôles : [docs/DEVELOPPEMENT.md](docs/DEVELOPPEMENT.md). Étapes et décisions :
[docs/FEUILLE-DE-ROUTE.md](docs/FEUILLE-DE-ROUTE.md).

## Licence et données

Visura est un logiciel libre, sous licence [GPL-2.0 ou ultérieure](LICENSE). © 2026 Cédric COCHART.

<details>
<summary><b>Données, polices, logos et code repris</b></summary>

- Cartes, orthophotos, LiDAR HD, BD TOPO et cadastre : © IGN, par la Géoplateforme.
- Photos : Panoramax, selon la licence de chaque photo. Celles des captures ci-dessus sont du conseil départemental de la
  Côte-d'Or, sous Licence Ouverte Etalab 2.0.
- Lettres des panneaux à texte (`assets/simulation/polices/`) : police Typoroute L1, © Gwenaël Jouvin, SIL Open Font
  License 1.1 ; polices L2 et L4 provisoires de `ressources-iisr`, Licence Ouverte Etalab 2.0.
- Rebouchage des objets ôtés et des lignes effacées : code repris de PhotoCraft, licence MIT
  (`crates/coeur/src/simulation/retirer/LICENSE-MIT`).
- Grille du géoïde RAF20 (`crates/coeur/donnees/fr_ign_RAF20.tif`, copie du fichier de PROJ-data) : IGN, Licence Ouverte
  Etalab 2.0, « Dérivé d'un travail de l'IGN France ».
- Logo de Rust : Rust Foundation, [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/), couleur modifiée. Logos d'egui
  et de wgpu : licence MIT ou Apache 2.0. Ces projets ne sont pas liés à Visura.

</details>
