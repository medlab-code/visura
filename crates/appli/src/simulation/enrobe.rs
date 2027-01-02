// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Couleur ordinaire de l'enrobé au soleil, relevée dans la photo à côté de la ligne de référence : la peinture part
//! d'elle (`peinture.wgsl`). Affichage seulement.

use coeur::simulation::reference::Reference;
use coeur::simulation::sol::SolSimulation;

pub use coeur::simulation::enrobe::SANS_IMAGE;

use crate::photo::rendu_photo::Image;

/// Couleur de l'enrobé ; `droit` : abscisse de la courbe au droit de la caméra, `cote` : côté de la chaussée.
pub fn couleur_de_l_enrobe(
    image: Option<&Image>,
    sol: &SolSimulation,
    reference: &Reference,
    place_de_la_camera: (f64, f64),
) -> [f32; 3] {
    image.map_or(SANS_IMAGE, |image| {
        coeur::simulation::enrobe::couleur_de_l_enrobe(sol, reference, place_de_la_camera, |uv| {
            image.couleur_autour(uv)
        })
    })
}
