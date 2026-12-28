<!-- SPDX-FileCopyrightText: 2026 Cédric COCHART -->
<!-- SPDX-License-Identifier: GPL-2.0-or-later -->

# Simulation d'aménagements : plan

Date : 28/12/2026. Statut : S0 à S4 faits. Branche : `simulation`, issue de `dev`.

Montrer un projet de signalisation (marquage au sol, panneaux et mâts) dans une photo Panoramax, pour une présentation :
une image fixe avant/après. Les dessins viennent du dépôt `medlab-code/ressources-iisr`.

## 1. Décisions de l'auteur (28/12/2026)

- Utilisateurs : l'auteur et ses collègues, chaque semaine.
- Cas type : bande cyclable en bord de route, sur l'enrobé existant, avec ses panneaux `C113` et `C114`.
- Résultat : une image fixe avant/après, pas une vue à 360°.
- Réalisme : un élu comprend le projet et voit son insertion dans le paysage. Le rendu de l'essai (§ 2) suffit.
- Panneaux directionnels à texte libre : pas dans l'immédiat.
- Réglementation : valeurs préremplies et alertes, jamais de blocage.

Hors de la première version : élargissement de chaussée, potences et portiques, vidéo, IA générative (elle peut inventer
du décor).

## 2. Ce que l'essai a montré

Essai jetable en Python (28/12/2026), sur une photo HD d'une route départementale droite et dégagée : rive effacée, axe
déplacé avec ses flèches, ligne `T3` de 5u, figurines vélo et `C113` sur mât.

- Les traits de rive `T2` (3 m, vide de 3,50 m) suffisent à caler le sol : écart de 1,5 pixel HD au plus sur 100 m environ.
- Copier l'enrobé voisin efface bien une ligne. Les reprises de couleur obligent à pouvoir choisir la zone copiée.
- À corriger : arrêt net de la ligne à 100 m, peinture trop uniforme, bleu du panneau trop vif, ombre détachée du mât.

### 2.1 Lot S0 : quatre photos difficiles (28/12/2026)

Photos du Département, choisies pour l'essai : virage en descente, rue avec véhicules garés, route étroite sans marquage,
virage à l'ombre des arbres. Script jetable.

**Sol.** Vérité : les traits `T2` de la première photo, sur une route plate, caméra supposée à 1,93 m.

| Méthode | Erreur de distance |
|---|---|
| Sans calage | 45 m à 100 m |
| Tangage calé sur les traits, sol plat | moins de 1 m jusqu'à 100 m |
| Tangage calé sur les traits, relief LiDAR HD lissé à 5 m | moins de 1,5 m jusqu'à 100 m |
| Tangage qui rend les deux bords parallèles | largeurs constantes à 2 % près environ sur trois photos, mais distance fausse de 16 % (24 m au lieu de 29) dans le virage, contrôlée par un joint d'enrobé revu de près ; échec à l'ombre |

Une première version de ce tableau donnait jusqu'à 12 m d'erreur avec le LiDAR. La cause était l'ajustement, pas le relief :
calé sur les écarts entre traits successifs, le calcul s'arrête sur une mauvaise solution ; calé sur les **distances
cumulées**, le même relief est juste. Contrôle sur une seule route, plate et droite.

Essai de S1 dans l'application, même photo, sept traits cliqués : le tracé parallèle suit le bord opposé jusqu'à 60 m, pour
une chaussée de 7,10 m ± 0,19 m (l'essai jetable donnait 6,8 m ± 0,3). Au loin, une hauteur de caméra connue à 5 cm près
laisse jusqu'à 5 m d'erreur de distance à 100 m : l'incertitude affichée la couvre.

L'affinage est donc indispensable au loin. Les bords parallèles ne servent que de repli : la largeur d'une route varie. Les
distances des trois autres photos ne sont pas contrôlées.

**Rendu.**

| Cas | Tient | Casse |
|---|---|---|
| Virage | Axe effacé et déplacé, bande qui suit la courbe | Bavure d'effacement contre le capot |
| Rue | Ligne derrière les voitures et assombrie dans leur ombre | Contours des voitures entièrement tracés à la main |
| Sans marquage | Lignes de rive des deux côtés | Panneau dans le feuillage : le masque fait collage |
| Ombres | Les taches d'ombre traversent la peinture, bords nets | Traits ternes et bleutés à l'ombre, à peine visibles au-delà de 30 m |

## 3. Principe

Tout est placé sur le **sol en mètres**, jamais en pixels. La photo d'origine n'est pas modifiée : la simulation est une
liste d'objets, redessinée à chaque réglage.

Ordre du dessin, chaque couche sur la précédente :

1. photo d'origine, le véhicule masqué s'il est actif (copie lue par les couches suivantes) ;
2. effacements ;
3. peinture (lignes, figurines, flèches), sur l'enrobé après effacement ;
4. ombres des mâts et des panneaux ;
5. mâts et panneaux, du plus loin au plus proche ;
6. masques : la copie de la photo revient devant (branche, voiture, herbe).

Véhicule visible et de contour relevé : effacements et peinture sont coupés à ce contour.

### 3.1 Sol

La vue du dessus lit le relief à ±25 m et n'en montre que ±15 m. La simulation doit aller à 100 m environ.

- Départ : pose déjà calculée (`coeur::dessus::pose`) et relief LiDAR HD, lu dans un couloir le long de la route plutôt
  que dans un carré plus grand.
- Relief lissé à 5 m le long de la route (§ 2.1), avec son dévers.
- Affinage du tangage, par ordre de préférence :
  1. une ligne à traits réguliers, désignée avec son type ;
  2. un point du sol (joint, reprise d'enrobé) visé dans deux photos, avec la triangulation existante ;
  3. les deux bords supposés parallèles, signalé comme approximatif.
  S1 ne fait que la première ; les deux autres viendront avec un cas réel sans marquage régulier.
- Repli : sol plat, avec un avertissement.
- Au-delà de la distance où le sol est fiable, la peinture s'arrête en fondu et l'interface le signale.

### 3.2 Ligne de référence

L'utilisateur clique quelques points du bord de chaussée ; une courbe lisse les relie. Chaque objet linéaire se place à un
**décalage** de cette courbe, et à une **abscisse** le long d'elle.

La courbe passe par les pixels cliqués, puisque le même sol sert dans les deux sens. Une erreur du sol ne décolle donc pas
la ligne de la route, mais elle fausse les largeurs au loin.

### 3.3 Objets

| Objet | Réglages |
|---|---|
| Ligne | type (`T1`, `T2`, `T3`, `T4`, continue), largeur en « u », valeur de u, décalage, début et fin |
| Bande cyclable | largeur, côté, figurines et leur intervalle ; crée la ligne `T3` 5u et les figurines `D1` |
| Figurine, flèche | motif, décalage, abscisse, sens |
| Effacement | ligne suivie, largeur, début et fin, décalage de la zone copiée |
| Panneau | modèle, gamme, pied du mât, hauteur, orientation, support |
| Masque | contour tracé sur la photo, propre à une photo |

**Axe calé au milieu** (demande de l'auteur, 28/12/2026, lot S3) : une ligne peut se placer au milieu de la largeur laissée aux
voitures, entre la ligne de la bande cyclable et le bord opposé, ou entre les deux bords sans bande. Elle suit la route qui change
de largeur et se recale quand la bande est élargie. Elle demande le bord opposé, cliqué ou supposé parallèle.

Une ligne effacée puis repeinte ailleurs reste deux objets : pas d'objet « ligne déplacée » tant que l'usage ne le demande
pas.

### 3.4 Effacement

La bande qui couvre l'ancienne ligne est remplacée par l'enrobé lu à la même abscisse, à un décalage voisin : même
distance, donc même grain et même flou. La couleur est accordée aux deux flancs, et les bords sont fondus.

Près du véhicule, là où la source serait sous lui, elle avance le long de la ligne (10 m au plus) pour copier d'un seul
tenant l'enrobé qui la suit. La bande elle-même couvre aussi le sol sous le véhicule : le shader la coupe à son contour
quand il est visible, pas quand il est masqué.

Toute la bande est remplacée, pas seulement les pixels blancs : plus simple, et sans reste de bavure.

### 3.5 Peinture

La peinture **multiplie** l'enrobé de la photo au lieu de le couvrir d'un blanc fixe : ombres et teinte la traversent, le
grain est gardé en partie. Un réglage d'éclaircissement à l'ombre garde la peinture lisible. L'état « neuf » ou « usagé »
est un réglage. Les motifs de `marquage/` sont à l'échelle 1 unité = 1 cm.

### 3.6 Panneaux et mâts

- Taille : gamme normale d'après le dessin (échelle 1:5), les autres gammes par
  le rapport des cotes nominales (IISR 1re partie, art. 5-3 ; J4 : art. 9-2 D).
- Hauteur sous panneau : 1,00 m en rase campagne, jusqu'à 2,30 m en agglomération ; réglable.
- Mât : tube de 60 mm galvanisé ; deux sous un dessin de plus de 1,30 m. Dos du panneau gris uni, à la silhouette du
  dessin : le dépôt ne le fournit pas.
- Ombre : d'après la position du soleil à la date et à l'heure de la photo ; désactivable (ciel couvert).
- Accotement : le relief lu ne couvre que la chaussée. Le pied est au niveau de la chaussée prolongée, corrigé à la main
  (« Niveau de l'accotement », ±1,50 m).

### 3.7 Alertes

Sans jamais bloquer, avec la source de chaque valeur :

- **largeur restante pour les voies**, toujours affichée, avec son incertitude : une image crédible ne prouve pas que le
  projet tient dans la chaussée ;
- bord du panneau à moins de 0,70 m de la chaussée, ou support à moins de 2 m en rase campagne (IISR 1re partie, art. 8) ;
- `AB3a` et `AB4` avec un autre panneau qu'un panonceau sur le même support (même article ; `C20b` et `C20c` sont hors
  catalogue ; un dessin importé compte comme un panneau) ;
- hauteur sous panneau (art. 9 a et b), gamme miniature en rase campagne (art. 5-3), balises J1 à moins de 8 m les unes
  des autres (art. 9-2 B).

### 3.8 Ce que S2 a fixé

- Largeur d'une bande : du bord d'enrobé au bord proche de sa ligne, la ligne en plus.
- Le tracé de contrôle est parallèle au bord cliqué tant que le bord opposé ne l'est pas. Cliqué, ce bord le remplace : les
  largeurs sont mesurées selon la normale du premier bord, sans extrapolation hors des points cliqués.
- La ligne d'une bande ou d'une route se peint d'un bout à l'autre du bord cliqué ; ajouter un point au bord l'allonge. Le bout
  lointain finit en fondu, sauf si une fin est donnée.
- Un trait commence au droit de la caméra, ou au début donné.
- Une figurine tous les 25 m au départ : choix de l'essai S0, pas une valeur de l'IISR.
- Le shader calcule la part peinte de chaque pixel d'après sa place en mètres : pas de scintillement au loin.
- Alerte de largeur restante sous 2 × 2,50 m : repère de Visura, pas une règle.
- La peinture ne connaît pas encore le véhicule : une ligne proche peut passer sur le capot (masques, S3) ; « Véhicule masqué »
  recouvre la peinture qu'il touche.

### 3.9 Ce que S3 a fixé

- Un effacement se clique le long de l'ancienne ligne (deux points au moins) et appartient à sa photo ; 0,30 m de large au
  départ, au moins quelques texels au loin.
- Zone copiée automatique : ±0,55 à ±1,45 m, sur la chaussée ; la note compte le grain en travers, la teinte et
  l'éloignement, et un choix se garde par longs tronçons, qui se recouvrent de 1 m. Elle peut aussi être imposée.
- Sans contour relevé, rien n'est tenu pour caché par le véhicule : la zone copiée est alors à vérifier près de la caméra.
- « Axe au milieu » : le décalage se compte depuis le milieu de la chaussée hors bandes cyclables ; la place d'une bande
  s'annule en 20 m hors de son tronçon, et le dernier écart connu du bord opposé est gardé 10 m.
- Masques : contour cliqué, frange de 0,1°. Les points cliqués se glissent à la souris.
- Export : section « Export » du panneau, à l'aménagement, aux lignes à effacer et aux masques. 1920 × 1080 ou
  3840 × 2160 ; cadre : le plus grand rectangle 16:9 centré dans la photo affichée, montré au survol du bouton.
- « Avant » est la photo seule, « après » toute la simulation, même « Projet » décoché ; les deux suivent « Véhicule
  masqué » et la luminosité de l'écran. Rendu hors écran à la taille exportée, sans repère ni texte d'interface.
- Trois PNG dans le dossier des captures : `-avant`, `-apres`, `-avant-apres`, nommés d'après le lieu, sous un même
  numéro, sans rien remplacer. Bandeau au bas de chaque image : origine, mois, licence ; « Simulation, image retouchée »
  sur l'après. Étiquettes « Avant » et « Après » sur le côte à côte.

### 3.10 Ce que S4 a fixé

- Catalogue (`coeur::simulation::modeles`) : cyclables, vitesse, virages, priorité, panonceaux. `AB3a` avec son panonceau
  « Cédez le passage » ; les flèches M3 n'existent qu'en version large.
- Un panneau est un support : jusqu'à trois dessins de haut en bas, 2 cm entre eux ; une balise J1 ou J3 est seule, au sol.
- Il se pose à 2 m du bord cliqué, côté accotement, à 15 m. À droite de la chaussée il fait face à ceux qui avancent dans
  le sens de la référence, à gauche l'inverse ; « Retourner » change de sens. Tourné de 3° vers l'extérieur au départ.
- La souris saisit la silhouette et le pied suit, sans dépasser les bouts de la ligne de référence. En série : de 2 à 30
  exemplaires, vers l'avant.
- Couleurs des dessins remplacées par des teintes de photo de jour (`couleurs-signalisation.json`). Jamais
  plus nets que la photo.
- Image redressée : outil actif, la vue et l'export (avant comme après) tournent autour de leur centre pour que la
  verticale vraie y soit verticale (`Vue::roulis`) ; sans cela, des panneaux d'aplomb paraissent pencher quand
  l'appareil l'est. Case « Image redressée », cochée au départ.
- Ombres : au-dessus de 3° de soleil, jusqu'à 30 m du pied, force 50 % au départ ; elles assombrissent aussi la peinture.
  Ombres éteintes ou photo sans date : faces éclairées également.
- Dessin importé (SVG, PNG ou JPEG, 10 Mo au plus), gardé pour la séance : un SVG au 1:5 prend sa taille s'il fait alors
  0,20 à 6 m de large, sinon 1 m ; les textes d'un SVG ne sont pas dessinés.
- Les masques passent devant les panneaux comme devant la peinture.

## 4. Interface

- Mode « Simulation », ouvert par un bouton de la barre de la photo, grisé si la photo n'est pas à 360° ou n'a pas de cap.
- Panneau latéral : liste des objets (voir, masquer, supprimer), réglages de l'objet choisi, ajout.
- Dans la photo : poignées sur l'objet choisi, bascule avant/après.
- **Projet à plusieurs vues** : le début et la fin d'une bande sont rarement sur la même photo. La référence et les objets
  sont géographiques, partagés entre les vues ; effacements ajustés, masques, teintes et cadrage sont propres à chaque vue.
- Annuler et refaire ; enregistrement dans le dossier `.visura`.
- Export PNG à taille fixe (1920 × 1080 ou 3840 × 2160) : avant, après, et les deux côte à côte. Toujours avec la mention
  « Simulation », l'origine et la licence de la photo.

## 5. Code

- `coeur::simulation` : calcul pur, testé sur des scènes de synthèse. Un fichier par rôle : `sol`, `reference`, `lignes`
  (traits d'une modulation), `objets`, `panneau` (géométrie du panneau et du mât), `soleil`, `alertes`.
- `appli/src/simulation/` : état, outil, panneau latéral, rendu `wgpu` et ses shaders, export.
- Repris tels quels : `dessus::projection`, `dessus::pose`, `dessus::contour`, `photo::panorama`, la disposition du dossier
  de travail.
- Modèle à suivre : « Véhicule masqué » (`rendu_masque.rs`, `masque.wgsl`, `coeur::dessus::nappe`) dessine déjà un maillage du
  sol sur la photo, dans la visionneuse.
- L'export se rend hors écran, après l'arrivée des tuiles HD : la capture actuelle dépend de la taille de la fenêtre.
- SVG : `resvg` 0.50, déjà compilé par `egui_extras`, devient une dépendance directe. Rien d'autre n'est prévu.
- Rien de propre à la simulation dans `geo`, `services` et `interface`, partagées avec Trajecta.

**Dessins** : une sélection copiée dans `assets/`, à un commit fixé, avec un fichier `SOURCES.md` comme dans Trajecta
(licences `Etalab-2.0` et `SIL OFL 1.1`). « Importer un SVG » couvre le reste, dont les panneaux directionnels produits par
le générateur Python : pas de Python dans Visura. Le catalogue entier (environ 12 Mo de signaux) attendra un besoin constaté.

## 6. Lots

Chaque lot s'arrête sur une validation de l'auteur à l'écran.

| Lot | Contenu | Validé quand |
|---|---|---|
| S0 | **Fait le 28/12/2026** : essais jetables sur quatre photos difficiles (§ 2.1) | Affinage indispensable au loin ; distance contrôlée sur deux photos, rendu à valider par l'auteur |
| S1 | **Fait le 28/12/2026**, essayé aussi en virage par l'auteur : sol à 100 m, ligne de référence, tracé de contrôle dans la photo | La courbe suit le bord cliqué ; une largeur connue est retrouvée dans l'incertitude annoncée |
| S2 | **Validé le 28/12/2026** : lignes, bande cyclable, figurines, flèches ; largeur restante | La bande de l'essai est refaite et sa largeur se règle en direct |
| S3 | **Fait le 28/12/2026** : effacements, axe calé au milieu, masques, export avant/après d'une vue | L'image de l'essai est refaite sans script : **première version utile** |
| S4 | **Fait le 28/12/2026** : panneaux, mâts, ombre, alertes d'implantation, import SVG | `C113` et `C114` posés et accordés à la photo |
| S5 | Projet à plusieurs vues, dossier `.visura`, annuler et refaire | Un projet rouvert le lendemain se modifie et se réexporte |
| S6 | Finitions selon l'usage : aplat coloré, tampon pour ôter un panneau, catalogue plus large | À décider après usage par les collègues |

Le format des objets est sérialisable dès S1, pour que S5 n'oblige pas à le refaire.

### Essais automatiques

- `coeur` : sol de synthèse (plan, pente, bosse) et aller-retour pixel → sol → pixel ; longueurs des traits de chaque
  modulation ; position du soleil à midi solaire aux solstices et équinoxes, symétrie et lever ; chaque alerte de part et d'autre de son seuil.
- `appli` : rendu hors écran d'une scène de synthèse ; sans objet, l'image doit rester identique à la photo.

## 7. Risques

| Risque | Réponse |
|---|---|
| Sol faux au loin : la ligne flotte ou change de largeur | Affinage par les traits ou par un point visé dans deux photos ; fondu au-delà de la distance fiable |
| Ombres d'arbres sur l'enrobé copié | Zone copiée réglable ; sinon, choisir une autre photo |
| Véhicules sur les lignes | Masque tracé à la main |
| Image crue sur parole | Mention « Simulation » toujours présente, largeur restante affichée |
| Mode trop lourd pour les petites cartes graphiques | Redessin seulement après un changement, comme la vue du dessus |
| Écart croissant avec `dev` | Fusionner `dev` dans `simulation` à chaque fin de lot ; retour dans `dev` à partir de S3 |

## 8. À trancher par l'auteur

1. Panneaux de la première sélection : retenu en S4, cyclables, limitations de vitesse, virages et balises, priorité,
   panonceaux courants (§ 3.10) ; le reste s'importe.
2. Valeur de u (IISR 7e partie, § C) : 7,5 cm sur les routes à chaussées séparées ou à 4 voies de rase campagne, 6 cm sur
   les routes importantes, 5 cm sur les autres. Retenu en S2 : 5 cm au départ, au choix pour tout le projet. Quand le service
   ne connaît pas la valeur, les lignes existantes la donnent : une rive fait 3u, un axe 2u.
