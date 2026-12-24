// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Choix de la photo d'où viser une seconde fois un point déjà visé : celle qui le placera avec la meilleure précision.
//!
//! La seconde visée est simulée depuis chaque photo candidate, vers la position estimée du point, puis croisée avec la
//! première par la triangulation elle-même. La photo suivante, à 5 m, croise souvent mal les visées d'un objet vu vers
//! l'avant ; une photo prise à sa hauteur les croise presque à angle droit.

use geo::geodesie::LonLat;

use crate::repere::{PointLocal, vers_local};
use crate::triangulation::{Visee, trianguler};

/// Distance (m) sous laquelle un point est trop près de la photo pour y être visé : le véhicule peut le cacher (valeur de
/// départ, à ajuster à l'essai).
const DISTANCE_MIN: f64 = 3.0;
/// Une photo dont l'incertitude ne dépasse pas la meilleure de plus de ce facteur la vaut : on garde alors la plus proche de
/// la première photo, où l'objet se reconnaît le mieux (valeur de départ, à ajuster à l'essai).
const TOLERANCE: f64 = 1.25;

/// Indice, parmi les positions `candidates`, de la photo d'où viser une seconde fois le point au sol que `premiere` vise à
/// la position estimée `point` ; `None` si aucune ne convient. Les photos candidates sont supposées aussi précises que la
/// première.
pub fn meilleure_seconde_photo(
    premiere: &Visee,
    point: LonLat,
    candidates: &[LonLat],
) -> Option<usize> {
    let incertitudes: Vec<(usize, f64)> = candidates
        .iter()
        .enumerate()
        .filter_map(|(i, &photo)| Some((i, incertitude_attendue(premiere, point, photo)?)))
        .collect();
    let meilleure = incertitudes
        .iter()
        .map(|(_, incertitude)| *incertitude)
        .min_by(f64::total_cmp)?;
    let eloignement = |i: usize| norme(vers_local(candidates[i], premiere.position));
    incertitudes
        .into_iter()
        .filter(|(_, incertitude)| *incertitude <= TOLERANCE * meilleure)
        .map(|(i, _)| i)
        .min_by(|&a, &b| eloignement(a).total_cmp(&eloignement(b)))
}

/// Incertitude (m) du point par rapport aux photos, s'il est visé aussi depuis `photo`.
fn incertitude_attendue(premiere: &Visee, point: LonLat, photo: LonLat) -> Option<f64> {
    let depuis_la_premiere = norme(vers_local(point, premiere.position));
    let vers_le_point = vers_local(point, photo);
    let distance = norme(vers_le_point);
    if distance < DISTANCE_MIN {
        return None;
    }
    // Même dénivelé entre la caméra et le point : la route est supposée plate d'une photo à l'autre.
    let inclinaison = premiere.inclinaison.map(|inclinaison| {
        let denivele = depuis_la_premiere * inclinaison.to_radians().tan();
        denivele.atan2(distance).to_degrees()
    });
    let seconde = Visee {
        position: photo,
        cap: vers_le_point.est.atan2(vers_le_point.nord).to_degrees(),
        inclinaison,
        ..premiere.clone()
    };
    trianguler(&[premiere.clone(), seconde], true, None)
        .ok()?
        .incertitude_relative
}

fn norme(p: PointLocal) -> f64 {
    p.est.hypot(p.nord)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repere::vers_geographique;

    const DEPART: LonLat = LonLat {
        lon: 4.168,
        lat: 47.407,
    };
    const HAUTEUR_CAMERA: f64 = 2.0;

    /// Lieu à `est` m à droite et `nord` m devant la première photo, qui roule vers le nord.
    fn lieu(est: f64, nord: f64) -> LonLat {
        vers_geographique(PointLocal { est, nord }, DEPART)
    }

    /// Visée d'un point au sol, depuis une photo de matériel de relevé.
    fn premiere(est: f64, nord: f64) -> Visee {
        Visee {
            precision_gps: Some(2.0),
            gps_de_releve: true,
            cap_precis: true,
            sequence: Some("s".to_owned()),
            inclinaison: Some(-HAUTEUR_CAMERA.atan2(est.hypot(nord)).to_degrees()),
            ..Visee::new(DEPART, est.atan2(nord).to_degrees())
        }
    }

    /// Avance (m) de la photo choisie pour un point à (`est`, `nord`), parmi des photos tous les 5 m de −40 à +40 m.
    fn avance_choisie(est: f64, nord: f64) -> f64 {
        let avances: Vec<f64> = (-8..=8)
            .filter(|n| *n != 0)
            .map(|n| f64::from(n) * 5.0)
            .collect();
        let photos: Vec<LonLat> = avances.iter().map(|&nord| lieu(0.0, nord)).collect();
        let choisie = meilleure_seconde_photo(&premiere(est, nord), lieu(est, nord), &photos)
            .expect("une photo");
        avances[choisie]
    }

    #[test]
    fn un_objet_devant_se_vise_mieux_deux_photos_plus_loin() {
        assert_eq!(avance_choisie(6.0, 10.0), 10.0);
        let (visee, objet) = (premiere(6.0, 10.0), lieu(6.0, 10.0));
        let attendue = |avance| incertitude_attendue(&visee, objet, lieu(0.0, avance)).unwrap();
        assert!(attendue(5.0) > 2.0 * attendue(10.0), "photo suivante");
    }

    #[test]
    fn a_precision_voisine_la_photo_la_plus_proche_est_choisie() {
        // Objet à hauteur de la photo : 10 m plus loin, la précision est un peu meilleure qu'à 5 m.
        assert_eq!(avance_choisie(6.0, 0.0).abs(), 5.0);
    }

    #[test]
    fn un_objet_derriere_se_vise_depuis_une_photo_precedente() {
        assert_eq!(avance_choisie(6.0, -10.0), -10.0);
    }

    #[test]
    fn une_photo_trop_pres_de_l_objet_est_ecartee() {
        let choisir = |photos: &[LonLat]| {
            meilleure_seconde_photo(&premiere(2.0, 10.0), lieu(2.0, 10.0), photos)
        };
        assert_eq!(choisir(&[lieu(0.0, 10.0), lieu(0.0, 15.0)]), Some(1));
        assert_eq!(choisir(&[lieu(0.0, 10.0)]), None);
    }

    #[test]
    fn aucune_photo_ne_convient_quand_les_visees_sont_paralleles() {
        let photos = [lieu(0.0, 5.0), lieu(0.0, 10.0)];
        let choisie = meilleure_seconde_photo(&premiere(0.0, 30.0), lieu(0.0, 30.0), &photos);
        assert_eq!(choisie, None);
    }
}
