# Visura

Visura : photos Panoramax d'un département (la Côte-d'Or par défaut) sur la carte de l'IGN, en 360° ou en vue
classique, avec navigation dans la séquence. Les mesures (hauteurs, largeurs, longueurs, surfaces, profils) viennent
aux étapes suivantes de `docs/FEUILLE-DE-ROUTE.md`.

## Lancer

```
cargo run --release -p appli
```

Le binaire est `visura` (`target/release/visura`). Sous Linux, les bibliothèques système de eframe (Wayland, X11,
xkbcommon) sont nécessaires ; sous Windows, rien de plus. Cliquer sur une ligne orange de la carte (filaire Panoramax)
ouvre la photo la plus proche ; flèches de la photo, boutons « Précédente » et « Suivante » ou touches gauche et droite
pour parcourir la séquence (la barre d'espace avance aussi d'une photo). Glisser tourne la vue, la molette zoome. Le cache disque des tuiles de carte est dans le
dossier de cache de l'utilisateur (`visura`) ; les images des photos ne sont jamais écrites sur disque.

Icône dans le menu et la barre des tâches (Linux, pour l'utilisateur courant) : `tools/installer-bureau.sh`, après
`cargo build --release -p appli`.

## Crates

- `geo` : types et conversions géographiques (points Lambert 93, coordonnées WGS 84, emprises), départements de France continentale et leurs métropoles. Aucune dépendance.
- `coeur` : calculs sans entrées-sorties. `vue` : vue perspective sur une photo (direction d'un point de l'écran et inverse, rotation, zoom, tuiles visibles d'une photo à 360°). Mesures, portées de `web-measures` : `repere` (repère métrique local), `sol` (lancer de rayon sur le terrain), `points` (points 3D sur le sol ou un plan), `triangulation` (intersection de visées, en plan et en 3D), `geoide` (altitude NGF-IGN69 par la grille RAF20 embarquée). Calage et précision, portés de la même façon, sans réseau (les lectures sont faites par l'appelant) : `inclinaison` (rotations et composantes d'une caméra penchée), `sol_vehicule` (pente et dévers du sol sous le véhicule, modèle de la séquence), `relief` (diagnostic du sol devant la caméra), `decodage` et `verticales` (inclinaison d'après les verticales d'une photo JPEG), `calage` (inclinaison retenue pour une photo), `precision` (vérification de la position GPS d'une photo).
- `services` : accès aux services web libres (client HTTP, cache disque, altimétrie, limites administratives, tuiles vectorielles, recherche de lieux, photos Panoramax).
- `interface` : briques d'interface egui (thème, source de tuiles de carte, masque du territoire, tâche de fond, recherche de lieux).
- `appli` : l'application (binaire `visura`) : carte, filaire, visionneuse (shader `wgpu`).

Trajecta (logiciel de bureau d'analyse de virages routiers) utilise `geo`, `services` et `interface`.

## Contrôles

```
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --quiet
cargo test -p appli -- --ignored --nocapture   # essais réseau : photos réelles rendues dans le dossier temporaire
tools/licences.sh                               # après tout changement de Cargo.lock
tools/cas-reference.py                          # régénère les cas de référence du cœur (Python de ../web-measures/py)
```

Les essais de `crates/coeur/tests/` rejouent les cas de `crates/coeur/tests/references/` (JSON produits par le code
Python de `web-measures`, tirages à graine fixe) avec une tolérance écrite pour chaque grandeur.

## Licence

GPL-2.0-or-later, voir `LICENSE`.

Grille du géoïde RAF20 (`crates/coeur/donnees/fr_ign_RAF20.tif`, copie du fichier de PROJ-data) : IGN, Licence Ouverte
Etalab 2.0, « Dérivé d'un travail de l'IGN France ».
