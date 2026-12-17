// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Points 3D à partir des clics, pour les mesures.
//!
//! Un clic ne donne qu'une direction ; le point 3D est l'intersection du rayon de visée avec une surface :
//! - le terrain (même calcul que les mesures au sol, voir `sol`) ;
//! - un plan vertical : face à la caméra et passant par le pied de l'objet (hauteur).
//!
//! Repère local (est, nord, altitude) en mètres, centré sur un point de référence. La caméra est à la position
//! (recalée) de la photo, à la hauteur de caméra au-dessus du sol sous la photo, donné par le profil de terrain du
//! clic. Les mesures sont ensuite des calculs sur ces points : distance 3D et sa décomposition (horizontale,
//! verticale, le long de la route et en travers). Porté de `web-measures` (`py/core/geometry.py`).

use std::fmt;

use geo::geodesie::LonLat;

use crate::repere::{PointLocal, vers_geographique, vers_local};
use crate::sol::{Clic, ErreurSol, ancrer, intersecter};
use crate::somme::somme;

/// Point ou vecteur du repère local : (est, nord, haut), en mètres.
pub type Vecteur = [f64; 3];

/// Portée maximale d'un point sur un plan, en mètres.
pub const PORTEE_MAX: f64 = 100.0;
/// En dessous de cet angle d'incidence (degrés) sur un plan, la mesure devient imprécise.
pub const INCIDENCE_RASANTE: f64 = 15.0;

/// Clic inexploitable (le message est destiné à l'utilisateur).
#[derive(Clone, Debug, PartialEq)]
pub enum ErreurPoints {
    ParalleleAuPlan,
    DerriereLePlan,
    TropLoinSurLePlan,
    FacadeTropCourte,
    TropProcheDeLaCamera,
}

impl fmt::Display for ErreurPoints {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ParalleleAuPlan => write!(
                f,
                "Visée parallèle au plan : cliquez un point plus face à la caméra."
            ),
            Self::DerriereLePlan => write!(
                f,
                "Le point visé est derrière le plan de mesure : vérifiez la surface choisie."
            ),
            Self::TropLoinSurLePlan => write!(
                f,
                "Point à plus de {PORTEE_MAX:.0} m sur le plan de mesure : visez plus près."
            ),
            Self::FacadeTropCourte => write!(
                f,
                "Les deux points de la façade sont trop proches : cliquez ses deux extrémités."
            ),
            Self::TropProcheDeLaCamera => write!(f, "Point trop proche de la caméra."),
        }
    }
}

impl std::error::Error for ErreurPoints {}

/// Plan de mesure : un point et une normale (pas nécessairement unitaire).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlanDeMesure {
    pub point: Vecteur,
    pub normale: Vecteur,
}

/// Distance entre deux points et ses composantes (voir [`decomposer`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Decomposition {
    pub distance_3d: f64,
    pub horizontale: f64,
    /// Dénivelé de `q` par rapport à `p` (signé).
    pub verticale: f64,
    /// Composante le long de l'axe de la route, si l'axe est connu.
    pub le_long: Option<f64>,
    /// Composante en travers de l'axe de la route, si l'axe est connu.
    pub en_travers: Option<f64>,
}

/// Vecteur unitaire (est, nord, haut) d'une direction en degrés.
pub fn direction(cap: f64, elevation: f64) -> Vecteur {
    let (y, e) = (cap.to_radians(), elevation.to_radians());
    [y.sin() * e.cos(), y.cos() * e.cos(), e.sin()]
}

/// Point du repère local en coordonnées géographiques, avec son altitude.
pub fn vers_geographique_3d(p: Vecteur, origine: LonLat) -> (LonLat, f64) {
    let position = vers_geographique(
        PointLocal {
            est: p[0],
            nord: p[1],
        },
        origine,
    );
    (position, p[2])
}

/// Centre optique (repère local) et direction de visée d'un clic.
///
/// `altitude_sol` : altitude du sol sous la photo, à donner pour qu'elle soit la même pour tous les clics d'une
/// photo (celle du profil du clic dépend de la direction visée).
pub fn camera(
    clic: &Clic,
    hauteur_camera: f64,
    origine: LonLat,
    altitude_sol: Option<f64>,
) -> (Vecteur, Vecteur) {
    let altitude_sol = altitude_sol.unwrap_or_else(|| clic.profil_ou_plat()[0].1);
    let local = vers_local(clic.position, origine);
    (
        [local.est, local.nord, altitude_sol + hauteur_camera],
        direction(clic.cap, clic.elevation),
    )
}

/// Point au sol (rayon ∩ terrain), avec son angle d'incidence (90°).
///
/// `altitude_sol` : altitude du sol sous la photo, la même pour tous ses clics (voir [`ancrer`] et [`camera`]).
pub fn au_sol(
    clic: &Clic,
    hauteur_camera: f64,
    origine: LonLat,
    altitude_sol: Option<f64>,
) -> Result<(Vecteur, f64), ErreurSol> {
    let profil = ancrer(&clic.profil_ou_plat(), altitude_sol);
    let (s, z) = intersecter(&profil, hauteur_camera, clic.elevation)?;
    let local = vers_local(clic.position, origine);
    let a = clic.cap.to_radians();
    Ok(([local.est + s * a.sin(), local.nord + s * a.cos(), z], 90.0))
}

fn produit_scalaire(a: Vecteur, b: Vecteur) -> f64 {
    somme([a[0] * b[0], a[1] * b[1], a[2] * b[2]])
}

/// Point du clic sur le plan, avec l'angle d'incidence en degrés.
pub fn sur_le_plan(
    clic: &Clic,
    hauteur_camera: f64,
    origine: LonLat,
    plan: &PlanDeMesure,
    altitude_sol: Option<f64>,
) -> Result<(Vecteur, f64), ErreurPoints> {
    let (c, u) = camera(clic, hauteur_camera, origine, altitude_sol);
    let nu = produit_scalaire(plan.normale, u);
    if nu.abs() < 1e-6 {
        return Err(ErreurPoints::ParalleleAuPlan);
    }
    let t = produit_scalaire(
        plan.normale,
        [
            plan.point[0] - c[0],
            plan.point[1] - c[1],
            plan.point[2] - c[2],
        ],
    ) / nu;
    if t <= 0.1 {
        return Err(ErreurPoints::DerriereLePlan);
    }
    if t * u[0].hypot(u[1]) > PORTEE_MAX {
        return Err(ErreurPoints::TropLoinSurLePlan);
    }
    let norme = produit_scalaire(plan.normale, plan.normale).sqrt();
    let point = [c[0] + t * u[0], c[1] + t * u[1], c[2] + t * u[2]];
    let incidence = (nu.abs() / norme).min(1.0).asin().to_degrees();
    Ok((point, incidence))
}

/// Plan vertical passant par deux points (repère local) : point et normale horizontale.
pub fn plan_vertical(a: Vecteur, b: Vecteur) -> Result<PlanDeMesure, ErreurPoints> {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    if dx.hypot(dy) < 0.2 {
        return Err(ErreurPoints::FacadeTropCourte);
    }
    Ok(PlanDeMesure {
        point: a,
        normale: [-dy, dx, 0.0],
    })
}

/// Plan vertical passant par `point`, face à la caméra (normale horizontale vers elle).
pub fn plan_face_camera(camera: Vecteur, point: Vecteur) -> Result<PlanDeMesure, ErreurPoints> {
    let (dx, dy) = (point[0] - camera[0], point[1] - camera[1]);
    if dx.hypot(dy) < 0.1 {
        return Err(ErreurPoints::TropProcheDeLaCamera);
    }
    Ok(PlanDeMesure {
        point,
        normale: [dx, dy, 0.0],
    })
}

/// Distance de `p` à `q` et ses composantes. `axe` : cap de l'axe de la route (degrés), s'il est connu.
pub fn decomposer(p: Vecteur, q: Vecteur, axe: Option<f64>) -> Decomposition {
    let (dx, dy, dz) = (q[0] - p[0], q[1] - p[1], q[2] - p[2]);
    let (le_long, en_travers) = match axe {
        Some(axe) => {
            let (ax, ay) = (axe.to_radians().sin(), axe.to_radians().cos());
            (
                Some((dx * ax + dy * ay).abs()),
                Some((dx * ay - dy * ax).abs()),
            )
        }
        None => (None, None),
    };
    Decomposition {
        distance_3d: (dx * dx + dy * dy + dz * dz).sqrt(),
        horizontale: dx.hypot(dy),
        verticale: dz,
        le_long,
        en_travers,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORIGINE: LonLat = LonLat {
        lon: 5.0415,
        lat: 47.3220,
    };

    fn proche(a: Vecteur, b: Vecteur) {
        for (x, y) in a.iter().zip(b) {
            assert!((x - y).abs() < 1e-6, "{a:?} ≠ {b:?}");
        }
    }

    fn clic(cap: f64, elevation: f64, a: (f64, f64)) -> Clic {
        let position = crate::repere::vers_geographique(
            PointLocal {
                est: a.0,
                nord: a.1,
            },
            ORIGINE,
        );
        Clic {
            position,
            cap,
            elevation,
            photo: None,
            profil: None,
        }
    }

    /// (cap, élévation) de `cam` vers `cible`, points du repère local.
    fn viser(cam: Vecteur, cible: Vecteur) -> (f64, f64) {
        let (dx, dy, dz) = (cible[0] - cam[0], cible[1] - cam[1], cible[2] - cam[2]);
        (
            dx.atan2(dy).to_degrees().rem_euclid(360.0),
            dz.atan2(dx.hypot(dy)).to_degrees(),
        )
    }

    #[test]
    fn directions_cardinales() {
        proche(direction(0.0, 0.0), [0.0, 1.0, 0.0]);
        proche(direction(90.0, 0.0), [1.0, 0.0, 0.0]);
        proche(direction(0.0, 90.0), [0.0, 0.0, 1.0]);
        let d = direction(123.0, -17.0);
        assert!((produit_scalaire(d, d) - 1.0).abs() < 1e-12);
    }

    #[test]
    fn aller_retour_geographique() {
        let p = [12.5, -40.25, 231.0];
        let (position, z) = vers_geographique_3d(p, ORIGINE);
        let local = vers_local(position, ORIGINE);
        proche([local.est, local.nord, z], p);
    }

    #[test]
    fn decomposition() {
        let d = decomposer([0.0; 3], [3.0, 4.0, 12.0], None);
        assert!((d.distance_3d - 13.0).abs() < 1e-12);
        assert!((d.horizontale - 5.0).abs() < 1e-12);
        assert!((d.verticale - 12.0).abs() < 1e-12);
        assert_eq!((d.le_long, d.en_travers), (None, None));
        let d = decomposer([0.0; 3], [3.0, 4.0, 12.0], Some(0.0)); // route nord-sud
        assert!((d.le_long.unwrap() - 4.0).abs() < 1e-12);
        assert!((d.en_travers.unwrap() - 3.0).abs() < 1e-12);
        let d = decomposer([0.0; 3], [3.0, 4.0, 0.0], Some(90.0));
        assert!((d.le_long.unwrap() - 3.0).abs() < 1e-12);
        assert!((d.en_travers.unwrap() - 4.0).abs() < 1e-12);
    }

    #[test]
    fn point_au_sol() {
        let c = clic(90.0, (-2.0_f64).atan2(10.0).to_degrees(), (0.0, 0.0));
        let (p, incidence) = au_sol(&c, 2.0, ORIGINE, None).unwrap();
        proche(p, [10.0, 0.0, 0.0]);
        assert_eq!(incidence, 90.0);
    }

    #[test]
    fn point_au_sol_camera_commune() {
        let mut c = clic(90.0, (-2.0_f64).atan2(10.0).to_degrees(), (0.0, 0.0));
        c.profil = Some(vec![(0.0, 0.5), (60.0, 0.5)]);
        proche(au_sol(&c, 2.0, ORIGINE, None).unwrap().0, [10.0, 0.0, 0.5]); // caméra sur son profil
        proche(
            au_sol(&c, 2.0, ORIGINE, Some(0.0)).unwrap().0,
            [10.0, 0.0, 0.0],
        ); // caméra commune
    }

    #[test]
    fn centre_optique() {
        let (c, u) = camera(&clic(90.0, 0.0, (5.0, -3.0)), 1.9, ORIGINE, Some(210.0));
        proche(c, [5.0, -3.0, 211.9]);
        proche(u, [1.0, 0.0, 0.0]);
    }

    #[test]
    fn facade() {
        let plan = plan_vertical([10.0, -5.0, 0.0], [10.0, 5.0, 0.0]).unwrap(); // mur nord-sud à 10 m à l'est
        let cible = [10.0, 3.0, 4.5];
        let (cap, elevation) = viser([0.0, 0.0, 2.0], cible);
        let c = clic(cap, elevation, (0.0, 0.0));
        let (p, incidence) = sur_le_plan(&c, 2.0, ORIGINE, &plan, Some(0.0)).unwrap();
        proche(p, cible);
        let attendu = (10.0 / (10.0_f64.hypot(3.0).hypot(2.5)))
            .asin()
            .to_degrees();
        assert!((incidence - attendu).abs() < 1e-6);
    }

    #[test]
    fn plans_face_camera_et_horizontal() {
        let cam = [0.0, 0.0, 2.0];
        let plan = plan_face_camera(cam, [6.0, 8.0, 0.0]).unwrap();
        let haut = [6.0, 8.0, 7.0];
        let (cap, elevation) = viser(cam, haut);
        let c = clic(cap, elevation, (0.0, 0.0));
        proche(
            sur_le_plan(&c, 2.0, ORIGINE, &plan, Some(0.0)).unwrap().0,
            haut,
        );
        let cible = [-4.0, 12.0, 1.0]; // sur un plan horizontal à 1 m du sol
        let (cap, elevation) = viser(cam, cible);
        let c = clic(cap, elevation, (0.0, 0.0));
        let horizontal = PlanDeMesure {
            point: [0.0, 0.0, 1.0],
            normale: [0.0, 0.0, 1.0],
        };
        proche(
            sur_le_plan(&c, 2.0, ORIGINE, &horizontal, Some(0.0))
                .unwrap()
                .0,
            cible,
        );
    }

    #[test]
    fn erreurs_de_plan() {
        let plan = plan_vertical([10.0, -5.0, 0.0], [10.0, 5.0, 0.0]).unwrap();
        let essai = |cap: f64, plan: &PlanDeMesure| {
            sur_le_plan(&clic(cap, 0.0, (0.0, 0.0)), 2.0, ORIGINE, plan, Some(0.0)).unwrap_err()
        };
        assert_eq!(essai(0.0, &plan), ErreurPoints::ParalleleAuPlan);
        assert_eq!(essai(270.0, &plan), ErreurPoints::DerriereLePlan);
        let loin = plan_vertical(
            [PORTEE_MAX + 10.0, -5.0, 0.0],
            [PORTEE_MAX + 10.0, 5.0, 0.0],
        )
        .unwrap();
        assert_eq!(essai(90.0, &loin), ErreurPoints::TropLoinSurLePlan);
        assert_eq!(
            plan_vertical([1.0, 1.0, 0.0], [1.1, 1.0, 0.0]),
            Err(ErreurPoints::FacadeTropCourte)
        );
        assert_eq!(
            plan_face_camera([0.0, 0.0, 2.0], [0.05, 0.0, 0.0]),
            Err(ErreurPoints::TropProcheDeLaCamera)
        );
    }
}
