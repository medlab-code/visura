<!--
SPDX-FileCopyrightText: 2026 Cédric COCHART
SPDX-License-Identifier: GPL-2.0-or-later
-->

# Polices des panneaux à texte

Copies sans retouche de polices du dépôt `medlab-code/ressources-iisr`, commit
`75b5aaf8f54924dd991578c4642e4fff32dea90b`. Elles sont embarquées à la compilation par
`crates/coeur/src/simulation/direction/polices.rs`, qui compose les panneaux `EB10`, `EB20`, `E31`, `D21` et `D29`.

| Fichier | Dossier d'origine | Auteur et origine | Licence |
|---|---|---|---|
| `Typoroute2002-L1_100.ttf` | `polices/typoroute/ttf/` | Gwenaël Jouvin, dépôt [Typoroute](https://framagit.org/gwenj/typoroute), commit `d608a3c993f6692312b1b87ecb71d3a4cff1be84` | `SIL OFL 1.1` (`Typoroute-OFL.txt`), nom réservé « Typoroute » |
| `IISR2002-L2-provisoire.ttf` | `polices/provisoires-iisr/` | Tracés des SVG du Cerema et caractères construits d'après l'annexe I de l'IISR (1re partie) | `Etalab-2.0` |
| `IISR2002-L4-clair-provisoire.ttf` | `polices/provisoires-iisr/` | idem | `Etalab-2.0` |
| `IISR2002-L4-fonce-provisoire.ttf` | `polices/provisoires-iisr/` | idem | `Etalab-2.0` |

Les polices `L2` et `L4` sont des **modèles provisoires non officiels**, faits pour les simulations visuelles et non pour la
fabrication de panneaux ; elles n'utilisent pas le nom « Typoroute ». Détail :
`polices/provisoires-iisr/LISEZMOI.md` du dépôt d'origine.
