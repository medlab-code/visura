// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Longueur, aire et périmètre de ce qui est tracé sur la carte, sur le plan local du premier sommet.
//!
//! Porté de `web-measures` : `areaOf` et `lengthTo` (`src/dessus.js`), `App.add_map_area` (`py/web_app.py:1180`).

use geo::geodesie::LonLat;

use crate::repere::{PointLocal, vers_local};

/// Longueur (m) ou aire (m²) en deçà de laquelle une mesure sur la carte est nulle (second clic au même endroit) :
/// `MIN_LENGTH`, `src/dessus.js:52`.
pub const MESURE_MIN: f64 = 0.05;

/// Sommets du contour sur le plan local du premier sommet.
fn en_local(contour: &[LonLat]) -> Vec<PointLocal> {
    contour
        .first()
        .map(|origine| contour.iter().map(|&p| vers_local(p, *origine)).collect())
        .unwrap_or_default()
}

/// Côtés du contour fermé : chaque sommet et le suivant, le dernier et le premier compris.
fn cotes(local: &[PointLocal]) -> impl Iterator<Item = (PointLocal, PointLocal)> + '_ {
    local
        .iter()
        .zip(local.iter().cycle().skip(1))
        .map(|(&p, &q)| (p, q))
}

/// Longueur (m) entre deux points, sur le plan local du premier.
pub fn longueur(a: LonLat, b: LonLat) -> f64 {
    let p = vers_local(b, a);
    p.est.hypot(p.nord)
}

/// Aire (m²) du contour (formule des lacets), ouvert : le dernier sommet se relie au premier.
pub fn aire(contour: &[LonLat]) -> f64 {
    let somme: f64 = cotes(&en_local(contour))
        .map(|(p, q)| p.est * q.nord - q.est * p.nord)
        .sum();
    somme.abs() / 2.0
}

/// Périmètre (m) du contour fermé.
pub fn perimetre(contour: &[LonLat]) -> f64 {
    cotes(&en_local(contour))
        .map(|(p, q)| (q.est - p.est).hypot(q.nord - p.nord))
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repere::vers_geographique;

    const ORIGINE: LonLat = LonLat {
        lon: 5.0,
        lat: 47.0,
    };

    /// Sommets donnés en mètres (est, nord) autour de l'origine.
    fn contour(sommets: &[(f64, f64)]) -> Vec<LonLat> {
        sommets
            .iter()
            .map(|&(est, nord)| vers_geographique(PointLocal { est, nord }, ORIGINE))
            .collect()
    }

    #[test]
    fn aire_et_perimetre_d_un_carre() {
        let carre = contour(&[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)]);
        assert!((aire(&carre) - 100.0).abs() < 1e-3);
        assert!((perimetre(&carre) - 40.0).abs() < 1e-6);
        // Même résultat dans l'autre sens
        let inverse: Vec<LonLat> = carre.iter().rev().copied().collect();
        assert!((aire(&inverse) - 100.0).abs() < 1e-3);
    }

    #[test]
    fn aire_et_perimetre_d_un_triangle_rectangle() {
        // Côtés de 3 et 4 m, hypoténuse de 5 m : aire 6 m², périmètre 12 m
        let triangle = contour(&[(0.0, 0.0), (4.0, 0.0), (0.0, 3.0)]);
        assert!((aire(&triangle) - 6.0).abs() < 1e-4);
        assert!((perimetre(&triangle) - 12.0).abs() < 1e-5);
    }

    #[test]
    fn contours_trop_courts() {
        assert_eq!(aire(&[]), 0.0);
        assert_eq!(perimetre(&[]), 0.0);
        let un = contour(&[(1.0, 1.0)]);
        assert_eq!(aire(&un), 0.0);
        assert_eq!(perimetre(&un), 0.0);
        // Deux sommets : aller-retour, aire nulle
        let deux = contour(&[(0.0, 0.0), (6.0, 8.0)]);
        assert!(aire(&deux).abs() < 1e-9);
        assert!((perimetre(&deux) - 20.0).abs() < 1e-5);
    }

    #[test]
    fn longueur_d_un_segment_sur_le_plan_du_premier_point() {
        let points = contour(&[(0.0, 0.0), (6.0, 8.0)]);
        assert!((longueur(points[0], points[1]) - 10.0).abs() < 1e-5);
        assert_eq!(longueur(points[0], points[0]), 0.0);
    }
}
