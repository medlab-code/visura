// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Scènes de synthèse communes aux essais de la simulation.

use std::sync::Arc;

use geo::geodesie::LonLat;

use crate::dessus::pose::{
    OrigineHauteur, OrigineInclinaison, OrigineSigmaSol, PoseDessus, SigmaInclinaison,
};
use crate::inclinaison::verticale_depuis_composantes;
use crate::repere::{PointLocal, vers_geographique, vers_local};
use crate::simulation::couloir::{Couloir, Trajet};

pub const PHOTO: LonLat = LonLat {
    lon: 5.0,
    lat: 47.0,
};

pub fn point(est: f64, nord: f64) -> PointLocal {
    PointLocal { est, nord }
}

/// Pose de cap `cap`, penchée de `avant`° et `droite`°, à `hauteur` m (σ 5 cm), tangage à σ 1°.
pub fn pose(cap: f64, avant: f64, droite: f64, hauteur: f64) -> PoseDessus {
    PoseDessus {
        position: PHOTO,
        cap,
        hauteur,
        origine_hauteur: OrigineHauteur::Profil,
        hauteur_sigma: 0.05,
        verticale_vraie: verticale_depuis_composantes(avant, droite, cap),
        sigma_inclinaison: SigmaInclinaison::egale(1.0),
        origine_inclinaison: OrigineInclinaison::Niveau,
        sol_plat: None,
        niveau_sol: None,
        sigma_sol: 0.02,
        origine_sigma_sol: OrigineSigmaSol::LidarHd,
    }
}

/// Route de rayon `rayon` m (positif : à droite), partant vers le nord : point à l'abscisse `s`.
pub fn sur_la_route(rayon: Option<f64>, s: f64) -> PointLocal {
    match rayon {
        None => point(0.0, s),
        Some(r) => point(r * (1.0 - (s / r).cos()), r * (s / r).sin()),
    }
}

/// Trajet d'une photo tous les 5 m de −120 à 120 m le long de la route.
pub fn trajet(rayon: Option<f64>) -> Trajet {
    let photos: Vec<LonLat> = (-24..=24)
        .map(|k| vers_geographique(sur_la_route(rayon, f64::from(k) * 5.0), PHOTO))
        .collect();
    Trajet::nouveau(&photos, 24).expect("trajet")
}

/// Couloir lu sur un relief de synthèse.
pub fn couloir(trajet: Trajet, relief: impl Fn(PointLocal) -> f64) -> Arc<Couloir> {
    let altitudes: Vec<Option<f64>> = trajet
        .points_de_lecture()
        .iter()
        .map(|&p| Some(relief(vers_local(p, PHOTO))))
        .collect();
    Arc::new(Couloir::depuis_lecture(trajet, &altitudes).expect("couloir"))
}
