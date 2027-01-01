<!-- SPDX-FileCopyrightText: 2026 Cédric COCHART -->
<!-- SPDX-License-Identifier: GPL-2.0-or-later -->

# Développement

## Crates

- `geo` : types et conversions géographiques (points Lambert 93, coordonnées WGS 84, emprises), départements de France continentale et leurs métropoles. Une seule dépendance (`serde`).
- `coeur` : calculs sans entrées-sorties. `vue` : vue perspective sur une photo (direction d'un point de l'écran et inverse, rotation, zoom, tuiles visibles d'une photo à 360°). Mesures, portées de `web-measures` : `repere` (repère métrique local), `sol` (lancer de rayon sur le terrain), `points` (points 3D sur le sol ou un plan), `triangulation` (intersection de visées, en plan et en 3D), `geoide` (altitude NGF-IGN69 par la grille RAF20 embarquée). Calage et précision, portés de la même façon, sans réseau (les lectures sont faites par l'appelant) : `inclinaison` (rotations et composantes d'une caméra penchée), `sol_vehicule` (pente et dévers du sol sous le véhicule, modèle de la séquence), `relief` (diagnostic du sol devant la caméra), `decodage` et `verticales` (inclinaison d'après les verticales d'une photo JPEG), `calage` (inclinaison retenue pour une photo), `precision` (vérification de la position GPS d'une photo). `simulation` : sol à 100 m, calage sur les traits, ligne de référence, objets posés et maillage de leur marquage, effacements, masques et milieu de la chaussée, catalogue des panneaux (`modeles`), maillage des panneaux, mâts et ombres (`panneau`), position du soleil (`soleil`) et alertes d'implantation (`alertes`) pour la simulation d'aménagements ; son export avant/après est dans `appli`.
- `services` : accès aux services web libres (client HTTP, cache disque, altimétrie, limites administratives, tuiles vectorielles, recherche de lieux, photos Panoramax).
- `interface` : briques d'interface egui (thème, source de tuiles de carte, masque du territoire, tâche de fond, recherche de lieux).
- `appli` : l'application (binaire `visura`), rangée en dossiers (voir plus bas).

Trajecta (logiciel de bureau d'analyse de virages routiers) utilise `geo`, `services` et `interface`.

## Dossiers de `appli`

`main.rs` tient l'état de l'application (`Visura`) et fait avancer chaque partie à chaque image. Dans `crates/appli/src/` :

- `carte/` : carte IGN, filaire Panoramax, cadastre, territoire, barre d'outils et fenêtre détachée.
- `photo/` : photo ouverte, téléchargement, affichage par la carte graphique, visionneuse et ses barres, photos voisines,
  recherches, lecture de séquence, capture.
- `dessus/` : vue du dessus et véhicule masqué, avec leurs shaders ([VUE-DU-DESSUS.md](VUE-DU-DESSUS.md)).
- `mesures/` : hauteur, largeur ([LARGEUR.md](LARGEUR.md)), mesures de la carte, vue partagée, loupe.
- `simulation/` : simulation d'aménagements dans la photo ([SIMULATION.md](SIMULATION.md)) ; les dessins des marquages peints sont dans `assets/simulation/`, ceux des panneaux dans `assets/simulation/panneaux/` (voir `SOURCES.md`). Panneaux : `signaux` (maillage, saisie, alertes, import), `panneau_signaux` (réglages), `textures_panneaux`, `import`, `rendu_panneaux` et `panneaux.wgsl`.
- `profil/` : profils en travers et en long, export PNG et PDF ([PROFILS.md](PROFILS.md)).
- `ponts/` : pont sous la photo.
- `sig/` : couche importée, ses gestes, son onglet, et les fiches PDF (`sig/fiche_sig/`).
- `boite/` : boîte d'informations et ses onglets.
- `fenetre/` : accueil, « À propos », présentation commune aux deux, plein écran, disposition et partage de la fenêtre.

À la racine, ce qui sert à plusieurs dossiers : favoris, filtres, annulation, icônes, style des barres, chronomètre. Les
`planche*.rs` dessinent l'interface en images, pour les essais.

## Mesurer les temps

`VISURA_CHRONO=1 cargo run --release -p appli` affiche les temps en bas à gauche et enregistre deux fichiers dans le dossier
`chrono` du cache de l'application, avec la même origine des temps (`t_s`) :

- `chrono-….csv` : une ligne par image affichée (intervalle, calcul, ouverture des photos, vue du dessus) ;
- `chrono-….telechargements.csv` : une ligne par téléchargement Panoramax terminé (attente avant l'envoi, durée, octets,
  erreur, adresse). Une longue attente signale un refus « 429 » du serveur.

## Contrôles

```
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --quiet
cargo test -p appli -- --ignored --nocapture   # essais réseau : photos réelles rendues dans le dossier temporaire
tools/licences.sh                               # après tout changement de Cargo.lock
tools/avis-securite.py                          # avis de sécurité sur les dépendances, avant chaque version
tools/cas-reference.py                          # régénère les cas de référence du cœur (Python de ../web-measures/py)
```

Les essais de `crates/coeur/tests/` rejouent les cas de `crates/coeur/tests/references/` (JSON produits par le code
Python de `web-measures`, tirages à graine fixe) avec une tolérance écrite pour chaque grandeur.
