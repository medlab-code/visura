// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Couleur ordinaire de l'enrobé au soleil, relevée à côté de la ligne de référence : la peinture part d'elle
//! (`peinture.wgsl`). Affichage seulement.

use crate::simulation::reference::Reference;
use crate::simulation::sol::SolSimulation;
use crate::simulation::trous::place;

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

fn luminance(couleur: [f32; 3]) -> f32 {
    couleur.iter().zip(LUMINANCE).map(|(c, p)| c * p).sum()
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
/// `lire_pixel` lit la couleur autour d'une direction `(cap, élévation)` brute dans la photo.
pub fn couleur_de_l_enrobe(
    sol: &SolSimulation,
    reference: &Reference,
    (droit, cote): (f64, f64),
    mut lire_pixel: impl FnMut((f64, f64)) -> [f32; 3],
) -> [f32; 3] {
    let courbe = reference.courbe();
    let pas = ((DEVANT.1 - DEVANT.0) / PAS).round() as u32;
    let releves: Vec<[f32; 3]> = (0..=pas)
        .map(|k| droit + DEVANT.0 + f64::from(k) * PAS)
        .flat_map(|s| DU_BORD.map(|d| courbe.point(s, cote * d)))
        .filter(|&p| sol.visible(p))
        .map(|p| lire_pixel(place(sol.vecteur_photo(p))))
        .collect();
    mediane_claire(releves)
}

#[cfg(test)]
mod tests {
    use super::*;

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
