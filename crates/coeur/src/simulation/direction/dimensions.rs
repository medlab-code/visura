// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Hauteurs de caractères et dimensions normalisées des panneaux (`dimensions.py`).

/// Unités SVG par millimètre réel : dessin au 1:5, 100 unités par millimètre du SVG.
pub const UNITES_PAR_MM: f64 = 20.0;

/// Série réglementaire des hauteurs de caractères, en mm (IISR 1re partie, art. 11 § C).
pub const SERIE: [f64; 14] = [
    20.0, 25.0, 30.0, 40.0, 50.0, 62.5, 80.0, 100.0, 125.0, 160.0, 200.0, 250.0, 320.0, 400.0,
];

/// Hauteur d'un panneau D ou EB : longueurs mini, maxi, et mini avec une pointe de flèche, en mm
/// (IISR 1re partie, art. 5-3 § 2).
const HAUTEURS: [(f64, f64, f64, f64); 8] = [
    (250.0, 800.0, 2200.0, 800.0),
    (300.0, 800.0, 2500.0, 800.0),
    (400.0, 800.0, 3500.0, 800.0),
    (500.0, 800.0, 3500.0, 1000.0),
    (600.0, 1000.0, 3500.0, 1300.0),
    (750.0, 1300.0, 3500.0, 1600.0),
    (900.0, 1600.0, 3500.0, 1900.0),
    (1200.0, 1900.0, 3500.0, 2200.0),
];
const LONGUEURS: [f64; 9] = [
    800.0, 1000.0, 1300.0, 1600.0, 1900.0, 2200.0, 2500.0, 3000.0, 3500.0,
];

fn indice_gamme(mm: f64) -> usize {
    SERIE
        .iter()
        .position(|&v| v >= mm - 1e-6)
        .unwrap_or(SERIE.len() - 1)
}

pub fn gamme_superieure(hc: f64) -> f64 {
    SERIE[(indice_gamme(hc) + 1).min(SERIE.len() - 1)]
}

pub fn gamme_inferieure(hc: f64) -> f64 {
    SERIE[indice_gamme(hc).saturating_sub(1)]
}

/// Longueur commune et hauteurs normalisées de panneaux superposés, en mm. `largeur_pour(hauteurs)` donne la longueur
/// minimale du contenu. Hors tableau, les dimensions vont de 100 en 100 mm.
pub fn normaliser(
    hauteurs: &[f64],
    largeur_pour: impl Fn(&[f64]) -> f64,
    a_pointe: bool,
) -> (f64, Vec<f64>) {
    let hauteur_au_moins = |haut: f64| {
        HAUTEURS
            .iter()
            .map(|ligne| ligne.0)
            .find(|&h| h >= haut - 0.01)
            .unwrap_or_else(|| ((haut - 0.01) / 100.0).ceil() * 100.0)
    };
    // Longueurs mini et maxi d'un panneau de cette hauteur (une hauteur du tableau, ou au-delà).
    let bornes = |hauteur: f64| {
        let ligne = HAUTEURS
            .iter()
            .find(|l| l.0 >= hauteur)
            .unwrap_or(&HAUTEURS[HAUTEURS.len() - 1]);
        (if a_pointe { ligne.3 } else { ligne.1 }, ligne.2)
    };

    let mut hauteurs: Vec<f64> = hauteurs.iter().map(|&h| hauteur_au_moins(h)).collect();
    loop {
        let besoin = hauteurs
            .iter()
            .map(|&h| bornes(h).0)
            .fold(largeur_pour(&hauteurs), f64::max);
        let longueur = LONGUEURS
            .iter()
            .copied()
            .find(|&v| v >= besoin - 0.01)
            .unwrap_or_else(|| ((besoin - 0.01) / 100.0).ceil() * 100.0);
        // Lignes 250 et 300 : longueur maxi dépassée, le panneau passe à la hauteur suivante.
        let dans_le_tableau = longueur.min(LONGUEURS[LONGUEURS.len() - 1]);
        let mut change = false;
        for h in &mut hauteurs {
            if dans_le_tableau > bornes(*h).1 {
                *h = hauteur_au_moins(*h + 1.0);
                change = true;
            }
        }
        if !change {
            return (longueur, hauteurs);
        }
    }
}
