// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Position du soleil à l'instant d'une photo, pour les ombres. Algorithme de la NOAA, d'après Meeus, simplifié : la
//! réfraction est négligée.

use geo::geodesie::LonLat;

use crate::points::{Vecteur, direction};

/// Jour julien de l'instant 0 d'Unix (1er janvier 1970 à 0 h).
const JOUR_JULIEN_UNIX: f64 = 2_440_587.5;
/// Jour julien du 1er janvier 2000 à 12 h.
const J2000: f64 = 2_451_545.0;

/// Direction du soleil, en degrés.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Soleil {
    /// Depuis le nord vers l'est.
    pub azimut: f64,
    /// Au-dessus de l'horizon.
    pub hauteur: f64,
}

/// (déclinaison en radians, équation du temps en minutes) au siècle julien `t` compté depuis J2000.
fn declinaison_et_equation(t: f64) -> (f64, f64) {
    let longitude_moyenne = (280.46646 + 36_000.769_83 * t)
        .rem_euclid(360.0)
        .to_radians();
    let anomalie = (357.52911 + 35_999.050_29 * t).to_radians();
    let excentricite = 0.016_708_634 - 0.000_042_037 * t;
    let centre = (1.914602 - 0.004817 * t) * anomalie.sin()
        + 0.019993 * (2.0 * anomalie).sin()
        + 0.000289 * (3.0 * anomalie).sin();
    let noeud = (125.04 - 1934.136 * t).to_radians();
    let apparente = longitude_moyenne + (centre - 0.00569 - 0.00478 * noeud.sin()).to_radians();
    let obliquite = (23.439291 - 0.0130042 * t + 0.00256 * noeud.cos()).to_radians();
    let declinaison = (obliquite.sin() * apparente.sin()).asin();
    let y = (obliquite / 2.0).tan().powi(2);
    let equation = y * (2.0 * longitude_moyenne).sin() - 2.0 * excentricite * anomalie.sin()
        + 4.0 * excentricite * y * anomalie.sin() * (2.0 * longitude_moyenne).cos()
        - 0.5 * y * y * (4.0 * longitude_moyenne).sin()
        - 1.25 * excentricite * excentricite * (2.0 * anomalie).sin();
    (declinaison, 4.0 * equation.to_degrees())
}

impl Soleil {
    /// Soleil vu de `position` à l'`instant` (secondes Unix, temps universel).
    pub fn a(instant: f64, position: LonLat) -> Self {
        let jour = instant / 86_400.0 + JOUR_JULIEN_UNIX;
        let (declinaison, equation) = declinaison_et_equation((jour - J2000) / 36_525.0);
        let minutes = instant.rem_euclid(86_400.0) / 60.0;
        let temps_solaire = (minutes + equation + 4.0 * position.lon).rem_euclid(1440.0);
        let angle_horaire = (temps_solaire / 4.0 - 180.0).to_radians();
        let latitude = position.lat.to_radians();
        let sinus = latitude.sin() * declinaison.sin()
            + latitude.cos() * declinaison.cos() * angle_horaire.cos();
        let est = -angle_horaire.sin() * declinaison.cos();
        let nord = latitude.cos() * declinaison.sin()
            - latitude.sin() * declinaison.cos() * angle_horaire.cos();
        Self {
            azimut: est.atan2(nord).to_degrees().rem_euclid(360.0),
            hauteur: sinus.clamp(-1.0, 1.0).asin().to_degrees(),
        }
    }

    /// Vecteur unitaire (est, nord, haut) vers le soleil.
    pub fn direction(&self) -> Vecteur {
        direction(self.azimut, self.hauteur)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIEU: LonLat = LonLat {
        lon: 5.0,
        lat: 47.0,
    };
    /// Instants Unix à 0 h des 20 mars, 21 juin et 21 décembre 2026.
    const EQUINOXE: f64 = 1_773_964_800.0;
    const ETE: f64 = 1_782_000_000.0;
    const HIVER: f64 = 1_797_811_200.0;
    /// Obliquité de l'écliptique (degrés) : déclinaison aux solstices.
    const OBLIQUITE: f64 = 23.44;

    /// Instant de la journée où le soleil est le plus haut, à la minute.
    fn midi(jour: f64) -> f64 {
        (0..1440)
            .map(|minute| jour + f64::from(minute) * 60.0)
            .max_by(|&a, &b| {
                Soleil::a(a, LIEU)
                    .hauteur
                    .total_cmp(&Soleil::a(b, LIEU).hauteur)
            })
            .expect("une journée")
    }

    #[test]
    fn a_midi_la_hauteur_est_la_colatitude_plus_la_declinaison() {
        for (jour, declinaison) in [(EQUINOXE, 0.0), (ETE, OBLIQUITE), (HIVER, -OBLIQUITE)] {
            let soleil = Soleil::a(midi(jour), LIEU);
            let attendue = 90.0 - LIEU.lat + declinaison;
            assert!((soleil.hauteur - attendue).abs() < 0.5, "{soleil:?}");
            assert!((soleil.azimut - 180.0).abs() < 0.5, "{soleil:?}");
        }
    }

    #[test]
    fn le_matin_et_le_soir_sont_symetriques() {
        let midi = midi(ETE);
        let matin = Soleil::a(midi - 4.0 * 3600.0, LIEU);
        let soir = Soleil::a(midi + 4.0 * 3600.0, LIEU);
        assert!(
            (matin.hauteur - soir.hauteur).abs() < 0.5,
            "{matin:?} {soir:?}"
        );
        assert!((matin.azimut + soir.azimut - 360.0).abs() < 0.5);
        assert!(matin.azimut < 180.0 && soir.azimut > 180.0);
    }

    #[test]
    fn a_l_equinoxe_il_se_leve_plein_est() {
        let midi = midi(EQUINOXE);
        let lever = (0..720)
            .map(|minute| Soleil::a(midi - f64::from(minute) * 60.0, LIEU))
            .find(|soleil| soleil.hauteur <= 0.0)
            .expect("lever");
        assert!((lever.azimut - 90.0).abs() < 0.5, "{lever:?}");
        let [est, nord, haut] = lever.direction();
        assert!(est > 0.99 && nord.abs() < 0.01 && haut.abs() < 0.01);
    }
}
