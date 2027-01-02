// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Conversions géodésiques WGS 84 (RGF93) ↔ Lambert 93 (EPSG:2154).

use crate::Point2;
use serde::{Deserialize, Serialize};

/// Coordonnées géographiques en degrés décimaux (WGS 84 / RGF93, EPSG:4326).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LonLat {
    pub lon: f64,
    pub lat: f64,
}

/// Emprise rectangulaire en degrés décimaux (WGS 84, EPSG:4326).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EmpriseWgs84 {
    pub lon_min: f64,
    pub lat_min: f64,
    pub lon_max: f64,
    pub lat_max: f64,
}

impl EmpriseWgs84 {
    pub fn contient(self, p: LonLat) -> bool {
        p.lon >= self.lon_min
            && p.lon <= self.lon_max
            && p.lat >= self.lat_min
            && p.lat <= self.lat_max
    }

    pub fn intersecte(self, autre: Self) -> bool {
        self.lon_min <= autre.lon_max
            && self.lon_max >= autre.lon_min
            && self.lat_min <= autre.lat_max
            && self.lat_max >= autre.lat_min
    }

    /// Emprise élargie d'au moins `km` kilomètres de chaque côté.
    pub fn elargie(self, km: f64) -> Self {
        const KM_PAR_DEGRE: f64 = 111.1;
        let lat = km / KM_PAR_DEGRE;
        // Le plus loin de l'équateur, où un degré de longitude est le plus court
        let latitude = self.lat_min.abs().max(self.lat_max.abs());
        let lon = lat / latitude.to_radians().cos();
        Self {
            lon_min: self.lon_min - lon,
            lat_min: self.lat_min - lat,
            lon_max: self.lon_max + lon,
            lat_max: self.lat_max + lat,
        }
    }

    pub fn centre(self) -> LonLat {
        LonLat {
            lon: (self.lon_min + self.lon_max) / 2.0,
            lat: (self.lat_min + self.lat_max) / 2.0,
        }
    }

    /// Contour rectangulaire de l'emprise.
    pub fn anneau(self) -> Vec<LonLat> {
        [
            (self.lon_min, self.lat_min),
            (self.lon_max, self.lat_min),
            (self.lon_max, self.lat_max),
            (self.lon_min, self.lat_max),
        ]
        .map(|(lon, lat)| LonLat { lon, lat })
        .to_vec()
    }
}

/// Déplacement approché (plate-forme locale, suffisant pour quelques kilomètres) depuis `origine` suivant
/// le cap `cap_rad` (0 = nord, sens horaire) sur `distance_m` mètres.
pub fn deplacer_approx(origine: LonLat, cap_rad: f64, distance_m: f64) -> LonLat {
    let d_lat = (distance_m * cap_rad.cos()) / 111_320.0;
    let cos_lat = origine.lat.to_radians().cos().max(0.2);
    let d_lon = (distance_m * cap_rad.sin()) / (111_320.0 * cos_lat);
    LonLat {
        lon: origine.lon + d_lon,
        lat: origine.lat + d_lat,
    }
}

/// Écart de longitude approché (degrés) correspondant à `metres` à la latitude `lat_deg`.
pub fn demi_angle_lon(lat_deg: f64, metres: f64) -> f64 {
    let cos_lat = lat_deg.to_radians().cos().max(0.2);
    metres / (111_320.0 * cos_lat)
}

/// Constantes officielles de la projection Lambert 93 (RGF93, EPSG:2154), IGN ALG0001–ALG0004.
const LAMBERT93_N: f64 = 0.725_607_765_053_267;
const LAMBERT93_C: f64 = 11_754_255.426_096;
const LAMBERT93_XS: f64 = 700_000.0;
const LAMBERT93_YS: f64 = 12_655_612.049_876;
const LAMBERT93_E: f64 = 0.081_819_191_042_815_8;
const LAMBERT93_LON0_DEG: f64 = 3.0;

/// Projection directe WGS 84 / RGF93 (degrés) → Lambert 93 (mètres), IGN ALG0001–ALG0003.
pub fn wgs84_vers_lambert93(p: LonLat) -> Point2 {
    let phi = p.lat.to_radians();
    let e_sin = LAMBERT93_E * phi.sin();
    let lat_iso = (std::f64::consts::FRAC_PI_4 + 0.5 * phi).tan().ln()
        + 0.5 * LAMBERT93_E * ((1.0 - e_sin) / (1.0 + e_sin)).ln();
    let r = LAMBERT93_C * (-LAMBERT93_N * lat_iso).exp();
    let gamma = LAMBERT93_N * (p.lon - LAMBERT93_LON0_DEG).to_radians();
    Point2 {
        x: LAMBERT93_XS + r * gamma.sin(),
        y: LAMBERT93_YS - r * gamma.cos(),
    }
}

/// Projection inverse Lambert 93 (mètres) → WGS 84 / RGF93 (degrés), IGN ALG0004.
pub fn lambert93_vers_wgs84(p: Point2) -> LonLat {
    let dx = p.x - LAMBERT93_XS;
    let dy = p.y - LAMBERT93_YS;
    let r = dx.hypot(dy);
    let lon = LAMBERT93_LON0_DEG + dx.atan2(LAMBERT93_YS - p.y).to_degrees() / LAMBERT93_N;
    let lat_iso = -(r / LAMBERT93_C).ln() / LAMBERT93_N;

    let mut lat = 2.0 * lat_iso.exp().atan() - std::f64::consts::FRAC_PI_2;
    for _ in 0..20 {
        let e_sin = LAMBERT93_E * lat.sin();
        let suivante = 2.0
            * (((1.0 + e_sin) / (1.0 - e_sin)).powf(0.5 * LAMBERT93_E) * lat_iso.exp()).atan()
            - std::f64::consts::FRAC_PI_2;
        if (suivante - lat).abs() < 1e-12 {
            lat = suivante;
            break;
        }
        lat = suivante;
    }

    LonLat {
        lon,
        lat: lat.to_degrees(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origine_lambert93() {
        let p = wgs84_vers_lambert93(LonLat {
            lon: 3.0,
            lat: 46.5,
        });
        assert!((p.x - 700_000.0).abs() < 1e-3, "x = {}", p.x);
        assert!((p.y - 6_600_000.0).abs() < 1e-3, "y = {}", p.y);
    }

    #[test]
    fn le_centre_du_cone_est_le_pole() {
        let pole = lambert93_vers_wgs84(Point2 {
            x: LAMBERT93_XS,
            y: LAMBERT93_YS,
        });
        assert_eq!(pole.lon, LAMBERT93_LON0_DEG);
        assert!((pole.lat - 90.0).abs() < 1e-9, "lat : {}", pole.lat);
    }

    #[test]
    fn aller_retour_france_metropolitaine() {
        let villes = [
            LonLat {
                lon: 5.041_48,
                lat: 47.322_05,
            }, // Dijon
            LonLat {
                lon: 2.352_22,
                lat: 48.856_61,
            }, // Paris
            LonLat {
                lon: -4.486_08,
                lat: 48.390_39,
            }, // Brest
            LonLat {
                lon: 7.261_95,
                lat: 43.710_17,
            }, // Nice
            LonLat {
                lon: 7.752_11,
                lat: 48.573_41,
            }, // Strasbourg
        ];

        for orig in villes {
            let l93 = wgs84_vers_lambert93(orig);
            let retour = lambert93_vers_wgs84(l93);
            assert!(
                (retour.lon - orig.lon).abs() < 1e-9,
                "lon: {} vs {}",
                retour.lon,
                orig.lon
            );
            assert!(
                (retour.lat - orig.lat).abs() < 1e-9,
                "lat: {} vs {}",
                retour.lat,
                orig.lat
            );
            let l93_2 = wgs84_vers_lambert93(retour);
            assert!((l93_2.x - l93.x).abs() < 1e-6);
            assert!((l93_2.y - l93.y).abs() < 1e-6);
        }
    }

    #[test]
    fn deplacer_approx_nord_et_est_est_symetrique() {
        let orig = LonLat {
            lon: 5.0,
            lat: 47.0,
        };
        let nord = deplacer_approx(orig, 0.0, 1_000.0);
        let sud = deplacer_approx(orig, std::f64::consts::PI, 1_000.0);
        assert!((nord.lat - orig.lat - (orig.lat - sud.lat)).abs() < 1e-12);
        assert!((nord.lon - orig.lon).abs() < 1e-12);
        let est = deplacer_approx(orig, std::f64::consts::FRAC_PI_2, 1_000.0);
        assert!((est.lon - orig.lon - demi_angle_lon(orig.lat, 1_000.0)).abs() < 1e-12);
        assert!((est.lat - orig.lat).abs() < 1e-12);
    }
}
