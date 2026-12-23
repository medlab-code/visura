// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Vue du dessus : calcul pur d'une photo 360° posée sur le sol (conception : `docs/VUE-DU-DESSUS.md`).
//!
//! Un fichier par rôle : [`pose`] (hauteur et inclinaison retenues), [`terrain`] (grille, lissage, plan de la route sous
//! le véhicule), [`projection`] (point du sol vers pixel du panorama), [`cadre`] (emprise et orientation de l'image),
//! [`profils`] (profils de campagne), [`incertitude`] (incertitude d'une mesure, accélération latérale), [`surface`]
//! (longueur, aire et périmètre sur la carte), et pour le véhicule masqué : [`contour`] (ce que le véhicule cache),
//! [`source`] (quelle photo fournit un point du sol), [`voisine`] (pose d'une photo voisine), [`tuiles`] (tuiles HD utiles),
//! pour l'export vers un SIG : [`geotiff`] (fichier GeoTIFF en Lambert 93),
//! et pour le recalage des photos les unes sur les autres (lot D4) : [`raccords`] (dessin en gris sur le sol, écarts par blocs,
//! ajustement des poses, contrôle à l'écart au bord). Aucune entrée-sortie : le terrain, les verticales et les hauteurs vérifiées sont
//! lus ailleurs et passés tels quels.
//!
//! Porté de `web-measures` (`src/dessus-terrain.js`, `src/dessus-webgl.js`, `py/web_profils.py`).

pub mod cadre;
pub mod contour;
pub mod geotiff;
pub mod incertitude;
pub mod masque;
pub mod nappe;
pub mod pose;
pub mod profils;
pub mod projection;
pub mod raccords;
#[cfg(test)]
mod scenes;
pub mod source;
pub mod surface;
pub mod terrain;
pub mod tuiles;
pub mod voisine;
