// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Sol vu de la caméra : relief du couloir ou plan horizontal, correction du tangage et de la hauteur, incertitude.

use std::sync::Arc;

use crate::dessus::incertitude::ECARTS_TYPES_AFFICHES;
use crate::dessus::pose::{FLAT_SIGMA, LIDAR_SIGMA, PoseDessus};
use crate::dessus::projection::Projection;
use crate::hauteur::Direction;
use crate::inclinaison::{angles, composantes, incliner, redresser, verticale_depuis_composantes};
use crate::points::{Vecteur, direction};
use crate::repere::PointLocal;
use crate::simulation::couloir::{Couloir, PORTEE};
use crate::simulation::traits::{CalageTraits, ERREUR_DE_POINTAGE};
use crate::triangulation::ERREUR_PENTE_SOL;

/// Distance (m) en plan sous laquelle un point est sous le véhicule, sans direction utile : choix de Visura.
const DISTANCE_MIN: f64 = 0.5;
/// Portée (m) en plan d'un rayon : choix de Visura, le double de la portée de la simulation.
pub(super) const PORTEE_RAYON: f64 = 200.0;
/// Élévation (degrés) au plus au-dessus du sol à [`PORTEE_RAYON`] m pour qu'un clic soit lointain et non dans le
/// ciel : choix de Visura.
const ELEVATION_DU_LOINTAIN: f64 = 1.5;
/// Distance (m) en plan où se place un clic lointain : choix de Visura, deux fois la portée.
pub const DISTANCE_DU_LOINTAIN: f64 = 2.0 * PORTEE_RAYON;
/// Pas (m) en plan le plus court de la recherche du sol le long d'un rayon : choix de Visura, sous le pas des stations
/// du couloir.
const PAS_DU_RAYON: f64 = 0.5;
/// Pente (m/m) que le sol ne dépasse pas, pour allonger les pas tant que le rayon en est loin : choix de Visura,
/// au-dessus de toute route ; le dévers est borné.
const PENTE_MAX_DU_SOL: f64 = 0.30;
/// Précision (m) du croisement d'un rayon et du sol : choix de Visura, un dixième de millimètre.
const PRECISION: f64 = 1e-4;
/// Pas des dérivées numériques en tangage (degrés) et en hauteur (m) : choix de Visura, petits devant les écarts-types.
const DERIVEE_TANGAGE: f64 = 0.01;
const DERIVEE_HAUTEUR: f64 = 0.005;
/// Erreur relative de distance au-delà de laquelle le sol n'est plus fiable : choix de Visura, 10 m à 100 m.
pub const ERREUR_RELATIVE_MAX: f64 = 0.10;
/// Part de la distance d'un point, et marge (m), en deçà desquelles le sol vu dans sa direction le cache : choix de
/// Visura, au-dessus des ondulations du relief lu.
const PART_VUE: f64 = 0.95;
const MARGE_VUE: f64 = 0.5;
/// Première distance (m) essayée par [`SolSimulation::distance_fiable`] : choix de Visura, le bas de l'image utile.
const DISTANCE_FIABLE_MIN: u32 = 3;

/// Correction de la pose.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Correction {
    /// Degrés, positif quand l'avant est relevé, comme [`PoseDessus::tangage_et_roulis`].
    pub tangage: f64,
    /// Mètres.
    pub hauteur: f64,
}

/// Sol d'une photo posée.
#[derive(Clone, Debug)]
pub struct SolSimulation {
    pose: PoseDessus,
    /// `None` : sol plat.
    couloir: Option<Arc<Couloir>>,
    /// Altitude (m) du sol sous la caméra, relue pour chaque point projeté.
    altitude_sous_la_camera: f64,
    correction: Correction,
    /// Covariance de (tangage en degrés, hauteur en m).
    covariance: [[f64; 2]; 2],
    cale: bool,
}

impl SolSimulation {
    /// Sol non calé. Le couloir doit avoir été construit autour de la photo de `pose`.
    pub fn nouveau(pose: PoseDessus, couloir: Option<Arc<Couloir>>) -> Self {
        let covariance = [
            [pose.sigma_inclinaison.tangage.powi(2), 0.0],
            [0.0, pose.hauteur_sigma.powi(2)],
        ];
        let sous_la_camera = PointLocal {
            est: 0.0,
            nord: 0.0,
        };
        Self {
            pose,
            altitude_sous_la_camera: couloir.as_ref().map_or(0.0, |c| c.altitude(sous_la_camera)),
            couloir,
            correction: Correction::default(),
            covariance,
            cale: false,
        }
    }

    pub fn avec_calage(&self, calage: &CalageTraits) -> Self {
        Self {
            correction: calage.correction,
            covariance: calage.covariance,
            cale: true,
            ..self.clone()
        }
    }

    /// Le même sol avec la pose de départ.
    pub fn non_cale(&self) -> Self {
        Self::nouveau(self.pose, self.couloir.clone())
    }

    /// Le même sol avec une autre correction, pour les essais du calage et les dérivées.
    pub(crate) fn corrige(&self, correction: Correction) -> Self {
        Self {
            correction,
            ..self.clone()
        }
    }

    pub fn pose(&self) -> &PoseDessus {
        &self.pose
    }

    pub fn correction(&self) -> Correction {
        self.correction
    }

    pub fn covariance(&self) -> [[f64; 2]; 2] {
        self.covariance
    }

    pub fn cale(&self) -> bool {
        self.cale
    }

    /// Hauteur (m) de la caméra au-dessus du sol, correction comprise.
    pub fn hauteur_camera(&self) -> f64 {
        self.pose.hauteur + self.correction.hauteur
    }

    pub(crate) fn altitude(&self, p: PointLocal) -> f64 {
        self.couloir.as_ref().map_or(0.0, |c| c.altitude(p))
    }

    /// Altitude (m) de la caméra, dans le même repère que le sol.
    pub(crate) fn altitude_camera(&self) -> f64 {
        self.altitude_sous_la_camera + self.hauteur_camera()
    }

    fn verticale(&self) -> Vecteur {
        let (avant, droite) = composantes(self.pose.verticale_vraie, self.pose.cap);
        verticale_depuis_composantes(avant + self.correction.tangage, droite, self.pose.cap)
    }

    /// Direction brute du point du sol `p` ; `None` s'il est sous le véhicule.
    pub fn direction_du_point(&self, p: PointLocal) -> Option<Direction> {
        self.direction_du_point_3d(p, self.altitude(p))
    }

    /// Direction brute du point `p` à cette altitude du repère du sol ; `None` s'il est sous le véhicule.
    pub(crate) fn direction_du_point_3d(&self, p: PointLocal, altitude: f64) -> Option<Direction> {
        if p.est.hypot(p.nord) < DISTANCE_MIN {
            return None;
        }
        let v = [p.est, p.nord, altitude - self.altitude_camera()];
        let (cap, elevation) = angles(v);
        let (cap, elevation) = incliner(self.verticale(), cap, elevation);
        Some(Direction { cap, elevation })
    }

    /// Vecteur (m, non normalisé) de la caméra au point du sol `p`, dans le repère de la photo (x à droite, y en haut,
    /// z devant).
    pub fn vecteur_photo(&self, p: PointLocal) -> Vecteur {
        self.vers_la_photo()(p)
    }

    /// [`SolSimulation::vecteur_photo`] pour de nombreux points : la projection n'est construite qu'une fois.
    pub fn vers_la_photo(&self) -> impl Fn(PointLocal) -> Vecteur + '_ {
        let vers_la_photo = self.vers_la_photo_3d();
        move |p| vers_la_photo(p, self.altitude(p))
    }

    /// Comme [`SolSimulation::vers_la_photo`], pour un point d'altitude quelconque dans le repère du sol.
    pub fn vers_la_photo_3d(&self) -> impl Fn(PointLocal, f64) -> Vecteur + '_ {
        let projection = Projection::nouvelle(self.verticale(), self.pose.cap);
        let camera = self.altitude_camera();
        move |p, altitude| projection.direction_photo([p.est, p.nord, altitude - camera])
    }

    /// Faux si une crête cache le point du sol `p`.
    pub fn visible(&self, p: PointLocal) -> bool {
        let distance = p.est.hypot(p.nord);
        self.direction_du_point(p)
            .and_then(|d| self.point_de_la_direction(d))
            .is_none_or(|vu| vu.est.hypot(vu.nord) >= PART_VUE * distance - MARGE_VUE)
    }

    /// Premier croisement du rayon de direction brute `brute` avec le sol : le point visible ; une crête cache ce qui
    /// suit. `None` si le rayon ne touche pas le sol à [`PORTEE_RAYON`] m.
    pub fn point_de_la_direction(&self, brute: Direction) -> Option<PointLocal> {
        self.point_a_hauteur(brute, 0.0)
    }

    /// Pour une direction qui passe juste au-dessus du sol à [`PORTEE_RAYON`] m sans le toucher : le point au sol de
    /// son azimut vrai à [`DISTANCE_DU_LOINTAIN`] m. `None` si elle touche le sol, ou vise le ciel.
    pub fn point_lointain(&self, brute: Direction) -> Option<PointLocal> {
        if self.point_de_la_direction(brute).is_some() {
            return None;
        }
        let (cap, elevation) = redresser(self.verticale(), brute.cap, brute.elevation);
        let (sin, cos) = cap.to_radians().sin_cos();
        let a = |distance: f64| PointLocal {
            est: distance * sin,
            nord: distance * cos,
        };
        let denivele = self.altitude(a(PORTEE_RAYON)) - self.altitude_camera();
        let au_dessus = elevation - denivele.atan2(PORTEE_RAYON).to_degrees();
        (0.0..=ELEVATION_DU_LOINTAIN)
            .contains(&au_dessus)
            .then(|| a(DISTANCE_DU_LOINTAIN))
    }

    /// Comme [`SolSimulation::point_de_la_direction`], sur le sol relevé de `h` m : le pied du point à cette hauteur
    /// vu dans la direction `brute`. `None` aussi si la caméra n'est pas au-dessus de ce sol relevé.
    pub fn point_a_hauteur(&self, brute: Direction, h: f64) -> Option<PointLocal> {
        let (cap, elevation) = redresser(self.verticale(), brute.cap, brute.elevation);
        let u = direction(cap, elevation);
        let plan = u[0].hypot(u[1]);
        if plan < 1e-9 {
            return None;
        }
        let (est, nord, pente) = (u[0] / plan, u[1] / plan, u[2] / plan);
        let camera = self.altitude_camera();
        let point = |r: f64| PointLocal {
            est: r * est,
            nord: r * nord,
        };
        let ecart = |r: f64| camera + r * pente - self.altitude(point(r)) - h;
        if ecart(0.0) <= 0.0 {
            return None;
        }
        // Le rayon ne se rapproche pas du sol plus vite que sa descente augmentée de la pente du sol
        let rapprochement = (-pente).max(0.0) + PENTE_MAX_DU_SOL;
        let (mut bas, mut au_dessus) = (0.0, ecart(0.0));
        let mut haut = loop {
            if bas >= PORTEE_RAYON {
                return None;
            }
            let r = (bas + (au_dessus / rapprochement).max(PAS_DU_RAYON)).min(PORTEE_RAYON);
            let e = ecart(r);
            if e <= 0.0 {
                break r;
            }
            (bas, au_dessus) = (r, e);
        };
        while haut - bas > PRECISION {
            let milieu = (bas + haut) / 2.0;
            if ecart(milieu) > 0.0 {
                bas = milieu;
            } else {
                haut = milieu;
            }
        }
        Some(point((bas + haut) / 2.0))
    }

    /// Point de l'axe du trajet (sans couloir : du cap de la photo) à `distance` m devant.
    fn point_de_l_axe(&self, distance: f64) -> PointLocal {
        match &self.couloir {
            Some(couloir) => couloir.trajet().point(distance, 0.0),
            None => {
                let (sin, cos) = self.pose.cap.to_radians().sin_cos();
                PointLocal {
                    est: distance * sin,
                    nord: distance * cos,
                }
            }
        }
    }

    /// Écart-type (m) en hauteur du sol à `distance` m.
    fn sigma_du_sol(&self, distance: f64) -> f64 {
        match (&self.couloir, self.cale) {
            (Some(_), _) => LIDAR_SIGMA,
            // Sol plat calé : la pente moyenne est absorbée par le tangage
            (None, true) => FLAT_SIGMA,
            (None, false) => FLAT_SIGMA.hypot(ERREUR_PENTE_SOL * distance),
        }
    }

    /// Erreur relative (un écart-type, sans unité) de la distance d'un point de l'axe à `distance` m devant ; `None` si
    /// ce point n'est pas visible.
    pub fn erreur_relative(&self, distance: f64) -> Option<f64> {
        let p = self.point_de_l_axe(distance);
        let visee = self.direction_du_point(p)?;
        let vu = self.point_de_la_direction(visee)?;
        if (vu.est - p.est).hypot(vu.nord - p.nord) > PAS_DU_RAYON {
            return None; // caché par une crête
        }
        let rayon = p.est.hypot(p.nord);
        let distance_vue = |tangage: f64, hauteur: f64| {
            let sol = self.corrige(Correction {
                tangage: self.correction.tangage + tangage,
                hauteur: self.correction.hauteur + hauteur,
            });
            let q = sol.point_de_la_direction(visee)?;
            Some(q.est.hypot(q.nord))
        };
        let t = (distance_vue(DERIVEE_TANGAGE, 0.0)? - distance_vue(-DERIVEE_TANGAGE, 0.0)?)
            / (2.0 * DERIVEE_TANGAGE);
        let h = (distance_vue(0.0, DERIVEE_HAUTEUR)? - distance_vue(0.0, -DERIVEE_HAUTEUR)?)
            / (2.0 * DERIVEE_HAUTEUR);
        let c = self.covariance;
        let variance = t * t * c[0][0] + 2.0 * t * h * c[0][1] + h * h * c[1][1];
        let sol = self.sigma_du_sol(distance) / self.hauteur_camera();
        Some((variance.max(0.0).sqrt() / rayon).hypot(sol))
    }

    /// Incertitude affichée (m, [`ECARTS_TYPES_AFFICHES`] écarts-types) d'une largeur à `distance` m : erreur
    /// d'échelle du sol et pointage des deux bords.
    pub fn incertitude_largeur(&self, largeur: f64, distance: f64) -> Option<f64> {
        let echelle = largeur.abs() * self.erreur_relative(distance)?;
        let pointage = std::f64::consts::SQRT_2 * ERREUR_DE_POINTAGE.to_radians() * distance;
        Some(ECARTS_TYPES_AFFICHES * echelle.hypot(pointage))
    }

    /// Distance (m) jusqu'à laquelle l'erreur relative reste à [`ERREUR_RELATIVE_MAX`] au plus ; 0 si elle la dépasse
    /// dès le début.
    pub fn distance_fiable(&self) -> f64 {
        let max = self.couloir.as_ref().map_or(PORTEE, |c| c.portee_avant());
        (DISTANCE_FIABLE_MIN..=max.floor() as u32)
            .map(f64::from)
            .take_while(|&d| {
                self.erreur_relative(d)
                    .is_some_and(|e| e <= ERREUR_RELATIVE_MAX)
            })
            .last()
            .unwrap_or(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::essais::{couloir, point, pose, trajet};

    fn aller_retour(sol: &SolSimulation) {
        for distance in [1.0, 5.0, 20.0, 50.0, 100.0] {
            for lateral in [-4.0, 0.0, 3.0] {
                let p = point(lateral, distance);
                let d = sol.direction_du_point(p).expect("direction");
                let q = sol.point_de_la_direction(d).expect("sol");
                let ecart = (q.est - p.est).hypot(q.nord - p.nord);
                assert!(ecart < 1e-3, "{distance} {lateral} : {ecart}");
            }
        }
    }

    #[test]
    fn aller_retour_point_direction_point() {
        aller_retour(&SolSimulation::nouveau(pose(0.0, 0.0, 0.0, 2.0), None));
        let penchee = pose(0.0, 2.0, -1.5, 2.0);
        aller_retour(&SolSimulation::nouveau(penchee, None));
        let pente = couloir(trajet(None), |p| 50.0 + 0.04 * p.nord + 0.02 * p.est);
        aller_retour(&SolSimulation::nouveau(penchee, Some(pente)));
        let bosse = couloir(trajet(None), |p| {
            50.0 + 0.3 * (-((p.nord - 50.0) / 15.0).powi(2)).exp()
        });
        aller_retour(&SolSimulation::nouveau(penchee, Some(bosse)));
    }

    #[test]
    fn une_crete_cache_ce_qui_suit() {
        let crete = couloir(trajet(None), |p| {
            3.0 * (-((p.nord - 40.0) / 10.0).powi(2)).exp()
        });
        let sol = SolSimulation::nouveau(pose(0.0, 0.0, 0.0, 2.0), Some(crete));
        let d = sol.direction_du_point(point(0.0, 60.0)).expect("direction");
        let vu = sol.point_de_la_direction(d).expect("sol");
        assert!(vu.nord < 40.0, "{vu:?}");
        assert_eq!(sol.erreur_relative(60.0), None);
        assert!(!sol.visible(point(0.0, 60.0)));
        assert!(sol.visible(point(0.0, 20.0)) && sol.visible(point(0.0, 0.3)));
        // Sous le véhicule, pas de direction ; vers le ciel, pas de sol
        assert_eq!(sol.direction_du_point(point(0.0, 0.3)), None);
        let ciel = Direction {
            cap: 0.0,
            elevation: 20.0,
        };
        assert_eq!(sol.point_de_la_direction(ciel), None);
    }

    #[test]
    fn le_vecteur_photo_suit_la_direction_du_point() {
        let relief = couloir(trajet(None), |p| {
            50.0 + 0.04 * p.nord + 0.3 * (-((p.nord - 50.0) / 15.0).powi(2)).exp()
        });
        let penchee = pose(70.0, 2.0, -1.5, 2.0);
        let sol = SolSimulation::nouveau(penchee, Some(relief)).corrige(Correction {
            tangage: 0.7,
            hauteur: 0.1,
        });
        for p in [point(0.0, 5.0), point(-4.0, 48.0), point(6.0, -12.0)] {
            let attendu = sol.direction_du_point(p).expect("direction");
            let v = sol.vecteur_photo(p);
            let (cap, elevation) = angles([v[0], v[2], v[1]]);
            let ecart = (cap - (attendu.cap - penchee.cap)).rem_euclid(360.0);
            assert!(ecart.min(360.0 - ecart) < 1e-9, "{p:?} : {cap}");
            assert!((elevation - attendu.elevation).abs() < 1e-9, "{p:?}");
        }
    }

    #[test]
    fn un_point_en_hauteur_retrouve_son_pied() {
        let pente = couloir(trajet(None), |p| 50.0 + 0.04 * p.nord);
        let sol = SolSimulation::nouveau(pose(0.0, 2.0, -1.5, 2.0), Some(pente));
        let p = point(3.0, 20.0);
        for h in [-1.0, 0.0, 0.6] {
            let d = sol
                .direction_du_point_3d(p, sol.altitude(p) + h)
                .expect("direction");
            let q = sol.point_a_hauteur(d, h).expect("pied");
            assert!((q.est - p.est).hypot(q.nord - p.nord) < 1e-3, "{h} : {q:?}");
        }
        let d = sol.direction_du_point(p).expect("direction");
        assert_eq!(sol.point_a_hauteur(d, 3.0), None);
    }

    #[test]
    fn l_erreur_relative_suit_d_sigma_sur_h() {
        let mut sol = SolSimulation::nouveau(pose(0.0, 0.0, 0.0, 2.0), None);
        sol.covariance = [[0.1 * 0.1, 0.0], [0.0, 0.0]];
        sol.cale = true;
        for distance in [20.0, 60.0] {
            let erreur = sol.erreur_relative(distance).expect("erreur");
            let tangage = (erreur.powi(2) - (FLAT_SIGMA / 2.0).powi(2)).sqrt();
            let attendu = distance * 0.1_f64.to_radians() / 2.0;
            assert!(
                (tangage / attendu - 1.0).abs() < 0.02,
                "{tangage} {attendu}"
            );
        }
        let largeur = sol.incertitude_largeur(1.5, 20.0).expect("largeur");
        assert!(largeur > 0.0 && largeur < 0.3, "{largeur}");
    }

    #[test]
    fn la_distance_fiable_croit_quand_la_covariance_decroit() {
        let route = couloir(trajet(None), |_| 0.0);
        let mut sol = SolSimulation::nouveau(pose(0.0, 0.0, 0.0, 2.0), Some(route));
        let large = sol.distance_fiable();
        sol.covariance = [[0.1 * 0.1, 0.0], [0.0, 0.02 * 0.02]];
        let serre = sol.distance_fiable();
        assert!(large > 3.0 && large < 20.0, "{large}");
        assert!(serre > 50.0 && serre <= 110.0, "{serre}");
    }
}
