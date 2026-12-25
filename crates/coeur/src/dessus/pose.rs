// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Pose de la caméra pour la vue du dessus : hauteur et inclinaison retenues, sol plat ou non.
//!
//! Fonctions pures : elles reçoivent ce qui est connu (verticales, plan de la route, profil de campagne, hauteurs
//! vérifiées, cases à cocher), sans réseau. Ordres de choix : `docs/VUE-DU-DESSUS.md` § 3.2 ; site : `docs/BIRDEYE.md`
//! § 4.1 et 4.2. L'inclinaison de la vue diffère de [`crate::calage::Calage::inclinaison`], qui sert aux mesures.

use geo::geodesie::LonLat;
use serde::{Deserialize, Serialize};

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
/// Incertitude de l'inclinaison tirée de la route, tangage de fixation connu : `ROUTE_PITCH_SIGMA` et
/// `ROUTE_ROLL_SIGMA` des mesures du site (`docs/calculs/01-communs.md` § 1.3, rang 6). La vue du site compte 1° sur
/// les deux axes : trop en tangage, d'après les flèches et l'A38 (`docs/VUE-DU-DESSUS.md` § 3ter).
pub const SIGMA_ROUTE: SigmaInclinaison = SigmaInclinaison {
    tangage: 0.5,
    roulis: 1.0,
};
/// Incertitude (degrés) du tangage lu sur les raccords : `RACCORD_PITCH_SIGMA`, `py/web_pose.py:620` (provisoire :
/// flèches de rabattement du 27/11/2026, tangage juste à 0,1 à 0,2°). Étude D4 du 18/12/2026 : écart médian de 0,13° à
/// la lecture de toute la fenêtre, 0,26 à 0,37° à 90 %.
pub const SIGMA_TANGAGE_RACCORDS: f64 = 0.2;
/// Incertitude de l'inclinaison tirée de la route, tangage de fixation inconnu : `GROUND_SIGMA`, `src/dessus.js:57`.
pub const SIGMA_ROUTE_SANS_TANGAGE: SigmaInclinaison = SigmaInclinaison::egale(1.0);
/// Incertitude (degrés) de l'inclinaison sur un tablier supposé plan (sol plat) : `DECK_SIGMA`, `src/dessus.js:66`.
pub const DECK_SIGMA: f64 = 1.5;
/// Incertitude (m) de la hauteur par l'altitude RTK moins le sol, au moins : `RTK_SIGMA`, `src/dessus.js:56`.
pub const RTK_SIGMA: f64 = 0.1;
/// Incertitude (m) de la hauteur supposée : `"height_sigma": 0.3` de `_birdeye_of`, `py/web_pose.py:366` (et 421).
pub const HAUTEUR_SIGMA_SUPPOSEE: f64 = 0.3;
/// Écart (m) du sol au LiDAR HD lissé : `LIDAR_SIGMA`, `src/dessus.js:67`.
pub const LIDAR_SIGMA: f64 = 0.02;
/// Écart (m) du sol à un plan horizontal supposé : `FLAT_SIGMA`, `src/dessus.js:67`.
pub const FLAT_SIGMA: f64 = 0.1;
/// Dévers (m/m) au-delà duquel le plan lu sous le véhicule n'est sans doute pas celui de la route : choix de Visura, au-dessus
/// des dévers lus à Orches et sur la D30 une fois la falaise écartée (7 % au plus, essais du 23/12/2026).
pub const DEVERS_PLAUSIBLE_MAX: f64 = 0.12;
/// Part du dévers prise en roulis : `ROLL_SHARE_DEFAULT`, `src/dessus.js:652` (100 % depuis le 10/12/2026).
pub const PART_DU_DEVERS: f64 = 1.0;
/// Bornes et pas (degrés) des réglettes de tangage et de roulis : `ROLL_PITCH_LIMIT`, `src/dessus.js:652`, et `step` des
/// deux réglettes, `index.html:302` et `:305`.
pub const REGLETTE_MIN: f64 = -3.0;
pub const REGLETTE_MAX: f64 = 3.0;
pub const REGLETTE_PAS: f64 = 0.05;

/// Incertitude de l'inclinaison (écarts-types, degrés) autour des deux axes du véhicule.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SigmaInclinaison {
    pub tangage: f64,
    pub roulis: f64,
}

impl SigmaInclinaison {
    /// La même incertitude sur les deux axes.
    pub const fn egale(sigma: f64) -> Self {
        Self {
            tangage: sigma,
            roulis: sigma,
        }
    }
}

/// D'où vient la hauteur de la caméra.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OrigineInclinaison {
    /// Verticales lues sur la photo.
    Verticales,
    /// Verticales à seuil élargi (jusqu'à ±0,5°), permises pour la vue seulement.
    VerticalesElargies,
    /// Plan de la route sous le véhicule, avec le tangage et le roulis du profil s'il y en a un.
    Route,
    /// Tangage et roulis corrigés d'après les raccords avec les photos voisines ([`crate::dessus::raccords`]).
    Raccords,
    /// Tangage et roulis du profil de campagne seuls (sans LiDAR HD).
    Profil,
    /// Caméra de niveau (sans LiDAR HD ni profil).
    Niveau,
}

/// Pourquoi le sol est supposé plat (plan horizontal à la hauteur de la caméra).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RaisonSolPlat {
    /// Case « Sol plat » cochée.
    Case,
    /// Case « Sur un pont » cochée : le LiDAR décrit le sol sous l'ouvrage, pas le tablier.
    SurUnPont,
    /// Terrain pas entièrement du LiDAR HD (RGE ALTI, point manquant ou lecture impossible).
    TerrainNonLidarHd,
}

/// D'où vient l'écart du sol au terrain utilisé (`PoseDessus::sigma_sol`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OrigineSigmaSol {
    /// Terrain LiDAR HD lissé ([`LIDAR_SIGMA`]).
    LidarHd,
    /// Sol supposé plat, quelle qu'en soit la raison ([`FLAT_SIGMA`]).
    SolPlat,
}

/// Réglettes de la vue du dessus : correction à la main (degrés) ajoutée à l'inclinaison trouvée, d'où qu'elle vienne
/// (verticales, route, raccords…). Convention du site : tangage positif quand l'avant du véhicule est relevé, roulis positif
/// quand il penche à droite. Valeurs bornées à [`REGLETTE_MIN`], [`REGLETTE_MAX`] au moment de s'en servir.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reglage {
    pub tangage: f64,
    pub roulis: f64,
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
    /// Plan de la route sous le véhicule (terrain lu), `None` si le terrain n'est pas entièrement du LiDAR HD ou
    /// pas encore lu.
    pub route: Option<&'a PlanRoute>,
    /// Case « Sol plat ».
    pub case_sol_plat: bool,
    /// Case « Sur un pont ».
    pub sur_un_pont: bool,
}

/// Pose de la caméra pour la vue du dessus.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PoseDessus {
    pub position: LonLat,
    /// Cap du centre de l'image (degrés).
    pub cap: f64,
    /// Hauteur de la caméra au-dessus du sol (m).
    pub hauteur: f64,
    pub origine_hauteur: OrigineHauteur,
    /// Incertitude de la hauteur (m) : celle du profil ; au moins [`RTK_SIGMA`] si elle vient de l'altitude RTK ;
    /// [`HAUTEUR_SIGMA_SUPPOSEE`] si elle est supposée.
    pub hauteur_sigma: f64,
    /// Verticale vraie vue de la caméra `[est, nord, haut]`.
    pub verticale_vraie: Vecteur,
    pub sigma_inclinaison: SigmaInclinaison,
    pub origine_inclinaison: OrigineInclinaison,
    /// `Some(raison)` : sol plat à la hauteur de la caméra, sans maillage de terrain.
    pub sol_plat: Option<RaisonSolPlat>,
    /// Altitude absolue du sol sous la caméra (m), `None` en sol plat.
    pub niveau_sol: Option<f64>,
    /// Écart-type (m) du sol au terrain utilisé, et son origine.
    pub sigma_sol: f64,
    pub origine_sigma_sol: OrigineSigmaSol,
}

impl PoseDessus {
    /// (tangage, roulis) du véhicule en degrés, pour l'affichage : le tangage est positif quand l'avant du véhicule est
    /// relevé, le roulis positif quand il penche à droite (convention des profils et du site, à l'opposé de la composante
    /// `droite` de la verticale vraie : voir `docs/VUE-DU-DESSUS.md` § 3.2).
    pub fn tangage_et_roulis(&self) -> (f64, f64) {
        let (avant, droite) = composantes(self.verticale_vraie, self.cap);
        (avant, -droite)
    }

    /// Pose penchée de plus par les réglettes. L'origine de l'inclinaison reste celle de la pose de départ ; sur un axe
    /// réglé à la main, l'écart-type n'est pas plus petit que celui de la route ([`SIGMA_ROUTE`]).
    pub fn reglee(self, reglage: Reglage) -> Self {
        if reglage == Reglage::default() {
            return self;
        }
        let (tangage, roulis) = self.tangage_et_roulis();
        let borner = |valeur: f64| valeur.clamp(REGLETTE_MIN, REGLETTE_MAX);
        let sigma_regle = |regle: f64, sigma: f64, plancher: f64| {
            if regle == 0.0 {
                sigma
            } else {
                sigma.max(plancher)
            }
        };
        let sigma = self.sigma_inclinaison;
        Self {
            verticale_vraie: verticale_depuis_composantes(
                tangage + borner(reglage.tangage),
                -(roulis + borner(reglage.roulis)),
                self.cap,
            ),
            sigma_inclinaison: SigmaInclinaison {
                tangage: sigma_regle(reglage.tangage, sigma.tangage, SIGMA_ROUTE.tangage),
                roulis: sigma_regle(reglage.roulis, sigma.roulis, SIGMA_ROUTE.roulis),
            },
            ..self
        }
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

/// Hauteur (m) de la caméra au-dessus du sol lu à partir de laquelle le véhicule est sans doute sur un pont : environ 2 m de
/// caméra, plus 3 m pour l'erreur d'altitude d'un GPS sans RTK. Choix de Visura.
const HAUTEUR_SUR_UN_PONT: f64 = 5.0;

/// La caméra, à l'altitude `altitude` (m), est-elle trop haut au-dessus du sol lu, à `niveau` (m), pour une route posée dessus ?
/// Un petit pont ne se voit pas ainsi. Affichage seulement : les mesures ont leur propre détection.
pub fn camera_au_dessus_d_un_pont(altitude: f64, niveau: f64) -> bool {
    altitude - niveau > HAUTEUR_SUR_UN_PONT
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

/// Incertitude de la hauteur (m) selon son origine : celle du profil ; au moins [`RTK_SIGMA`] pour l'altitude RTK moins le
/// sol (`max(height_sigma, RTK_SIGMA)`, `src/dessus.js:1001`) ; [`HAUTEUR_SIGMA_SUPPOSEE`] sinon. Le site donne à une photo
/// vérifiée l'écart entre ses mesures (`spread`, au moins 0,05 m) : il passe sous [`RTK_SIGMA`], qui l'emporte donc.
pub fn sigma_hauteur(origine: OrigineHauteur, profil: Option<&Profil>) -> f64 {
    match (origine, profil) {
        (OrigineHauteur::Profil, Some(profil)) => profil.hauteur_sigma,
        (OrigineHauteur::MedianeSequence | OrigineHauteur::VerifieePhoto, _) => RTK_SIGMA,
        _ => HAUTEUR_SIGMA_SUPPOSEE,
    }
}

/// Verticale vraie pour un plan de route et le profil, comme `groundUp` du site : `avant = atan(pente + tan(tangage))`,
/// `droite = atan(part × dévers − tan(roulis du véhicule))`. Le profil donne la composante `droite` de la verticale vraie,
/// opposée au roulis du véhicule.
pub(crate) fn verticale_de_la_route(
    plan: &PlanRoute,
    profil: Option<&Profil>,
    cap: f64,
) -> Vecteur {
    let (tangage, roulis) = profil.map_or((0.0, 0.0), |p| (p.tangage, -p.roulis_droite));
    let (tangage, roulis) = (tangage.to_radians().tan(), roulis.to_radians().tan());
    let avant = (plan.pente + tangage).atan().to_degrees();
    let droite = (PART_DU_DEVERS * plan.devers - roulis).atan().to_degrees();
    verticale_depuis_composantes(avant, droite, cap)
}

/// Roulis dû au dévers sous la caméra (degrés, convention du véhicule : négatif quand la route monte vers la droite et
/// que le véhicule penche à gauche) : `−atan(part × dévers)`, la ligne « Part du dévers » de l'onglet (`showShare`,
/// `src/dessus.js`). `None` sans LiDAR HD : sol supposé plat, ou plan de la route pas lu.
pub fn part_du_devers(route: Option<&PlanRoute>, sol_plat: Option<RaisonSolPlat>) -> Option<f64> {
    let plan = route.filter(|_| sol_plat.is_none())?;
    Some(-(PART_DU_DEVERS * plan.devers).atan().to_degrees())
}

/// Incertitude de l'inclinaison tirée de la route : [`SIGMA_ROUTE`] quand le tangage de fixation de la caméra est connu
/// (profil), sinon [`SIGMA_ROUTE_SANS_TANGAGE`]. Dévers invraisemblable : il est peut-être faux en entier, et le roulis est
/// donc incertain de tout ce dévers.
fn sigma_de_la_route(plan: &PlanRoute, profil: Option<&Profil>) -> SigmaInclinaison {
    let sigma = if profil.is_some() {
        SIGMA_ROUTE
    } else {
        SIGMA_ROUTE_SANS_TANGAGE
    };
    match devers_invraisemblable(plan) {
        Some(devers) => SigmaInclinaison {
            roulis: sigma.roulis.max(devers.abs().atan().to_degrees()),
            ..sigma
        },
        None => sigma,
    }
}

/// Dévers lu sous le véhicule (m/m), s'il dépasse [`DEVERS_PLAUSIBLE_MAX`].
pub fn devers_invraisemblable(plan: &PlanRoute) -> Option<f64> {
    (plan.devers.abs() > DEVERS_PLAUSIBLE_MAX).then_some(plan.devers)
}

/// Inclinaison de la caméra : (verticale vraie, incertitude, origine). Dans l'ordre : verticales acceptées,
/// verticales élargies, route (plan sous le véhicule, hors sol plat) avec le profil, sinon le profil seul, sinon la
/// caméra de niveau. Sur un tablier plan (case ou pont), incertitude [`DECK_SIGMA`], avec celle du tangage du profil
/// (`pitchDefaultSigma` et `layerOf`, `src/dessus.js:983`) ; sans LiDAR HD, [`NON_CALEE`] au moins (rang 6, `py/web_pose.py:689`). Le virage s'ajoute à la mesure.
pub fn choisir_inclinaison(
    connu: &Connu,
    sol_plat: Option<RaisonSolPlat>,
) -> (Vecteur, SigmaInclinaison, OrigineInclinaison) {
    if let Some(v) = connu.verticales {
        return (
            v.verticale_vraie,
            SigmaInclinaison::egale(v.sigma),
            OrigineInclinaison::Verticales,
        );
    }
    if let Some(v) = connu.verticales_elargies {
        return (
            unitaire(v.verticale_vraie),
            SigmaInclinaison::egale(v.sigma),
            OrigineInclinaison::VerticalesElargies,
        );
    }
    let profil = connu.profil;
    if let (None, Some(route)) = (sol_plat, connu.route) {
        return (
            verticale_de_la_route(route, profil, connu.cap),
            sigma_de_la_route(route, profil),
            OrigineInclinaison::Route,
        );
    }
    let plan_horizontal = PlanRoute {
        pente: 0.0,
        devers: 0.0,
        niveau: 0.0,
    };
    let verticale = verticale_de_la_route(&plan_horizontal, profil, connu.cap);
    let sigma = match sol_plat {
        Some(RaisonSolPlat::Case | RaisonSolPlat::SurUnPont) => SigmaInclinaison {
            tangage: DECK_SIGMA.hypot(profil.map_or(0.0, |p| p.tangage_sigma)),
            roulis: DECK_SIGMA,
        },
        _ => SigmaInclinaison::egale(profil.map_or(NON_CALEE, |p| {
            NON_CALEE.max(p.roulis_sigma).max(p.tangage_sigma)
        })),
    };
    let origine = if profil.is_some() {
        OrigineInclinaison::Profil
    } else {
        OrigineInclinaison::Niveau
    };
    (verticale, sigma, origine)
}

/// Pose de la caméra d'après ce qui est connu.
pub fn poser(connu: &Connu) -> PoseDessus {
    let (hauteur, origine_hauteur) =
        choisir_hauteur(connu.profil, connu.hauteurs_sequence, connu.hauteur_photo);
    let sol_plat = raison_sol_plat(connu.case_sol_plat, connu.sur_un_pont, connu.route);
    let (verticale_vraie, sigma_inclinaison, origine_inclinaison) =
        choisir_inclinaison(connu, sol_plat);
    let (sigma_sol, origine_sigma_sol) = match sol_plat {
        None => (LIDAR_SIGMA, OrigineSigmaSol::LidarHd),
        Some(_) => (FLAT_SIGMA, OrigineSigmaSol::SolPlat),
    };
    PoseDessus {
        position: connu.position,
        cap: connu.cap,
        hauteur,
        origine_hauteur,
        hauteur_sigma: sigma_hauteur(origine_hauteur, connu.profil),
        verticale_vraie,
        sigma_inclinaison,
        origine_inclinaison,
        sol_plat,
        niveau_sol: connu
            .route
            .filter(|_| sol_plat.is_none())
            .map(|route| route.niveau),
        sigma_sol,
        origine_sigma_sol,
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
        assert_eq!(
            poser(&complet).sigma_inclinaison,
            SigmaInclinaison::egale(0.12)
        );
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
        assert_eq!(pose.sigma_inclinaison, SigmaInclinaison::egale(NON_CALEE));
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
        // Tangage de fixation connu par le profil : plus sûr que le roulis
        assert_eq!(pose.sigma_inclinaison, SIGMA_ROUTE);
        // Sans profil : 1° sur les deux axes
        let sans_profil = poser(&Connu {
            route: Some(&route),
            ..connu()
        });
        assert_eq!(sans_profil.sigma_inclinaison, SIGMA_ROUTE_SANS_TANGAGE);
    }

    #[test]
    fn un_devers_invraisemblable_rend_le_roulis_incertain_de_tout_ce_devers() {
        let sigma = |devers: f64| {
            let route = PlanRoute {
                pente: 0.0,
                devers,
                niveau: 300.0,
            };
            let pose = poser(&Connu {
                route: Some(&route),
                profil: Some(&crate::dessus::profils::profils()[0]),
                ..connu()
            });
            pose.sigma_inclinaison
        };
        // 40 % : le dévers lu au pied de la falaise d'Orches, annoncé à 1° près
        for devers in [0.4_f64, -0.4] {
            assert!((sigma(devers).roulis - 0.4_f64.atan().to_degrees()).abs() < 1e-9);
            assert_eq!(sigma(devers).tangage, SIGMA_ROUTE.tangage);
        }
        assert_eq!(sigma(0.07), SIGMA_ROUTE);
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

    fn route_plane() -> PlanRoute {
        PlanRoute {
            pente: 0.0,
            devers: 0.0,
            niveau: 300.0,
        }
    }

    #[test]
    fn les_reglettes_s_ajoutent_a_l_inclinaison_d_ou_qu_elle_vienne() {
        let (route, v) = (route_plane(), verticales(0.4, 0.3, 90.0, 0.2));
        let de_la_route = poser(&Connu {
            route: Some(&route),
            ..connu()
        });
        let des_verticales = poser(&Connu {
            verticales: Some(&v),
            ..connu()
        });
        let des_raccords = PoseDessus {
            origine_inclinaison: OrigineInclinaison::Raccords,
            ..des_verticales
        };
        let reglage = Reglage {
            tangage: -1.25,
            roulis: 0.5,
        };
        for pose in [de_la_route, des_verticales, des_raccords] {
            let (tangage, roulis) = pose.tangage_et_roulis();
            let reglee = pose.reglee(reglage);
            let (tangage_regle, roulis_regle) = reglee.tangage_et_roulis();
            assert!(
                (tangage_regle - (tangage - 1.25)).abs() < 1e-9,
                "{tangage_regle}"
            );
            assert!(
                (roulis_regle - (roulis + 0.5)).abs() < 1e-9,
                "{roulis_regle}"
            );
            assert_eq!(reglee.origine_inclinaison, pose.origine_inclinaison);
            assert_eq!(pose.reglee(Reglage::default()), pose, "sans réglage");
        }
    }

    #[test]
    fn un_axe_regle_a_la_main_n_est_pas_plus_sur_que_la_route() {
        let pose = PoseDessus {
            sigma_inclinaison: SigmaInclinaison {
                tangage: SIGMA_TANGAGE_RACCORDS,
                roulis: 2.0,
            },
            ..poser(&connu())
        };
        let sigma = |tangage, roulis| pose.reglee(Reglage { tangage, roulis }).sigma_inclinaison;
        assert_eq!(
            sigma(0.0, 0.5).tangage,
            SIGMA_TANGAGE_RACCORDS,
            "axe non réglé"
        );
        assert_eq!(sigma(0.5, 0.5).tangage, SIGMA_ROUTE.tangage);
        assert_eq!(sigma(0.5, 0.5).roulis, 2.0, "jamais resserré");
    }

    #[test]
    fn les_reglettes_sont_bornees() {
        let pose = poser(&connu()).reglee(Reglage {
            tangage: 10.0,
            roulis: -10.0,
        });
        let (tangage, roulis) = pose.tangage_et_roulis();
        assert!((tangage - REGLETTE_MAX).abs() < 1e-9, "{tangage}");
        assert!((roulis - REGLETTE_MIN).abs() < 1e-9, "{roulis}");
    }

    #[test]
    fn la_part_du_devers_suit_la_convention_du_vehicule() {
        // La route monte de 2 % vers la droite : le véhicule penche à gauche, roulis négatif
        let route = PlanRoute {
            devers: 0.02,
            ..route_plane()
        };
        let part = part_du_devers(Some(&route), None).unwrap();
        assert!(
            (part + 0.02_f64.atan().to_degrees()).abs() < 1e-12,
            "{part}"
        );
        // Sans LiDAR HD : pas de part
        assert_eq!(part_du_devers(None, None), None);
        assert_eq!(
            part_du_devers(Some(&route), Some(RaisonSolPlat::Case)),
            None
        );
    }

    #[test]
    fn les_incertitudes_de_hauteur_et_de_sol_suivent_leur_origine() {
        let p = profil(1.9, 0.0, 0.0);
        let route = route_plane();
        let avec_profil = poser(&Connu {
            profil: Some(&p),
            route: Some(&route),
            ..connu()
        });
        assert_eq!(avec_profil.hauteur_sigma, 0.04);
        assert_eq!(avec_profil.sigma_sol, LIDAR_SIGMA);
        assert_eq!(avec_profil.origine_sigma_sol, OrigineSigmaSol::LidarHd);
        // RTK : au moins RTK_SIGMA, même si le profil serait plus précis
        let rtk = poser(&Connu {
            hauteur_photo: Some(2.1),
            ..connu()
        });
        assert_eq!(rtk.hauteur_sigma, RTK_SIGMA);
        let supposee = poser(&connu());
        assert_eq!(supposee.hauteur_sigma, HAUTEUR_SIGMA_SUPPOSEE);
        // Sol plat : écart du sol de FLAT_SIGMA, incertitude du tablier DECK_SIGMA sans verticales
        let plat = poser(&Connu {
            sur_un_pont: true,
            route: Some(&route),
            ..connu()
        });
        assert_eq!(plat.sigma_sol, FLAT_SIGMA);
        assert_eq!(plat.origine_sigma_sol, OrigineSigmaSol::SolPlat);
        assert_eq!(plat.sigma_inclinaison, SigmaInclinaison::egale(DECK_SIGMA));
        // Terrain pas en LiDAR HD : NON_CALEE
        assert_eq!(
            poser(&connu()).sigma_inclinaison,
            SigmaInclinaison::egale(NON_CALEE)
        );
    }

    #[test]
    fn une_camera_bien_au_dessus_du_sol_lu_est_sur_un_pont() {
        // Caméra à 2 m de la route : une erreur d'altitude de 2 m ne fait pas un pont, une vallée 8 m plus bas si
        assert!(!camera_au_dessus_d_un_pont(302.0, 300.0));
        assert!(!camera_au_dessus_d_un_pont(304.0, 300.0));
        assert!(!camera_au_dessus_d_un_pont(299.0, 300.0));
        assert!(camera_au_dessus_d_un_pont(310.0, 300.0));
    }
}
