<!-- SPDX-FileCopyrightText: 2026 Cédric COCHART -->
<!-- SPDX-License-Identifier: GPL-2.0-or-later -->

# Revue de code : suivi

Date : 20/12/2026. Synthèse des deux passes de revue sur `coeur`, `geo`, `services`, `interface` et `appli` (profils,
export PNG/PDF, réglage manuel de la chute, vue du dessus, carte et favoris).

## Lot 1 — Bugs prioritaires

- [x] **`appli/src/profil/analyse.rs` (l. 86–100)** : indice de dalle désynchronisé (`enumerate()` sur `meta` alors qu'une dalle sans nœud n'est pas ajoutée à `dalles`) → panique ou mauvaise dalle lue en bordure de dalle.
- [x] **`services/src/nuage.rs` (l. 176–206, 262–298, 390–449)** : absence de contrôle `octets.len() == taille` dans `telecharger`/`plage` (poisoning permanent du cache disque), bornes VLR/en-tête et `longueur_point` non vérifiées dans `ouvrir`, `step_by(32)` au lieu de `chunks_exact(32)` dans `page`.
- [x] **`coeur/src/dessus/raccords/deformation.rs` (l. 49, 98–105)** : `e.point.est` / `e.point.nord` `NaN` non filtrés dans `calculer` (empoisonnement de la case `(0, 0)`) et comparaison inversée à compléter dans `au_point`.
- [x] **`coeur/src/profil/chute.rs` (l. 132–139, 360–395)** : `AuDelaDuBord` tronqué à `etendue`, ce qui fait retomber brutalement `ArriveeDeChute` et `PiedDuTalus` sur le calcul automatique quand on les glisse au-delà de `etendue` alors que `recalage.rs` autorise toute la portée lue.
- [x] **`appli/src/profil/poignees.rs` (l. 30–140)** : `DepartDeChute` et `HautDuTalus` superposés à `0,0 m` du bord ; `DepartDeChute` est dessiné par-dessus mais `HautDuTalus` gagne au clic, rendant le départ de chute inaccessible tant que le talus n'est pas déplacé ou masqué.
- [x] **`appli/src/profil/etat.rs` (l. 191–200)** : `poser_ponts_autorises` vide `releves` mais conserve `analyses` et `analyse`, affichant un nuage projeté sur l'ancien axe de route.
- [x] **`appli/src/boite_infos.rs` (l. 175–190)** : mode renommage de favori bloqué en `TextEdit` non focalisé si l'utilisateur change d'onglet ou replie la boîte.
- [x] **`appli/src/profil/en_long.rs` (l. 148–171)** : graduations verticales négatives affichées sans signe moins (`"2"` au lieu de `"−2"`) et boucle flottante exposée à la dérive d'arrondi.
- [x] **`appli/src/profil/legende.rs` (l. 354–365, 409–413, 446–459, 494–500)** :
  - nombre de travers doublé dans la légende du profil en long (`9 travers` au lieu de `5`) ;
  - parenthèses vides `"Bleu : eau de la BD TOPO ()."` quand seule l'eau du nuage LiDAR est présente ;
  - intervalle inversé à gauche pour un plan d'eau traversé (`"de 8,0 à 2,0 m à gauche"`) ;
  - grand pont débordant ±50 m absent de `"Repères pointillés : … ponts"`.
- [x] **`appli/src/profil/export/pdf.rs`, `png.rs`, `scene.rs`** :
  - `dessiner_graphique_long` non clippé dans le PDF ;
  - découpe 2 colonnes PDF laissant la colonne 1 vide quand `blocs.len() == 1`, et décalage de `avant_espace` en haut de colonne 2 ;
  - nom du pont masqué dans `scene.rs::plateforme` si `Largeur` et `Devers` sont décochés ;
  - profil en long absent du PNG mais légende du long conservée quand 2+ rangs de repères réduisent `ph < HAUTEUR_MIN`.
- [x] **`interface/src/tuiles.rs` (l. 448–455)** : collision potentielle de fichier `.tmp` entre fils réseau concurrents du cache de tuiles.

## Lot 2 — Risques et cas limites

- [x] **`coeur/src/dessus/contour.rs` (l. 125–127, 134–139)** : appliquer `elevation_limite` aux deux colonnes encadrantes avant l'interpolation linéaire dans `cache_avec` pour un accord exact CPU/GPU autour de `PLANCHER_LATERAL`.
- [x] **`appli/src/dessus.wgsl` (l. 27–28) & `rendu_dessus.rs` (l. 315)** : ajouter des `const _: () = assert!(...)` pour garantir la parité `DEMI_EMPRISE` / `DEPLACEMENT_MAX` entre `coeur` et WGSL.
- [x] **`appli/src/carte.rs` (l. 825–827, 889)** : garder `dt` fini (`if dt.is_finite() { dt.clamp(...) } else { 0.0 }`) et annuler `suivi` sur zoom molette si le zoom sous curseur doit primer.
- [x] **`appli/src/boite_infos.rs` (l. 583)** : remplacer `any_released()` par `primary_released()` pour le dépôt d'un favori (et vérifier la zone horizontale de la liste).
- [x] **`appli/src/profil/en_long.rs` (l. 73–86, 206–223)** : court-circuiter si `long.points.is_empty()` (évite `NaN`) et `de = de.max(b_trou)` si deux ponts se chevauchent.
- [x] **`appli/src/profil/scene.rs` (l. 343–344)** : vérifier `sujet.etendue.droite > sujet.etendue.gauche` avant `Cadre::new`.
- [x] **`appli/src/profil/export/png.rs` (l. 120–130)** : réduire la taille du titre si sa largeur dépasse la largeur utile du PNG.
- [x] **`appli/src/profil/export/pdf.rs` (l. 340–344, 470–489 vs 560–566)** : corriger `while taille > 9.0` (au lieu de `>= 9.0`) et stocker l'écart dans `BlocPlace` pour l'alignement mesure/dessin en 1 colonne.
- [x] **`appli/src/profil/export/polices.rs` (l. 117–135)** : éviter de couper une ligne avant `:`, `;`, `%` ou `?` (typographie française).
- [x] **`appli/src/profil/legende.rs` (l. 137)** : tester `chute.depart >= 0.05` pour éviter `"(de 0,0 à … m)"` à l'arrondi.
- [x] **`appli/src/favoris.rs` (l. 291)** : corriger le commentaire de `AjoutFavori::lancer` (`cap_vision` est en degrés, pas en radians).

## Lot 3 — Optimisations simples et nettoyages

- [x] **`appli/src/profil/export/` (`mod.rs`, `png.rs`, `pdf.rs`)** : mettre `Polices` en cache dans un `OnceLock` pour éviter de re-parser les deux TTF à chaque export.
- [x] **`appli/src/profil/export/pdf.rs` (l. 95–134, 199–231)** : ne pas recalculer `mettre_en_page_legende` dans la première boucle `while` quand la taille de police ne change pas ; factoriser le rectangle du lien (`dessiner_qr_et_lien` et `ajouter_annotation_lien`).
- [x] **`appli/src/profil/scene.rs` (l. 451–519, 1553)** : consommer `long` par valeur dans `composer_avec` au lieu de cloner chaque `Forme` et `Texte` ; supprimer `.clone()` sur `posee.liaison`.
- [x] **`appli/src/profil/en_long.rs` (l. 80–86, 255, 288, 567, 599, 614)** : calculer `(min, max)` sans allouer `Vec<f64>`, consommer `rel` sans `.clone()`, utiliser `PORTEE_DESSIN`, nettoyer les commentaires obsolètes (« sans les ouvrages : lot P5 »).
- [x] **`services/src/nuage.rs` (l. 325–328)** : servir les 16 octets nuls virtuellement dans `CurseurSansFin` sans recopier tout le bloc LAZ.
- [x] **`appli/src/boite_infos.rs` (l. 536–553)** : supprimer le doublon `if actuelle` et utiliser `.on_hover_ui(...)` pour éviter d'allouer des `String` à chaque image sur toute la liste.
- [x] **`appli/src/rendu_dessus.rs` (l. 490–503)** : ne ré-uploader la texture de déformation que lorsque le champ change.
- [x] **`appli/src/profil/export/polices.rs` (l. 94)** : supprimer le code mort `if est_blanc && x == 0.0`.
