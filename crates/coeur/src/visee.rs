// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Visée de triangulation tirée d'une photo, et sa trace vue d'une autre photo.
//!
//! Porté de `web-measures` : `photo_sighting` (`py/core/tools.py`), sans la position recalée par repères ni l'erreur de
//! cap qui en vient (non portées), et `Session._epipolar_mark` (ancienne version, visible dans l'historique de
//! `py/core/session.py` avant le commit a26076d).

use geo::geodesie::LonLat;

use crate::calage::Calage;
use crate::geoide::altitude_ngf;
use crate::precision::{Resultat, Terrain};
use crate::repere::vers_local;
use crate::triangulation::Visee;

/// Distance horizontale minimale (m) d'un point de la trace à la caméra qui la regarde : plus près, la direction n'a plus
/// de sens (`Session._epipolar_mark`).
const DISTANCE_MIN_TRACE: f64 = 0.5;

/// Ce que la fiche d'une photo apporte à une visée.
#[derive(Clone, Debug, PartialEq)]
pub struct PhotoVisee {
    /// Identifiant (UUID entier) : celui du calage.
    pub id: String,
    pub sequence: Option<String>,
    pub position: LonLat,
    /// Précision annoncée de la position (m) : EXIF, sinon Panoramax.
    pub precision_declaree: Option<f64>,
    /// GPS corrigé (RTK ou différentiel) sans précision propre dans l'EXIF : matériel de relevé (imajbox).
    pub gps_de_releve: bool,
    /// Le cap de la photo est connu au centième de degré (EXIF `GPSImgDirection`).
    pub cap_precis: bool,
    /// Altitude GPS ellipsoïdale de la caméra (m, EXIF).
    pub altitude_ellipsoidale: Option<f64>,
}

/// Visée de la photo dans la direction brute `(cap_brut, elevation_brute)` (degrés, cap absolu), corrigée du calage.
///
/// `precision` : vérification de la photo. Une position vérifiée précise donne sa précision et l'altitude NGF de la
/// caméra ; avec un terrain publié sous la photo (LiDAR HD ou RGE ALTI : le Python ne les distingue pas ici) et une
/// hauteur de caméra connue, elle donne aussi l'altitude du sol et sa dispersion, pour la triangulation en 3D.
pub fn viser(
    photo: &PhotoVisee,
    cap_brut: f64,
    elevation_brute: f64,
    calage: &Calage,
    precision: Option<&Resultat>,
) -> Visee {
    let (cap, elevation) = calage.redresser(&photo.id, cap_brut, elevation_brute);
    let terrain_connu = |r: &Resultat| matches!(r.terrain, Terrain::Connu(_));
    let verifiee = precision.filter(|r| r.precise());
    // Altitude incohérente avec le sol : le GPS saute ou dérive, il ne vaut plus mieux qu'un GPS ordinaire
    let refusee = precision.is_some_and(|r| !r.precise() && terrain_connu(r));
    let precision_gps = verifiee
        .and_then(|r| r.precision)
        .or(photo.precision_declaree);
    let altitude = verifiee.and_then(|_| {
        altitude_ngf(
            photo.position.lon,
            photo.position.lat,
            photo.altitude_ellipsoidale?,
        )
    });
    let (altitude_sol, dispersion_sol) = match (verifiee, altitude) {
        (Some(r), Some(altitude)) if terrain_connu(r) => match r.hauteur_camera {
            Some(hauteur) => (Some(altitude - hauteur), r.dispersion),
            None => (None, None),
        },
        _ => (None, None),
    };
    Visee {
        precision_gps,
        gps_de_releve: photo.gps_de_releve && !refusee,
        cap_precis: photo.cap_precis,
        sequence: photo.sequence.clone(),
        inclinaison: Some(elevation),
        altitude,
        erreur_inclinaison: calage.inclinaison(&photo.id).map(|i| i.sigma),
        altitude_sol,
        dispersion_sol,
        ..Visee::new(photo.position, cap)
    }
}

/// Directions vraies `(cap, élévation)` en degrés, vues de la photo en `photo`, des points de la visée à ces
/// distances horizontales de sa caméra : la ligne épipolaire de la visée dans l'autre photo. L'objet visé est sur ce
/// trait.
///
/// Les altitudes des deux caméras se comparent quand elles sont connues toutes les deux ; sinon les caméras sont
/// supposées à la même altitude (le Python supposait toujours la même hauteur de caméra au-dessus d'un sol plat).
/// Un point à moins de 0,5 m (horizontalement) de l'autre caméra est sauté, comme dans le Python.
pub fn trace_dans_photo(
    visee: &Visee,
    photo: LonLat,
    altitude_photo: Option<f64>,
    distances: &[f64],
) -> Vec<(f64, f64)> {
    let depart = vers_local(visee.position, photo);
    let cap = visee.cap.to_radians();
    let pente = visee.inclinaison.unwrap_or(0.0).to_radians().tan();
    let ecart_altitude = match (visee.altitude, altitude_photo) {
        (Some(a), Some(b)) => a - b,
        _ => 0.0,
    };
    distances
        .iter()
        .filter_map(|&t| {
            let (est, nord) = (depart.est + t * cap.sin(), depart.nord + t * cap.cos());
            let horizontale = est.hypot(nord);
            if horizontale < DISTANCE_MIN_TRACE {
                return None;
            }
            let haut = ecart_altitude + t * pente;
            Some((
                est.atan2(nord).to_degrees().rem_euclid(360.0),
                haut.atan2(horizontale).to_degrees(),
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repere::{PointLocal, vers_geographique};
    use crate::sol_vehicule::SourceSol;

    const ORIGINE: LonLat = LonLat {
        lon: 5.0415,
        lat: 47.322,
    };

    /// Les deux photos ne partagent pas le même repère local (les positions passent par des longitudes) : écart de
    /// l'ordre de 1e-5° entre les deux projections.
    const TOLERANCE: f64 = 1e-3;

    fn lieu(est: f64, nord: f64) -> LonLat {
        vers_geographique(PointLocal { est, nord }, ORIGINE)
    }

    /// Cap, élévation et distance horizontale de `vers` vu de `depuis` (est, nord, altitude).
    fn voir(depuis: (f64, f64, f64), vers: (f64, f64, f64)) -> (f64, f64, f64) {
        let (dx, dy, dz) = (vers.0 - depuis.0, vers.1 - depuis.1, vers.2 - depuis.2);
        let d = dx.hypot(dy);
        (
            dx.atan2(dy).to_degrees().rem_euclid(360.0),
            dz.atan2(d).to_degrees(),
            d,
        )
    }

    fn photo_visee() -> PhotoVisee {
        PhotoVisee {
            id: "p".into(),
            sequence: Some("s".into()),
            position: lieu(0.0, 0.0),
            precision_declaree: Some(3.0),
            gps_de_releve: true,
            cap_precis: true,
            altitude_ellipsoidale: None,
        }
    }

    fn verifiee() -> Resultat {
        Resultat {
            precision: Some(0.1),
            terrain: Terrain::Connu(SourceSol::LidarHd),
            motif: String::new(),
            nombre_photos: 10,
            dispersion: Some(0.03),
            hauteur_camera: Some(2.0),
            provisoire: false,
        }
    }

    /// Un objet au sol à (5, 20) vu de deux caméras d'altitudes connues : la trace de la visée de la première passe par
    /// la direction où la seconde voit l'objet.
    #[test]
    fn la_trace_passe_par_l_objet() {
        let objet = (5.0, 20.0, 1.0);
        let (a, b) = ((0.0, 0.0, 102.0), (12.0, -6.0, 102.4));
        let (cap, elevation, distance) = voir(a, objet);
        let mut visee = Visee::new(lieu(a.0, a.1), cap);
        visee.inclinaison = Some(elevation);
        visee.altitude = Some(a.2);
        let attendu = voir(b, objet);
        // Au pied de l'objet, et plus loin (la trace est une droite : seul son croisement avec l'objet compte)
        let trace = trace_dans_photo(&visee, lieu(b.0, b.1), Some(b.2), &[distance]);
        assert_eq!(trace.len(), 1);
        assert!(
            (trace[0].0 - attendu.0).abs() < TOLERANCE,
            "{trace:?} {attendu:?}"
        );
        assert!(
            (trace[0].1 - attendu.1).abs() < TOLERANCE,
            "{trace:?} {attendu:?}"
        );
    }

    /// Altitudes inconnues : caméras supposées à la même altitude.
    #[test]
    fn sans_altitudes_les_cameras_sont_a_la_meme_hauteur() {
        let objet = (5.0, 20.0, 0.0);
        let (a, b) = ((0.0, 0.0, 2.0), (12.0, -6.0, 2.0));
        let (cap, elevation, distance) = voir(a, objet);
        let mut visee = Visee::new(lieu(a.0, a.1), cap);
        visee.inclinaison = Some(elevation);
        let attendu = voir(b, objet);
        let trace = trace_dans_photo(&visee, lieu(b.0, b.1), None, &[distance]);
        assert!((trace[0].0 - attendu.0).abs() < TOLERANCE);
        assert!((trace[0].1 - attendu.1).abs() < TOLERANCE);
        // Une seule altitude connue : même résultat
        visee.altitude = Some(300.0);
        assert_eq!(
            trace_dans_photo(&visee, lieu(b.0, b.1), None, &[distance]),
            trace
        );
    }

    #[test]
    fn la_trace_saute_les_points_trop_proches() {
        // Visée plein nord depuis un point à 2 m à l'ouest de l'autre photo : à t = 0 elle en est à 2 m, jamais à moins de
        // 0,5 m ; on place la visée sur l'autre photo elle-même
        let visee = Visee::new(lieu(0.0, 0.0), 0.0);
        let trace = trace_dans_photo(&visee, lieu(0.0, 0.0), None, &[0.0, 0.3, 1.0]);
        assert_eq!(trace.len(), 1);
        assert!((trace[0].0 - 0.0).abs() < 1e-6 && trace[0].1.abs() < 1e-9);
    }

    #[test]
    fn viser_sans_verification() {
        let v = viser(&photo_visee(), 370.0, 5.0, &Calage::default(), None);
        assert_eq!(v.cap, 10.0);
        assert_eq!(v.inclinaison, Some(5.0));
        assert_eq!(v.precision_gps, Some(3.0));
        assert!(v.cap_precis);
        assert_eq!(v.altitude, None);
        assert_eq!(v.erreur_inclinaison, None);
    }

    #[test]
    fn une_position_refusee_n_est_plus_un_gps_de_releve() {
        let viser = |precision: Option<&Resultat>| {
            viser(&photo_visee(), 10.0, 0.0, &Calage::default(), precision).gps_de_releve
        };
        assert!(viser(None));
        assert!(viser(Some(&verifiee())));
        let refusee = Resultat {
            precision: None,
            ..verifiee()
        };
        assert!(!viser(Some(&refusee)));
        // Sans terrain pour la vérifier, la position n'est pas refusée.
        let sans_terrain = Resultat {
            terrain: Terrain::Absent,
            ..refusee
        };
        assert!(viser(Some(&sans_terrain)));
    }

    #[test]
    fn viser_avec_position_verifiee() {
        let mut photo = photo_visee();
        photo.altitude_ellipsoidale = Some(350.0);
        let v = viser(&photo, 10.0, 0.0, &Calage::default(), Some(&verifiee()));
        assert_eq!(v.precision_gps, Some(0.1));
        let altitude = v.altitude.expect("altitude NGF en Côte-d'Or");
        assert!((altitude - 350.0).abs() < 60.0);
        assert_eq!(v.altitude_sol, Some(altitude - 2.0));
        assert_eq!(v.dispersion_sol, Some(0.03));
        // Terrain absent : pas de sol
        let sans_terrain = Resultat {
            terrain: Terrain::Absent,
            ..verifiee()
        };
        let v = viser(&photo, 10.0, 0.0, &Calage::default(), Some(&sans_terrain));
        assert_eq!((v.altitude_sol, v.dispersion_sol), (None, None));
        assert!(v.altitude.is_some());
        // Position non vérifiée : précision de la photo, pas d'altitude
        let non_verifiee = Resultat {
            precision: None,
            ..verifiee()
        };
        let v = viser(&photo, 10.0, 0.0, &Calage::default(), Some(&non_verifiee));
        assert_eq!((v.precision_gps, v.altitude), (Some(3.0), None));
    }
}
