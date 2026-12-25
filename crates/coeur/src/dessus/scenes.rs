// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Scènes de synthèse communes aux tests de `coeur::dessus` (compilé pour les tests seulement).

use geo::geodesie::LonLat;

use crate::dessus::pose::{
    OrigineHauteur, OrigineInclinaison, OrigineSigmaSol, PoseDessus, SigmaInclinaison,
};
use crate::dessus::terrain::{COTE_VUE, Grille};
use crate::inclinaison::verticale_depuis_composantes;

/// Pose sur LiDAR HD : caméra à `hauteur` m au-dessus d'un sol à 300 m, de cap `cap`, penchée de `avant` et `droite`
/// degrés (composantes de la verticale vraie), inclinaison de la route à ±0,5° en tangage et ±1° en roulis.
pub fn une_pose(hauteur: f64, cap: f64, avant: f64, droite: f64) -> PoseDessus {
    PoseDessus {
        position: LonLat {
            lon: 5.0,
            lat: 47.0,
        },
        cap,
        hauteur,
        origine_hauteur: OrigineHauteur::Profil,
        hauteur_sigma: 0.04,
        verticale_vraie: verticale_depuis_composantes(avant, droite, cap),
        sigma_inclinaison: SigmaInclinaison {
            tangage: 0.5,
            roulis: 1.0,
        },
        origine_inclinaison: OrigineInclinaison::Route,
        sol_plat: None,
        niveau_sol: Some(300.0),
        sigma_sol: 0.02,
        origine_sigma_sol: OrigineSigmaSol::LidarHd,
    }
}

/// Terrain de la vue du dessus à 300 m d'altitude, plus `hauteur(est, nord)`.
pub fn terrain(hauteur: impl Fn(f64, f64) -> f64) -> Grille {
    let demi = (COTE_VUE / 2) as f64;
    let altitudes = (0..COTE_VUE * COTE_VUE)
        .map(|k| ((k % COTE_VUE) as f64 - demi, (k / COTE_VUE) as f64 - demi))
        .map(|(est, nord)| 300.0 + hauteur(est, nord))
        .collect();
    Grille::nouvelle(COTE_VUE, altitudes).expect("grille de côté impair")
}
