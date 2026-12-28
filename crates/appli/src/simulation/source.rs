// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! La couleur de la photo en un point du sol, où les effacements cherchent leur enrobé. Affichage seulement.

use std::cell::RefCell;
use std::collections::HashMap;
use std::f64::consts::TAU;

use coeur::dessus::contour::Contour;
use coeur::repere::PointLocal;
use coeur::simulation::sol::SolSimulation;

use crate::photo::rendu_photo::Image;
use crate::simulation::enrobe::{SANS_IMAGE, place};

/// Maille (m) du sol où la visibilité n'est demandée qu'une fois : choix de Visura, les crêtes sont plus larges.
const MAILLE_DE_VISIBILITE: f64 = 0.5;
/// Marge (degrés) au-dessus du véhicule où l'enrobé ne se copie pas : choix de Visura, la caméra n'est pas montée
/// deux fois pareil.
const MARGE_DU_VEHICULE: f64 = 2.5;
/// Largeur (points) de l'image SD supposée quand elle n'est pas là.
const LARGEUR_SUPPOSEE: f64 = 2048.0;

/// Angle (radians) d'un texel du panorama `image`.
pub fn angle_d_un_texel(image: Option<&Image>) -> f64 {
    TAU / image.map_or(LARGEUR_SUPPOSEE, |i| f64::from(i.largeur.max(1)))
}

/// La place (`x`, `y`) du panorama est-elle sous le véhicule, ou à sa marge ? Sans contour relevé, on n'en sait rien : l'ellipse au
/// sol, bien plus grande que ce qu'on voit, priverait d'effacement tous les abords de la caméra.
fn sous_le_vehicule(contour: Contour, (x, y): (f64, f64)) -> bool {
    contour.elevations_du_vehicule().is_some_and(|elevations| {
        let colonnes = elevations.len();
        let place = x.rem_euclid(1.0) * colonnes as f64;
        let k = place.floor() as usize % colonnes;
        let (a, b) = (elevations[k], elevations[(k + 1) % colonnes]);
        let limite = f64::from(a) + f64::from(b - a) * place.fract();
        (0.5 - y) * 180.0 < limite + MARGE_DU_VEHICULE
    })
}

/// La couleur de `image` au point du sol, `None` s'il est caché par une crête ou par le véhicule ; sans image, un gris.
pub fn lecteur<'a>(
    image: Option<&'a Image>,
    sol: &'a SolSimulation,
    contour: Contour,
) -> impl Fn(PointLocal) -> Option<[f32; 3]> + 'a {
    let vers_la_photo = sol.vers_la_photo();
    let visibles = RefCell::new(HashMap::new());
    move |p| {
        let maille = [p.est, p.nord].map(|v| (v / MAILLE_DE_VISIBILITE).round() as i64);
        if !*visibles
            .borrow_mut()
            .entry(maille)
            .or_insert_with(|| sol.visible(p))
        {
            return None;
        }
        let ici = place(vers_la_photo(p));
        if sous_le_vehicule(contour, ici) {
            return None;
        }
        Some(image.map_or(SANS_IMAGE, |image| image.couleur_autour(ici)))
    }
}
