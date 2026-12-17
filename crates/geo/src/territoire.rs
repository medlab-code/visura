// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Territoire couvert : la Côte-d'Or (21), ses départements limitrophes et leurs emprises.

use crate::geodesie::EmpriseWgs84;

/// Emprise de la Côte-d'Or (21), source : IGN ADMINEXPRESS-COG-CARTO-PE.LATEST:departement (13/12/2026).
pub const EMPRISE_COTE_DOR: EmpriseWgs84 = EmpriseWgs84 {
    lon_min: 4.0652,
    lat_min: 46.8998,
    lon_max: 5.5184,
    lat_max: 48.0313,
};

/// Union de la Côte-d'Or (21) et de ses départements limitrophes (10, 39, 52, 58, 70, 71, 89),
/// pour autoriser le débordement des autoroutes. Source : IGN ADMINEXPRESS-COG-CARTO-PE.LATEST (13/12/2026).
pub const EMPRISE_COTE_DOR_ET_LIMITROPHES: EmpriseWgs84 = EmpriseWgs84 {
    lon_min: 2.8449,
    lat_min: 46.1561,
    lon_max: 6.8236,
    lat_max: 48.7167,
};

/// Emprise de la Côte-d'Or élargie de 50 km autour de ses frontières (limite de requêtage).
pub const EMPRISE_COTE_DOR_50KM: EmpriseWgs84 = EmpriseWgs84 {
    lon_min: 3.3952,
    lat_min: 46.4498,
    lon_max: 6.1884,
    lat_max: 48.4813,
};

/// Code INSEE de la Côte-d'Or.
pub const DEPARTEMENT_COTE_DOR: &str = "21";
/// Codes INSEE des départements limitrophes de la Côte-d'Or.
pub const DEPARTEMENTS_LIMITROPHES: &[&str] = &["10", "39", "52", "58", "70", "71", "89"];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geodesie::LonLat;

    #[test]
    fn emprise_cote_dor_et_limitrophes() {
        let dijon = LonLat {
            lon: 5.041_48,
            lat: 47.322_05,
        };
        let auxerre = LonLat {
            lon: 3.571_4,
            lat: 47.798_2,
        };
        let paris = LonLat {
            lon: 2.352_22,
            lat: 48.856_61,
        };
        assert!(EMPRISE_COTE_DOR.contient(dijon));
        assert!(EMPRISE_COTE_DOR_ET_LIMITROPHES.contient(dijon));

        assert!(!EMPRISE_COTE_DOR.contient(auxerre));
        assert!(EMPRISE_COTE_DOR_ET_LIMITROPHES.contient(auxerre));

        assert!(!EMPRISE_COTE_DOR.contient(paris));
        assert!(!EMPRISE_COTE_DOR_ET_LIMITROPHES.contient(paris));

        let chalon = LonLat {
            lon: 4.853_7,
            lat: 46.780_8,
        };
        let langres = LonLat {
            lon: 5.333_7,
            lat: 47.862_5,
        };
        let lyon = LonLat {
            lon: 4.835_7,
            lat: 45.764_0,
        };
        assert!(EMPRISE_COTE_DOR_50KM.contient(dijon));
        assert!(EMPRISE_COTE_DOR_50KM.contient(chalon));
        assert!(EMPRISE_COTE_DOR_50KM.contient(langres));
        assert!(!EMPRISE_COTE_DOR_50KM.contient(paris));
        assert!(!EMPRISE_COTE_DOR_50KM.contient(lyon));

        assert!(EMPRISE_COTE_DOR.intersecte(EMPRISE_COTE_DOR_ET_LIMITROPHES));
        let loin = EmpriseWgs84 {
            lon_min: -5.0,
            lat_min: 48.0,
            lon_max: -4.0,
            lat_max: 49.0,
        };
        assert!(!EMPRISE_COTE_DOR_ET_LIMITROPHES.intersecte(loin));
    }
}
