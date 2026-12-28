<!--
SPDX-FileCopyrightText: 2026 Cédric COCHART
SPDX-License-Identifier: GPL-2.0-or-later
-->

# Motifs de marquage de la simulation

Copies sans retouche de dessins du dépôt `medlab-code/ressources-iisr`, commit
`75b5aaf8f54924dd991578c4642e4fff32dea90b`. Licence `Etalab-2.0` : tracés de l'instruction interministérielle sur la
signalisation routière (IISR), 7e partie.

Rôle : dessiner les marquages que la simulation peint dans la photo (`crates/appli/src/simulation/motifs.rs`, qui les
embarque à la compilation). Échelle : 1 unité SVG = 1 cm.

| Fichier | Dossier d'origine |
|---|---|
| `D1-velo.svg` | `marquage/figurines/` |
| `D1-velo-fleche.svg` | `marquage/figurines/` |
| `D1-velo-encadre.svg` | `marquage/figurines/` |
| `D1-velo-encadre-barre.svg` | `marquage/figurines/` |
| `D1-doubles-chevrons-velo.svg` | `marquage/figurines/` |
| `B2-tout-droit.svg` | `marquage/fleches/` |
| `B2-tourne-a-gauche.svg` | `marquage/fleches/` |
| `B2-tourne-a-droite.svg` | `marquage/fleches/` |
| `B1-rabattement-droite.svg` | `marquage/fleches/` |

# Panneaux de la simulation

Dossier `panneaux/` : copies sans retouche de dessins du même dépôt et du même commit
(`75b5aaf8f54924dd991578c4642e4fff32dea90b`). Cotes : échelle 1:5 de la gamme normale.
Catalogue : `crates/coeur/src/simulation/modeles.rs`.

Licences, d'après `LICENCES.md` du dépôt d'origine :

- dossiers `signaux/` : `Etalab-2.0` (Cerema, *Équipements des routes et des rues*) ;
- dossiers `signaux-generes/` : `Etalab-2.0` (géométries Cerema) et `SIL OFL 1.1` (textes en Typoroute L1 convertis en
  courbes).

| Fichier | Dossier d'origine |
|---|---|
| `C113.svg` | `signaux/indication/` |
| `C114.svg` | `signaux/indication/` |
| `C115.svg` | `signaux/indication/` |
| `C116.svg` | `signaux/indication/` |
| `B22a.svg` | `signaux/prescription/obligation/` |
| `B40.svg` | `signaux/prescription/fin-obligation/` |
| `A21.svg` | `signaux/danger/` |
| `A1a.svg` | `signaux/danger/` |
| `A1b.svg` | `signaux/danger/` |
| `A1c.svg` | `signaux/danger/` |
| `A1d.svg` | `signaux/danger/` |
| `B14_30.svg` | `signaux/prescription/interdiction/` |
| `B14_50.svg` | `signaux/prescription/interdiction/` |
| `B14_70.svg` | `signaux/prescription/interdiction/` |
| `B14_90.svg` | `signaux/prescription/interdiction/` |
| `B14_110.svg` | `signaux/prescription/interdiction/` |
| `B14_40.svg` | `signaux-generes/prescription/` |
| `B14_60.svg` | `signaux-generes/prescription/` |
| `B14_80.svg` | `signaux-generes/prescription/` |
| `B33_30.svg` | `signaux/prescription/fin-interdiction/` |
| `B33_50.svg` | `signaux/prescription/fin-interdiction/` |
| `B33_70.svg` | `signaux/prescription/fin-interdiction/` |
| `B33_90.svg` | `signaux/prescription/fin-interdiction/` |
| `B33_110.svg` | `signaux/prescription/fin-interdiction/` |
| `B33_40.svg` | `signaux-generes/prescription/` |
| `B33_60.svg` | `signaux-generes/prescription/` |
| `B33_80.svg` | `signaux-generes/prescription/` |
| `B30.svg` | `signaux/prescription/prescription-zonale/` |
| `B51.svg` | `signaux/prescription/prescription-zonale/` |
| `B31.svg` | `signaux/prescription/fin-interdiction/` |
| `J1.svg` | `signaux/balises/` |
| `J1_bis.svg` | `signaux/balises/` |
| `J3.svg` | `signaux/balises/` |
| `J4-g.svg` | `signaux/balises/` |
| `J4-d.svg` | `signaux/balises/` |
| `J4ex2.svg` | `signaux/balises/` |
| `AB3a.svg` | `signaux/intersections-priorite/` |
| `AB4.svg` | `signaux/intersections-priorite/` |
| `AB25.svg` | `signaux/intersections-priorite/` |
| `M1_150m.svg` | `signaux-generes/panonceaux/` |
| `M1_200m.svg` | `signaux-generes/panonceaux/` |
| `M1_300m.svg` | `signaux-generes/panonceaux/` |
| `M1_500m.svg` | `signaux-generes/panonceaux/` |
| `M2_500m.svg` | `signaux-generes/panonceaux/` |
| `M2_1000m.svg` | `signaux-generes/panonceaux/` |
| `M9z_RAPPEL.svg` | `signaux-generes/panonceaux/` |
| `M3b3.svg` | `signaux/panonceaux/m3/` |
| `M3b4.svg` | `signaux/panonceaux/m3/` |
| `M3d.svg` | `signaux/panonceaux/m3/` |
| `M3a1.svg` | `signaux/panonceaux/m3/` |
| `M3a2.svg` | `signaux/panonceaux/m3/` |
| `M3b1.svg` | `signaux/panonceaux/m3/` |
| `M3b2.svg` | `signaux/panonceaux/m3/` |
| `M4d1.svg` | `signaux/panonceaux/m4/` |
| `M4d2.svg` | `signaux/panonceaux/m4/` |
