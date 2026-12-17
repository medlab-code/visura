# Visura

Visura : photos Panoramax de la Côte-d'Or sur la carte de l'IGN, en 360° ou en vue classique, avec navigation dans la
séquence. Les mesures (hauteurs, largeurs, longueurs, surfaces, profils) viennent aux étapes suivantes de
`docs/FEUILLE-DE-ROUTE.md`.

## Lancer

```
cargo run --release -p appli
```

Le binaire est `visura` (`target/release/visura`). Sous Linux, les bibliothèques système de eframe (Wayland, X11,
xkbcommon) sont nécessaires ; sous Windows, rien de plus. Cliquer sur une ligne orange de la carte (filaire Panoramax)
ouvre la photo la plus proche ; flèches de la photo, boutons « Précédente » et « Suivante » ou touches gauche et droite
pour parcourir la séquence. Glisser tourne la vue, la molette zoome. Le cache disque des tuiles de carte est dans le
dossier de cache de l'utilisateur (`visura`) ; les images des photos ne sont jamais écrites sur disque.

Icône dans le menu et la barre des tâches (Linux, pour l'utilisateur courant) : `tools/installer-bureau.sh`, après
`cargo build --release -p appli`.

## Crates

- `geo` : types et conversions géographiques (points Lambert 93, coordonnées WGS 84, emprises) et territoire de la Côte-d'Or. Aucune dépendance.
- `coeur` : calculs sans entrées-sorties. Pour l'instant `vue` : vue perspective sur une photo (direction d'un point de l'écran et inverse, rotation, zoom, tuiles visibles d'une photo à 360°).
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
```

## Licence

GPL-2.0-or-later, voir `LICENSE`.
