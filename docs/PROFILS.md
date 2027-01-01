<!-- SPDX-FileCopyrightText: 2026 Cédric COCHART -->
<!-- SPDX-License-Identifier: GPL-2.0-or-later -->

# Profils en travers et en long : étude

Date : 19/12/2026. Étude validée par l'auteur le jour même (choix au § 7) ; lot P1 fait. Référence : le site `web-measures`
(`py/web_chutes.py`, `src/profil*.js`, `src/nuage.js`, `docs/calculs/03-profil-en-travers.md`,
`docs/guide/03-chute-et-devers.md`).

Consignes de l'auteur : le travers d'abord, le long ensuite ; garder tous les éléments des graphiques, même en
plusieurs étapes ; le réglage fin des bords par les curseurs de la carte est important.

## 1. Ce que fait le site

1. La route de la photo : tronçon BD TOPO au sol, à 15 m au plus, orienté comme la trajectoire (45° près), prolongé
   de 60 m de chaque côté par les tronçons du même nom.
2. Cinq travers, à −10, −5, 0, +5 et +10 m ; un point de terrain tous les 0,5 m, depuis la caméra si la séquence est
   vérifiée, sinon depuis l'axe. Terrain LiDAR HD, RGE ALTI en secours.
3. Par côté : bord de chaussée, chute, talus, arrêt là où le terrain remonte de 1 m.
4. Dévers de la plateforme, moyenne des travers (LiDAR HD seulement).
5. Profil en long sur ±50 m, un point tous les 2 m, le long de la trajectoire, sinon de l'axe.
6. À la demande, « Analyse fine » : nuage de points LiDAR HD autour du travers.

## 2. Inventaire des graphiques

La colonne « Lot » renvoie au paragraphe 6. Rien n'est abandonné.

### 2.1 Profil en travers

| Élément | Détail | Lot |
|---|---|---|
| Terrain de la photo | trait brun, terre remplie dessous | P2 |
| Autres travers | ±5 et ±10 m, pointillés gris | P2 |
| Travers de la mesure | trait gris plein et « travers à +5 m » si la chute ou le talus n'est pas sur celui de la photo | P2 |
| Grille et axes | distances (2 ou 5 m), hauteurs, ligne 0, « ← gauche », « droite → », « distance à la caméra » ou « à l'axe » | P2 |
| Échelle | la même en hauteur et en distance, cadre conservé quand un réglage change | P2 |
| Plateforme | bande grise entre les bords, « plateforme 6,8 m » | P2 |
| Dévers de la plateforme | « dévers 3 % → », « toit 2 % » ou un chiffre par demi-chaussée | P2 |
| Bords | trait plein « bord » (mesuré) ou tirets « bord supposé » ; « rupture de pente », « travers voisins » ou « largeur type » | P2 |
| Chute | repère horizontal, flèche orange, « chute 2,4 m » ou « chute ≥ 2,4 m », « (recalée) » ; départ réglé sur le terrain au survol, arrivée sur sa droite verticale | P2 |
| Talus | droite rouge, « dévers 45 % », « talus » puis « paroi » en deux parties, « (recalé) » | P2 |
| Caméra | point bleu à sa hauteur de prise de vue, avec son trait, à l'échelle du graphique | P2 |
| Séparateur | petite barre verticale et son nom | P2 |
| Source | « Mesure LiDAR HD », « altitudes à ±… m » | P2 |
| Avertissements | carrefour à 12 m au plus ; abords d'un pont, ou sur le tablier | P2, ponts en P5 |
| Accotements | trait jaune pâle, nom, flèche double et largeur, 3 m par défaut | P3 |
| Poignées du talus | haut et pied, glissés sur le graphique, pente provisoire | P3 |
| Survol | trait vertical, point sur le terrain, distance, position par rapport au bord, hauteur ; chute ou talus mis en évidence | P2 |
| Clé de lecture | un échantillon et un mot par élément dessiné | P2 |
| Légende en clair | résultats par côté et lecture de chaque élément, repliable | P2 |
| Eau BD TOPO | cours d'eau (triangle bleu nommé), surfaces traversées (bande bleue nommée, toponyme de la surface ou du cours d'eau qui la traverse) | P4 |
| Tablier | plateforme lue dans le nuage LiDAR HD, bordures et dévers compris ; à plat à l'altitude du tablier (RTK, culées ou pente) tant qu'il n'est pas lu ; au-dessus du fond franchi dessiné dessous ; hauteur de chute cotée du tablier au point le plus bas du fond sous la plateforme | P5, cotation ajoutée après P6 ; bloc de béton et garde-corps plus tard |
| Herbe | pointillé vert clair posé sur le terrain | P6, fait |
| Végétation | ligne vert forêt de hauteur maximale, lissée | P6, fait |
| Canopée | « canopée +18 m » si elle sort du cadre, un texte par côté ; dite à la légende | P6, fait |
| Lignes blanches | petits carrés blancs sur la plateforme, à l'intensité du retour laser | P6, fait |
| Surface de l'eau | ligne bleue lue dans le nuage, au niveau du jour du relevé | P6, fait |
| Séparateur du nuage | remplace celui du relief | P6, fait |

### 2.2 Profil en long

| Élément | Détail | Lot |
|---|---|---|
| Terrain | trait brun, terre remplie ; hauteurs ×2 fixes, de 160 à 480 px de haut | P4 |
| Bande des travers | bande pâle de −10 à +10 m, graduations aux travers, la photo plus marquée | P4 |
| Grille et axes | −50 à +50 m, 0 = sol sous la caméra, « sens de la photo → », ce qui a été suivi | P4 |
| Pente | étiquette violette ; titre « montée de 3,1 % » | P4 |
| Cassure nette | une pente par partie, petit trait à la limite, « puis » dans le titre | P4 |
| Point 0 | pointillé vertical jusqu'à la hauteur de la caméra | P4 |
| Carrefours, fin de route | voies en clair (« l'impasse de l'Abreuvoir »), nom au-dessus du cadre, pointillé jusqu'au terrain | P4 |
| Cours d'eau franchis | triangle bleu et nom au-dessus du cadre, pointillé bleu jusqu'au terrain | P4 |
| Creux comblé | tirets et nom | P5 |
| Pont | nom, tablier en trait plein, source du tablier en légende | P5 |
| Fond sous le pont | remplissage clair, bleu au seul creux en eau, toujours dans le cadre ; « terrain naturel » ou « surface de l'eau » | P5 |
| Tunnel | tirets et nom | P5 |

### 2.3 Carte, commandes et export

| Élément | Lot |
|---|---|
| Carte : travers de la photo, autres travers en gris, pied de chute, talus | P2 |
| Carte : curseurs des bords | P3 |
| Carte : curseurs verts des accotements | P3 |
| Bouton « Profil en travers » : lance ou abandonne le calcul, ouvre ou ferme ; raison dite en cas d'échec | P2 |
| Titre : route, PR et commune de la photo | P2 |
| Réglette « Jusqu'à » (5 à 30 m, pas de 5 m, 10 m par défaut) | P2 |
| « Bords automatiques » (remet bords, accotements, talus et chute) | P3 |
| Options retenues, une case par élément, grisée sans objet | P2, complétées à chaque lot |
| Coupes à ±5 et ±10 m, retirées du dessin et du calcul | P2 |
| « Autoriser le profil sur les ponts », décochée par défaut | P5 |
| Agrandir le graphique, replier la légende | P2 |
| Vue du dessus allumée et bords gardés à l'ouverture | P3 |
| « Analyse fine » avec avancement, bilanciel réseau, grisé une fois faite | P6, fait |
| PNG (graphiques, titre, légende), à la hauteur utile des graphiques | P7, fait |
| PDF A4 paysage vectoriel d'une page (travers et long), QR code et adresse de la photo | P7, fait |

## 3. Regard critique sur le calcul

La méthode est bonne et a été réglée sur des photos réelles : elle est reprise avec ses seuils. Six points à changer.

1. **Le recalage fin n'agit pas sur la chute.** Le bord se règle au centimètre, mais chute et talus repartent du point
   de terrain le plus proche, tous les 0,5 m. Essai sur le code du site (chaussée plate, talus à 50 % dès 3 m) : le bord
   passe de 3,26 à 3,74 m, la chute reste à 3,25 m au lieu d'aller de 3,37 à 3,13 m, et son pied est dessiné jusqu'à
   26 cm à côté. → Interpoler le terrain au bord exact.
2. **La largeur type est arrondie à la grille.** Sans rupture de pente, une route de 5,5 m est dessinée à 5,0 m et une de
   3,5 m à 3,0 m (même essai, depuis l'axe). → Poser le bord supposé à sa vraie distance.
3. **Le calcul attend le lâcher du curseur.** En Rust, il peut être refait à chaque image : graphique, chute et dévers
   suivent le curseur pendant le glissement.
4. **La réglette et les coupes relisent le terrain.** → Lire une fois les cinq travers jusqu'à 30 m (environ 680 points
   au lieu de 320, en une requête : le service en accepte plus de 1 100, vérifié le 19/12/2026) ; réglette et coupes
   deviennent immédiates. Aux limites du LiDAR HD, le RGE ALTI ne sert que s'il manque un point dans la distance examinée.
5. **Travers au bout de la route.** Au-delà du dernier tronçon, les travers se superposent et comptent plusieurs fois
   dans les médianes. → Les écarter.
6. **Incertitudes.** Le site écrit ±0,11 m (un écart-type). Visura affiche partout deux écarts-types. → ±0,2 m, et une
   incertitude sur la largeur. Le dévers reste arrondi au point.

Ajoutés pendant le lot P1 :

- la distance examinée s'arrête exactement à la valeur de la réglette, interpolée, et non au dernier point lu avant elle :
  sinon la chute sauterait tous les 0,5 m pendant le glissement d'un bord ;
- à hauteur de chute égale, le travers le plus proche de la photo est retenu, et non le premier lu ;
- une rue sans nom n'a pas d'« autre chaussée » : deux rues sans nom parallèles passaient pour une route à chaussées
  séparées ;
- incertitude de la largeur : ±0,4 m (deux bords lus à un pas de 0,5 m près, loi uniforme, deux écarts-types), donnée
  seulement si les deux bords sont lus dans le relief. Un calcul d'après le pas, pas une mesure : à vérifier sur des
  largeurs connues.

Limite connue, non corrigée : le relief ne voit pas un accotement de plain-pied, et les largeurs types sont des choix
prudents, non sourcés. C'est la raison d'être des curseurs.

## 4. Réglage des bords sur la carte

Repris du site :

- un trait cyan par bord, perpendiculaire à la coupe, prise plus large que le trait ; glissement le long de la coupe
  seulement ; écart de prise gardé, pas d'aimant ;
- molette : 1 cm, 10 cm avec Maj ; la carte ne zoome pas pendant ce réglage. Vers le haut, vers la droite de l'écran,
  comme les poignées de la mesure de largeur de Visura (le site fait l'inverse) ;
- étiquette pendant le geste : « bord droit : 3,42 m à droite de la caméra · largeur 6,84 m » ;
- limites : terrain lu, son côté de l'origine, 10 cm entre les deux bords ;
- curseur vert plus fin pour l'accotement : c'est sa largeur qui est gardée, il suit le bord ;
- bords gardés pour cette photo et cette coupe ; « Bords automatiques » les remet.

En plus :

- graphique recalculé pendant le geste, dans le même cadre ; les étiquettes suivent ce qu'elles nomment ;
- flèches du clavier (1 cm, Maj 10 cm) sur le curseur sous le pointeur ; ailleurs, elles tournent la photo ;
- annuler et refaire (Ctrl+Z, Ctrl+Y) avec les autres mesures, un glissement d'un coup ;
- mêmes curseurs sur le graphique, bords et accotements compris, les deux vues restent liées ;
- à l'ouverture du profil, la carte zoome sur la photo et la vue du dessus s'allume ;
- point de survol du graphique reporté sur la carte ;
- fonctionne dans la carte échangée et dans la carte détachée.

Travers en éventail : chaque travers est perpendiculaire à la route à son endroit, ils ne sont donc parallèles qu'en ligne
droite. Sur la D114B (`8ac65e45-426e-4beb-a638-63bf20d1d15b`), en épingle, l'axe de la BD TOPO tourne de 76° entre la photo et
+10 m. Vérifié le 19/12/2026 ; calcul inchangé.

## 5. Découpage du code

```
services/src/voirie.rs           tronçons et eau BD TOPO autour d'un point
coeur/src/profil/route.rs        route de la photo, prolongement, carrefours, autre chaussée
coeur/src/profil/travers.rs      points à lire, terrain lu, altitude interpolée
coeur/src/profil/bord.rs         bord, bombement, marches, séparateur, médiane des voisins
coeur/src/profil/chute.rs        chute, talus, rupture en deux pentes, talus et chute recalés
coeur/src/profil/plateforme.rs   dévers de la plateforme
coeur/src/profil/eau.rs          eau du travers (cours, traversées) et franchissements du long (P4)
coeur/src/profil/long.rs         profil en long, pente, cassure (P4) ; ouvrages.rs (P5)
coeur/src/profil/surface.rs      dessus d'un tablier lu dans le nuage : altitudes, bords
coeur/src/profil/nuage.rs        analyse fine du nuage : cases d'intensité, herbe, végétation, eau (P6)
services/src/nuage.rs            dalles COPC, hiérarchie, plages LAZ décompressées, cache (P6)
appli/src/profil/lecture.rs      route, position et terrain d'une photo, lus en tâche de fond
appli/src/profil/analyse.rs      analyse fine du nuage d'une photo, en tâche de fond (P6)
appli/src/profil/etat.rs         photos lues, profil calculé, réglages, bords recalés (P3)
appli/src/profil/preferences.rs  distance, coupes et éléments masqués, retenus d'une séance à l'autre
appli/src/profil/coupe.rs        travers entier et étendue du graphique
appli/src/profil/scene.rs        éléments à dessiner, sans egui : lignes, surfaces, textes
appli/src/profil/etiquettes.rs   placement des textes
appli/src/profil/dessin.rs       peinture de la scène dans egui, survol
appli/src/profil/legende.rs      résultats et lecture du graphique, en clair
appli/src/profil/fenetre.rs      fenêtre flottante : commandes, options, légende
appli/src/profil/trace.rs        tracé sur la carte
appli/src/profil/recalage.rs     bords, accotements, talus et chute réglés : valeurs par photo, limites
appli/src/profil/saisie.rs       geste commun : glisser, molette, flèches
appli/src/profil/curseurs.rs     curseurs de la carte
appli/src/profil/poignees.rs     poignées du graphique
```

- **Deux temps séparés** : `lire` (réseau, une fois par photo) puis `calculer(terrain, réglages)`, fonction pure.
  Réglette, coupes, bords, accotements et talus ne refont que le second.
- **Une seule scène** pour l'écran, le PNG et le PDF : pas de second dessin à tenir à jour.
- **Étiquettes** : seul le placement retenu par l'auteur (« enveloppe ») et celui de la chaussée sont repris ; les
  trois autres modes d'essai du site ne le sont pas.
- **Trajecta** : son graphique porte sur des vitesses et des seuils, rien à partager. Son calcul de dévers reste
  propre à ses modes ; Visura reprend celui du site.
- **Contrôle** : cas de référence tirés du Python (`tools/cas-reference.py`), essais du site repris, et des tests propres
  aux points du paragraphe 3, où l'écart avec le site est voulu.

Photos de comparaison avec le site, citées dans son code : `7af95369-e007-4f15-b189-a908a82a78c7` (D70, talus en deux
parties), `229abfcd-868c-4eca-bfc1-3979ca94d28f` (D70, bombement), `556607c2-418b-4878-848b-c9eaa438f820` (bombement),
`ab10b6f3-30af-4a2f-a950-1e6930dd4555` (D17), `d946f2cf-cddc-4476-a414-35aee429c05a` (D16, carrefour),
`83b5556f-0cb3-44d8-a41e-843ad0cddef1` (cadrage). Aucune n'a de mesure de terrain : la comparaison montre la fidélité
au site, pas l'exactitude.

## 6. Lots

| Lot | Contenu | À essayer |
|---|---|---|
| P1, fait | Lecture et calcul du travers, cas de référence | rien à l'écran ; comparaison avec le site ci-dessous |
| P2, fait | Graphique en travers, fenêtre, options, tracé sur la carte, survol | ouvrir un profil, changer distance et coupes |
| P3, fait | Curseurs des bords et accotements, poignées du talus, annuler | régler les bords sur la vue du dessus |
| P4, fait | Profil en long, pente, cassure, carrefours ; eau sur le travers et sur le long | une route en pente, un carrefour, un cours d'eau sous un pont |
| P5, fait | Ponts, creux comblés et tunnels du profil en long ; photo sur un tablier (option, avertissement, bords et mesures) | un pont réel, court et long |
| P6, fait | Analyse fine du nuage LiDAR HD : bouton avec avancement, herbe au sol, végétation, lignes blanches, eau et séparateur lus dans le nuage | herbe, lignes blanches, végétation |
| P7, fait | Export PNG double résolution et PDF A4 paysage vectoriel (une page, travers et long, police Inter, lien cliquable et QR code) ; profil en long à hauteur fixe `0,20` de la fenêtre ; réglage manuel du départ et de l'arrivée de la hauteur de chute sur le travers | enregistrer un profil en PNG et en PDF |

**Résultat de P1** (`cargo test -p coeur --test profil -- --nocapture`) : 60 scènes tirées au sort et les 6 photos du § 5,
chacune depuis la caméra et depuis l'axe, avec leurs tronçons et leur terrain réels. Bords et séparateurs identiques au
site ; chutes et talus identiques partout où les écarts voulus du § 3 ne jouent pas ; dévers égal à l'arrondi du site près.
Exemple d'écart voulu, photo `7af95369-e007-4f15-b189-a908a82a78c7`, à gauche, 10 m : « ≥ 3,00 m à 6,25 m du bord »
au lieu de 2,66 m à 6,00 m, le versant descendant encore. Durée du calcul complet : 0,06 ms, il peut être refait à chaque
image.

La lecture est prête dans `services` (`voirie::troncons_autour`, `altimetrie::altitudes_du_modele`) ; son appel en tâche de
fond vient avec le bouton, en P2. Hors option, une photo posée sur un pont est refusée avec la raison en clair ; ses
abords sont signalés.

**Choix faits en P2**, à revoir à l'essai :

- l'étendue du graphique vient du profil automatique avec tous ses travers : elle ne dépend que de la réglette, une case
  cochée ne déplace rien ; elle contient tout ce qui est mesuré sur chaque travers, donc un peu plus que la réglette ;
- « dévers » est réservé à la route ; le talus s'appelle « talus » ou « paroi » sur le graphique ;
- fenêtre ouverte, le profil suit la photo affichée depuis 0,8 s ; rien n'est lu pendant la lecture d'une séquence, et les
  dix dernières photos lues restent en mémoire.

**Choix faits en P5**, à revoir à l'essai :

- le fond sous un tablier est déduit de l'eau déjà lue autour de la photo (`Lue`), sans seconde requête BD TOPO (le site
  relit la BD TOPO sous chaque pont) ;
- le tablier vient, par ordre de préférence : du nuage LiDAR HD (points classés pont), de l'altitude RTK du sol sous la caméra (« altitude RTK de la photo » :
  la photo posée dessus, séquence vérifiée précise, raccordée aux culées lues — le site en exigeait deux, non vérifiées),
  des deux culées (« droite entre les culées ») ou d'une seule (« pente de l'approche prolongée ») ;
- un pont dont aucune culée n'est lisible reste un pont (il recouvre le creux comblé du terrain), sans tablier posé ;
- un tunnel dont une seule tête est dans la fenêtre est coupé : pas de terrain dessus ;
- sous un tablier (option « Autoriser le profil sur les ponts »), la route suit le pont et le terrain lu reste celui du
  fond franchi. Écart voulu avec le site (bugué sur cette fonction) : quand le MNT lit le fond, c'est le profil en long
  qui pose la plateforme des travers couverts à l'altitude du tablier — posée en l'air au-dessus du cours d'eau ou de la
  voie enjambée, qui reste dessiné dessous avec son remplissage ; chutes, talus et arrêts ne sont pas mesurés (ils
  décriraient le fond, pas la route portée), et la caméra est à sa hauteur au-dessus du tablier (celle de la campagne ou de la séquence ;
  seule une hauteur tirée de la photo elle-même, prise depuis le fond, est diminuée de l'écart). Quand le MNT lit le tablier lui-même (pas de creux dessous), le pont
  ne change rien : travers mesurés normalement sur le relief ;
- bords, séparateur et dévers sur un tablier : lus dans les points classés pont du nuage (`surface.rs`), que la fiche du pont
  lit déjà pour la hauteur de chute ; le profil s'affiche d'abord sans eux, bords à la largeur type et dévers non mesuré,
  puis se refait à leur arrivée. Le fond franchi ne sert jamais à les chercher, ni les travers à terre (l'accotement ne
  donne pas la largeur du pont). Un tablier garde sa largeur : chaque travers réunit 10 m de pont, et un travers non lu
  reprend les bords des autres.
  Essai du 26/12/2026 sur 60 ponts de 3 à 16 m à une chaussée, tirés au sort en Côte-d'Or : le MNT lit le fond franchi sous
  42 d'entre eux, tous ont des points classés pont, et les 84 bords sont lus. Écart moyen à 31 bords relevés à l'œil dans le
  nuage : 0,13 m, contre 0,81 m pour la largeur type. Le niveau déduit des culées était déjà bon : 0,02 m d'écart médian
  avec le nuage, 0,24 m au plus ;
- au bout d'un pont de biais, un travers n'est lu que d'un côté : l'autre bord prend la largeur du reste du tablier, et ce
  travers n'entre pas dans le dévers ; un seul travers lu en entier suffit, il réunit déjà 10 m de pont ;
- la légende dit « chute non mesurée » de chaque côté, jamais « pas de chute » ;
- l'analyse fine, sur un tablier, prend pour sol ses points classés pont et écarte ce qui est dessous, sauf l'eau ; sans cela,
  elle échouait faute de sol sous la photo. L'herbe et les lignes blanches se posent sur le tablier ;
- les culées d'un pont plus long que la fenêtre sont lues en plus, hors fenêtre (`lectures_en_plus`, porté du site) ;
  une coquille les perdait au montage des lectures : le pont du D968 n'avait ainsi aucun tablier posé ;
- le nom du pont (toponyme de nature « Pont » de la BD TOPO, posé au milieu du pont) remplace le mot « pont » au
  profil en long et se pose au-dessus du tablier au travers ; sans toponyme, le mot générique reste. La couche
  `toponymie` du WFS n'a pas tous les ponts (le pont de la Saône du D968 n'y est pas) ;
- au travers, les étiquettes posées sur le fond franchi (l'eau traversée, le cours d'eau) ne montent pas au-dessus du
  tablier : elles s'écartent sur les côtés où le terrain laisse la place ; sous un pont trop bas pour elles, elles passent
  au-dessus, reliées, sans recouvrir le tablier ;

La hauteur de chute des ponts (fiche du pont, `py/web_ponts.py`) a été recontrôlée sur les mêmes 60 ponts : terrain et nuage
s'accordent à 0,35 m au plus (écart médian : 0,04 m tablier déduit, 0,10 m tablier lu). Sa logique est gardée.

À vérifier avant d'ajouter une dépendance, sous Linux et Windows : lecture COPC et LAZ en Rust pur (P6),
PDF vectoriel avec police intégrée et QR code (P7) : `krilla` (`simple-text`, Rust pur via `rustybuzz`) et `qrcode` (`default-features = false`), avec `tiny-skia` et `ab_glyph` pour le PNG. Aucune dépendance C ajoutée.

## 7. Choix de l'auteur (19/12/2026)

1. **Place du graphique** : fenêtre flottante, déplaçable et redimensionnable, comme sur le site. Décidé à l'essai de P2 :
   le panneau en bas de la grande zone, choisi d'abord sur maquette, ne convenait pas sous la visionneuse.
2. **Bords réglables aussi sur le graphique** : oui.
3. **Terrain lu une seule fois, jusqu'à 30 m** : oui.
4. **Incertitudes à deux écarts-types** : oui.
5. **À l'ouverture**, vue du dessus allumée et bords gardés : oui.
