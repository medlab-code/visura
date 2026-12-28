// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Couleur ordinaire de l'enrobé au soleil, relevée dans la photo à côté de la ligne de référence : la peinture part
//! d'elle (`peinture.wgsl`). Affichage seulement.

use std::f64::consts::{PI, TAU};

use coeur::points::Vecteur;
use coeur::simulation::reference::Reference;
use coeur::simulation::sol::SolSimulation;

use crate::photo::rendu_photo::Image;

/// Distances (m) du bord, côté chaussée, des points relevés : choix de Visura, dans la voie de la caméra.
const DU_BORD: [f64; 4] = [0.8, 1.4, 2.0, 2.6];
/// Abscisses (m) devant la caméra : premier et dernier points, et pas. Choix de Visura : au-delà du véhicule, et assez
/// près pour que la photo montre l'enrobé.
const DEVANT: (f64, f64) = (4.0, 20.0);
const PAS: f64 = 0.5;
/// Bornes d'une couleur d'enrobé crédible (0 à 1) : choix de Visura.
const BORNES: [f32; 2] = [0.15, 0.85];
/// Sans image : gris moyen.
pub const SANS_IMAGE: [f32; 3] = [0.5; 3];
/// Poids du rouge, du vert et du bleu dans la luminance (UIT-R BT.709).
const LUMINANCE: [f32; 3] = [0.2126, 0.7152, 0.0722];

/// Place normalisée (0 à 1) dans le panorama d'une direction de la photo, comme `place_equirectangulaire` de
/// `panorama.wgsl`.
pub fn place([x, y, z]: Vecteur) -> (f64, f64) {
    let lacet = x.atan2(z);
    let tangage = y.atan2(x.hypot(z));
    (lacet / TAU + 0.5, 0.5 - tangage / PI)
}

fn luminance(couleur: [f32; 3]) -> f32 {
    couleur.iter().zip(LUMINANCE).map(|(c, p)| c * p).sum()
}

/// Les couleurs lues sur le sol, du côté `cote` (−1 à gauche, +1 à droite) de la ligne de référence.
fn releves(
    image: &Image,
    sol: &SolSimulation,
    reference: &Reference,
    (droit, cote): (f64, f64),
) -> Vec<[f32; 3]> {
    let courbe = reference.courbe();
    let pas = ((DEVANT.1 - DEVANT.0) / PAS).round() as u32;
    (0..=pas)
        .map(|k| droit + DEVANT.0 + f64::from(k) * PAS)
        .flat_map(|s| DU_BORD.map(|d| courbe.point(s, cote * d)))
        .filter(|&p| sol.visible(p))
        .map(|p| image.couleur_autour(place(sol.vecteur_photo(p))))
        .collect()
}

/// Médiane, canal par canal, de la moitié la plus claire : l'enrobé au soleil reste la référence si une ombre traverse.
fn mediane_claire(mut couleurs: Vec<[f32; 3]>) -> [f32; 3] {
    if couleurs.is_empty() {
        return SANS_IMAGE;
    }
    couleurs.sort_by(|&a, &b| luminance(b).total_cmp(&luminance(a)));
    couleurs.truncate(couleurs.len().div_ceil(2));
    std::array::from_fn(|canal| {
        let mut valeurs: Vec<f32> = couleurs.iter().map(|c| c[canal]).collect();
        valeurs.sort_by(f32::total_cmp);
        let milieu = valeurs.len() / 2;
        let mediane = if valeurs.len().is_multiple_of(2) {
            (valeurs[milieu - 1] + valeurs[milieu]) / 2.0
        } else {
            valeurs[milieu]
        };
        mediane.clamp(BORNES[0], BORNES[1])
    })
}

/// Couleur de l'enrobé ; `droit` : abscisse de la courbe au droit de la caméra, `cote` : côté de la chaussée.
pub fn couleur_de_l_enrobe(
    image: Option<&Image>,
    sol: &SolSimulation,
    reference: &Reference,
    place_de_la_camera: (f64, f64),
) -> [f32; 3] {
    image.map_or(SANS_IMAGE, |image| {
        mediane_claire(releves(image, sol, reference, place_de_la_camera))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_place_suit_le_panorama() {
        assert_eq!(place([0.0, 0.0, 1.0]), (0.5, 0.5));
        let (x, y) = place([1.0, -1.0, 0.0]);
        assert!((x - 0.75).abs() < 1e-9 && (y - 0.75).abs() < 1e-9);
    }

    #[test]
    fn la_mediane_ignore_l_ombre_et_reste_bornee() {
        let soleil = [0.5, 0.45, 0.4];
        let ombre = [0.2, 0.2, 0.2];
        let couleurs = [vec![ombre; 6], vec![soleil; 5], vec![[1.0; 3]; 1]].concat();
        assert_eq!(mediane_claire(couleurs), soleil);
        assert_eq!(mediane_claire(vec![[0.0; 3], [0.02; 3]]), [BORNES[0]; 3]);
        assert_eq!(mediane_claire(Vec::new()), SANS_IMAGE);
    }
}
