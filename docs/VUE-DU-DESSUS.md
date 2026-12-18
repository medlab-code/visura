<!-- SPDX-FileCopyrightText: 2026 Cédric COCHART -->
<!-- SPDX-License-Identifier: GPL-2.0-or-later -->

# Vue du dessus : conception du portage

Priorité 3 de l'auteur (`docs/FEUILLE-DE-ROUTE.md`). Le site fait foi pour le comportement : `~/claude/web-measures`,
`docs/BIRDEYE.md` (principe, recalages, constantes) et `src/dessus*.js`. Ce document dit comment Visura le reprend :
découpage en lots, organisation du code, puis le détail du lot en cours.

## 1. Lots (découpage validé le 18/12/2026)

| Lot | Résultat | Contenu |
|---|---|---|
| D1 | Une photo vue du dessus, posée sur la carte, véhicule visible | Pose, terrain LiDAR HD, profils de campagne, rendu wgpu, couche de la carte, onglet de réglages |
| D2 | Mesurer et régler | Outils « Longueur » et « Surface » de la carte (avec ou sans la vue), incertitude, réglettes de tangage et de roulis retenues par séquence |
| D3 | Véhicule masqué | Contour du véhicule (relevés, puis lecture sur la séquence), photos précédente et suivante, choix de la photo la plus sûre, fondu des teintes |
| D4 | Raccords et recalages | Corrélations (`rustfft`), ajustement à six paramètres, champ de déformation, tangage lu sur les raccords, hauteur lue entre photos, calage silencieux pour la largeur |
| D5 | Compléments | Tangage lu sur les lignes, calage automatique sur l'orthophoto, export GeoTIFF ; ponts BD TOPO avec l'étape 5 ; calage manuel reporté |

## 2. Organisation du code

- `coeur::dessus` : calcul pur, sans réseau ni affichage, testé sur des scènes de synthèse. Un fichier par rôle :
  `pose` (hauteur et inclinaison retenues), `terrain` (grille, lissage, plan de la route sous le véhicule), `projection`
  (point du sol → pixel du panorama), `cadre` (emprise et orientation de l'image), `profils` (profils de campagne).
  D3 et D4 ajouteront `contour`, `raccords`, `incertitude`.
- `appli` : `vue_dessus.rs` (état, tâches de fond, cache), `rendu_dessus.rs` et `dessus.wgsl` (rendu wgpu hors écran),
  le dessin sur la carte dans `carte.rs`, l'onglet dans `boite_infos.rs`. Aucun calcul dans ces fichiers.
- `services` : lecture des fournisseurs de la fiche STAC (ajout compatible, pour Trajecta aussi).

Principes d'efficacité :

- une vue se rend **une fois par changement** (photo, pose, terrain, réglage, arrivée de tuiles HD), jamais à chaque
  image ; la texture reste sur la carte graphique et egui la dessine directement (texture native) ;
- **aucun téléchargement de photo en plus** en D1 : la vue lit les textures de la visionneuse (base SD et tuiles HD
  déjà chargées) ; elle s'affiche tout de suite avec la base, puis se précise à l'arrivée des tuiles ;
- **image alignée sur la route** : 16 × 30 m au lieu de 30 × 30 m, la découpe à ±8 m de l'axe est le bord de l'image ;
- terrain lu en **une requête par photo**, en tâche de fond, gardé pour les 8 dernières photos (comme le site).

## 3. Lot D1 : une photo vue du dessus

### 3.1 Comportement

- Bouton « Vue du dessus » dans la barre de la photo (interrupteur), grisé si la photo n'est pas à 360° ou n'a pas de
  cap. Allumé : la vue est posée sur la carte à la place exacte du sol, la carte est centrée sur la photo au zoom où les
  30 m de la vue tiennent dans la carte, et la boîte s'ouvre sur l'onglet « Vue du dessus ». Elle suit la photo
  affichée. Éteint : rien n'est calculé.
- La vue lance aussi la préparation de la photo (`Preparations::preparer` : verticales, sol, position vérifiée) ; elle
  est refaite à l'arrivée de chaque résultat.
- Image découpée à ±8 m de l'axe de la route, ±15 m le long ; au-delà de 10 m de la caméra, grisée et à demi
  transparente ; rien au-delà de 15 m. Véhicule visible (photo seule).
- Onglet « Vue du dessus » de la boîte :
  - cases « Sol plat » (cochée et grisée quand « Sur un pont » est coché), « Image complète » (±15 m dans les deux sens,
    sans la découpe à ±8 m), « Haute résolution » (grisée si la carte graphique n'accepte pas 4 096 px) ;
  - lignes d'information : terrain (« LiDAR HD lissé », « Sol supposé plat : … » avec la raison, « lecture… »), relief
    (raisons du diagnostic déjà lu par la préparation), hauteur de caméra et son origine, inclinaison (tangage,
    roulis, origine, incertitude).
  - Rien n'est retenu d'une session à l'autre en D1.

### 3.2 Pose de la caméra (`coeur::dessus::pose`)

**Hauteur**, dans cet ordre (site : `BIRDEYE.md` § 4.2, `camera_of`) :

1. profil de campagne de la photo (`height`, `height_sigma`) ;
2. médiane des hauteurs vérifiées (altitude RTK moins sol, `precision::Resultat::hauteur_camera`) des photos de la
   séquence déjà préparées, dès 3 photos ;
3. hauteur vérifiée de la photo ;
4. `au_sol::HAUTEUR_CAMERA_SUPPOSEE` (2,0 m).

L'écart RTK − sol n'est qu'une borne (dérive de ±10 à 15 cm dans la journée, #88) : il ne passe jamais devant le profil.

**Inclinaison**, dans cet ordre (site : § 4.1 ; différent de `Calage::inclinaison`, qui sert aux mesures) :

1. verticales acceptées (`SourceInclinaison::Verticales`) ;
2. verticales à seuil élargi (jusqu'à ±0,5°, permises pour la vue seulement) ;
3. la route : plan ajusté sur le terrain lissé sous la caméra, ±2,5 m en long et ±1,5 m en travers au pas de 0,5 m
   (`groundSlopes`, 77 points) ; tangage = pente entière + tangage du profil ; roulis = 100 % du dévers + roulis du
   profil. Même forme que `groundUp`, pente et dévers en m/m (montée devant, montée vers la droite) :
   `avant = atan(pente + tan(tangage))`, `droite = atan(dévers − tan(roulis du véhicule))`, puis
   `inclinaison::verticale_depuis_composantes`.
   Incertitude : `calage::NON_CALEE` combinée (quadrature) aux incertitudes du profil, comme le site ;
4. sans LiDAR HD (sol plat, pont) : le profil seul, sinon la caméra de niveau, incertitude `NON_CALEE`.

**Convention du roulis** : le site et les profils comptent le roulis positif quand le véhicule penche à droite ; le
cœur compte la composante `droite` de la verticale vraie, qui penche alors à gauche. La conversion se fait à un seul
endroit, à la lecture du profil (`roulis du véhicule` → `−roulis`), avec un test.

**Sol plat** (plan horizontal à la hauteur de caméra) quand : la case « Sol plat » est cochée, « Sur un pont » est
coché, ou le terrain lu n'est pas entièrement du LiDAR HD (`SourceAltimetrie::RgeAlti` ou point manquant). La raison
est donnée dans l'onglet.

### 3.3 Terrain (`coeur::dessus::terrain`, lecture dans `appli::vue_dessus`)

- Grille de 51 × 51 points au pas de 1 m (±25 m), alignée est-nord, centrée sur la photo ; une seule requête
  (`altimetrie::altitudes_sol` avec un seul groupe), comme le site (`fetchGrid`) : la portée de ±25 m servira au tangage
  lu sur les lignes (D5) sans nouvelle requête. À vérifier : que le POST de 2 601 points passe en une fois.
- La vue utilise la grille de 31 × 31 points (±15 m) extraite au centre, lissée à part.
- Deux lissages (`smoothTerrain`, écarts au plan moyen lissés par une gaussienne dans le sens du cap) :
  - pour le maillage : 2 m le long, 0,5 m en travers (bombement et caniveaux gardés) ;
  - pour le plan sous le véhicule et le niveau de la caméra : 2 m dans les deux sens (`levelOf`).
- Niveau de la route sous la caméra : moyenne du terrain lissé à 2 m sur ±2,5 × ±1,5 m (`groundLevel`) ; la caméra
  est à ce niveau plus la hauteur.
- **Écart voulu avec le site** : le site place la caméra par rapport au centre de la grille lissée à 2 m, mais le
  maillage par rapport au centre de la grille lissée à 2 × 0,5 m. Sur une route bombée, les deux centres diffèrent de
  1 à 2 cm, soit 0,5 à 1 % d'échelle. Visura travaille en altitudes absolues : le maillage et la caméra ont la même
  référence.

### 3.4 Projection (`coeur::dessus::projection`)

- Matrice 3 × 3 qui envoie une direction vraie (est, nord, haut) dans le repère de la photo de `photo.wgsl` (x à
  droite, y en haut, z devant le centre de l'image) : inclinaison (rotation de `inclinaison::incliner`) puis cap.
- `pixel(point du sol)` : direction depuis la caméra, puis coordonnées équirectangulaires normalisées, comme
  `couleur_equirectangulaire`. Le shader reçoit la même matrice : une seule formule, vérifiée par les tests.

### 3.5 Cadre de l'image (`coeur::dessus::cadre`)

- Axe de la route : direction de la photo précédente vers la suivante si leurs positions sont dans la fiche et
  distantes d'au moins 1 m (`roadAxis`), sinon le cap.
- Emprise : ±15 m le long, ±8 m en travers (±15 m avec « Image complète »).
- Taille : 2 048 px pour 30 m (environ 1,5 cm par pixel), 4 096 px en « Haute résolution » ; arrondie au pixel.
- Les quatre coins en longitude et latitude (`repere::vers_geographique`) pour la carte.

### 3.6 Rendu (`appli::rendu_dessus`, `dessus.wgsl`)

- Textures de la photo partagées avec la visionneuse : la lecture du panorama (base, tuiles, table des tuiles, grille)
  passe dans un groupe de liaison à part (`panorama.wgsl`), commun aux deux shaders ; le groupe de `RenduPhoto` sert tel
  quel au rendu de la vue. Une seule fonction `couleur_equirectangulaire`.
- Maillage de 31 × 31 sommets (altitudes absolues moins une référence), ou 2 × 2 sommets en sol plat. Le vertex shader
  place chaque sommet dans le cadre (le long, en travers) ; le fragment shader calcule le rayon depuis la caméra,
  le tourne par la matrice, lit la couleur.
- Pas de mipmaps dans les textures de la visionneuse : suréchantillonnage de 4 × 4 points par pixel (constante, valeur
  de départ à ajuster à l'essai), acceptable puisque le rendu n'a lieu qu'à chaque changement.
- Grisé : `far = smoothstep(10, 15, distance)`, couleur mêlée de son gris (0,30 R + 0,59 G + 0,11 B), opacité
  `1 − 0,5 far` ; rejet au-delà de 15 m. Couleurs prémultipliées par l'opacité (convention d'egui), à vérifier.
- Cible `Rgba8Unorm` (rendu, liaison, copie), enregistrée une fois auprès d'egui (`register_native_texture`), mise à
  jour si sa taille change. Vérifier que les couleurs sont celles de la visionneuse (pas de double conversion sRGB).
- Le rendu se fait dans `update`, avec le périphérique et la file d'eframe ; refait seulement si la clé du rendu
  change (photo, pose, terrain, réglages, nombre de tuiles HD chargées), au plus toutes les 250 ms pendant l'arrivée
  des tuiles.
- Tuiles du sol : la vue demande au téléchargeur les tuiles HD de la moitié basse du panorama sous −7° (sol à 15 m vu
  d'une caméra à 2 m), toutes les colonnes. Ce n'est pas un préchargement : la vue en a besoin. Débit limité comme les
  autres téléchargements.

### 3.7 Carte

- Dans la fermeture de `Map::show` de `carte.rs` : un `egui::Mesh` texturé à quatre sommets, projetés par le
  `Projector` ; au-dessus du filaire et des contours, sous la position de la photo et les mesures. Sur 30 m, un
  quadrilatère suffit (écart à la projection Web Mercator exacte bien inférieur au millimètre).
- Zoom : vérifier que la carte va jusqu'à environ 1 cm par pixel (zoom 23 à 24) ; sinon relever la limite.

### 3.8 Profils de campagne (`coeur::dessus::profils`)

- Copie de `donnees/profils-campagnes.json` du site, datée, lue à la compilation (`include_str!`, `serde_json`) ; seuls
  les champs utiles sont lus (`id`, `label`, `producer`, `sequences`, `first`, `end`, `height`, `height_sigma`, `roll`,
  `roll_sigma`, `pitch`, `pitch_sigma`, `outline`).
- Choix (`profile_of`, `py/web_profils.py:99`) : d'abord un profil qui liste la séquence et dont le producteur est un
  fournisseur de la photo ; sinon le premier profil sans liste de séquences, au bon producteur, dont la période
  `[first, end[` contient la date de prise de vue (10 premiers caractères de `datetime`).
- `services::panoramax::Photo` gagne la liste des identifiants des fournisseurs (`providers` de la fiche STAC, à la
  racine ou dans `properties`).
- Les mesures de la visionneuse n'utilisent pas encore les profils (rang 6 du site) : à décider plus tard.

### 3.9 Tests

- `coeur` :
  - la projection rend la même direction que `inclinaison::incliner` et le cap, pour des caméras penchées ;
  - aller-retour point du sol → pixel → rayon → sol, à 1 mm près, sur un sol en dévers (scène de
    `tests/essai-dessus.html` du site) ;
  - le lissage garde un plan exactement ; plan sous le véhicule et niveau sur un plan connu ;
  - signes : route qui monte vers la droite → verticale penchée à droite ; profil à +1° (véhicule penché à droite) →
    composante `droite` de −1° ;
  - ordres de la hauteur et de l'inclinaison ; choix du profil (séquence listée, période, producteur inconnu) ;
  - cadre : coins, axe par les voisines et par le cap, tailles en pixels.
- `appli` : rendu hors écran d'un panorama synthétique à bandes de couleur (comme les tests de `rendu_photo.rs`) :
  couleur attendue en quelques points du sol, transparence au-delà de 15 m, grisé au-delà de 10 m.
- Essai de l'auteur : deux ou trois photos de référence comparées au site.

### 3.10 Hors D1

Réglettes, mesures, zone mesurable (D2) ; voisines, véhicule masqué, contour (D3) ; raccords, tangage et hauteur lus
(D4) ; tangage sur les lignes, orthophoto, GeoTIFF (D5) ; emprise des ponts et sol plat près d'un pont par la BD TOPO
(étape 5 : en attendant, la case « Sur un pont »).

## 4. Constantes reprises du site

| Constante | Valeur | Source dans le site |
|---|---|---|
| Portée de la vue | 15 m | `REACH`, `src/dessus.js:23` |
| Pas de la grille | 1 m | `STEP`, `src/dessus.js:25` |
| Portée de la lecture | 25 m (51 × 51 points) | `fetchGrid`, `docs/BIRDEYE.md` § 2 |
| Lissage du maillage | 2 m le long, 0,5 m en travers | `TERRAIN_SMOOTH`, `TERRAIN_SMOOTH_ACROSS`, `src/dessus-terrain.js` |
| Plan sous le véhicule | ±2,5 m × ±1,5 m, pas de 0,5 m | `groundSlopes`, `groundLevel`, `src/dessus-terrain.js` |
| Part du dévers en roulis | 100 % | `ROLL_SHARE`, `py/web_pose.py` (mesure du 10/12/2026) |
| Grisé | au-delà de 10 m | `SURE`, `src/dessus-webgl.js:11` |
| Bande gardée | ±8 m en travers | `BEST.wide`, `src/dessus-webgl.js:13` |
| Résolution | 2 048 px pour 30 m, 4 096 en haute résolution | `docs/BIRDEYE.md` § 2 |
| Cache du terrain | 8 photos | `readGrid`, `src/dessus.js` |
