// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Vue du dessus : calcul pur d'une photo 360° posée sur le sol (conception : `docs/VUE-DU-DESSUS.md`).
//!
//! Un fichier par rôle : [`pose`] (hauteur et inclinaison retenues), [`terrain`] (grille, lissage, plan de la route sous
//! le véhicule), [`projection`] (point du sol vers pixel du panorama), [`cadre`] (emprise et orientation de l'image),
//! [`profils`] (profils de campagne), [`incertitude`] (incertitude d'une mesure, accélération latérale), [`surface`]
//! (longueur, aire et périmètre sur la carte). Aucune entrée-sortie : le terrain, les verticales et les hauteurs vérifiées sont
//! lus ailleurs et passés tels quels.
//!
//! Porté de `web-measures` (`src/dessus-terrain.js`, `src/dessus-webgl.js`, `py/web_profils.py`).

pub mod cadre;
pub mod incertitude;
pub mod pose;
pub mod profils;
pub mod projection;
pub mod surface;
pub mod terrain;
