// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Profil en travers de la route sous la photo : lecture du terrain, graphique, fenêtre et tracé sur la carte. Le calcul
//! est dans `coeur::profil` ; étude et choix de l'auteur : `docs/PROFILS.md`.

mod analyse;
mod coupe;
mod curseurs;
mod dessin;
mod en_long;
mod etat;
mod etiquettes;
pub(crate) mod export;
mod fenetre;
mod lecture;
mod legende;
mod poignees;
mod preferences;
mod recalage;
mod saisie;
mod scene;
mod trace;

#[cfg(test)]
mod essais;

pub use etat::ProfilEnTravers;
pub use fenetre::{PhotoDuProfil, afficher};
pub use preferences::{CLE_PROFIL, Preferences};
pub use recalage::{Recalage, Recalages};
pub use saisie::{Geste, Saisie};
pub use trace::SurLaCarte;

// Détection légère du tablier, pour la vue du dessus : la lecture du profil reste à lui seul.
pub(crate) use lecture::{sens_de_la_photo, troncon_local};
