<!--
SPDX-FileCopyrightText: 2026 Cédric COCHART
SPDX-License-Identifier: GPL-2.0-or-later
-->

# Images de Visura

## Icône

- `icone.svg` : source retenue le 17/12/2026 (proposition « 6 Bord visé ») : réticule de la loupe de web-measures
  (tige rouge du bord, droite de mesure, point de visée) dans une couronne aux couleurs de Trajecta, tiretée en son milieu comme la route de son icône.
- `icone-petite.svg` : le même dessin aux traits renforcés, pour 40 pixels et moins (barre des tâches, barre de titre).
- `icone-dossier.svg`, `icone-dossier-petite.svg` : icône des dossiers de travail « .visura » (proposition « E Logo
  débordant », retenue le 24/12/2026). Sous Linux, `tools/installer-bureau.sh` l'installe et associe ces fichiers à Visura ; sous
  Windows, elle est dans `visura.exe` (`icone-dossier.ico`), et une case de l'onglet « Application » fait l'association.
- Fichiers produits, à régénérer après toute modification des SVG par `./generer-icones.sh` (ImageMagick et librsvg) :
  `icone.ico` (`visura.exe` et ses raccourcis), `icone-fenetre.png` (fenêtres : `eframe` la réduit à 16 et 32 pixels
  sous Windows) et `linux/` (lanceur). Le logo y est recadré : la couronne occupe 93 % de la largeur au lieu de 81 %.
  Puis relancer `tools/installer-bureau.sh` : le lanceur et la barre des tâches (Plasma) utilisent une copie de l'icône.

## Écran d'accueil et bandeau

Même style que Trajecta : nom en Outfit gras, « i » et « a » en dégradé partagé, ligne de cote derrière le nom, règle
graduée entre deux repères rouges. Texte converti en tracés : aucune police nécessaire à l'affichage.

- `accueil.svg` : nom, règle, icône et numéro de version ; `bandeau.svg` : nom et règle (fenêtre « À propos »).
- `planche-*-jour.svg`, `planche-*-nuit.svg` : les mêmes sur fond blanc et sur fond foncé.
- `composer-accueil.py` produit ces six fichiers. **À relancer à chaque changement de version** (numéro lu dans
  `Cargo.toml`), sinon la compilation d'`appli` échoue (`crates/appli/build.rs`) :
  `~/.cache/trajecta-logo-venv/bin/python -I composer-accueil.py`
  (Python avec `uharfbuzz` et `fonttools` ; polices OFL : Outfit, de Google Fonts, dans
  `~/.local/share/fonts/trajecta-essais/`, et Inter Medium du paquet Fedora `rsms-inter-fonts`).

## Logos de Rust, d'egui et de wgpu

`logos/`, affichés sur l'écran d'accueil et dans la fenêtre « À propos ». Rust et egui sont en blanc : Visura les teinte comme le texte.
`rust-noir.svg` et `egui-noir.svg`, les mêmes en noir, servent au `README.md` quand GitHub est en thème clair.

- `rust.svg` : `logo/rust-logo-single-path.svg` du dépôt `rust-lang/rust-artwork`, noir changé en blanc. Licence CC BY 4.0
  (<https://creativecommons.org/licenses/by/4.0/>), citée dans la fenêtre « À propos ». Marque déposée de la Rust Foundation : usage non
  commercial permis, sans laisser croire à une approbation du projet Rust.
- `egui.svg` : `crates/egui_demo_lib/data/egui-logo.svg` du dépôt `emilk/egui`, inchangé. Licence MIT ou Apache 2.0.
- `wgpu-clair.svg`, `wgpu-sombre.svg` : `logo.min.svg` du site <https://wgpu.rs>, lettres converties en tracés, noires ou
  blanches selon le thème. wgpu est sous licence MIT ou Apache 2.0.
