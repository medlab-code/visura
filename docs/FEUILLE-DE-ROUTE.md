<!-- SPDX-FileCopyrightText: 2026 Cédric COCHART -->
<!-- SPDX-License-Identifier: GPL-2.0-or-later -->

# Feuille de route

Date : 31/12/2026. Statut de chaque étape : fait, en cours ou à faire.

## Objet

Visura est une application de bureau (Rust, egui) de mesure sur les photos Panoramax : hauteurs, largeurs, longueurs,
surfaces, profils et hauteurs de chute. Elle porte en natif l'application web `web-measures`
(`~/claude/web-measures`) et partage des crates avec Trajecta (`~/claude/trajecta`).

Cibles : Linux et Windows.

## Décisions de l'auteur

- **Deux applications distinctes** : Visura pourra être largement diffusée, Trajecta non.
- **Nom** : Visura. Avant une large diffusion, vérifier la base des marques de l'INPI. Homonymes connus : plusieurs
  dépôts GitHub, dont une API italienne du cadastre (« visura » y désigne un extrait de registre).
- **Territoire** (22/12/2026) : un département au choix dans les filtres, la Côte-d'Or par défaut ; une photo prise
  ailleurs est refusée avec un message clair. France continentale seulement : la grille RAF20 ne couvre pas la Corse.
- **Dépôt** : privé au début ; passage en public à décider plus tard.
- **Site `web-measures`** : gelé, puis supprimé une fois le portage terminé (24/12/2026) ; aucune compatibilité à prévoir.
  D'ici là, son code Python reste la référence des calculs.
- **Abandonné** : le fond OpenFreeMap. Les fonds de carte sont ceux de l'IGN.
- **Reporté** : calage manuel sur l'orthophoto, import GeoPackage (SQLite est en C : compilation sous
  Windows à vérifier avant).

## Architecture

```
visura                                       trajecta (privé)
  geo        coordonnées, territoire    ──▶    coeur    dynamique, dévers, signalisation
  services   IGN, Panoramax, cache      ──▶    donnees  routes départementales, agglomérations
  interface  thème, tuiles, masque      ──▶    appli
  coeur      calculs de mesure
  appli      l'application
```

- **Sens des dépendances** : Trajecta dépend de Visura, par une dépendance git à une version fixée, jamais l'inverse.
  Trajecta ne reçoit une évolution commune que lorsque cette version change.
- **Territoire** : la table des départements est dans `geo::departements` ; `geo::territoire` reste pour Trajecta.
- **Crates communes** : sans rien de propre à Trajecta (guides, signalisation, filtre des routes gérées par le
  Département). Visura doit voir toutes les voies.
- **`coeur`** : sans entrées-sorties ; part de `mesures-core` (`web-measures/rust`), qui contient déjà l'inclinaison
  automatique, le décodage JPEG et la capture.

## Ce qui change par rapport au web

| Dans `web-measures` | Dans Visura |
|---|---|
| `App` hérite de `Session` (environ 3 300 lignes à elles deux) | Un état simple et des fonctions par mesure |
| Rappels réseau dans les calculs (`py/core/host.py`) | L'interface charge les données, le cœur calcule ; une donnée absente vaut `None` |
| JSON entre JavaScript et Python | Types Rust partagés |
| Méthodes `take_*` à interroger | Chaque action renvoie son résultat |
| Pyodide et trois sortes de Workers | Un seul utilitaire de tâche de fond (fil, canal, rafraîchissement) |
| localStorage, IndexedDB et Cache API | Un fichier de réglages, un dossier de travail JSON et le cache disque |
| Visionneuse Panoramax et WebGL | Deux shaders `wgpu` : photo 360° et vue du dessus |

Garde-fous : pas de tokio, pas de système d'extensions, pas de trait sans deux usages réels, pas de calcul dans les
fichiers d'interface.

## Étapes

Chaque étape donne une application utilisable ou un résultat vérifiable.

Priorités fixées par l'auteur (17/12/2026) ; elles passent avant l'ordre des étapes 3 à 8 ci-dessous :

1. visionneuse : mêmes fonctions que le site et meilleure navigation, inspirée de Google Street View. Lot A : se
   déplacer, d'abord le dosage des mouvements (regarder sur les côtés et derrière), jugé fondamental par l'auteur, puis
   le clic sur la route et le fondu entre photos (les flèches au sol vers les autres séquences, aux croisements, ont
   été retirées le 24/12/2026 : ni esthétiques, ni utiles pour naviguer) ; lot B : lecteur de séquence et autres dates ;
   lot C : luminosité et contraste, encart du lieu, refaire et tout effacer, captures ;
2. interface plus proche du site : mini-carte et, dessous, une boîte pour les réglages et les informations. Fait
   (18/12/2026) : colonne à droite comme sur le site, carte en haut et boîte à onglets « Informations » (commandes de
   la mesure, lieu, producteur), « Mesures » et « Photo » (fiche de la photo) ; poignée réglable et boîte repliable,
   retenues d'une séance à l'autre ; la mesure qui démarre ouvre « Informations », celle qui s'arrête « Mesures ».
   Les onglets « Favoris », « Vue du dessus », « SIG », « Filtres » et « Services » sont désormais en place (20 et
   21/12/2026), avec dates françaises JJ/MM/AAAA, « À propos » déplacé dans « Informations » et barre flottante de la
   carte verticale (sélecteur de fond en icône, hauteurs alignées). Sauvegarde automatique des mesures écartée par l'auteur :
   personne ne se sert de Visura avant la fin du portage ;
3. vue du dessus. Fait (18/12/2026) : lot D1 (une photo vue du dessus, posée sur la carte) ; lot D2 : calcul (D2a) et interface
   des mesures et des réglettes (D2b) ; lot D3 : calcul du véhicule masqué (D3a) puis chargement, rendu et case (D3b), puis teinte des voisines (D3c) ; lot D4 : recalage
   des photos (D4a, D4b) et déformation légère (D4c, 20/12/2026) ; lot D5 : export GeoTIFF (`docs/VUE-DU-DESSUS.md`), teintes multi-échelles et masque élargi (validées par l'auteur le 20/12/2026) ;
4. mesure en largeur (`docs/LARGEUR.md`). Fait (19/12/2026) : étude de précision, lots L1 (calcul) et L2 (outil) ; L3 (seconde photo) selon les essais ;
5. import et export SIG. Fait (21/12/2026) : onglet « SIG » (import GeoJSON, Shapefile `.zip` ou
   `.shp`/`.dbf`/`.prj`/`.cpg` en Rust pur, CSV avec X/Y, lon/lat ou WKT, en WGS 84 ou Lambert 93 ; export GeoJSON et
   CSV français `;` ; glisser-déposer ; dessin sur la carte et projection dans les photos à moins de 100 m avec sol
   LiDAR HD si l'altitude est absente ; recalage interactif dans la photo et ajout de point sur la carte ; style par
   colonne avec légende interactive, étiquettes carte/photo, filtre par attribut, recherche, parcours des objets et
   statut de vérification) ;
6. le reste.

Fait aussi (19/12/2026) : fond « Orthophoto + » par défaut, liste des fonds ouverte au survol. Ses couches sont dans la
crate commune `interface` (`ortho_plus`), utilisée par Trajecta. À partir du zoom 17, noms des voies sans numéro (BD TOPO,
BAN d'abord) en Inter blanche à liseré noir, le long de leur courbe (22/12/2026, typographie choisie par l'auteur sur maquettes).

Fait aussi (19/12/2026) : carte et photo échangées d'un clic (`disposition`), carte détachée dans sa propre fenêtre
(`fenetre_carte`), disposition et taille de la fenêtre retenues. Essayé par l'auteur sous Linux sur un seul
écran, puis sur plusieurs écrans (validé le 22/12/2026). Demande de l'auteur (23/12/2026) : Visura s'ouvre toujours en
fenêtre unique, carte rattachée, et la fenêtre d'ouverture contient au moins l'accueil entier (planche et avertissement).
Demande de l'auteur (23/12/2026) : la fenêtre ne descend pas sous 827 × 421 points (`partage::FENETRE_MIN`), pour que tout ce qui
est posé sur la photo reste affiché, quel que soit le réglage de la colonne ; validé à l'écran le 23/12/2026. La vue partagée, coupée
en deux, demande environ 1 190 points de large pour garder tous ses boutons ; ce minimum-là dépasserait certains petits écrans.

### À faire avant ou après le SIG (noté le 19/12/2026)

Dans l'ordre conseillé ; l'auteur n'a pas encore choisi :

1. **Vérifier la mesure en largeur** : mesurer deux ou trois largeurs connues, une d'environ 5 m et une de 8 à 10 m.
   Aucune n'a encore été comparée à une valeur réelle. L'écart dira si la seconde photo (lot L3) est utile.
2. **Finitions de la vue du dessus** (faites et validées par l'auteur le 20/12/2026) : déformation légère (D4c),
   teintes multi-échelles (`0,5 / 1,5 / 3,5 m`), et masque élargi (`MARGE_MONTAGE` 2,5°, `PLANCHER_LATERAL` −39,5°,
   filtrage des sous-échantillons sur sol très déformé).
3. **Ménage des caches du poste de l'auteur** : fait le 20/12/2026 (`~/.cache/web-measures/ajustement-fenetre`, 53 Go, et `~/.cache/trajecta-rendus`, 1,6 Go, supprimés).

### 0. Socle — fait (17/12/2026)

Créer le dépôt, y extraire de Trajecta `geo`, `services` et `interface`, puis brancher Trajecta dessus.
*Contrôle* : autant de tests réussis qu'avant, comportement de Trajecta inchangé.

`bdtopo` reste dans Trajecta pour l'instant : son filtre ne garde que les routes gérées par le Département. Ce qui
est commun en sortira quand Visura en aura besoin (étape 5).

### 1. Carte et photo — fait (22/12/2026)

Carte IGN, photos Panoramax, visionneuse 360°, navigation dans la séquence. Étape la plus risquée, donc la première.
*Contrôle* : essai sous Linux et Windows, et sur un portable modeste (type Core i3, carte graphique intégrée).
Essais validés par l'auteur : Linux et Windows le 17/12/2026, portable modeste le 22/12/2026.

### 2. Première mesure complète — en cours

Triangulation, sol, géoïde RAF20, calage, précision, puis hauteur avec annulation et résultats.
*Contrôle* : mêmes résultats que Python.

Fait (17/12/2026) : premier lot du cœur, avec cas de référence produits par le Python (`tools/cas-reference.py`) et
rejoués par `cargo test` : repère local, sol, points 3D, triangulation en plan et en 3D, géoïde
RAF20.

Fait (17/12/2026) : deuxième lot du cœur, mêmes cas de référence rejoués : `inclinaison`, `sol_vehicule`, `relief`,
`decodage` et `verticales` (repris de `mesures-core`, essais lourds sur photos HD en `--ignored`), `calage`
(inclinaison retenue pour une photo) et `precision` (vérification de la position GPS, décidée étape par étape pour que
`appli` n'ait qu'à lire entre deux).

Fait (17/12/2026) : mesure de hauteur, essayée et validée par l'auteur sous Linux. Cœur : `hauteur` et `visee`, mêmes
cas de référence. Application : `lectures` et `preparation` (tâches de fond), `mesure_hauteur` (gestes, annulation,
résultats), `dessin_hauteur` et `panneau_hauteur`.

Fait (17/12/2026) : loupe ronde pendant le réglage d'un curseur (`loupe`), essayée et validée par l'auteur sous Linux. Second
rendu de la photo (`Cible::Loupe`, uniforme à part, disque découpé par le shader), agrandissement ×3 au point visé
plafonné à 1,5 pixel physique par pixel natif de la photo HD, immobile à la molette, visible pendant le glisser et, à la
molette, jusqu'à 1,5 s après le dernier cran. Place demandée par l'auteur (22/12/2026) : à gauche de la croix de visée ou
du curseur en hauteur, au-dessus du curseur réglé en largeur ; de l'autre côté ou à côté seulement si la place manque.

Fait (17/12/2026) : droite verte inclinable, à la place du redressement de l'image du site (décision de l'auteur : c'est
l'écart entre les deux curseurs qui compte, pas la verticalité). La droite pivote autour du pied de mesure, pour une
photo et une mesure ; le résultat est la longueur entre les deux curseurs le long de la droite. Ni le calage, ni la
triangulation, ni la distance ne changent. Limite : l'objet est supposé pencher de côté, dans le plan vertical du pied
face à la photo ; une inclinaison vers la photo ou en arrière ne se voit pas. Essayée par l'auteur sous Linux.

Fait (17/12/2026) : plusieurs sommets sur le même pied (bas et haut d'un panneau), tous réglables, avec l'écart entre
sommets voisins. Le site en fait des mesures séparées à curseurs figés ; ici, un seul pied commun et des curseurs qui
restent réglables. Les sommets se numérotent du bas vers le haut et l'écart se calcule entre voisins : sa valeur est
toujours la différence des hauteurs. Son incertitude dépend des photos. Même photo : les deux sommets partagent la même
erreur de distance au pied, donc on mesure le haut en prenant le bas pour pied (additionner les deux incertitudes
annoncerait trop large). Photos différentes : les erreurs d'inclinaison sont indépendantes, donc somme quadratique des
deux incertitudes, et refus au-delà de la limite relative des mesures de hauteur. Essayée par l'auteur sous Linux.

Étudié (17/12/2026) : incertitude de position, sur les fiches Panoramax seules (aucun objet de référence). Écart en
travers entre deux parcours de la même rue, l'un par imajbox, part de la conduite retirée (imajbox contre imajbox) :

- GoPro Max (21 à 24 séquences selon la longueur, 4 m annoncés) : décalage d'une séquence entière de 1,7 m, mais
  variation de 0,28 m seulement entre photos à 10 m l'une de l'autre, 0,44 m à 20 m, 0,60 m à 40 m ;
- imajbox : 2 cm au plus par photo à ±10 m (régularité de la trajectoire, 7 séquences).

L'erreur d'une séquence est donc surtout commune à ses photos. Or `hauteur::mesurer` reçoit l'incertitude de la position
absolue du point, qui compte toute la précision GPS annoncée, alors que la hauteur ne dépend que de la position du point
par rapport à la photo. Simulation (objet de 4 m, cinq jeux de deux ou trois photos, calcul en plan) : le « ± » dû à la
distance est 8 à 12 fois trop large pour une GoPro Max et 11 à 25 fois pour une imajbox non vérifiée (2 m annoncés) ; il
est à peu près juste pour une imajbox vérifiée (0,9 à 1,7 fois). Limites : erreur mesurée en travers seulement, surtout
à Nantes ; erreur de cap supposée (1° ou 0,5°), non mesurée.

Fait (17/12/2026), décision de l'auteur : `Triangulation` a deux incertitudes. `incertitude` (position sur la carte) est
inchangée ; `incertitude_relative` (par rapport aux photos) sert aux hauteurs et à leurs écarts, dont les valeurs ne
changent pas. Pour des photos d'une même séquence, elle compte une erreur propre à chaque photo (0,05 m pour un GPS de
relevé, 0,50 m sinon, jamais plus que la précision annoncée), l'erreur de cap de chaque visée, puis une seconde fois
l'erreur de cap comme commune à toutes (fixation de la caméra), et en 3D l'inclinaison commune. Séquences différentes :
précision annoncée, comme avant. GPS de relevé : corrigé (RTK ou différentiel) sans précision propre dans l'EXIF, et non
refusé par la vérification de position ; ce critère écarte la Ladybug de Lyon (0,2 à 0,3 m mesurés).

Reste : contrôle du « ± » sur des objets de hauteur connue, vus de plusieurs paires de photos. L'auteur n'en a pas encore.

Gestes de la hauteur, décidés avec l'auteur (17/12/2026) :

- Pas de bouton « Valider » : tout est gardé aussitôt, Ctrl+Z défait le dernier geste, et une visée s'ajoute depuis une
  autre photo à tout moment.
- Curseur du pied comme sur le site : il règle le départ de la hauteur sur une photo, sans changer ni la visée, ni le
  point triangulé, ni la distance.
- Droite verte : on la saisit par son corps (hors curseurs) et on la glisse pour la pivoter autour du pied, de 0,01° par
  point de déplacement horizontal où qu'on la saisisse (précision voulue par l'auteur) ; la loupe montre le point saisi.
  Double clic sur la droite ou bouton « Droite verticale » : retour à la verticale. La molette sur la droite zoome
  toujours.
- Plusieurs sommets : « Ajouter un sommet » fait attendre un curseur à mi-hauteur du sommet le plus bas ; ce curseur en
  attente peut passer par-dessus les autres. Les sommets posés s'arrêtent à 5 cm de leurs voisins (et le pied à 5 cm du
  plus bas) ; la croix « × » de la liste supprime un sommet, ou le curseur en attente.
- Outil arrêté : la hauteur garde sa droite et ses valeurs, en trait fin et atténué sans curseur, comme une largeur faite.
- Navigation au sol (disque sous le pointeur) coupée pendant la mesure : elle est sur la chaussée, là où l'on vise.
- Vue partagée (23/12/2026), essayée et validée par l'auteur : après la première visée, la visionneuse se coupe en deux,
  la photo de départ, grisée, à gauche et la suivante à droite, tournée vers l'objet (deux boutons avancent ou reculent
  d'une photo dans la séquence, aussi loin que voulu, en sautant celle de départ) ; on y vise le même pied, et le
  panneau se ferme dès que la triangulation réussit. La photo de gauche reste muette (ni consigne, ni instance, ni valeurs
  de mesures, 24/12/2026) : la seule consigne est à droite. « × » ou Échap l'écarte jusqu'à une nouvelle visée à gauche et
  retire une visée refusée. Si le pied sort de la moitié de gauche, plus étroite, la vue tourne pour le garder à
  l'écran.

Découpage du calage et de la précision (17/12/2026) :

- **Cœur, sans réseau** : le calcul reçoit des altitudes et des fiches déjà lues, une donnée absente vaut `None`.
  `inclinaison` (rotations, composantes), `sol_vehicule` (pente et dévers LiDAR HD sous le véhicule, modèle de la
  séquence), `relief` (diagnostic du sol devant la caméra), `decodage` et `verticales` (repris de `mesures-core`),
  `calage` (inclinaison retenue pour une photo), `precision` (vérification de la position GPS).
- **Application** : `appli` lit dans des tâches de fond (`interface::tache`), à la place des rappels du Python : image,
  sol et position en parallèle, seulement quand la mesure est active. Quitter la photo n'abandonne pas les lectures :
  une visée déjà faite en a besoin.
- **Inclinaison retenue**, dans l'ordre : verticales de la photo, LiDAR HD si la séquence a montré que la caméra penche
  avec le véhicule (jamais sur un pont), verticales à seuil élargi, sinon rien (±2°).
- **Pas porté** : calage du cap et de la position par repères, calage de la hauteur de caméra par une longueur connue.
  Ils n'ont plus d'entrée dans la page de `web-measures` (`docs/MESURES.md`, § 6.2 et 6.3).
- **Écarts voulus avec le Python** : « mode dégradé » aussi quand le sol vient du RGE ALTI ; plus de conseil de calage
  sur deux objets verticaux, retiré du site le 10/12/2026.
- **Plus tard** : profils de campagne du Département (tangage, roulis et monture par défaut), tangage lu sur les
  raccords et confiance de l'inclinaison, avec la vue du dessus (étape 4). D'ici là, une photo de rase campagne sans
  verticales reste non calée dans Visura, alors que `web-measures` lui donne l'inclinaison de la route ; sur un pont,
  la détection de la BD TOPO impose « Sur un pont » toute seule (profil en travers, vue du dessus).
  Chaque photo qui porte une mesure garde son propre état « Sur un pont » (24/12/2026) : la hauteur ne dépend plus de la
  photo affichée ensuite, et la case ne vaut que pour la mesure en cours et les prochaines.

### 3. Enregistrement — fait (24/12/2026), reste à valider à l'écran

Fait (24/12/2026), reste à valider à l'écran : reprise des mesures au lancement (`mesures::seance`, fichier `mesures.json` à
côté de la couche SIG). Hauteurs, largeurs, longueurs, surfaces et réglages des profils reviennent modifiables. Le fichier
garde ce qui a servi au calcul (calage des photos, positions vérifiées, sol lu, « Sur un pont ») : une hauteur se recalcule à
l'identique, sans réseau. Une largeur garde sa valeur jusqu'à ce que l'outil soit relancé sur sa photo, qui relit alors le
relief et le calage. Photos désignées par leur UUID, sans adresse. Un fichier illisible ou d'une version plus récente est mis
de côté, jamais écrasé ; `seance-v1.json` sert de témoin de la première version.

Fait (24/12/2026), reste à valider à l'écran : export des mesures en CSV (tableur français) ou en GeoJSON (`mesures::export`,
bouton de l'onglet « Mesures »), écrits comme les couches SIG. Une ligne par mesure, et par sommet ou écart d'une hauteur à
plusieurs sommets : valeur, incertitude (deux écarts-types), remarque, jour de prise de vue, photos en UUID entier, lien
Panoramax, position. Une mesure sans valeur est laissée de côté, et le message de fin le dit.
L'incertitude des hauteurs, à un écart-type jusque-là, est passée à deux, à l'écran comme à l'export.

Fait (24/12/2026), reste à valider à l'écran : dossier de travail (`dossier`, onglet « Application »), un seul fichier
« .visura » (JSON) avec les mesures, la couche SIG et ses réglages, les favoris et la vue (photo, direction, département,
instance). Il s'ouvre par l'onglet, par un dépôt sur la fenêtre ou depuis le gestionnaire de fichiers. Une case par partie dit
ce qu'elle fera : mesures et favoris s'ajoutent, sans doublon (Ctrl+Z retire les mesures) ; la couche remplace celle en cours,
et n'est alors pas cochée d'avance. Le chemin du fichier de la couche n'est pas gardé. Icône des fichiers :
`assets/icone-dossier.svg`. Double-clic : associé sous Linux par `tools/installer-bureau.sh`, sous Windows par une case de la
fiche (`dossier::association`, registre de l'utilisateur, sans droits d'administrateur ; à essayer sur un poste Windows). Un
seul Visura à la fois (`dossier::passage`) : deux s'écraseraient leurs fichiers de séance. Un lancement de plus passe son
dossier à celui qui est ouvert, ramène sa fenêtre devant et s'arrête.
Indépendant de `web-measures`, qui sera supprimé une fois le portage terminé (décision de l'auteur, 24/12/2026).

Abandonné (décision de l'auteur, 24/12/2026) : capture HD tirée de la photo HD.

### 4. Vue du dessus et largeur — faites (20/12/2026), sauf contrôle des largeurs

Shader, raccords, masquage du véhicule, longueurs, surfaces et largeur.

### 5. Profils et ponts — faits (20/12/2026)

Hauteurs de chute, dévers, bords de route et nuage LiDAR HD (COPC). Étude, choix de l'auteur et lots : `docs/PROFILS.md`.
Fait (19/12/2026) : P1, calcul du profil en travers ; P2, graphique, fenêtre flottante et tracé sur la carte ; P3, curseurs
des bords et des accotements, poignées du talus, annulation, vue du dessus et zoom de la carte à l'ouverture ; P4, profil
en long, pente, cassure, carrefours, eau sur le travers et sur le long ; P5, ponts, creux comblés et tunnels du profil en
long, photo sur un tablier (option, avertissement, bords et mesures), nom du pont de la BD TOPO ; P6, analyse fine du
nuage LiDAR HD (bouton « Analyse fine » avec avancement, herbe au sol, végétation, lignes blanches, eau et séparateur lus
à l'intensité du retour laser) ; puis, après P6 : sol plat imposé sur un pont dès l'allumage de la vue du dessus
(détection légère de la BD TOPO, gardée par photo) et gardé entre deux photos du même pont, plus d'accotements dessinés
ni proposés sur un tablier, hauteur de chute cotée du tablier au fond franchi, caméra à sa hauteur de prise de vue et à
l'échelle dans les graphiques. Fait (20/12/2026) : P7, export PNG double résolution et PDF A4 paysage vectoriel (2e page en
option pour le profil en long, police Inter intégrée, lien cliquable et QR code vers la photo) ; profil en long à hauteur
fixe `0,20` de la fenêtre ; réglage manuel du départ et de l'arrivée de la hauteur de chute sur le profil en travers
(départ saisi sur le terrain au survol comme le talus, arrivée saisie sur sa droite verticale comme les bords et
accotements, remis à zéro par « Bords automatiques »).

### 6. Relevé et fiches — en cours

Relevé d'objets, couches importées et fiches PDF.

Relevé d'objets, décidé avec l'auteur (24/12/2026) :

- un outil de la barre de la photo ; l'objet, visé sur deux photos, entre directement dans la couche SIG ;
- la seconde photo proposée est celle qui donne la meilleure précision, pas toujours la suivante (`coeur::choix_photo`). Fait
  pour la mesure de hauteur (24/12/2026), reste à valider à l'écran ;
- une fois l'objet placé, proposer de le viser depuis une autre photo ;
- couche déjà chargée : demander au premier objet s'il faut s'en servir ou en créer une ;
- contrôle dès deux visées : les deux photos doivent donner la même altitude ;
- objet posé depuis une seule photo possible, avec son incertitude plus large ;
- champs : chacun est vide pour un nouvel objet, avec une liste déroulante des valeurs déjà saisies dans la colonne et la
  possibilité d'en taper une nouvelle. Position, altitude, précision, voie, PR, commune et photos se remplissent seuls.

Fait (24/12/2026), reste à valider par l'auteur : l'outil complet (`coeur::releve` ; `appli::mesures::{releve,
panneau_releve}`, `appli::sig::objets_du_releve`), avec la vue partagée de la mesure de hauteur. Une visée et le placement
qu'elle produit s'annulent ensemble. L'objet s'affine à mesure que les lectures des photos arrivent (position GPS vérifiée,
inclinaison, sol), jusqu'à une minute après le passage à l'objet suivant. Dans les photos où il a été visé, il se dessine au
pied cliqué (recalage écrit dans la couche). Essai sur un panneau de la D70 à La Roche-en-Brenil : ± 0,26 m avec deux
photos, ± 0,14 m avec trois (précisions calculées, position réelle non contrôlée).

Colonne « id » (demande du 24/12/2026) : tout point ajouté à la couche, par le relevé ou sur la carte, y reçoit le plus grand
numéro plus un, modifiable ; un champ « id » ajouté pendant le relevé numérote aussi les objets déjà présents.
Bouton « Valider » de la fiche (ou Entrée depuis un champ) : passe à l'objet suivant ; cliquer directement sur celui-ci
vaut aussi validation.

Fait (24/12/2026) : une couche de relevé neuve reprend les champs de la précédente, d'une séance à l'autre. Un champ ajouté
est repris d'office ; une case, sous la liste de ses valeurs, permet de ne plus le reprendre.

Fait (24/12/2026) : une lecture de voie, PR, commune ou altitude restée sans réponse est relancée jusqu'à six fois en dix
minutes, sans toucher aux colonnes remplies entre-temps ; le choix de la couche est gardé d'une séance à l'autre.

Fait (20/12/2026) : favoris, portés de `favoris.js` de `web-measures`. Onglet « Favoris » de la boîte
d'informations : ajout de la photo affichée (nom automatique « hameau – commune – voie – PR », cherché en tâche de
fond, cap regardé gardé si la fiche connaît l'azimut), renommage en place (titre de 200 caractères au plus, vide =
retour au nom automatique), suppression, réorganisation au glisser-déposer avec repère d'insertion, export et
import d'un fichier JSON au format de web-measures (identifiants valides seuls, une fois chacun). Un clic ouvre la
photo, tournée vers le cap gardé. Écarts assumés : le nom du pont ne fait pas partie du nom automatique, commune et
voie ne s'affichent pas en gras dans la liste.

Fait (21/12/2026) : couches SIG importées et exportées, portées de `couche.js`, `objets.js` et `overlay_marks` de
`web-measures` (`coeur::sig` : `geojson`, `shapefile`, `csv`, `style`, `projection` ; `appli` : onglet « SIG »,
import/export non bloquant et glisser-déposer, projection et recalage interactif dans la photo, altimétrie sol LiDAR HD,
dessin et ajout sur la carte).

Fait (21/12/2026) : onglet « Filtres » et ergonomie de la carte (filtres par instance Panoramax, producteur,
précision GPS, type de photo, date minimale et séquence avec persistance et décodage flottant MVT ; dates françaises
JJ/MM/AAAA ; barre verticale de la carte avec sélecteur de fond en icône et hauteurs alignées).

Fait (22/12/2026), reste à valider à l'écran : cadastre, porté de `web-measures` (`carte-styles.js`, `carte.js`).
Deux options du menu de la carte : « Cadastre sur la carte » (tuiles du Parcellaire Express de l'IGN) et « Parcelle visée
dans la visionneuse » (section et numéro à 1,50 m du sol, croix au centre). La parcelle visée est la première que coupe la
visée, à 50 m au plus (`coeur::cadastre`). Écarts assumés : les zooms de `web-measures` valent un de plus ici, à la même
échelle au sol ; si la lecture des parcelles échoue, elle est retentée, sans repli sur les tuiles de la carte.

### 7. Polissage de l'interface — en cours

Demandé par l'auteur le 22/12/2026 : régler finement les éléments graphiques (taille, alignement, centrage) et redessiner
les onglets du panneau d'informations, pour les rendre jolis et agréables, dans le style de `web-measures`
(référence : `src/style.css` et `index.html`). Couleur d'accent : le bleu actuel de Visura, sans reprendre l'orange du
site (choix de l'auteur). Maquette retenue le 22/12/2026, disposition A : `docs/maquettes/panneau.html` (à ouvrir dans un
navigateur). Pour voir le vrai panneau en images : `cargo test -p appli planche -- --ignored`, puis `target/planches`.

Découpage proposé, un lot validé à l'écran par l'auteur avant le suivant :

- U1, bases communes, et U2, barres d'onglets. Fait (22/12/2026), reste à valider à l'écran : icônes au même trait
  (`icones`), fiche de `web-measures` (`fiche` : cadre fin arrondi, icône, titre en gras, sous-titre discret, actions à
  droite), « Informations », « Mesures », « Photo » et « SIG » en haut, « Favoris », « Dessus », « Filtres » et « Services »
  en bas (`barre_onglets`), onglet choisi souligné en bleu, nombre dans une pastille, noms réduits aux icônes quand la
  place manque. Les fiches servent déjà à « Services » et aux informations de la photo ;
- U3, onglets « Informations », « Mesures » et « Photo ». Fait (22/12/2026), reste à valider à l'écran : mesure en cours
  dans une fiche à liseré bleu, étapes visibles, valeur en grand, voyants d'état ; une fiche par mesure dans la liste ;
- U4, onglets « Favoris », « Vue du dessus », « SIG », « Filtres » et « Services ». Fait (22/12/2026), reste à valider à
  l'écran : mêmes fiches, accueil quand la liste est vide, réglages alignés, interrupteurs, actions en icônes ; dans
  « SIG », filtre, couleurs et étiquettes repliés, avec leur réglage visible à droite ;
- U5, le reste : barres de la visionneuse et de la carte, menus, pastilles, graphiques des profils et fenêtres.
  Fait (22/12/2026), reste à valider à l'écran : fond, icônes et bleu communs à toutes les barres (plus de jaune, ni
  dans les outils de la carte, ni dans le liseré et les croix de ses mesures) ; menu de la carte en interrupteurs ;
  commandes du profil sur une rangée, 2e page du PDF rangée dans « Options » ; confirmations et « À propos » assortis ;
- U6, place des trois zones (photo, carte, boîte d'informations). Fait (22/12/2026), reste à valider à l'écran : zones
  bord à bord dans toutes les dispositions, séparées par un filet qui bleuit au survol, se glisse, et reprend sa place
  d'un double clic (`partage`, `vues`) ; parts gardées d'une fois sur l'autre et relatives à la fenêtre ; même marge de
  10 pour tout ce qui est posé sur la photo, sur la carte et dans la boîte ; colonne étroite : barre de la carte couchée
  au-dessus de la recherche, qui ne déborde plus sur la photo ; sans photo : barre grisée et consigne au centre ;
- U7, onglets regroupés et informations triées. Fait (22/12/2026), reste à valider à l'écran : « Informations » supprimé,
  « Services » devenu « Application » (services, cache, version) ; en haut « Mesures », « Photo », « Favoris » et « SIG »,
  en bas « Dessus », « Filtres » et « Application » ; la mesure en cours est au-dessus de la liste des mesures. Restent
  visibles ce qu'il faut faire, ce que vaut le résultat et ce que l'on cite ; les valeurs techniques sont repliées dans
  « Détails », mais une réserve ou une panne se voit toujours. Bouton « Voir seulement cette séquence » dans « Photo » ;
- U8, pont sous la photo. Fait (22/12/2026), reste à valider à l'écran : nom, ce qu'il franchit et hauteur de chute
  dans l'encart en bas à gauche de la photo, sans clic, et dans l'onglet « Photo » avec la source (`coeur::pont`,
  `ponts`). Noms identiques à `web-measures` sur onze photos ; hauteurs identiques au centimètre sur huit ponts à
  portée égale. Écarts voulus : dessous cherché à 5 m du bord au lieu de 10 (un fossé voisin gonflait la chute, 0,5 m
  au plus) ; sans points classés pont dans le nuage, chute lue dans le modèle de terrain et non dans l'altitude GPS
  des photos (écart au nuage de 0,35 m au plus sur 25 ponts, jusqu'à 1,7 m au-delà de 40 m de long : simple
  estimation) ; deux ponts qui se suivent mesurés chacun pour soi, là où le site les réunit (Vandenesse-en-Auxois,
  D977BIS et D18A : canal et rivière) ; voie ferrée et routes numérotées citées même quand il y a aussi de l'eau.
- U9, commandes de la photo. Fait (22/12/2026), reste à valider à l'écran : en bas à droite, une colonne d'un bouton de
  large, sans couleur pour ne pas distraire (boussole et « Suivre le cap », puis photo suivante et précédente) ; un clic sur la boussole revient face au cap
  de la photo ; quarts de tour et demi-tour au clavier seulement (Maj + flèches), plus de repli des commandes ; barre de
  lecture toujours là en bas au centre, sans croix d'arrêt, vitesse réglable à l'arrêt et retenue pendant la séance ;
  faute de place entre l'encart du lieu et les commandes, la barre est masquée.
  L'instance qui publie la photo et son producteur (« Panoramax | IGN | Conseil départemental de la Côte-d'Or ») sont en
  haut au centre depuis le 24/12/2026, à la place de « Haute définition en cours… », supprimé ; les consignes de mesure
  prennent leur place ; faute de largeur entre les boutons, le producteur disparaît le premier, puis l'étiquette. En
  lecture à 2× ou plus, aucune image en haute définition n'est demandée ; elle revient à la pause et à la fin de la
  séquence.
- U10, carte et photo affichée. Fait (22/12/2026), reste à valider à l'écran : au lancement, le département reste centré,
  avec la dernière photo repérée dessus. La carte suit la photo à partir du zoom 15, où les points des photos se
  voient ; de plus loin, elle reste en place, sauf si la photo sort de la partie visible.
  Photo affichée marquée d'un appareil photo, que sa forme distingue des points de la couche SIG ; cône et ligne de cap
  blancs cernés de sombre, lisibles sur « Orthophoto + », au-dessus de toutes les couches (25/12/2026, choix de l'auteur sur
  maquettes). Ligne de cap dans l'axe de la vue, jusqu'au bord de la carte ou aux limites du département.
- U11, netteté sous Windows. Fait (22/12/2026), reste à valider sous Windows : caractères calés sur un pixel entier
  (Windows seulement) ; tuiles de la carte prises au niveau plus fin dès qu'elles seraient agrandies de plus de 1,2 fois,
  échelle de l'écran comprise, sans dépasser ce que `walkers` garde en mémoire sur un très grand écran.

À vérifier à chaque lot : thèmes clair et sombre, panneau étroit et large, carte détachée, échelles d'affichage de
100 à 200 %, Linux et Windows. Sauf U8 à U11, aucune fonction ni aucun calcul ne change ; les boutons sans effet restent grisés.

### 8. Livraison — à faire

Finitions reportées ici par l'auteur (18/12/2026) : petits défauts de teinte au bord du sol comblé par « Véhicule
masqué ». L'écart de teinte étendu à plusieurs échelles (0,5 / 1,5 / 3,5 m), précis au bord et doux sous le véhicule,
a été réalisé le 20/12/2026 ; validé par l'auteur le 20/12/2026.

Versions portables Windows, fabriquées à la main par `windows-portable.yml` :

- 0.0.1 (17/12/2026) : carte et visionneuse ;
- 0.0.2 (19/12/2026) : mesures de hauteur et de largeur, vue du dessus, carte échangée ou détachée, Orthophoto +, profil en travers (P1 à P3).
- 0.0.3 (20/12/2026) : profil en long et export PNG/PDF (P4 à P7), finitions de la vue du dessus (D4c, D5, teintes multi-échelles), favoris, onglet Services, ergonomie hauteur/largeur et barre photo, priorité d'affichage carte.
- 0.0.4 (22/12/2026) : couche SIG (import, export, recalage, sélection sur la carte, annuler et refaire, fiches PDF),
  cadastre et parcelle visée, interface redessinée (trois zones bord à bord, sept onglets), pont sous la photo (nom, ce
  qu'il franchit, hauteur de chute), icônes fidèles au logo.
- 0.0.5 (22/12/2026) : filtre par département, commandes de la photo en colonne, lecture rapide, nouvelles icônes et
  couleurs du profil, étiquettes de mesure qui ne se recouvrent plus, ligne de cap, netteté sous Windows, revue de code
  (trois lots) et audit de sécurité (deux lots).
- 0.0.6 (23/12/2026) : véhicule masqué dans la visionneuse, vue partagée pour viser le pied d'une hauteur sur deux
  photos, valeurs des hauteurs gardées sur la photo outil arrêté, instance Panoramax de la photo, vue du dessus (relief,
  raccords, teintes et nadir), dessin allégé pour les petites cartes graphiques, ouverture en fenêtre unique et taille
  minimum de la fenêtre.
- 0.1.0 (24/12/2026) : mesures reprises au lancement et exportées en CSV ou en GeoJSON, dossier de travail « .visura »
  (icône et double-clic), un seul Visura à la fois, incertitude des hauteurs à deux écarts-types, « Sur un pont » retenu
  par mesure, captures nommées d'après le lieu, accueil et « À propos » refaits.
- 0.1.1 (27/12/2026) : relevé d'objets visés sur deux photos dans la couche SIG, tablier des ponts lu dans le nuage
  LiDAR HD (profils et analyse fine), seconde photo proposée d'après la précision attendue, sol du véhicule masqué
  accordé au relief, route mieux choisie aux croisements, photos noires en OpenGL corrigées, revue de code.
  Première AppImage Linux (`linux-appimage.yml`).
- 0.1.2 (31/12/2026) : simulation d'aménagements (marquage, bande cyclable, effacement, panneaux et mâts, export
  avant/après), export PDF des profils et des fiches SIG refait, avance rapide fluide jusqu'à 16×, recherche par
  coordonnées ou identifiant de photo, clic droit et échelle sur la carte, raccourcis clavier, mesures renommables,
  dessin allégé, README illustré.
- 0.1.3 (02/01/2027) : passage d'une séquence à l'autre au bout de la route, défilement qui ne s'arrête plus sur une photo
  lente, photos alentour et filaire Panoramax gardés en mémoire ou sur le disque, erreurs de la carte graphique signalées
  au lieu de fermer Visura, nombreuses corrections de la simulation, des PDF et de la saisie, revue de code (dix lots).

Guide, version portable Windows et installation Linux. À étudier avant une large diffusion : installateur, signature
du programme Windows, message « nouvelle version disponible ».

### 9. Simulation d'aménagements — en cours

Marquage, panneaux et mâts posés dans une photo, pour une image avant/après. Plan et lots S0 à S6 :
[SIMULATION.md](SIMULATION.md). Développement sur la branche `simulation`.

## Équivalence des calculs

Pour les étapes 2, 4 et 5, le code actuel (Python et JavaScript) produit des cas de référence, rejoués par
`cargo test` avec une tolérance écrite pour chaque grandeur. Une tolérance n'est jamais élargie sans avoir compris
l'écart. La méthode a déjà servi pour l'inclinaison et la capture (`web-measures/docs/COEUR-RUST.md`).

## Risques

- **Photos HD** : elles peuvent dépasser la taille maximale d'une texture ; garder l'affichage par tuiles.
- **Vue du dessus** : partie la plus délicate (environ 4 100 lignes de JavaScript entre rendu et vision).
- **Double maintenance** : un calcul en cours de portage ne doit plus évoluer côté Python.
- **Intégration continue de Trajecta** : tant que Visura est privé, elle a besoin d'un jeton d'accès pour le lire.
