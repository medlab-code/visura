<!-- SPDX-FileCopyrightText: 2026 Cédric COCHART -->
<!-- SPDX-License-Identifier: GPL-2.0-or-later -->

# Mesure en largeur

Une droite au sol, devant le véhicule et perpendiculaire à la route, avec deux bords réglables dans la photo. Portage de
« Largeur dans la visionneuse » du site (`src/largeur.js`, `py/web_largeur.py`, `docs/calculs/04-largeur-visionneuse.md`
de `web-measures`). La photo est calée comme pour la vue du dessus (`docs/VUE-DU-DESSUS.md`), dont la pose, le relief et
l'incertitude servent ici sans changement.

## 1. Étude de précision (19/12/2026)

Calcul d'erreur linéarisé, pas des mesures : caméra à 1,93 m, droite à 5 m, véhicule sur sa voie (bords à −5,25 et +1,75 m
pour 7 m), GPS RTK (5 cm entre photos), tangage à 0,2°, roulis à 0,94° dont 0,8° commun aux photos, hauteur à 4 cm, sol à
2 cm, pointé à 0,06°. Un écart-type :

| Largeur | Une photo | Deux photos (5 et 10 m), bord continu | Deux photos, même point net |
|---|---|---|---|
| Voie de 3,5 m | 8 cm | 8 cm | 4 cm |
| Chaussée de 6 m | 21 cm | 20 cm | 7 cm |
| Chaussée de 7 m | 27 cm | 25 cm | 8 cm |

- Parts prises seules, 7 m : roulis de 1°, 22 cm ; hauteur de 4 cm, 14 cm ; tangage de 0,2°, 6 cm.
- Un roulis commun déplace un bord continu de la même quantité vu de toutes les photos, `δ (H + s² / H)` : deux photos
  d'accord ne prouvent pas que la largeur est juste. Il ne se voit que sur un point net, reconnu le long de la route.
- Sans RTK (30 cm entre photos), le gain du point net est bien plus faible : 20 cm au lieu de 27 pour 7 m.
- Essais du site sur l'A38 : écarts-types de 2,8 à 4,0 % (`docs/VUE-DU-DESSUS.md` § 3ter), soit 20 à 28 cm pour 7 m.

## 2. Choix de l'auteur (19/12/2026)

1. La mesure entre dans la liste dès le premier bord déplacé, reste réglable et s'annule comme les hauteurs (le site
   demande de la valider).
2. Au changement de photo, la largeur en cours reste dans la liste, à sa place au sol, et une nouvelle droite est proposée
   devant la photo affichée, que l'outil soit actif ou arrêté à ce moment (révisé le 23/12/2026 : la droite restait en
   cours, hors de vue si la nouvelle photo était loin). « Annuler » suit la même règle.
3. Incertitude affichée à deux écarts-types, comme la vue du dessus.
4. Photo non calée : droite rouge, mesure permise.
5. Une lecture du relief par photo mesurée ; aucune image HD de plus pour les voisines.

## 3. Conception

**Saisie** : la photo du dernier réglage, la droite au sol (centre géographique et cap de la route à cet endroit) et la
direction brute de chaque bord dans cette photo. Le reste se recalcule : une pose qui change (recalage, réglettes) déplace
les bords en mètres, pas dans l'image. Régler un bord depuis une autre photo rattache la mesure à cette photo, les deux
bords étant relus à l'endroit où ils y sont dessinés.

**Lots** :

- L1, calcul (`coeur::largeur`) : la droite, sa projection dans une photo posée et l'inverse, l'incertitude ;
- L2, outil : bouton ↔, bords et loupe, profondeur, rotation, tracé sur la carte, calage sans afficher la vue du dessus ;
- L3, seconde photo : mêmes points nets pointés dans deux photos, seulement si les essais de L2 confirment que le roulis
  domine.

## 4. L1, calcul (réalisé le 19/12/2026)

`coeur::largeur` (`crates/coeur/src/largeur.rs`), sans entrées-sorties ni dépendance nouvelle : butées de la distance, cap de
la route à la droite (interpolation de `_nose_axis_at`), `Droite` (construction devant une photo, point à un décalage,
rotation autour d'un point, avance), `PhotoPosee` (direction brute d'un décalage, décalage du point le plus proche en
angle d'une direction brute, incertitude à deux écarts-types). L'incertitude réutilise `erreur_sur_une_photo` de la vue
du dessus (rendue `pub(crate)`, résultats inchangés), sans sa condition « dans la vue ».

Écarts au site :

- la droite est cherchée par angle (sinus et cosinus par produits vectoriel et scalaire) puis affinée au dixième de
  millimètre, au lieu d'une table de points tous les 5 cm ; elle ne garde aucune table ;
- le relief vient d'une `Grille` centrée sur la photo (dénivelé = altitude de la grille moins `niveau_sol`), pas d'une
  lecture tous les 0,5 m le long de la droite ; sans grille, sol plat ;
- la rotation garde le décalage du point pivot (le site tourne toujours autour du décalage 0) ; l'angle est borné à ±45° ;
- le cap de la route est ramené dans [0, 360[ ; la distance est bornée dans `Droite::devant_la_photo`.

Deux lectures d'un bord :

- pendant le réglage, le point de la droite le plus proche du pointeur (`decalage_de_la_direction`, comme le site) ;
- quand la pose change, le rayon du bord est suivi jusqu'au sol puis ramené sur la droite le long de la route
  (`decalage_du_bord`), parce que le bord est parallèle à la route. Le site reprend ici aussi le point le plus proche
  (`offsetOfDirection`) : sur l'exemple du document 04, un rayon qui touche le sol à 1 m de la droite change la largeur de 0,7 m
  (8,12 m contre 8,81 m).

Non vérifié :

- l'exemple du document 04 (bandes à −2,50 et +5,50 m, roulis de 3,5°, tangage de +0,5°, d = 4,4 m, H = 1,93 m, verticale
  prise de niveau) : la lecture latérale (point où le rayon coupe le sol) donne −2,166 et +6,646 m (8,81 m) contre −2,16 et
  +6,68 m (8,85 m) au document : 6 mm à gauche, 3,5 cm à droite, cause non trouvée (un arrondi du roulis à 0,1° n'en explique
  qu'une partie). Le signe qui s'en approche est une composante `droite` de −3,5° de la verticale vraie (roulis de +3,5° au
  sens de `PoseDessus::tangage_et_roulis`) ; le roulis « −3,5° » du document suit donc le signe contraire de Visura ;
- la valeur de l'écart minimal entre bords (0,10 m) n'est qu'une constante, appliquée par l'appelant ;
- aucune comparaison avec des bords relevés sur place.

## 5. L2, outil (réalisé le 19/12/2026)

Fonctionnement :

- `vue_dessus.rs` : un drapeau `demander_le_calage` (posé à chaque image par `main.rs` quand l'outil est actif) fait avancer
  la scène sans l'afficher, après 0,7 s d'affichage (`ATTENTE_PREPARATION`, celle de la hauteur). Ni rendu, ni carte, ni
  demande de tuiles HD des voisines. `photo_calee()` donne photo, pose, maillage et état : en cours, calée, non calée.
- `mesure_largeur.rs` : état, gestes et annulation (portés par `Mesures`, avec les hauteurs et les mesures de la carte). La
  largeur entre dans la liste au premier bord déplacé ; un réglage depuis une autre photo la rattache à celle-ci ; une pose ou un
  relief qui change relit les bords (`decalage_du_bord`) sans geste d'annulation.
- `dessin_largeur.rs` : projection, gestes, dessin, loupe (`loupe.rs` est devenu générique : `Loupe`, `Visee`, `Traits` ;
  `LoupeHauteur` sert la hauteur). La loupe agrandit l'écran (même perspective, autour du point visé) au lieu de recentrer la
  vue : une ligne y garde son inclinaison. `panneau_largeur.rs` : panneau, liste. Bouton « ↔ » dans la barre de la
  photo, « ↔ Largeur » près de « ↕ Hauteur » sans photo. Carte : trait entre les bords (vert si calée, rouge sinon), curseurs rouges
  à ses bouts, et droite fine en cours.
- `coeur/largeur.rs` : ajouts pour les gestes (`avance_vers_la_direction`, `metres_par_pixel_hd`, `Droite::rotation`,
  `Droite::tournee_a`), avec tests.

Écarts au site et choix de Visura :

- exclusion avec la hauteur seulement : la hauteur n'étant pas exclusive avec les outils de la carte, la largeur ne l'est pas
  non plus ; pas de traitement particulier d'Échap (la hauteur n'en a pas) ;
- profondeur : la droite glisse le long de son cap (`avancee`), puis la rotation par rapport à la route est réappliquée au cap
  de la route du nouvel endroit ; butées de `bornes_de_la_distance` ;
- rotation : pivot à 0 m ; glisser vers la droite de l'écran = sens horaire (valeur négative) ; 0,1° par point, Alt : ×0,1 ;
  la valeur est absolue (±45° par rapport à la route), donc le cumul est borné ;
- molette : un pixel HD par cran, signe suivant le sens du décalage à l'écran ; les crans proches (0,3 s) forment un geste, et
  la photo ne zoome pas pendant ce temps (egui étale le défilement sur plusieurs images) ; poignée tenue, la molette l'écarte
  du pointeur et le glisser garde cet écart ;
- la droite proposée, tant qu'on n'y touche pas, suit la photo affichée ; les directions gardées pour relire les bords sont
  celles des poignées, pas du pointeur ;
- la rotation affichée est celle par rapport au cap de la route de la photo affichée : après un changement de photo en virage,
  elle peut afficher une petite rotation qui n'est pas un geste.

Non vérifié :

- essayé à l'écran par l'auteur le 19/12/2026 (loupe, molette, carte), mais aucune largeur comparée à une valeur connue ;
- `EtatCalage` n'attend pas `preparations.en_cours` ; l'état « en cours » doit finir (terrain lu ou échec, raccords décidés,
  voisine prête ou en échec) mais la fin n'est pas essayée sur de vraies photos ;
- le test de vue du dessus s'appuie sur des scènes construites à la main (pas de `avancer` complet : il lit le réseau) ;
- « la visionneuse ne tourne pas pendant le geste » est établi par la valeur rendue de `saisir`, pas dans la visionneuse.
