# Visura : consignes pour les agents

Application de bureau en Rust (egui) de mesure sur les photos Panoramax, en Côte-d'Or, pour Linux et Windows. Portage
natif de `~/claude/web-measures`. Auteur : Cédric COCHART. Dépôt public : `medlab-code/visura`.

À lire selon le besoin : `docs/FEUILLE-DE-ROUTE.md` (étapes et décisions), `docs/DEVELOPPEMENT.md` (rôle des crates,
dossiers d'`appli`, essais).

## Branches et commits

- `main` : code validé et mature. Les versions publiées en sortent, et seulement de là.
- `dev` : le développement courant.
- `main` n'avance qu'à la demande de l'auteur, une fois le code validé par lui et les contrôles réussis, de deux façons :
  - développement mûr : avance rapide jusqu'à `dev` (`git merge --ff-only dev`) ;
  - correction du code publié : seule, sans rien embarquer d'autre de `dev`. Créer une branche `correction/<sujet>`
    depuis `main`, y faire un commit par correction, avec son test, puis avancer `main` jusqu'à elle. Une correction déjà
    faite sur `dev` y est reprise par `git cherry-pick -x`.
- Après une correction, fusionner aussitôt `main` dans `dev` (`git merge main`) : `dev` contient toujours tout `main`, ce
  qui garde l'avance rapide possible.
- Sur `dev` aussi, une correction fait l'objet d'un commit à part, sans autre changement, pour pouvoir être reprise seule.
- Committer et pousser seulement à la demande de l'auteur. Messages de commit en français.
- « ok » de l'auteur : le point est clos.

## Écriture

- Code simple, clair et maintenable : la solution la plus directe, des noms explicites, des fonctions courtes à un seul
  rôle, pas d'abstraction sans usage présent, pas de dépendance sans nécessité.
- Français partout : interface, messages, commentaires, documentation. Typographie française.
- En-tête SPDX dans chaque fichier (`GPL-2.0-or-later`, © Cédric COCHART).
- Pas de dépendance en C sans avoir vérifié sa compilation sous Windows.

## Architecture

- `coeur` : calculs purs, sans entrées-sorties. Pas de calcul de mesure dans les fichiers d'interface.
- `geo`, `services` et `interface` servent aussi à Trajecta : rien de propre à une seule application. Trajecta les
  utilise à une version fixée (`rev` dans son `Cargo.toml`).

## Calculs et données

- Tests de `coeur` sur des scènes synthétiques à réponse connue. Tout correctif s'accompagne d'un test qui échoue sur
  l'ancien code.
- Calculs portés de `web-measures` : mêmes résultats, vérifiés sur des cas de référence, avec une tolérance écrite.
- BD TOPO : qualifie les voies, ne cale jamais une position ; un repli sur elle se présente comme une hypothèse.
- Identifiants de photos : toujours l'UUID entier.

## Interface

- Bouton grisé tant qu'il ne peut pas avoir d'effet, plutôt que masqué.
- Aucun message ni fenêtre avant la fermeture de l'écran d'accueil : la demande attend. Toute fenêtre de message passe
  par `Visura::afficher_les_fenetres_de_message` (`main.rs`).

## Outils et contrôles

- CodeGraph (`codegraph_explore`) : seulement quand c'est plus économe en tokens que `grep` et une lecture bornée (flux
  multi-fichiers inconnu, rayon d'impact). Détail : `.agents/rules/codegraph.md`.
- Toujours au moins 3 Go libres sur `/home`. Un seul essai lourd à la fois (téléchargements, interface).
- Enchaîner toutes les éditions d'un lot avant de vérifier. Pendant la mise au point, en cas de doute :
  `cargo test <nom>` ciblé uniquement.
- En fin de lot, une seule passe : `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` (couvre
  `cargo check`) et `cargo test --quiet`.
- Intégration continue (`controles.yml`, Linux et Windows) : automatique à chaque push sur `main` ; sur `dev`, à la main,
  quand une version est opérationnelle, pas à chaque changement.

## Publier une version

À la demande de l'auteur, dans cet ordre. La branche préparée est `dev`, ou `correction/<sujet>` pour une version qui ne
contient que des corrections.

1. Sur la branche préparée : `tools/avis-securite.py` (avis de sécurité sur les dépendances) et empreintes des actions
   GitHub à jour dans `.github/workflows`.
2. Sur la même branche : numéro de version dans `Cargo.toml`, puis `assets/composer-accueil.py` (voir
   `assets/LISEZMOI.md`), sinon la compilation échoue. Ajouter la version à la liste de `docs/FEUILLE-DE-ROUTE.md` et mettre
   à jour les liens de téléchargement du `README.md` (ils contiennent le numéro de version).
3. Contrôles de fin de lot, puis `controles.yml` lancé sur cette branche.
4. Avancer `main` jusqu'à cette branche, puis poser l'étiquette `vX.Y.Z` sur `main`. L'étiquette lance
   `windows-portable.yml` (archive Windows) et `linux-appimage.yml` (AppImage), chacune avec son empreinte SHA-256.
5. Publier la version sur GitHub avec ces quatre fichiers. Après une correction, fusionner `main` dans `dev`.
