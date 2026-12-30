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
`AB5.svg`, `J6-d.svg` et `J6-g.svg` viennent du commit `bde70fe3a04be591a688d1a8072154576e3e079b` : échelle corrigée
pour le premier (1:10 auparavant), planche de deux balises séparée pour les autres.
`B56.svg` à `B59.svg` viennent du commit `9e9f7e85b70468dcff8cd39c74be802be5d5ca61` : cotes de l'IISR (1 200 × 1 800 mm).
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
| `B56.svg` | `signaux-generes/prescription/` |
| `B57.svg` | `signaux-generes/prescription/` |
| `B58.svg` | `signaux-generes/prescription/` |
| `B59.svg` | `signaux-generes/prescription/` |
| `B31.svg` | `signaux/prescription/fin-interdiction/` |
| `J1.svg` | `signaux/balises/` |
| `J1_bis.svg` | `signaux/balises/` |
| `J3.svg` | `signaux/balises/` |
| `J6-d.svg` | `signaux/balises/` |
| `J6-g.svg` | `signaux/balises/` |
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
| `B9b.svg` | `signaux/prescription/interdiction/` |
| `C13d.svg` | `signaux/indication/` |
| `M9v1.svg` | `signaux/panonceaux/m9/` |
| `M9v2.svg` | `signaux/panonceaux/m9/` |
| `M12a.svg` | `signaux/panonceaux/m12/` |
| `M12b.svg` | `signaux/panonceaux/m12/` |
| `M12b_droite.svg` | `signaux-generes/panonceaux/` |
| `A2a.svg` | `signaux/danger/` |
| `A2b.svg` | `signaux/danger/` |
| `A3.svg` | `signaux/danger/` |
| `A3a.svg` | `signaux/danger/` |
| `A3b.svg` | `signaux/danger/` |
| `A4.svg` | `signaux/danger/` |
| `A6.svg` | `signaux/danger/` |
| `A7.svg` | `signaux/danger/` |
| `A8.svg` | `signaux/danger/` |
| `A9a.svg` | `signaux-generes/danger/` |
| `A9.svg` | `signaux/danger/` |
| `A13a.svg` | `signaux/danger/` |
| `A13b.svg` | `signaux/danger/` |
| `A14.svg` | `signaux/danger/` |
| `A15a1.svg` | `signaux/danger/` |
| `A15a2.svg` | `signaux/danger/` |
| `A15b.svg` | `signaux/danger/` |
| `A15c.svg` | `signaux/danger/` |
| `A16.svg` | `signaux/danger/` |
| `A17.svg` | `signaux/danger/` |
| `A18.svg` | `signaux/danger/` |
| `A19.svg` | `signaux/danger/` |
| `A20.svg` | `signaux/danger/` |
| `A23.svg` | `signaux/danger/` |
| `A24.svg` | `signaux/danger/` |
| `AB1.svg` | `signaux/intersections-priorite/` |
| `AB2.svg` | `signaux/intersections-priorite/` |
| `AB3b.svg` | `signaux/intersections-priorite/` |
| `AB5.svg` | `signaux/intersections-priorite/` |
| `AB6.svg` | `signaux/intersections-priorite/` |
| `AB7.svg` | `signaux/intersections-priorite/` |
| `J5.svg` | `signaux/balises/` |
| `B0.svg` | `signaux/prescription/interdiction/` |
| `B1.svg` | `signaux/prescription/interdiction/` |
| `B2a.svg` | `signaux/prescription/interdiction/` |
| `B2b.svg` | `signaux/prescription/interdiction/` |
| `B2c.svg` | `signaux/prescription/interdiction/` |
| `B3.svg` | `signaux/prescription/interdiction/` |
| `B3a.svg` | `signaux/prescription/interdiction/` |
| `B4.svg` | `signaux/prescription/interdiction/` |
| `B5a.svg` | `signaux/prescription/interdiction/` |
| `B5b.svg` | `signaux/prescription/interdiction/` |
| `B5c.svg` | `signaux/prescription/interdiction/` |
| `B6a1.svg` | `signaux/prescription/interdiction/` |
| `B6a2.svg` | `signaux/prescription/interdiction/` |
| `B6a3.svg` | `signaux/prescription/interdiction/` |
| `B6d.svg` | `signaux/prescription/interdiction/` |
| `B7a.svg` | `signaux/prescription/interdiction/` |
| `B7b.svg` | `signaux/prescription/interdiction/` |
| `B8.svg` | `signaux/prescription/interdiction/` |
| `B9a.svg` | `signaux/prescription/interdiction/` |
| `B9c.svg` | `signaux/prescription/interdiction/` |
| `B9d.svg` | `signaux/prescription/interdiction/` |
| `B9e.svg` | `signaux/prescription/interdiction/` |
| `B9f.svg` | `signaux/prescription/interdiction/` |
| `B9g.svg` | `signaux/prescription/interdiction/` |
| `B9h.svg` | `signaux/prescription/interdiction/` |
| `B9i.svg` | `signaux/prescription/interdiction/` |
| `B10a.svg` | `signaux/prescription/interdiction/` |
| `B11.svg` | `signaux/prescription/interdiction/` |
| `B12.svg` | `signaux/prescription/interdiction/` |
| `B13.svg` | `signaux/prescription/interdiction/` |
| `B13a.svg` | `signaux/prescription/interdiction/` |
| `B15.svg` | `signaux/prescription/interdiction/` |
| `B16.svg` | `signaux/prescription/interdiction/` |
| `B18a.svg` | `signaux/prescription/interdiction/` |
| `B18b.svg` | `signaux/prescription/interdiction/` |
| `B18c.svg` | `signaux/prescription/interdiction/` |
| `B19.svg` | `signaux/prescription/interdiction/` |
| `B34.svg` | `signaux/prescription/fin-interdiction/` |
| `B34a.svg` | `signaux/prescription/fin-interdiction/` |
| `B35.svg` | `signaux/prescription/fin-interdiction/` |
| `B39.svg` | `signaux/prescription/fin-interdiction/` |
| `B52.svg` | `signaux/prescription/prescription-zonale/` |
| `B53.svg` | `signaux/prescription/prescription-zonale/` |
| `B54.svg` | `signaux/prescription/prescription-zonale/` |
| `B55.svg` | `signaux/prescription/prescription-zonale/` |
| `B6b1.svg` | `signaux/prescription/prescription-zonale/` |
| `B6b2.svg` | `signaux/prescription/prescription-zonale/` |
| `B6b3.svg` | `signaux/prescription/prescription-zonale/` |
| `B6b4.svg` | `signaux/prescription/prescription-zonale/` |
| `B6b5.svg` | `signaux/prescription/prescription-zonale/` |
| `B50a.svg` | `signaux/prescription/prescription-zonale/` |
| `B50b.svg` | `signaux/prescription/prescription-zonale/` |
| `B50c.svg` | `signaux/prescription/prescription-zonale/` |
| `B50d.svg` | `signaux/prescription/prescription-zonale/` |
| `B50e.svg` | `signaux/prescription/prescription-zonale/` |
| `B21-1.svg` | `signaux/prescription/obligation/` |
| `B21-2.svg` | `signaux/prescription/obligation/` |
| `B21a1.svg` | `signaux/prescription/obligation/` |
| `B21a2.svg` | `signaux/prescription/obligation/` |
| `B21b.svg` | `signaux/prescription/obligation/` |
| `B21c1.svg` | `signaux/prescription/obligation/` |
| `B21c2.svg` | `signaux/prescription/obligation/` |
| `B21d1.svg` | `signaux/prescription/obligation/` |
| `B21d2.svg` | `signaux/prescription/obligation/` |
| `B21e.svg` | `signaux/prescription/obligation/` |
| `B22b.svg` | `signaux/prescription/obligation/` |
| `B22c.svg` | `signaux/prescription/obligation/` |
| `B25-30.svg` | `signaux/prescription/obligation/` |
| `B25-50.svg` | `signaux/prescription/obligation/` |
| `B26.svg` | `signaux/prescription/obligation/` |
| `B27a.svg` | `signaux/prescription/obligation/` |
| `B27b.svg` | `signaux/prescription/obligation/` |
| `B41.svg` | `signaux/prescription/fin-obligation/` |
| `B42.svg` | `signaux/prescription/fin-obligation/` |
| `B43.svg` | `signaux/prescription/fin-obligation/` |
| `B44.svg` | `signaux/prescription/fin-obligation/` |
| `B45a.svg` | `signaux/prescription/fin-obligation/` |
| `B45b.svg` | `signaux/prescription/fin-obligation/` |
| `C1a.svg` | `signaux/indication/` |
| `C1b.svg` | `signaux/indication/` |
| `C1c.svg` | `signaux/indication/` |
| `C3.svg` | `signaux/indication/` |
| `C4a_30.svg` | `signaux/indication/` |
| `C4a_60.svg` | `signaux/indication/` |
| `C4a_70.svg` | `signaux/indication/` |
| `C4b_30.svg` | `signaux/indication/` |
| `C4b_60.svg` | `signaux/indication/` |
| `C4b_70.svg` | `signaux/indication/` |
| `C5.svg` | `signaux/indication/` |
| `C6.svg` | `signaux/indication/` |
| `C8.svg` | `signaux/indication/` |
| `C12.svg` | `signaux/indication/` |
| `C13a.svg` | `signaux/indication/` |
| `C13b.svg` | `signaux/indication/` |
| `C18.svg` | `signaux/indication/` |
| `C20a.svg` | `signaux/indication/` |
| `C20c.svg` | `signaux/indication/` |
| `C27.svg` | `signaux/indication/` |
| `C28_ex1.svg` | `signaux/indication/` |
| `C28_ex2.svg` | `signaux/indication/` |
| `C28_ex3.svg` | `signaux/indication/` |
| `C29a.svg` | `signaux/indication/` |
| `C29b.svg` | `signaux/indication/` |
| `C29c.svg` | `signaux/indication/` |
| `C30.svg` | `signaux/indication/` |
| `C107.svg` | `signaux/indication/` |
| `C108.svg` | `signaux/indication/` |
| `C111.svg` | `signaux/indication/` |
| `C112.svg` | `signaux/indication/` |
| `C207.svg` | `signaux/indication/` |
| `C208.svg` | `signaux/indication/` |
| `M4a.svg` | `signaux/panonceaux/m4/` |
| `M4b.svg` | `signaux/panonceaux/m4/` |
| `M4c.svg` | `signaux/panonceaux/m4/` |
| `M4f.svg` | `signaux/panonceaux/m4/` |
| `M4g.svg` | `signaux/panonceaux/m4/` |
| `M4h.svg` | `signaux/panonceaux/m4/` |
| `M4i.svg` | `signaux/panonceaux/m4/` |
| `M4p.svg` | `signaux/panonceaux/m4/` |
| `M4x.svg` | `signaux/panonceaux/m4/` |
| `M4y.svg` | `signaux/panonceaux/m4/` |
| `M5a.svg` | `signaux/panonceaux/m5/` |
| `M5b.svg` | `signaux/panonceaux/m5/` |
| `M6a.svg` | `signaux/panonceaux/m6/` |
| `M6h.svg` | `signaux/panonceaux/m6/` |
| `M8a.svg` | `signaux/panonceaux/m8/` |
| `M8b.svg` | `signaux/panonceaux/m8/` |
| `M8c.svg` | `signaux/panonceaux/m8/` |
| `M8d.svg` | `signaux/panonceaux/m8/` |
| `M8e.svg` | `signaux/panonceaux/m8/` |
| `M8f.svg` | `signaux/panonceaux/m8/` |
| `M9C.svg` | `signaux/panonceaux/m9/` |
| `M9D.svg` | `signaux/panonceaux/m9/` |
| `M9j1.svg` | `signaux/panonceaux/m9/` |
| `M9j2.svg` | `signaux/panonceaux/m9/` |
