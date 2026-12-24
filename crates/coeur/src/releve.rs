// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Relevé d'un objet : contrôle des visées par l'altitude du point vu, et pose depuis une seule photo.
//!
//! Des visées qui se croisent en plan peuvent porter sur deux objets différents (une tête de panneau et le pied d'un
//! autre, par exemple) : les altitudes vues au point ne concordent alors pas. Un objet au sol vu d'une seule photo se
//! place quand même, en supposant le sol plat : l'inclinaison de la visée donne sa distance.

use std::fmt;

use geo::geodesie::LonLat;

use crate::repere::{decaler, vers_local};
use crate::triangulation::{
    ERREUR_ALTITUDE, ERREUR_INCLINAISON_NON_CALEE, ERREUR_PENTE_SOL, ERREUR_POINTE, ERREUR_SOL,
    Visee, erreur_de_cap, precision_gps,
};

/// Nombre d'erreurs probables au-delà duquel un écart d'altitude est suspect (valeur de départ, à ajuster à l'essai).
const ECART_SUSPECT: f64 = 3.0;
/// Inclinaison (degrés) au-dessus de laquelle la visée est trop près de l'horizon pour donner une distance (valeur de
/// départ, à ajuster à l'essai).
pub const INCLINAISON_MIN: f64 = -2.0;

/// Écart entre les altitudes du point vu depuis deux photos.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EcartAltitude {
    /// Écart des altitudes (m).
    pub valeur: f64,
    /// Écart explicable par les erreurs de ces deux visées (m).
    pub tolerance: f64,
}

impl EcartAltitude {
    /// Vrai si l'écart fait penser à deux objets différents.
    pub fn suspect(&self) -> bool {
        self.rapport() > 1.0
    }

    /// Écart rapporté à ce que les erreurs expliquent.
    fn rapport(&self) -> f64 {
        self.valeur / self.tolerance
    }
}

/// Altitude du point vu par une visée et son erreur probable (m).
#[derive(Clone, Copy)]
struct AltitudeVue {
    altitude: f64,
    erreur: f64,
}

/// Écart le moins explicable entre les altitudes du point situé à `position`, d'après les visées qui ont une altitude et une inclinaison ; `None`
/// s'il y en a moins de deux. `incertitude_relative` : celle de la position par rapport aux photos (m).
pub fn ecart_d_altitude(
    visees: &[Visee],
    position: LonLat,
    incertitude_relative: Option<f64>,
) -> Option<EcartAltitude> {
    let incertitude = incertitude_relative.unwrap_or(0.0);
    let vues: Vec<AltitudeVue> = visees
        .iter()
        .filter_map(|visee| altitude_vue(visee, position, incertitude))
        .collect();
    vues.iter()
        .enumerate()
        .flat_map(|(i, a)| vues[i + 1..].iter().map(move |b| ecart_entre(a, b)))
        .max_by(|a, b| a.rapport().total_cmp(&b.rapport()))
}

fn altitude_vue(visee: &Visee, position: LonLat, incertitude: f64) -> Option<AltitudeVue> {
    let vers_le_point = vers_local(position, visee.position);
    let distance = vers_le_point.est.hypot(vers_le_point.nord);
    let inclinaison = visee.inclinaison?;
    let pente = inclinaison.to_radians().tan();
    Some(AltitudeVue {
        altitude: visee.altitude? + distance * pente,
        erreur: erreur_de_denivele(visee, inclinaison, distance)
            .hypot(ERREUR_ALTITUDE)
            .hypot(pente * incertitude),
    })
}

fn ecart_entre(a: &AltitudeVue, b: &AltitudeVue) -> EcartAltitude {
    EcartAltitude {
        valeur: (a.altitude - b.altitude).abs(),
        tolerance: ECART_SUSPECT * a.erreur.hypot(b.erreur),
    }
}

/// Erreur (m) sur le dénivelé entre la caméra et un point à `distance` m, due à l'inclinaison (degrés) de la visée et au
/// pointé du clic.
fn erreur_de_denivele(visee: &Visee, inclinaison: f64, distance: f64) -> f64 {
    let erreur_angulaire = visee
        .erreur_inclinaison
        .unwrap_or(ERREUR_INCLINAISON_NON_CALEE)
        .hypot(ERREUR_POINTE)
        .to_radians();
    let pente = inclinaison.to_radians().tan();
    distance * (1.0 + pente * pente) * erreur_angulaire
}

/// Objet posé au sol depuis une seule photo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PoseAuSol {
    pub position: LonLat,
    /// Distance horizontale de la photo à l'objet (m).
    pub distance: f64,
    /// Rayon d'incertitude de la position (m), GPS compris.
    pub incertitude: f64,
}

/// Visée qui ne permet pas de poser l'objet (le message est destiné à l'utilisateur).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErreurPose {
    InclinaisonInconnue,
    TropPresDeLHorizon,
}

impl fmt::Display for ErreurPose {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InclinaisonInconnue => write!(
                f,
                "Inclinaison de la photo inconnue : visez l'objet depuis une seconde photo."
            ),
            Self::TropPresDeLHorizon => write!(
                f,
                "Visée trop près de l'horizon : visez le pied de l'objet, ou visez-le depuis une seconde photo."
            ),
        }
    }
}

impl std::error::Error for ErreurPose {}

/// Pose au sol, supposé plat, le point que vise `visee`, la caméra étant à `hauteur_camera` m au-dessus du sol (à
/// `erreur_hauteur` m près). Refusé si l'inclinaison est inconnue ou au-dessus de [`INCLINAISON_MIN`].
pub fn poser_au_sol(
    visee: &Visee,
    hauteur_camera: f64,
    erreur_hauteur: f64,
) -> Result<PoseAuSol, ErreurPose> {
    let inclinaison = visee.inclinaison.ok_or(ErreurPose::InclinaisonInconnue)?;
    if inclinaison > INCLINAISON_MIN {
        return Err(ErreurPose::TropPresDeLHorizon);
    }
    let distance = hauteur_camera / (-inclinaison).to_radians().tan();
    let vertical = erreur_de_denivele(visee, inclinaison, distance)
        .hypot(erreur_hauteur)
        .hypot(ERREUR_SOL)
        .hypot(ERREUR_PENTE_SOL * distance);
    let le_long = distance / hauteur_camera * vertical;
    let en_travers = distance * erreur_de_cap(visee).to_radians().tan();
    Ok(PoseAuSol {
        position: decaler(visee.position, visee.cap, distance),
        distance,
        incertitude: le_long.max(en_travers).hypot(precision_gps(visee)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repere::{PointLocal, vers_geographique};

    const DEPART: LonLat = LonLat {
        lon: 4.168,
        lat: 47.407,
    };
    const ALTITUDE_SOL: f64 = 300.0;
    const HAUTEUR_CAMERA: f64 = 2.0;

    /// Lieu à `est` m à droite et `nord` m devant le départ.
    fn lieu(est: f64, nord: f64) -> LonLat {
        vers_geographique(PointLocal { est, nord }, DEPART)
    }

    /// Visée, calée à 0,1°, d'un point à `hauteur` m du sol en (10, 10), depuis une photo à `nord` m du départ.
    fn visee(nord: f64, hauteur: f64) -> Visee {
        let (est, devant) = (10.0, 10.0 - nord);
        let inclinaison = (hauteur - HAUTEUR_CAMERA).atan2(f64::hypot(est, devant));
        Visee {
            inclinaison: Some(inclinaison.to_degrees()),
            altitude: Some(ALTITUDE_SOL + HAUTEUR_CAMERA),
            erreur_inclinaison: Some(0.1),
            ..Visee::new(lieu(0.0, nord), est.atan2(devant).to_degrees())
        }
    }

    #[test]
    fn un_meme_objet_vu_de_deux_photos_n_a_pas_d_ecart() {
        let visees = [visee(0.0, 1.0), visee(10.0, 1.0)];
        let ecart = ecart_d_altitude(&visees, lieu(10.0, 10.0), Some(0.2)).unwrap();
        assert!(ecart.valeur < 1e-3, "{ecart:?}");
        assert!(!ecart.suspect());
    }

    #[test]
    fn un_point_plus_haut_de_trois_metres_est_suspect() {
        let visees = [visee(0.0, 0.0), visee(10.0, 3.0)];
        let ecart = ecart_d_altitude(&visees, lieu(10.0, 10.0), None).unwrap();
        assert!((ecart.valeur - 3.0).abs() < 1e-3, "{ecart:?}");
        assert!(ecart.suspect());
    }

    #[test]
    fn il_faut_deux_visees_completes_pour_comparer() {
        let sans_altitude = Visee {
            altitude: None,
            ..visee(10.0, 0.0)
        };
        let visees = [visee(0.0, 0.0), sans_altitude];
        assert_eq!(ecart_d_altitude(&visees, lieu(10.0, 10.0), None), None);
    }

    /// Visée d'un point au sol à `distance` m à droite du départ.
    fn vers_la_droite(distance: f64) -> Visee {
        Visee {
            inclinaison: Some(-HAUTEUR_CAMERA.atan2(distance).to_degrees()),
            ..Visee::new(DEPART, 90.0)
        }
    }

    #[test]
    fn un_objet_se_pose_a_sa_distance() {
        let pose = poser_au_sol(&vers_la_droite(10.0), HAUTEUR_CAMERA, 0.05).unwrap();
        let local = vers_local(pose.position, DEPART);
        assert!((local.est - 10.0).abs() < 0.01 && local.nord.abs() < 0.01);
        assert!((pose.distance - 10.0).abs() < 0.01);
    }

    #[test]
    fn l_incertitude_croit_avec_la_distance() {
        let incertitude = |distance| {
            poser_au_sol(&vers_la_droite(distance), HAUTEUR_CAMERA, 0.05)
                .unwrap()
                .incertitude
        };
        assert!(incertitude(5.0) < incertitude(10.0));
        assert!(incertitude(10.0) < incertitude(30.0));
    }

    #[test]
    fn une_visee_sans_inclinaison_suffisante_est_refusee() {
        let poser = |inclinaison| {
            let visee = Visee {
                inclinaison,
                ..vers_la_droite(10.0)
            };
            poser_au_sol(&visee, HAUTEUR_CAMERA, 0.05)
        };
        assert_eq!(poser(Some(-1.0)), Err(ErreurPose::TropPresDeLHorizon));
        assert_eq!(poser(None), Err(ErreurPose::InclinaisonInconnue));
    }
}
