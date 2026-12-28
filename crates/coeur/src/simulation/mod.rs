// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Simulation d'aménagements : poser des objets sur le sol d'une photo 360°, jusqu'à 100 m environ
//! (`docs/SIMULATION.md`). Repère : mètres (est, nord) depuis la caméra ; directions brutes (avant correction de
//! l'inclinaison).
//!
//! Un fichier par rôle :
//! - [`courbe`] : courbe lisse passant par des points ;
//! - [`couloir`] : relief le long de la route, lu au LiDAR HD ;
//! - [`sol`] : sol vu de la caméra, correction du tangage et de la hauteur, incertitude ;
//! - [`traits`] : calage sur les traits d'une ligne discontinue ;
//! - [`reference`] : ligne de référence cliquée par l'utilisateur ;
//! - [`lignes`] : types de lignes de marquage ;
//! - [`objets`] : ce que l'utilisateur pose sur le sol ;
//! - [`milieu`] : milieu de la largeur laissée aux voitures, où s'appuie un axe ;
//! - [`peinture`] : maillage des marquages à dessiner sur la photo ;
//! - [`effacement`] : anciennes lignes couvertes par l'enrobé voisin ;
//! - [`masque`] : contours où la photo repasse devant ;
//! - [`modeles`] : catalogue des panneaux ;
//! - [`panneau`] : géométrie et maillage des panneaux, des mâts et de leurs ombres ;
//! - [`soleil`] : position du soleil à l'instant de la photo ;
//! - [`alertes`] : règles d'implantation qu'un panneau ne suit pas.

pub mod alertes;
pub mod couloir;
pub mod courbe;
pub mod effacement;
pub mod lignes;
pub mod masque;
pub mod milieu;
pub mod modeles;
pub mod objets;
pub mod panneau;
pub mod peinture;
pub mod reference;
pub mod sol;
pub mod soleil;
pub mod traits;

#[cfg(test)]
mod essais;
