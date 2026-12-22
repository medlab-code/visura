<!-- SPDX-FileCopyrightText: 2026 Cédric COCHART -->
<!-- SPDX-License-Identifier: GPL-2.0-or-later -->

# Revue de code : suivi

Trois revues : celle du 22/12/2026 au soir, à corriger (ponts, cadastre, carte, interface redessinée) ; celle du
22/12/2026 au matin (onglet SIG, fiches PDF, filtres, cache) ; celle du 20/12/2026, soldée (profils, export PNG/PDF,
réglage manuel de la chute, vue du dessus, carte et favoris).

## Revue du 22/12/2026, soir

Code ajouté de `235a6a8` à `46ec7e4`. Défauts trouvés à la lecture et vérifiés dans le code, pas encore reproduits à
l'écran. Ni panique, ni perte de données définitive, ni erreur de signe ou d'unité trouvées.

### Lot 1 — Valeurs trompeuses et gestes bloqués

- [ ] **Pont, source du terrain** (`ponts/lecture.rs`, `chute_du_terrain`) : la source rendue par `altitudes_sol` est
  ignorée. Lue dans le RGE ALTI (± 0,30 m par altitude), la chute est annoncée à ± 0,2 ou 0,3 m, sans dire sa source.
- [ ] **Pont, service en panne** (`ponts/mod.rs`, `ATTENTE`) : aucun redessin n'est programmé, donc pas de nouvel essai
  application au repos. L'état « sur un pont » de la photo précédente reste alors retenu 60 s au moins (10 s avant) : le
  LiDAR du fond franchi peut servir aux mesures.
- [ ] **Pont, terrain illisible** (`ponts/mod.rs`, `chute`) : « ne se distingue pas du tablier » s'affiche aussi quand
  aucune altitude n'a été lue, et cette réponse vide est gardée toute la séance.
- [ ] **Changement de département** (`main.rs`, `changer_de_departement`) : le filtre par séquence et la recherche d'une
  séquence en cours survivent ; la carte reste vide, ou se recadre sur l'ancien département. Le message précédent reste.
- [ ] **Lecture et échange** (`visionneuse.rs`) : carte et photo échangées pendant la lecture, plus aucune commande ne la
  met en pause.

### Lot 2 — Carte, réseau et SIG

- [ ] **Côté des tuiles** (`carte.rs`, `CoteTuiles::regler`) : réglé avec le zoom d'avant la molette ; à chaque niveau
  franchi, une image demande des tuiles d'un niveau de trop (264 au lieu de 84 en 1920 × 1000) ou trop grossières.
- [ ] **Très grand écran** (`interface/tuiles.rs`, `cote_des_tuiles`) : en 4K à 100 %, jusqu'à 299 tuiles visibles pour
  un cache de 256, donc un redessin sans fin (antérieur, non couvert par la limite ajoutée).
- [ ] **File du filaire et du cadastre** (`tuiles_vectorielles.rs`) : les tuiles sorties de la vue restent demandées, et la
  file est passée de 64 à 200 ; après des zooms rapides, l'ouverture d'une photo attend.
- [ ] **Nouvel essai des tuiles** (`tuiles_vectorielles.rs`, `boucle`) : annoncé « toutes les dix secondes », il n'a pas
  lieu tant que rien ne bouge.
- [ ] **Viaduc vu en deux moitiés** (`ponts/mod.rs`, `retenir`) : une seconde vue de même nombre de tronçons est ignorée ;
  la culée peut être lue au milieu du pont (rare).
- [ ] **Recalage SIG annulé** (`sig.rs`, `annuler_recalage`) : si l'objet a été modifié entre-temps, Ctrl+Z fait revenir
  le décalage annulé.
- [ ] **Import SIG** (`sig.rs`, `relever`) : une confirmation de suppression ouverte vise ensuite l'objet de même rang dans
  la nouvelle couche (rare, annulable).

### Lot 3 — Mineurs

- [ ] **« Haute définition en cours… »** affiché en lecture à 2× ou plus, alors qu'elle est suspendue (`visionneuse.rs`).
- [ ] **Tablier déduit de la route** : ± 0,3 m annoncé, écart constaté jusqu'à 0,35 m (`ponts/mod.rs`).
- [ ] **Chute provisoire** : affichée même sous 0,5 m, voire négative, avant « non mesurable » (`ponts/mod.rs`).
- [ ] **Dernière photo** : fermée par un changement de département, elle est redemandée au lancement suivant puis refusée
  (`main.rs`, `save`).
- [ ] **Vue du dessus** allumée sur une photo sans vue possible : l'onglet ne dit plus pourquoi (`onglet_dessus.rs`).
- [ ] **Longueurs et surfaces** : leur ligne se présente comme cliquable, sans effet (`ligne_de_mesure.rs`).
- [ ] **Textes** : identifiant à copier « plus bas », alors qu'il est plus haut (`onglet_photo.rs`) ; « case « Sol plat »
  cochée », devenue un interrupteur (`vue_dessus.rs`) ; origine de l'incertitude des largeurs plus affichée
  (`panneau_largeur.rs`).
- [ ] À regarder à l'écran : « À propos » dans une fenêtre basse, « Fermer » reste-t-il visible (`a_propos.rs`) ?

## Revue du 22/12/2026, matin

Code ajouté depuis la revue précédente, plus le socle réseau et les caches. Les calculs de mesure antérieurs n'ont pas été
relus.

### Lot 1 — Données fausses ou perdues (22/12/2026)

- [x] **Shapefile** : une ligne supprimée du `.dbf` ne décale plus les attributs des objets suivants.
- [x] **Système de coordonnées** : seul le Lambert 93 est lu comme tel ; CC42 à CC50 et Lambert II sont refusés avec leur
  nom ; RGF93 en degrés est accepté.
- [x] **Saisie des attributs** : interprétée à la sortie du champ, plus à chaque frappe ; le champ montre toutes les
  décimales, sans séparateur de milliers.
- [x] **« Enregistrer »** : `id` d'origine, nombres entiers et objets sans géométrie sont gardés ; l'import dit combien
  d'objets ne sont pas affichés ; une modification faite pendant l'écriture reste à enregistrer.
- [x] **Fiches PDF** : la photo affichée est contrôlée avant la capture ; la fenêtre ne réagit plus pendant la préparation ;
  la couche ne peut être ni remplacée, ni retirée, ni amputée d'un objet ; la lecture de la séquence s'arrête.
- [x] **Mentions des fiches** : origine réelle de l'altitude, hauteur de caméra « supposée » si elle l'est, heure de
  France (module `horloge`, aussi pour les captures et les profils).
- [x] **Recalage** : les flèches ne changent plus de photo et ne tournent plus la vue ; inactives pendant une saisie ;
  recalage possible une fois le sol lu ; abandonné si un objet est supprimé ; une seule projection au lieu de trois.
- [x] **Confirmation** avant de supprimer un objet, et avant de retirer ou de remplacer une couche modifiée.
- [x] **Hauteur de caméra** : le SIG et les fiches utilisent celle des mesures (profil de campagne en priorité).

### Lot 2 — Autres défauts (22/12/2026)

- [x] **Filtres** : un changement de filtre abandonne la recherche et l'ouverture en cours, et refait chercher les photos
  alentour ; un changement d'instance retire aussi la séquence et ferme la photo.
- [x] **Largeur** : la largeur courante est libérée quand un filtre ferme la photo ; elle reste dans la liste.
- [x] **Cache** : « Vider le cache » agit même si le cache est désactivé faute de place ; au plus 2 Go par dossier (données,
  tuiles), les fichiers les plus anciens sont retirés au démarrage ; une réponse WFS ou une tuile MVT invalide n'est ni
  gardée, ni relue du cache ; écriture atomique aussi sous Windows.
- [x] **Requêteur** : le contour d'une commune choisie avant n'arrive plus après un autre choix ; une route dont les PR
  n'ont pas pu être lus peut être choisie à nouveau.
- [x] **CSV** : un point à `0;0` est compté comme sans position ; `POINTZ` est reconnu ; la mesure de `POINT M` n'est plus
  une altitude.
- [x] **Carte** : polygones concaves et troués remplis correctement (`coeur::sig::remplissage`). Limite : un contour qui se
  croise lui-même est mal rempli.
- [x] **Fichiers malformés** : mémoire réservée selon les octets présents (Shapefile), plages et nœuds bornés (COPC), page
  COPC lue une seule fois ; `Retry-After` borné à 60 s.
- [x] **Séance SIG** : une couche illisible au démarrage est signalée et son fichier gardé ; une couche vidée de ses objets
  est restaurée.
- [x] **Fiches PDF** : pas de fiche avec une photo incomplète (objet signalé après 20 s) ; choix du fichier interrompu
  signalé.
- [x] **Écritures** : une seule écriture atomique (`services::fichier`), aussi pour l'export des favoris.

### Défauts trouvés à l'essai (22/12/2026)

- [x] **Recalage** : le clic sur une pastille, ou à la vraie place de l'objet, ouvrait aussi la photo voisine et
  abandonnait le recalage ; le pointeur est maintenant réservé à l'objet (validé à l'écran).
- [x] **Suppression d'un objet SIG** : peu accessible ; touche Suppr (fenêtre principale et carte détachée) et section
  d'édition ouverte par défaut (reste à valider à l'écran).
- [x] **Sélection sur la carte** : un premier clic sélectionne l'objet, le second ouvre la photo la plus proche (reste à
  valider à l'écran).
- [x] **Annuler et refaire** : les gestes SIG partagent les boutons, les raccourcis et la chronologie des mesures (reste
  à valider à l'écran).

### Lot 3 — Optimisations et maintenabilité

- [x] Écarter les objets SIG lointains par leur emprise (5 000 lignes de 40 sommets : environ 10 ms par image).
- [x] Ne refaire la recherche d'objets que si le texte ou la couche change (50 000 objets : 29 ms par image) ; ne dessiner
  que les lignes visibles de la liste.
- [x] Écrire la couche de séance en tâche de fond (50 000 objets : 320 ms de blocage).
- [x] Découper `panneau_sig::afficher`, `en_long::composer`, `fiche_sig::avancer` et `main::ui` ; sortir les onglets
  « Filtres » et « Favoris » de `boite_infos.rs`.
- [x] Doublons : `photos_autour` suivi du filtre, `extraire_anneau`, priorité de hauteur de caméra
  (`profil/lecture.rs`), à placer dans `coeur`.
- [x] Code mort : `titre_objet`, `let _ = r` (`mesure_hauteur.rs`), `mvt.rs`, `requeteur.rs`.
- [x] « 1 services sur 10 accessibles » : accordé (lot 2).

## Revue du 20/12/2026

### Lot 1 — Bugs prioritaires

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

### Lot 2 — Risques et cas limites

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

### Lot 3 — Optimisations simples et nettoyages

- [x] **`appli/src/profil/export/` (`mod.rs`, `png.rs`, `pdf.rs`)** : mettre `Polices` en cache dans un `OnceLock` pour éviter de re-parser les deux TTF à chaque export.
- [x] **`appli/src/profil/export/pdf.rs` (l. 95–134, 199–231)** : ne pas recalculer `mettre_en_page_legende` dans la première boucle `while` quand la taille de police ne change pas ; factoriser le rectangle du lien (`dessiner_qr_et_lien` et `ajouter_annotation_lien`).
- [x] **`appli/src/profil/scene.rs` (l. 451–519, 1553)** : consommer `long` par valeur dans `composer_avec` au lieu de cloner chaque `Forme` et `Texte` ; supprimer `.clone()` sur `posee.liaison`.
- [x] **`appli/src/profil/en_long.rs` (l. 80–86, 255, 288, 567, 599, 614)** : calculer `(min, max)` sans allouer `Vec<f64>`, consommer `rel` sans `.clone()`, utiliser `PORTEE_DESSIN`, nettoyer les commentaires obsolètes (« sans les ouvrages : lot P5 »).
- [x] **`services/src/nuage.rs` (l. 325–328)** : servir les 16 octets nuls virtuellement dans `CurseurSansFin` sans recopier tout le bloc LAZ.
- [x] **`appli/src/boite_infos.rs` (l. 536–553)** : supprimer le doublon `if actuelle` et utiliser `.on_hover_ui(...)` pour éviter d'allouer des `String` à chaque image sur toute la liste.
- [x] **`appli/src/rendu_dessus.rs` (l. 490–503)** : ne ré-uploader la texture de déformation que lorsque le champ change.
- [x] **`appli/src/profil/export/polices.rs` (l. 94)** : supprimer le code mort `if est_blanc && x == 0.0`.
