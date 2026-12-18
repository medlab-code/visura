// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Pose d'une photo voisine de la photo affichée : même caméra, autre endroit de la route.
//!
//! Une voisine a la hauteur de la photo affichée (même caméra, même profil : origine et incertitude comprises) ; son cap,
//! son sol (`niveau_sol`) et son inclinaison lui sont propres. L'inclinaison vient du plan de la route sous la voisine :
//!
//! - photo affichée à inclinaison tirée de la route (profil et réglettes) : mêmes profil et réglettes pour la voisine ;
//! - photo affichée à inclinaison tirée des verticales : la caméra est fixée au véhicule, l'écart (tangage, roulis) entre
//!   ses verticales et la route nue sous elle est celui du montage ; il est reporté sur la voisine, dont l'inclinaison est
//!   celle de sa route nue plus ce montage. Le site mêle les verticales de chaque photo, qui diffèrent jusqu'à 1,6° entre
//!   voisines (`docs/BIRDEYE.md` § 4.1) ; c'est un écart voulu (`docs/VUE-DU-DESSUS.md` § 3quater) ;
//! - sol plat (case, pont, terrain pas entièrement du LiDAR HD) : mêmes tangage et roulis que la photo affichée.

use geo::geodesie::LonLat;

use crate::dessus::pose::{
    Connu, OrigineInclinaison, PART_DU_DEVERS, PoseDessus, RaisonSolPlat, SIGMA_ROUTE,
    SigmaInclinaison, verticale_de_la_route,
};
use crate::dessus::terrain::PlanRoute;
use crate::inclinaison::{composantes, verticale_depuis_composantes};
use crate::points::Vecteur;

/// Pose d'une voisine de `position` et de cap `cap` (degrés).
///
/// `pose` est celle de la photo affichée, posée avec `connu` ; `route_voisine` est le plan de la route sous la voisine
/// ([`crate::dessus::terrain::TerrainDessus::route_en`]), `None` si le sol est plat.
pub fn poser_voisine(
    pose: &PoseDessus,
    connu: &Connu,
    route_voisine: Option<&PlanRoute>,
    position: LonLat,
    cap: f64,
) -> PoseDessus {
    let plan = route_voisine.filter(|_| pose.sol_plat.is_none());
    let (verticale_vraie, sigma_inclinaison, origine_inclinaison) = match plan {
        Some(route) => inclinaison_sur_la_route(pose, connu, route, cap),
        None => inclinaison_en_sol_plat(pose, cap),
    };
    PoseDessus {
        position,
        cap,
        verticale_vraie,
        sigma_inclinaison,
        origine_inclinaison,
        sol_plat: pose
            .sol_plat
            .or_else(|| plan.is_none().then_some(RaisonSolPlat::TerrainNonLidarHd)),
        niveau_sol: plan.map(|route| route.niveau),
        ..*pose
    }
}

/// Inclinaison de la voisine sur sa route : (verticale vraie, incertitude, origine).
fn inclinaison_sur_la_route(
    pose: &PoseDessus,
    connu: &Connu,
    route: &PlanRoute,
    cap: f64,
) -> (Vecteur, SigmaInclinaison, OrigineInclinaison) {
    match (pose.origine_inclinaison, connu.route) {
        (
            OrigineInclinaison::Verticales | OrigineInclinaison::VerticalesElargies,
            Some(route_affichee),
        ) => {
            let (verticale, sigma) = montage_reporte(pose, route_affichee, route, cap);
            (verticale, sigma, OrigineInclinaison::Route)
        }
        _ => (
            verticale_de_la_route(route, connu.profil, connu.reglage, cap),
            pose.sigma_inclinaison,
            OrigineInclinaison::Route,
        ),
    }
}

/// Sol plat : tangage et roulis de la photo affichée, orientés par le cap de la voisine.
fn inclinaison_en_sol_plat(
    pose: &PoseDessus,
    cap: f64,
) -> (Vecteur, SigmaInclinaison, OrigineInclinaison) {
    let (avant, droite) = composantes(pose.verticale_vraie, pose.cap);
    (
        verticale_depuis_composantes(avant, droite, cap),
        pose.sigma_inclinaison,
        pose.origine_inclinaison,
    )
}

/// Pente et dévers d'un plan de route en degrés, `(avant, droite)` : l'inclinaison de la route nue.
fn route_nue(plan: &PlanRoute) -> (f64, f64) {
    (
        plan.pente.atan().to_degrees(),
        (PART_DU_DEVERS * plan.devers).atan().to_degrees(),
    )
}

/// Verticale de la voisine et son incertitude : route nue sous la voisine plus le montage de la photo affichée (écart
/// entre ses verticales et sa route nue, composantes avant et droite dans le repère du véhicule). Incertitude, choix de
/// Visura : quadrature de [`SIGMA_ROUTE`] (lecture de la route sous la voisine) et de l'incertitude des verticales de la
/// photo affichée, sur chaque axe ; jamais moins que [`SIGMA_ROUTE`].
fn montage_reporte(
    pose: &PoseDessus,
    route_affichee: &PlanRoute,
    route_voisine: &PlanRoute,
    cap: f64,
) -> (Vecteur, SigmaInclinaison) {
    let (avant_vu, droite_vu) = composantes(pose.verticale_vraie, pose.cap);
    let (avant_nue, droite_nue) = route_nue(route_affichee);
    let (avant_voisine, droite_voisine) = route_nue(route_voisine);
    let verticale = verticale_depuis_composantes(
        avant_voisine + (avant_vu - avant_nue),
        droite_voisine + (droite_vu - droite_nue),
        cap,
    );
    let sigma = SigmaInclinaison {
        tangage: SIGMA_ROUTE.tangage.hypot(pose.sigma_inclinaison.tangage),
        roulis: SIGMA_ROUTE.roulis.hypot(pose.sigma_inclinaison.roulis),
    };
    (verticale, sigma)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dessus::pose::{Reglage, poser};
    use crate::dessus::terrain::{Grille, TerrainDessus};
    use crate::verticales::Verticales;

    const POSITION: LonLat = LonLat {
        lon: 5.0,
        lat: 47.0,
    };

    /// Terrain de 51 × 51 points d'altitude donnée par `altitude(est, nord)`.
    fn terrain(altitude: impl Fn(f64, f64) -> f64, cap: f64) -> TerrainDessus {
        let altitudes = (0..51 * 51)
            .map(|k| altitude((k % 51) as f64 - 25.0, (k / 51) as f64 - 25.0))
            .collect();
        TerrainDessus::calculer(&Grille::nouvelle(51, altitudes).unwrap(), cap)
    }

    fn connu<'a>(
        cap: f64,
        route: Option<&'a PlanRoute>,
        verticales: Option<&'a Verticales>,
    ) -> Connu<'a> {
        Connu {
            position: POSITION,
            cap,
            verticales,
            verticales_elargies: None,
            profil: None,
            hauteurs_sequence: &[],
            hauteur_photo: None,
            route,
            case_sol_plat: false,
            sur_un_pont: false,
            reglage: Reglage::default(),
        }
    }

    fn verticales(avant: f64, droite: f64, cap: f64, sigma: f64) -> Verticales {
        Verticales {
            verticale_vraie: verticale_depuis_composantes(avant, droite, cap),
            inclinaison: 0.0,
            vers_cap: 0.0,
            dispersion: 0.1,
            nombre_segments: 80,
            sigma,
            aretes: 12,
            plus_grand_vide: 90.0,
            sigma_tangage: 0.1,
            sigma_roulis: 0.1,
            raison_fragile: None,
        }
    }

    fn composantes_de(pose: &PoseDessus) -> (f64, f64) {
        composantes(pose.verticale_vraie, pose.cap)
    }

    #[test]
    fn sur_une_route_en_deverse_et_en_pente_constantes_la_voisine_a_la_meme_inclinaison() {
        // Cap est : pente de 3 % vers l'avant, dévers de 2 % vers la droite (le sud descend de... monte de 2 % vers le sud)
        let terrain = terrain(|est, nord| 300.0 + 0.03 * est - 0.02 * nord, 90.0);
        let connu = connu(90.0, Some(&terrain.route), None);
        let pose = poser(&connu);
        let route_voisine = terrain.route_en(0.0, 0.0, 90.0);
        let voisine = poser_voisine(&pose, &connu, Some(&route_voisine), POSITION, 90.0);
        assert_eq!(voisine.origine_inclinaison, OrigineInclinaison::Route);
        let (avant, droite) = composantes_de(&voisine);
        assert!((avant - 0.03_f64.atan().to_degrees()).abs() < 1e-9);
        assert!((droite - 0.02_f64.atan().to_degrees()).abs() < 1e-9);
        // Hauteur et son origine : celles de la photo affichée ; sol : le sien
        assert_eq!(voisine.hauteur, pose.hauteur);
        assert_eq!(voisine.origine_hauteur, pose.origine_hauteur);
        assert_eq!(voisine.hauteur_sigma, pose.hauteur_sigma);
        assert!(voisine.niveau_sol.is_some());
    }

    #[test]
    fn sur_une_route_dont_la_pente_change_la_voisine_a_son_propre_niveau_et_sa_propre_pente() {
        // Dos d'âne vers le nord : pente 0 en nord = 0, de plus en plus négative ensuite
        let terrain = terrain(|_, nord| 300.0 - 0.005 * nord * nord, 0.0);
        let connu = connu(0.0, Some(&terrain.route), None);
        let pose = poser(&connu);
        let route_voisine = terrain.route_en(0.0, 8.0, 0.0);
        let voisine = poser_voisine(&pose, &connu, Some(&route_voisine), POSITION, 0.0);
        let (avant, _) = composantes_de(&voisine);
        // Pente de −0,01 × 8 = −8 % à 8 m devant (le lissage garde la pente d'une parabole)
        assert!(
            (avant - (-0.08_f64).atan().to_degrees()).abs() < 0.15,
            "{avant}"
        );
        let (avant_affichee, _) = composantes_de(&pose);
        assert!(avant_affichee.abs() < 0.1);
        // Le sol sous la voisine est plus bas que sous la photo affichée de 0,005 × 64 = 0,32 m
        let ecart = pose.niveau_sol.unwrap() - voisine.niveau_sol.unwrap();
        assert!((ecart - 0.32).abs() < 0.03, "{ecart}");
    }

    #[test]
    fn le_cap_de_la_voisine_oriente_la_route() {
        // Pente de 3 % vers l'est : cap est, l'avant monte ; la voisine au cap nord ne monte pas devant, mais monte à droite
        let terrain = terrain(|est, _| 300.0 + 0.03 * est, 90.0);
        let connu = connu(90.0, Some(&terrain.route), None);
        let pose = poser(&connu);
        let route_voisine = terrain.route_en(0.0, 5.0, 0.0);
        let voisine = poser_voisine(&pose, &connu, Some(&route_voisine), POSITION, 0.0);
        let (avant, droite) = composantes_de(&voisine);
        assert!(avant.abs() < 1e-9);
        assert!((droite - 0.03_f64.atan().to_degrees()).abs() < 1e-9);
    }

    #[test]
    fn le_montage_des_verticales_est_reporte_sur_la_voisine() {
        // Route plane à 2 % de pente, 1 % de dévers au cap nord ; verticales de la photo affichée : la route + (0,4° ; −0,3°)
        let terrain = terrain(|est, nord| 300.0 + 0.02 * nord + 0.01 * est, 0.0);
        let (avant_route, droite_route) =
            (0.02_f64.atan().to_degrees(), 0.01_f64.atan().to_degrees());
        let verticales = verticales(avant_route + 0.4, droite_route - 0.3, 0.0, 0.2);
        let connu = connu(0.0, Some(&terrain.route), Some(&verticales));
        let pose = poser(&connu);
        assert_eq!(pose.origine_inclinaison, OrigineInclinaison::Verticales);
        // Voisine sur une route d'autre pente (cap est) : 3 % vers l'avant, dévers de −2 %
        let route_voisine = PlanRoute {
            pente: 0.03,
            devers: -0.02,
            niveau: 295.0,
        };
        let voisine = poser_voisine(&pose, &connu, Some(&route_voisine), POSITION, 90.0);
        let (avant, droite) = composantes_de(&voisine);
        assert!(
            (avant - (0.03_f64.atan().to_degrees() + 0.4)).abs() < 1e-6,
            "{avant}"
        );
        assert!(
            (droite - ((-0.02_f64).atan().to_degrees() - 0.3)).abs() < 1e-6,
            "{droite}"
        );
        assert_eq!(voisine.niveau_sol, Some(295.0));
        // Incertitude : pas moins que celle de la route, et celle des verticales s'y ajoute
        assert!(voisine.sigma_inclinaison.tangage > SIGMA_ROUTE.tangage);
        assert!(voisine.sigma_inclinaison.roulis > SIGMA_ROUTE.roulis);
        let attendu = SIGMA_ROUTE.roulis.hypot(0.2);
        assert!((voisine.sigma_inclinaison.roulis - attendu).abs() < 1e-12);
    }

    #[test]
    fn avec_un_profil_la_voisine_a_le_meme_profil_et_les_memes_reglettes() {
        let terrain = terrain(|_, nord| 300.0 + 0.02 * nord, 0.0);
        let profil = crate::dessus::profils::Profil {
            id: "p".to_owned(),
            libelle: "p".to_owned(),
            producteur: "p".to_owned(),
            sequences: Vec::new(),
            premier_jour: String::new(),
            fin: String::new(),
            hauteur: 1.9,
            hauteur_sigma: 0.04,
            roulis_droite: -0.5,
            roulis_sigma: 1.0,
            tangage: 0.8,
            tangage_sigma: 0.3,
            contour: String::new(),
        };
        let mut connu = connu(0.0, Some(&terrain.route), None);
        connu.profil = Some(&profil);
        connu.reglage = Reglage {
            tangage: None,
            roulis: 0.25,
        };
        let pose = poser(&connu);
        // Voisine au même endroit : la même pose d'inclinaison que la photo affichée
        let route_voisine = terrain.route_en(0.0, 0.0, 0.0);
        let voisine = poser_voisine(&pose, &connu, Some(&route_voisine), POSITION, 0.0);
        assert_eq!(voisine.sigma_inclinaison, pose.sigma_inclinaison);
        let (avant_v, droite_v) = composantes_de(&voisine);
        let (avant, droite) = composantes_de(&pose);
        assert!((avant_v - avant).abs() < 1e-9 && (droite_v - droite).abs() < 1e-9);
        // Le tangage du profil (+0,8°) est bien dans la voisine : pente de 2 % plus 0,8°
        assert!(
            (avant_v - (0.02_f64.atan().to_degrees() + 0.8)).abs() < 0.01,
            "{avant_v}"
        );
    }

    #[test]
    fn en_sol_plat_la_voisine_garde_tangage_et_roulis_orientes_par_son_cap() {
        let mut connu = connu(90.0, None, None);
        connu.reglage = Reglage {
            tangage: Some(1.0),
            roulis: 0.5,
        };
        let pose = poser(&connu);
        assert!(pose.sol_plat.is_some());
        let voisine = poser_voisine(&pose, &connu, None, POSITION, 0.0);
        let (avant, droite) = composantes_de(&voisine);
        let (avant_affichee, droite_affichee) = composantes_de(&pose);
        assert!((avant - avant_affichee).abs() < 1e-9);
        assert!((droite - droite_affichee).abs() < 1e-9);
        assert_eq!(voisine.niveau_sol, None);
        assert_eq!(voisine.sol_plat, pose.sol_plat);
        assert_eq!(voisine.cap, 0.0);
        assert_eq!(voisine.sigma_inclinaison, pose.sigma_inclinaison);
    }
}
