<!--
SPDX-FileCopyrightText: 2026 Cédric COCHART
SPDX-License-Identifier: GPL-2.0-or-later
-->

# Revue de code de Visura

Revue statique progressive réalisée sur `medlab-code/visura` (branche `dev`, commit `8160205`) : qualité du code, sûreté, maintenabilité, pistes d'optimisation et plan de refactorisation par lots.

> **Méthode :** revue module par module, complétée au fil des passes. Analyse statique uniquement (aucune exécution de `cargo test` ni de `cargo clippy` lors de la revue). Tout correctif sur `coeur` doit s'accompagner d'un test qui échoue sur l'ancien code (règle d'`AGENTS.md`), et tout correctif dans `geo`, `services` ou `interface` bénéficie également à Trajecta (après mise à jour de `rev`).

## Avancement de la revue

| Module | Périmètre (hors tests) | État |
| --- | --- | --- |
| Métriques & hygiène globale | 5 crates, 256 fichiers `.rs` | Fait |
| `crates/geo` (partagé Trajecta) | 4 fichiers, 415 L | Fait (lecture intégrale) |
| `crates/services` (partagé Trajecta) | 14 fichiers, 5 175 L | Fait (lecture intégrale) |
| Build, outillage & CI | `build.rs`, `tools/`, `.github/workflows/`, `lefthook.yml`, `.cargo/config.toml` | Fait (lecture intégrale) |
| `crates/interface` (partagé Trajecta) | 10 fichiers, 4 411 L | Fait (lecture intégrale) |
| `crates/coeur` (`sig`) | 7 fichiers, 3 063 L | Fait (lecture intégrale) |
| `crates/coeur` (racine) | 22 fichiers, 5 942 L | Fait (lecture intégrale) |
| `crates/coeur` (`dessus`) | 27 fichiers, ~4 800 L | Fait (lecture intégrale) |
| `crates/coeur` (`profil` & `pont`) | 14 fichiers non-test (+ 2 tests), ~4 937 L | Fait (lecture intégrale) |
| `crates/appli` | 140 fichiers, 44 228 L | Fait (revue ciblée + lecture des modules clés) |
| **Passe 2** — `appli/mesures` & `historique.rs` | 20 fichiers + `historique.rs`, ~10 350 L | Fait (lecture intégrale) |
| **Passe 2** — `appli/profil` & `coeur/profil/ouvrages.rs` | 22 fichiers + `ouvrages.rs`, ~9 000 L | Fait (lecture intégrale) |
| **Passe 2** — `coeur/dessus` (dont `raccords/`) | 24 fichiers, ~4 800 L | Fait (lecture intégrale) |
| **Passe 2** — `interface` (`ortho_plus`, `masque.rs`) | 3 fichiers, ~2 525 L | Fait (lecture intégrale) |
| **Passe 2** — `services` (`lieu.rs`, `nuage.rs`) | 2 fichiers, ~2 447 L | Fait (lecture intégrale) |
| **Passe 2** — `coeur` (`shapefile`, `triangulation`, `verticales`, `dessus/masque`, `profil/bord`, `profil/nuage`) | 6 fichiers | Fait (lecture intégrale) |
| **Passe 2** — `appli/dessus` (`teinte`, shaders) & `appli/sig/fiche_sig` | 7 fichiers | Fait (lecture intégrale) |
| **Passe 2** — `appli/carte`, `appli/photo`, `appli/sig/mod.rs`, `appli/ponts`, `appli/dessus/raccords_dessus.rs` | 43 fichiers (+ shaders WGSL), ~23 475 L | Fait (lecture intégrale) |

---

## Suivi des corrections

Au 26/12/2026, commits `77d0ad7` (bugs simples), `b5631a4` (`prolonger`) et `e3e9e87` (tâches de fond), puis tabliers de pont lus dans le nuage, et fin de la 2e passe (`c2d66ea`, `93869d3`), relue le même jour. Les cases du § 8 sont cochées quand tout le point est réglé ; sinon, une note dit ce qui est fait. Les constats des § 2 à 7bis décrivent le code relu, avant correction.

Corrigés sans avoir été relevés par la revue : la recherche de photo du cadrage type (`sig/fiche_sig/mod.rs`) et le bouton « Vérifier » (`services_reseau.rs`), qui restaient bloqués après une panique.

Arbitrage de fin de 2e passe (`coeur/src/triangulation.rs`, `resultat_3d`), revu à la relecture : sur une même séquence en 3D, `incertitude` ne descend plus sous `incertitude_relative`, qui compte seule l'erreur de cap commune. Écart voulu avec `web-measures` : 7 cas de `tests/references/triangulation.json`, de 4 cm au plus.

Hauteur de chute des ponts (`pont/chute.rs`, `pont/terrain.rs`) : logique relue et contrôlée sur 60 ponts réels, rien à changer (voir `PROFILS.md`).

Constats écartés après lecture du code :

- `admin.rs` (`charger_pr_emprise`) : pas de confusion de cache. Le seul appelant demande des mailles fixes de 0,1°, que 2 décimales distinguent.
- `cache.rs` (`vider_dossier`) : `remove_dir_all` ne suit pas les liens symboliques, il retire le lien lui-même.
- `cache.rs` (`limiter_taille`) : le nettoyage de démarrage peut croiser « Vider le cache » sans dommage. Chacun passe les fichiers déjà retirés par l'autre, et un fichier de cache retiré en trop est relu sur le réseau.
- `main.rs` (`avec_cache_defaut`) : l'avertissement n'est pas perdu. La carte fait le même contrôle, sur le même disque, et affiche « Cache disque inactif » avec la raison.
- `dossier/mod.rs` (`lire_le_fichier`) : pas de taille maximale. Un dossier peut contenir une grosse couche SIG : une limite refuserait de rouvrir un travail enregistré. La lecture se fait sur un fil de fond.
- `carte/tuiles_vectorielles.rs`, `cadastre_carte.rs` : le zoom vient des constantes de l'application (19 au plus), jamais d'un fichier. Un échec gardé après un succès est sans effet, car il est déjà plus vieux que le délai de nouvel essai. Les trois verrous par image ne sont disputés que par les fils de chargement, qui les tiennent un instant. Les anneaux du cadastre sont fermés par le format GeoJSON.
- `photo/` (grilles et images vides) : `services::panoramax::grille` exige des nombres d'au moins 1 et des produits qui tiennent dans un `u32`. Le décodeur JPEG refuse une image de largeur ou de hauteur nulle (essayé sur des fichiers modifiés).
- `dessus/rendu_dessus.rs` (`rendre`) : il n'y a que deux côtés, donc deux voisines au plus, et une assertion à la compilation lie `DESSINS_MAX` à ce nombre.
- `dessus/vue_dessus.rs` : l'accord copié à chaque image a deux éléments au plus. Les sept paramètres d'`avancer` restent : un seul appel dans l'application, et les réunir dans une structure n'éclaircirait rien.
- `geodesie.rs` (`EmpriseWgs84::elargie`) : seules les emprises des départements de métropole l'appellent, loin des pôles.
- `mvt.rs` (`projeter_tuile`) : le zoom vient des constantes de l'application, bien en dessous de 32.
- `requeteur.rs`, `admin.rs` (code du département dans les filtres) : il vient de la liste des départements, jamais d'une saisie.
- `nuage.rs` (`cle_de_cache`) : le plus long nom gardé fait 168 caractères, et la bibliothèque standard de Rust ouvre sous Windows les chemins de plus de 260 caractères. Changer les noms ferait relire tout le nuage déjà en cache.
- `nuage.rs` (`pages`, `CurseurSansFin::seek`) : une page n'est jamais relue, et une hiérarchie abîmée ne contient pas de longue suite de renvois valides ; les bornes défensives ont finalement été ajoutées en fin de 2e passe (§ 7bis.5).
- `admin.rs` (`charger_noms_communes_cote_dor`) : Visura ne l'appelle pas, elle sert à Trajecta sous ce nom.
- `lieu.rs` (`CacheLieux`) : une seule instance, de 500 entrées ; la garde `capacite == 0` a finalement été ajoutée en fin de 2e passe (§ 7bis.5). `position_par_rapport_au_sol` est toujours un texte (5 000 tronçons lus le 26/12/2026). Les deux normalisations de noms restent séparées : l'une compare des noms de voies sans ponctuation, l'autre des noms de communes.
- `build.rs` : les planches de jour et de nuit sont écrites par le même script, et seule celle de nuit est dans le programme. La version du manifeste n'est affichée nulle part ; celle du programme suit déjà `Cargo.toml`.
- `interface/requeteur.rs` : `lieux_connus` ne garde que quelques suggestions par texte tapé, et une recherche ne gêne pas « Vider le cache » (un fichier déjà retiré est passé, une erreur est affichée).
- `ortho_plus/noms_voies.rs` : un nom de voie n'est jamais vide, et toute ligne a au moins deux points (`tronquer`, `Vue::ligne`).
- `interface/tuiles.rs` : la file du disque se vide en quelques millisecondes par tuile. Les 3 Go libres sont une marge que les tuiles d'une minute (quelques centaines de Mo au plus) n'épuisent pas. Le zoom reste celui des couches, bien en dessous de 32.
- `interface/theme.rs` : `selecteur_segmente` et `trio_valeurs` ne servent qu'à Trajecta, avec des listes fixes, jamais vides. Dans `nombre`, une valeur infinie ne perdrait que son signe : elle serait déjà fausse avant l'affichage.
- `coeur` (racine), valeurs non finies : pas de garde dans les calculs, elles n'y entrent pas. Les altitudes non finies deviennent des manques (`altimetrie.rs`), les nombres des fiches de photos sont finis (`panoramax::nombre`), et un fichier JSON ne peut contenir ni `NaN` ni infini.
- `coeur` (racine), divisions par zéro : la précision déclarée est déjà refusée si elle n'est pas positive (`panoramax.rs`), les incertitudes du sol sont des constantes, une hauteur de caméra utilisée est comprise entre 0,5 et 4 m, une verticale est toujours un vecteur unitaire, et la poignée de largeur est bornée à la droite.
- `vue.rs` : l'image affichée a toujours une hauteur et une largeur, et le facteur de zoom est une puissance.
- `geoide.rs` (`decoder`) : seul lit la grille RAF20 incluse dans le programme, comparée à des valeurs de référence par les essais.
- `decodage.rs` : un JPEG fait au plus 65 535 pixels de côté, le produit tient dans un `usize` de 64 bits (seules cibles).
- `verticales.rs` (`segments`) : longue, mais réglée pour la vitesse et identique au Python. La découper n'apporterait que du risque. `NOMBRE_PENTES` vaut 131, pour 256 au plus.
- `dessus/raccords/outils.rs` (`resoudre`) : les trois appels construisent une matrice carrée de la bonne taille.
- `dessus/terrain.rs` : les altitudes non finies ou sans donnée sont écartées à la lecture du service ; `centrale` et `lisser` ne reçoivent que des constantes valables.
- `dessus/{masque,tuiles,nappe}.rs` : deux côtés, donc deux voisines au plus ; les grilles de tuiles nulles sont refusées à la lecture de la fiche ; dans `croisement`, l'écart de départ est positif et celui d'arrivée nul ou négatif, donc jamais égaux.
- `dessus/raccords/{ajustement,blocs,dessin,gris,camera}.rs` : au moins deux inconnues libres et des écarts-types jamais nuls ; `Parametres` et le repère sont des constantes ; les dimensions d'image viennent d'images déjà décodées ; une direction nulle donne déjà `None` dans `croiser`.
- `dessus/geotiff.rs` (`ecrire`) : la liste des étiquettes est écrite triée et la vue exportée est bien trop petite pour approcher 4 Go.
- `dessus/incertitude.rs` : la hauteur de caméra n'est jamais nulle, supposée à 2 m ou vérifiée entre 0,5 et 4 m.
- `sig/shapefile.rs` (`extraire_zip`) : `checked_add` inutile, les tailles lues tiennent sur 32 bits et les cibles sont en 64 bits.
- `sig/projection.rs` (`cadrer_directions`) : pas d'angle non fini, les coordonnées non finies sont refusées à l'import ; il faudrait des coordonnées démesurées (de l'ordre de 1e300).
- `sig/projection.rs` (`points_proches_sans_z`) : les sommets cherchés autour de la seule première caméra sont voulus, les objets ne sont dessinés que dans la photo affichée ; ceux d'une voisine sont demandés à son ouverture.
- `sig/mod.rs` (import) : pas de taille maximale, une grosse couche est légitime et la lecture se fait sur un fil de fond.
- `mesures/preparation.rs` (`ponts_a_la_main`) : l'état d'une photo est gardé après la suppression de ses mesures, sinon Ctrl+Z les rétablirait avec un autre calage. La case du panneau montre cet état.
- `mesures/dessin_hauteur.rs` (`enregistrer`) : appuyer sur le curseur en attente sans le déplacer ne doit pas poser de sommet. Le cas d'un sommet voulu à moins d'1 mm de 2,00 m se règle en le déplaçant d'un cran.
- `mesures/` (`metres_par_pixel_hd`, `loupe.rs`) : la largeur de l'image vient d'un entier d'au moins 1 (`services::panoramax`), et l'axe est borné à 45°.
- `mesures/ligne_de_mesure.rs` : les noms sont numérotés sans doublon, y compris à l'ajout d'un dossier (`eviter_les_noms_pris`) ; aucun champ ne permet de les changer.
- `mesures/seconde_photo.rs` (`barre`) : la barre prend déjà ses propres clics. Une image d'écart, quand elle grandit, ne se produit pas sous un clic volontaire.
- `mesures/seance.rs` : `nombre_de_nouvelles` et `retirer_les_connues` ne diffèrent que si un même dossier contient deux fois la même mesure.
- `mesures/mesure_hauteur.rs` (`preparer_l_affichee`) : un seul dessin toutes les dix secondes après un échec.
- `profil/export/pdf.rs` : à 11,5 points, le lien (environ 85 caractères) tient dans la moitié droite de l'A4 en paysage. La légende garde une centaine de millimètres sur deux colonnes, soit plus de 60 lignes à 6 points.
- `profil/` (`vegetation_lissee`, `etiquettes::contre`, `trace::lieu`) : les cases sont triées par `analyser`, toute étiquette a au moins une ligne, et l'étendue du graphique n'est jamais nulle.
- `mesure_largeur.rs` (`relire_les_largeurs_de_la_photo`) : pas de largeur négative. `decalages_permis` garde le bord droit à `ECART_MIN_ENTRE_BORDS` au moins du gauche.
- `releve.rs` (`renoncer_a_placer`) : remettre `a_placer` à `false` ferait abandonner les visées par `suivre_l_objet` après « Refaire ». La question reposée est préférable.
- `profil/` et `pont/`, divisions par zéro et valeurs non finies : pas de garde ajoutée dans les calculs, les données sont contrôlées à l'entrée. Les altitudes non finies deviennent des manques (`altimetrie.rs`), une ligne a au moins 2 points finis (`extraire_ligne`), les points d'un travers ou du profil en long sont à des distances toutes différentes, et `Tablier::niveau` ne divise que si `d0 < d <= d1`. L'intensité de référence nulle était déjà refusée dans `analyser`.
- `services_reseau.rs` (`lancer`) : le bouton « Vérifier » est déjà grisé pendant une vérification (`onglet_application.rs`).
- `ponts/lecture.rs` (`fin - 1`, `graines` / `boite_autour`) : `Noeud::profondeur` est un `i32` signé (`0..=PROFONDEUR_MAX`), donc aucun *underflow* possible ; `extraire_ligne` garantit au moins 2 points finis et `chute::mesurer` exige `CASES_MIN = 4`.
- `carte/espace_carte.rs` (`FormeBarre::EnLigne`) et `carte/selecteur_fond.rs` (`tient_ouverte`) : `LARGEUR_MIN_CARTE = 336 px` (`requeteur.rs`), `FENETRE_MIN` (`partage.rs`) et `TAILLE_MIN = 480×360` (`fenetre_carte.rs`) empêchent tout débordement à gauche ou retournement de popup.
- `sig/mod.rs` (`ResultatFichier::Enregistre` sans `identite`, `recaler_au_clavier`, `suppression_au_clavier`) : tous les chemins de retrait ou remplacement vérifient `en_cours_fichier()`, et le clavier est déjà gardé par `clavier_photo_bloque`.
- `photo/mod.rs` (`garder_d_avance` avant `ATTENTE_HD`) : `vue_dessus.rs` ne remplit `adresses_d_avance` qu'après `ATTENTE_PREPARATION` (700 ms > `ATTENTE_HD` = 600 ms).
- `photo/capture.rs` (`occupee()` sans `self.demande.is_some()`) : le seul appelant (`visionneuse.rs`) est derrière `masque.is_none()`, or `self.demande.is_some()` implique `masque().is_some()`.
- `photo/panorama.rs` (tuiles de bord plus petites que la grille) : comportement conditionnel au serveur Panoramax ; aucun cas réel n'est observé (seul un test synthétique `720×100` existe).
- `photo/photo_absente.rs`, `photo/visionneuse.rs` (largeur/hauteur ≤ 0), `photo/mouvement.rs`, `photo/navigation_sol.rs`, `photo/dates.rs`, `photo/carte_dates.rs`, `photo/barre_lecture.rs`, `photo/fichier_image.rs`, `photo/point_pr.rs`, `photo/table_couches.rs`, `dessus/raccords_dessus.rs` (clé `sol_plat`) : bornés par les tailles minimales de fenêtre/zone ou par les invariants amont.
- `photo/barre_photo.rs` (rognage des 3 derniers boutons du groupe de gauche en vue partagée à `FENETRE_MIN`, ~249 px pour ~324 px) : laissé tel quel sans modifier la maquette ; `Ctrl+Z` et `Ctrl+Y` restent utilisables.

---

## 1. Synthèse globale (métriques statiques)

| Indicateur | Observation |
| --- | --- |
| **Espace de travail** | 5 crates (`geo`, `services`, `interface`, `coeur`, `appli`), Rust édition 2024, toolchain `1.100.1`, **256 fichiers `.rs`** (~128 645 lignes : 65 196 code, 63 449 tests) |
| **Répartition** | `geo` : 4 f. (415 / 156 L) ; `services` : 14 f. (5 175 / 2 516 L) ; `interface` : 10 f. (4 411 / 1 627 L) ; `coeur` : 88 f. (20 967 / 13 651 L) ; `appli` : 140 f. (44 228 / 35 499 L) |
| **Hygiène** | **0** en-tête SPDX manquant ; **0** I/O dans `coeur` hors modules `#[cfg(test)]` ; **0** référence à `visura` dans `geo`/`services`/`interface` ; **1** seul bloc `unsafe` dans tout le dépôt (`crates/appli/src/dossier/association.rs:46`, `SHChangeNotify` avec commentaire `SAFETY` et tests) |
| **Paniques potentielles (hors tests)** | **1** `.unwrap()` applicatif identifié (`crates/appli/src/profil/en_long.rs:466`, à vérifier en passe `appli` ; les 8 autres sont dans `coeur/src/profil/long/tests.rs`), **32** `.expect()`, **4** `unreachable!()` |
| **Attributs `#[allow(...)]` (hors tests)** | **14** occurrences, toutes `#[allow(clippy::too_many_arguments)]` (`coeur/src/sig/projection.rs` ×4, `appli/src/profil/export/pdf.rs` ×4, `appli/src/sig/fiche_sig/pdf.rs` ×3, `appli/src/boite/boite_infos.rs`, `appli/src/dessus/vue_dessus.rs`, `appli/src/profil/export/png.rs`) |
| **Concurrence brute** | `try_recv()` présent à 10 endroits hors tests (dont 5 dans `interface/src/requeteur.rs`) et plusieurs `std::thread::spawn` directs (`interface/src/requeteur.rs`, `tuiles.rs`, `ortho_plus/chargement.rs`, `appli`) — à auditer en détail lors des passes `interface` et `appli` |
| **Gros fichiers (> 1 500 L)** | Concentrés dans `services` (`lieu.rs` 1 663 L) et surtout `appli` (`mesures/mesure_hauteur.rs` 3 133 L, `sig/mod.rs` 2 678 L, `profil/scene.rs` 2 664 L, `photo/visionneuse.rs` 2 466 L, `dessus/rendu_dessus.rs` 2 424 L, `dessus/vue_dessus.rs` 2 228 L, `mesures/dessin_hauteur.rs` 2 074 L, `main.rs` 1 995 L, `carte/mod.rs` 1 903 L, `photo/rendu_photo.rs` 1 600 L, `sig/fiche_sig/mod.rs` 1 593 L) |

---

## 2. Crates partagées avec Trajecta (`geo` et `services`)

### `crates/geo` (lecture intégrale)

Code très propre, compact et bien testé. Quelques détails de robustesse et de propreté :

- `crates/geo/src/geodesie.rs:96` (`lambert93_vers_wgs84`) : calcule `let lon = LAMBERT93_LON0_DEG + (dx / -dy).atan().to_degrees() / LAMBERT93_N;`. Si `dy == 0.0` (point à `y == LAMBERT93_YS`), `dx / -dy` donne `±∞` (ou `NaN` si `dx == 0.0`), et le signe de `-dy` est perdu si `dy > 0.0`. Remplacer `(dx / -dy).atan()` par `dx.atan2(-dy)` est exact sur tous les quadrants et sûr pour `dy == 0.0`.
- `crates/geo/src/geodesie.rs:41-42` (`EmpriseWgs84::elargie`) : `let latitude = self.lat_min.abs().max(self.lat_max.abs()); let lon = lat / latitude.to_radians().cos();` peut diviser par zéro ou inverser le signe si `latitude >= 90.0` (sans risque en France métropolitaine, mais `.min(89.9)` ou `.cos().max(0.01)` comme dans `services/src/panoramax.rs:716` sécurise la fonction publique).
- `crates/geo/src/geodesie.rs:5-8` : commentaire d'en-tête obsolète issu de Trajecta (« *n'intervient pas dans le calcul du dévers… Il sera ajouté au jalon 2* »), alors que `geo` est partagé et que Visura possède déjà un module géoïde.
- `crates/geo/src/territoire.rs:9` vs `crates/geo/src/departements.rs:95` : légère divergence d'un dix-millième de degré sur `lon_min` de la Côte-d'Or (`4.0652` dans `EMPRISE_COTE_DOR` contre `4.0651` dans `DEPARTEMENTS["21"]`).

### `crates/services` (lecture intégrale)

Ensemble très solide : `https_only(true)` sur `ClientWeb`, `reponse::octets`/`texte` bornés en taille (256 Mio) et en durée (15 s), écriture atomique sans suivi de lien symbolique (`fichier.rs`), cadencement anti-429 centralisé sur `ClientWeb`, validation des identifiants Panoramax. Points à corriger ou durcir :

#### 2.1. Sécurité, paniques potentielles et garde-fous disque / mémoire

- `crates/services/src/requeteur.rs:483` (`prs_de_route`) : la clé de cache est construite directement par `format!("prs_{code_departement}_{route}")` puis jointe au dossier de cache (`cache.rs:42`). `route` pouvant provenir de la saisie utilisateur (`normaliser_route` ne retire que les espaces), une valeur contenant `/`, `\`, `..` ou un caractère interdit sous Windows (`:`, `*`, `?`, `<`, `>`) peut provoquer un chemin invalide ou sortir du sous-dossier `requeteur`. Assainir ou encoder la clé de cache (sur le modèle de `cle_de_cache` ou un encodage hexadécimal).
- `crates/services/src/mvt.rs:133` (`projeter_tuile`, appelée par les fonctions publiques `decoder_tuile_mvt` et `tuile_geoplateforme`) : `let n = f64::from(1u32 << z);` **panique** (débordement de décalage) si `z >= 32`. Utiliser `2f64.powi(i32::from(z))` ou borner `z`.
- `crates/services/src/lieu.rs:922-928` (`CacheLieux::garder`) : `CacheLieux::new(capacite)` est publique ; si `capacite == 0`, `if entrees.len() >= self.capacite { entrees.remove(0); }` **panique** sur un vecteur vide.
- `crates/services/src/cache.rs:88-90` (`ecrire_fichier_si_place`) : contrôle `libre >= ESPACE_LIBRE_MINIMAL_OCTETS` avant écriture, sans retrancher la taille de `contenu` (`libre.saturating_sub(contenu.len() as u64) >= ESPACE_LIBRE_MINIMAL_OCTETS`). Écrire un gros fichier (ex. plage LiDAR / dalle) juste au-dessus de 3 Go peut faire passer le disque sous le seuil absolu des 3 Go libres.
- `crates/services/src/cache.rs:146-148` (`vider_dossier`) : teste `chemin.is_dir()` (qui suit les liens symboliques), alors que `lister_fichiers` (ligne 119) utilise `entree.metadata()` précisément pour ne pas les suivre. Utiliser `entree.file_type()` (qui ne suit pas les liens) garantit la cohérence et évite un appel `stat` supplémentaire.
- `crates/services/src/nuage.rs:459-470` (`cle_de_cache`) : le nom de fichier réutilise l'URL complète de la dalle COPC assainie + l'intervalle d'octets (~140 à 200 caractères). Cumulé avec `%LOCALAPPDATA%\visura\donnees\nuage\`, le chemin complet peut approcher ou dépasser la limite `MAX_PATH` (260 caractères) sous Windows et faire échouer silencieusement le cache. Préférer un nom court (nom de dalle ou empreinte hexadécimale + plage d'octets).
- `crates/services/src/panoramax.rs:345-355` (`dimensions`) : contrairement à `entier_positif` (`panoramax.rs:154`), `dimensions` ne vérifie ni `is_finite()` ni `<= f64::from(u32::MAX)` avant le cast `as u32`.
- `crates/services/src/nuage.rs:230-241, 285` (`ouvrir`, `pages`) : `Dalle` ne valide pas que `echelle`, `origine`, `centre` et `demi` sont finis (`demi > 0.0`), et `pages` ne plafonne ni `profondeur` ni le nombre total de pages téléchargées (une dalle malformée sans cycle peut déclencher des milliers de requêtes). De même, `CurseurSansFin::seek` (`nuage.rs:418-427`) fait `self.position as i64 + ecart` sans arithmétique saturante/vérifiée.

#### 2.2. Fiabilité réseau, cohérence des caches et logique métier

- `crates/services/src/altimetrie.rs:175-182` (`interroger_ressource`) : tout échec de `interroger_par_post` (y compris après 4 tentatives `429`, une panne 5xx ou une coupure réseau) déclenche aussitôt `interroger_par_get` par lots de 150 points (jusqu'à 4 tentatives `429` par lot). En situation de saturation ou hors ligne, cela multiplie les requêtes et l'attente. Ne basculer en GET que si le serveur rejette le POST (ex. `400`, `405`, `413`, `415`).
- `crates/services/src/admin.rs:463-478` (`charger_pr_emprise`) : la clé de cache arrondit les bornes à **2 décimales** (`{lat_min:.2}...`, ≈ 1 km) tandis que la requête WFS demande **4 décimales** (`{lat_min:.4}...`). Deux emprises proches (à quelques centaines de mètres) partagent la même clé de cache et peuvent rater des PR près des bords.
- `crates/services/src/lieu.rs:1032` (`decrire_lieu`) : la clé de `CACHE_LIEUX` (`"{lon:.5},{lat:.5},{sequence}"`) n'inclut pas `cap_deg`. Sans séquence (ou quand la séquence ne départage pas), deux photos prises au même carrefour avec des caps orthogonaux se partagent la même entrée de cache.
- `crates/services/src/requeteur.rs:384-412` (`routes_du_departement`) : boucle de pagination `loop { ... if nb < page { break; } start += page; }` sans plafond de pages ; si le serveur WFS ignore `STARTINDEX`, la boucle ne termine jamais.
- `crates/services/src/nuage.rs:493-496` (`telecharger`) : sur HTTP `429`, repousse d'un délai fixe de 2 s au lieu de respecter l'en-tête `Retry-After` via `duree_attente_429` (contrairement à `altimetrie.rs` et `panoramax.rs`).
- `crates/services/src/lieu.rs:116-135` (`simplifier`) vs `crates/services/src/admin.rs:249-277` (`normaliser_nom_commune`) : deux fonctions de normalisation de noms français coexistent avec des règles différentes ; dans `lieu.rs::simplifier`, les ligatures `'œ'` et `'æ'` ne sont pas converties en `"oe"`/`"ae"`, si bien que `split(|c| !c.is_ascii_alphanumeric())` découpe `"Saint-Jean-de-Bœuf"` en `"saint jean de b uf"` (risque de non-correspondance avec la base adresse ou la commune).
- `crates/services/src/lieu.rs:283-286` (`lire_troncons`) : lit `position_par_rapport_au_sol` uniquement via `.as_str()`, contrairement à `voirie.rs::niveau` (`:228-237`) qui gère aussi les entiers JSON.
- `crates/services/src/voirie.rs:218-221` (`est_carrossable`) : teste `NOMS_DE_CHEMINS` (`"CHE"`, `"CHEM"`, `"CHEMIN"`) par égalité sensible à la casse et `split(' ')` ; un nom en casse mixte (`"Chemin de ..."`) échappe au filtre.
- `crates/services/src/lieu.rs:675-680` (`lire_ecluse`) : moyenne tous les sommets de l'anneau GeoJSON fermé, comptant donc le premier sommet deux fois (léger biais du centroïde).
- `crates/services/src/admin.rs:399-410` (`charger_noms_communes_cote_dor`) : fonction figée sur le département `"21"` dans une crate partagée avec Trajecta ; généraliser avec `code_departement: &str` (comme `charger_infos_communes`) et utiliser `echapper_cql` dans les filtres WFS publics prenant `code_departement: &str` (`admin.rs`, `requeteur.rs`).
- **Duplication mineure dans `services`** : percent-encoding URL dupliqué entre `requeteur.rs:90-100` (`encoder_url`) et `panoramax.rs:857-868` (`encoder_pour_adresse`) ; normalisation de noms français dupliquée entre `admin.rs` et `lieu.rs`.

---

## 3. Chaîne build, outillage et CI

### Points solides confirmés

- Workflows GitHub (`controles.yml`, `windows-portable.yml`) très propres : actions épinglées par empreinte SHA, `permissions: contents: read`, `--locked` déjà en place sur toutes les commandes Cargo, `fail-fast: false` sur la matrice Linux/Windows, liaison `+crt-static` (`.cargo/config.toml`) avec vérification `dumpbin /dependents` et empreinte SHA-256 de l'archive portable.
- `tools/licences.sh` utilise déjà `export LC_ALL=C` et `cargo tree --locked` pour Linux + Windows, et est contrôlé en pre-commit (`lefthook.yml`) et en CI.
- `crates/appli/src/dossier/association.rs` (seul bloc `unsafe` du dépôt) est bien encapsulé, commenté `SAFETY`, et couvert par deux tests sur une clé de registre temporaire.

### Points à corriger

- `crates/appli/build.rs:8,15,39-46` :
  - vérifie `assets/planche-accueil-nuit.svg`, mais pas `assets/planche-accueil-jour.svg` (pourtant présent dans `assets/` et régénéré par `assets/composer-accueil.py`) ;
  - `MANIFESTE_WINDOWS` contient `version="1.0.0.0"` en dur au lieu d'injecter `CARGO_PKG_VERSION` (ex. `0.1.0.0`).
- `tools/installer-bureau.sh:25` : `sed "s|^Exec=EXECUTABLE |Exec=\"$executable\" |"` casse ou s'injecte si le chemin du dépôt contient `|`, `&`, `\` ou `%` (caractère spécial de la spec Desktop Entry). Remplacer par un échappement propre en shell.
- `tools/avis-securite.py:32-44` : ne gère pas la pagination `next_page_token` éventuelle de l'API OSV `/v1/querybatch` ni les lots > 1 000 paquets, et remonte un traceback brut en cas d'erreur réseau/HTTP.

---

## 4. `crates/interface` (partagé avec Trajecta)

### `crates/interface` (lecture intégrale)

Architecture de rendu et de chargement soignée (`Tache`, arrêt propre des pools de fils dans `Drop`, `https_only(true)` sur `SourceIgn`, dégradation gracieuse du thème bureau, WCAG pour le contraste de sélection). Plusieurs points notables de concurrence, de robustesse et de performance, qui bénéficieront aussi à Trajecta :

#### 4.1. Concurrence, blocages d'état et doublons réseau

- `crates/interface/src/requeteur.rs:146-247` (`relever_taches`) : les 5 tâches asynchrones (`rx_lieu`, `rx_contour`, `rx_routes`, `rx_prs`, `rx_loc`) utilisent `std::thread::spawn` + `mpsc::channel` + `if let Ok(...) = rx.try_recv()` **sans traiter `TryRecvError::Disconnected`**. Si un fil panique, le récepteur reste `Some(...)` définitivement (spinner « Requête IGN… » figé, bouton « Aller » bloqué, liste des routes non rechargeable). Migrer vers `crate::tache::Tache` (qui gère déjà `RedessinALaFin` et `Disconnected`) supprime ce risque et unifie le code. De plus, `RequeteurGeo` n'expose pas `tache_en_cours(&self) -> bool` pour bloquer un vidage de cache concurrent sous Windows, et `lieux_connus` (`:62, 170`) est une `HashMap` sans borne de taille.
- `crates/interface/src/ortho_plus/mod.rs:149-184` (`DemandesDeLaVue::new`, `toutes`) + `crates/interface/src/ortho_plus/chargement.rs:366-397` (`Etat::demander`, `prendre`, `ranger`) : entre les zooms 7 et 14 (`ZOOM_ROUTES_PRINCIPALES..ZOOM_VOIES`), `demandes.noms` et `demandes.routes` génèrent exactement les mêmes `Demande::PlanIgn(tuile)` en double, concaténées sans déduplication par `toutes()`. Comme `Etat::demander` ne déduplique pas `self.attente` et `Etat::prendre` ne revérifie pas `self.en_charge` / `self.pretes`, chaque tuile Plan IGN peut être chargée **deux fois en parallèle** et poussée deux fois dans `arrivees` (désynchronisant l'éviction FIFO).
- `crates/interface/src/ortho_plus/chargement.rs:384-397` (`Etat::ranger`) : les demandes globales uniques (`Demande::Communes`, `Demande::HierarchieCommunes`), chargées dès l'ouverture, partagent la même file FIFO `arrivees` (`PRETES_MAX = 512`) que les tuiles : après 512 tuiles parcourues, elles sont évincées puis rechargées/reparsées. Les exclure de l'éviction FIFO éviterait des rechargements inutiles.
- `crates/interface/src/tuiles.rs:240-260, 437-445, 479-489` (`SourceIgn`) :
  - `pile_cache` n'a aucun plafond de taille (contrairement à `pile_reseau` bornée à `MAX_FILE_RESEAU = 256`) : lors d'un déplacement rapide, elle accumule des tuiles hors champ ;
  - `telecharger_une_fois` classe HTTP `429` (`statut.is_client_error()`) en `ErreurTelechargement::Definitive` (aucun réessai ni temporisation), tandis que `traiter_reseau` (`:369-374`) reprogramme quand même un redessin/nouvel essai toutes les 5 s sur les erreurs `404`/`4xx` hors surimpression ;
  - `espace_suffisant` (`:479-489`) met en cache la vérification des 3 Go libres pendant 60 s (`INTERVALLE_ESPACE`) sans décompter les octets écrits par les 8 fils réseau dans l'intervalle.

#### 4.2. Paniques potentielles, géométrie et performance d'affichage

- `crates/interface/src/ortho_plus/noms_voies.rs:256` (`poser`, appelée par `places_possibles`) : `avances.len() - 1` **panique par soustraction négative** si `avances` est vide (mise en page sans glyphe). De même, les fonctions publiques `LigneEcran::new` (`:197, 207`) et `souder` (`:171-180`) paniquent si elles reçoivent une ligne de moins de 2 points.
- `crates/interface/src/tuiles.rs:116` (`emprise_tuile`, `pub fn`) et `crates/interface/src/ortho_plus/mod.rs:116` (`tuiles_visibles`) : `1u32 << tuile.zoom` panique si `zoom >= 32` (et `tuile.x + 1` / `tuile.y + 1` déborde si `u32::MAX`). Utiliser `2f64.powi(i32::from(zoom))` et `f64::from(x) + 1.0`.
- `crates/interface/src/ortho_plus/emprise.rs:79-95, 155-165` (`ajouter_trait`, `intermediaires`) : teste si la boîte englobante du segment touche `self.zone` / `self.boite`, mais **sans découper le segment sur cette zone** avant d'échantillonner tous les 4 px (disques) ou tous les 2 px (`decouper`). À fort zoom, un long segment traversant l'écran génère des milliers de disques et de points hors écran à chaque image.
- `crates/interface/src/theme.rs:148-156, 285, 432, 514` :
  - `alerte` (`:514`) applique `couleur` directement au lieu de `texte_colore(ui, couleur)`, réduisant le contraste de `COULEUR_VIGILANCE` en thème clair (ex. erreurs du requêteur) ;
  - `selecteur_segmente` (`:285`) et `trio_valeurs` (`:432`) appellent `ui.columns(len, ...)` sans garde sur tranche vide (`len == 0`) ;
  - `nombre` (`:148-156`) retire le signe `-` sur `"-inf"` (car aucun chiffre `1..=9`).

---

## 5. `crates/coeur`

### 5.1. `crates/coeur/src/sig` (lecture intégrale)

Module très bien structuré (import/export GeoJSON, CSV, Shapefile/ZIP en Rust pur, style/filtrage, projection dans la photo, remplissage en trapèzes). Points relevés :

- **Panique / corruption d'affichage dans `formater_nombre_fr`** (`crates/coeur/src/sig/mod.rs:256-282`) :
  - pour `|x| >= 1e16` (ex. `1e20` ou `1e300`), `x * 100.0` déborde vers `∞` ou dépasse `u64::MAX`, ce qui produit `centiemes = u64::MAX` et fait **paniquer** `b'0' + (centiemes / 10) as u8` (ou génère des octets hors `'0'..='9'`) ;
  - même sous `u64::MAX`, une erreur d'arrondi flottant dans `((abs - entier as f64) * 100.0).round()` peut donner `centiemes == 100` (`b'0' + 10 == b':'`). Calculer `total_centiemes = (x.abs() * 100.0).round()` avec garde `< u64::MAX as f64`, puis `entier = total / 100` et `centiemes = total % 100`.
- **Coordonnées non finies dans Shapefile `PolyLine` / `Polygon`** (`crates/coeur/src/sig/shapefile.rs:256-264`) : contrairement à `Point` (`:210`) et `MultiPoint` (`:227`), `parser_enregistrement_shp` ne vérifie pas `x.is_finite() && y.is_finite()` pour les lignes et polygones ; un `NaN` dans un `.shp` corrompu se propage dans `aire_signee`, `emprise` et la projection.
- **Durcissement de `extraire_zip` / `lire_shapefile_zip`** (`crates/coeur/src/sig/shapefile.rs:64-73, 440-480`) : utiliser `checked_add` sur les offsets/tailles ZIP (`loc_offset + 30`, `data_debut + taille_comp`, `pos + 46 + ...`), et ne décompresser que les fichiers utiles (`.shp`, `.dbf`, `.prj`, `.cpg`) plutôt que toute l'archive avant filtrage.
- **4 `#[allow(clippy::too_many_arguments)]` dans `projection.rs`** (`crates/coeur/src/sig/projection.rs:194, 270, 304, 398`) : `projeter_dans_photo`, `directions_objet`, `premiere_direction_sans_recalage` et `direction_point` répètent les mêmes 6 paramètres de photo ; les regrouper dans une struct `ContextePhoto<'a>` supprime 4 des 14 `#[allow(clippy::too_many_arguments)]` du dépôt.
- **Sémantique de `points_proches_sans_z`** (`crates/coeur/src/sig/projection.rs:64-93`) : la fonction reçoit `cameras: &[LonLat]`, ajoute toutes les caméras à la liste, mais ne collecte les sommets SIG sans `z` qu'autour de `cameras[0]` (à confirmer selon l'usage côté `appli`, et à documenter explicitement ou étendre à toutes les caméras).
- **Cas limites mineurs dans `sig`** :
  - `crates/coeur/src/sig/csv.rs:124-135, 235-238` : `ecrire_csv` ajoute `lon;lat` ou `wkt` même si `couche.colonnes` porte déjà une colonne de ce nom ; `decouper_lignes_csv` détecte le séparateur hors guillemets et, en cas d'égalité de comptage (`max_by_key`), préfère `,` à `;`.
  - `crates/coeur/src/sig/style.rs:241-430` : `calculer_style` fait 190 lignes (à découper en helpers par mode : couleur unique, dégradé, catégories).
  - `crates/coeur/src/sig/projection.rs:338-367` (`cadrer_directions`) : ne rejette pas d'éventuels angles non finis.

### 5.2. `crates/coeur` (racine — 22 fichiers, lecture intégrale)

Cœur géométrique et statistique très lisible, fidèle à `web-measures` (sommation de Neumaier `somme.rs`, sommation par paires de numpy dans `verticales.rs`, zéro I/O, couverture de tests dense). Points relevés :

#### 5.2.1. Propagation silencieuse de `NaN` / divisions par zéro dans les fonctions publiques

- `crates/coeur/src/relief.rs:101-139, 144-200` (`plan`, `diagnostiquer`) : si `altitudes` contient `Some(f64::NAN)`, le test de pivot `a[pivot][colonne].abs() < 1e-12` vaut `false` sur `NaN`, donc `plan()` retourne `Some((NaN, NaN, NaN))`. Ensuite toutes les comparaisons `> ECART_PLAN_MAX`, `> PENTE_MAX`, `> RUPTURE_MAX` valent `false` : **`diagnostiquer` retourne un diagnostic avec `raisons` vide (relief jugé sain !)**.
- `crates/coeur/src/triangulation.rs:341-352, 556-566, 695-703, 733` (`inverse_3x3`, `trianguler_3d`, `controler_distances`, `resultat_en_plan`) :
  - dans `trianguler_3d`, si `AltitudeSol.incertitude <= 0.0` (ou non fini), `1.0 / (sigma * sigma)` vaut `+∞`, produisant `NaN` dans `inverse_3x3` ;
  - dans `inverse_3x3` (`det.abs() < 1e-12`), `resultat_en_plan` (`det.abs() < ...`) et `controler_distances` (`minimum < 0.5`, `maximum > DISTANCE_MAX`), chaque comparaison renvoie `false` sur `NaN`, laissant sortir `Ok(Triangulation { position: NaN, ... })` au lieu d'une erreur.
- `crates/coeur/src/hauteur.rs:170-182, 297` (`Scene::hauteur`, `mesurer`) : `if sommet.elevation > ELEVATION_SOMMET_MAX` et `if valeur <= 0.0` valent `false` sur `NaN` ; un angle ou une hauteur non finie passe en `Ok(Hauteur { valeur: NaN, ... })`.
- `crates/coeur/src/sol.rs:84-97` (`intersecter`) : si `hauteur_camera <= 0.0` ou si deux échantillons consécutifs donnent `f_prec == 0.0 && f == 0.0`, `f_prec / (f_prec - f)` produit `0.0 / 0.0 = NaN` et retourne `Ok((NaN, NaN))`.
- `crates/coeur/src/points.rs:158-174` (`sur_le_plan`) : `nu.abs() < 1e-6`, `t <= 0.1` et `t * ... > PORTEE_MAX` laissent passer `NaN` en `Ok(([NaN; 3], NaN))`.
- `crates/coeur/src/releve.rs:146-164` (`poser_au_sol`) : ne rejette ni `inclinaison` non fini / `<= -90°` ni `hauteur_camera <= 0.0` (sinon `distance <= 0.0`, `Inf` ou `NaN` et division par `hauteur_camera`).
- `crates/coeur/src/sol_vehicule.rs:130-156, 206-237` (`pentes`, `modele_sequence`) : ne filtre pas les altitudes ou observations non finies ; sur `NaN`, `sigma_brut > SIGMA_MAX` vaut `false` et renvoie `Some(ModeleSequence { decalage_tangage: NaN, ... })`.
- `crates/coeur/src/largeur.rs:334-348` (`metres_par_pixel_hd`) : si `decalage` sort de `[-DEMI_LONGUEUR, DEMI_LONGUEUR]`, `a > b` donne un pas négatif ; aucune garde sur `angle > 0.0` ni `largeur_hd > 0.0`.
- `crates/coeur/src/vue.rs:103-170` (`position`, `segment`, `zoomer`) : pas de garde sur `rapport > 0.0` (division par zéro si `rapport == 0.0`) ni sur `facteur > 0.0` dans `zoomer`.
- `crates/coeur/src/inclinaison.rs:41-44` (`unitaire`) et `crates/coeur/src/calage.rs:76` (`Inclinaison::depuis_verticale`) : division par `norme == 0.0` dans `unitaire` (exposée par `par_verticales_elargies` sur données désérialisées) et `.min(1.0).acos()` sans borne basse `.clamp(-1.0, 1.0)`.

#### 5.2.2. Logique métier, parseur géoïde et maintenabilité

- **Bug métier dans `Calage::modele_de_la_sequence`** (`crates/coeur/src/calage.rs:179-194`) : lors du calcul du modèle de décalage caméra/véhicule sur une séquence, `self.photos.values()` inclut des photos qui peuvent être marquées sur un pont dans `self.ponts_par_photo` (alors que `inclinaison()` exclut les ponts avant d'utiliser le modèle). Le sol LiDAR sous un pont (tablier absent du MNT) pollue alors le modèle de la séquence.
- **Motif trompeur dans `precision.rs`** (`crates/coeur/src/precision.rs:163-179, 365-391`) :
  - `demarrer` accepte `Some(p) if p <= PRECISION_DECLAREE_MAX` sans vérifier `p.is_finite() && p > 0.0` (`0.0` ou négatif accepté comme précis) ;
  - dans `verifier_hauteurs`, si une portion est rejetée uniquement parce que `hauteur` sort de `HAUTEUR_CAMERA_PLAUSIBLE` (`0,5..=4,0 m`), le `motif` affiché dit « *écart RTK − sol variable de X cm* » (même si `X == 2 cm`) au lieu d'indiquer une hauteur de caméra hors plage.
- **Durcissement de `geoide.rs`** (`crates/coeur/src/geoide.rs:84-97, 195-215`) : `Grille::decoder` (publique) n'utilise pas `checked_add`/`checked_mul` sur les offsets/tailles TIFF, ne vérifie pas que `dx > 0.0 && dy > 0.0` (finis), ni que le nombre de tuiles `adresses.len()` couvre bien toute la grille (des tuiles manquantes laissent des zéros silencieux).
- **`crates/coeur/src/decodage.rs:41-43`** : ajouter `largeur > 0 && hauteur > 0` et `checked_mul` dans `dimensions_acceptees` (important pour la compatibilité 32 bits / `wasm32` mentionnée en en-tête).
- **`crates/coeur/src/verticales.rs:173-350`** : `segments` fait 178 lignes (à découper en calcul du gradient, plans de pentes et recherche de pics par fenêtre), et ajouter une assertion de compilation `const _: () = assert!(NOMBRE_PENTES <= 256);` pour le cast `k as u8` (`:286`).

### 5.3. `crates/coeur/src/dessus` (27 fichiers, lecture intégrale hors tests)

Sous-module très soigné (vue du dessus, maillage du véhicule masqué, incertitudes composées, export GeoTIFF en Rust pur, recalage multi-photos par FFT et moindres carrés robustes). Points relevés :

#### 5.3.1. Paniques potentielles et propagation de `NaN`

- `crates/coeur/src/dessus/raccords/outils.rs:8-33` (`resoudre`, utilisé aussi par `terrain.rs`, `blocs.rs`, `ajustement.rs`) : le choix du pivot utilise `total_cmp`, qui classe **`NaN` au-dessus de `+∞`**. Une seule entrée `NaN` est choisie comme pivot, `a[pivot].abs() < 1e-12` vaut `false` sur `NaN`, et `resoudre` renvoie `Some(vec![NaN; n])` au lieu de `None` (de plus, `a.len() == n * n` n'est pas vérifié).
- `crates/coeur/src/dessus/terrain.rs:94-96, 116-123, 146-158, 200` (`Grille`) :
  - `Grille::nouvelle(1, vec![z])` retourne `Some`, mais `altitude_et_pente` calcule `borne = (1 - 1) - 0.001 = -0.001` puis appelle `.clamp(0.0, -0.001)` qui **panique** (`min > max`) ; `nouvelle` devrait exiger `cote >= 3 && cote % 2 == 1` et des altitudes finies ;
  - `Grille::centrale(cote)` panique par soustraction négative si `cote > self.cote` ;
  - `Grille::lisser` divise par `poids == 0.0` si `long <= 0.0` ou `travers <= 0.0`.
- `crates/coeur/src/dessus/masque.rs:148-159, 212-235, 344-346` (`SousLeVehicule`) :
  - `reconstitution` et `cote_de_la_voisine` indexent `[f64; VOISINES_MAX]` et calculent `1 - rang` sans borner `nombre = self.photos.voisines.len().min(VOISINES_MAX)` (panique si plus de 2 voisines sont passées) ;
  - `croisement` (`:344-346`) produit `0.0 / 0.0 = NaN` si `avant.1 == apres.1`.
- `crates/coeur/src/dessus/tuiles.rs:28-35` (`tuile_du_pixel`) et `nappe.rs:78-128` (`Nappe::triangles`, `tuiles`) : `lignes - 1` panique si `lignes == 0` (si `grilles` contient `Some((0, 0))`), et `Nappe::triangles`/`tuiles` indexent `parts[rang]` et `voisines[rang]` sans garde de longueur.
- `crates/coeur/src/dessus/raccords/ajustement.rs:89-135` (`moindres_carres`) : `lignes.chunks_exact(k)` **panique** si `libres` est vide (`k == 0`) ; si un `a_priori` vaut `0.0` (ex. `sigma_inclinaison == 0.0`), `(SIGMA_DE_LA_MESURE / sigma).powi(2)` produit `+∞` puis `NaN`.
- `crates/coeur/src/dessus/raccords/blocs.rs:128, 344, 425` (`blocs_retenus`, `mesurer`, `pic_du_bloc`) : fonctions publiques exposant `Parametres` ; `step_by(0)` panique si `p.pas == 0`, `cotes - 3` panique si `p.recherche == 0`, et `p.cote == 0` divise par zéro.
- `crates/coeur/src/dessus/raccords/dessin.rs:173-180` (`moyenne_d_une_ligne`) : `i.clamp(0, n as isize - 1)` panique si `n == 0`.
- `crates/coeur/src/dessus/raccords/gris.rs:26, 98, 128` (`Panorama`) : `largeur * hauteur * 4` et `colonnes * lignes` sans `checked_mul` ; `Panorama::lire` vérifie `v.floor()` mais pas `x.is_finite()` (un `x = NaN` injecte `NaN` dans `passe_haut` et la FFT).
- `crates/coeur/src/dessus/incertitude.rs:60-87, 166-184, 380-423` : division par `pose.hauteur == 0.0` dans `incertitude` / `erreur_d_un_bout` ; `instant_iso` accepte des heures/minutes décimales et ne vérifie pas que le fuseau (`dh`, `dmin`) est fini et dans `0..24` / `0..60` (un fuseau malformé comme `"+NaN:00"` renvoie `Some(NaN)`).

#### 5.3.2. Fragilités de structure et duplication

- `crates/coeur/src/dessus/geotiff.rs:212-247` (`ecrire`) : `debut_bande` est calculé **avant** `etiquettes.sort_by_key(|e| e.code)`, alors que l'alignement sur 8 octets des annexes dépend de l'ordre des étiquettes de taille `> 4`. Aujourd'hui le tableau est déjà trié et seule `StripOffsets` (4 octets) est ajoutée, mais l'ajout ultérieur d'une étiquette hors ordre pourrait rendre `debut_bande` inférieur à la fin réelle des annexes et **tronquer les GeoKeys** lors de `fichier.resize(debut_bande, 0)`. Trier avant de calculer `debut_bande` (ou calculer `StripOffsets` après avoir rempli `annexe`) élimine définitivement ce risque.
- **Duplication de `mediane` dans `coeur`** : 5 implémentations locales coexistent (`precision.rs`, `verticales.rs`, `dessus/pose.rs`, `dessus/masque.rs`, `dessus/raccords/outils.rs`). Les factoriser dans un petit module interne clarifierait les conventions (`f64` moyenne paire vs `f32`).

### 5.4. `crates/coeur` (`profil` & `pont`, lecture intégrale)

Ensemble riche, directement porté et adapté de `web-measures`, bien découpé entre `pont` (4 fichiers, 909 L) et `profil` (10 fichiers non-test, ~4 028 L). Plusieurs paniques potentielles sur géométries dégénérées, divisions par zéro / `NaN`, un bug de prolongement de route sur boucle et une contradiction sur les bords de tablier ont été relevés.

#### 5.4.1. Bugs logiques et paniques potentielles

- `crates/coeur/src/profil/route.rs:259-277` (`prolonger`) : `let mut restants` est reconstruit **à l'intérieur** de la boucle `for _ in 0..2`. Sur un giratoire, une boucle ou une route courte fermée (< 120 m de circonférence) portant le même nom, le second passage réutilise tous les tronçons déjà consommés au premier passage, dupliquant la géométrie prolongée et les `ouvrages` associés. Déclarer `restants` avant la boucle `for _ in 0..2` corrige le bug et évite une allocation.
- `crates/coeur/src/profil/bord.rs:310-382` (`accorder_bords`, `accorder_separateurs`) : les travers situés sur un tablier (`en_l_air == true`), initialisés à `OrigineBord::LargeurType`, sont **écrasés** par `OrigineBord::Voisins` dès que 3 autres travers ont trouvé un bord au relief (`bord.origine != OrigineBord::Relief` sélectionne aussi les travers de tablier). Cela contredit le commentaire de `lire_bords` (« *Sur un tablier …, bords et séparateurs restent à la largeur type* »). Exclure `en_l_air[i]` de l'accordement (ou distinguer une origine dédiée).
- `crates/coeur/src/profil/route.rs:285-296, 340, 428` (`suite_de_la_route`, `voies_au`, `point_a`), `pont/mod.rs:171` (`bouts`), `pont/terrain.rs:76-82, 189-215` (`Lecture::preparer`, `mettre_bout_a_bout`, `raccord`) : indexations directes `ligne[0]`, `ligne[1]`, `ligne[ligne.len() - 1]`, `lignes[0]`, `suite[1..]` qui **paniquent** si un `Troncon` fourni dans `troncons` a une `ligne` vide ou d'un seul point, ou si `lignes` est vide dans `pont/terrain.rs`. Filtrer `ligne.len() >= 2` aux frontières publiques.
- `crates/coeur/src/profil/eau.rs:105-128, 263-275` (`calculer`, `dans_les_anneaux`) : `croisement` utilisant `EPS = 1e-9` aux extrémités des segments, un travers passant exactement par un sommet partagé entre deux arêtes d'un polygone d'eau peut enregistrer deux fois la même intersection, créant une `TraverseeEau` de longueur nulle ou décalant l'appariement pair/impair `chunks(2)` (inversant dedans/dehors pour la suite du travers). De plus, `dans_les_anneaux` itère `pts.windows(2)` en supposant les anneaux déjà fermés.

#### 5.4.2. Sûreté numérique (`NaN`, divisions par zéro)

- `crates/coeur/src/profil/plateforme.rs:107-115` (`pente_vers_la_droite`) : divise `-100.0 * sxz / sxx` sans vérifier `sxx > 0.0`. Si tous les points partagent la même abscisse, la fonction renvoie `Some(NaN)`, qui se propage dans `Serie::de` (`dispersion = NaN`, `dispersion > DISPERSION_MAX` vaut `false`) jusqu'à renvoyer `Devers::Unique(NaN)`.
- `crates/coeur/src/profil/chute.rs:301-320` (`ajuster_droite`) et `ouvrages.rs:277-289` (`ajustés`) : divisent par `sxx` sans vérifier `sxx > 0.0` (des abscisses dupliquées produisent une pente `NaN` et un `Tablier` corrompu). De même, `Tablier::niveau` (`ouvrages.rs:124-131`) divise par `d1 - d0` sans garder `d1 == d0`, et `creux_comblés` (`ouvrages.rs:437, 444, 487, 519`) divise par `db - da` sans garder des abscisses identiques.
- `crates/coeur/src/profil/nuage.rs:164-193` (`analyser`) : ne filtre pas les coordonnées / altitudes / intensités non finies (`NaN`/`±∞`). Un point `NaN` passe le filtre `le_long.abs() > DEMI_BANDE` (`false`), retombe dans la case `k = 0` (`case_de(NaN) == 0`, pile sous l'origine) et pollue `intensites[0]`, `mix[0]`, `eau[0]` ; une altitude végétation `NaN` en premier point laisse `f64::MIN` dans `vegetation`. Vérifier `reference.is_finite() && reference > 0.0` également.
- `crates/coeur/src/profil/long.rs:321-342` (`ajuster`), `travers.rs:197-209` (`altitude_a`) et `pont/chute.rs:177-184` (`par_case`) : les valeurs `NaN` franchissent `sxx <= 0.0`, `distance < 0.0` ou le tri des points sans filtre `is_finite()`, produisant des résultats `Some(NaN)`.

#### 5.4.3. Maintenabilité, cohérence et duplications

- `crates/coeur/src/profil/ouvrages.rs:146-153, 384-396` (`portees_des_ponts`, `corriger`) : `nom_du_pont` est évalué sur chaque tronçon **avant** fusion des tronçons contigus (`reunis`), ce qui peut manquer un toponyme tombant dans l'intervalle `<= RACCORD` ; par ailleurs, un pont BD TOPO sans tablier poussé dans `sans_tablier` perd son `nom` lorsqu'il est reconstruit par `creux_comblés`. Enfin, `ouvrages.rs` est le seul fichier du dépôt à utiliser des identifiants accentués (`culée_au_bout`, `ajustés`, `creux_comblés`, `à_rebours`, `DIP_PORTÉE`) et le tertiaire `if way > 0.0` (`:344-345`) renvoie les mêmes bornes dans les deux branches.
- `crates/coeur/src/profil/route.rs:138-140, 295` : `troncon_sur_le_pont` est appelé deux fois quand `ponts_autorises` vaut `true` ; dans `suite_de_la_route`, deux sommets initiaux confondus sur le tronçon suivant (`suite[0] == suite[1]`) donnent `cosinus == 0.0` et font rejeter un prolongement pourtant valide.
- `crates/coeur/src/profil/nuage.rs:147-340` (`analyser`, 193 L) : fonction longue mêlant projection/classement, référence d'enrobé, peinture/herbe/séparateur et travers voisins ; gagnant à être découpée en étapes nommées.
- **Duplication de `mediane` dans `coeur`** : 8 implémentations locales au total (en comptant `pont/chute.rs:200`, `profil/bord.rs:384` `mediane_haute`, `profil/nuage.rs:348` et `profil/mod.rs:344` `arret_median` en plus des 5 relevées en section 5.3), avec deux conventions distinctes (moyenne des deux milieux sur série paire vs élément supérieur sans interpolation) qu'un utilitaire interne explicite (`mediane` / `mediane_haute`) clarifierait.

---

## 6. `crates/appli`

### 6.1. Orchestration racine, `dossier` et `fenetre` (24 fichiers non-test, lecture intégrale)

Architecture soignée : mono-instance verrouillée (`dossier/passage.rs`), sauvegarde atomique et contrôle d'extension (`enregistrer_sous.rs`), gestion propre du plein écran à la fermeture (`fenetre/affichage.rs`), seul `unsafe` du dépôt (`dossier/association.rs:46`, `SHChangeNotify`) correctement justifié et testé, et règle de l'écran d'accueil bien respectée par `afficher_les_fenetres_de_message`. Points à corriger :

- `crates/appli/src/main.rs:239` (`Visura::new`) : `let (client, _) = ClientWeb::avec_cache_defaut(APPLICATION);` **ignore silencieusement** l'avertissement renvoyé lorsque le cache disque ne peut être activé (notamment sous le seuil absolu des 3 Go libres), alors que l'état sans cache est connu ailleurs (`main.rs:765`). Conserver et afficher cet avertissement dans l'onglet « Application » (ou la bannière).
- `crates/appli/src/main.rs:584, 640, 756` (`relever_photos`, `relever_vidage_cache`) et `filtres.rs:479, 488` (`avancer`) : contrairement à `dossier/mod.rs:175` et `favoris.rs:407, 456`, ces appels à `tache.relever()` ne vérifient pas `!tache.en_cours()` quand `relever()` rend `None`. Si le fil de fond panique, `Option<Tache>` reste `Some(...)` indéfiniment et fige le bouton associé (« Vider le cache », résolution de séquence ou recherche de photo). Factoriser une méthode `Tache::relever_ou_interrompue()` dans `interface` éviterait l'oubli partout.
- `crates/appli/src/main.rs:241-243` vs `747-752` (`limiter_taille` au démarrage vs `lancer_vidage_cache`) : le fil anonyme de nettoyage du cache au démarrage tourne en parallèle des premières écritures et d'un éventuel clic rapide sur « Vider le cache » (`vider_dossier`), pouvant provoquer une erreur transitoire de suppression si un fichier disparaît entre le listage et `remove_file`.
- `crates/appli/src/dossier/passage.rs:64-78, 121` (`Reception::commencer`, `transmettre`) : la boucle de scrutation de `demandes/` (toutes les 300 ms) ne s'arrête que si une nouvelle demande arrive après la destruction de `Reception` (fuite d'un fil actif dans les tests et à l'arrêt) ; ajouter un drapeau `Arc<AtomicBool>` libéré dans `Drop`. Par ailleurs, `transmettre` encode le chemin en texte via `to_string_lossy()`, ce qui corrompt les chemins non UTF-8 sous Linux.
- `crates/appli/src/dossier/mod.rs:199` (`lire_le_fichier`) et `favoris.rs:444` (`SessionFavoris::importer`) : `fs::read_to_string(&chemin)` sans borne de taille préalable (risque de pic mémoire si l'utilisateur sélectionne un gros fichier par erreur).
- `crates/appli/src/favoris.rs:416-430, 212-222` (`SessionFavoris::exporter`, `Favoris::completer`) : `exporter` n'utilise pas `crate::enregistrer_sous::enregistrer_sous` (n'ajoute pas `.json` si l'extension est omise et ne protège pas contre l'écrasement silencieux d'un `<nom>.json` existant) ; `completer` déduplique par égalité sensible à la casse alors que `contient`/`ajouter`/`retirer` sont insensibles à la casse et que `Favori::de_la_photo` ne met pas `id` en minuscules.
- `crates/appli/src/filtres.rs:344-352, 537-545` (`Filtres::lire`, `instance_sure`) : `precision_gps_max` n'est pas validé (`is_finite() && > 0.0`) à la relecture du stockage ; `instance_sure` compare `self.instance` sans retirer le `/` final et replie sur le méta-catalogue si un dossier `.visura` est ouvert avant la fin du chargement asynchrone de `instances_connues`.
- `crates/appli/src/services_reseau.rs:116-135` (`lancer`) : relancer la vérification alors qu'une précédente est en cours empile 10 fils supplémentaires sans garde `if self.en_cours()` (ni désactivation du bouton).
- **Maintenance / duplication** : `chrono.rs:463-485` (`nom_fichier`) duplique l'algorithme grégorien déjà présent dans `horloge.rs:50-77` (`date_heure_utc`) ; `main.rs` atteint 1 995 lignes (`Visura` centralise 44 champs : séparer stockage/persistance et répartition des actions allègerait la lecture).

### 6.2. `carte`, `photo` et `dessus` (50 fichiers non-test + 7 shaders `.wgsl`)

Architecture graphique très propre : respect strict des limites GL (`downlevel_webgl2_defaults`), assertions statiques de parité entre `coeur::dessus` et les shaders `.wgsl` (`DEMI_EMPRISE`, `DEPLACEMENT_MAX`, taille d'uniformes ≤ 16 Ko), cache de couches fixes triangulées, et bonne séparation du recalage (`RaccordsDessus`). Deux bugs concrets et plusieurs points de robustesse ont été identifiés :

- **Bug de performance (redessin continu 100 % après une capture)** — `crates/appli/src/photo/capture.rs:133-135` (`Capture::avancer`) : `self.message` n'est jamais remis à `None` une fois `DUREE_MESSAGE` (3 s) écoulée (`message()` ne fait que filtrer à la lecture). Passé 3 s après n'importe quelle capture d'écran, `DUREE_MESSAGE.saturating_sub(instant.elapsed())` vaut `Duration::ZERO`, ce qui appelle `ctx.request_repaint_after(Duration::ZERO)` **à chaque image indéfiniment** jusqu'à la fermeture de Visura (surconsommation CPU/GPU permanente). Effacer `self.message = None` dès `instant.elapsed() >= DUREE_MESSAGE` (comme `main.rs:770-776`).
- **Bug d'affichage de la carte (cache `CleCouches`)** — `crates/appli/src/carte/mod.rs:1079-1145` (`Carte::afficher`) : `fond == Fond::OrthophotoPlus` ne figure pas dans `CleCouches::donnees`. Dès qu'une `route_active` est connue (`besoin_ortho_plus` reste vrai sur tous les fonds), basculer entre « Orthophoto + » et « Orthophoto » ou « Plan IGN » sans déplacer ni zoomer la carte réutilise le cache des couches fixes et laisse les voies d'« Orthophoto + » dessinées sur l'autre fond (ou les masque en sens inverse) jusqu'au prochain mouvement. Ajouter `voies_ortho_plus: fond == Fond::OrthophotoPlus` dans `Donnees`.
- **Tâches de fond orphelines sur panique** — `crates/appli/src/carte/territoire.rs:106` (`Territoire::avancer`), `photo/recherches.rs:156, 205` (`relever_paquet`, `relever_alentours`) et `dessus/vue_dessus.rs:613` (`relever_la_lecture`) : ne vérifient pas `!tache.en_cours()` quand `relever()` rend `None` (contrairement à `lieu_photo.rs`, `parcelle_visee.rs`, `voisines.rs`, `raccords_dessus.rs` et `export_dessus.rs`). En cas de panique du fil de fond, `VueDuDessus::lecture` reste bloqué sur « lecture… » et `etat_du_calage` bloqué sur `EnCours`.
- `crates/appli/src/carte/tuiles_vectorielles.rs:151-172, 324-330, 367, 397` et `cadastre_carte.rs:171, 607` :
  - `1u32 << cle.z` / `1u32 << z` sans garde `z < 32` (même correction que `services::mvt` et `interface::tuiles`) ;
  - `Etat::echecs` n'est jamais nettoyé en cas de succès ultérieur (`self.echecs.remove(&cle)`), et `demander_visibles` verrouille le mutex 3 fois par image avec un `visibles.contains` linéaire dans `oublier_l_invisible` ;
  - `cadastre_carte.rs:607` (`formes_en_evidence`) saute toujours le premier sommet (`.skip(1)`) en supposant chaque anneau déjà fermé, contrairement à `Polygones::ajouter_contours` (`:75`) qui teste `first() == last()`.
- `crates/appli/src/photo/mod.rs:643-654` (`image_valide`, `grille_utilisable`), `panorama.rs:146, 288` et `rendu_photo.rs:42-56` :
  - `g.colonnes * g.lignes <= ENTREES_MAX as u32` sans `checked_mul` ni vérification `> 0` sur `colonnes`, `lignes`, `largeur_tuile`, `hauteur_tuile` ;
  - `Image::couleur_autour` (`rendu_photo.rs:42-56`) panique si `largeur == 0 || hauteur == 0` (`hauteur - 1` / `rem_euclid(0)`) ;
  - `photo/capture.rs:369` (`enregistrer_png`) utilise `image::save_buffer` directement au lieu d'une écriture atomique (`ecrire_atomique`).
- `crates/appli/src/dessus/rendu_dessus.rs:514-518` et `vue_dessus.rs:505, 850-890` :
  - `RenduDessus::rendre` indexe `self.dessins[1 + k]` sans borner `.take(DESSINS_MAX - 1)` ;
  - `VueDuDessus::avancer` porte `#[allow(clippy::too_many_arguments)]` ;
  - `entrees_du_masque` / `accords_a_jour` appellent deux fois `entrees_du_masque_sans_accord()` et clonent deux fois `accords` à chaque image lorsque « Masquer le véhicule » est actif.
- **Note `main.rs:239` (précision sur 6.1)** : `Carte::new` (`carte/mod.rs:719`) teste déjà `dossier_cache(APPLICATION, "tuiles")` et affiche « ⚠ Cache disque inactif » dans la barre d'état ; seul un échec propre au sous-dossier `"donnees"` dans `ClientWeb::avec_cache_defaut` reste actuellement silencieux.

### 6.3. `mesures`, `profil`, `ponts`, `sig` et `boite` (61 fichiers non-test)

Modules métier matures et très bien structurés : la gestion des tâches de fond y est exemplaire dans `mesures` (`preparation.rs`, `export.rs`, `releve.rs`, `seconde_photo.rs`), `ponts` (`Atelier<T>` + `issue()`, modèle idéal à généraliser dans `interface::tache::Tache`), `profil/etat.rs`, `profil/export/mod.rs` et `sig/mod.rs:557-627` (tous vérifient `!tache.en_cours()` sur panique). `mesures/seance.rs` préserve les fichiers illisibles sous un nom de côté (`mettre_de_cote`) sans jamais les écraser, et `profil/fenetre.rs:64` (seul `Window::new` du dépôt) est une fenêtre outil non persistée à l'ouverture, conforme à la règle de l'écran d'accueil. Points relevés :

- **Underflow entier (panique en debug / échec silencieux en release)** — `crates/appli/src/profil/analyse.rs:97` (`analyser`) : `.filter(|n| n.profondeur >= la_plus_fine - 1)` provoque un débordement soustractif si une dalle COPC ne contient que le nœud racine de profondeur `0` (`la_plus_fine == 0`), paniquant en debug ou écartant tous les blocs en release (`u32::MAX`). Remplacer par `la_plus_fine.saturating_sub(1)`.
- **Contournement d'`enregistrer_sous` dans `sig/mod.rs`** — `crates/appli/src/sig/mod.rs:755-761, 805-810, 843-848` (`lancer_enregistrement`, `lancer_export_geojson`, `lancer_export_csv`) : utilisent directement `save_file()` + `if chemin.extension().is_none() { chemin.set_extension(...); }` + `ecrire_atomique(...)`. Deux régressions par rapport à `crate::enregistrer_sous::enregistrer_sous` :
  1. Un nom contenant un point (ex. « `D974 PR 12.5` ») a `extension().is_some()` (`"5"`) et est enregistré sans `.geojson` ni `.csv` ;
  2. Un nom sans extension reçoit `.geojson`/`.csv` et peut **écraser silencieusement** un fichier existant sans confirmation de la boîte système.
- **Unique `.unwrap()` hors tests du dépôt** — `crates/appli/src/profil/en_long.rs:466` (`nommer_le_fond`) : `o.relief.iter().copied().reduce(...).unwrap()`. Actuellement garanti non vide par son unique appelant (`fonds_sous_les_tabliers`), mais remplacer par `let Some((bas_d, bas_z)) = ... else { return; };` élimine le dernier `.unwrap()` applicatif du dépôt.
- **Lectures de fichiers utilisateur non bornées en taille** — `crates/appli/src/sig/mod.rs:1523-1570` (`fs::read` / `fs::read_to_string` sur `.zip`, `.shp`, `.dbf`, `.csv`, `.geojson`) et `mesures/seance.rs:463` : aucun contrôle de taille préalable avant chargement intégral en mémoire.
- **`#[allow(clippy::too_many_arguments)]` restants (10 occurrences)** : `profil/export/pdf.rs` (×4), `profil/export/png.rs` (×1), `sig/fiche_sig/mod.rs` (×1), `sig/fiche_sig/pdf.rs` (×3), `boite/boite_infos.rs:251` (`Boite::afficher`, 11 arguments via tuples imbriqués) ; à réduire par des structures de contexte dédiées.
- **Taille de fichiers** : plusieurs modules dépassent 1 200 L hors tests (`sig/mod.rs` 1 943 L, `profil/scene.rs` 1 839 L, `mesures/mesure_hauteur.rs` 1 548 L, `sig/fiche_sig/mod.rs` 1 542 L, `sig/fiche_sig/pdf.rs` 1 365 L, `profil/en_long.rs` 1 018 L, `mesures/dessin_hauteur.rs` 1 016 L), dont certaines fonctions dépassent 150 L (`sig/fiche_sig/dialogue.rs:130` 243 L, `profil/export/pdf.rs:61` 223 L, `sig/fiche_sig/pdf.rs:1174` 172 L, `profil/legende.rs:222` 164 L).

---

## 7. Zones à approfondir en 2e passe

Points identifiés comme complexes, fragiles ou méritant une vérification dédiée après la première passe complète :

- **`crates/interface/src/ortho_plus/mod.rs:724-745` (`courber`)** : manipule directement les sommets du `Mesh` d'`egui::Galley` par groupes de 4 (`sommets.by_ref().take(4)`), couplé à la représentation interne des glyphes d'egui ; à revérifier systématiquement à chaque montée de version d'egui et sur les caractères multi-octets / ligatures / glyphes de repli. *Fait (Passe 2, voir § 7bis).*
- **`crates/interface/src/masque.rs:248-408` (`fusionner_trou`, `trianguler_ccw`)** : triangulation *ear clipping* `O(n²)` maison sur polygones à trous (enclaves départementales) ; à stress-tester sur des départements complexes avec enclaves multiples ou sommets presque colinéaires (ex. Vaucluse/Enclave des Papes, Pyrénées-Atlantiques, Hautes-Pyrénées). *Fait (Passe 2, voir § 7bis).*
- **`crates/services/src/lieu.rs`** (1 107 L hors tests) : logique de résolution de croisement (séquence vs cap vs importance/niveau) + 3 à 6 requêtes WFS simultanées sans retry/cadencement ; vérifier la charge réelle sur la Géoplateforme lors d'un défilement rapide de photos. *Fait (Passe 2, voir § 7bis).*
- **`crates/services/src/nuage.rs` + lecteur COPC/LAZ** : valider le comportement sur dalles COPC corrompues ou formats LAS variés (fuzzing ou cas synthétiques négatifs sur `ouvrir`, `pages`, `lire_points`). *Fait (Passe 2, voir § 7bis).*
- **`crates/coeur/src/sig/shapefile.rs` (`extraire_zip`, `lire_shp`, `lire_dbf`)** : parseurs binaires de fichiers fournis par l'utilisateur ; méritent des tests de robustesse systématiques sur entrées tronquées, grands compteurs et encodages mixtes. *Fait (Passe 2, voir § 7bis).*
- **`crates/coeur/src/triangulation.rs`** (931 L hors tests) : convergence itérative des poids (`ITERATIONS = 4`), cohérence des incertitudes absolue vs relative sur même séquence (`incertitude_relative`, `inclinaison_commune`) et réutilisation du sol `trianguler_avec_sol_lu` sur cas rasants/oscillants. *Fait (Passe 2, voir § 7bis).*
- **`crates/coeur/src/verticales.rs`** (775 L hors tests) : fidélité numérique à numpy (sommation par paires, `round_ties_even`) et sensibilité des seuils de fragilité (`SECTEUR_VIDE_FRAGILE`, `ARETES_FRAGILE`, `SIGMA_FRAGILE`, `SIGMA_ELARGI`). *Fait (Passe 2, voir § 7bis).*
- **`crates/coeur/src/dessus/raccords/`** (`blocs.rs`, `ajustement.rs`, `camera.rs`, `mod.rs`) : sensibilité numérique de la corrélation FFT + Newton `Sol::croiser` sur fortes pentes/talus, et absence d'annulation coopérative pendant les 3 essais de `recaler` (jusqu'à ~1,5 s sur 6 à 8 threads lors d'un changement rapide de photo). *Fait (Passe 2, voir § 7bis).*
- **`crates/coeur/src/dessus/masque.rs` + `nappe.rs` + shaders `masque.wgsl` / `dessus.wgsl`** : concordance statique CPU/GPU vérifiée en passe 6.2 (formules et assertions statiques conformes) ; à valider visuellement sur cas limites (fortes pentes, raccord de teinte multi-échelles sur adaptateurs GL sans `Rgba16Float` filtrable). *Fait (Passe 2, voir § 7bis).*
- **`crates/coeur/src/profil/ouvrages.rs` (`creux_comblés`, `tablier`, `culée_au_bout`)** : interactions entre ponts BD TOPO, creux comblés (double passe avant/arrière avec troncature en bout de profil et boucle cubique bornée par `DIP_PORTÉE`), culées corrigées par prolongation et tunnels ; à valider sur cas réels limites (pont en bout de profil, ponts successifs rapprochés, remblai en déblai). *Fait (Passe 2, voir § 7bis).*
- **`crates/coeur/src/profil/bord.rs` (`lire_bords`, `accorder_bords`) & `nuage.rs` (`analyser`)** : vérifier sur scènes réelles l'impact exact de la protection des travers `en_l_air` dans `accorder_bords` et la concordance des seuils d'intensité LiDAR avec `web-measures`. *Fait (Passe 2, voir § 7bis).*
- **`crates/appli/src/sig/fiche_sig/` (`mod.rs`, `dialogue.rs`, `pdf.rs`)** : machine à états de capture multi-objets (navigation automatique photo/carte, attente de capture d'écran, génération PDF) ; à relire en 2e passe sur les scénarios d'interruption (annulation en cours de lot, photo introuvable, changement de fenêtre ou carte détachée pendant la capture). *Fait (Passe 2, voir § 7bis).*
- **`crates/appli/src/mesures/` (`mesure_hauteur.rs`, `seconde_photo.rs`, `releve.rs`, `dessin_hauteur.rs`)** : interactions croisées entre historique (`Annuler`/`Refaire` multi-domaines), vue partagée, relevé SIG et recalculs asynchrones à l'arrivée des tâches de `Preparations` ; à auditer en 2e passe sur les enchaînements rapides. *Fait (Passe 2, voir § 7bis).*
- **`crates/appli/src/profil/scene.rs` & `en_long.rs`** (2 857 L cumulées hors tests) : logique de mise en page des étiquettes, anti-chevauchement et export PNG/PDF ; à relire finement si des régressions de placement ou de lisibilité apparaissent. *Fait (Passe 2, voir § 7bis).*

---

## 7bis. Constats de la 2e passe

### 7bis.1. `crates/appli/src/mesures/` et `historique.rs`

- **Bugs et machines à états** :
  - `mesures/releve.rs:694-699` (`renoncer_a_placer`) : `self.releve.a_placer` n'est pas remis à `false` ; la modale de choix de couche réapparaît sur `Ctrl+Y` ou reste bloquée si le pointage restant triangule encore.
  - `mesures/mesure_largeur.rs:413-438` (`relire_les_largeurs_de_la_photo`) : la ligne 429 appelle `decalages_permis(Bord::Droit, relu[1], [relu[0], relu[1]])` sans borner `relu[0]` dans `[-DEMI_LONGUEUR, DEMI_LONGUEUR - ECART_MIN_ENTRE_BORDS]` (largeur négative possible si `relu[0] > 12.0`).
  - `mesures/preparation.rs:482-527` (`suivre_les_photos_mesurees`, `definir_sur_un_pont`) : `ponts_a_la_main` ne purge jamais les photos des mesures supprimées ; une photo remesurée après bascule de la case « Sur un pont » réutilise son ancien booléen périmé. `ponts_a_la_main`, `ponts_detectes` et `Releve::gestes` (`releve.rs:263`) croissent sans purge.
  - `mesures/mesure_hauteur.rs:1032-1046` (`relever_lectures_sol`) : ne vérifie pas `!tache.en_cours()` (tâche orpheline en cas de panique, bloquant les lectures ultérieures de cette mesure).
  - `historique.rs:115-128, 152-160` (`a_refaire`, `refaire`) : `Domaine::Releve` n'est pas filtré par `!sig.gestes_bloques()`, donc `Ctrl+Y` sur un couple lié `(visée, placement)` rétablit la visée sans l'objet SIG pendant un blocage SIG.
  - `mesures/dessin_hauteur.rs:703-715` (`enregistrer`) : la garde `(h - fini.depart).abs() < 1e-3` empêche de poser un nouveau sommet si l'utilisateur confirme le curseur en attente (`SOMMET_ATTENTE = 2.0 m`) à moins de 1 mm de 2,00 m.
- **Sûreté numérique, UI et réveils** :
  - `mesures/mesure_hauteur.rs:514-522` (`metres_par_pixel_hd`), `dessin_hauteur.rs:146-149`, `dessin_largeur.rs:76-82` (`position_a`) : division par zéro (`+∞` / `NaN`) si `cosinus >= 1.0` ou `largeur_hd <= 0.0`, propageable à la molette dans `position_a` -> `Pos2(NaN, NaN)`.
  - `mesures/seconde_photo.rs:283-315` : `zone.width() / zone.height()` sans `.max(1.0)` ; `clic_de_visee` traité avant le dessin de `barre(...)` (clic traversant si la barre s'agrandit).
  - `mesures/loupe.rs:191, 424-439` (`extrait`, `echelle_en`) : divisions par `cadre.zone.height()` et `ecart_angulaire(a, b)` sans garde.
  - `mesures/ligne_de_mesure.rs:68` : `Id::unique(("mesure", self.nom))` vulnérable aux collisions si un fichier de séance relu comporte deux noms identiques.
  - `mesures/panneau_releve.rs:64, 272` : `COULEUR_VIGILANCE` utilisée directement sans `theme::texte_colore`.
  - `mesures/mesure_hauteur.rs:1252-1254` (`preparer_l_affichee`) : `request_repaint_after(RELANCE_LECTURES)` toutes les 10 s même sur échec définitif (`relancable: false`).
  - `mesures/seconde_photo.rs:334, 556` : recréation d'un `Telechargeur` neuf (4 fils OS + cache vide) à chaque vue partagée et `request_repaint()` continu tant que `envois_en_attente()`.
  - Détails mineurs : `mesure_hauteur.rs:1497-1546` (`ecart` sur droite inclinée passe `direction_bas` comme pied), `seance.rs:348-356, 505-509` (dédoublonnage interne asymétrique entre `nombre_de_nouvelles` et `retirer_les_connues`).

### 7bis.2. `crates/appli/src/profil/` (dont `export/`) et `crates/coeur/src/profil/ouvrages.rs`

- `profil/analyse.rs:96-103` : `la_plus_fine - 1` sous-passe `u32` si seul le niveau racine (`0`) est présent (`saturating_sub(1)`) ; ligne 70 `.expect(...)` remplaçable par `ok_or(...)`.
- `coeur/profil/ouvrages.rs:291-303, 350-356` : division par zéro (`NaN`) dans `ajustés` si les points d'approche partagent la même abscisse, se propageant via `Source::Pente` dans `Tablier::niveau` puis dans `grille_des_hauteurs` (`en_long.rs:279-290`, boucle `i32::MIN..=i32::MAX`).
- `coeur/profil/ouvrages.rs:377-409` : ponts BD TOPO séparés de 2 à 6 m (au-delà de `RACCORD = 2 m` mais dans `MARGE = 3 m`) ; la culée et l'approche du 1er pont tombent sur le 2e et le 1er écrase `points` avant la copie du `relief` du 2e.
- `profil/fenetre.rs:212-235` et `etat.rs:142-167` : `bouton_d_analyse` ne teste l'analyse en cours que pour la photo affichée, mais `lancer_analyse` refuse silencieusement toute nouvelle analyse tant que `self.analyse.is_some()` sur une autre photo.
- `profil/etat.rs:296-336` : après un échec sur photo A, le retour sur photo B en cache (`releves`) laisse `self.echec = Some((A, ...))` ; si `calculer_le_releve` échoue pour B, `self.echec.is_none()` est faux et `etape(B)` reste coincé sur `Etape::Lecture` (spinner infini).
- `profil/legende.rs:245-261` vs `scene.rs:997-1002` : un séparateur trouvé uniquement dans le nuage LiDAR (`photo.separateur == None`) est dessiné mais omis de la légende.
- `profil/en_long.rs:911-920` (`noms_des_reperes`) : la boucle d'étagement compare `j != i` (y compris les étiquettes non encore placées à `rangee == 0`) au lieu de `j < i`, créant des conflits fantômes sur la rangée 0.
- `profil/scene.rs:1449-1472` (`avertissements`) : plusieurs bandeaux alignés sans vérifier `boite.gauche >= cadre.boite.gauche` (encadré clippé mais texte débordant sur les graduations).
- `profil/fenetre.rs:457` : `COULEUR_VIGILANCE` utilisée en direct sans `theme::texte_colore`.
- `profil/export/pdf.rs:429-435, 108-127` : `x_lien` non borné à `MARGE_X` ; légende très chargée non bornée en hauteur en page 1.
- Gardes mineurs et perf : `scene.rs:1748-1780` (`vegetation_lissee` : précondition implicite de tri/finitude), `etiquettes.rs:302` (`lignes.len() - 1` sans `saturating_sub`), `etiquettes.rs:117-120` (`Semis::ajouter` retrie à chaque segment), `recalage.rs:347-354` (pourcentage affiché sur `ParoiVerticale`), `trace.rs:114-121` (`xb - xa` sans garde).

### 7bis.3. `crates/coeur/src/dessus/` (dont `raccords/`)

- `raccords/outils.rs:11-20` + `raccords/mod.rs:228-236, 361-369` : `f64::total_cmp` classe `NaN` au-dessus de `+∞` dans `resoudre`, laissant passer `Some(vec![NaN, ...])` qui contourne ensuite `depassement()` et `ecart_apres >= ecart_avant`.
- `raccords/ajustement.rs:95-154` (`moindres_carres`) : si non stabilisé à la 6e passe, `retenues = nouvelles` est mis à jour après résolution sans revérifier `MESURES_MIN` ni résoudre avec ce masque ; division par `sigma` sans garde `sigma > 0.0`.
- `raccords/gris.rs:133-145, 24, 112` (`Panorama::lire`) : `x.is_finite()` non vérifié (un `NaN` empoisonne tout `passe_haut` dans `dessin.rs:123-132`) ; multiplications de dimensions sans `checked_mul`.
- `terrain.rs:97-99, 150-158` : `Grille::nouvelle(1, ...)` acceptée mais panique dans `altitude_et_pente` (`.clamp(0.0, -0.001)`).
- `masque.rs:235-254, 315-347`, `nappe.rs:76-109`, `tuiles.rs:27-35` : paniques d'indexation / underflow si `voisines.len() > VOISINES_MAX` (2) ou `grilles` contient `(0, 0)` ; division `0.0 / 0.0` possible dans `croisement` si `au_dessus(0.0) <= 0.0`.
- `voisine.rs:7-10, 60-76` : documentation affirmant que les réglettes sont reportées en mode `Route` alors que `inclinaison_sur_la_route` les ignore (sans bug dans `appli` car `voisines_dessus.rs:745` applique `.reglee(reglage)` après coup).
- `incertitude.rs:397-426` (`instant_iso`) : `parse::<f64>()` utilisé sur `h`/`min`/`dh`/`dmin` et `jour` ne vérifie pas `parties.next().is_none()`.
- `geotiff.rs:235` : `u32::try_from(debut_bande).unwrap_or(u32::MAX)` et absence de contrôle `debut_bande + bande.len() <= u32::MAX`.
- Performance `raccords/mod.rs:276-315` : dessins initiaux non corrigés (`dessiner` + `passe_haut`) et `Repere` recalculés entre le tour 1 d'`ajuster`, `ecart_au_bord` et les replis `recaler_sur_une_seule`.

### 7bis.4. `crates/interface` (`ortho_plus`, `masque.rs`)

- `ortho_plus/mod.rs` (`courber`) : aucune vérification que `mise_en_page.rows.len() == 1`, que `rangee.glyphs.len() == texte.lettres.len()` ni que le maillage contient exactement 4 sommets par glyphe visible ; un changement interne d'egui (multi-rangées ou glyphe composite) décalerait silencieusement les lettres. Passé en `Option<Galley>` avec `debug_assert!` sur la cohérence interne.
- `ortho_plus/noms_voies.rs` (`nom_de_voie`, `poser`) : les noms contenant `\r` ou `\n` n'étaient pas aplatis en espace simple (provoquant une mise en page multi-rangées dans `courber`) ; `poser` ne refusait pas un demi-tour exact donnant une corde de longueur nulle (`corde.length_sq() < 1e-6`).
- `masque.rs` (`dans_le_coin`, `fusionner_trou`, `trianguler_ccw`) :
  - `dans_le_coin` ne gérait pas le cas limite `pv == 0.0` (pointe à 360° sur aller-retour exact, départagé par le produit scalaire) ;
  - `fusionner_trou` ne contrôlait pas les sommets colinéaires (`produit_vectoriel(prev, r, next) <= 0.0`) ni l'exclusion de `m` et `p_cand` dans la recherche du point réflexe ;
  - `trianguler_ccw` ne purgeait pas les doublons consécutifs (y compris la fermeture `first == last`) et abandonnait directement (`break`) sans retirer de sommet colinéaire ou dégénéré (`abs() <= 1e-14`).

### 7bis.5. `crates/services` (`lieu.rs`, `nuage.rs`)

- `lieu.rs` (`choisir_troncon`, `CacheLieux::garder`, `cle_du_lieu`) :
  - un `cap_deg` non fini n'était pas ignoré et un écart de cap infime départageait deux routes quasi parallèles sans laisser l'importance, le niveau et la distance jouer (seuil ajouté `ECART_CAP_PROCHE_DEG = 15.0`, repli sur le plus petit écart de cap) ;
  - quand la séquence change de route (bretelle, virage, début ou fin), le cap décidait seul : ajout de `route_du_trajet`, qui compare les routes aux photos voisines déjà lues ; les voies sans nom ne passent plus pour une même route suivie ;
  - `CacheLieux::garder` n'écartait pas `self.capacite == 0` ;
  - `cle_du_lieu` ne normalisait pas `cap_deg` modulo `360°` (ex. `359,7°` vs `0,2°` créaient deux clés distinctes) et formatait un `NaN` au lieu de l'ignorer.
- `nuage.rs` (`dalles_autour`, `parser_entete`, `pages`, `construire_vlr_laz`, `CurseurSansFin::seek`) :
  - `dalles_autour` ne respectait pas `Retry-After` sur HTTP `429` ;
  - `parser_entete` (extrait d'`ouvrir`) ne vérifiait pas `entete.len() >= TAILLE_EN_TETE`, la signature `b"LASF"` ni `debut_donnees >= TAILLE_COPC_MIN`, et parcourait tout l'espace avant `debut_donnees` au lieu de borner par `nb_vlrs` (échec sur remplissage LAS 1.4 non nul) ;
  - `pages` ne bornait ni `profondeur` (`0..=PROFONDEUR_MAX`), ni `cote.is_finite() && cote > 0.0`, ni la taille positive des pages filles, ni le nombre maximal de pages vues (`PAGES_MAX = 512`) ;
  - `construire_vlr_laz` (extrait de `lire_points`) ne vérifiait pas la cohérence `vlr.items_size() == u64::from(dalle.longueur_point)` ;
  - `CurseurSansFin::seek` utilisait des conversions brutes (`as i64`, addition signée) exposées au débordement sur sauts extrêmes (remplacées par `usize::try_from` et arithmétique saturante).

### 7bis.6. `crates/coeur` (`shapefile.rs`, `triangulation.rs`, `verticales.rs`)

- `sig/shapefile.rs` (`est_utile`, `regrouper_polygones`, `lire_shp`, `lire_dbf`, `extraire_zip`) :
  - `est_utile` n'excluait pas les métadonnées macOS (`__MACOSX/` et fichiers `._*`, avec `/` ou `\`) ;
  - `regrouper_polygones` rattachait naïvement les anneaux anti-horaires au précédent polygone au lieu du plus petit polygone extérieur qui les contient, contact avec son contour admis (avec ouverture d'un nouveau polygone si aucun hôte n'existe) ;
  - `lire_shp` et `lire_dbf` coupaient silencieusement sur fichier tronqué au lieu de renvoyer une erreur « tronqué » (dans `lire_dbf`, `curseur >= dbf.len() || dbf[curseur] == 0x1A` reste accepté avant le contrôle `curseur + taille_ligne > dbf.len()` pour préserver les fichiers à `nb_lignes` mensonger et la fin `0x1A`) ;
  - `extraire_zip` ne refusait ni les archives ZIP64 (`0xFFFF` / `0xFFFF_FFFF`) ni les entrées utiles chiffrées (`drapeaux & 1 != 0`).
- `triangulation.rs` (`trianguler_avec_sol_lu`, `resultat_3d`) :
  - `trianguler_avec_sol_lu` propageait l'erreur de `trianguler(..., Some(lu.sol))` même quand le sol lu était trop éloigné du résultat des photos ;
  - `resultat_3d` ne bornait pas `incertitude_relative` par `incertitude` sur une même séquence (cas RTK 3D). Corrigé en relevant `incertitude` plutôt qu'en abaissant `incertitude_relative` (voir § 1).
- `verticales.rs` (`ajuster`) : les classes d'arêtes `(azimuts[i] / LARGEUR_ARETE).round_ties_even()` ne bouclaient pas modulo `360°`, comptant deux fois une même arête chevauchant `359°` et `0°`.

### 7bis.7. `crates/coeur` & shaders (`dessus/masque.rs`, `teinte.wgsl`, `profil/bord.rs`, `profil/nuage.rs`)

- `dessus/masque.rs` (`point_du_sol`) : la *regula falsi* pure pouvait stagner d'un côté sur talus convexe ; ajout d'une étape de bissection dès que le même côté bouge deux fois de suite.
- `appli/src/dessus/teinte.wgsl` (`fs_flou`) : le dénominateur `poids_total` incluait les texels hors cadre, atténuant artificiellement l'échelle fine au bord de l'image ; seuls les poids des texels dans le cadre sont désormais cumulés (avec garde `poids_total > 0.0`).
- `profil/bord.rs` (`pic_commun`) : la recherche de proximité testait la distance à **n'importe quel** élément du groupe au lieu du centre retenu, élargissant la fenêtre au-delà de `±PIC_ECART`.
- `profil/nuage.rs` (`points_de_la_route`) : vérifié, rien à corriger — `niveau_du_tablier()` renvoie `mediane_haute` d'un point `PONT` réel à `<= PORTEE_DU_NIVEAU` (2 m `<= SOL_LE_LONG` = 5 m) et à distance `<= ECART_DU_NIVEAU` (excluant `NaN`), donc ce point appartient toujours à `du_tablier` avec un écart nul.

### 7bis.8. `crates/appli/src/sig/fiche_sig/` (et cycle de vie des zones de vue)

- `fiche_sig/mod.rs` :
  - `relever_la_photo_type` ne réinitialisait pas `preparation.debut = Instant::now()` à la réception de la photo trouvée ;
  - `preparer_le_cadrage_type` ne vérifiait pas que la couche et l'objet `premier` existent toujours et ne demandait pas de redessin périodique (`request_repaint_after(100 ms)`) ;
  - `avancer_recadrage` (`VueActuelle`) ne vérifiait pas `app.photo.is_none()` ;
  - `avancer_choix_fichier` et `demarrer_le_lot` dupliquaient `if extension().is_none() { set_extension("pdf") }` au lieu d'utiliser `enregistrer_sous::avec_extension` (exposé publiquement) ;
  - `lancer_resolution_objet` ne réutilisait pas directement `p_choisie` pour l'objet 0 en mode `CadrageType` (avec `deja_decalee` pour éviter un double décalage) ;
  - `attendre_le_rendu` ne considérait pas `app.carte.zone_visible().is_none()` comme `carte_prete` ;
  - `dessiner_bandeau_attente` utilisait `modal.should_close()`, qui annule aussi sur clic hors du bandeau (remplacé par `ctx.input(|i| i.key_pressed(Key::Escape))`).
- `carte/mod.rs` et `fenetre/vues.rs` : une carte cachée n'a plus de `zone_visible()` (la fiche ne la découpe pas), mais garde sa `derniere_zone`, dont se servent les cadrages ; suivi de `photo_affichee` en fin d'`afficher_les_vues` pour ne pas conserver une `derniere_zone_photo` périmée.
- `fiche_sig/pdf.rs` (`preparer_pied`) : séparateur doublé (`·  ·`) quand `fiche.legende_photo` est vide.

### 7bis.9. `crates/appli` (`carte`, `photo`, `sig/mod.rs`, `ponts`, `dessus/raccords_dessus.rs`)

Relecture intégrale des 43 fichiers restants (+ shaders WGSL) avec vérification stricte d'atteignabilité (types exacts, invariants amont, bornes UI, gardes des appelants). **Aucun bug Critique.**

- **Bugs moyens (6)** :
  - `carte/mod.rs` : `zoom` capturé avant `Map::show` reste périmé d'une image dans la fermeture `add_contents` face à `projector.zoom()` ;
  - `sig/mod.rs` (`annuler_recalage`) : après un enregistrement alors que le recalage est encore actif, Échap retire le décalage sans appeler `marquer_modifiee()` (désynchronisation mémoire / fichier, bouton « Enregistrer » grisé) ;
  - `photo/mod.rs` (`demandes`, `sol_complet`) : sur une grille `16 × 8` (`COUCHES_MAX = 80`) avec vue dézoomée vers le zénith, `truncate(80)` supprime des tuiles HD du sol placées en fin de liste, puis `sol_complet()` renvoie `true` à tort ;
  - `photo/visionneuse.rs` (`gerer_gestes`) : une photo en erreur ne coupe pas `mouvement`, et un mouvement actif pendant le chargement de la SD déclenchait `request_repaint()` en continu (le mouvement doit toutefois rester conservé pendant le chargement, comme prévu par `changer_de_photo`) ;
  - `photo/visionneuse.rs` (`Ordre::SuivreLeCap`) : `tourner_de` sans `mouvement.arreter()` préalable faisait arriver à côté du cap si une rotation était en cours ;
  - `carte/mod.rs` / `couches_fixes.rs` : `Ecran::du_contexte` lu avant `construire()` laissait l'ancienne empreinte de l'atlas de polices après `Etiquette::nouvelle`, invalidant `couches_fixes` dès l'image suivante.
- **Bugs mineurs retenus** :
  - `carte/mod.rs` (`Carte::en_cours` filtré selon le fond et `besoin_ortho_plus`) ; `carte/parcelle_visee.rs` (`prochain_essai` séparé entre lecture cadastrale et dénivelé) ; `carte/tuiles_vectorielles.rs` (`reinitialiser()` incrémente `generation` et remet `en_panne = false`, `echecs` borné par `ECHECS_MAX = 512`) ;
  - `photo/reglage_image.rs`, `photo/capture.rs`, `main.rs`, `photo/visionneuse.rs` (les `Area` « Luminosité / Contraste » et « Capture » bloquent désormais le clavier photo et se ferment si leur bouton disparaît) ; `photo/voisines.rs` (`garder` remplace `Etat::Echec`) ; `photo/barre_lecture.rs` (`ID_SELECTEUR_OUVERT` réinitialisé quand la barre est masquée) ; `photo/lieu_photo.rs` (`a_redemander` consommé au retour de la 1re requête et entrée courante préservée au vidage du 200e lieu) ; `photo/mod.rs` & `photo/dates.rs` (`sequence: None` ne regroupe plus les photos sans séquence) ;
  - `sig/mod.rs` (`remplacer_la_couche` annule `tache_altitudes`, `couche_sans_objet` refuse les entités non-objets), `main.rs` (glisser-déposer SIG ignoré si `en_cours_fichier()`), `ponts/mod.rs` (`retenir` conserve les anciens `voisins`).
- **Résilience en cas de panique (hors usage nominal)** : `carte/tuiles_vectorielles.rs` (`catch_unwind` autour de `charger(cle)`), `carte/parcelle_visee.rs` (`relever_l_issue()`), `photo/telechargement.rs` (`catch_unwind` + nettoyage garanti de `en_vol` + vérification de `generation` avant décodage), `sig/mod.rs` (`remplacer_la_couche` annule `tache_altitudes`).
- **Optimisations concrètes intégrées** : `ponts/mod.rs` (`Atelier::est_libre()`), `ponts/lecture.rs` (mise en cache du rayon et des URL de dalles dans `Nuage`), `photo/rendu_photo.rs` (pas de `queue.write_buffer` sur *cache hit* `PhotoGardee`), `photo/mod.rs` (verrou `telechargeur` sauté si `adresses_d_avance` est vide, pas de `Vec` temporaire `en_plus`), `photo/telechargement.rs` (`Sender::clone` sans `Mutex`), `carte/cadastre_carte.rs` (tester `points.next()` avant de formater l'étiquette), `carte/trace_filaire.rs` (`min`/`max` en une passe), `carte/filaire.rs` (`zone.contains` avant `HashSet`).

**Corrections après relecture (27/12/2026)** : huit points de ce lot introduisaient une régression. Ce qui suit remplace ce qui est écrit plus haut et dans les lots 9 et 10.

- `carte/mod.rs` : `Carte::en_cours` compte les données d'« Orthophoto + » sur tous les fonds, car la route surlignée en vient ; sinon la fiche PDF peut partir sans elle.
- `photo/mod.rs` : les tuiles que la vue montre repassent avant celles du sol. Quand le sol ne tient pas en entier, `sol_tronque` rend `sol_complet()` faux.
- `photo/mod.rs` (`Alentours::trier`) : la photo ouverte n'est jamais dans `autres_sequences`, même sans séquence.
- `photo/dates.rs` : les photos sans séquence font un passage par jour, et aucun le jour de la photo ouverte.
- `photo/lieu_photo.rs` : un échec après le retour sur la photo laisse le nouvel essai prévu (`a_redemander`).
- `main.rs`, `photo/visionneuse.rs` (`panneau_retient_le_clavier`) : un panneau ouvert ne bloque que la fenêtre principale, pas la carte détachée, et seulement si une photo est ouverte.
- `sig/mod.rs` (`couche_sans_objet`) : accepte de nouveau les entités qui ne sont pas des objets, que `lire_geojson` garde et que la séance réécrit.

---

## 8. Plan de refactorisation priorisé

### Lot 1 — Crates partagées `geo` et `services` (à propager ensuite dans Trajecta)

- [x] `crates/geo/src/geodesie.rs` : utiliser `dx.atan2(-dy)` dans `lambert93_vers_wgs84`, borner `cos` dans `EmpriseWgs84::elargie`, nettoyer le commentaire d'en-tête obsolète.
  - *Fait : `atan2` et en-tête. `elargie` est écartée, voir « Suivi des corrections ».*
- [x] `crates/services/src/requeteur.rs` : assainir/encoder la clé de cache de `prs_de_route` (éviter `/` et caractères spéciaux), borner la pagination de `routes_du_departement`, échapper `code_departement` en CQL.
  - *Fait : clé de cache de `prs_de_route`, pagination bornée à 20 pages. Le code du département est écarté, voir « Suivi des corrections ».*
- [x] `crates/services/src/mvt.rs` : éviter le débordement `1u32 << z` pour `z >= 32` dans `projeter_tuile`.
  - *Écarté, voir « Suivi des corrections ».*
- [x] `crates/services/src/cache.rs` : vérifier l'espace libre après écriture (`libre.saturating_sub(contenu.len() as u64) >= ESPACE_LIBRE_MINIMAL_OCTETS`) dans `ecrire_fichier_si_place`, et utiliser `entree.file_type()` dans `vider_dossier` pour ne pas suivre les liens symboliques.
  - *Fait : espace libre corrigé ; `vider_dossier` écarté (voir « Suivi des corrections »).*
- [x] `crates/services/src/nuage.rs` : raccourcir `cle_de_cache` (empreinte courte + plage) pour éviter la limite `MAX_PATH` Windows, respecter `Retry-After` (`duree_attente_429`) sur `429`, valider les flottants d'en-tête (`demi > 0.0`, finis) et borner le parcours de hiérarchie + `CurseurSansFin::seek`.
  - *Fait : `Retry-After`, en-tête invalide refusé. Le reste est écarté, voir « Suivi des corrections ».*
- [x] `crates/services/src/altimetrie.rs` : ne basculer de POST vers GET dans `interroger_ressource` qu'en cas de rejet du POST (pas sur `429`, 5xx ni coupure réseau).
  - *Fait : pas de repli après un « 429 » ni quand le service est injoignable. Il est gardé après une erreur 5xx ou un délai dépassé : des lots de 150 points peuvent aboutir là où la demande entière échoue.*
- [x] `crates/services/src/admin.rs` : aligner la précision de la clé de cache sur l'URL dans `charger_pr_emprise`, généraliser `charger_noms_communes_cote_dor` avec `code_departement`.
  - *Écarté, voir « Suivi des corrections ».*
- [x] `crates/services/src/lieu.rs` et `voirie.rs` : protéger `CacheLieux::garder` contre `capacite == 0`, inclure `cap_deg` (arrondi) dans la clé de `CACHE_LIEUX`, factoriser la normalisation de noms français (avec `œ`/`æ`) et le percent-encoding URL, accepter les entiers pour `position_par_rapport_au_sol` dans `lieu.rs`, comparer `NOMS_DE_CHEMINS` sans tenir compte de la casse dans `voirie.rs`, éviter le double comptage du sommet de fermeture dans `lire_ecluse`.
  - *Fait : cap dans la clé du cache, ligatures, encodage des adresses commun (`encoder_pour_adresse`), « Chemin rural » reconnu, sommet de fermeture des écluses. Le reste est écarté, voir « Suivi des corrections ».*
- [x] `crates/services/src/panoramax.rs` : valider `is_finite()` et `<= f64::from(u32::MAX)` dans `dimensions`.
  - *Fait.*
- [x] `crates/services/src/{nuage,lieu}.rs` (Passe 2) : `nuage.rs` (`Retry-After` dans `dalles_autour`, `parser_entete` `LASF`/`debut_donnees`/`nb_vlrs`, bornes `pages`, contrôle `vlr.items_size()` dans `construire_vlr_laz`, `CurseurSansFin::seek` saturant) et `lieu.rs` (garde `cap_deg.is_finite()`, `ECART_CAP_PROCHE_DEG = 15.0`, `CacheLieux::garder` sur capacité nulle, normalisation modulo 360° dans `cle_du_lieu`).
  - *Fait (voir § 7bis.5).*

### Lot 2 — Chaîne build et outillage

- [x] `crates/appli/build.rs` : vérifier aussi `assets/planche-accueil-jour.svg` et injecter `CARGO_PKG_VERSION` dans `MANIFESTE_WINDOWS`.
  - *Écarté, voir « Suivi des corrections ».*
- [x] `tools/installer-bureau.sh` : remplacer `sed` par un échappement sûr de `Exec=` (espaces, `|`, `&`, `\`, `%`).
  - *Fait : un chemin que les lanceurs n'acceptent pas est refusé avec un message, plutôt qu'échappé.*
- [x] `tools/avis-securite.py` : gérer les erreurs réseau/HTTP proprement et la pagination `next_page_token` d'OSV si présente.
  - *Fait : pages suivantes lues, message clair et code de sortie 2 si la base est illisible.*

### Lot 3 — Crate partagée `interface` (à propager ensuite dans Trajecta)

- [x] `crates/interface/src/requeteur.rs` : remplacer les 5 `mpsc::Receiver` + `std::thread::spawn` manuels par `crate::tache::Tache` (gestion propre de `Disconnected` et `request_repaint`), exposer `tache_en_cours()`, borner la taille de `lieux_connus`.
  - *Fait : passage des cinq recherches à `Tache`. Le reste est écarté, voir « Suivi des corrections ».*
- [x] `crates/interface/src/ortho_plus/mod.rs` et `chargement.rs` : dédupliquer les demandes dans `DemandesDeLaVue::toutes()` et dans `Etat::demander()` / `prendre()` (évite le double téléchargement des tuiles Plan IGN entre les zooms 7 et 14), et exclure `Communes` / `HierarchieCommunes` de l'éviction FIFO `PRETES_MAX`.
  - *Fait : doublons retirés dans `DemandesDeLaVue::toutes()`, ce qui suffit ; communes et statuts jamais retirés de la mémoire.*
- [x] `crates/interface/src/ortho_plus/noms_voies.rs` : garder `avances.is_empty()` dans `poser` (évite l'underflow `avances.len() - 1`), et garder `points.len() < 2` dans `LigneEcran::new` et `souder`.
  - *Écarté, voir « Suivi des corrections ».*
- [x] `crates/interface/src/ortho_plus/emprise.rs` : découper le segment sur `self.zone` / `self.boite` avant d'échantillonner les disques (`ajouter_trait`) et les points intermédiaires (`intermediaires`).
  - *Fait : seule la part du trait qui passe dans la zone est échantillonnée. Visura n'a pas d'emprise : c'est Trajecta qui en profite.*
- [x] `crates/interface/src/tuiles.rs` : borner `pile_cache`, ne pas classer HTTP `429` en erreur définitive ni boucler toutes les 5 s sur les 404/4xx permanents, comptabiliser les octets écrits dans `espace_suffisant`, et remplacer `1u32 << zoom` dans `emprise_tuile` (et `ortho_plus/mod.rs::tuiles_visibles`).
  - *Fait : une tuile que le service n'a pas (404) ou refuse n'est redemandée qu'au bout de 10 minutes ; un « 429 » attend 5 s. Le reste est écarté, voir « Suivi des corrections ».*
- [x] `crates/interface/src/theme.rs` : utiliser `texte_colore` dans `alerte`, garder les tranches vides dans `selecteur_segmente` et `trio_valeurs`, gérer les non-finis dans `nombre`.
  - *Fait : `texte_colore` appliqué par les appelants d'`alerte` qui l'oubliaient (les autres le font déjà : le mettre dans `alerte` foncerait deux fois). Le reste est écarté, voir « Suivi des corrections ».*
- [x] `crates/interface/src/{ortho_plus/{mod,noms_voies},masque}.rs` (Passe 2) : `courber` → `Option<Galley>` + garde 4 sommets/glyphe, aplatissement `\r`/`\n` dans `nom_de_voie`, garde `corde.length_sq() < 1e-6` dans `poser`, pointe à 360° dans `dans_le_coin`, colinéaires dans `fusionner_trou`, dédoublonnage et repli colinéaire dans `trianguler_ccw`.
  - *Fait (voir § 7bis.4).*

### Lot 4 — Module `crates/coeur/src/sig`

- [x] `crates/coeur/src/sig/mod.rs` : sécuriser `formater_nombre_fr` contre les très grands nombres (`|x| >= 1e16`) et le report `centiemes == 100` (calcul entier en centièmes + test de régression).
- [x] `crates/coeur/src/sig/shapefile.rs` : filtrer/rejeter les coordonnées non finies dans `PolyLine`/`Polygon`, utiliser `checked_add` dans `extraire_zip` et ne décompresser que les entrées utiles (`.shp`/`.dbf`/`.prj`/`.cpg`).
  - *Fait : une ligne ou un polygone au sommet non fini est ignoré en entier et compté parmi les objets ignorés ; seuls les fichiers utiles de l'archive sont décompressés. `checked_add` écarté, voir « Suivi des corrections ».*
- [x] `crates/coeur/src/sig/projection.rs` : regrouper les paramètres de photo dans une struct `ContextePhoto<'a>` pour supprimer les 4 `#[allow(clippy::too_many_arguments)]`, clarifier ou étendre le rôle de `cameras` dans `points_proches_sans_z`, garder les angles non finis dans `cadrer_directions`.
  - *Fait : struct `PhotoDeProjection`, les 4 `allow` sont supprimés ; rôle de `cameras` documenté. Angles non finis écartés, voir « Suivi des corrections ».*
- [x] `crates/coeur/src/sig/style.rs` et `csv.rs` : découper `calculer_style` (190 L) en helpers lisibles, éviter le doublon de colonnes `lon`/`lat`/`wkt` à l'export CSV.
  - *Fait : `calculer_style` découpé par mode (même résultat que l'ancien code sur 5 000 couches tirées au hasard) ; à l'export CSV, la position passe devant une colonne de la couche au nom de position, sinon les objets étaient relus au mauvais endroit ; séparateur cherché hors guillemets, « ; » préféré à égalité.*
- [x] `crates/coeur/src/sig/shapefile.rs` (Passe 2) : exclusion `__MACOSX/` et `._*`, rattachement géométrique des trous au plus petit extérieur contenant, erreurs sur `.shp`/`.dbf` tronqués (avec conservation EOF `0x1A` et `nb_lignes` mensonger), refus ZIP64 et entrées chiffrées.
  - *Fait (voir § 7bis.6).*

### Lot 5 — Module `crates/coeur` (racine : sûreté numérique et logique métier)

- [x] `crates/coeur/src/calage.rs` : exclure les photos marquées dans `ponts_par_photo` lors de la construction de `modele_de_la_sequence` et utiliser `.clamp(-1.0, 1.0)` avant `.acos()` dans `Inclinaison::depuis_verticale`.
  - *Fait : photos sur un pont écartées du modèle, y compris celles seulement regardées et reconnues sur un tablier (`mesures/preparation.rs`), et leur état gardé dans les dossiers. `depuis_verticale` est écartée, voir « Suivi des corrections ».*
- [x] `crates/coeur/src/precision.rs` : rejeter `p <= 0.0` / non fini dans `demarrer`, et produire un motif explicite lorsque `verifier_hauteurs` rejette une portion pour hauteur de caméra hors `[0,5 ; 4,0] m`.
  - *Fait : motif propre à une hauteur de caméra invraisemblable (écart voulu avec `web-measures`). Au passage, défaut trouvé hors de la revue : la hauteur de caméra d'une position non vérifiée servait aux mesures avec une erreur de ±5 cm. Elle ne sert plus (`hauteur_camera_verifiee`), comme dans `web-measures`. `demarrer` est écartée, voir « Suivi des corrections ».*
- [x] `crates/coeur/src/{relief,triangulation,hauteur,sol,points,releve,sol_vehicule,inclinaison}.rs` : bloquer la propagation de `NaN` et les divisions par zéro (`relief::plan`/`diagnostiquer`, `triangulation::inverse_3x3`/`trianguler_3d`/`controler_distances`/`resultat_en_plan`, `hauteur::Scene::hauteur`/`mesurer`, `sol::intersecter`, `points::sur_le_plan`, `releve::poser_au_sol`, `sol_vehicule::pentes`/`modele_sequence`, `inclinaison::unitaire`), avec un test unitaire par correctif.
  - *Écarté, voir « Suivi des corrections ».*
- [x] `crates/coeur/src/{largeur,vue,geoide,decodage,verticales}.rs` : clamper `decalage` et garder `angle > 0.0` / `largeur_hd > 0.0` dans `largeur::metres_par_pixel_hd`, garder `rapport > 0.0` et `facteur > 0.0` dans `vue.rs`, durcir `geoide::Grille::decoder` (`checked_add`/`checked_mul`, `dx > 0`, `dy > 0`, nombre de tuiles complet), utiliser `checked_mul` et `> 0` dans `decodage::dimensions_acceptees`, découper `verticales::segments` (178 L) et vérifier `NOMBRE_PENTES <= 256` à la compilation.
  - *Écarté, voir « Suivi des corrections ».*
- [x] `crates/coeur/src/{triangulation,verticales}.rs` (Passe 2) : repli sur sol des photos dans `trianguler_avec_sol_lu` si sol lu éloigné échoue ; `incertitude` jamais sous `incertitude_relative` dans `resultat_3d` ; bouclage modulo `360°` des classes d'arêtes dans `verticales::ajuster`.
  - *Fait (voir § 7bis.6).*

### Lot 6 — Module `crates/coeur/src/dessus` (terrain, masque, GeoTIFF et raccords)

- [x] `crates/coeur/src/dessus/raccords/outils.rs` : rejeter les valeurs non finies avant/pendant le choix de pivot dans `resoudre` et vérifier `a.len() == n * n`.
  - *Fait : `resoudre` refuse un pivot ou une solution non finis, ce qui protège aussi `depassement`. Longueur de `a` écartée, voir « Suivi des corrections ».*
- [x] `crates/coeur/src/dessus/terrain.rs` : exiger `cote >= 3 && cote % 2 == 1` et altitudes finies dans `Grille::nouvelle`, garder `cote <= self.cote` dans `centrale` et `long > 0.0 && travers > 0.0` dans `lisser`.
  - *Fait : côté d'au moins 3 exigé. Le reste est écarté, voir « Suivi des corrections ».*
- [x] `crates/coeur/src/dessus/{masque,tuiles,nappe}.rs` : borner `voisines.len().min(VOISINES_MAX)` dans `SousLeVehicule::reconstitution` et `cote_de_la_voisine`, garder `avant.1 == apres.1` dans `croisement`, garder `colonnes > 0 && lignes > 0` dans `tuile_du_pixel` et les bornes `rang` dans `Nappe`.
  - *Écarté, voir « Suivi des corrections ».*
- [x] `crates/coeur/src/dessus/raccords/{ajustement,blocs,dessin,gris,camera}.rs` : garder `k == 0` et `sigma <= 0.0` dans `moindres_carres`, valider `Parametres` (`pas > 0`, `cote > 0`, `recherche >= 1`) dans `blocs::mesurer`, garder `n == 0` dans `moyenne_d_une_ligne`, utiliser `checked_mul` et vérifier `x.is_finite() && y.is_finite()` dans `Panorama::lire`, garder `norme == 0.0` dans `Sol::croiser`.
  - *Écarté, voir « Suivi des corrections ».*
- [x] `crates/coeur/src/dessus/geotiff.rs` et `incertitude.rs` : trier les étiquettes avant le calcul de `debut_bande` (ou écrire `StripOffsets` après `annexe`) dans `geotiff::ecrire`, vérifier `debut_bande + bande.len() <= u32::MAX`, durcir le parsing du fuseau/heures dans `instant_iso`, et factoriser les 5 implémentations de `mediane` de `coeur`.
  - *Fait : fuseau illisible ou hors bornes refusé dans `instant_iso`. Médianes déjà réunies au lot 7. `geotiff::ecrire` écarté, voir « Suivi des corrections ».*
- [x] `crates/coeur/src/dessus/raccords/mod.rs`, `ajustement.rs` et `voisine.rs` : contrôler `!valeur.is_finite()` dans `depassement`, assurer la cohérence de la dernière passe de `moindres_carres` (revérification de `MESURES_MIN` et résolution sur le masque final), et mettre à jour la documentation de `voisine.rs` sur les réglettes.
  - *Fait : moins de 16 mesures après la dernière passe font un refus ; documentation de `voisine.rs` corrigée. Pas de nouvelle résolution sur le masque final : ce masque est celui des mesures en accord avec la solution rendue. `depassement` n'a plus de valeur non finie à voir, `resoudre` les refuse.*
- [x] `crates/coeur/src/dessus/masque.rs` et `crates/appli/src/dessus/teinte.wgsl` (Passe 2) : bissection de secours dans `point_du_sol` sur talus convexe ; `poids_total` restreint aux texels dans le cadre dans `fs_flou`.
  - *Fait (voir § 7bis.7).*

### Lot 7 — Modules `crates/coeur/src/profil` et `crates/coeur/src/pont`

- [x] `crates/coeur/src/profil/route.rs` : sortir `restants` de la boucle `for _ in 0..2` dans `prolonger` (éviter la duplication sur boucle/giratoire), filtrer `ligne.len() >= 2` dans `suite_de_la_route`/`voies_au`/`point_a`, éviter le double appel à `troncon_sur_le_pont` dans `de_la_photo_avec` et ignorer les sommets consécutifs confondus au calcul de tangente.
  - *Fait : `restants` commun aux deux bouts dans `prolonger`, écart voulu avec `web-measures` ; un seul appel à `troncon_sur_le_pont`. Les sommets répétés à la suite sont retirés à la lecture (`extraire_ligne`, dans `services`), qui refusait déjà les lignes de moins de 2 points.*
- [x] `crates/coeur/src/profil/bord.rs` : ne pas écraser par `OrigineBord::Voisins` les travers marqués `en_l_air` (tablier) dans `accorder_bords` et `accorder_separateurs`.
  - *Fait, autrement que sur le site : bords et dévers du tablier lus dans le nuage LiDAR HD (`profil/surface.rs`) ; le fond franchi et les travers à terre n'y servent plus. Essai sur 60 ponts réels : voir `PROFILS.md`.*
- [x] `crates/coeur/src/profil/{plateforme,chute,ouvrages,long,travers,nuage}.rs` et `pont/{mod,terrain,chute}.rs` : garder `sxx > 0.0` et `d1 > d0` contre les divisions par zéro (`pente_vers_la_droite`, `ajuster_droite`, `ajustés`, `Tablier::niveau`, `creux_comblés`), filtrer les coordonnées/altitudes non finies (`nuage::analyser`, `pont/chute::par_case`, `long::ajuster`, `travers::altitude_a`), protéger `pont/{mod,terrain}.rs` contre les lignes vides ou à 1 point.
  - *Fait, à l'entrée des données : une dalle du nuage sans échelle ni position valables est refusée (`services/nuage.rs`). Le reste est hors d'atteinte, voir « Suivi des corrections ».*
- [x] `crates/coeur/src/profil/eau.rs` : dédupliquer les intersections au passage exact d'un sommet de polygone (ou utiliser la règle standard demi-ouverte sur les arêtes) et fermer explicitement l'anneau dans `dans_les_anneaux`.
  - *Fait : chaque tronçon du travers entre deux rives est contrôlé en son milieu. Anneaux non refermés à dessein : le GeoJSON les donne fermés.*
- [x] `crates/coeur/src/profil/ouvrages.rs` et `nuage.rs` : chercher `nom_du_pont` après fusion dans `portees_des_ponts`, conserver le `nom` dans `sans_tablier`, gérer les ponts BD TOPO séparés de 2 à 6 m dans `corriger` (chevauchement de `MARGE`), simplifier les bornes de `Source::Pente`, homogénéiser les identifiants ASCII dans `ouvrages.rs`, découper `nuage::analyser` (193 L), et factoriser les utilitaires `mediane` / `mediane_haute` de `coeur`.
  - *Fait : `nom` gardé dans `sans_tablier`, ponts séparés de 6 m au plus réunis, puis nommés d'après le pont entier ; `analyser` découpée, résultats identiques à l'ancienne sur 400 nuages tirés au hasard. Les deux médianes de `coeur` sont dans `mediane.rs` ; celles en `f32` (`verticales.rs`, `dessus/masque.rs`) restent à part, car elles trient autrement pour la vitesse.*
- [x] `crates/coeur/src/profil/bord.rs` (Passe 2) : `pic_commun` comparé au centre du groupe retenu.
  - *Fait (voir § 7bis.7). La garde `du_tablier.is_empty()` de `nuage.rs` n'est pas nécessaire (invariant garanti par `mediane_haute`).*

### Lot 8 — `crates/appli` (racine, `dossier` et `fenetre`)

- [x] `crates/appli/src/main.rs` : conserver et afficher l'avertissement renvoyé par `ClientWeb::avec_cache_defaut` (cache désactivé / < 3 Go libres) ; gérer `!tache.en_cours()` sur `vidage_cache`, `recherches` et `filtres` (ou via une aide commune sur `interface::tache::Tache`) ; sérialiser ou sécuriser le nettoyage de démarrage `limiter_taille` vis-à-vis de `lancer_vidage_cache`.
  - *Fait : tâches interrompues de `vidage_cache`, `recherches` et `filtres`. Avertissement et nettoyage de démarrage : rien à faire, voir « Suivi des corrections ».*
- [x] `crates/appli/src/dossier/passage.rs` et `mod.rs` : arrêter proprement le fil de `Reception` dans `Drop` (`Arc<AtomicBool>`), borner la taille de fichier avant `fs::read_to_string` dans `dossier::lire_le_fichier` et `favoris::SessionFavoris::importer`.
  - *Fait : le fil s'arrête avec la réception, avant que le verrou soit rendu ; favoris importés jusqu'à 10 Mo. Pas de limite pour un dossier de travail, voir « Suivi des corrections ».*
- [x] `crates/appli/src/favoris.rs` : passer `SessionFavoris::exporter` par `enregistrer_sous::enregistrer_sous`, normaliser `id` en minuscules dans `Favori::de_la_photo` / `Favoris::completer`.
  - *Fait : `id` en minuscules dans `de_la_photo`, seule entrée qui ne le faisait pas.*
- [x] `crates/appli/src/filtres.rs`, `services_reseau.rs` et `chrono.rs` : valider `precision_gps_max` (`is_finite() && > 0.0`) dans `Filtres::lire`, homogénéiser `trim_end_matches('/')` dans `instance_sure`, ignorer un clic `VerificationServices::lancer` déjà en cours, réutiliser `horloge` dans `chrono::nom_fichier`.
  - *Fait, sauf `lancer` : voir « Suivi des corrections ».*

### Lot 9 — `crates/appli` (`carte`, `photo` et `dessus`)

- [x] `crates/appli/src/photo/capture.rs` : remettre `self.message = None` dès que `DUREE_MESSAGE` est écoulée dans `Capture::avancer` (supprime le redessin continu permanent après une capture) et passer l'écriture PNG par `ecrire_atomique`.
  - *Fait : message effacé une fois périmé, PNG écrit d'un seul coup.*
- [x] `crates/appli/src/carte/mod.rs` et `couches_fixes.rs` : ajouter `voies_ortho_plus: fond == Fond::OrthophotoPlus` dans `CleCouches::donnees` pour invalider le cache des couches fixes lors du changement de fond avec une route active.
  - *Fait : champ nommé `fond_ortho_plus`.*
- [x] `crates/appli/src/carte/{tuiles_vectorielles,cadastre_carte,territoire}.rs` : sécuriser `1u32 << z`, nettoyer `Etat::echecs` sur succès et regrouper les verrous dans `demander_visibles`, vérifier `anneau.first() == anneau.last()` dans `formes_en_evidence`, gérer `!tache.en_cours()` dans `Territoire::avancer`.
  - *Fait : tâche interrompue dans `Territoire::avancer`. Le reste est sans effet, voir « Suivi des corrections ».*
- [x] `crates/appli/src/photo/{mod,panorama,rendu_photo,recherches}.rs` : valider `> 0` et `checked_mul` dans `grille_utilisable` / `Panorama::appliquer` / `image_valide`, garder `largeur > 0 && hauteur > 0` dans `Image::couleur_autour`, gérer `!tache.en_cours()` dans `Recherches::relever_{paquet,alentours}`.
  - *Fait : tâches interrompues dans `relever_paquet` et `relever_alentours`. Le reste est déjà contrôlé à l'entrée, voir « Suivi des corrections ».*
- [x] `crates/appli/src/dessus/{vue_dessus,rendu_dessus}.rs` : gérer `!tache.en_cours()` dans `VueDuDessus::relever_la_lecture`, borner `.take(DESSINS_MAX - 1)` dans `RenduDessus::rendre`, supprimer `#[allow(clippy::too_many_arguments)]` sur `VueDuDessus::avancer` et éviter le double calcul/clonage dans `entrees_du_masque`.
  - *Fait : tâche interrompue dans `relever_la_lecture`. Le reste est laissé tel quel, voir « Suivi des corrections ».*
- [x] `crates/appli/src/carte/` et `crates/appli/src/photo/` (fin Passe 2, § 7bis.9) : `zoom = projector.zoom()` dans `Map::show`, `CacheCouches::memoriser_ecran`, `Carte::en_cours(fond)` + `en_cours_pour`, délais séparés et `relever_l_issue()` dans `parcelle_visee.rs`, `catch_unwind` + `reinitialiser()` + `ECHECS_MAX` dans `tuiles_vectorielles.rs`, priorité aux tuiles du sol dans `photo/mod.rs`, `sequence: None` dans `photo/mod.rs` et `dates.rs`, `SuivreLeCap` et erreur/chargement dans `visionneuse.rs`, blocage clavier et fermeture des panneaux `Area` (`reglage`, `capture`), `fermer_selecteur` dans `barre_lecture.rs`, `Voisines::garder` sur `Etat::Echec`, `lieu_photo.rs`, `rendu_photo.rs` (pas de `write_buffer` sur hit cache), `telechargement.rs` (`Sender::clone`, `catch_unwind`, `generation` avant décodage), et micro-optimisations `cadastre_carte.rs`/`trace_filaire.rs`/`filaire.rs`.
  - *Fait.*

### Lot 10 — `crates/appli` (`mesures`, `profil`, `ponts`, `sig` et `boite`)

- [x] `crates/appli/src/profil/analyse.rs` : remplacer `la_plus_fine - 1` par `la_plus_fine.saturating_sub(1)` (évite l'underflow quand seul le niveau racine `0` est présent).
- [x] `crates/appli/src/sig/mod.rs` : faire passer `lancer_enregistrement`, `lancer_export_geojson` et `lancer_export_csv` par `crate::enregistrer_sous::enregistrer_sous` (extension préservée avec noms contenant un point et protection contre l'écrasement silencieux), et borner la taille de fichier avant `fs::read`/`fs::read_to_string` à l'import.
  - *Fait : enregistrement et exports par `enregistrer_sous`. Pas de taille maximale à l'import, voir « Suivi des corrections ».*
- [x] `crates/appli/src/profil/en_long.rs` : remplacer l'unique `.unwrap()` applicatif (`:466`, `nommer_le_fond`) par `let Some((bas_d, bas_z)) = ... else { return; };`.
- [x] `crates/interface/src/tache.rs` (transversal Lots 3, 8, 9) : ajouter `Tache::relever_ou_interrompue()` (sur le modèle de `ponts::issue`) pour éliminer durablement le risque de tâches orphelines sur panique dans toute l'application.
  - *Fait : méthode nommée `Tache::relever_l_issue()` ; elle remplace aussi `ponts::issue`.*
- [x] `crates/appli/src/{profil/export/{pdf,png},sig/fiche_sig/{mod,pdf},boite/boite_infos}.rs` : regrouper les paramètres dans des structures de contexte pour supprimer les 10 `#[allow(clippy::too_many_arguments)]` restants (et alléger les plus grosses fonctions si un refactor est engagé).
  - *Fait : tous les `#[allow(clippy::too_many_arguments)]` de `profil/export/{mod,pdf,png}`, `sig/fiche_sig/{mod,pdf}` et `boite/boite_infos` ont été supprimés via des structures de contexte (`Zone`, `PiedDePage`, `TableauAttributs`, `StyleTexte`, `DemandePdf`, `DemandeResolution`, `ContexteCapture`, `ContexteBoite`). `dessus/vue_dessus.rs` reste tel quel (décision de « Suivi des corrections »).*
- [x] `crates/appli/src/mesures/` et `historique.rs` (Passe 2) : remettre `self.releve.a_placer = false` dans `releve::renoncer_a_placer`, borner `relu[0]` dans `mesure_largeur::relire_les_largeurs_de_la_photo`, purger `ponts_a_la_main` (et `ponts_detectes` / `Releve::gestes`) dans `preparation.rs`, vérifier `!tache.en_cours()` dans `mesure_hauteur::relever_lectures_sol`, filtrer `Domaine::Releve` par `!sig.gestes_bloques()` dans `historique::a_refaire`, restreindre la garde `< 1e-3` de `dessin_hauteur::enregistrer` aux sommets déjà posés, sécuriser `metres_par_pixel_hd`/`position_a`/`seconde_photo`/`loupe` contre `NaN`/div-0, bloquer le clic traversant sous `seconde_photo::barre`, éviter la collision `Id::unique(("mesure", self.nom))` dans `ligne_de_mesure.rs`, utiliser `theme::texte_colore` dans `panneau_releve.rs`, ne plus relancer toutes les 10 s sur erreur définitive dans `preparer_l_affichee`, et aligner le dédoublonnage entre `seance::nombre_de_nouvelles` et `retirer_les_connues`.
  - *Fait : `relever_lectures_sol`, `texte_colore` dans `panneau_releve.rs`, visée liée à un objet non refaite pendant un blocage de la couche, panneau de la seconde photo réduit à rien. Le reste est écarté, voir « Suivi des corrections ».*
- [x] `crates/appli/src/profil/` (Passe 2) : remplacer `.expect(...)` par `ok_or(...)` ligne 70 de `analyse.rs`, désactiver `bouton_d_analyse` quand une autre photo est déjà en cours d'analyse, effacer `self.echec` périmé au retour sur une photo en cache dans `etat.rs`, afficher le séparateur nuage LiDAR seul dans `legende.rs`, corriger la boucle d'étagement (`j < i`) dans `en_long::noms_des_reperes`, borner les bandeaux dans `scene::avertissements`, utiliser `theme::texte_colore` dans `fenetre.rs:457`, borner `x_lien` à `MARGE_X` et la hauteur de légende page 1 dans `export/pdf.rs`, et sécuriser `vegetation_lissee`, `etiquettes::contre` (`saturating_sub`), `recalage::texte` (`ParoiVerticale`) et `trace::lieu`.
  - *Fait : `texte_colore`, `ok_or` dans `analyse.rs`, bouton d'analyse grisé pendant celle d'une autre photo, échec périmé, séparateur du nuage seul dans la légende, avertissements sur deux rangées si le graphique est étroit, « paroi » sans pourcentage dans `recalage.rs`. L'étagement des noms était déjà réécrit (`etager`). Le reste est écarté, voir « Suivi des corrections ».*
- [x] `crates/appli/src/{sig/fiche_sig/{mod,pdf},carte/mod,fenetre/vues,enregistrer_sous}.rs` (Passe 2) : `relever_la_photo_type` réinitialise `debut`, `preparer_le_cadrage_type` contrôle l'objet `premier` + `request_repaint_after`, `VueActuelle` vérifie `app.photo.is_none()`, utilisation de `enregistrer_sous::avec_extension`, réutilisation de `p_choisie` pour l'objet 0 avec `deja_decalee`, `attendre_le_rendu` inclut `zone_visible().is_none()`, `Carte::noter_cachee()` et suivi `photo_affichee` en fin d'`afficher_les_vues`, annulation modale sur `Key::Escape` uniquement, suppression du double séparateur `·  ·` dans `pdf.rs`.
  - *Fait (voir § 7bis.8).*
- [x] `crates/appli/src/{sig/mod,main,ponts/mod,ponts/lecture}.rs` (fin Passe 2, § 7bis.9) : `annuler_recalage` appelle `marquer_modifiee()` si le décalage change, `remplacer_la_couche` annule `tache_altitudes`, `couche_sans_objet` exige `entite.is_object()`, glisser-déposer SIG gardé par `!en_cours_fichier()`, `Atelier::est_libre()`, conservation des anciens `voisins` dans `Ponts::retenir`, cache du rayon et des URL de dalles dans `Nuage`.
  - *Fait.*

---

## 9. Pistes d'optimisation (hors refactorisation)

- [x] **Mutualisation des fils de fond de tuiles** : `Filaire`, `CadastreCarte` (tuiles + sections), `Telechargeur` et `CouchesOrthoPlus` créent chacun leur propre groupe de fils permanents (~16 à 20 fils dormants au démarrage). Un répartiteur partagé ou un nombre réduit de fils pour les couches secondaires allègerait l'empreinte système.
  - *Fait (`8418944`) : démarrage paresseux des fils dans `ReserveTuiles` (lancement à la première demande via `notifier_si_travail`) et réduction des sections cadastrales à 2 fils via `ReserveTuiles::avec_fils`.*
- [x] **Allocations répétées par image** : éviter le double calcul/clonage dans `VueDuDessus::entrees_du_masque` / `accords_a_jour` (`dessus/vue_dessus.rs:850-890`), regrouper les trois verrouillages de `ReserveTuiles::demander_visibles` (`carte/tuiles_vectorielles.rs:324-330`) et mettre en cache (ou itérer sans `Vec<Vec<&str>>`) les lignes de `BIBLIOTHEQUES` dans `fenetre/a_propos.rs:103-113`.
  - *Fait (`34f831a`, `78581d5`, `4bf5724`) : `EntreesDuMasque` construit en un seul passage sans clonage des accords (`&'a [Accord]`) avec correction de `forcer`, verrou unique dans `ReserveTuiles::demander_visibles`/`visibles`, et itération de `BIBLIOTHEQUES` sans `Vec<Vec<&str>>`.*
- [x] **Annulation coopérative du recalage** : ajouter un `Arc<AtomicBool>` d'arrêt dans `coeur::dessus::raccords::recaler` (jusqu'à ~1,5 s multi-thread par photo) afin d'interrompre un calcul devenu inutile lors d'un changement de photo.
  - *Fait (`3a3c8ea`) : `ajuster_avec_arret`, `recaler_avec_arret` et suivi `Arc<AtomicBool>` dans `RaccordsDessus` (annulation à l'abandon, au `Drop` et lors d'un changement de clé).*
- [x] **Vue partagée (`mesures/seconde_photo.rs`)** : réutiliser un `Telechargeur` / cache persistant au lieu d'en créer un neuf (4 fils OS + cache vide) à chaque ouverture, et remplacer `request_repaint()` continu par `request_repaint_after(REGROUPEMENT)` tant que `envois_en_attente()`.
  - *Fait (`34f831a`, `b42517f`) : `Telechargeur` et `generation` conservés dans `VuePartagee` entre deux ouvertures, et redessin cadencé par `request_repaint_after(REGROUPEMENT)`.*
- [x] **Factorisation des dessins initiaux de `raccords`** : réutiliser le `Repere` et les dessins non corrigés (`passe_haut` + `vu`) entre le tour 1 d'`ajuster`, `ecart_au_bord` et les replis `recaler_sur_une_seule` (`coeur/dessus/raccords/mod.rs`).
  - *Fait (`27b5e9f`) : `Base` (`entrees`, `repere`, `initiaux`), `DessinInitial` et `VueDessin` partagés entre le tour 1 de `recaler_ensemble_sur_base`, le contrôle de départ et les replis `recaler_sur_une_seule`.*
- [x] **Tri unique de `Semis` (`profil/etiquettes.rs`)** : trier les points une seule fois avant `etiquettes::placer` au lieu de retrier à chaque segment ajouté dans `Semis::ajouter`.
  - *Fait (`34f831a`) : `Semis::trier` appelé une seule fois avant le placement.*
- [x] **Cache du contour départemental (`carte/mod.rs`, `dessiner_visee`)** : mettre en cache sur `(version_territoire, VueCarte)` la projection et la décimation des anneaux du territoire au lieu de les recalculer à chaque image quand la photo et la vue sont immobiles.
  - *Fait (`392b684`) : `CacheLimitesTerritoire` indexé sur `(territoire.version(), VueCarte)`.*
- [x] **Mises en page `Galley` répétées (`photo/carte_dates.rs`, `photo/barre_photo.rs`)** : `textes()` et `message()` sont calculés jusqu'à 3 fois par image (`pointeur_dessus`, `largeur_encart` / `coin_sous_le_groupe_de_gauche`, `afficher`).
  - *Fait (`dad9f64`) : `carte_dates::Encart` et `barre_photo::BarrePreparee` préparés une seule fois par image dans `visionneuse.rs`.*
- [x] **Double récupération des tuiles cadastrales (`carte/cadastre_carte.rs`)** : partager les résultats de `visibles()` / `sections_visibles()` entre `formes_parcelles` et `formes_bornes_et_numeros` lors d'une reconstruction de `couches_fixes`.
  - *Fait (`2817751`) : `TuilesCadastreVisibles` partagé entre `formes_parcelles` et `formes_bornes_et_numeros`, avec culling local, tracés optimisés, bornes et étiquettes allégées.*
- [x] **Allocations mineures (`photo/navigation_sol.rs`, `carte/mod.rs`)** : éviter le `HashSet` + les deux `Vec` temporaires à chaque survol dans `photos_de_la_sequence` / `photo_sous_le_pointeur`, ainsi que l'allocation `normaliser_route` à chaque image pour construire `CleCouches`.
  - *Fait (`1e3f6a2`, `78581d5`) : `au_sol::photo_visee_parmi` sans allocation au survol et comparaison sans allocation via `services::requeteur::correspond_a_route_normalisee` dans `CleCouches`.*
