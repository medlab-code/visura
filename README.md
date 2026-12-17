# Visura

Visura : mesures sur photos Panoramax (Côte-d'Or).

Projet en préparation : pour l'instant, le dépôt ne contient que les trois crates communes, sans application.

## Crates

- `geo` : types et conversions géographiques (points Lambert 93, coordonnées WGS 84, emprises) et territoire de la Côte-d'Or. Aucune dépendance.
- `services` : accès aux services web libres (client HTTP, cache disque, altimétrie, limites administratives, tuiles vectorielles, recherche de lieux).
- `interface` : briques d'interface egui (thème, source de tuiles de carte, masque du territoire).

Trajecta (logiciel de bureau d'analyse de virages routiers) utilise ces trois crates.

## Licence

GPL-2.0-or-later, voir `LICENSE`.
