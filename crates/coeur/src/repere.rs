// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Repère métrique local (est, nord) autour d'une origine, dans le plan tangent à l'ellipsoïde WGS 84.
//!
//! Calcul valable sur quelques centaines de mètres au plus : l'erreur due à la projection est négligeable devant la
//! précision du GPS. Porté de `web-measures` (`py/core/triangulation.py`).

use geo::geodesie::LonLat;

/// Demi-grand axe de l'ellipsoïde WGS 84 (celui des positions GPS), en mètres.
const WGS84_A: f64 = 6378137.0;
/// Carré de l'excentricité de l'ellipsoïde WGS 84.
const WGS84_E2: f64 = 0.00669437999014;

/// Position en mètres par rapport à l'origine du repère.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointLocal {
    pub est: f64,
    pub nord: f64,
}

/// Mètres par radian vers l'est (rayon du parallèle) et vers le nord (rayon de courbure du méridien) à la latitude
/// `lat0`, sur l'ellipsoïde WGS 84. Une sphère de rayon moyen (6 371 km) faussait les longueurs de 0,3 % en
/// est-ouest et de 0,05 % en nord-sud vers 47° N.
fn rayons(lat0: f64) -> (f64, f64) {
    let s2 = lat0.to_radians().sin().powi(2);
    let w = 1.0 - WGS84_E2 * s2;
    (
        WGS84_A / w.sqrt() * lat0.to_radians().cos(),
        WGS84_A * (1.0 - WGS84_E2) / (w * w.sqrt()),
    )
}

/// Coordonnées métriques (est, nord) de `p` autour de `origine`, dans le plan tangent à l'ellipsoïde.
pub fn vers_local(p: LonLat, origine: LonLat) -> PointLocal {
    let (est, nord) = rayons(origine.lat);
    PointLocal {
        est: est * (p.lon - origine.lon).to_radians(),
        nord: nord * (p.lat - origine.lat).to_radians(),
    }
}

/// Inverse de [`vers_local`].
pub fn vers_geographique(p: PointLocal, origine: LonLat) -> LonLat {
    let (est, nord) = rayons(origine.lat);
    LonLat {
        lon: origine.lon + (p.est / est).to_degrees(),
        lat: origine.lat + (p.nord / nord).to_degrees(),
    }
}

/// Point situé à `distance` mètres de `depart` dans la direction `cap` (degrés, 0 = nord, sens horaire).
pub fn decaler(depart: LonLat, cap: f64, distance: f64) -> LonLat {
    let a = cap.to_radians();
    let decalage = PointLocal {
        est: distance * a.sin(),
        nord: distance * a.cos(),
    };
    vers_geographique(decalage, depart)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIJON: LonLat = LonLat {
        lon: 5.0415,
        lat: 47.3220,
    };

    #[test]
    fn aller_retour_local_geographique() {
        let p = vers_geographique(
            PointLocal {
                est: 123.4,
                nord: -56.7,
            },
            DIJON,
        );
        let local = vers_local(p, DIJON);
        assert!((local.est - 123.4).abs() < 1e-6);
        assert!((local.nord + 56.7).abs() < 1e-6);
    }

    #[test]
    fn decalage_dans_les_quatre_directions() {
        for (cap, est, nord) in [
            (0.0, 0.0, 100.0),
            (90.0, 100.0, 0.0),
            (180.0, 0.0, -100.0),
            (225.0, -70.7107, -70.7107),
        ] {
            let local = vers_local(decaler(DIJON, cap, 100.0), DIJON);
            assert!((local.est - est).abs() < 1e-3, "cap {cap}");
            assert!((local.nord - nord).abs() < 1e-3, "cap {cap}");
        }
    }

    /// Longueur d'un degré à 45° N d'après les tables géodésiques : 78 847 m en longitude, 111 132 m en latitude
    /// (une sphère de 6 371 km donnerait 78 626 m et 111 195 m).
    #[test]
    fn longueur_d_un_degre_a_45_degres() {
        let origine = LonLat {
            lon: 1.0,
            lat: 45.0,
        };
        let est = vers_local(
            LonLat {
                lon: 1.001,
                lat: 45.0,
            },
            origine,
        )
        .est;
        assert!((est * 1000.0 - 78847.0).abs() < 2.0);
        let bas = LonLat {
            lon: 1.0,
            lat: 44.9995,
        };
        let nord = vers_local(
            LonLat {
                lon: 1.0,
                lat: 45.0005,
            },
            bas,
        )
        .nord;
        assert!((nord * 1000.0 - 111132.0).abs() < 2.0);
    }
}
