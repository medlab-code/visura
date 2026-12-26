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
| D5 | Compléments | Export GeoTIFF ; étude du 18/12/2026 (§ 3sexies) : tangage lu sur les lignes et calage du site sur l'orthophoto déconseillés ; ponts BD TOPO avec l'étape 5 ; calage manuel reporté |

## 2. Organisation du code

- `coeur::dessus` : calcul pur, sans réseau ni affichage, testé sur des scènes de synthèse. Un fichier par rôle :
  `pose` (hauteur et inclinaison retenues), `terrain` (grille, lissage, plan de la route sous le véhicule), `projection`
  (point du sol → pixel du panorama), `cadre` (emprise et orientation de l'image), `profils` (profils de campagne).
  Le véhicule masqué (D3) ajoute `contour`, `source`, `voisine`, `tuiles` ; D4 ajoute `raccords` (dossier : un fichier par rôle).
- `appli`, dossier `dessus/` : `vue_dessus.rs` (état, tâches de fond, cache), `voisines_dessus.rs` (précédente et suivante du véhicule
  masqué), `panorama.rs` (dans `photo/` : textures et table d'un panorama, une par photo dessinée), `rendu_dessus.rs` et `dessus.wgsl`
  (rendu wgpu hors écran), `rendu_masque.rs` et `masque.wgsl` (véhicule masqué dans la visionneuse), `photo_au_sol.rs` et
  `photo_au_sol.wgsl` (ce que ces deux rendus partagent), le dessin sur la carte dans `carte.rs`, l'onglet dans `boite_infos.rs`. Aucun calcul dans
  ces fichiers.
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
3. la route : plan ajusté sur le terrain lu sous la caméra, ±2,5 m en long et ±1,25 m en travers au pas de 0,5 m
   (`groundSlopes`, 66 points, § 3.3) ; tangage = pente entière + tangage du profil ; roulis = 100 % du dévers + roulis du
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
- Maillage lissé (`smoothTerrain`, écarts au plan de la route lissés par une gaussienne dans le sens du cap) : 2 m le long,
  0,5 m en travers (bombement et caniveaux gardés).
- Plan sous le véhicule et niveau de la caméra : sur la grille lue, **sans lissage**, ±2,5 × ±1,25 m (écart voulu avec le site,
  qui lisse à 2 m dans les deux sens, `levelOf` et `groundLevel`, sur ±1,5 m : voir l'étude plus bas) ; la caméra
  est à ce niveau plus la hauteur.
- **Ce qui borde la route est écarté** (falaise, mur, fossé ; écart voulu avec le site, 23/12/2026) : un point trop loin du
  plan ne compte pas dans le plan sous le véhicule, ajusté en 6 passes (limite de 0,6 m, 0,3 m, puis 5 cm) ; dans le lissage, un voisin compte en entier jusqu'à
  la moitié de la limite, puis de moins en moins, et plus du tout au-delà de 0,3 m plus 0,15 m par mètre de distance. Les
  écarts se comptent au plan de la route sous la caméra, non au plan moyen de la grille, qui penche avec une falaise.
  Cause : à Orches (D17I, photo `7a0cd04b-65be-46a3-8f64-20fddeb7d149`), un mur de 8 à 17 m se dresse à 2 à 5 m de la caméra ;
  le lissage de 2 m donnait un dévers de 40 % (roulis de −21,6° annoncé à 1° près), et le calage échouait.
  Essai avec les images SD, calages retenus et écart au bord avant calage (médiane ; moyenne) :

  | Photos | Ancien terrain | Nouveau terrain |
  |---|---|---|
  | Orches, 13 photos de suite | 1 ; 34,1 cm ; 31,5 cm | 8 ; 9,4 cm ; 9,6 cm |
  | D30 au nord de Renève, 26 photos | 20 ; 5,4 cm ; 7,9 cm | 19 ; 5,3 cm ; 7,2 cm |

  Les limites sont choisies et jugées sur les mêmes photos. Essai fait avant celui du plan sans lissage, qui suit.
- **Plan sous le véhicule contre le nuage LiDAR HD** (23/12/2026) : plan robuste ajusté sur les points sol du nuage, ±2,5 m en long,
  ±1 m en travers. 77 photos : Orches 13, D30 26, A38 7, et 31 de huit autres lieux de Côte-d'Or, ajoutées pour l'étude. Écart
  quadratique moyen du plan de Visura au nuage :

  | Plan | Dévers, toutes | Niveau, toutes | Dévers, huit autres lieux | Niveau, huit autres lieux |
  |---|---|---|---|---|
  | lissé à 2 m, ±1,5 m, limite 0,3 m (ancien) | 2,30 points | 3,5 cm | 2,05 points | 4,4 cm |
  | sans lissage, ±1 m, limite 5 cm | 0,68 point | 1,2 cm | 0,80 point | 1,5 cm |
  | sans lissage, ±1,25 m, limite 5 cm (retenu) | 0,75 point | 1,2 cm | 0,79 point | 1,5 cm |

  Le lissage en travers mélangeait la chaussée et ses bords. Choix du lissage, de la longueur, de la largeur et de la limite par
  balayage, un lieu exclu à la fois : l'absence de lissage l'emporte presque toujours, les autres réglages forment un plateau.
  Calages (images SD) : 8 échecs avec l'ancien plan, 9 avec ±1 m, 5 avec ±1,25 m, d'où ce choix ; l'écart au bord avant calage ne
  change pas de façon sensible (−0,1 cm, intervalle à 95 % de −0,8 à +0,6 cm). Les calages comparent les photos entre elles : ils
  voient mal un dévers faux de la même façon sous les trois. Le modèle de terrain et le nuage viennent du même LiDAR : cette étude contrôle
  le traitement, pas l'altitude absolue.
- **Dévers invraisemblable** (plus de 12 %, choix de Visura) : l'incertitude du roulis tiré de la route devient ce dévers
  entier, et le bilan de l'onglet le dit.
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

### 3.6 Rendu (`appli::dessus::rendu_dessus`, `dessus.wgsl`)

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
- Véhicule masqué (D3b) et teinte des voisines (D3c) : voir § 3quater. Sans voisine, le contour est ignoré et l'image est celle d'une photo seule.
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

## 3bis. Lot D2 : mesurer et régler

Plan validé par l'auteur le 18/12/2026 :

- outils « Longueur » et « Surface » dans une barre en haut à gauche de la carte ; tant qu'un outil est actif, un clic
  pose un point ; Échap ou clic droit abandonne le tracé ;
- les mesures de la carte vont dans l'onglet « Mesures » ;
- l'incertitude est calculée avec la pose au moment de la mesure ;
- réglettes de tangage et de roulis dans l'onglet « Vue du dessus », retenues par séquence.

**D2a (calcul, sans interface)** :

- `incertitude` : `incertitude` (écart-type d'une distance au sol : inclinaison sur deux axes, hauteur, écart du sol
  corrélé à courte distance), `erreur_de_mesure` (une seule photo ; penchement en virage ajouté à l'inclinaison quand
  elle vient de la route ou d'un tablier plan ; `None` hors de la vue : au-delà de 15 m ou hors du cadre),
  `erreur_affichee` (deux écarts-types, § 3ter), `acceleration_laterale` (trois positions et instants).
  Les mesures sur deux photos viendront avec D3 et D4 ; le véhicule masqué, avec D3.
- `surface` : `longueur`, `aire`, `perimetre` sur le plan local du premier sommet, comme le site.
- `pose` : `PoseDessus` gagne `hauteur_sigma`, `sigma_sol` et son origine ; l'incertitude de la route devient
  `SIGMA_ROUTE` (§ 3ter), `DECK_SIGMA` sur un tablier plan (case « Sol
  plat » ou pont) ; sans LiDAR HD, `NON_CALEE` reste le plancher. `Connu` gagne `reglage` (`Reglage` : tangage
  qui remplace celui du profil, roulis qui s'ajoute au roulis du profil et au dévers, bornés à ±3°, pas de 0,05°) ;
  `part_du_devers` donne la ligne « Part du dévers ».
- Écart au site : la hauteur d'une photo vérifiée vaut `RTK_SIGMA` (le site prend
  l'écart des mesures de la photo, `spread`, qui passe sous 0,1 m).

**D2b (interface, 18/12/2026)** :

- `mesure_carte` (état et logique, sans dessin), `barre_outils_carte` (boutons « Longueur » et « Surface » dans la
  barre flottante de la carte), `dessin_mesures_carte` (style du site, demandé par l'auteur :
  trait rouge, croix jaunes, étiquette sombre sans l'incertitude, tracé en cours en tirets, liseré jaune autour de la
  carte), `reglage_dessus`
  (réglages par séquence et pas de la molette). Une mesure garde ses points, son résultat figé au dernier clic et la photo
  de la vue qui a donné l'incertitude (aucune photo si la vue est éteinte ou si un bout est hors de la vue : « sur le
  fond de carte »). L'accélération latérale n'utilise que les fiches déjà en mémoire (photo affichée, voisines préparées,
  fiches de recherche) : sinon 0, aucune requête.
- Les mesures de la carte sont tenues par `Mesures` avec les hauteurs : elles s'annulent, se refont et s'effacent ensemble
  (« Tout effacer » reste actif s'il n'y a qu'elles) ; le titre « Mesures n » les compte.
- Réglettes retenues par séquence dans le stockage d'eframe (clé `corrections_dessus`, 200 séquences au plus, la plus
  anciennement réglée oubliée d'abord) ; sans séquence, par photo pour la session. Depuis le 19/12/2026, elles ajoutent une
  correction (0° au départ) à l'inclinaison trouvée, d'où qu'elle vienne : verticales, route ou raccords ; jamais grisées. Avant,
  le tangage réglé remplaçait celui du profil, comme sur le site. Sur un axe réglé, l'écart-type est au moins celui de la route
  (`PoseDessus::reglee`). Molette : un pas par cran (molette à crans seulement, pas le pavé tactile).
- Échap abandonne le tracé, puis éteint l'outil ; il est consommé avant la visionneuse (plein écran) et ne vaut pas en
  plein écran ni pendant une saisie de texte.

## 3ter. Révision de l'incertitude (18/12/2026)

Le modèle du site compte 1° d'incertitude sur les deux axes de l'inclinaison, puis ne descend pas sous 5 % de la
longueur. Il a été comparé aux mesures de référence du site. Écarts-types relatifs, inclinaison par la route :

| Cas | Observé | 1° et 1° (site, sans plancher) | 0,5° et 1° |
|---|---|---|---|
| Flèches de rabattement, 6,00 m (29 mesures) | 3,0 % | 9,5 % | 5,3 % |
| Largeur A38, en face de la caméra | 4,0 % | 3,1 % | 3,0 % |
| Largeur A38, à 4-6 m | 2,8 % | 5,7 % | 3,7 % |
| Largeur A38, à 6-10 m | 3,6 % | 8,5 % | 4,6 % |
| Tirets de 3 m, A38, à 4-14 m | 10,4 % | 19,6 % | 9,6 % |
| Bandes de 0,50 m (17 passages) | 7,4 % | 7,0 % | 6,3 % |

Sources : `docs/calculs/06-vue-du-dessus.md` et `docs/BIRDEYE.md` § 4.2 du site. Une médiane des écarts absolus est
divisée par 0,6745 pour donner un écart-type (hypothèse gaussienne).

Décisions de l'auteur :

- route, tangage de fixation connu (profil ou réglette) : **0,5° en tangage, 1° en roulis**, autour des axes du véhicule ;
  le penchement en virage ne s'ajoute qu'au roulis ;
- **plus de plancher de 5 %** : il masquait le gain apporté par les verticales ;
- **précision du clic** : un pixel d'image par bout, hypothèse à vérifier en mesurant dix fois la même bande ;
- hauteur du profil : 4 cm gardés (ticket #72 du site : ±4 cm sur 13 passages piétons) ;
- **affichage à deux écarts-types**, avec l'infobulle « environ 95 % des cas ».

Limites : les valeurs par photo n'ont pas été gardées, les positions dans la vue sont donc supposées (hauteur 2 m) ; les
flèches ont aussi servi à régler le tangage des profils ; les mesures de l'A38 datent d'avant ces profils ; les bandes ont
quelques grands écarts (13 % au 95ᵉ centile) que deux écarts-types ne couvrent pas tous. À valider par des mesures faites
dans Visura avec l'outil « Longueur ».

## 3quater. Lot D3 : véhicule masqué (validé le 18/12/2026)

Site : `docs/BIRDEYE.md` § 3 (recomposition de trois photos, fondu), `src/dessus-webgl.js`, `src/dessus-terrain.js`.

**Comportement** : case « Véhicule masqué » dans l'onglet « Vue du dessus », éteinte au départ comme sur le site. Allumée,
le sol caché par le véhicule vient des photos précédente et suivante ; hors du contour, la photo affichée n'est pas
retouchée. Sol caché sur les trois photos : le véhicule reste visible, pas de trou.

**Contour** (`coeur::dessus::contour`) : les deux relevés du site (128 élévations, marge de 1,5° comprise), plus une
marge de montage (`MARGE_MONTAGE`, 2,5°) et un plancher latéral (`PLANCHER_LATERAL`, −39,5° pour couvrir les
chaussures du 16/06/2025 sous la sangle de la Clio : `9bd70855-a04d-4c3a-99aa-b82db5126f15`) ajoutés le 20/12/2026
après vérification sur `7a0cd04b-65be-46a3-8f64-20fddeb7d149` (Captur bleu) et `d721e62b-1b17-44c6-94c1-ddf090804d6c`
(Captur bicolore) ; choisis par le champ
`outline` du profil ; photo du CD21 sans profil : les deux relevés réunis ; autre producteur : ellipse au sol de
±5,8 × ±2,9 m. Dans `dessus.wgsl`, les sous-échantillons du suréchantillonnage 4 × 4 qui tombent dans le véhicule sont
écartés (hors dernier recours) et une voisine décalée par D4c dans sa propre carrosserie est rejetée. **Écart proposé** : ne pas reprendre la lecture du contour sur la séquence (12 photos SD et une liste de
500 fiches par séquence). Les 44 profils ont tous un contour relevé, et le contrôle du 04/12/2026 du site ne trouve pas de
différence entre séquences d'un même véhicule au-delà du bruit du relevé.

**Choix de la photo** (`coeur::dessus::source`, `sourceOf` du site) : sous le contour, la voisine qui voit le point avec
l'erreur attendue `(H² + d²) / H` la plus faible, comptée trois fois dans l'ellipse de son propre véhicule (ombre, reflets).
Voisines à plus de 15 m : écartées. La même règle sert au rendu et à l'incertitude.

**Pose des voisines** : hauteur de la photo affichée (même caméra), inclinaison par la route sous la voisine, lue dans la
grille de ±25 m déjà en mémoire. **Écart proposé** : si l'inclinaison de la photo affichée vient des verticales, son écart à
la route est reporté aux voisines. Le site mêle les verticales de chaque photo, qui diffèrent jusqu'à 1,6° entre voisines
(BIRDEYE § 4.1) : à 7 m, 1° déplace le sol de 46 cm en long.

**Téléchargements** : les images SD des deux voisines sont déjà en mémoire (`Voisines`) ; la vue s'affiche avec elles, sans
requête. La HD est ensuite demandée pour les seules tuiles qui montrent le sol caché. Calcul sur sol plat, en ligne droite,
avec les contours relevés :

| Pas entre photos | Sol caché vu par une voisine | Tuiles HD, les deux voisines (grille 16 × 8) | (grille 8 × 4) |
|---|---|---|---|
| 4 m | 94 à 100 % | 16 à 18 | 6 à 7 |
| 5 m | 100 % | 13 à 16 | 4 |
| 7 m | 100 % | 9 à 14 | 4 |
| 10 m | 100 % | 4 | 4 |

Le site en demande 128 (16 × 8) ou 32 (8 × 4). Les demandes partent après celles de la photo affichée, par le même
téléchargeur (4 fils), et sont abandonnées si la photo change. Finesse le long de la route à la distance médiane, au pas de
5 m : environ 8 cm en SD de 2 048 px, 1,3 cm en HD de 12 288 px. À 3 m de pas, 17 à 27 % du sol caché n'est vu par personne.

**Rendu** : une passe par photo avec le même shader et un tampon de profondeur, la photo affichée d'abord. Mémoire graphique :
environ 30 Mo par voisine en grille de 720 px (base SD et 10 tuiles au plus).

**Teinte** (D3c, faite) : comme le site, la luminosité lente de la voisine est amenée à celle de la photo affichée, l'écart
étant lu autour du véhicule et étendu dessous (jusqu'à 3,5 m). **Écart voulu** (23/12/2026) : l'écart est un rapport
de couleurs, mesuré case par case avant tout flou, pour que l'accotement ne bave pas sur la chaussée (§ D3c). **Écart proposé** : tout sur la carte graphique,
l'écart appliqué dans la passe de la voisine ; ni relecture ni passe de mélange.

**Incertitude** : deux bouts sur la même photo, formule actuelle avec sa pose ; sur deux photos, quadrature des deux erreurs
et de la position relative (0,05 m si la position est vérifiée, 0,3 m sinon : `relative_sigma`).

**Limite jusqu'à D4** : sans recalage, les lignes font une marche au bord du contour. Le site mesurait 10,8 cm en médiane sur
route et 17,6 cm en agglomération avant recalage, 2,9 et 3,9 cm après (BIRDEYE § 4.3).

**Sous-lots** : D3a, calcul (`contour`, `source`, poses, tuiles utiles, incertitude) ; D3b, chargement, rendu et case ;
D3c, teinte (faite).

**D3a (calcul, sans interface, 18/12/2026)** : `contour` (relevés copiés par script depuis le site, `Contour::choisir` par
fournisseur CD21 et champ `outline` du profil, `cache` dans le repère de la photo, penchée comprise, tableau de 128 valeurs
pour le shader), `source` (`PhotoDessus`, `choisir_source`, `voisine_utilisable` ; l'erreur attendue prend le plus grand des
deux écarts-types d'inclinaison), `voisine` (`poser_voisine` : hauteur de la photo affichée, route sous la voisine par
`TerrainDessus::route_en` sur la grille de ±25 m lue, sans lissage, montage reporté depuis les verticales ; son incertitude est la
quadrature de `SIGMA_ROUTE` et de celle des verticales), `tuiles` (`tuiles_utiles`, pas de 0,10 m, tuiles touchées à ±1 pas),
`incertitude` (`erreur_de_mesure_composee` et `erreur_affichee_composee` ; l'erreur d'un bout sur deux photos pondère les
écarts-types de tangage et de roulis par la direction du point, ce qui redonne `single` du site à écarts égaux ; aucun
recalage avant D4). Écart au site : un profil du CD21 au contour inconnu prend les deux relevés réunis, sans passer par la
hauteur de la monture. Mesure : 5 m de pas, grille 16 × 8, sol plat, ligne droite, Clio puis Captur : 6 et 7, 8 et 8
tuiles (comme l'étude de référence, pas de 0,05 m, marge comprise), en 7 ms en `--release`.

**D3b (chargement, rendu et case, 18/12/2026)** :

- `panorama` : ce qui appartenait à `RenduPhoto` pour un panorama (base, tuiles, grille, table, groupe 0, envois) devient
  `Panorama` ; la visionneuse en a un, la vue du dessus un par voisine. Comportement de la visionneuse inchangé (mêmes
  essais).
- `voisines_dessus` : par côté (précédente, suivante) : identifiant, fiche et SD prises dans `Voisines` (aucune requête
  nouvelle pour les SD), pose (`poser_voisine`, `TerrainDessus::route_en`), position, contour (`Contour::choisir` de sa
  fiche et de son profil), table des couches (12 au plus, choix de Visura), file d'envois, échecs, tuiles utiles
  (`tuiles_utiles`, recalculées seulement si poses, cadre, terrain ou voisines changent). Voisine écartée sans cap, pas à
  360° ou à plus de 15 m. Reprise de zéro quand la photo affichée change (même si une voisine est la même) : sa position
  est relative à la photo affichée et ses textures ne montrent rien de l'ancienne.
- Téléchargement : `Contenu::TuileVoisine(côté, colonne, ligne)`, même téléchargeur et même génération que la photo
  affichée (abandon au changement de photo) ; une seule liste par image, celles de la photo d'abord, celles des voisines
  ensuite, une fois la SD reçue. `hd_manquante` et `sol_complet` ne comptent que les demandes de la photo. Un échec n'est
  pas retenté : la SD reste. `tuiles_utiles` prend une grille de tuiles par voisine.
- Rendu : une passe, tampon `Depth32Float`, un dessin par photo (même shader et même maillage, un uniforme et un groupe 1
  par photo), la photo affichée d'abord ; comparaison « plus petit gagne », effacement à 1. Photo affichée : 0, sauf sous
  son contour, 0,9 (dernier recours). Voisine : rejetée si son contour cache le point ou s'il est à plus de 15 m de sa
  caméra ; sinon `0,01 + 0,49 × e / (e + 1)` avec `e` l'erreur attendue (`coefficients_de_l_erreur`, ×3 dans l'ellipse de
  son véhicule). Les constantes (ellipse, facteur d'ombre, colonnes, portée) viennent de `coeur`. Rejet à 15 m et grisé
  à 10 m comptés depuis la photo affichée ; sur le site (`dessus-webgl.js`, `far`), le grisé part de la photo affichée
  avec le masque et de la caméra de la photo sans lui : sans voisine c'est la même chose, l'image est inchangée.
- Clé du rendu : case, et par voisine identifiant, pose, position et nombre d'images HD. Une arrivée de tuile (photo ou
  voisine) rend au plus toutes les 250 ms ; une voisine qui arrive ou change, tout de suite. Les textures des voisines
  sont envoyées avec le budget par image de la visionneuse (12 Mo par voisine et par image), un rendu étant redemandé
  tant qu'il en reste.
- Case « Véhicule masqué » dans l'onglet, éteinte au départ ; grisée, avec infobulle, quand aucune voisine ne peut
  servir (pas de photo précédente ni suivante, ou toutes à plus de 15 m, sans cap ou pas à 360°) ; ligne d'état une fois
  cochée (état de chaque voisine, haute définition en chargement).
- Mesures de la carte : l'image affichée porte les voisines, le contour et le maillage (partagé) de son dernier rendu ;
  l'incertitude d'une longueur vient de `erreur_affichee_composee` seulement si des voisines ont servi. Positions
  vérifiées : même condition que `relative_sigma` (position précise et LiDAR HD, soit `!Resultat::degrade()`). Les surfaces
  n'ont pas d'incertitude.
- Écarts au site : une voisine dont le contour cache le point est rejetée (le site la garde en dernier recours avec la
  photo affichée) ; profondeur strictement croissante (le site écrête l'erreur) ; au-delà de 12 tuiles utiles par voisine,
  les 12 premières par colonne puis ligne sont demandées (cas jamais vu : l'étude donne 10 au plus).
- Mesure : `tuiles_utiles` en relief (grille 31 × 31 courbée, 5 m de pas, grille de tuiles 16 × 8, Clio) : 9,3 ms en
  `--release` (moyenne de 20, `cargo test -p coeur --release mesure_du_temps -- --ignored --nocapture`).
- Essais : rendu hors écran de trois panoramas unis, couleur de chaque pixel comparée à `Photos::source` (sol plat et
  relief, caméras penchées, contour relevé et ellipse, sauf 12 cm autour des frontières), sol caché partout, case
  éteinte identique, damier du sol bien placé vu depuis la voisine ; sans carte graphique : demandes, abandon, échecs,
  plafond, clé du rendu, voisines écartées, case grisée, incertitude composée.

**D3c (teinte, 18/12/2026)** : `teinte.rs` et `teinte.wgsl` (possédés par `RenduDessus`), un second point d'entrée `fs_seul` et
un groupe 2 dans `dessus.wgsl`.

- Grille basse en `Rgba16Float` (flottant, dessinable, filtrable) : 256 cases dans la longueur du cadre (30 m), le nombre
  proportionnel en travers (137 pour 16 m, 256 pour « Image complète »). Les passes travaillent en coordonnées normalisées du
  cadre, l'arrondi à 137 ne décale donc rien ; les écarts-types en cases se calculent séparément par axe.
- Passes, à chaque rendu avec au moins une voisine, dans le même encodeur que le dessin final, avant lui : (a) chaque photo
  seule (affichée et voisines) dans la grille, avec le même maillage et le même uniforme (`fs_seul` : mêmes rejets que
  `fs_main`, c'est-à-dire hors de son propre contour et dans les portées, mais ni grisé ni transparence ; sortie
  (couleur, 1), fond (0, 0, 0, 0) ; le suréchantillonnage est partagé avec `fs_main`) ; (b) écart de chaque voisine : `ln((affichée + 0,02) / (voisine + 0,02))`
  (par canal) dans les cases que les deux photos montrent, sortie (écart × poids, poids), sinon 0 ; (c) flou gaussien séparable
  multi-échelles (0,5 m, 1,5 m et 3,5 m, depuis le 20/12/2026) de l'écart prémultiplié puis combinaison `fs_combiner`
  (`large → moyen → fin` par `smoothstep` sur la présence) : précis au bord, doux sous le véhicule. Noyau tronqué à 3 écarts-types, hors cadre = 0 (présence nulle, donc bien normalisé).
- Écart en rapport, mesuré avant tout flou (23/12/2026 ; écarts voulus avec le site). Avant, chaque photo était d'abord floutée (0,5 m)
  et divisée par sa propre présence : au bord du véhicule, la moyenne de la photo affichée ne portait que sur le sol visible
  (l'accotement), celle de la voisine aussi sur la chaussée cachée. Leur différence donnait à la chaussée reconstituée la
  couleur de l'accotement, même avec des photos identiques. Scène d'essai (chaussée 110, accotement à 2 m), plus grand
  écart de la chaussée reconstituée, en niveaux :

  | Voisines | Herbe, avant | Herbe, après | Graves, avant | Graves, après |
  |---|---|---|---|---|
  | identiques à la photo affichée | 26 | 0 | 47 | 0 |
  | plus claires de 10 %, accotement décalé de 10 cm | 27 | 4 | 49 | 8 |

  Une exposition différente multiplie les couleurs : une différence lue sur un accotement brun bleuissait la chaussée
  (`7a0cd04b-65be-46a3-8f64-20fddeb7d149`), un rapport non. Mais une ombre décalée d'une photo à l'autre donne un rapport
  énorme : chaque case pèse donc l'inverse du plus grand rapport de ses trois canaux. Saut de couleur moyen au bord du
  masque, en niveaux (images SD, sol plat, sans recalage) :

  | Photo | Ancienne teinte | Différence | Rapport | Rapport pesé (retenu) |
  |---|---|---|---|---|
  | D30 `b874626b-fe90-4f32-b224-8e197dc752db` | 7,1 | 6,7 | 8,0 | 6,5 |
  | D30 `790d05d4-0ae5-4e1f-8083-f0be741470ed` | 13,3 | 12,9 | 13,1 | 13,0 |
  | Orches `7a0cd04b-65be-46a3-8f64-20fddeb7d149` | 6,9 | 9,0 | 6,2 | 6,6 |

  Poids choisi et jugé sur ces trois mêmes photos. Le tableau de la scène d'essai a été relevé avec la différence ; le test
  borne le rapport pesé à 1 niveau (photos identiques) et 10 (exposition et décalage).
- Dessin final : la voisine lit sa grille d'écart (bilinéaire, coordonnées normalisées du cadre), `rgb / a` si `a > 0,001`
  sinon 0, multiplie sa couleur (plus 0,02) par l'exponentielle de l'écart avant le grisé et l'opacité, puis borne à [0, 1] ; son détail fin reste le sien. La photo
  affichée lit une texture nulle de 1 texel (`Rgba8Unorm`, toujours filtrable) : ses pixels ne changent pas.
- Si l'adaptateur ne sait pas dessiner et filtrer `Rgba16Float` (`get_texture_format_features`, adaptateur de l'état wgpu
  d'eframe), `RenduDessus` n'a pas de teinte : l'image est celle de D3b, sans erreur.
- Ressources créées à la première utilisation ou au changement de taille, libérées quand plus aucune voisine n'est tenue
  (`liberer_sauf`). Case éteinte : aucune grille, aucune passe. Pas de nouvelle option ; la clé du rendu ne change pas.
- Écart au site : flous gaussiens au lieu de trois flous en boîte (écart-type d'environ 1,7 fois le rayon, arrondi à une
  case) ; le site rendait chaque photo à 512 px puis la réduisait par mipmaps, Visura la dessine à 256 cases avec le
  suréchantillonnage 4 × 4.
- Essais (rendu hors écran, carte AMD Radeon 680M sous Vulkan) : une voisine plus claire prend la couleur de la photo
  affichée sous le véhicule (tolérance de 1 niveau : grilles à 11 bits de mantisse, 0,12 niveau, et arrondi à l'octet,
  0,5 niveau ; l'écart observé est nul) ; écart signé par canal et propre à chaque voisine ; photo affichée identique
  pixel par pixel avec et sans teinte ; détail fin (damier) gardé, seule la moyenne change ; voisine sans recouvrement :
  image inchangée et grilles nulles, sans valeur aberrante ; grilles libérées sans voisine ; halo de la voisine
  retrouvé au bon endroit (cadre 128 × 256 px, axe à 35°) à 0,1 m dans la grille de la photo seule ; correction du pixel
  égale à la grille lue en bilinéaire à son emplacement (moins de 2 niveaux) ; sans teinte, image de D3b (essais de
  D3b inchangés). Mutations vérifiées (signe de l'écart, normalisation par la présence, garde de présence (ces deux-là avant le 23/12/2026), photo affichée
  retouchée, détail remplacé, ordonnée de lecture inversée) : chacune fait échouer au moins un essai.
- Mesure (`cargo test -p appli --release mesure_du_rendu -- --ignored --nocapture`, AMD Radeon 680M, scène de relief à
  deux voisines, 30 rendus après 5 de chauffe, attente de la fin du travail de la carte après chacun), moyennes du 23/12/2026,
  teinte comprise ; la machine était deux fois plus lente ce jour-là que lors de la première mesure (13,7 et 44,9 ms), seul le
  rapport compte :

  | Image | Avant | Après |
  |---|---|---|
  | normale, 1 092 × 2 048 px | 25 ms | 7,5 ms |
  | haute résolution, 2 185 × 4 096 px | 96 ms | 22 ms |

- Sol que personne ne voit (corrigé le 23/12/2026) : à moins de 5 m d'écart, les deux voisines cachent la même bande sous la caméra,
  et le nadir de la photo affichée y restait (A38, photo 8402a94e : voisines à 5,06 m, puis 4,80 et 4,88 m une fois calées, bande de
  0,5 × 2,3 m, qui paraissait donc au calage). Là, et là seulement, la voisine qui déborde le moins sur le contour de son véhicule
  sert, de 2° au plus (`DEBORD_D_UNE_VOISINE`, commun avec la visionneuse), sur les 2,5° de marge des contours relevés. Vaut pour le
  dessin, les tuiles et l'incertitude (`choisir_source`). Plus près encore, la vraie carrosserie cache le sol : le véhicule reste.
- Allégements (23/12/2026, pour des portables à petite carte graphique) :
  - une voisine n'est lue que là où le véhicule de la photo affichée cache le sol (ailleurs elle perdait toujours, après avoir été
    calculée), et le contour n'est examiné échantillon par échantillon qu'à moins de 10° du bord (`pres_du_vehicule`) : image
    identique au pixel près ;
  - les 16 échantillons d'un pixel se placent d'après trois calculs d'angles (`couleur_moyenne`) : écart d'un niveau sur 255 au plus
    véhicule masqué ; sans masque, davantage sur 200 pixels environ, sous la caméra ;
  - tant qu'il manque des tuiles, la vue ne se redessine qu'une fois par seconde (`INTERVALLE_AVANT_LES_DERNIERES`), et une tuile
    du ciel ne la fait plus redessiner. Dans l'application, sur 6 pas à Renève : 5 dessins par photo au lieu de 11, état final au
    même moment.

**D3d (véhicule masqué dans la visionneuse, 23/12/2026)** : `masque.wgsl` et `rendu_masque.rs`, règles dans
`coeur::dessus::masque`, maillage du sol dans `coeur::dessus::nappe` ; la lecture d'un panorama est partagée avec la vue du dessus
(`panorama.wgsl`).

- Quand : bouton « Masquer le véhicule » de la barre de la photo (voiture vue de dessus, barrée quand elle est masquée), éteint au lancement, indépendant de la vue du dessus et de sa case.
  Grisé sans contour relevé, sans voisine utilisable, et pendant une mesure de hauteur ou un recalage. Le masque s'affiche dès qu'une voisine est
  dans la carte graphique, d'abord en SD (déjà préchargée), puis en HD ; il n'attend ni le terrain, ni les raccords, ni le rendu de la
  vue du dessus.
- Changement de photo : les voisines déjà préchargées s'envoient à la carte graphique dans la même image que la photo, couleurs accordées
  (`VueDuDessus::masque_de_cette_image`). Auparavant elles attendaient la photo, et le véhicule paraissait le temps d'une image à chaque
  pas (compté dans l'application : 1 image sur chacun des 16 pas à Renève, 0 depuis, 0 aussi à Orches). Il paraît encore à l'ouverture
  d'une photo dont aucune voisine n'est chargée, et en partie, environ 0,3 s, juste après un demi-tour.
- Vue éteinte : ni préparation ni recalage ne sont lancés ; seules les tuiles HD utiles des voisines sont demandées. Ce qui
  est déjà connu de la photo sert (terrain, recalage d'une vue éteinte depuis), sinon le sol est plat. Cette scène ne sert à aucune
  mesure (`Scene::complete`, `photo_calee`).
- Terrain, vue éteinte (25/12/2026) : lu une fois la photo affichée depuis 0,7 s (`ATTENTE_PREPARATION`), jamais en passant de
  photo en photo ; puis, d'avance et un à la fois, celui de la photo suivante et de la précédente, justes alors dès leur affichage.
  Essai dans l'application à Orches : 3 lectures à l'arrêt, aucune pendant 12 pas à 0,4 s, 3 à l'arrêt suivant.
- Pont, vue éteinte : rien ne le cherche, et le LiDAR HD donne le sol franchi. Le sol reste plat si l'altitude GPS de la caméra dépasse
  de plus de 5 m le sol lu (`camera_au_dessus_d_un_pont`) ; un pont plus bas n'est pas reconnu.
- Vue allumée : le masque prend les poses de la vue dès qu'elles arrivent. L'image bouge alors de quelques centimètres, deux fois au plus :
  terrain, puis recalage.
- Délais dans l'application (D30 à Renève, voisines préchargées, dessin par le processeur, 23/12/2026) : véhicule masqué au premier relevé, moins de
  0,2 s après le clic ou le changement de photo ; HD vers 0,5 à 0,7 s ; vue allumée, terrain à 1,3 s et recalage à 2,1 s.
- Décalage au raccord (28 photos, médiane) : 6,75 cm sur sol plat sans recalage (24 cm au pire), 3 cm recalé.
- Comment : la photo se dessine comme avant, puis le sol caché par-dessus, une fois par voisine, mélangé par son opacité. Ce sol est
  un maillage (`Nappe`, 128 × 29 sommets) posé sur le relief lissé de la vue du dessus (sol horizontal en sol plat), jusqu'à 6°
  hors du contour ; chaque sommet porte ce que chaque voisine donne de sa couleur (`SousLeVehicule::parts`). Personne ne voit le
  point : le véhicule reste. Il est calculé par le processeur, une fois par photo et par pose (2 ms ; 0,9 ms sur l'ancien plan de la route), et dit aussi quelles tuiles HD
  demander. Entre deux sommets les parts s'interpolent : un bord franc est donc adouci sur une maille (1,2 m au plus, loin de la
  caméra).
- Choix de la voisine : celle qui est à l'opposé du point (devant le véhicule la photo de derrière, derrière celle de devant), et non la
  plus proche comme dans la vue du dessus. Vue de la caméra, la règle de la plus proche laissait des taches près des rétroviseurs et deux
  croissants sous la caméra ; il ne reste qu'un raccord, en travers, sous la caméra.
- Relief (25/12/2026) : le sol était auparavant le plan de la route sous la photo. Sur une bosse (photo 85dbd5bb-34b7-488e-b49b-20672b3e2cb0,
  pente de +5,8 % puis −3,1 % à la photo suivante), il décalait le sol de 1 m au plus à 5 m, et le sol plat de plusieurs mètres (calcul,
  poses supposées exactes).
- Sol que personne ne voit sous la caméra (bande d'une dizaine de centimètres sur cette bosse) : comblé en étirant ce que les deux
  voisines voient de part et d'autre, 0,5 m au plus (`ETIREMENT_MAX`) ; au-delà, ou avec une seule voisine, le véhicule reste.
- Transitions : fondu de 6° hors du contour, 1 m de part et d'autre du raccord, et 4° à l'approche du véhicule d'une voisine. À 5 m d'écart,
  les deux voisines ne se recouvrent presque pas sous la caméra : là où l'autre ne voit rien, une voisine déborde de 2° sur les 2,5° de
  marge de son contour (sans cela, un filet de carrosserie restait à Orches).
- Couleurs : chaque voisine est accordée à la photo affichée, d'après l'anneau de sol de 1 à 7° hors du contour que les deux voient (médiane
  du rapport de chaque canal, au raccord et au bout du véhicule ; facteur 2 au plus). Calcul sur les images SD, refait seulement si une
  pose ou une voisine change.
- Mesure de largeur : le véhicule reste masqué, et le sol reconstitué s'arrête 0,25 m avant la droite (`Limite`), qui se règle donc toujours
  sur la photo affichée. Couper à 4,5 m, butée du centre de la droite, ne suffisait pas : tournée de 45°, elle passe à 3,2 m de la
  caméra. Au-delà de la droite, la carrosserie se voit si la droite la traverse.
- Mesure de hauteur (donc sous la loupe) et recalage d'un objet SIG : le véhicule reparaît, car une visée sur le sol d'une autre photo
  serait fausse.
- Fiche PDF d'un objet SIG : la photo telle quelle. Capture en PNG : le nom du fichier ne finit par `-vehicule-masque`
  que si le lieu est inconnu (§ 3septies).
- La photo gardée porte la version du masque : elle n'est refaite que si le masque montré change. Bouton éteint : ni passe
  ni panorama gardé (reste le pipeline, s'il a servi), image identique.
- Limites : tout est supposé au ras du sol lu, un objet en hauteur est donc déformé, une bordure ou un talus raide aussi (terrain au pas
  de 1 m, lissé) ; voisines à 15 m au plus ; pas de
  déformation légère ; une ombre qui a bougé entre deux photos reste visible, l'accord des couleurs étant global ; contour relevé
  seulement (véhicules du CD21), l'ellipse effacerait ce que la photo montre bien ; texture étirée en long, floue sans la HD.
- Fluidité (23/12/2026, pour des portables à petite carte graphique) :
  - le maillage remplace deux passes plein écran qui refaisaient toute la géométrie à chaque pixel ;
  - la photo se lit en un point, au lieu de quatre, là où un pixel de l'écran couvre moins d'un pixel de l'image (`couleur_du_pixel`) ;
  - les 48 derniers Mo de JPEG reçus restent en mémoire (`memoire_images`) : une tuile vue comme voisine ressert à la photo, et l'inverse ;
  - les tuiles arrivées se montrent par groupes, toutes les 40 ms (`REGROUPEMENT`), et la vue du dessus les prend dans l'image même
    (`relever_les_images`) ; auparavant, chacune faisait redessiner la fenêtre jusqu'à cinq fois.
- Mesure (`cargo test -p appli --release mesure_du_masque -- --ignored --nocapture`, AMD Radeon 680M, panoramas synthétiques de
  8 192 × 4 096 px, voisines à 5 m, médiane de 100 dessins), par image redessinée en 1 920 × 1 080 :

  | Vue | Sans masque | Avec, plein écran (avant) | Avec, maillage |
  |---|---|---|---|
  | Horizon | 0,6 ms | 1,6 ms | 0,7 ms |
  | 35° vers le bas | 0,7 ms | 3,2 ms | 0,9 ms |
  | À la verticale | 0,9 ms | 5,1 ms | 1,4 ms |
- Tuiles HD d'avance (25/12/2026) : photo affichée depuis 0,7 s et terrain lu, les tuiles que demandera sans doute la photo
  suivante ou précédente (les mêmes, de voisines décalées d'un rang : `adresses_d_avance`) se téléchargent en mémoire une fois
  la file vide. Une image déjà en mémoire passe devant celles à télécharger. Le sol sous le véhicule est net environ 0,085 s
  après le changement de photo, contre 0,4 à 0,8 s (route d'Orches, une photo toutes les 6 s puis toutes les 1 à 2 s).
- Ordre des tuiles HD (26/12/2026) : celles du sol sous le véhicule n'attendent plus le recalage, ni le terrain dont il dépend, quand
  la visionneuse masque le véhicule. Elles partent après les tuiles visibles de la photo, avant le reste du sol que lit la vue du
  dessus ; elles alternent avec celles de la photo si le centre de la vue est à plus de 25° sous l'horizon.

## 3quinquies. Lot D4 : raccords et recalages (validé le 18/12/2026)

Site : `docs/BIRDEYE.md` § 4.3, `alignJoin` et `blockShifts` de `src/dessus-cv.js`.

**Étude (18/12/2026)** : 17 fenêtres de sept photos du CD21 (9 droites, 8 en virage), 51 photos affichées avec leurs deux
voisines, relief LiDAR HD, contours relevés, images HD ; hors ligne, sur le cache de l'outil de calage du site. Écart mesuré par
corrélation de blocs de 0,96 m sur les images redessinées après recalage, à 1,2 m au plus autour du véhicule (bord) et dessous,
entre les deux voisines. Méthode du site reproduite dans le banc, pas exécutée telle quelle. Médianes, en cm :

| Méthode | Bord, droit | Bord, virage | Dessous, droit | Dessous, virage |
|---|---|---|---|---|
| Sans recalage | 7,2 | 9,4 | 5,3 | 10,2 |
| Site (chaque voisine seule) | 4,0 | 5,3 | 4,1 | 7,0 |
| Trois photos ensemble | 3,0 | 3,7 | 3,0 | 8,4 |
| **Trois photos, inclinaison de l'affichée comprise** | **2,8** | **3,2** | **3,0** | **4,2** |
| Idem, cinq photos | 2,7 | 3,2 | 2,9 | 5,3 |
| Trois photos, images SD seules (sans l'inclinaison) | 3,6 | 3,9 | 2,8 | 8,6 |

La méthode du site refuse 38 raccords sur 102 ; la méthode retenue aboutit sur les 51 photos, améliore l'écart au bord sur
toutes, et le pire reste à 5,3 cm. Écartés : poids supplémentaire des marquages et calage fin sur l'image entière (gain nul ou
de 0,1 cm, trois fois plus long), photos à deux pas (deux fois plus long, peu de gain), hauteur de caméra lue (confondue avec la
position des voisines : partie de 20 cm trop haut, elle le reste de 12 à 17 cm).

**Méthode** (`coeur::dessus::raccords`) : les trois photos dessinées en gris sur le relief (3 cm), détail seul ; blocs de 1,44 m tous
les 0,60 m cherchés à ±1,20 m par corrélation normée (FFT), sur les trois paires ; seules les directions où le pic est net comptent.
Inconnues : tangage et roulis de l'affichée, et pour chaque voisine position, cap, tangage, roulis et hauteur (a priori 0,3 m, 1°, 1°,
1°, 1 cm). Moindres carrés robustes, sur l'effet réel de chaque inconnue au sol, relief compris ; deux tours, images redessinées. La
position et le cap de l'affichée ne bougent pas. La pose corrigée remplace l'ancienne partout : image, tuiles, choix de la photo,
mesures. Gardé seulement si l'écart au bord baisse et si la correction reste plausible (limites du site).

**Inclinaison lue**, comparée à l'ajustement de toute la fenêtre de sept photos (pas une vérité terrain : mêmes images, même
relief), écart médian et à 90 % : tangage 0,13° et 0,26° en ligne droite, 0,12° et 0,37° en virage ; roulis 0,53° et 1,13° en ligne
droite, 0,20° et 0,75° en virage (corrélation 0,92 : le penchement réel du véhicule est vu). Les réglettes
s'ajoutent après le recalage, aux trois photos.

**Images** : d'abord les SD, déjà en mémoire, puis un second recalage avec les tuiles HD que la vue a déjà demandées. Aucune requête de
plus. Calcul en tâche de fond.

**Quand** (décision de l'auteur) : dès que la vue du dessus est allumée, « Véhicule masqué » ou non, pour que les mesures profitent
de l'inclinaison lue. L'image bouge alors légèrement une fois juste après son affichage, puis un peu à l'arrivée de la HD.

**Déformation légère** (affichage seulement) : écarts restants lissés sur 0,8 m. Sur des blocs mis de côté, mais qui chevauchent en
partie les autres : 3,0 à 1,6 cm en ligne droite, 3,8 à 1,8 cm en virage ; chiffres optimistes, à confirmer. Les mesures ne la suivent pas.

**Non vérifié** : ville, autres producteurs (GoPro), sol sans LiDAR HD, nuit ou pluie ; durée en Rust.

**Sous-lots** : D4a, calcul et incertitude ; D4b, application ; D4c, déformation légère (réalisée le 20/12/2026).

**Corrigé ensuite** : le roulis lu partait trop loin sur quelques photos (§ 3sexies). Les chiffres d'inclinaison ci-dessus, les scènes
de synthèse et les cas réels de D4a datent d'avant cette correction.

### D4a. Calcul des raccords (`coeur::dessus::raccords`, réalisé le 18/12/2026)

L'application s'en sert depuis D4b. Un fichier par rôle : `gris` (panorama en gris fourni par l'appelant : image de base et
tuiles HD, lecture bilinéaire, tuile HD si présente, base sinon, luminance 601), `camera` (pose corrigée de six inconnues, sol en
grille ou plat, croisement rayon-relief, jacobienne par différences centrées), `dessin` (repère commun de 3 cm, ±12,5 m × ±6,5 m le long
du cap de la photo affichée, gris, vu, sûr à 11 m, passe-haut), `blocs` (corrélation normée par FFT `rustfft` 6.4.1, deux signaux réels par
FFT comme le site, pic sous-pixel, directions propres nettes), `ajustement` (moindres carrés robustes sur les trois paires, deux tours),
`controle` (écart médian au bord du véhicule masqué), `mod` (`recaler`, `Recalage`, `Refus`, limites). Entrée : `Photos` (D3), les
panoramas, sans « inclinaison imposée » depuis le 19/12/2026 (les réglettes s'ajoutent après).
Sortie : poses corrigées de l'affichée et des voisines (`PoseDessus`), positions corrigées des voisines, écarts avant et après,
nombre de mesures retenues, écart-type robuste des résidus, écarts restants (paire, point, direction, valeur) pour D4c, ou un `Refus`
avec sa raison (pas assez de mesures, correction hors limites, pas de mesure au bord, écart non réduit).

**Écarts à la conception**

- Sens : tangage positif avant relevé, roulis positif penché à droite, lacet positif vers la droite, comme `PoseDessus::tangage_et_roulis` ;
  l'inclinaison est comptée dans le repère du véhicule (le lacet l'emporte), comme le banc.
- Le niveau du sol sous la caméra d'une voisine reste celui de la pose de départ : la hauteur corrigée (±12 cm) compense la position
  déplacée de 1,2 m au plus (même choix que le banc). Hors du terrain de 31 × 31 points, l'altitude du bord est prise (celle de
  `Grille::altitude`), le banc donnait « pas de sol ».
- Écarts restants rendus = résidus de l'ajustement (blocs de 1,44 m tous les 0,60 m, toutes paires) et non les blocs fins de l'étude
  (0,96 m tous les 0,24 m), qui coûteraient bien plus que la demi-seconde visée (non mesuré) ; D4c pourra demander une passe fine sur
  les seules paires de la photo affichée.
- L'écart au bord est mesuré avec les blocs fins du banc mais seulement dans la bande (centres de blocs à 1,2 m du véhicule masqué), pas
  sur toute l'image : même médiane que le banc (mêmes blocs, gardés par leur centre), bien moins de blocs. Le pas de 8 px est gardé ; l'écart de départ se calcule en même
  temps que l'ajustement (il n'en dépend pas) ; la FFT du contrôle a 96 points de côté au lieu de 128 (facteurs 2 et 3).
- **Repli sur une seule voisine** (23/12/2026) : si le recalage des trois photos est refusé, chaque voisine est essayée seule ;
  le meilleur essai est retenu s'il ramène l'écart au bord à 5,5 cm au plus (le pire écart après recalage en ligne droite de
  l'étude D5, § 3sexies). L'autre voisine garde sa pose d'origine et son incertitude de photo non recalée ;
  le bilan le dit quand « Véhicule masqué » est allumé, car elle peut alors fournir le sol sous le véhicule.
- **Photos déjà bien calées** (23/12/2026) : un recalage refusé alors que l'écart de départ est d'au plus 5,5 cm n'est pas un
  échec ; les poses d'origine sont gardées, sans réserve dans le bilan.
- Essai de ces deux règles, images SD, avec le terrain du § 3.3 :

  | Photos | Recalées à trois | Avec une seule voisine | Déjà bien calées | Échecs |
  |---|---|---|---|---|
  | Orches, 13 photos | 8 | 1 | 1 | 3 |
  | D30 au nord de Renève, 26 photos | 19 | 1 | 5 | 1 |
- Pas de repli « décalage seul » du site : le banc l'a écarté (la méthode retenue aboutit sur les 51 photos).
- Hauteur de la voisine : a priori de 1 cm (banc), 0,5 cm au site ; correction maximale de 12 cm (banc), 6 cm au site. Photo affichée :
  correction maximale de 3° en tangage et en roulis (choix de Visura, comme les réglettes et les voisines).
- Origine d'inclinaison « lue sur les raccords » (`OrigineInclinaison::Raccords`, texte dans `appli`). Pas de resserrement en sol plat
  (origine et écarts-types inchangés).

**Incertitude** (`incertitude.rs`) : pose recalée hors sol plat : tangage 0,2° (`RACCORD_PITCH_SIGMA`) ou celui de la pose s'il est plus
petit ; roulis inchangé ; plus de terme de penchement en virage (le penchement est vu : corrélation de 0,92 du roulis lu). Mesure à
cheval sur deux photos recalées (`erreur_de_mesure_recalee`) : formule d'une seule photo avec la pose de l'affichée (clics compris), plus
en quadrature l'écart médian restant aux raccords (`Recalage::ecart_apres`) converti en écart-type : pour une loi normale la médiane de
|x| vaut 0,6745 σ, donc σ = 1,4826 × médiane (une fois : un bout de chaque photo, décalés l'un de l'autre de cet écart). La position
relative des photos n'y entre plus (elle vient d'être mesurée). Non recalées : `erreur_de_mesure_composee`, inchangée.

**Tests** : scènes de synthèse (sol procédural à trois échelles et marquages, trois caméras à poses vraies connues, poses de départ
fausses de 0,10 à 0,20 m et de 0,20 à 0,40°) : sol plat et en relief, ligne droite et virage de 30 m de rayon. Écart au bord de 19,5 à
19,9 cm avant, 0,19 à 0,20 cm après ; corrections à 0,007° et 2 mm près (tolérances écrites : 1 cm, 0,02°, 3 mm, trois fois plus larges).
Aussi : une seule voisine, photo sans texture et sans recouvrement (refus), zone fausse écartée par la coupure,
tuiles HD mêlées à une base à demi-résolution, signes de chaque inconnue (`camera`), jacobienne comparée aux formules du site et à une
différence directe, incertitude. Mutations essayées (24 : signes, a priori, coupure, contrôle, FFT, conjugaison, bande, portée sûre, contour, lecture hors image,
médiane, incertitude) : trois n'étaient pas détectées au premier essai (signe « à gauche » testé sur un cap aligné sur un axe, a priori,
portée sûre) et une l'était par hasard (contour : le nadir sort de l'image) ; essais corrigés ou ajoutés, toutes détectées ensuite.
Les scènes de synthèse ne peuvent pas vérifier les conventions de signe (le panorama et le calcul partagent `camera`) : c'est le rôle
des essais de `camera`. Une scène complète dure
environ 12 s en débogage (1,2 s en release, panoramas de synthèse compris).

**Cas réels** (`cas_reels.rs`, essai ignoré, `VISURA_CAS_D4`) : 6 photos affichées du cache de l'étude (3 en ligne droite, 3 en virage), terrain
rééchantillonné sur la grille de 31 × 31 de Visura (coins hors du couloir du banc remplis par le point connu le plus proche), mêmes poses de
départ, même méthode « incl » du banc en Python (images HD, puis SD). Écart médian au bord avant et après, en cm :

| Cas | Image | Visura | Banc | Mesures retenues (Visura, banc) | Durée de Visura |
|---|---|---|---|---|---|
| courbe1 | SD, HD | 14,6 → 3,2 ; 15,7 → 3,0 | 14,5 → 3,2 ; 15,6 → 2,9 | 425/437, 430/443 ; 425/438, 430/443 | 0,37 s ; 0,42 s |
| courbe2 | SD, HD | 8,2 → 3,0 ; 9,0 → 3,1 | 8,3 → 3,1 ; 9,1 → 3,4 | 415/453, 357/395 ; 416/451, 359/397 | 0,38 s ; 0,44 s |
| courbe3 | SD, HD | 19,6 → 5,1 ; 20,0 → 5,5 | 19,6 → 5,1 ; 20,1 → 5,7 | 580/609, 537/552 ; 576/613, 526/547 | 0,40 s ; 0,44 s |
| droit1 | SD, HD | 7,4 → 2,8 ; 7,9 → 2,5 | 7,4 → 2,8 ; 7,8 → 2,9 | 241/266, 201/206 ; 245/269, 196/205 | 0,37 s ; 0,43 s |
| droit2 | SD, HD | 9,8 → 1,7 ; 9,1 → 1,7 | 9,7 → 1,7 ; 9,1 → 1,7 | 350/381, 371/397 ; 353/384, 374/402 | 0,37 s ; 0,43 s |
| droit3 | SD, HD | 5,8 → 2,5 ; 6,3 → 2,4 | 5,8 → 2,5 ; 6,3 → 2,3 | 439/460, 441/455 ; 448/465, 454/465 | 0,38 s ; 0,44 s |

Les six cas sont retenus par `recaler`. Écarts au bord : identiques à 0,4 cm près (nuls pour la moitié des douze calculs). Corrections : écarts maximaux entre
les deux programmes, sur les douze calculs, 2,3 cm en position, 0,09° en cap et en tangage, 0,5 cm en hauteur (1,1 cm en SD), 0,16° en
roulis ; courbe1 en HD est identique au millième près. Ces écarts viennent de combinaisons mal contraintes (roulis et cap des voisines, position
le long) que quelques blocs en plus ou en moins déplacent, sans effet sur l'écart au bord ; les sources de petites différences sont les images SD
arrondies à 8 bits (le banc garde des flottants), les lignes du bord de bande (zéros au lieu de « hors image »), le contour en 32 bits, et les
arrondis de la FFT. Le nombre de mesures retenues diffère de 1 à 2 % pour la même raison. Non chiffré plus finement.

**Durée** (release, 16 cœurs, essai lancé seul, meilleure de trois, dessin des panoramas non compris) : 0,37 à 0,40 s en SD, 0,42 à
0,44 s en HD. L'ajustement prend 0,24 à 0,26 s (l'écart de départ se calcule en même temps, en 0,13 s), puis l'écart d'arrivée 0,11 s ; trois fils
pour les trois dessins et les trois paires. Moins de cœurs : plus long. Le banc Python met 1,1 à 1,3 s par cas pour l'ajustement
seul.

**Non vérifié** : le comportement sur une machine à quatre cœurs ou moins ; la ville, les autres producteurs, le sol sans LiDAR HD ;
Windows (`rustfft` en Rust pur, `std::thread::scope`) ; l'application (D4b).

### D4b. Branchement dans l'application (`appli::raccords_dessus`, réalisé le 18/12/2026)

**Fonctionnement.** Dès que la vue est allumée, « Véhicule masqué » cochée ou non, la photo affichée et ses voisines utilisables
sont recalées en tâche de fond avec leurs images SD, déjà en mémoire (aucune requête de plus). Les poses corrigées remplacent
les poses d'origine partout : image, tuiles, choix de la photo, mesures, ligne « Inclinaison ». Une clé décrit le problème
(identifiants, poses et positions d'ORIGINE ; le sol, relief ou plat, y est par `sol_plat` de la pose) : deux
clés égales, même résultat, et le résultat ne change jamais la clé, donc pas de boucle. Les 8 derniers résultats, retenus ou refusés,
sont gardés par clé : revenir sur une photo, cocher ou décocher la case ne recalcule rien. Une seule tâche à la fois ; un résultat
arrivé pour une ancienne clé est gardé sous la sienne et n'est pas appliqué à la vue courante ; un calcul qui panique est gardé
comme « interrompu » (pas de relance sans fin). Conversion en gris dans la tâche. Vue éteinte : tâche abandonnée.

Départ : terrain de la photo lu (ou échec de lecture), aucune voisine en chargement, une voisine utilisée au moins, SD de la photo
affichée là, et clé stable depuis 200 ms. Les réglettes ne changent pas la clé : leur correction
s'ajoute après le recalage, la même pour la photo affichée et ses voisines (même véhicule ; un roulis commun change peu les raccords,
§ 3sexies), sans nouveau calcul (demande de l'auteur, 19/12/2026 : régler aussi quand l'inclinaison est lue sur les raccords). Les voisines se posent toujours d'après la pose d'origine de la photo affichée.

Voisines : tenues (fiche, SD, position, contour, pose d'origine) dès que la vue est allumée ; grille, table des couches, envois,
échecs et tuiles utiles (`DessinVoisine`) seulement si la case est cochée. Pour la vue du dessus (la visionneuse n'attend pas,
§ 3quater), les tuiles HD des voisines ne sont demandées qu'une fois
le recalage décidé (retenu, refusé, interrompu, ou aucune voisine), avec les poses en usage : la photo affichée peut ainsi attendre
quelques centaines de millisecondes ses tuiles de voisines (coût d'une demande en moins, pas de tuile de trop). Les mesures utilisent l'incertitude
recalée (`erreur_affichee_recalee`, avec `Recalage::ecart_apres`) quand des voisines ont servi et que les photos sont recalées,
l'incertitude d'une photo seule avec la pose corrigée sinon. Ligne « Raccords » de l'onglet : « calcul… », « écart entre photos
ramené de 7,2 à 2,8 cm », « non recalés : <raison> », « déjà bien calés, écart de 4,3 cm entre photos », « pas de photo voisine utilisable ». Textes des refus : photo, inconnue,
valeur et limite.

**Choix de Visura.** Délai de 200 ms sans changement de clé avant le calcul (pas de calcul pour les photos qu'on traverse) ; 8 résultats gardés ; une voisine qui charge fait attendre le recalage.

**Écart au plan.** SD seules dans ce lot : pas de second recalage avec les tuiles HD. Dans l'étude, il n'apporte que 0,2 à 0,6 cm au
bord (trois photos, sans l'inclinaison), et rien de net sur les six cas réels. Il reste possible ensuite.

**Essai de l'auteur** dans l'application (Linux, 18/12/2026) : bon. **Non vérifié** : la durée réelle du recalage en tâche de fond
(non mesurée), Windows. Essais automatiques : état et clé du recalage, délai, résultat périmé, panique, poses d'origine et en usage, demandes de tuiles avant
et après décision, case cochée et décochée, bonne voisine corrigée, réglettes, incertitude recalée, textes.

### D4c. Déformation légère (`coeur::dessus::raccords::deformation`, `dessus.wgsl`, réalisée le 20/12/2026)

Affichage seulement (les mesures ne la suivent pas) : les écarts restants après ajustement (paires `(0, v)` de l'ajustement
et du contrôle au bord, filtrés contre les valeurs aberrantes à `(3 × dispersion).clamp(0,03, 0,15)` m) sont lissés
sur une grille de 128 × 128 cases couvrant ±15 m autour de la photo affichée (noyau gaussien de 0,8 m tronqué à 2,4 m,
régularisation de Tikhonov de 0,25 vers zéro, plafond de norme à 0,15 m). Le champ est encodé en `Rg8Snorm` (`±127` pour
`±0,15 m`) et lu en bilinéaire dans `fs_main` de `dessus.wgsl` au binding 2 du groupe 2 pour décaler la lecture de chaque
voisine (`monde + (dx, dy, 0)`), en laissant la photo affichée, le contour, la profondeur et la teinte intacts.

**Essais** : unitaires dans `deformation.rs` (champ nul, déplacement 2D, problème d'ouverture, filtrage de paire,
plafonnement, encodage `Rg8Snorm`), scènes de synthèse dans `essais.rs` (norme bornée et faible sans distorsion locale),
et rendu GPU hors écran dans `rendu_dessus.rs` (sens du déplacement vérifié sur un bord noir/blanc, photo affichée
inchangée, cas `None` identique). **Essai de l'auteur** (20/12/2026) : validé.

## 3sexies. Étude D5 : lignes, orthophoto, roulis (18/12/2026)

Question de l'auteur : les compléments du site font-ils mieux ou moins bien que Visura aujourd'hui ? Banc hors ligne : 40 fenêtres de sept
photos du CD21 (10 droites, 30 en virage), 200 photos ; les fonctions JavaScript du site sont exécutées telles quelles. Référence de
l'inclinaison : ajustement de toute la fenêtre de sept photos. Ce n'est pas une vérité terrain (mêmes images, même relief), et le
profil de campagne y est avantagé : il a été établi sur cette campagne.

**Tangage lu sur les lignes : déconseillé.** Avec les filtres du site, les lignes ne répondent que sur 37 photos sur 200, et moins bien que
les raccords, qui aboutissent sur les 200. Écart à la référence sur ces 37 photos, médiane et 90 % :

| Méthode | Droit | Virage |
|---|---|---|
| Profil de campagne | 0,04° ; 0,21° | 0,09° ; 0,33° |
| Raccords (D4) | 0,14° ; 0,25° | 0,08° ; 0,29° |
| Lignes (site) | 0,28° ; 1,50° | 0,14° ; 0,86° |

**Calage automatique sur l'orthophoto : celui du site est déconseillé** (le site l'a lui-même éteint : `positionOn = false`, `src/dessus.js`).
Essai : des lieux photographiés lors de deux passages ; bien calés, les deux se superposent. Écart en travers entre les passages :

| Méthode | Réponse | Écart |
|---|---|---|
| GPS seul | 14 lieux | 17 cm en médiane, 29 cm au pire |
| Site (`orthoShift`) | 12 lieux | plus de 60 cm dans 5 lieux, jusqu'à 2 m |
| Variante essayée | 6 lieux | 3 à 7 cm dans 5 lieux, 23 cm dans le dernier |

La variante corrèle en deux dimensions la mosaïque des trois photos recalées, et ne répond que si le pic est haut (plus de 0,3) et bien
séparé du second (plus de 0,08), soit environ 4 photos sur 10. Sur un lieu elle décale de 70 cm deux passages que le GPS place
à 30 cm l'un de l'autre : l'orthophoto y est peut-être mal placée, ce que l'essai ne peut pas trancher. Elle n'est pas portée ; décision à
prendre par l'auteur. Elle servirait surtout avec un mauvais GPS, cas non testé.

**Défaut trouvé dans D4 : roulis faux sur quelques photos.** Sur une route droite, le roulis lu atteignait 4,4° pour une référence nulle : écart au
bord bon, largeurs fausses d'environ 10 %. Cause : un roulis commun aux trois photos change peu les raccords, et les blocs, qui se
recouvrent, sont comptés comme des mesures indépendantes ; l'a priori ne pesait presque plus rien. Correction : a priori de la
photo affichée divisé par 10 (`RESSERREMENT_INCLINAISON`). Essai sur 110 photos (50 en ligne droite, 60 en virage), images SD comme dans l'application ;
roulis et tangage : écart à la référence, 90 % et pire ; bord : médiane et pire.

| A priori | Roulis, droit | Roulis, virage | Tangage, droit | Tangage, virage | Bord, droit | Bord, virage |
|---|---|---|---|---|---|---|
| Sans recalage | 0,69° ; 1,06° | 1,21° ; 1,62° | 0,22° ; 0,34° | 0,57° ; 0,59° | 6,2 ; 15,5 cm | 8,7 ; 23,5 cm |
| D4 | 1,21° ; 3,24° | 1,51° ; 8,02° | 0,32° ; 0,59° | 0,65° ; 2,30° | 3,3 ; 6,1 cm | 3,3 ; 11,4 cm |
| Divisé par 5 | 0,96° ; 2,19° | 1,33° ; 2,74° | 0,28° ; 0,76° | 0,48° ; 1,23° | 3,3 ; 5,7 cm | 3,3 ; 11,4 cm |
| **Divisé par 10** | **0,77° ; 0,93°** | **0,91° ; 1,45°** | **0,21° ; 0,36°** | **0,46° ; 1,15°** | **3,3 ; 5,5 cm** | **3,2 ; 7,0 cm** |
| Divisé par 20 | 0,68° ; 0,92° | 1,05° ; 1,54° | 0,22° ; 0,40° | 0,48° ; 0,97° | 3,3 ; 6,6 cm | 3,4 ; 10,9 cm |

Diviser aussi les a priori des voisines n'apporte rien de net. Le réglage est choisi et jugé sur les mêmes photos ; les images HD donnent le même
classement pour le roulis (pire en ligne droite : 4,40° avant, 0,69° après). En ligne droite, le roulis lu ne fait pas mieux que celui du profil : le
gain du recalage y est dans les raccords, celui de l'inclinaison est en virage.

Contrepartie : sur les scènes de synthèse, sans bruit, l'a priori serré retient 0,02 à 0,03° d'inclinaison et jusqu'à 0,05° de cap sur des
corrections de 0,2 à 0,4° (tolérances des essais élargies en conséquence), bien moins que l'incertitude annoncée (0,2° en tangage). Vrai programme, 8 photos en
SD et en HD : les 16 calculs sont retenus (15 avant), le roulis de la photo la plus fausse passe de −3,68° à −0,20° en HD et de 1,74° à −0,28°
en SD ; son écart au bord remonte de 4,3 à 5,7 cm en SD, celui d'une photo voisine de 4,7 à 6,8 cm (8,9 cm sans recalage). Sur les cinq
autres lieux, l'écart au bord change de 0,8 cm au plus.

**Non vérifié** : ville, autres producteurs, sol sans LiDAR HD, GPS mauvais.

## 3septies. Lot D5 : export GeoTIFF

Bouton « Exporter en GeoTIFF » de l'onglet « Vue du dessus » (`export_dessus.rs`, `coeur/src/dessus/geotiff.rs`).

- **Fonctionnement** : au clic, `main.rs` copie la texture du dernier rendu dans un tampon (`RenduDessus::copier_l_image`,
  lignes remplies à 256 octets, remplissage retiré à la lecture) et fige les coins, la photo (UUID entier) et sa date de la
  vue affichée : une photo arrivée ensuite ne change rien. Le fil de fond (`Tache`) lit le tampon (`map_async`, sans
  attente dans l'interface), encode, écrit dans un fichier temporaire du même dossier puis le renomme. Depuis le
  24/12/2026, l'enregistrement suit celui des captures de la photo, sans fenêtre « Enregistrer sous » : dossier Images,
  sous-dossier `Visura`. Les deux prennent le nom du lieu (`photo/fichier_image.rs`) :
  `[route]_PR_[numéro]_[distance]_[commune]`, par exemple `D114D_PR_0_0241_Commarin.tif` ; `PR_4_moins_0185` avant le PR ;
  un élément inconnu est omis ; un nom déjà pris reçoit `_2`, `_3`… Lieu inconnu :
  `visura-<AAAA-MM-JJ>-<HHMMSS>-<UUID>-vue-du-dessus.tif`.
- **Format** (porté de `geotiff`, `src/dessus-webgl.js`) : petit-boutiste, Lambert 93 (EPSG:2154), 4 canaux de 8 bits,
  deflate zlib avec prédicteur 2, une seule bande, alpha non associé (étiquette 338 = 2), transformation affine
  (34264) exacte aux coins haut gauche, haut droit et bas gauche. Le fichier ne contient que de l'ASCII dans sa description :
  `Vue du dessus, photo Panoramax <UUID> du <AAAA-MM-JJ>, <largeur> x <longueur> m` (date omise si elle manque).
- **Écarts au site** : écriture à la main avec `flate2` (le site passe par `CompressionStream`) ; la texture de la carte
  graphique est prémultipliée (`dessus.wgsl`), donc dé-prémultipliée avant l'écriture (le site lit un canevas non
  prémultiplié) ; écriture sans fichier tronqué ; dimensions du cadre lues dans le cadre (16 × 30 m, ou 30 × 30 m).
- **Essais** : lecture par un lecteur indépendant (`tiff`, en `dev-dependencies` de `coeur`) : mêmes pixels, étiquettes ;
  trois coins à moins de 1 mm, quatrième à 0,04 mm mesuré (cadre oblique de 16 × 30 m, tolérance 5 mm) ; remplissage des
  lignes (largeur 50 px, sur la carte graphique si elle existe) ; alpha ; nom ; description ; bouton grisé.
  Contrôle par `gdalinfo` (essai ignoré `ecrire_un_fichier_pour_gdal`) : EPSG:2154, coins, 4 bandes, alpha, aucun avertissement.
- **Accord de l'auteur** après livraison (Linux, 19/12/2026). **Non vérifié** : Windows (dossier, renommage).

## 4. Constantes reprises du site

| Constante | Valeur | Source dans le site |
|---|---|---|
| Portée de la vue | 15 m | `REACH`, `src/dessus.js:23` |
| Pas de la grille | 1 m | `STEP`, `src/dessus.js:25` |
| Portée de la lecture | 25 m (51 × 51 points) | `fetchGrid`, `docs/BIRDEYE.md` § 2 |
| Lissage du maillage | 2 m le long, 0,5 m en travers | `TERRAIN_SMOOTH`, `TERRAIN_SMOOTH_ACROSS`, `src/dessus-terrain.js` |
| Plan sous le véhicule | ±2,5 m × ±1,25 m, pas de 0,5 m, sans lissage | `groundSlopes`, `groundLevel`, `src/dessus-terrain.js` ; largeur et lissage : choix de Visura (§ 3.3) |
| Écart d'un point qui n'est plus de la route | plan : 5 cm ; lissage : 0,3 m plus 0,15 m par mètre | choix de Visura (§ 3.3) |
| Dévers invraisemblable | plus de 12 % | choix de Visura (§ 3.3) |
| Part du dévers en roulis | 100 % | `ROLL_SHARE`, `py/web_pose.py` (mesure du 10/12/2026) |
| Grisé | au-delà de 10 m | `SURE`, `src/dessus-webgl.js:11` |
| Bande gardée | ±8 m en travers | `BEST.wide`, `src/dessus-webgl.js:13` |
| Résolution | 2 048 px pour 30 m, 4 096 en haute résolution | `docs/BIRDEYE.md` § 2 |
| Cache du terrain | 8 photos | `readGrid`, `src/dessus.js` |
| Inclinaison par la route, tangage de fixation connu | tangage 0,5°, roulis 1° | `ROUTE_PITCH_SIGMA`, `ROUTE_ROLL_SIGMA`, `docs/calculs/01-communs.md` § 1.3 (mesures du site, pas sa vue) |
| Inclinaison par la route, sans profil ni réglette | 1° sur les deux axes | `GROUND_SIGMA`, `src/dessus.js:57` |
| Incertitude de l'inclinaison sur un tablier plan | 1,5° | `DECK_SIGMA`, `src/dessus.js:66` |
| Écart du sol au LiDAR HD lissé | 0,02 m | `LIDAR_SIGMA`, `src/dessus.js:67` |
| Écart du sol à un plan supposé horizontal | 0,1 m | `FLAT_SIGMA`, `src/dessus.js:67` |
| Hauteur par l'altitude RTK, au moins | 0,1 m | `RTK_SIGMA`, `src/dessus.js:56` |
| Hauteur supposée | 0,3 m | `height_sigma`, `py/web_pose.py:366` et `:421` |
| Penchement en virage | 0,5° par m/s² | `LEAN`, `src/dessus.js:80` |
| Accélération latérale : pas de 1 à 15 m, plafond | 15 m/s² | `lateralOf`, `src/dessus.js:82-99` |
| Colonnes du contour relevé | 128 | `outline[128]`, `src/dessus-webgl.js:34` |
| Ellipse au sol hors CD21 | ±5,8 m en long, ±2,9 m en travers, centrée sur la caméra | `CAR`, `src/dessus-terrain.js:49` |
| Erreur d'une voisine dans l'ellipse de son véhicule | × 3 | `SHADE`, `src/dessus-terrain.js:54` |
| Portée d'une voisine | 15 m | `REACH`, `src/dessus-cv.js:9` |
| Compte du CD21 | `8f943f10-a781-4e03-a18c-de035be6f6f8` | `FLEET_PRODUCER`, `py/web_profils.py:26` |
| Position relative de deux photos | 0,05 m (vérifiée), 0,3 m sinon | `relative_sigma`, `py/web_pose.py:367` |
| Pas de l'échantillonnage du sol caché | 0,10 m | choix de Visura (tuiles utiles) |
| Couches de tuiles HD d'une voisine | 12 | choix de Visura (§ 3quater, D3b) |
| Teinte : cases de la grille basse dans la longueur du cadre | 256 | `LOW`, `src/dessus-webgl.js:362` |
| Teinte : écarts-types des flous qui étendent l'écart sous le véhicule | 0,5 m, 1,5 m et 3,5 m | choix de Visura (site : 3 m, `FILL_SIGMA`, `src/dessus-webgl.js:362`) |
| Teinte : rayon du noyau gaussien | 3 écarts-types | choix de Visura (§ 3quater, D3c) |
| Profondeur d'une voisine, de la photo affichée sous son contour | 0,01 + 0,49 e/(e+1) ; 0,9 | choix de Visura (le site : 0,01 + 0,49 min(e/50, 1) ; 0,80 + 0,19 × enfoncement) |
| Précision d'un clic | 1 pixel (1,5 cm) | choix de Visura, à vérifier (§ 3ter) |
| Incertitude affichée | 2 écarts-types | choix de Visura (§ 3ter) |
| Portée de la corrélation du sol | 2 m | `GROUND_CORRELATION`, `src/dessus-terrain.js:59` |
| Mesure nulle en deçà de | 0,05 m (ou m²) | `MIN_LENGTH`, `src/dessus.js:52` |
| Bornes et pas des réglettes | ±3°, 0,05° | `ROLL_PITCH_LIMIT`, `src/dessus.js:652` ; `index.html:302` et `:305` |
| Tangage lu sur les raccords, écart-type | 0,2° | `RACCORD_PITCH_SIGMA`, `py/web_pose.py:620` ; étude D4 du 18/12/2026 |
| Écart-type d'une loi normale par médiane | 1,4826 | `1.4826 * médiane` de `alignJoin`, `src/dessus-cv.js` |
| Dessin des raccords : pixel, zone, sûr | 3 cm ; ±12,5 m × ±6,5 m ; 11 m | `VIEW_RES`, `tools/ajustement_fenetre.py:106` ; banc de l'étude D4 (`A0`, `C0`, `rendre`) |
| Passe-haut | moyenne de 3 px moins moyenne de 27 px (0,4 m) | `_highpass`, `tools/ajustement_fenetre.py:264` |
| Blocs de l'ajustement : côté, pas, recherche | 48 px, 20 px, ±40 px | `BLOCK`, `BLOCK_STEP`, `SEARCH`, `src/dessus-cv.js:569` |
| Score minimal du pic, part sûre du bloc | 0,4 ; 95 % | `MIN_NCC`, `tools/ajustement_fenetre.py:113` ; banc de l'étude D4 |
| Pic net : courbure, décalage du sommet | < −0,02 ; ≤ 1,5 px | `blockShifts`, `src/dessus-cv.js` |
| Blocs du contrôle : côté, pas, recherche, seuil, part sûre | 32 px, 8 px, ±30 px, 0,45, 90 % | banc de l'étude D4 (`mesurer`) |
| Bande du contrôle, portée du dessin du contrôle | 1,2 m ; 13 m | banc de l'étude D4 (`bande`, `mesurer`) |
| Paires de photos | au plus 13 m d'écart | banc de l'étude D4 (`ajuster`) |
| A priori d'une voisine | 0,3 m, 0,3 m, 1°, 1°, 1 cm, 1° | `PRIOR` du banc (`JOIN_PRIOR`, `src/dessus-cv.js:614`, avec 0,5 cm en hauteur) |
| A priori de la photo affichée | tangage 0,5°, roulis 1° (au plus l'incertitude de sa pose), divisés par 10 | banc de l'étude D4 (`PM`) ; division : choix de Visura, étude D5 (§ 3sexies) |
| Écart-type d'une mesure de bloc | 0,02 m | `JOIN_PRIOR`, `src/dessus-cv.js:614` ; banc |
| Coupure robuste | 3 écarts (1,4826 × médiane + 5 mm), 6 passes, 16 mesures au moins | `alignJoin`, `src/dessus-cv.js:950-970` ; banc |
| Limites des corrections d'une voisine | 1,2 m, 1,2 m, 3°, 3°, 12 cm, 3° | `LIM` du banc (`JOIN_LIMIT`, `src/dessus-cv.js:615`, 6 cm en hauteur) |
| Écart de photos bien calées | 5,5 cm au plus | étude D5 (§ 3sexies) : pire écart au bord, ligne droite, a priori divisé par 10 |
| Limite des corrections de la photo affichée | 3° en tangage et en roulis | choix de Visura |
| Pas de la jacobienne | 2 cm, 2 cm, 0,05°, 0,05°, 1 cm, 0,05° | banc de l'étude D4 (`jac`) |
| Tours de l'ajustement | 2 | banc de l'étude D4 (`ajuster`) |
