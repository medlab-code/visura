// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Repères posés au sol autour de la caméra (disque de visée, photos voisines), le sol étant supposé plat et horizontal. Les positions sont dans le repère de la photo : lacet relatif au cap, distance horizontale en mètres.

use std::f64::consts::{FRAC_PI_2, FRAC_PI_3, TAU};

use geo::geodesie::LonLat;

use crate::vue::{azimut, normaliser_angle};

/// Hauteur supposée de la caméra au-dessus du sol, en mètres (valeur de départ, à ajuster à l'essai).
pub const HAUTEUR_CAMERA_SUPPOSEE: f64 = 2.0;
/// Distance au-delà de laquelle un point visé au sol n'est plus pris, en mètres (valeur de départ, à ajuster à l'essai).
pub const DISTANCE_MAX_VISEE: f64 = 80.0;
/// Écart minimal toléré entre le point visé et la photo choisie, en mètres (valeur de départ, à ajuster à l'essai).
pub const ECART_MAX_PHOTO: f64 = 6.0;
/// Part de la distance du point visé tolérée comme écart avec la photo choisie : l'estimation de distance est moins
/// précise au loin (valeur de départ, à ajuster à l'essai).
pub const PART_ECART_PHOTO: f64 = 0.25;
/// Écart latéral à la route au-delà duquel une photo d'une autre séquence est sur une autre rue, en mètres (valeur de
/// départ, à ajuster à l'essai).
pub const ECART_LATERAL_ROUTE: f64 = 5.0;

/// Écart le long de la route, au-delà duquel une photo d'une autre séquence n'est plus un autre passage au même endroit,
/// en mètres (valeur de départ, à ajuster à l'essai).
pub const ECART_LONGITUDINAL_PASSAGE: f64 = 10.0;

/// Écart entre la direction de la marche et celle d'une photo d'une autre séquence, au-delà duquel elle ne prolonge plus la
/// marche, en radians (valeur de départ, à ajuster à l'essai).
const ECART_DE_MARCHE_MAX: f64 = FRAC_PI_3;

/// Tangage au-dessus duquel le regard n'atteint pas le sol, en radians.
const TANGAGE_MAX_SOL: f64 = -0.01;
/// Photos plus proches que cela de la caméra : c'est la photo courante, en mètres.
const DISTANCE_PHOTO_COURANTE: f64 = 0.5;

/// Point du sol : direction dans le repère de la photo et distance horizontale à la caméra.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointSol {
    /// Lacet relatif au cap de la photo, en radians (0 devant, positif à droite).
    pub lacet: f64,
    /// Distance horizontale, en mètres.
    pub distance: f64,
}

impl PointSol {
    /// Coordonnées (à droite, devant), en mètres.
    fn plan(self) -> (f64, f64) {
        (
            self.distance * self.lacet.sin(),
            self.distance * self.lacet.cos(),
        )
    }

    fn depuis_plan((droite, devant): (f64, f64)) -> Self {
        Self {
            lacet: droite.atan2(devant),
            distance: droite.hypot(devant),
        }
    }
}

/// Position `position` vue d'une caméra en `camera`, de cap `cap` (radians) ; approximation plane locale, suffisante à
/// quelques dizaines de mètres.
pub fn point_sol_de(camera: LonLat, cap: f64, position: LonLat) -> PointSol {
    const METRES_PAR_DEGRE: f64 = 111_320.0;
    let est = (position.lon - camera.lon) * camera.lat.to_radians().cos() * METRES_PAR_DEGRE;
    let nord = (position.lat - camera.lat) * METRES_PAR_DEGRE;
    PointSol {
        lacet: normaliser_angle(azimut(camera, position) - cap),
        distance: est.hypot(nord),
    }
}

/// Point du sol visé dans la direction (`lacet`, `tangage`) ; `None` si le regard n'est pas franchement sous l'horizon
/// ou si le point est plus loin que `DISTANCE_MAX_VISEE`.
pub fn point_vise(lacet: f64, tangage: f64) -> Option<PointSol> {
    if tangage >= TANGAGE_MAX_SOL {
        return None;
    }
    let distance = HAUTEUR_CAMERA_SUPPOSEE / (-tangage).tan();
    (distance <= DISTANCE_MAX_VISEE).then_some(PointSol { lacet, distance })
}

/// Direction (lacet, tangage) dans laquelle la caméra voit `point` ; inverse de `point_vise`.
pub fn direction(point: PointSol) -> (f64, f64) {
    (
        point.lacet,
        -(HAUTEUR_CAMERA_SUPPOSEE / point.distance).atan(),
    )
}

/// Cercle de `n` points, de centre et de rayon (en mètres) donnés.
pub fn cercle(centre: PointSol, rayon: f64, n: usize) -> Vec<PointSol> {
    let (x, y) = centre.plan();
    (0..n)
        .map(|i| {
            let angle = TAU * i as f64 / n as f64;
            PointSol::depuis_plan((x + rayon * angle.cos(), y + rayon * angle.sin()))
        })
        .collect()
}

/// Comme [`photo_visee`], sans imposer de tranche contiguë : renvoie la valeur associée à la candidate retenue.
pub fn photo_visee_parmi<T>(
    vise: PointSol,
    candidates: impl IntoIterator<Item = (T, PointSol)>,
) -> Option<T> {
    let ecart = |c: &PointSol| distance_entre(vise, *c);
    let ecart_max = ECART_MAX_PHOTO.max(PART_ECART_PHOTO * vise.distance);
    candidates
        .into_iter()
        .filter(|(_, c)| c.distance >= DISTANCE_PHOTO_COURANTE)
        .min_by(|a, b| ecart(&a.1).total_cmp(&ecart(&b.1)))
        .filter(|(_, c)| ecart(c) <= ecart_max)
        .map(|(valeur, _)| valeur)
}

/// Indice de la candidate la plus proche du point visé, si elle en est à moins de max(`ECART_MAX_PHOTO`,
/// `PART_ECART_PHOTO` × distance du point visé) ; les candidates à moins de 0,5 m de la caméra (la photo courante) sont ignorées.
pub fn photo_visee(vise: PointSol, candidates: &[PointSol]) -> Option<usize> {
    photo_visee_parmi(vise, candidates.iter().copied().enumerate())
}

fn distance_entre(a: PointSol, b: PointSol) -> f64 {
    let ((xa, ya), (xb, yb)) = (a.plan(), b.plan());
    (xb - xa).hypot(yb - ya)
}

/// Position (le long de l'axe `axe`, latérale à droite de l'axe), en mètres, d'un point du sol.
fn le_long_et_lateral(axe: f64, point: PointSol) -> (f64, f64) {
    let (x, y) = point.plan();
    let (le_long_x, le_long_y) = (axe.sin(), axe.cos());
    (x * le_long_x + y * le_long_y, x * le_long_y - y * le_long_x)
}

/// Le point est sur la route d'axe `axe` (lacet de la route) : à moins de `ECART_LATERAL_ROUTE` de l'axe et de
/// `ECART_LONGITUDINAL_PASSAGE` de la caméra le long de la route. C'est un autre passage au même endroit.
pub fn sur_la_route(axe: f64, point: PointSol) -> bool {
    let (le_long, lateral) = le_long_et_lateral(axe, point);
    lateral.abs() <= ECART_LATERAL_ROUTE && le_long.abs() <= ECART_LONGITUDINAL_PASSAGE
}

/// Une photo en `point`, suivie d'une autre en `prochain`, prolonge la marche de direction `marche` (lacet) : elle est
/// devant, et continuer après elle ne ramène pas en arrière.
pub fn prolonge_la_marche(marche: f64, point: PointSol, prochain: PointSol) -> bool {
    let avancee = |p| le_long_et_lateral(marche, p).0;
    point.distance >= DISTANCE_PHOTO_COURANTE
        && normaliser_angle(point.lacet - marche).abs() <= ECART_DE_MARCHE_MAX
        && avancee(prochain) > avancee(point)
}

/// Vu de la caméra, `point` est du même côté que le point visé, pas derrière.
pub fn du_cote_vise(vise: PointSol, point: PointSol) -> bool {
    normaliser_angle(point.lacet - vise.lacet).abs() <= FRAC_PI_2
}

#[cfg(test)]
mod tests {
    use std::f64::consts::PI;

    use super::*;

    /// Point à `droite` mètres à droite et `devant` mètres devant la caméra.
    fn point(droite: f64, devant: f64) -> PointSol {
        PointSol::depuis_plan((droite, devant))
    }

    fn proche(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn viser_puis_regarder_redonne_la_direction() {
        let vise = point_vise(0.4, -0.2).expect("sol atteint");
        assert!(proche(vise.distance, 2.0 / 0.2_f64.tan()));
        let (lacet, tangage) = direction(vise);
        assert!(proche(lacet, 0.4) && proche(tangage, -0.2));
    }

    #[test]
    fn au_dessus_de_l_horizon_ou_trop_loin_rien_n_est_vise() {
        assert!(point_vise(0.0, 0.1).is_none());
        assert!(point_vise(0.0, -0.005).is_none());
        // 2 m / 80 m : tangage de −0,025 rad ; au-delà, trop loin.
        assert!(point_vise(0.0, -0.02).is_none());
        assert!(point_vise(0.0, -0.03).is_some());
    }

    #[test]
    fn un_point_vise_a_70_m_est_accepte() {
        let tangage = -(2.0_f64 / 70.0).atan();
        let vise = point_vise(0.0, tangage).expect("à portée");
        assert!(proche(vise.distance, 70.0));
    }

    #[test]
    fn l_ecart_tolere_grandit_avec_la_distance_visee() {
        // Photo à 60 m, point visé à 52 m : écart de 8 m, toléré car 0,25 × 52 m = 13 m.
        let candidates = [point(0.0, 60.0)];
        assert_eq!(photo_visee(point(0.0, 52.0), &candidates), Some(0));
        // De près, l'écart reste limité à 6 m.
        assert_eq!(photo_visee(point(0.0, 10.0), &[point(0.0, 18.0)]), None);
    }

    #[test]
    fn la_photo_visee_est_la_suivante_et_pas_la_courante() {
        // La courante (0,2 m), la suivante (5 m devant), la précédente (5 m derrière).
        let candidates = [point(0.0, 0.2), point(0.0, 5.0), point(0.0, -5.0)];
        assert_eq!(photo_visee(point(0.0, 3.0), &candidates), Some(1));
        // Au pied de la caméra, la photo courante est ignorée : la suivante est à 5 m, dans la limite.
        assert_eq!(photo_visee(point(0.0, 0.1), &candidates), Some(1));
        assert_eq!(photo_visee(point(0.0, -3.0), &candidates), Some(2));
    }

    #[test]
    fn sans_photo_a_portee_rien_n_est_choisi() {
        let candidates = [point(0.0, 20.0), point(0.0, -20.0)];
        assert_eq!(photo_visee(point(0.0, 5.0), &candidates), None);
        assert_eq!(photo_visee(point(0.0, 5.0), &[]), None);
    }

    #[test]
    fn photo_visee_parmi_renvoie_la_valeur_associee_la_plus_proche() {
        let candidates = [
            ("courante", point(0.0, 0.2)),
            ("suivante", point(0.0, 5.0)),
            ("lointaine", point(0.0, 40.0)),
        ];
        assert_eq!(
            photo_visee_parmi(point(0.0, 3.0), candidates),
            Some("suivante")
        );
        assert_eq!(photo_visee_parmi(point(0.0, 15.0), candidates), None);
    }

    #[test]
    fn un_point_dans_l_axe_devant_ou_derriere_est_sur_la_route() {
        assert!(sur_la_route(0.0, point(0.0, 6.0)));
        assert!(sur_la_route(0.0, point(2.0, -6.0)));
    }

    #[test]
    fn une_rue_parallele_ou_trop_loin_le_long_de_la_route_n_est_pas_sur_la_route() {
        assert!(!sur_la_route(0.0, point(8.0, 0.0)));
        assert!(!sur_la_route(0.0, point(0.0, 15.0)));
        assert!(!sur_la_route(0.0, point(0.0, -15.0)));
    }

    #[test]
    fn une_photo_devant_dont_la_suite_s_eloigne_prolonge_la_marche() {
        assert!(prolonge_la_marche(0.0, point(-1.0, 3.0), point(-4.0, 5.0)));
        // En marche arrière, tout est retourné.
        assert!(prolonge_la_marche(PI, point(1.0, -3.0), point(1.0, -8.0)));
        assert!(!prolonge_la_marche(0.0, point(1.0, -3.0), point(1.0, -8.0)));
    }

    #[test]
    fn une_photo_de_cote_confondue_ou_qui_ramene_en_arriere_ne_prolonge_pas_la_marche() {
        assert!(!prolonge_la_marche(0.0, point(5.0, 1.0), point(5.0, 6.0)));
        assert!(!prolonge_la_marche(0.0, point(0.0, 0.2), point(0.0, 5.0)));
        assert!(!prolonge_la_marche(0.0, point(-3.0, 8.0), point(-3.0, 3.0)));
    }

    #[test]
    fn une_photo_derriere_n_est_pas_du_cote_vise() {
        assert!(du_cote_vise(point(0.0, 3.0), point(2.0, 5.0)));
        assert!(!du_cote_vise(point(0.0, 3.0), point(0.0, -3.0)));
    }

    #[test]
    fn sur_la_route_suit_l_axe_oblique() {
        // Axe à 90° (vers la droite) : « devant » du point est le long de la route.
        assert!(sur_la_route(PI / 2.0, point(6.0, 1.0)));
        assert!(!sur_la_route(PI / 2.0, point(1.0, 8.0)));
    }
}
