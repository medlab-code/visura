// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Pose de la caméra pour la vue du dessus : hauteur et inclinaison retenues, sol plat ou non.
//!
//! Fonctions pures : elles reçoivent ce qui est connu (verticales, plan de la route, profil de campagne, hauteurs
//! vérifiées, cases à cocher), sans réseau. Ordres de choix : `docs/VUE-DU-DESSUS.md` § 3.2 ; site : `docs/BIRDEYE.md`
//! § 4.1 et 4.2. L'inclinaison de la vue diffère de [`crate::calage::Calage::inclinaison`], qui sert aux mesures.

use geo::geodesie::LonLat;

use crate::au_sol::HAUTEUR_CAMERA_SUPPOSEE;
use crate::calage::NON_CALEE;
use crate::dessus::profils::Profil;
use crate::dessus::terrain::PlanRoute;
use crate::inclinaison::{composantes, unitaire, verticale_depuis_composantes};
use crate::points::Vecteur;
use crate::verticales::Verticales;

/// Nombre de photos de la séquence à partir duquel la médiane de leurs hauteurs vérifiées est retenue (`camera_of`,
/// `BIRDEYE.md` § 4.2).
pub const PHOTOS_MIN_MEDIANE: usize = 3;
/// Incertitude (degrés) du roulis d'une route sans profil de campagne : `ROLL_SIGMA_DEFAULT`, `py/web_profils.py:32`.
pub const ROULIS_SIGMA_SANS_PROFIL: f64 = 1.0;

/// D'où vient la hauteur de la caméra.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrigineHauteur {
    /// Profil de campagne.
    Profil,
    /// Médiane des hauteurs vérifiées de la séquence.
    MedianeSequence,
    /// Hauteur vérifiée de la photo (altitude RTK moins sol).
    VerifieePhoto,
    /// Hauteur supposée ([`HAUTEUR_CAMERA_SUPPOSEE`]).
    Supposee,
}

/// D'où vient l'inclinaison de la caméra.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrigineInclinaison {
    /// Verticales lues sur la photo.
    Verticales,
    /// Verticales à seuil élargi (jusqu'à ±0,5°), permises pour la vue seulement.
    VerticalesElargies,
    /// Plan de la route sous le véhicule, avec le tangage et le roulis du profil s'il y en a un.
    Route,
    /// Tangage et roulis du profil de campagne seuls (sans LiDAR HD).
    Profil,
    /// Caméra de niveau (sans LiDAR HD ni profil).
    Niveau,
}

/// Pourquoi le sol est supposé plat (plan horizontal à la hauteur de la caméra).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RaisonSolPlat {
    /// Case « Sol plat » cochée.
    Case,
    /// Case « Sur un pont » cochée : le LiDAR décrit le sol sous l'ouvrage, pas le tablier.
    SurUnPont,
    /// Terrain pas entièrement du LiDAR HD (RGE ALTI, point manquant ou lecture impossible).
    TerrainNonLidarHd,
}

/// Ce qui est connu de la photo pour poser la caméra.
#[derive(Clone, Copy, Debug)]
pub struct Connu<'a> {
    pub position: LonLat,
    /// Cap du centre de l'image (degrés).
    pub cap: f64,
    /// Verticales acceptées pour les mesures.
    pub verticales: Option<&'a Verticales>,
    /// Verticales à seuil élargi.
    pub verticales_elargies: Option<&'a Verticales>,
    pub profil: Option<&'a Profil>,
    /// Hauteurs vérifiées des photos déjà préparées de la séquence (m).
    pub hauteurs_sequence: &'a [f64],
    /// Hauteur vérifiée de la photo (m).
    pub hauteur_photo: Option<f64>,
    /// Plan de la route sous le véhicule (terrain lissé), `None` si le terrain n'est pas entièrement du LiDAR HD ou
    /// pas encore lu.
    pub route: Option<&'a PlanRoute>,
    /// Case « Sol plat ».
    pub case_sol_plat: bool,
    /// Case « Sur un pont ».
    pub sur_un_pont: bool,
}

/// Pose de la caméra pour la vue du dessus.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PoseDessus {
    pub position: LonLat,
    /// Cap du centre de l'image (degrés).
    pub cap: f64,
    /// Hauteur de la caméra au-dessus du sol (m).
    pub hauteur: f64,
    pub origine_hauteur: OrigineHauteur,
    /// Verticale vraie vue de la caméra `[est, nord, haut]`.
    pub verticale_vraie: Vecteur,
    /// Incertitude de l'inclinaison (degrés).
    pub incertitude: f64,
    pub origine_inclinaison: OrigineInclinaison,
    /// `Some(raison)` : sol plat à la hauteur de la caméra, sans maillage de terrain.
    pub sol_plat: Option<RaisonSolPlat>,
    /// Altitude absolue du sol sous la caméra (m), `None` en sol plat.
    pub niveau_sol: Option<f64>,
}

impl PoseDessus {
    /// (tangage, roulis) du véhicule en degrés, pour l'affichage : le tangage est positif quand l'avant du véhicule est
    /// relevé, le roulis positif quand il penche à droite (convention des profils et du site, à l'opposé de la composante
    /// `droite` de la verticale vraie : voir `docs/VUE-DU-DESSUS.md` § 3.2).
    pub fn tangage_et_roulis(&self) -> (f64, f64) {
        let (avant, droite) = composantes(self.verticale_vraie, self.cap);
        (avant, -droite)
    }
}

/// Médiane d'une liste non vide (moyenne des deux valeurs du milieu si le nombre est pair).
fn mediane(valeurs: &[f64]) -> f64 {
    let mut triees = valeurs.to_vec();
    triees.sort_by(f64::total_cmp);
    let milieu = triees.len() / 2;
    if triees.len() % 2 == 1 {
        triees[milieu]
    } else {
        (triees[milieu - 1] + triees[milieu]) / 2.0
    }
}

/// Hauteur de la caméra et son origine : profil de campagne, puis médiane des hauteurs vérifiées de la séquence (dès
/// [`PHOTOS_MIN_MEDIANE`] photos), puis hauteur vérifiée de la photo, puis hauteur supposée. L'écart RTK − sol n'est
/// qu'une borne (dérive de ±10 à 15 cm dans la journée) : il ne passe jamais devant le profil.
pub fn choisir_hauteur(
    profil: Option<&Profil>,
    hauteurs_sequence: &[f64],
    hauteur_photo: Option<f64>,
) -> (f64, OrigineHauteur) {
    if let Some(profil) = profil {
        return (profil.hauteur, OrigineHauteur::Profil);
    }
    if hauteurs_sequence.len() >= PHOTOS_MIN_MEDIANE {
        return (mediane(hauteurs_sequence), OrigineHauteur::MedianeSequence);
    }
    match hauteur_photo {
        Some(hauteur) => (hauteur, OrigineHauteur::VerifieePhoto),
        None => (HAUTEUR_CAMERA_SUPPOSEE, OrigineHauteur::Supposee),
    }
}

/// Raison de supposer le sol plat, s'il y en a une : la case, puis le pont, puis un terrain qui n'est pas entièrement du
/// LiDAR HD (`route` absent).
pub fn raison_sol_plat(
    case_sol_plat: bool,
    sur_un_pont: bool,
    route: Option<&PlanRoute>,
) -> Option<RaisonSolPlat> {
    if case_sol_plat {
        Some(RaisonSolPlat::Case)
    } else if sur_un_pont {
        Some(RaisonSolPlat::SurUnPont)
    } else if route.is_none() {
        Some(RaisonSolPlat::TerrainNonLidarHd)
    } else {
        None
    }
}

/// Verticale vraie et incertitude (degrés) pour des composantes (avant, droite) en tangentes : `avant = atan(pente +
/// tan(tangage))`, `droite = atan(dévers + tan(roulis))`, comme `groundUp` du site. Le tangage et le roulis du profil
/// s'ajoutent aux pentes sous forme de tangentes ; le roulis est déjà la composante `droite` du cœur.
fn verticale_de_la_route(route: &PlanRoute, profil: Option<&Profil>, cap: f64) -> Vecteur {
    let (tangage, roulis) = profil.map_or((0.0, 0.0), |p| (p.tangage, p.roulis_droite));
    let avant = (route.pente + tangage.to_radians().tan())
        .atan()
        .to_degrees();
    let droite = (route.devers + roulis.to_radians().tan())
        .atan()
        .to_degrees();
    verticale_depuis_composantes(avant, droite, cap)
}

/// Incertitude de l'inclinaison par la route : [`NON_CALEE`] combinée en quadrature à celle du profil (la plus grande
/// de son roulis et de son tangage), ou à [`ROULIS_SIGMA_SANS_PROFIL`] sans profil.
fn incertitude_de_la_route(profil: Option<&Profil>) -> f64 {
    let du_profil = profil.map_or(ROULIS_SIGMA_SANS_PROFIL, |p| {
        p.roulis_sigma.max(p.tangage_sigma)
    });
    NON_CALEE.hypot(du_profil)
}

/// Inclinaison de la caméra : (verticale vraie, incertitude en degrés, origine). Dans l'ordre : verticales acceptées,
/// verticales élargies, route (plan sous le véhicule, hors sol plat) avec le profil, sinon le profil seul, sinon la
/// caméra de niveau (incertitude [`NON_CALEE`]).
pub fn choisir_inclinaison(
    connu: &Connu,
    sol_plat: Option<RaisonSolPlat>,
) -> (Vecteur, f64, OrigineInclinaison) {
    if let Some(v) = connu.verticales {
        return (v.verticale_vraie, v.sigma, OrigineInclinaison::Verticales);
    }
    if let Some(v) = connu.verticales_elargies {
        return (
            unitaire(v.verticale_vraie),
            v.sigma,
            OrigineInclinaison::VerticalesElargies,
        );
    }
    if let (None, Some(route)) = (sol_plat, connu.route) {
        return (
            verticale_de_la_route(route, connu.profil, connu.cap),
            incertitude_de_la_route(connu.profil),
            OrigineInclinaison::Route,
        );
    }
    match connu.profil {
        Some(profil) => (
            verticale_de_la_route(
                &PlanRoute {
                    pente: 0.0,
                    devers: 0.0,
                    niveau: 0.0,
                },
                Some(profil),
                connu.cap,
            ),
            NON_CALEE.max(profil.roulis_sigma).max(profil.tangage_sigma),
            OrigineInclinaison::Profil,
        ),
        None => ([0.0, 0.0, 1.0], NON_CALEE, OrigineInclinaison::Niveau),
    }
}

/// Pose de la caméra d'après ce qui est connu.
pub fn poser(connu: &Connu) -> PoseDessus {
    let (hauteur, origine_hauteur) =
        choisir_hauteur(connu.profil, connu.hauteurs_sequence, connu.hauteur_photo);
    let sol_plat = raison_sol_plat(connu.case_sol_plat, connu.sur_un_pont, connu.route);
    let (verticale_vraie, incertitude, origine_inclinaison) = choisir_inclinaison(connu, sol_plat);
    PoseDessus {
        position: connu.position,
        cap: connu.cap,
        hauteur,
        origine_hauteur,
        verticale_vraie,
        incertitude,
        origine_inclinaison,
        sol_plat,
        niveau_sol: connu
            .route
            .filter(|_| sol_plat.is_none())
            .map(|route| route.niveau),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inclinaison::composantes;

    const POSITION: LonLat = LonLat {
        lon: 5.0,
        lat: 47.0,
    };

    fn profil(hauteur: f64, roulis_droite: f64, tangage: f64) -> Profil {
        Profil {
            id: "essai".to_owned(),
            libelle: "essai".to_owned(),
            producteur: "p".to_owned(),
            sequences: Vec::new(),
            premier_jour: "2025-01-01".to_owned(),
            fin: "2026-01-01".to_owned(),
            hauteur,
            hauteur_sigma: 0.04,
            roulis_droite,
            roulis_sigma: 1.0,
            tangage,
            tangage_sigma: 0.3,
            contour: String::new(),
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

    fn connu<'a>() -> Connu<'a> {
        Connu {
            position: POSITION,
            cap: 90.0,
            verticales: None,
            verticales_elargies: None,
            profil: None,
            hauteurs_sequence: &[],
            hauteur_photo: None,
            route: None,
            case_sol_plat: false,
            sur_un_pont: false,
        }
    }

    #[test]
    fn la_hauteur_suit_son_ordre() {
        let p = profil(1.9, 0.0, 0.0);
        let sequence = [2.1, 2.3, 2.2];
        assert_eq!(
            choisir_hauteur(Some(&p), &sequence, Some(2.5)),
            (1.9, OrigineHauteur::Profil)
        );
        assert_eq!(
            choisir_hauteur(None, &sequence, Some(2.5)),
            (2.2, OrigineHauteur::MedianeSequence)
        );
        // Moins de 3 photos : la hauteur vérifiée de la photo
        assert_eq!(
            choisir_hauteur(None, &[2.1, 2.3], Some(2.5)),
            (2.5, OrigineHauteur::VerifieePhoto)
        );
        assert_eq!(
            choisir_hauteur(None, &[], None),
            (2.0, OrigineHauteur::Supposee)
        );
    }

    #[test]
    fn la_mediane_d_un_nombre_pair_est_la_moyenne_du_milieu() {
        assert_eq!(mediane(&[3.0, 1.0, 2.0, 10.0]), 2.5);
    }

    #[test]
    fn l_inclinaison_suit_son_ordre() {
        let route = PlanRoute {
            pente: 0.02,
            devers: 0.01,
            niveau: 300.0,
        };
        let p = profil(1.9, 0.0, 0.0);
        let v = verticales(1.0, 0.5, 90.0, 0.12);
        let large = verticales(2.0, 0.0, 90.0, 0.4);
        let complet = Connu {
            verticales: Some(&v),
            verticales_elargies: Some(&large),
            profil: Some(&p),
            route: Some(&route),
            ..connu()
        };
        let origine = |c: &Connu| poser(c).origine_inclinaison;
        assert_eq!(origine(&complet), OrigineInclinaison::Verticales);
        assert_eq!(poser(&complet).incertitude, 0.12);
        let sans_verticales = Connu {
            verticales: None,
            ..complet
        };
        assert_eq!(
            origine(&sans_verticales),
            OrigineInclinaison::VerticalesElargies
        );
        let sans_elargies = Connu {
            verticales_elargies: None,
            ..sans_verticales
        };
        assert_eq!(origine(&sans_elargies), OrigineInclinaison::Route);
        // Sans LiDAR HD : le profil seul, puis le niveau
        let sans_route = Connu {
            route: None,
            ..sans_elargies
        };
        assert_eq!(origine(&sans_route), OrigineInclinaison::Profil);
        let niveau = Connu {
            profil: None,
            ..sans_route
        };
        let pose = poser(&niveau);
        assert_eq!(pose.origine_inclinaison, OrigineInclinaison::Niveau);
        assert_eq!(pose.verticale_vraie, [0.0, 0.0, 1.0]);
        assert_eq!(pose.incertitude, NON_CALEE);
    }

    #[test]
    fn une_route_qui_monte_vers_la_droite_penche_la_verticale_a_droite() {
        // Cap est : la droite est le sud ; le sol monte vers le sud de 2 %
        let route = PlanRoute {
            pente: 0.0,
            devers: 0.02,
            niveau: 300.0,
        };
        let pose = poser(&Connu {
            route: Some(&route),
            ..connu()
        });
        let (avant, droite) = composantes(pose.verticale_vraie, 90.0);
        assert!(avant.abs() < 1e-9);
        assert!((droite - 0.02_f64.atan().to_degrees()).abs() < 1e-9);
        // Elle monte devant : la verticale penche vers l'avant
        let route = PlanRoute {
            pente: 0.03,
            devers: 0.0,
            niveau: 300.0,
        };
        let (avant, _) = composantes(
            poser(&Connu {
                route: Some(&route),
                ..connu()
            })
            .verticale_vraie,
            90.0,
        );
        assert!((avant - 0.03_f64.atan().to_degrees()).abs() < 1e-9);
    }

    #[test]
    fn le_tangage_et_le_roulis_du_profil_s_ajoutent_a_la_route() {
        // Profil à +1° de roulis du véhicule (penché à droite) : −1° en composante « droite »
        let profil_lu = &crate::dessus::profils::profils()[0];
        assert_eq!(profil_lu.roulis_droite, -1.0);
        let route = PlanRoute {
            pente: 0.0,
            devers: 0.0,
            niveau: 300.0,
        };
        let pose = poser(&Connu {
            route: Some(&route),
            profil: Some(profil_lu),
            ..connu()
        });
        let (avant, droite) = composantes(pose.verticale_vraie, 90.0);
        assert!((avant - profil_lu.tangage).abs() < 1e-9);
        assert!((droite + 1.0).abs() < 1e-9);
        // Incertitude : NON_CALEE en quadrature avec celle du profil
        assert!((pose.incertitude - NON_CALEE.hypot(1.0)).abs() < 1e-12);
    }

    #[test]
    fn le_sol_plat_et_sa_raison() {
        let route = PlanRoute {
            pente: 0.02,
            devers: 0.0,
            niveau: 300.0,
        };
        assert_eq!(raison_sol_plat(false, false, Some(&route)), None);
        assert_eq!(
            raison_sol_plat(true, true, Some(&route)),
            Some(RaisonSolPlat::Case)
        );
        assert_eq!(
            raison_sol_plat(false, true, Some(&route)),
            Some(RaisonSolPlat::SurUnPont)
        );
        assert_eq!(
            raison_sol_plat(false, false, None),
            Some(RaisonSolPlat::TerrainNonLidarHd)
        );
        // En sol plat, la route ne donne ni inclinaison ni niveau
        let pose = poser(&Connu {
            route: Some(&route),
            sur_un_pont: true,
            ..connu()
        });
        assert_eq!(pose.sol_plat, Some(RaisonSolPlat::SurUnPont));
        assert_eq!(pose.origine_inclinaison, OrigineInclinaison::Niveau);
        assert_eq!(pose.niveau_sol, None);
        let pose = poser(&Connu {
            route: Some(&route),
            ..connu()
        });
        assert_eq!(pose.niveau_sol, Some(300.0));
    }

    #[test]
    fn le_tangage_et_le_roulis_affiches_suivent_la_convention_du_vehicule() {
        // Route qui monte devant (+2°) et vers la droite (+1°) : l'avant est relevé, le véhicule penche à gauche
        let route = PlanRoute {
            pente: 2.0_f64.to_radians().tan(),
            devers: 1.0_f64.to_radians().tan(),
            niveau: 0.0,
        };
        let connu = Connu {
            route: Some(&route),
            ..connu()
        };
        let (tangage, roulis) = poser(&connu).tangage_et_roulis();
        assert!((tangage - 2.0).abs() < 1e-9, "{tangage}");
        assert!((roulis + 1.0).abs() < 1e-9, "{roulis}");
        // Sans rien : de niveau
        assert_eq!(
            poser(&Connu {
                route: None,
                ..connu
            })
            .tangage_et_roulis(),
            (0.0, 0.0)
        );
    }
}
