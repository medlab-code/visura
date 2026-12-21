---
trigger: always_on
description: Utiliser CodeGraph MCP (codegraph_explore) uniquement lorsque c'est plus économe en tokens que grep + lecture directe bornée.
---
<!-- SPDX-FileCopyrightText: 2026 Cédric COCHART -->
<!-- SPDX-License-Identifier: GPL-2.0-or-later -->

# Utilisation de CodeGraph (`codegraph_explore`)

Lorsque le serveur MCP `codegraph` (`codegraph_explore`) est disponible dans la session, ne l'utiliser (avec `projectPath: "/home/med/claude/visura"`) **que lorsque c'est plus économe en tokens** qu'une lecture directe :

- **Tracer un flux multi-fichiers** inconnu entre plusieurs fonctions, traits ou modules (`coeur`, `geo`, `services`, `interface`, `appli`).
- **Diagnostiquer un bug ou préparer un refactoring** en évaluant le rayon d'impact (*blast radius* : appelants, implémentations et tests concernés) avant modification.

Préférer `grep -rn` + `read_file` borné (`StartLine`/`EndLine`, ≤ 150 lignes) — plus léger en tokens — pour :

- Une cible déjà connue, une recherche exacte de chaîne ou un petit fichier (< 200 lignes).
- Les fichiers non indexés dans le graphe (`Cargo.toml`, `Cargo.lock`, `docs/`, `assets/`, `*.wgsl`, scripts Python/shell, fichiers JSON/TSV/config).
- Vérifier un fichier tout juste modifié si CodeGraph signale qu'une resynchronisation d'index est en attente.

CodeGraph sert à la compréhension et à l'analyse d'impact : valider systématiquement les modifications avec les outils du projet (`cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --quiet`).
