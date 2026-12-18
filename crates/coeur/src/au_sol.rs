// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Repères posés au sol autour de la caméra (chevrons, disque de visée, embranchements), le sol étant supposé plat et
//! horizontal. Les positions sont dans le repère de la photo : lacet relatif au cap, distance horizontale en mètres.

use std::f64::consts::TAU;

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
/// Écart latéral à la route au-delà duquel une photo d'une autre séquence est une rue qui part, en mètres (valeur de
/// départ, à ajuster à l'essai).
pub const ECART_LATERAL_ROUTE: f64 = 5.0;

/// Écart le long de la route, au-delà duquel une photo d'une autre séquence n'est plus un autre passage au même endroit,
/// en mètres (valeur de départ, à ajuster à l'essai).
pub const ECART_LONGITUDINAL_PASSAGE: f64 = 10.0;

/// Une rue qui part a une photo à moins de cette distance de l'axe de la route ; au-delà, c'est une rue parallèle,
/// sans lien avec la nôtre, en mètres (valeur de départ, à ajuster à l'essai).
const ECART_LATERAL_MAX_ENTREE: f64 = 12.0;
/// Tangage au-dessus duquel le regard n'atteint pas le sol, en radians.
const TANGAGE_MAX_SOL: f64 = -0.01;
/// Photos plus proches que cela de la caméra : c'est la photo courante, en mètres.
const DISTANCE_PHOTO_COURANTE: f64 = 0.5;
/// Deux photos d'un même côté, séparées de plus que cela le long de la route, sont deux rues, en mètres (valeur de
/// départ, à ajuster à l'essai).
const ECART_ENTRE_RUES: f64 = 10.0;
/// Décalage latéral du chevron d'un embranchement, de l'axe de la route vers la rue, en mètres (valeur de départ, à
/// ajuster à l'essai).
const DECALAGE_EMBRANCHEMENT: f64 = 3.0;
/// Contour d'un chevron de taille 1 dans son repère (x à droite, y vers la pointe), en mètres.
const CONTOUR_CHEVRON: [(f64, f64); 6] = [
    (-0.8, 0.0),
    (0.0, 0.8),
    (0.8, 0.0),
    (0.8, -0.45),
    (0.0, 0.35),
    (-0.8, -0.45),
];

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

/// Contour d'un chevron couché au sol, centré en `position`, dont la pointe regarde vers `orientation` (lacet) ;
/// `taille` multiplie le contour de base.
///
/// Le contour est concave : pour le remplir avec des polygones convexes, on le coupe en deux bras, de sommets
/// d'indices `[5, 0, 1, 4]` et `[4, 1, 2, 3]`.
pub fn chevron(position: PointSol, orientation: f64, taille: f64) -> [PointSol; 6] {
    let (x0, y0) = position.plan();
    let pointe = (orientation.sin(), orientation.cos());
    let droite = (orientation.cos(), -orientation.sin());
    CONTOUR_CHEVRON.map(|(x, y)| {
        let (x, y) = (x * taille, y * taille);
        PointSol::depuis_plan((
            x0 + x * droite.0 + y * pointe.0,
            y0 + x * droite.1 + y * pointe.1,
        ))
    })
}

/// Indice de la candidate la plus proche du point visé, si elle en est à moins de max(`ECART_MAX_PHOTO`,
/// `PART_ECART_PHOTO` × distance du point visé) ; les candidates à moins de 0,5 m de la caméra (la photo courante) sont ignorées.
pub fn photo_visee(vise: PointSol, candidates: &[PointSol]) -> Option<usize> {
    let ecart = |c: &PointSol| distance_entre(vise, *c);
    let ecart_max = ECART_MAX_PHOTO.max(PART_ECART_PHOTO * vise.distance);
    candidates
        .iter()
        .enumerate()
        .filter(|(_, c)| c.distance >= DISTANCE_PHOTO_COURANTE)
        .min_by(|a, b| ecart(a.1).total_cmp(&ecart(b.1)))
        .filter(|(_, c)| ecart(c) <= ecart_max)
        .map(|(indice, _)| indice)
}

fn distance_entre(a: PointSol, b: PointSol) -> f64 {
    let ((xa, ya), (xb, yb)) = (a.plan(), b.plan());
    (xb - xa).hypot(yb - ya)
}

/// Rue qui part de la route : où poser son chevron et vers où l'orienter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Embranchement {
    /// Indice, dans `autres`, de la photo du groupe la plus proche de l'axe de la route (l'entrée de la rue).
    pub indice: usize,
    /// Sur l'axe de la route, à hauteur de cette photo, décalé vers son côté.
    pub position: PointSol,
    /// Lacet de `position` vers la photo.
    pub orientation: f64,
}

/// Photo d'une autre séquence, vue de la route : (indice, position le long de l'axe, position latérale à droite).
struct SurLaRoute {
    indice: usize,
    le_long: f64,
    lateral: f64,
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

/// Rues qui partent de la route d'axe `axe` (lacet de la route), d'après les photos `autres` d'autres séquences. Les
/// photos à moins de `ECART_LATERAL_ROUTE` de l'axe sont la même route à une autre date : elles sont ignorées. Les
/// autres sont regroupées par côté puis le long de l'axe (groupes séparés de plus de 10 m) : un groupe, une rue, si sa
/// photo la plus proche de l'axe en est à moins de `ECART_LATERAL_MAX_ENTREE` (sinon c'est une rue parallèle). Le
/// chevron mène à cette photo, à l'entrée de la rue.
pub fn embranchements(axe: f64, autres: &[PointSol]) -> Vec<Embranchement> {
    let mut hors_route: Vec<SurLaRoute> = autres
        .iter()
        .enumerate()
        .map(|(indice, &p)| {
            let (le_long, lateral) = le_long_et_lateral(axe, p);
            SurLaRoute {
                indice,
                le_long,
                lateral,
            }
        })
        .filter(|p| p.lateral.abs() > ECART_LATERAL_ROUTE)
        .collect();
    hors_route.sort_by(|a, b| a.le_long.total_cmp(&b.le_long));
    let mut resultat = Vec::new();
    for droite in [false, true] {
        let du_cote: Vec<&SurLaRoute> = hors_route
            .iter()
            .filter(|p| (p.lateral > 0.0) == droite)
            .collect();
        for groupe in groupes_le_long_de_la_route(&du_cote) {
            let entree = groupe
                .iter()
                .min_by(|a, b| a.lateral.abs().total_cmp(&b.lateral.abs()))
                .expect("un groupe n'est jamais vide");
            if entree.lateral.abs() <= ECART_LATERAL_MAX_ENTREE {
                resultat.push(embranchement(axe, entree, droite, autres));
            }
        }
    }
    resultat
}

/// Coupe la liste (triée le long de la route) là où deux photos sont séparées de plus de `ECART_ENTRE_RUES`.
fn groupes_le_long_de_la_route<'a>(triees: &[&'a SurLaRoute]) -> Vec<Vec<&'a SurLaRoute>> {
    let mut groupes: Vec<Vec<&SurLaRoute>> = Vec::new();
    for &photo in triees {
        match groupes.last_mut() {
            Some(groupe)
                if photo.le_long - groupe.last().map_or(0.0, |p| p.le_long) <= ECART_ENTRE_RUES =>
            {
                groupe.push(photo);
            }
            _ => groupes.push(vec![photo]),
        }
    }
    groupes
}

fn embranchement(
    axe: f64,
    photo: &SurLaRoute,
    a_droite: bool,
    autres: &[PointSol],
) -> Embranchement {
    let (le_long_x, le_long_y) = (axe.sin(), axe.cos());
    let decalage = if a_droite {
        DECALAGE_EMBRANCHEMENT
    } else {
        -DECALAGE_EMBRANCHEMENT
    };
    // Axe de la route à hauteur de la photo, puis décalage vers la droite (+) ou la gauche (−) de la route.
    let (x, y) = (
        photo.le_long * le_long_x + decalage * le_long_y,
        photo.le_long * le_long_y - decalage * le_long_x,
    );
    let (xp, yp) = autres[photo.indice].plan();
    Embranchement {
        indice: photo.indice,
        position: PointSol::depuis_plan((x, y)),
        orientation: (xp - x).atan2(yp - y),
    }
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
    fn sur_la_route_suit_l_axe_oblique() {
        // Axe à 90° (vers la droite) : « devant » du point est le long de la route.
        assert!(sur_la_route(PI / 2.0, point(6.0, 1.0)));
        assert!(!sur_la_route(PI / 2.0, point(1.0, 8.0)));
    }

    #[test]
    fn une_sequence_sur_la_meme_route_ne_donne_pas_d_embranchement() {
        let autres = [point(1.0, 5.0), point(1.0, 10.0), point(-1.0, -5.0)];
        assert!(embranchements(0.0, &autres).is_empty());
    }

    #[test]
    fn une_rue_a_droite_donne_un_embranchement_oriente_vers_elle() {
        // Rue perpendiculaire à droite, à 15 m devant, photos à 7, 12 et 17 m de l'axe.
        let autres = [point(7.0, 15.0), point(12.0, 15.0), point(17.0, 15.0)];
        let trouves = embranchements(0.0, &autres);
        assert_eq!(trouves.len(), 1);
        let rue = trouves[0];
        assert_eq!(rue.indice, 0, "la photo à l'entrée de la rue");
        let (x, y) = rue.position.plan();
        assert!(proche(x, 3.0) && proche(y, 15.0), "({x}, {y})");
        assert!(proche(rue.orientation, PI / 2.0), "{}", rue.orientation);
    }

    #[test]
    fn une_rue_qui_traverse_donne_deux_embranchements() {
        let autres = [point(8.0, 15.0), point(-8.0, 15.5)];
        let trouves = embranchements(0.0, &autres);
        assert_eq!(trouves.len(), 2);
        let a_gauche = trouves.iter().find(|e| e.indice == 1).expect("gauche");
        let a_droite = trouves.iter().find(|e| e.indice == 0).expect("droite");
        assert!(a_gauche.position.plan().0 < 0.0 && a_droite.position.plan().0 > 0.0);
        assert!(a_gauche.orientation < 0.0 && a_droite.orientation > 0.0);
    }

    #[test]
    fn une_rue_parallele_ne_donne_pas_d_embranchement() {
        // Rue parallèle à 18 m à droite, photos tous les 5 m.
        let autres: Vec<PointSol> = (-2..=4).map(|i| point(18.0, 5.0 * f64::from(i))).collect();
        assert!(embranchements(0.0, &autres).is_empty());
    }

    #[test]
    fn le_chevron_mene_a_l_entree_de_la_rue() {
        // Rue qui part en biais vers l'avant droit : la photo de l'entrée est plus loin de la caméra que la suivante.
        let autres = [point(12.0, 18.0), point(6.0, 24.0)];
        let trouves = embranchements(0.0, &autres);
        assert_eq!(trouves.len(), 1);
        assert_eq!(trouves[0].indice, 1);
    }

    #[test]
    fn deux_rues_du_meme_cote_a_plus_de_dix_metres_sont_distinctes() {
        let autres = [point(8.0, 10.0), point(8.0, 30.0)];
        assert_eq!(embranchements(0.0, &autres).len(), 2);
    }

    #[test]
    fn l_axe_de_la_route_peut_etre_oblique() {
        // Route à 90° (vers la droite de la photo) : une photo « devant » la caméra est à gauche de la route.
        let trouves = embranchements(PI / 2.0, &[point(15.0, 8.0)]);
        assert_eq!(trouves.len(), 1);
        let (x, y) = trouves[0].position.plan();
        // La photo est à gauche de la route (devant la caméra) : le chevron est décalé de 3 m de ce côté.
        assert!(proche(x, 15.0) && proche(y, 3.0), "({x}, {y})");
    }

    #[test]
    fn la_pointe_du_chevron_regarde_dans_la_bonne_direction() {
        for orientation in [0.0, 0.7, -2.0, PI / 2.0] {
            let contour = chevron(point(0.0, 5.0), orientation, 1.0);
            let (x, y) = point(0.0, 5.0).plan();
            let (px, py) = contour[1].plan();
            assert!(proche((px - x).atan2(py - y), orientation));
            assert!(proche((px - x).hypot(py - y), 0.8));
        }
        let contour = chevron(point(0.0, 5.0), 0.0, 2.0);
        let (x, y) = contour[1].plan();
        assert!(proche(x, 0.0) && proche(y, 5.0 + 1.6));
    }
}
