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
//! - [`reference`] : ligne de référence cliquée par l'utilisateur.

pub mod couloir;
pub mod courbe;
pub mod reference;
pub mod sol;
pub mod traits;

#[cfg(test)]
mod essais;
