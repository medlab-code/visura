<!-- SPDX-FileCopyrightText: 2026 Cédric COCHART -->
<!-- SPDX-License-Identifier: GPL-2.0-or-later -->

# Simulation d'aménagements : plan

Date : 28/12/2026. Statut : S0 à S4 faits, S5 et S6 écrits, à valider. Branche : `simulation`, issue de `dev`.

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
  1. une ligne à traits réguliers, dont Visura reconnaît l'espacement (§ 3.1.1) ;
  2. un point du sol (joint, reprise d'enrobé) visé dans deux photos, avec la triangulation existante ;
  3. les deux bords supposés parallèles, signalé comme approximatif.
  S1 ne fait que la première ; les deux autres viendront avec un cas réel sans marquage régulier.
- Repli : sol plat, avec un avertissement.
- Au-delà de la distance où le sol est fiable, la peinture s'arrête en fondu et l'interface le signale. Si le bord est
  cliqué plus loin, elle le suit jusqu'au dernier point de sa ligne. Un clic à plus de 200 m, juste au-dessus du sol,
  donne la direction de la ligne, qui s'arrête à 200 m ; seuls les clics dans le ciel sont ignorés.

#### 3.1.1 Espacement des traits (30/12/2026)

L'utilisateur ne sait pas nommer un marquage : on ne lui demande pas le type de la ligne. Les trois périodes (13 m, 6,50 m,
4,33 m) sont ajustées toutes ; la meilleure n'est retenue que si elle l'emporte nettement (Δχ² de 9 au moins), car une période
fausse fausserait les distances en silence. Essai par tirages, route plate, clics à 0,06°, 4 à 8 traits, 300 tirages par cas :

| Hauteur de caméra | Reconnu | Faux | Indécis |
|---|---|---|---|
| Connue à 5 cm (profil) | 91 à 100 % | 0 | 9 % au plus, à 4 traits |
| Connue à 10 cm | 85 à 100 % | 0 | 15 % au plus, à 4 traits |
| Supposée (30 cm) | 0 à 1 % à 6,50 m, 42 à 89 % aux autres | 1 sur 4 500 | le reste |

Avec des clics deux fois moins précis, jusqu'à 1 % d'erreurs. En cas d'indécision, le panneau demande un trait
de plus ou l'allure de la ligne, sur trois dessins à l'échelle (vides plus courts, égaux ou bien plus longs que les traits).
Un trait sur deux d'une ligne `T2` donne le même calage. Une ligne `T'3` (26 m) n'est pas reconnue.

### 3.2 Ligne de référence

L'utilisateur clique quelques points du bord de chaussée ; une courbe les relie. Chaque objet linéaire se place à un
**décalage** de cette courbe, et à une **abscisse** le long d'elle.

**Ligne redressée.** Passer par chaque clic fait onduler la peinture : 3 à 8 cm d'écart au premier plan se voient. Par
défaut, la ligne est donc la courbe la plus tendue qui reste à la précision d'un clic (5 cm d'irrégularité du bord et 0,1°
dans la photo) : une droite si elle convient, sinon une spline de lissage dont l'écart restant est repris huit fois pour ne
pas couper les virages (`redressement`). « Telle que cliquée » passe par chaque clic, pour un bord vraiment irrégulier. Le
choix vaut pour les deux bords de la vue ; les lignes à effacer passent toujours par leurs clics.

La courbe suit les pixels cliqués, puisque le même sol sert dans les deux sens. Une erreur du sol ne décolle donc pas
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

Deux façons, au choix de l'usager sur chaque ligne.

**Reboucher tout seul** (par défaut, § 3.12) : seuls les pixels de peinture de la bande sont reconstitués d'après les
alentours, le reste de la photo est intact. La peinture se trouve station par station, en clarté rapportée à la médiane
de l'enrobé des deux flancs : le seuil est à mi-chemin entre l'enrobé et les clairs de la ligne (80e centile), de sorte
qu'une reprise d'enrobé claire reste et qu'une ombre ne change rien. « Effacer toute la bande » (réglages fins) sert quand la peinture n'est pas trouvée
ou laisse des restes.

**Copier à côté** : la bande est remplacée par l'enrobé lu à la même abscisse, au décalage imposé, donc à même distance,
avec le même grain et le même flou ; la couleur est accordée aux deux flancs et les bords sont fondus. Cette méthode, à
décalage choisi seul, reste aussi le repli quand le rebouchage échoue ou sans image. Près du véhicule, là où la source
serait sous lui, elle avance le long de la ligne (10 m au plus).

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
  départ, au moins quelques texels au loin. En copie automatique, la bande se prolonge d'environ 1 m à chaque bout, sans
  dépasser la distance fiable (la recherche de peinture n'y ôte que de la peinture) ; ni en « toute la bande », ni en
  copie imposée. La bande rebouchée ne dépend pas de la distance fiable, va droit dans l'image jusqu'à un clic lointain
  et, là où elle fait moins de 10 pixels, est prise entière. Au bord d'une ombre, l'enrobé au soleil n'est pas pris pour
  de la peinture. Là où un trait n'a que quelques pixels, la reprise raccorde chaque ligne de pixels d'un bord à l'autre :
  les ombres en travers s'y poursuivent.
- Zone copiée automatique : ±0,55 à ±1,45 m, sur la chaussée ; la note compte le grain en travers, la teinte et
  l'éloignement, et un choix se garde par longs tronçons, qui se recouvrent de 1 m. Elle peut aussi être imposée.
- Sans contour relevé, rien n'est tenu pour caché par le véhicule : la zone copiée est alors à vérifier près de la caméra.
- « Axe au milieu » : le décalage se compte depuis le milieu de la chaussée hors bandes cyclables ; la place d'une bande
  s'annule en 20 m hors de son tronçon, et le dernier écart connu du bord opposé est gardé 10 m.
- Masques : contour cliqué, frange de 0,1°. Les points cliqués se glissent à la souris.
- Export : « Images à enregistrer », à l'étape Présenter. 1920 × 1080 ou 3840 × 2160 ; cadre : le plus grand rectangle
  16:9 centré dans la photo affichée, montré au survol du bouton.
- « Avant » est la photo seule, « après » toute la simulation, même « Projet » décoché ; les deux suivent « Véhicule
  masqué » et la luminosité de l'écran. Rendu hors écran à la taille exportée, sans repère ni texte d'interface.
- Trois PNG au choix par vue : `-avant`, `-apres`, `-avant-apres`, nommés d'après le lieu, sous un même numéro, sans rien
  remplacer ; dans le dossier des captures, ou dans celui choisi par « Changer… » (retenu dans les préférences). Bandeau au bas de chaque image : origine, mois, licence ; « Simulation, image retouchée »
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
- Penché d'un panneau : réglette de sa page, ±10° au dixième, positive vers la droite de l'image ; il tourne autour de son
  pied, face à la caméra. Elle corrige à l'œil ce que laissent la perspective d'une vue qui pique et l'aplomb imparfait de
  l'appareil. Partagée entre les photos du projet, inversée dans l'autre sens de circulation ; l'ombre n'en dépend pas.
- Image redressée : outil actif, la vue et l'export (avant comme après) tournent autour de leur centre pour que la
  verticale vraie y soit verticale (`Vue::roulis`) ; sans cela, des panneaux d'aplomb paraissent pencher quand
  l'appareil l'est. Case « Image redressée », cochée au départ.
- Ombres : au-dessus de 3° de soleil, jusqu'à 30 m du pied, force 50 % au départ ; elles assombrissent aussi la peinture.
  Ombres éteintes ou photo sans date : faces éclairées également.
  L'`imajbox` écrit l'heure universelle sans le dire, et l'API la prend pour l'heure locale : l'instant est corrigé pour
  cet appareil (constaté sur l'ombre de l'appareil, visible sur le véhicule, 29/12/2026).
- Dessin importé (SVG, PNG ou JPEG, 10 Mo au plus), gardé pour la séance : un SVG au 1:5 prend sa taille s'il fait alors
  0,20 à 6 m de large, sinon 1 m ; les textes d'un SVG ne sont pas dessinés.
- Les masques passent devant les panneaux comme devant la peinture.

### 3.11 Ce que S5 a fixé : plusieurs vues, enregistrement, annuler

**Partage.** Le GPS d'une photo se trompe d'un mètre ou plus : un bord cliqué sur une photo, reporté tel quel sur une autre,
tomberait à côté. Chaque vue garde donc son bord cliqué, juste au pixel, et seule la place le long de la route vient des positions.

- **Aménagement** : objets, valeur de u, agglomération ou non. Partagé entre ses vues.
- **Vue** : une photo et ce qui n'appartient qu'à elle : traits, allure de leur ligne, bords, tracé de contrôle, effacements, masques,
  teintes (usure, éclaircissement, ombres, luminosité, image redressée), cadrage.
- **Repère d'une vue** : son **origine** (abscisse, dans l'aménagement, du droit de sa caméra) et son **sens** (+1, ou −1 pour une
  photo prise dans l'autre sens de circulation). Abscisse d'aménagement = origine + sens × abscisse de la vue ; décalage
  d'aménagement = sens × décalage de la vue. En sens −1, début et fin s'échangent, marques et panneaux se retournent.
- La première vue a l'origine 0 et le sens +1. Une autre se rattache à la demande, par « Reprendre l'aménagement », à la plus
  proche vue à moins de 150 m : son origine est la projection de sa caméra sur la ligne de référence de celle-ci, gardée en
  coordonnées géographiques. « Recaler le long de la route » corrige à la main l'erreur du GPS, ±10 m.
- Si le bord opposé est cliqué dans la vue reprise, sa largeur mesurée (à 10 m) donne le tracé de contrôle de la nouvelle vue.
- Le même bord doit être cliqué dans toutes les vues : une alerte le dit quand les deux lignes sont à plus de 2,5 m.
- Un panneau ou une marque hors de la ligne de référence d'une vue n'y est pas dessiné, et la liste le signale.

**Annuler et refaire.** L'état saisi entier est retenu quand il a changé et que la souris est relâchée : un glissement est un seul
geste. Ctrl+Z ne touche que la simulation quand l'outil est actif, et jamais elle quand il est arrêté.

**Fichier.** Partie `simulation` du dossier `.visura`, facultative : le numéro de version du dossier ne change pas. Elle a son
propre format (`visura/simulation`, version 1), figé par un fichier témoin dans les essais. Une photo y est désignée par son
UUID entier ; ni pose ni relief, refaits à l'ouverture. Les dessins importés y sont en entier (SVG en texte, image en base64).
La même partie est gardée d'une séance à l'autre, comme les mesures, dans `simulation.json`.

Limites : Ctrl+Z annule aussi un geste fait sur une autre vue que celle affichée, sans le montrer ; « Tout effacer » est grisé
en mode Simulation, où les mesures ne se voient pas. Le cadrage ne s'annule pas.

### 3.12 Ce que S6 a fixé : aplat, tampon, catalogue

**Aplat coloré.** Objet « Aplat » : teinte (vert, ocre, rouge), largeur, décalage de son axe, début et fin. Il se peint sous
les lignes et les figurines, quel que soit l'ordre de la liste, et garde plus de grain que la peinture. Posé, il prend la
largeur et l'étendue de la première bande cyclable, sinon 1,50 m contre le bord. Il ne compte pas dans la largeur restante. Alerte
s'il est posé sans aucune ligne ni bande : un revêtement de couleur ne remplace pas le marquage (IISR 7e partie, art. 113-1).

**Tampon.** Pour ôter un panneau, un mât ou un petit objet de la photo : on entoure l'objet, puis Entrée ; l'endroit est
rebouché d'après ses alentours. « Copier une zone que je choisis » garde l'autre façon : la même photo, tournée de
quelques degrés (cadre en tirets à glisser), recouvre l'objet, couleurs accordées au pourtour.

**Rebouchage** (objets et lignes).

- Calcul : remplissage par pièces voisines repris de PhotoCraft (« Remove »), sous licence MIT
  (`crates/coeur/src/simulation/retirer/`, `LICENSE-MIT` à côté).
- Trou d'un objet : son contour, élargi de quelques pixels. Trou d'une ligne : la peinture trouvée dans sa bande (§ 3.4),
  arrêtée là où le sol ne se voit plus (lointain, crête).
- Le véhicule ne se copie pas et ne teinte pas le raccord. Son contour, relevé par colonnes, est plus large que lui : la
  peinture d'une ligne s'y prolonge de proche en proche tant qu'elle garde sa couleur (rien si le véhicule est de cette
  couleur), et l'enrobé reconnu autour d'elle sert au raccord, marge comprise. La pièce n'est coupée au contour que
  véhicule masqué ; un objet, lui, s'arrête toujours au contour. Un tampon copié à la main
  et une bande copiée à côté ne se copient pas non plus.
- Les trous proches se calculent ensemble, pour ne pas se copier l'un l'autre.
- Pixels : tuiles HD de la fenêtre, téléchargées au besoin ; si une tuile manque, image SD.
- En fond, un calcul à la fois, jamais pendant un glissement ; il est abandonné si la saisie change. Le résultat
  précédent reste affiché pendant ce temps (« Calcul en cours… » dans la liste et sur le contour). L'export et les
  captures attendent la fin.
- Rien du résultat n'est enregistré : il se recalcule à la réouverture. Ctrl+Z ne porte que sur la saisie.
- La pièce se dessine avec les réglages de la photo ; les effacements copiés à côté, la peinture et les panneaux passent
  dessus. Un masque ramène la photo d'origine, objet compris.

**Catalogue.** 236 panneaux et panonceaux : familles entières des panneaux isolés d'usage courant. Écartés : `C23` (porte un nom de lieu), `C117`,
`J7` (sans format fixe). Le catalogue montre d'abord les panneaux courants en rase campagne (décision de l'auteur, 29/12/2026) ; ceux
d'agglomération ont leur rubrique, ceux d'autoroute ou d'usage rare une autre (§ 4.2). Pas de liste exhaustive, en particulier pour les autoroutes. Un panneau rare s'importe en SVG ; un nom de lieu se saisit (§ 3.13).

### 3.13 Conception de S7 : panneaux à texte

Un nom saisi dans Visura donne le panneau : agglomération (`EB10`, `EB20`), lieu-dit (`E31`), flèches de direction (`D21`),
hameaux et fermes (`D29`) ; ensuite les présignalisations de carrefour (`D42`, `D43`). Rien d'autoroutier.

- **Composition** : calcul pur dans `coeur::simulation::direction`, porté du générateur Python de `ressources-iisr`
  (`outils/direction_iisr`), qui reste la référence. Une saisie donne un SVG au 1:5 et sa taille, ou pourquoi elle est refusée.
- **Équivalence** : des cas de référence écrits par le générateur Python sont rejoués par `cargo test` : mêmes dimensions,
  mêmes éléments, mêmes couleurs, mêmes boîtes à une tolérance écrite.
- **Polices** : Typoroute L1, et les polices provisoires L2 et L4 de `ressources-iisr`, embarquées. Mise en place des lettres
  par `harfrust`, contours par `skrifa`, déjà dans Visura par egui.
- **Pose** : un panneau composé est un dessin comme ceux qu'on importe (même texture, mêmes mâts, ombres et export), avec
  sa saisie en plus. Modifié, il devient un nouveau dessin : annuler et refaire marchent sans rien de propre.
- **Fichier** : seule la saisie est écrite ; le dessin est refait à l'ouverture.
- **Interface** : catalogue, rubrique « Direction et lieux ». Panneau choisi : le dessin en grand, où l'on clique la partie à
  modifier, puis la carte de cette partie seule. La saisie est prise en compte à la touche Entrée ou en quittant le champ. Une
  saisie refusée garde le dernier dessin et dit pourquoi, juste sous lui.
- La hauteur des lettres se choisit dans la série réglementaire et fixe les dimensions, prises dans les tableaux de l'IISR
  (1re partie, art. 5-3) ; la gamme n'a pas d'effet sur ces panneaux.

**J6** : la planche de deux balises est séparée à la source, une par côté de la route ; posée au sol, sans mât.

**Ce que S7a a fixé**

- Fichiers : `coeur::simulation::direction` (composition), `appli` : `panneau_texte.rs` et ses modules (saisie). Les cas de référence
  viennent de `tools/cas-direction.py`.
- Bornes, choix de Visura : 60 caractères par texte, 6 lames de 4 destinations, 4 lignes de lieu-dit. Hors `D29`, dont les
  longueurs sont limitées par l'IISR, un nom trop long pour sa hauteur de lettres donne un panneau trop long, sans refus.
- Une frappe non validée est prise en compte même si l'on quitte le formulaire en cliquant ailleurs.
- Ni symboles, ni encarts, ni cartouche `E46`.
- Coins des `E31` et `D29` plus ronds que sur les modèles officiels, comme ceux des autres panneaux (décision de l'auteur,
  29/12/2026), dans `ressources-iisr` aussi.

**`D42` et `D43` (S7b)**

- `D43` : de un à quatre registres, chacun avec sa couleur, sa flèche (gauche, droite, tout droit, obliques) et ses destinations.
- `D42a` (carrefour) et `D42b` (giratoire) : des branches, chacune avec son angle et ses destinations par couleur, et la
  distance d'implantation. Sont refusées, avec la raison : deux branches à moins de 20°, des mentions qui se chevauchent et,
  sur un giratoire, une branche à la place de l'entrée ; ces deux derniers refus sont aussi dans `ressources-iisr`.
- Mêmes règles que le générateur, tronc courbe compris ; sans encart cyclable ni symbole.

**Ce que U3b fixe**

- La composition rend aussi des **zones cliquables**, en fractions du dessin : branche, registre, lame ou panneau ; EB10, EB20
  et E31 n'en ont qu'une. Une branche a ses mentions et le bout de sa flèche ; là où deux zones se recouvrent, la plus
  proche par son milieu l'emporte. Le SVG ne change pas.
- Une partie à la fois : un clic sur le dessin ou sur son onglet la choisit, et son premier champ prend la main. Ajouter une
  ville, une couleur ou une partie ne valide rien ; la frappe en cours est prise en compte avant.
- Onglets dans l'ordre de la saisie, sauf les lames d'un `D21`, rangées par couleur comme sur le dessin.
- La hauteur des lettres est sous « Réglages fins » ; la gamme n'est pas montrée.

## 4. Interface

Validée par l'auteur sur maquettes le 29/12/2026. Elle remplace les sept « Les clics désignent… » par quatre étapes, dans
l'ordre du travail ; on circule librement de l'une à l'autre.

### 4.1 Principes

- **Quatre étapes** : Caler, Retoucher, Aménager, Présenter. L'étape passée porte une coche quand elle a de quoi servir à la
  suivante ; elle n'est jamais obligatoire, sauf le bord de chaussée, sans lequel les gestes qui en dépendent sont grisés,
  avec la raison.
- **Pas de mode à choisir** : un outil se prend, se trace dans la photo, se termine par Entrée ou son bouton ; Échap
  l'abandonne.
- **Un seul panneau, à gauche** : le bas-côté droit, où vont les panneaux, reste visible. En-tête et étapes fixes en haut,
  contenu qui défile, pied fixe. Le panneau se replie. Il tient dans une fenêtre de 1366 × 768.
- **Une seule action bleue à la fois** : celle qui termine la tâche en cours, sinon le passage à l'étape suivante.
- **Trois finesses, partout les mêmes** : glisser dans la photo ; glissière ou molette ; flèches du clavier ou valeur tapée,
  au centimètre. Objet choisi, ← → le déplacent en travers de 1 cm et ↑ ↓ le long de la route de 10 cm, dix fois plus avec
  Maj ; une suite d'appuis fait un seul geste. Sans objet choisi, les flèches tournent la vue et changent de photo comme
  ailleurs.
- **L'essentiel d'abord** : le reste est sous « Réglages fins », replié, son résumé donnant les valeurs en cours.
- **Mots de l'usager** : « Distance au bord de la route » plutôt que « Décalage ». Les codes (`C113`, u) restent.
- **Alertes sans blocage** : la règle, sa source, une correction en un clic si elle est simple, et « Garder ici », qui la
  réduit à une ligne et l'ôte du compte. Le compte des points à vérifier est au pied du panneau.

### 4.2 Étapes

| Étape | Contenu | Remplace |
|---|---|---|
| Caler | Trois tâches en cartes : le sol, le bord de la route (redressé ou non), le bord d'en face (facultatif). La route : rase campagne ou agglomération, u. Réglages fins : tracé parallèle, largeurs mesurées | les traits, le bord de chaussée, le bord opposé |
| Retoucher | Trois outils : effacer une ligne, ôter un objet, garder devant. La tâche en cours et ses réglages (reboucher tout seul, ou copier ; § 3.12). « Déjà retouché » : une seule liste | les lignes à effacer, les panneaux à ôter, les masques |
| Aménager | Ajouter, dans le projet (vignette, nom, l'essentiel), coupe de la route (voitures, vélos). Un objet choisi prend toute la place, avec un retour « Projet » | l'aménagement |
| Présenter | Avant, volet, après. Aspect : usure en trois crans, ombres ; réglages fins. Images à enregistrer, par vue | affichage, export |

**Comparer** (à Présenter seulement) : Avant, Volet, Après. Au volet, la photo d'origine est à gauche d'un trait vertical
qu'on glisse dans la photo (double-clic : au milieu), le projet à droite ; ailleurs la vue se tourne comme d'habitude. La
place du trait est une part de l'écran, gardée le temps de la séance, à droite du panneau. La passe du projet est coupée
par un rectangle (`set_scissor_rect`) ; l'export l'ignore.

**Images à enregistrer** : les vues du projet en vignettes à cocher (celles qui n'ont rien à montrer sont grisées, avec la
raison), « Avant », « Après », « Les deux côte à côte », la taille. La file (`simulation/file_de_vues.rs`) ouvre chaque vue
cochée par le chemin normal, la vue affichée d'abord, attend photo, HD, relief et calculs, rend, puis revient à la vue et
au cadrage de départ. Commandes bloquées pendant ce temps ; Échap ou « Annuler » arrête, les images écrites restent. Une
vue en erreur ou pas prête en 60 s est passée et dite à la fin. Ni geste à annuler, ni projet modifié.

Les vues sont dans un menu de l'en-tête : vignettes, ouvrir, décaler le long de la route, séparer.

**Page d'un panneau** : dessin et « Changer… », alertes, distance au bord et devant la caméra, taille, « Sur le même mât ».
Réglages fins : hauteur, pied, rotation, vu de dos, répété. **Panneau à texte** : le dessin en haut, une branche ou une
lame à la fois ; juste dessous, « Cartouche de la route » : le numéro posé au-dessus d'un ensemble de `D21`, d'un `D43`, d'un
`EB10` ou `EB20`, à la couleur que donne sa lettre (IISR 5e partie, art. 99-4). Un `D29` ou un `D42` n'en porte pas.

**Au carrefour** : un panneau se pose aussi d'un clic n'importe où au sol, sans bord de route, et se tourne vers la
caméra. Sa place est un point géographique et sa face un cap : elles valent pour toutes les vues. La page offre alors
« Le long de la route » ou « Au carrefour », « Cliquer un autre endroit » et « Tourner » (0° : face à vous) ; Échap
renonce au clic attendu. Bouton gauche : éloigner ou rapprocher (2 à 100 m) ; bouton droit : à gauche ou à droite ; la
copie se pose à 2 m sur le côté. Ni cote au bord ni alerte de recul ; « vu de dos », rotation et série sont sans effet.
Avec deux mâts, ils s'arrêtent sous le cartouche de la route, au carrefour comme le long de la route.

**Vitesse** : à chaque image, la souris relit la forme des objets au sol ; elle est gardée tant que l'objet, le milieu de
la chaussée et u ne changent pas. La projection sur une courbe, faite pour chaque point du sol, ne parcourt que les
paquets de segments qui peuvent être les plus proches.

**Contour et cote au bord** (U5) : sur la photo, rien ne reste posé sur un objet, même choisi : à « Aménager », souris
ailleurs, on voit le montage final. L'objet survolé ou glissé prend un contour fin ; un panneau se glisse par son dessin ou
son mât, une marque au sol par son dessin : bouton gauche, le long de la route seulement ; bouton droit, en travers seulement. La hauteur et la rotation
d'un panneau se règlent dans sa page. L'objet choisi, survolé ou glissé, montre sa cote : au sol, du
bord de chaussée le plus proche au pied du panneau (« sur la chaussée » s'il y est), ou du bord de la route à la marque, à
la ligne ou à la bande, cotées à 10 m ; un repère orange en tirets montre la distance que conseille l'alerte de recul, tant
qu'elle n'est pas gardée. La cote n'est jamais sur les captures ni les images enregistrées.

**Dupliquer** (icône ou Ctrl+D) : la copie est posée 10 m plus loin (après son dernier exemplaire pour une série), ou à la
suite pour ce qui a une étendue ; faute de place dans la zone calculée, 10 m plus près pour un panneau ou une marque. Ce qui
va jusqu'au bout de la route ne se duplique pas : le bouton est grisé, avec la raison.

**Repères** : ils s'effacent pour laisser voir la photo. Les points de la liste en cours, les pourtours et le contour de
l'objet survolé suivent la tâche, à toutes les étapes sauf « Présenter » ; les points sont petits et pâles,
pleins près du pointeur. Les deux bords et la grille sont discrets (traits fins à demi transparents, grille réduite à des
graduations au bord, distances) : montrés au départ à « Caler » (réglage enregistré), cachés au départ à « Retoucher » et
« Aménager » (le temps de la séance), jamais à « Présenter ». La ligne du bord qu'on est en train de pointer reste franche,
avec ses points, même repères cachés. Le bouton « Repères », à côté de la barre de lecture, ou la touche R, les montre ou
les cache ; cachés, le tracé de contrôle ne se glisse pas.

**Voir l'avant** (U5) : aux étapes « Retoucher » et « Aménager », dans la même barre ; tant que le bouton ou la touche A
est tenu, la photo d'origine, sans repères.

**Catalogue** : la fenêtre « Choisir un panneau », à vignettes, pour ajouter un panneau, changer un dessin du mât ou en
ajouter un dessous. Chaque choix est un seul geste à annuler.

- **Recherche** par code ou par mot, sans accents, casse, apostrophes ni espaces du code, avec quelques mots d'usage
  (stop, cédez, vélo, chevron, chevreuil…). Code exact d'abord, puis début de code, puis mots ; à égalité, les courants
  en rase campagne avant les autres. Entrée prend la première réponse ; Échap vide la recherche, puis ferme.
- **Rubriques** : Proposés, les familles, Direction et lieux, Agglomération, Autoroute et rares, Mes dessins (dessins
  importés et panneaux à texte du projet).
- **Proposés** : d'après ce qui est posé (bande cyclable, virage), puis les plus utiles en rase campagne ; sous un autre
  panneau, les panonceaux courants. Une balise cylindrique y est grisée : elle se pose au sol, seule.
- Recherche et propositions sont dans `coeur::simulation::catalogue` ; la fenêtre dans `appli`, `simulation/catalogue.rs`.
  Les vignettes se font à mesure qu'on les voit, environ 8 ms par image.

### 4.3 Lots

| Lot | Contenu |
|---|---|
| U1 | Lignes redressées. **Écrit le 29/12/2026, à valider** |
| U2 | Les quatre étapes, la page de l'objet, le menu des vues. **Écrit le 29/12/2026, à valider** |
| U3 | Catalogue à vignettes et recherche ; panneau à texte, une branche ou une lame à la fois. **Écrit le 30/12/2026, à valider** |
| « Retirer » | Objets ôtés et lignes effacées, rebouchés d'après les alentours. **Écrit le 30/12/2026, à valider** |
| U4 | Volet avant/après, enregistrement de toutes les vues. **Écrit le 30/12/2026, à valider** |
| U5 | Cote au bord, dupliquer, flèches, « Voir l'avant ». **Écrit le 30/12/2026, à valider** |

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
| S5 | **Écrit le 29/12/2026, à valider** : projet à plusieurs vues, dossier `.visura`, annuler et refaire | Un projet rouvert le lendemain se modifie et se réexporte |
| S6 | **Écrit le 29/12/2026, à valider** : aplat coloré, tampon pour ôter un panneau, catalogue plus large | À décider après usage par les collègues |
| S7 | **Écrit le 29/12/2026, à valider** : panneaux à texte saisi (`EB10`, `EB20`, `E31`, `D21`, `D29`), `J6`, puis `D42` et `D43` | Le nom d'une commune saisi donne le même dessin que `ressources-iisr` |

Le format des objets est sérialisable dès S1, pour que S5 n'oblige pas à le refaire.

### Essais automatiques

- `coeur` : sol de synthèse (plan, pente, bosse) et aller-retour pixel → sol → pixel ; longueurs des traits de chaque
  modulation ; position du soleil à midi solaire aux solstices et équinoxes, symétrie et lever ; chaque alerte de part et d'autre de son seuil.
- `appli` : rendu hors écran d'une scène de synthèse ; sans objet, l'image doit rester identique à la photo.

## 7. Risques

| Risque | Réponse |
|---|---|
| Sol faux au loin : la ligne flotte ou change de largeur | Affinage par les traits ou par un point visé dans deux photos ; fondu au-delà de la distance fiable, sauf là où le bord est cliqué |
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
