// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Profil en travers de la route sous la photo : lecture du terrain, graphique, fenêtre et tracé sur la carte. Le calcul
//! est dans `coeur::profil` ; étude et choix de l'auteur : `docs/PROFILS.md`.

mod coupe;
mod dessin;
mod etat;
mod etiquettes;
mod fenetre;
mod lecture;
mod legende;
mod preferences;
mod scene;
mod trace;

#[cfg(test)]
mod essais;

pub use etat::ProfilEnTravers;
pub use fenetre::{PhotoDuProfil, afficher};
pub use preferences::{CLE_PROFIL, Preferences};
pub use trace::SurLaCarte;
