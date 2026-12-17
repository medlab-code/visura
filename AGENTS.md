<!-- SPDX-FileCopyrightText: 2026 Cédric COCHART -->
<!-- SPDX-License-Identifier: GPL-2.0-or-later -->

# Visura : consignes pour les agents

Application de bureau en Rust (egui) de mesure sur les photos Panoramax, en Côte-d'Or. Portage natif de
`~/claude/web-measures`. Feuille de route et décisions : `docs/FEUILLE-DE-ROUTE.md`. Auteur : Cédric COCHART.

## Règles

- Code simple, clair et maintenable : la solution la plus directe, des noms explicites, des fonctions courtes à un seul
  rôle, pas d'abstraction sans usage présent, pas de dépendance sans nécessité.
- Français partout : interface, messages, commentaires, documentation, commits. Typographie française.
- En-tête SPDX dans chaque fichier (`GPL-2.0-or-later`, © Cédric COCHART).
- `coeur` : calculs purs, sans entrées-sorties ; tests sur des scènes synthétiques à réponse connue ; tout correctif
  s'accompagne d'un test qui échoue sur l'ancien code. Pas de calcul de mesure dans les fichiers d'interface.
- `geo`, `services` et `interface` servent aussi à Trajecta : rien de propre à une seule application. Trajecta les
  utilise à une version fixée (`rev` dans son `Cargo.toml`).
- Calculs portés de `web-measures` : mêmes résultats, vérifiés sur des cas de référence, avec une tolérance écrite.
- BD TOPO : qualifie les voies, ne cale jamais une position ; un repli sur elle se présente comme une hypothèse.
- Identifiants de photos : toujours l'UUID entier.
- Cibles : Linux et Windows. Pas de dépendance en C sans avoir vérifié sa compilation sous Windows.
- Toujours au moins 3 Go libres sur `/home`.
- Bouton grisé tant qu'il ne peut pas avoir d'effet, plutôt que masqué.

## Contrôles

En fin de lot : `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --quiet`.

Après un changement de version : relancer `assets/composer-accueil.py` (voir `assets/LISEZMOI.md`), sinon la compilation
échoue.

## Git

Branche de travail `dev`, publication sur `main` ; dépôt privé `medlab-code/visura`. Committer seulement à la demande
de l'auteur. « ok » de l'auteur : le point est clos.
