// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Sol sous le véhicule : pente et dévers lus dans le modèle numérique de terrain, et modèle de la séquence.
//!
//! Le sol (LiDAR HD, à défaut RGE ALTI) est lu sur une petite grille autour de la caméra ; le plan ajusté donne la
//! pente en long et le dévers, d'où l'inclinaison de la caméra si elle penche avec le véhicule. La séquence le montre
//! en comparant, sur ses photos calées par leurs verticales, l'inclinaison des verticales à celle du terrain : un
//! décalage constant (fixation de la caméra) et peu dispersé veut dire que la caméra suit le véhicule.
//!
//! Porté de `web-measures` (`py/core/calibration.py` : `lidar_points`, `lidar_slopes`, `lidar_roll`, `lidar_model`
//! sans a priori de campagne). Les profils de campagne viendront plus tard.

use geo::geodesie::LonLat;
use serde::{Deserialize, Serialize};

use crate::inclinaison::composantes;
use crate::points::Vecteur;
use crate::repere::decaler;
use crate::somme::somme;

/// Modèle de terrain qui a donné les altitudes du sol.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SourceSol {
    /// MNT LiDAR HD 50 cm, publié département par département.
    LidarHd,
    /// RGE ALTI 1 m, tout le territoire : en secours du LiDAR HD.
    RgeAlti,
}

impl SourceSol {
    /// Nom pour l'utilisateur.
    pub fn nom(self) -> &'static str {
        match self {
            Self::LidarHd => "LiDAR HD",
            Self::RgeAlti => "RGE ALTI",
        }
    }
}

/// Pente et dévers du sol sous le véhicule (degrés), avec le modèle de terrain qui les a donnés.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SolVehicule {
    /// Pente en long : positive en montée (la verticale penche vers l'avant).
    pub pente: f64,
    /// Dévers : positif quand la droite est plus haute (la verticale penche vers la droite).
    pub devers: f64,
    pub source: SourceSol,
}

// Inclinaison estimée par le LiDAR HD : plan du sol ajusté sous le véhicule, sur une grille de 2,5 m devant et derrière
// la caméra et 0,8 m à droite et à gauche (sous les roues) ; la grille atténue l'arrondi au centimètre des altitudes du
// service. Validé à Pouilly-en-Auxois (imajbox, 18 photos) : 0,4° d'écart en long et 0,5° en travers avec les
// verticales.
const PORTEE_EN_LONG: f64 = 2.5;
const PORTEE_EN_TRAVERS: f64 = 0.8;

/// Nombre de points de la grille : 5 devant ou derrière, 3 de part et d'autre.
pub const NOMBRE_POINTS: usize = 15;

/// Points de la grille (en avant, à droite) en mètres autour de la caméra, de l'arrière vers l'avant.
pub const GRILLE: [(f64, f64); NOMBRE_POINTS] = [
    (-PORTEE_EN_LONG, -PORTEE_EN_TRAVERS),
    (-PORTEE_EN_LONG, 0.0),
    (-PORTEE_EN_LONG, PORTEE_EN_TRAVERS),
    (-0.5 * PORTEE_EN_LONG, -PORTEE_EN_TRAVERS),
    (-0.5 * PORTEE_EN_LONG, 0.0),
    (-0.5 * PORTEE_EN_LONG, PORTEE_EN_TRAVERS),
    (0.0, -PORTEE_EN_TRAVERS),
    (0.0, 0.0),
    (0.0, PORTEE_EN_TRAVERS),
    (0.5 * PORTEE_EN_LONG, -PORTEE_EN_TRAVERS),
    (0.5 * PORTEE_EN_LONG, 0.0),
    (0.5 * PORTEE_EN_LONG, PORTEE_EN_TRAVERS),
    (PORTEE_EN_LONG, -PORTEE_EN_TRAVERS),
    (PORTEE_EN_LONG, 0.0),
    (PORTEE_EN_LONG, PORTEE_EN_TRAVERS),
];

/// Points de la grille qui doivent rester quand certains sont écartés (voir [`pentes`]).
const POINTS_MIN_CONSERVES: usize = 10;

/// Part du dévers prise en roulis. 1,0 depuis le 10/12/2026 (0,7 avant) : régression roulis/dévers sur 236 fenêtres de
/// l'ajustement par fenêtre (23/06, 24/06, 10/07, 11/07/2025) = 0,95 [0,89 ; 1,00], 1,02 [0,97 ; 1,06] avec
/// l'accélération latérale ; dispersion du roulis entre fenêtres 0,47° à 0,7 contre 0,37° à 1,0 ; un véhicule à
/// l'arrêt repose sur le plan de la route.
const PART_DEVERS_EN_ROULIS: f64 = 1.0;
/// Photos de la séquence calées par leurs verticales pour valider le modèle.
const PHOTOS_MIN: usize = 3;
/// Au-delà, la caméra ne suit pas le véhicule (portée à pied, stabilisée).
const SIGMA_MAX: f64 = 0.8;
/// Plancher du tangage (degrés), calibré sur banc réel.
const SIGMA_MIN_TANGAGE: f64 = 0.4;
/// Plancher du roulis (degrés), calibré sur banc réel.
const SIGMA_MIN_ROULIS: f64 = 0.6;

/// Points du sol où lire les altitudes : la [`GRILLE`] autour de la caméra de position `position` et de cap `cap`, dans
/// l'ordre de la grille.
pub fn points_de_lecture(position: LonLat, cap: f64) -> Vec<LonLat> {
    GRILLE
        .iter()
        .map(|&(en_avant, a_droite)| {
            let p = if en_avant != 0.0 {
                decaler(position, cap, en_avant)
            } else {
                position
            };
            if a_droite != 0.0 {
                decaler(p, cap + 90.0, a_droite)
            } else {
                p
            }
        })
        .collect()
}

/// (pente en long, dévers) en degrés du plan ajusté sur les altitudes des points de la [`GRILLE`] (grille symétrique :
/// les pentes sont des moyennes pondérées indépendantes). La verticale penche vers l'avant en montée, vers la droite
/// quand la droite est plus haute.
///
/// Une altitude `None` (point écarté, ou sans altitude) est laissée de côté : le plan est alors ajusté sur les autres.
/// `None` si moins de dix points restent, s'il n'y a pas assez de points de chaque côté pour une pente, ou si le
/// nombre d'altitudes n'est pas celui de la grille.
pub fn pentes(altitudes: &[Option<f64>]) -> Option<(f64, f64)> {
    if altitudes.len() != NOMBRE_POINTS {
        return None;
    }
    if altitudes.contains(&None) {
        return pentes_sur_points_restants(altitudes);
    }
    let h = |i: usize| altitudes[i].unwrap_or(0.0);
    let en_long = somme(GRILLE.iter().enumerate().map(|(i, &(a, _))| a * h(i)))
        / somme(GRILLE.iter().map(|&(a, _)| a * a));
    let en_travers = somme(GRILLE.iter().enumerate().map(|(i, &(_, c))| c * h(i)))
        / somme(GRILLE.iter().map(|&(_, c)| c * c));
    Some((en_long.atan().to_degrees(), en_travers.atan().to_degrees()))
}

/// Plan des moindres carrés sur les points qui ont une altitude.
fn pentes_sur_points_restants(altitudes: &[Option<f64>]) -> Option<(f64, f64)> {
    let gardes: Vec<(f64, f64, f64)> = GRILLE
        .iter()
        .zip(altitudes)
        .filter_map(|(&(a, c), &h)| h.map(|h| (a, c, h)))
        .collect();
    if gardes.len() < POINTS_MIN_CONSERVES {
        return None;
    }
    let n = gardes.len() as f64;
    let ma = somme(gardes.iter().map(|g| g.0)) / n;
    let mc = somme(gardes.iter().map(|g| g.1)) / n;
    let mh = somme(gardes.iter().map(|g| g.2)) / n;
    let saa = somme(gardes.iter().map(|g| (g.0 - ma).powi(2)));
    let scc = somme(gardes.iter().map(|g| (g.1 - mc).powi(2)));
    let sac = somme(gardes.iter().map(|g| (g.0 - ma) * (g.1 - mc)));
    let sah = somme(gardes.iter().map(|g| (g.0 - ma) * (g.2 - mh)));
    let sch = somme(gardes.iter().map(|g| (g.1 - mc) * (g.2 - mh)));
    let det = saa * scc - sac.powi(2);
    if saa <= 0.0 || scc <= 0.0 || det <= 1e-9 * saa * scc {
        return None;
    }
    Some((
        ((sah * scc - sch * sac) / det).atan().to_degrees(),
        ((sch * saa - sah * sac) / det).atan().to_degrees(),
    ))
}

/// Part du dévers du terrain (degrés) convertie en roulis.
pub fn roulis_depuis_devers(devers: f64) -> f64 {
    (PART_DEVERS_EN_ROULIS * devers.to_radians().tan())
        .atan()
        .to_degrees()
}

/// Une photo de la séquence calée par ses verticales (non fragiles), dont le sol sous le véhicule est utilisable.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Observation {
    /// Cap du centre de l'image (degrés).
    pub cap: f64,
    /// Verticale vraie trouvée dans la photo.
    pub verticale_vraie: Vecteur,
    /// Pente en long et dévers du sol sous le véhicule (degrés).
    pub pente: f64,
    pub devers: f64,
}

/// La caméra penche-t-elle avec le véhicule ? Décalage entre les verticales et le terrain sur la séquence, tel que
/// l'inclinaison d'une photo sans verticales se déduit de son terrain. Les composantes sont celles de
/// [`composantes`] : tangage = avant, roulis = droite.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModeleSequence {
    /// Décalage moyen du tangage (verticales moins pente du terrain) et du roulis (verticales moins roulis tiré du
    /// dévers), en degrés : la fixation de la caméra.
    pub decalage_tangage: f64,
    pub decalage_roulis: f64,
    /// Écart-type (degrés) : le plus grand des deux suivants.
    pub sigma: f64,
    pub sigma_tangage: f64,
    pub sigma_roulis: f64,
    /// Nombre de photos du modèle.
    pub nombre_photos: usize,
}

/// Modèle de la séquence d'après ses observations, ou `None` si elles sont trop peu nombreuses ou si l'écart est trop
/// grand (la caméra ne suit pas le véhicule).
pub fn modele_sequence(observations: &[Observation]) -> Option<ModeleSequence> {
    let ecarts: Vec<(f64, f64)> = observations
        .iter()
        .map(|o| {
            let (avant, droite) = composantes(o.verticale_vraie, o.cap);
            (avant - o.pente, droite - roulis_depuis_devers(o.devers))
        })
        .collect();
    let n = ecarts.len();
    if n < PHOTOS_MIN {
        return None;
    }
    let diviseur = n.saturating_sub(1).max(1) as f64;
    let moyenne_tangage = somme(ecarts.iter().map(|d| d.0)) / n as f64;
    let moyenne_roulis = somme(ecarts.iter().map(|d| d.1)) / n as f64;
    let sigma_brut = (somme(
        ecarts
            .iter()
            .map(|d| (d.0 - moyenne_tangage).powi(2) + (d.1 - moyenne_roulis).powi(2)),
    ) / (2.0 * diviseur))
        .sqrt();
    if sigma_brut > SIGMA_MAX {
        return None;
    }
    let sigma_tangage = (somme(ecarts.iter().map(|d| (d.0 - moyenne_tangage).powi(2))) / diviseur)
        .sqrt()
        .max(SIGMA_MIN_TANGAGE);
    let sigma_roulis = (somme(ecarts.iter().map(|d| (d.1 - moyenne_roulis).powi(2))) / diviseur)
        .sqrt()
        .max(SIGMA_MIN_ROULIS);
    Some(ModeleSequence {
        decalage_tangage: moyenne_tangage,
        decalage_roulis: moyenne_roulis,
        sigma: sigma_tangage.max(sigma_roulis),
        sigma_tangage,
        sigma_roulis,
        nombre_photos: n,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inclinaison::verticale_depuis_composantes;
    use crate::repere::vers_local;

    /// Altitudes d'un plan incliné de `pente` degrés en long et `devers` degrés en travers.
    fn plan(pente: f64, devers: f64) -> Vec<Option<f64>> {
        GRILLE
            .iter()
            .map(|&(a, c)| {
                Some(100.0 + a * pente.to_radians().tan() + c * devers.to_radians().tan())
            })
            .collect()
    }

    #[test]
    fn plan_retrouve() {
        let (pente, devers) = pentes(&plan(4.0, -2.5)).unwrap();
        assert!((pente - 4.0).abs() < 1e-9 && (devers + 2.5).abs() < 1e-9);
    }

    #[test]
    fn points_ecartes() {
        let mut altitudes = plan(4.0, -2.5);
        altitudes[0] = None;
        altitudes[8] = None;
        let (pente, devers) = pentes(&altitudes).unwrap();
        assert!((pente - 4.0).abs() < 1e-9 && (devers + 2.5).abs() < 1e-9);
        // Trop de points écartés : plus de plan
        for altitude in altitudes.iter_mut().take(6) {
            *altitude = None;
        }
        assert_eq!(pentes(&altitudes), None);
        // Les points de part et d'autre de l'axe écartés : moins de dix restent
        let mut altitudes = plan(4.0, 0.0);
        for (altitude, &(_, c)) in altitudes.iter_mut().zip(&GRILLE) {
            if c != 0.0 {
                *altitude = None;
            }
        }
        assert_eq!(pentes(&altitudes), None);
        assert_eq!(pentes(&altitudes[..5]), None);
    }

    #[test]
    fn grille_autour_de_la_camera() {
        let origine = LonLat {
            lon: 5.0415,
            lat: 47.322,
        };
        // Cap est : « en avant » est vers l'est, « à droite » vers le sud
        let points = points_de_lecture(origine, 90.0);
        assert_eq!(points.len(), NOMBRE_POINTS);
        let devant_droite = vers_local(points[14], origine);
        assert!((devant_droite.est - 2.5).abs() < 1e-3 && (devant_droite.nord + 0.8).abs() < 1e-3);
        assert_eq!(points[7], origine);
    }

    #[test]
    fn roulis_part_du_devers() {
        assert!((roulis_depuis_devers(3.0) - 3.0).abs() < 1e-12);
        assert_eq!(roulis_depuis_devers(0.0), 0.0);
    }

    /// Une séquence dont la caméra suit le véhicule avec une fixation de 1° en tangage et de -0,5° en roulis.
    #[test]
    fn modele_decalage_constant() {
        let observations: Vec<Observation> = [(3.0, 1.0), (-2.0, -1.5), (0.5, 2.0), (6.0, 0.0)]
            .iter()
            .map(|&(pente, devers)| {
                let cap = 130.0;
                let verticale_vraie = verticale_depuis_composantes(
                    pente + 1.0,
                    roulis_depuis_devers(devers) - 0.5,
                    cap,
                );
                Observation {
                    cap,
                    verticale_vraie,
                    pente,
                    devers,
                }
            })
            .collect();
        let modele = modele_sequence(&observations).unwrap();
        assert!((modele.decalage_tangage - 1.0).abs() < 1e-9);
        assert!((modele.decalage_roulis + 0.5).abs() < 1e-9);
        assert_eq!(modele.nombre_photos, 4);
        // Sigma au plancher : les écarts sont constants
        assert_eq!(modele.sigma_tangage, SIGMA_MIN_TANGAGE);
        assert_eq!(modele.sigma, SIGMA_MIN_ROULIS);
        // Deux photos : trop peu
        assert_eq!(modele_sequence(&observations[..2]), None);
    }

    #[test]
    fn modele_refuse_quand_la_camera_ne_suit_pas() {
        let observations: Vec<Observation> = [0.0, 3.0, -3.0, 2.0]
            .iter()
            .map(|&ecart| Observation {
                cap: 0.0,
                verticale_vraie: verticale_depuis_composantes(ecart, 0.0, 0.0),
                pente: 0.0,
                devers: 0.0,
            })
            .collect();
        assert_eq!(modele_sequence(&observations), None);
    }
}
