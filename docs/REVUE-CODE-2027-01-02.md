<!--
SPDX-FileCopyrightText: 2027 Cédric COCHART
SPDX-License-Identifier: GPL-2.0-or-later
-->

# Revue de code complète de Visura (2 janvier 2027)

**Périmètre analysé** : intégralité du dépôt (~189 400 lignes Rust/WGSL : 411 fichiers `.rs`, 14 shaders `.wgsl`, 5 crates `geo` / `coeur` / `services` / `interface` / `appli`, workflows GitHub Actions et `tools/`), sur `dev` (`3f2f141`).

> **Méthode** : balayage statique automatisé (`cargo clippy --all-targets -- -D warnings`, métriques code/unsafe/unwrap/expect/locks) suivi de 6 audits ciblés en parallèle (`geo`/`services`/`interface`, `coeur`, `simulation`, pipeline GPU/WGSL, cœur UI/photo/carte, métiers/CI/outils Windows), puis vérification manuelle directe des constats critiques et majeurs. Ce rapport complète `docs/REVUE-CODE.md` (décembre 2026) sans l'écraser.

---

## 1. Synthèse et points forts

La discipline générale du dépôt est **très élevée** :
- **Hygiène statique irréprochable** : `cargo clippy --all-targets -- -D warnings` passe en 0,9 s avec **0 avertissement** ; 0 fichier sans en-tête SPDX ; 0 `.unwrap()`, 0 `panic!()`, 0 `todo!()`/`dbg!()` et 0 `transmute` en code de production ; seulement 2 `#[allow(...)]` dans tout le dépôt et seulement 4 fonctions ≥ 150 lignes.
- **Usage minimal d'`unsafe`** : un seul `unsafe` dans toute l'application (`crates/appli/src/dossier/association.rs:46-54`, conforme Win32) ; les 14 autres sont isolés dans l'outil de diagnostic Windows.
- **Frontières macro respectées** : `coeur` ne fait aucune E/S ; `geo`, `services` et `interface` n'importent rien de spécifique à Visura ; alignements CPU↔GPU `bytemuck` et contrôle de flux WGSL (`dpdx`/`dpdy`, `textureSampleLevel`/`Grad`) propres.
- **Chaîne CI/supply chain solide** : dépendances épinglées au patch près (`=x.y.z`), actions GitHub épinglées par SHA complet, `permissions: contents: read`, vérification `dumpbin` (pas de `VCRUNTIME`) et SHA-256 pour l'AppImage.

Les vrais points d'attention se concentrent sur **cinq axes** :
1. **Stabilité Windows / GPU (`wgpu` DX12/GL, dialogues `rfd` inter-threads, outil de surveillance Win32)** ;
2. **Durcissement sur fichiers externes** (`.visura`, nuages COPC/LAZ, shapefiles/TIFF) ;
3. **Gestion mémoire RAM et VRAM** (simulation, panneaux GPU, rebouchage HD, grandes couches SIG et export PDF) ;
4. **Résilience réseau et cache disque multi-instance** (`services` / `interface`) ;
5. **Robustesse numérique, perfs 60 FPS et dérives de frontière `coeur`/`appli`**.

---

## 2. Constats CRITIQUES (P0)

### C1. OOM immédiat sur fichier `.visura` malformé via `Aplat.largeur` non borné
- **Où** : `crates/appli/src/simulation/format.rs:204-255` (`Contenu::verifier`) et `crates/coeur/src/simulation/peinture.rs:298-325` (`Chantier::aplat`)
- **Problème** : `nombres_raisonnables` autorise tout flottant ≤ `1e7`, et `Contenu::verifier` ne contrôle pas `Aplat.largeur` (ni `BandeCyclable.largeur`, `Ligne.largeur_u`, `Amenagement.u_cm`). Avec `aplat.largeur = 1e7`, `Chantier::aplat` calcule `colonnes = (aplat.largeur / 0.5).ceil() as usize + 2 = 20_000_002` sommets **par station** (~400 stations → plusieurs centaines de Go alloués → crash OOM immédiat à l'ouverture d'un `.visura` corrompu ou forgé).
- **Correction** : valider des bornes métier strictes (`> 0` et plafond réaliste, ex. `<= 50.0` m) dans `Contenu::verifier`, et borner `colonnes` dans `Chantier::aplat`.

### C2. Absence de gestionnaire `wgpu` `on_uncaptured_error` / `DeviceLost` (crash brutal sous Windows)
- **Où** : `crates/appli/src/main.rs:2332-2349` (`options_fenetre`)
- **Problème** : `WgpuConfiguration` utilise le gestionnaire d'erreurs par défaut de `wgpu`, qui appelle `panic!` sur toute erreur GPU asynchrone (`ValidationError`, `OutOfMemory`, `DeviceLost` lors d'un TDR Windows DX12/GL, veille écran ou changement de mode).
- **Correction** : enregistrer un rappel `on_uncaptured_error` / `DeviceLost` journalisant l'erreur proprement (et avertissant l'utilisateur au lieu d'avorter le processus).

### C3. `.expect(...)` sur tampon GPU mappé à la création (`tampon_d_indices`)
- **Où** : `crates/appli/src/dessus/rendu_dessus.rs:153-167` (`tampon_d_indices`)
- **Problème** : `mapped_at_creation: true` + `.get_mapped_range_mut().expect(...)` panique si le pilote échoue à allouer/mapper le tampon (OOM VRAM ou périphérique perdu).
- **Correction** : créer le tampon avec `BufferUsages::INDEX | BufferUsages::COPY_DST` et le remplir via `queue.write_buffer`, ou propager l'échec proprement.

### C4. Deux défauts graves dans l'outil de surveillance de plantages Windows (`surveillance-windows`)
- **Où** : `tools/surveillance-windows/src/windows.rs:92-95` (`planter`) et `tools/surveillance-windows/src/windows.rs:297-335` (`ecrire_l_analyse`)
- **Problèmes** :
  1. `unsafe { std::ptr::read_volatile(std::ptr::without_provenance::<u32>(8)) }` est un **comportement indéfini (UB)** en Rust : le compilateur en `--release` est autorisé à optimiser/éliminer la lecture ou la branche. Utiliser `RaiseException(0xC000_0005, 0, 0, null())` (ou `ud2`).
  2. `let mut description = info.ExceptionRecord;` conserve le pointeur chaîné `description.ExceptionRecord`, qui pointe dans l'espace mémoire du processus **surveillé**, alors que `ClientPointers: 0` demande à `MiniDumpWriteDump` de lire tous les pointeurs dans la mémoire du **débogueur** → déréférencement d'adresse distante (crash du débogueur en cas d'exception chaînée). De plus, si `MiniDumpWriteDump` renvoie `0`, le fichier `.dmp` vide déjà créé n'est pas supprimé.
- **Correction** : poser `description.ExceptionRecord = std::ptr::null_mut();` avant `MiniDumpWriteDump` et supprimer `chemin` en cas d'échec.

---

## 3. Constats MAJEURS (P1)

### A. Stabilité Windows, concurrence & interface

#### M1. `rfd::FileDialog::set_parent(cadre)` exécuté sur un fil secondaire (`Tache::lancer`)
- **Où** : `crates/appli/src/dossier/mod.rs:152-202`, `crates/appli/src/favoris.rs:424-456`, `crates/appli/src/sig/mod.rs:700-713`, `crates/appli/src/sig/fiche_sig/mod.rs:1428-1436`, `crates/appli/src/simulation/import.rs:272-278`, `crates/appli/src/profil/export/mod.rs:309-320`, `crates/appli/src/mesures/export.rs:387-391`
- **Problème** : le `HWND` de la fenêtre principale est passé à `rfd::FileDialog`, qui est ensuite déplacé dans `std::thread::spawn` pour appeler `save_file()` / `pick_file()`. Sous Windows, `IFileDialog::Show(hwndParent)` appelé depuis un fil qui ne possède pas `hwndParent` expose à des blocages COM/Win32 inter-threads, laisse l'interface principale cliquable (ouverture simultanée de plusieurs dialogues) et autorise la fermeture de la fenêtre parente pendant que le dialogue natif est ouvert (crash potentiel).
- **Piste** : ne pas attacher de `HWND` parent sur un fil secondaire sous Windows (conserver `set_parent` sous Linux/macOS), ou utiliser `rfd::AsyncFileDialog`.

#### M2. `Capture::avancer` : capture avec barres encore peintes et course sur changement de photo
- **Où** : `crates/appli/src/photo/visionneuse.rs:281-610` et `crates/appli/src/photo/capture.rs:165-215`
- **Problème** : `masque` vaut `None` au début de la frame (les barres sont donc dessinées) ; le clic déclenche `demander()`, puis **dans la même frame** `avancer()` appelle `ctx.request_screenshot(...)` quand `attendre == false` (capturant le framebuffer avec les barres). De plus, `Demande` ne mémorise pas `photo.generation()` : changer de photo pendant la capture enregistre la nouvelle photo sous le nom/UUID de l'ancienne.
- **Piste** : ajouter une étape `Etape::Demandee` (demandant un `request_repaint()` pour dessiner d'abord une frame masquée) et annuler si `photo.generation()` change.

#### M3. Fils ouvriers de tuiles (`SourceIgn` et `ortho_plus::Chargeur`) bloqués à vie si un fil panique
- **Où** : `crates/interface/src/ortho_plus/chargement.rs:414-436` et `crates/interface/src/tuiles.rs:367-434`
- **Problème** : contrairement à `Tache::lancer` (`crates/interface/src/tache.rs:30`), aucune garde `Drop` ne nettoie `en_charge` / `Entree::EnCours` si un fil ouvrier panique. La tuile reste définitivement bloquée « en cours » et l'indicateur de chargement ne s'arrête plus.
- **Piste** : poser une garde `Drop` qui retire l'entrée en cas de `std::thread::panicking()` et appelle `request_repaint()`.

### B. Pipeline GPU, shaders & VRAM

#### M4. Underflow `largeur - 1` et absence de garde de dimensions GPU (`create_texture` / `set_scissor_rect`)
- **Où** : `crates/appli/src/simulation/rendu.rs:535-545`, `crates/appli/src/dessus/rendu_dessus.rs:449-516`, `crates/appli/src/photo/rendu_photo.rs:607-628`, `crates/appli/src/simulation/export.rs:226`
- **Problèmes** :
  1. `passe_liee` (`simulation/rendu.rs:537`) fait `.min(largeur - 1)` → underflow si `cible.taille[0] == 0`.
  2. `RenduDessus::preparer_la_cible` et `RenduPhoto::rendre_pour_export` ne vérifient ni `> 0` ni `<= device.limits().max_texture_dimension_2d` avant `create_texture` (`export.rs:226` ne vérifie que la largeur).
  3. `RenduDessus::rendre` (`rendu_dessus.rs:503-516`) indexe `self.dessins[1 + k]` sans tronquer `photos.voisines` à `VOISINES_MAX = 2` (panic hors bornes si > 2 voisines).
- **Piste** : borner toutes les dimensions de cible GPU à `[1, max_texture_dimension_2d]`, utiliser `saturating_sub(1)` / retour anticipé sur taille nulle, et `.take(teinte::VOISINES_MAX)`.

#### M5. Fuites VRAM et risque de texture obsolète dans `RenduSimulation` et `RenduPanneaux`
- **Où** : `crates/appli/src/photo/rendu_photo.rs:495-519` et `crates/appli/src/simulation/rendu_panneaux.rs:124-135`
- **Problèmes** :
  1. Quand `definir_la_simulation` reçoit `None` (sortie du mode simulation ou autre photo), `self.rendu_simulation` n'est jamais libéré : les textures plein écran `copies`, les pièces mipmappées et les tampons de sommets restent en VRAM indéfiniment.
  2. Dans `RenduPanneaux::ecrire`, `Dessin::Modele(_) => true` conserve à vie en VRAM toutes les textures `1024×1024` mipmappées (~5,5 Mio par modèle de panneau jamais affiché).
  3. Bug logique à L125 : `Dessin::Importe(rang) => !pose.importes.get(*rang as usize).is_some_and(DessinImporte::sans_image)` renvoie **`true`** quand `rang` est hors bornes (`None`), conservant un ancien `BindGroup` ; si un futur dessin reprend cet indice, L132 (`contains_key`) réaffiche l'ancienne texture GPU.
- **Piste** : libérer `rendu_simulation` lorsque `simulation` devient `None`, borner/purger les textures `Modele` inutilisées, et suivre l'identité d'image (`Arc::as_ptr`) pour `Dessin::Importe`.

#### M6. Résidus de la photo précédente dans les tuiles de bord plus petites que la grille
- **Où** : `crates/appli/src/photo/panorama.rs:321-352` et `crates/appli/src/photo/panorama.wgsl:80-95`
- **Problème** : `NouvellePhoto` réutilise le `Texture2DArray` `self.tuiles` sans le vider quand les dimensions de grille sont identiques. `Envoi::Tuile` accepte des tuiles de bord plus petites que `largeur_tuile × hauteur_tuile`, n'écrivant qu'une sous-région ; le shader échantillonne ensuite toute l'étendue de la couche et peut lire les texels résiduels de la photo précédente.
- **Piste** : étendre les pixels de bord sur la taille complète de la couche avant écriture (`completer_tuile`).

### C. Réseau, cache disque & résilience (`services` / `interface`)

#### M7. Cache LiDAR HD : noms de fichiers dépassant `MAX_PATH` sous Windows et pré-allocation jusqu'à 512 Mo
- **Où** : `crates/services/src/nuage.rs:465-483` (`decompresser`) et `crates/services/src/nuage.rs:585-599` (`cle_de_cache`)
- **Problèmes** :
  1. `cle_de_cache` place l'URL complète assainie dans le nom de fichier (`<url>_octets_<d>-<f>`). Combiné au chemin `%LOCALAPPDATA%\...\cache\donnees\nuage\`, les URLs longues de la Géoplateforme dépassent `MAX_PATH` (260) sous Windows ou `NAME_MAX` (255) sous Linux : l'écriture cache échoue silencieusement (`false`) à chaque requête. *(De plus, `debut + taille as u64 - 1` paniquerait par underflow si `taille == 0`.)*
  2. `decompresser` alloue d'emblée `vec![0u8; noeud.points * longueur_point]` jusqu'à **512 Mo** avant même de lire `morceau` : un en-tête COPC corrompu provoque un pic RAM massif immédiat.
- **Piste** : hacher l'URL dans `cle_de_cache` (en gardant un court préfixe lisible) et décompresser par paquets bornés.

#### M8. Réponses HTTP 200 invalides avalées silencieusement (WFS & filaire Panoramax) + absence de retry WFS
- **Où** : `crates/services/src/lieu.rs:241`, `crates/services/src/requeteur.rs:225` et `crates/services/src/panoramax.rs:703-732`
- **Problèmes** :
  1. `lieu::features` fait `valeur["features"].as_array().cloned().unwrap_or_default()` : si la Géoplateforme répond HTTP 200 avec un JSON d'erreur ou un message de maintenance, `voirie`, `eau`, `cadastre`, `lieu` et `requeteur` renvoient silencieusement `Ok(vec![])`. De plus, `requete_wfs_geojson` n'a ni cadencement ni reprise `429`/`5xx`.
  2. Dans `ApiPanoramax::tuile_filaire` (`panoramax.rs:724-728`), un HTML/JSON d'erreur en HTTP 200 (portail captif, proxy) n'est pas mis en cache (`!est_tuile_mvt`), mais est tout de même décodé en `Ok(Vec::new())` (filaire vide sans erreur).
- **Piste** : exiger le tableau `"features"` dans `features()`, renvoyer `Err` si `!est_tuile_mvt(&octets)` dans `tuile_filaire`, et factoriser un appel WFS cadencé avec reprises bornées.

#### M9. Cache disque sans coordination multi-instance ni éviction en cours de session
- **Où** : `crates/services/src/cache.rs:98-112`, `crates/services/src/fichier.rs:25-39`, `crates/interface/src/tuiles.rs:493-519`
- **Problème** : aucun verrou inter-processus (`fs4` ne sert qu'à `available_space`) ne protège `limiter_taille` / `vider_dossier` / `rename` concurrents (Visura + Trajecta ou 2 instances) ; les `.tmp` d'un processus tué ne sont jamais purgés ; `tuiles.rs` met en cache `espace_suffisant` pendant 60 s sans jamais appeler `limiter_taille` en cours de session, permettant à 8 fils réseau de franchir le garde-fou des 3 Go sur disque serré.
- **Piste** : purger les `.tmp` anciens au démarrage, verrouiller les opérations globales de maintenance cache via `fs4` et réévaluer l'espace libre plus fréquemment quand la marge approche des 3 Go.

### D. Mémoire & performances (Simulation & SIG)

#### M10. Pics mémoire CPU/RAM élevés (rebouchage HD, export PDF SIG en lot, clonage complet `CoucheSig`)
- **Où** :
  - `crates/coeur/src/simulation/rebouchage.rs:244-305` & `crates/coeur/src/simulation/retirer/nonlocal.rs:1161-1315` : sur un grand trou dans un panorama HD `8192×4096`, les 7 masques + pyramide `f32` + clone `level.img.clone()` + `fuse_seams` montent à **~1,5–2 Go de RAM** pour une seule tâche.
  - `crates/appli/src/simulation/mod.rs:202` & `crates/appli/src/simulation/vignettes.rs:36-41` : `Simulation::importes` (jusqu'à 14 Mo par dessin) et `Vignettes.faites` ne libèrent jamais les dessins supprimés ou remplacés.
  - `crates/appli/src/sig/fiche_sig/mod.rs:795-805` : `LotExport` accumule toutes les fiches JPEG en RAM avant d'encoder le PDF `krilla` complet (doublement mémoire linéaire avec le nombre d'objets), et `crates/appli/src/sig/fiche_sig/pdf.rs:979` tronque silencieusement les attributs au-delà de `MAX_PAGES_PAR_FICHE = 10`.
  - `crates/appli/src/sig/mod.rs:194-237` et `crates/appli/src/sig/mod.rs:1020-1105` : clonage complet de `CoucheSig` à chaque sauvegarde/frappe, `recalculer()` intégral à chaque modification d'attribut, `altitudes_sol` sans borne, et retriangulation `maillage_du_polygone` (`O(N² log N)` dans `crates/coeur/src/sig/remplissage.rs:26-46`) à **chaque frame** pour chaque polygone visible.
- **Piste** : plafonner la résolution interne du rebouchage, purger les dessins orphelins hors historique, streamer les pages `krilla` dans `LotExport`, signaler la troncature PDF, et partager/cacher les maillages SIG via `Arc`.

#### M11. Annulation cassée dans `Retraits` et verrou GPU tenu pendant le calcul CPU à l'export
- **Où** : `crates/appli/src/simulation/retrait.rs:135-145`, `crates/appli/src/simulation/retrait_pixels.rs:44-52` et `crates/appli/src/export_de_la_simulation.rs:148-159`
- **Problèmes** :
  1. `des_tuiles(...).ok()` avale `Err("annulé")` et déclenche quand même le rééchantillonnage complet `de_l_image(&sources.sd, fenetre)` avant que `reboucher` ne constate l'annulation ; entre-temps `self.travail.is_none()` bloque le lancement de la nouvelle demande.
  2. `rendre_la_vue` verrouille `wgpu.renderer.write()` avant `mettre_en_ecriture`, tenant le verrou GPU global pendant tout le calcul CPU `simulation_complete`.
- **Piste** : tester `annuler.load(...)` avant `de_l_image`, détacher l'ancien `Travail` annulé, et exécuter `simulation_complete` avant `wgpu.renderer.write()`.

### E. Robustesse `coeur` (panics d'indexation & NaN)

#### M12. Indexations directes non gardées sur polylignes BD TOPO / ponts / `moindres_carres`
- **Où** :
  - `crates/coeur/src/profil/route.rs:264-320` (`prolonger`, `suite_de_la_route` : `ligne[0]`, `suite[0]`, `suite[1]` sans garde `len() >= 2`)
  - `crates/coeur/src/pont/terrain.rs:64-85` (`Lecture::preparer` : `axe[1]`, `axe[dernier - 1]` sans garde `axe.len() >= 2`)
  - `crates/coeur/src/dessus/raccords/ajustement.rs:118-136` (`moindres_carres` : `lignes.chunks_exact(k)` panique si `libres` est vide)
- **Piste** : filtrer en amont tout tronçon `< 2` sommets et renvoyer `Option`/`Err` si `axe.len() < 2` ou `k == 0`.

#### M13. Divisions par zéro et propagation de `NaN` dans `coeur` et parsers SIG/géoïde
- **Où** :
  - `crates/coeur/src/profil/ouvrages.rs:160` (`Tablier::niveau`), `318-326` (`ajustes`) et `541` (`creux_combles`) : divisions par `d1 - d0` ou `sum((x - md)²)` sans garde `> 1e-9`.
  - `crates/coeur/src/triangulation.rs:363` & `570-571` : `det.abs() < 1e-12` laisse passer `NaN`, et `incertitude == 0.0` produit `1.0 / 0.0 = +Inf`.
  - `crates/coeur/src/calage.rs:83` : `.min(1.0).acos()` sans borne inférieure `-1.0` → `NaN` si `< -1.0`.
  - `crates/coeur/src/sig/csv.rs:399-406` (`parser_sommet_wkt`) : ignore silencieusement les jetons non numériques (`"POINT (1 abc 2)"` est accepté comme `(1, 2)`).
  - `crates/coeur/src/geoide.rs:95` & `217-230` : nombre de tuiles TIFF non borné au nombre attendu (risque OOM sur fichier TIFF forgé ; + arithmétique non `checked_*` dans `geoide.rs` et `crates/coeur/src/sig/shapefile.rs:320-347`, critique surtout sur cible 32 bits `wasm32`).

---

## 4. Constats MODÉRÉS (P2)

### Performance 60 FPS & UI
1. **Clones et verrous répétés à chaque frame dans la boucle `ui()`** : `crates/appli/src/main.rs:1174-1197` (`suivre_la_photo_pour_la_largeur`), `main.rs:1661-1695` (`lire_les_altitudes_du_sig`, clone jusqu'à 10 `Photo` par frame même sans couche SIG), `crates/appli/src/carte/tuiles_vectorielles.rs:355-365` (verrouille 3 `Mutex` à chaque frame même carte immobile) et `crates/interface/src/ortho_plus/chargement.rs:477-498` (`notify_all()` à chaque image).
2. **`Cadence::patienter` (`thread::sleep` sur le fil UI)** : `crates/appli/src/fenetre/cadence.rs:31-37` — bien que facultatif (option « 30 i/s » pour PC modestes), dormir jusqu'à 32 ms dans `raw_input_hook` bloque le pompage des évènements OS et la fenêtre détachée (`fenetre_carte`).
3. **Ordre de mise à jour des vues** : dans `crates/appli/src/main.rs:2226-2266`, `avancer_la_vue_du_dessus` tourne avant `afficher_les_vues` et avant les actions qui remplacent `self.photo`, induisant 1 image de décalage et un `request_repaint()` superflu (`main.rs:1030`).
4. **Éviction tout-ou-rien (`.clear()`) et table d'échecs non bornée** : `crates/appli/src/photo/vignettes.rs:32-55` (détruit les vignettes affichées à l'écran au seuil 64, et `echecs` croît sans borne), `crates/appli/src/photo/voisines.rs:36-38`, `crates/appli/src/photo/lieu_photo.rs:171-177`, `crates/appli/src/ponts/mod.rs:380-405` (`connus` sans éviction + écrase `identite`/`terrain` lors de l'extension d'un pont).
5. **11 niveaux de mipmap CPU générés pour une vignette 256 px** : `crates/appli/src/simulation/vignettes.rs:60-101`.

### Shaders & GPU (détails Windows/DX12)
6. **`atan2(0.0, 0.0)` indéterminé au nadir/zénith** : `crates/appli/src/photo/panorama.wgsl:35-38` et `crates/appli/src/dessus/photo_au_sol.wgsl:73-77` (peut renvoyer `NaN` sur certains pilotes DX12).
7. **Coût de `fs_flou` et absence de borne sur `flou.rayon`** : `crates/appli/src/dessus/teinte.wgsl:34-49` et `crates/appli/src/dessus/teinte.rs:135-145` (181 `textureLoad`/pixel à `SIGMA_LARGE = 3.5` m ; risque TDR GPU Windows si `rayon` explose).
8. **Pic VRAM à l'export UHD (`~200 Mio` simultanés)** et écrasement des uniformes d'écran sans restauration : `crates/appli/src/photo/rendu_photo.rs:607-669` ; rétention de `reserve_base` jusqu'à 256 Mio dans `crates/appli/src/photo/panorama.rs:311-338`.

### OS, IPC, simulation & robustesse
9. **Processus zombies `xdg-open` sous Linux & absence de `--`** : `crates/appli/src/enregistrer_sous.rs:68-82` (`spawn().map(|_| ())` ne récolte jamais le `Child`).
10. **Course à la fermeture de l'instance unique & chemins non-UTF-8** : `crates/appli/src/dossier/passage.rs:63-75` & `114-150` (fichier `.txt` supprimé avant `envoi.send`, perdant la demande si l'instance est en train de fermer).
11. **Simulation : tampons masqués bloquant les autres tampons & brouillons de texte désynchronisés après `Ctrl+Z`** : `crates/appli/src/simulation/calcul.rs:621-656` (manque filtre `t.visible`), `crates/appli/src/simulation/panneau_texte.rs:527-534` & `crates/appli/src/simulation/annulation.rs:175-208`.
12. **Parsing `.visura` sans limite de taille JSON/nombre de dessins** et validation incomplète (`vue.cap`, `dessin.largeur`, `effacements[*].largeur`) : `crates/appli/src/simulation/format.rs:146-265` ; échec de sérialisation masqué par `unwrap_or_default()` dans `crates/appli/src/simulation/reprise.rs:20-50`.
13. **Politiques de retry/429 incohérentes & `1u32 << z` non borné** : `crates/services/src/mvt.rs:135`, `crates/interface/src/tuiles.rs:118-183` (pas de backoff global sur 429 WMTS), `crates/services/src/nuage.rs:616-648` (pas de retry 5xx), `crates/services/src/admin.rs:123-162` (retry sur 4xx), `crates/services/src/panoramax.rs:765` (panne réseau transformée en « Séquence introuvable »), `crates/services/src/reponse.rs:11` (plafond unique 256 Mo même pour du JSON).
14. **Assainissement incomplet de clés de cache & coordonnées URL non finies** : `crates/services/src/cache.rs:45-47`, `crates/services/src/mvt.rs:369-373`, `crates/services/src/admin.rs:461-473`.
15. **Cas limites numériques mineurs** : `crates/coeur/src/sol.rs:88` (`0/0` si caméra à hauteur 0), `crates/coeur/src/verticales.rs:231` & `648`, `crates/coeur/src/largeur.rs:337` (div/0 si `angle == 0`), `crates/appli/src/profil/scene.rs:1815-1840` (`vegetation_lissee` suppose tri strict sans `NaN`), `crates/appli/src/profil/export/pdf.rs:1185-1240` (chevauchement texte au-delà de 6–7 lignes dans `dessiner_tableau_mesures`).
16. **Outils** : `tools/surveillance-windows/src/windows.rs:112` & `190-225` (retours `DebugSetProcessKillOnExit`/`ContinueDebugEvent` ignorés, `UNLOAD_DLL_DEBUG_EVENT` non traité → modules stale) ; `tools/avis-securite.py:43-47` (`querybatch` OSV non découpé par lots ≤ 1000 et `read_text()` sans `encoding="utf-8"`).

### Conformité `AGENTS.md` & frontières d'architecture
17. **Fenêtres hors garde `accueil_ouvert` / `afficher_les_fenetres_de_message`** :
    - `crates/appli/src/main.rs:2246-2250` affiche `fenetre_du_profil` (`Window::new` dans `crates/appli/src/profil/fenetre.rs:79`) sans `!self.accueil_ouvert`.
    - `crates/appli/src/main.rs:2261` affiche `Modal::new("dialogue_fiche_sig")` hors `afficher_les_fenetres_de_message` ; `self.raccourcis` ne voile pas la carte détachée (`main.rs:1998-2005`).
18. **Calculs métier purs encore dans `appli` au lieu de `coeur`/`geo`** : `crates/appli/src/mesures/mesure_hauteur.rs:234-288`, `mesure_largeur.rs:523-536`, `profil/export/medias.rs:395-485`, `simulation/calcul.rs`, `enrobe.rs`, `cadrage.rs`, `formes.rs`.
19. **Couplage résiduel Côte-d'Or / Trajecta dans les crates partagées** : `charger_noms_communes_cote_dor` (inutilisée, `"21"` en dur dans `crates/services/src/admin.rs:396-407`) et styles nommés métier Trajecta dans `crates/interface/src/theme.rs:74-92`.

---

## 5. Constats MINEURS & dette structurelle (P3)

- **CI / pre-commit** : `tools/surveillance-windows` (workspace séparé) est absent de `.github/workflows/controles.yml` et `lefthook.yml`.
- **Underflow potentiel mineur** : `avances.len() - 1` dans `crates/interface/src/ortho_plus/noms_voies.rs:271-274` si un nom ne produit aucun glyphe.
- **Shaders & rendu** : filtrage `Repeat` sur photos planes (`crates/appli/src/photo/panorama.rs:193-199`, `crates/appli/src/photo/photo.wgsl:44-53`) ; `deplacement_au_point` appelé avant les `discard` dans `crates/appli/src/dessus/dessus.wgsl:147-162` et `BindGroup` recréés à chaque `RenduDessus::rendre`.
- **Détails divers** : `rangs.dedup()` sans tri dans `crates/appli/src/simulation/retrait.rs:241` ; `chrono.rs` ne dépile qu'un `RenduGpu` par frame (`chrono.rs:341-345`) ; comparaison de chemins sensible à la casse sous Windows dans `dossier/association.rs:26` ; double `.round()` dans `crop_imm` (`profil/export/medias.rs:249-255`) ; contrôles masqués plutôt que grisés (`boite/onglet_dessus.rs:51-57`, `photo/visionneuse.rs:524-530`).
- **Gros fichiers & couplage** : `Visura` (`main.rs`, 2 453 L + `impl` dans 5 fichiers), `visionneuse.rs` (3 316 L), `mesure_hauteur.rs` (3 235 L), `profil/scene.rs` (3 078 L), `sig/mod.rs` (2 828 L), `Simulation` (`impl` dans ~14 fichiers), `DialogueFiche::afficher` (243 L) et quelques helpers dupliqués (`mipmaps`, `largeur_en_cap`, `luminance`/`mediane`).

---

## 6. Suivi des corrections

### Lot 1 — Stabilité Windows / GPU & sécurité
- [x] **C1** : Bornes métier dans `simulation/format.rs` (`Contenu::verifier`) et `coeur/src/simulation/peinture.rs` (`Chantier::aplat`) + tests.
- [x] **C2** : Gestionnaires `wgpu` `on_uncaptured_error` et `set_device_lost_callback` dans `main.rs` + affichage non bloquant via `afficher_les_fenetres_de_message`.
- [x] **C3** : Suppression de `mapped_at_creation` / `.expect(...)` dans `dessus/rendu_dessus.rs::tampon_d_indices` (`queue.write_buffer`).
- [x] **C4** : `tools/surveillance-windows/src/windows.rs` : `RaiseException` au lieu de `read_volatile(without_provenance)`, `description.ExceptionRecord = null_mut()`, suppression du `.dmp` vide sur échec et traitement de `UNLOAD_DLL_DEBUG_EVENT`.
- [x] **M1** : Helper `enregistrer_sous::dialogue_fichier` sans `set_parent` inter-threads sous Windows, appliqué à tous les appels `rfd::FileDialog` lancés via `Tache::lancer`.
- [x] **M4** : Gardes de dimensions GPU `[1, max_texture_dimension_2d]`, `saturating_sub(1)` dans `simulation/rendu.rs::passe_liee`, `.take(teinte::VOISINES_MAX)` dans `rendu_dessus.rs`, contrôle largeur/hauteur dans `simulation/export.rs`.
- [x] **M5** : Libération de `rendu_simulation` quand `simulation` passe à `None` (`rendu_photo.rs`), suivi d'identité `Arc::as_ptr` pour `Dessin::Importe` et purge des textures `Modele` inutilisées dans `rendu_panneaux.rs`.
- [x] **M6** : Complétion des tuiles de bord (`completer_tuile`) dans `photo/panorama.rs` + test.
- [x] **M7** : Clé de cache hachée (FNV-1a 128 bits, compatible `MAX_PATH`) avec protection `taille == 0` et décompression LAZ par paquets dans `services/src/nuage.rs` + tests.

### Lot 2 — Fiabilité réseau, calculs & mémoire
- [x] **M2** : `Capture::avancer` (`Etape::Demandee` + vérification `photo_id`).
- [x] **M3** : Garde `Drop` sur panique dans les fils ouvriers `interface/src/tuiles.rs` et `ortho_plus/chargement.rs`.
- [x] **M8** : Refus des réponses HTTP 200 invalides (WFS `features` absent, filaire non MVT) + retries/cadencement WFS.
- [x] **M9** : Maintenance cache disque multi-instance (verrou `.verrou`, purge `.tmp` > 10 min, garde-fou 3 Go resserré à 2 s dans `tuiles.rs`).
- [x] **M10** : Suppression du clone `level.img` dans `nonlocal.rs`, plafond `MAX_PAGES_PAR_FICHE` relevé à 100 dans `fiche_sig/pdf.rs`, borne `ALTITUDES_SOL_MAX` sur `altitudes_sol`/`altitudes_demandees` dans `sig/mod.rs`. *(Reste en suivi : streaming `LotExport` PDF, purge dessins orphelins `Simulation::importes`, cache maillages SIG.)*
- [x] **M11** : Annulation `Retraits` avant `de_l_image` + détachement du fil annulé, et `simulation_complete` exécutée hors verrou `wgpu.renderer.write()`.
- [x] **M12–M13** : Gardes d'indexation et `NaN`/div0 dans `coeur` (`route`, `pont/mod`, `pont/terrain`, `ajustement`, `ouvrages`, `triangulation`, `calage`), validation WKT stricte (`sig/csv`), bornes tuiles et arithmétique `checked_*` (`geoide`, `shapefile`) + tests.

### Lot 3 — Fluidité 60 FPS, conformité & dette
- [x] Courts-circuits `main.rs` 60 FPS (`lire_les_altitudes_du_sig`).
- [x] `atan2` WGSL (`panorama.wgsl`, `photo_au_sol.wgsl`), borne `flou.rayon` / `sigma` (`teinte.rs`, `teinte.wgsl`), clamp U sur photos planes (`photo.wgsl`) et `deplacement_au_point` différé après `discard` (`dessus.wgsl`).
- [x] `ouvrir_dossier` (récolte des enfants sous Unix + `--`), course `dossier/passage.rs` (suppression après `send`) et comparaison de chemins insensible à la casse (`dossier/association.rs`).
- [x] Gardes `accueil_ouvert` sur `fenetre_du_profil` et `avancer_les_fiches`, et voilage de la carte détachée sous `raccourcis` (`fenetre_carte.rs`).
- [x] Correctifs P2/P3 ciblés : tampons masqués (`calcul.rs`), `rangs.sort_unstable()` (`retrait.rs`), purge `brouillons` (`annulation.rs`), `avances.is_empty()` (`noms_voies.rs`), `hauteur_camera == 0` (`sol.rs`), `angle == 0` / `largeur_hd <= 0` (`largeur.rs`), file `rendus_gpu` (`chrono.rs`).
- [x] Ajout de `tools/surveillance-windows` en CI (`controles.yml`) et `lefthook.yml`, et lots `querybatch` + `encoding="utf-8"` dans `tools/avis-securite.py`.

### Lot 4 — Finitions mémoire, réseau, `.visura` et robustesse
- [x] Réseau et cache (`services` / `interface`) : plafond texte 32 Mo (`reponse.rs`), `2.0_f64.powi` et assainissement `jeu` (`mvt.rs`), confinement des clés de cache (`cache.rs`), arrêt immédiat sur 4xx et refus des coordonnées non finies (`admin.rs`), garde `taille == 0` et retries 5xx (`nuage.rs`), propagation des erreurs réseau dans `resoudre_sequence` (`panoramax.rs`), `2.0_f64.powi` et pause commune 429 (`interface/src/tuiles.rs`).
- [x] Format `.visura` et reprise : plafonds JSON/éléments et bornes `dessin.largeur` / `effacements[*].largeur` (`simulation/format.rs`), `empreinte` en `Option<String>` (`simulation/reprise.rs`).
- [x] Mémoire et caches UI : `avec_les_niveaux_jusqu_a` pour vignettes 256/512 px et borne `VIGNETTES_MAX` (`simulation/textures_panneaux.rs`, `simulation/vignettes.rs`), table d'échecs bornée (`photo/echecs.rs`), éviction LRU des vignettes photo (`photo/vignettes.rs`), éviction FIFO des fiches voisines (`photo/voisines.rs`), signalement de troncature d'attributs PDF (`sig/fiche_sig/pdf.rs`).
- [x] GPU, numérique, profil et outil Windows : restauration des uniformes après `rendre_pour_export` et garde dimension sur `rendre_vignette_pdf` (`photo/rendu_photo.rs`), garde `!det.is_finite() || det <= 1e-18` + test (`coeur/src/verticales.rs`), `vegetation_lissee` robuste au vide/`NaN` (`profil/scene.rs`), taille dynamique dans `dessiner_tableau_mesures` (`profil/export/pdf.rs`), recadrage `crop_imm` sans double `.round()` (`profil/export/medias.rs`), contrôle des retours `DebugSetProcessKillOnExit` / `ContinueDebugEvent` (`tools/surveillance-windows/src/windows.rs`).

### Lot 5 — Chantier structurel (SIG : cache des maillages & streaming PDF)
- [x] Cache des trapèzes de polygones SIG en Mercator local (`CoucheChargee::maillages`, invalidé sur `revision`, `Cadrage::vers_mercator`) dans `appli/src/sig/mod.rs` et `appli/src/carte/tuiles_vectorielles.rs` + tests.
- [x] Streaming incrémental du `LotExport` PDF via `EcrivainPdf` et un fil d'écriture dédié dans `appli/src/sig/fiche_sig/{mod,pdf}.rs` (libère les JPEG dès chaque page ajoutée ; annulation sans écriture disque) + test.

### Lot 6 — Chantier structurel (simulation : libération des dessins composés orphelins)
- [x] Purge des dessins composés (`compose.is_some()`) non référencés par les aménagements, vues, brouillons ou l'historique Annuler/Refaire (`Simulation::purger_dessins_composes_orphelins`, `Historique::tous`) dans `appli/src/simulation/annulation.rs` et `appli/src/historique.rs`, sans décaler les rangs ni retirer les imports libres de « Mes dessins » + test.

### Lot 7 — Chantier structurel (extraction de calculs purs vers `coeur` / `geo`)
- [x] Simulation : déplacement de `cadrage.rs` (`cadrer`, `RAPPORT_EXPORTE`, `Cadrage`) et du cœur pur de `enrobe.rs` (`couleur_de_l_enrobe`, `SANS_IMAGE`) dans `coeur/src/simulation/` ; `appli/src/simulation/enrobe.rs` réduit à un adaptateur minimal.
- [x] Mesures : déplacement des bornes et contraintes pures de hauteur (`SOMMET_MIN`, `SOMMET_MAX`, `PIED_MAX`, `ECART_CURSEURS`, `hauteur_permise`, `hauteur_du_pied_permise`) vers `coeur/src/hauteur.rs` (réexportées par `pub use` dans `mesure_hauteur.rs`), et de `avance_permise` vers `coeur/src/largeur.rs` (+ tests).
- [x] Géodésie : ajout de `deplacer_approx` et `demi_angle_lon` dans `geo/src/geodesie.rs` (+ test), réutilisés dans `appli/src/profil/export/medias.rs`.

### Lot 8 — Chantier structurel (tracés & formes au sol dans `coeur`, factorisation de helpers)
- [x] Factorisation dans `coeur` : ajout de `mediane_f32` (`coeur/src/mediane.rs`) et `luminance` (`coeur/src/simulation/mod.rs`), réutilisés par `enrobe.rs` et `effacement.rs` (+ test).
- [x] Tampon (`coeur/src/simulation/tampon.rs`) : helper interne `etendue_en_cap` partagé par `Trace::largeur_en_cap` et `largeur_en_cap`, et déplacement de `places_copiees` depuis `appli/src/simulation/calcul.rs` (+ tests).
- [x] Tracés & formes au sol (`coeur/src/simulation/traces.rs`) : extraction des types (`Sommet`, `Transversal`, `Largeur`, `Traces`, `FormeAuSol`), constantes (`DISTANCES_DES_LARGEURS`) et fonctions pures (`place_de_la_camera`, `etendue`, `ecart_au_bord_oppose`, `place_vue`, `stations`, `tracer`, `forme_au_sol`) depuis `appli/src/simulation/{calcul,formes}.rs`, avec réexports dans `calcul.rs` (+ tests).

### Lot 9 — Chantier structurel (séparation des tests des 4 plus gros fichiers)
- [x] `appli/src/photo/visionneuse.rs` (`3 318` → `1 505` L) : extraction de `mod tests` vers `appli/src/photo/visionneuse/tests.rs`.
- [x] `appli/src/mesures/mesure_hauteur.rs` (`3 125` → `1 535` L) : extraction de `mod tests` vers `appli/src/mesures/mesure_hauteur/tests.rs`.
- [x] `appli/src/profil/scene.rs` (`3 091` → `1 915` L) : extraction de `mod tests` vers `appli/src/profil/scene/tests.rs`.
- [x] `appli/src/sig/mod.rs` (`2 985` → `2 116` L) : extraction de `mod tests` et `pub mod essais` vers `appli/src/sig/tests.rs` et `appli/src/sig/essais.rs`.

### Lot 10 — Finitions performance & caches (P2/P3 résiduels)
- [x] `interface/src/ortho_plus/chargement.rs` : `Chargeur::demander` ne réveille les fils (`notify_all`) que lorsque la file d'attente change et contient une demande.
- [x] `appli/src/photo/lieu_photo.rs` : éviction FIFO (`VecDeque`) au plafond `LIEUX_GARDES_MAX` au lieu d'un `.clear()` complet (en préservant la photo courante) + test mis à jour.
- [x] `appli/src/dessus/{teinte,rendu_dessus}.rs` : mise en cache du `BindGroup` final de chaque voisine (clé par générations de textures de teinte et de déformation), et mise en cache de `TextureView` dans `DeformationGpu`.

### Relecture des lots 1 à 10 — corrections
- [x] **M1** (constat infondé) : `dialogue_fichier` rattache de nouveau la fenêtre à Visura sous Windows ; `rfd` ouvre lui-même ses fenêtres asynchrones sur un autre fil avec ce parent.
- [x] **M3** : une panique n'arrête plus le fil ouvrier (`interface/src/tache.rs::sans_panique`, à la place des gardes `Drop`).
- [x] **M5** : sans simulation, seules les copies et les pièces sont libérées, les pipelines restent ; l'image d'un dessin importé est suivie par référence faible, et non par adresse.
- [x] Lot 3 : `--` retiré devant le dossier à ouvrir, `xdg-open` le refuse.
- [x] Lot 4 : vignettes de panneaux de nouveau réduites (`simulation/vignettes.rs::reduite`) ; plafonds de taille et de nombre du format `.visura` retirés, ils empêchaient d'enregistrer un grand travail.
- [x] Lot 5 : PDF des fiches de nouveau écrit en une fois, pour un nombre d'objets juste ; chaque fiche est libérée dès qu'elle est dans le document.

### Suivi / dette de fond (non bloquant)
- `services/src/admin.rs::charger_noms_communes_cote_dor` généralisée en `charger_noms_communes(client, code_departement)` (Trajecta mis à jour en `45a21ee`).
- `interface/src/theme.rs` : `style_valeur_moyenne` et `style_route` conservés volontairement (utilisés aussi par Trajecta).
- `appli/src/fenetre/cadence.rs` : `thread::sleep` conservé volontairement pour la limite facultative 30 i/s.
- Tous les lots de la revue (1 à 10) sont livrés ; `visionneuse.rs` et `mesure_hauteur.rs` sont désormais ~1 500 L, et `profil/scene.rs` et `sig/mod.rs` ~2 000 L.
