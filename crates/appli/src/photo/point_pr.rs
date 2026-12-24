// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Choix de la photo à ouvrir quand le requêteur a localisé un point par route, PR et distance.

use std::cmp::Ordering;
use std::collections::HashMap;

use geo::geodesie::LonLat;
use services::panoramax::{Photo, distance_m};

/// Distance maximale entre la photo et le point, en mètres (valeur de départ, à ajuster à l'essai).
pub const RAYON_POINT_PR_M: f64 = 30.0;

/// Une séquence candidate : sa photo la plus proche du point et les éléments de classement.
struct Candidate<'a> {
    photo: &'a Photo,
    /// Mois de prise de vue (« AAAA-MM »), `None` sans date.
    mois: Option<&'a str>,
    /// La photo regarde dans le sens des PR croissants (écart de cap inférieur à 90°).
    croissant: bool,
    distance_m: f64,
}

/// Écart d'angle entre deux caps, en degrés, dans [0 ; 180].
fn ecart_cap(a: f64, b: f64) -> f64 {
    let ecart = (a - b).rem_euclid(360.0);
    ecart.min(360.0 - ecart)
}

/// Classement : mois le plus récent d'abord (même mois = égalité), puis sens des PR croissants, puis la distance.
fn comparer(a: &Candidate, b: &Candidate) -> Ordering {
    b.mois
        .cmp(&a.mois)
        .then(b.croissant.cmp(&a.croissant))
        .then(a.distance_m.total_cmp(&b.distance_m))
}

/// Photo à ouvrir pour le point `point` : la plus proche de sa séquence, parmi les séquences passant à moins de
/// `RAYON_POINT_PR_M`, choisie par date (au mois près), sens des PR croissants (`cap_pr_croissants_deg`) puis distance.
pub fn choisir_photo_au_point(
    photos: &[Photo],
    point: LonLat,
    cap_pr_croissants_deg: Option<f64>,
) -> Option<&Photo> {
    // Photo la plus proche de chaque séquence ; une photo sans séquence forme la sienne.
    let mut par_sequence: HashMap<&str, (&Photo, f64)> = HashMap::new();
    for photo in photos {
        let distance = distance_m(point, photo.position);
        if distance > RAYON_POINT_PR_M {
            continue;
        }
        let cle = photo.sequence.as_deref().unwrap_or(photo.id.as_str());
        let entree = par_sequence.entry(cle).or_insert((photo, distance));
        if distance < entree.1 {
            *entree = (photo, distance);
        }
    }
    par_sequence
        .into_values()
        .map(|(photo, distance_m)| Candidate {
            photo,
            mois: photo.date.as_deref().and_then(|date| date.get(..7)),
            croissant: matches!((photo.cap, cap_pr_croissants_deg),
                (Some(cap), Some(cap_pr)) if ecart_cap(cap, cap_pr) < 90.0),
            distance_m,
        })
        .min_by(comparer)
        .map(|candidate| candidate.photo)
}

#[cfg(test)]
mod tests {
    use services::panoramax::Projection;

    use super::*;
    use crate::photo::essais::fiche;

    const POINT: LonLat = LonLat {
        lon: 5.0,
        lat: 47.0,
    };

    /// Photo à `nord_m` mètres au nord du point.
    fn photo(id: &str, sequence: &str, date: Option<&str>, cap: Option<f64>, nord_m: f64) -> Photo {
        let mut photo = fiche(Projection::Equirectangulaire, None);
        photo.id = id.to_owned();
        photo.sequence = Some(sequence.to_owned());
        photo.date = date.map(str::to_owned);
        photo.cap = cap;
        photo.position = LonLat {
            lon: POINT.lon,
            lat: POINT.lat + nord_m / 111_195.0,
        };
        photo
    }

    fn choix(photos: &[Photo], cap_pr: Option<f64>) -> Option<&str> {
        choisir_photo_au_point(photos, POINT, cap_pr).map(|p| p.id.as_str())
    }

    #[test]
    fn une_seule_photo() {
        let photos = [photo("a", "s1", Some("2024-05-01T10:00:00Z"), None, 10.0)];
        assert_eq!(choix(&photos, None), Some("a"));
        assert_eq!(choix(&[], None), None);
    }

    #[test]
    fn mois_plus_recent_meme_en_sens_decroissant() {
        let photos = [
            photo(
                "ancienne_croissante",
                "s1",
                Some("2023-05-01T10:00:00Z"),
                Some(10.0),
                5.0,
            ),
            photo(
                "recente_decroissante",
                "s2",
                Some("2024-06-01T10:00:00Z"),
                Some(190.0),
                20.0,
            ),
        ];
        assert_eq!(choix(&photos, Some(0.0)), Some("recente_decroissante"));
    }

    #[test]
    fn meme_mois_sens_croissant_d_abord() {
        let photos = [
            photo(
                "decroissante",
                "s1",
                Some("2024-06-02T10:00:00Z"),
                Some(180.0),
                5.0,
            ),
            photo(
                "croissante",
                "s2",
                Some("2024-06-28T10:00:00Z"),
                Some(350.0),
                20.0,
            ),
        ];
        assert_eq!(choix(&photos, Some(0.0)), Some("croissante"));
    }

    #[test]
    fn meme_mois_meme_sens_la_plus_proche() {
        let photos = [
            photo("loin", "s1", Some("2024-06-02T10:00:00Z"), Some(10.0), 25.0),
            photo(
                "proche",
                "s2",
                Some("2024-06-28T10:00:00Z"),
                Some(20.0),
                8.0,
            ),
        ];
        assert_eq!(choix(&photos, Some(0.0)), Some("proche"));
    }

    #[test]
    fn photo_a_31_m_ignoree() {
        let photos = [
            photo("trop_loin", "s1", Some("2025-01-01T10:00:00Z"), None, 31.0),
            photo(
                "assez_proche",
                "s2",
                Some("2020-01-01T10:00:00Z"),
                None,
                29.0,
            ),
        ];
        assert_eq!(choix(&photos, None), Some("assez_proche"));
        assert_eq!(choix(&photos[..1], None), None);
    }

    #[test]
    fn cap_pr_inconnu_ou_photo_sans_cap_jamais_croissante() {
        let photos = [
            photo(
                "loin_orientee",
                "s1",
                Some("2024-06-02T10:00:00Z"),
                Some(0.0),
                25.0,
            ),
            photo("proche", "s2", Some("2024-06-02T10:00:00Z"), Some(0.0), 5.0),
            photo("sans_cap", "s3", Some("2024-06-02T10:00:00Z"), None, 1.0),
        ];
        // Cap des PR inconnu : seule la distance départage.
        assert_eq!(choix(&photos, None), Some("sans_cap"));
        // Cap connu : la photo sans cap n'est pas « croissante » ; entre les deux autres, la plus proche.
        assert_eq!(choix(&photos, Some(0.0)), Some("proche"));
    }

    #[test]
    fn photo_sans_date_apres_celles_qui_en_ont() {
        let photos = [
            photo("sans_date", "s1", None, Some(0.0), 1.0),
            photo(
                "datee",
                "s2",
                Some("2015-01-01T10:00:00Z"),
                Some(180.0),
                25.0,
            ),
        ];
        assert_eq!(choix(&photos, Some(0.0)), Some("datee"));
    }

    #[test]
    fn plus_proche_photo_de_chaque_sequence() {
        let photos = [
            photo(
                "s1_loin",
                "s1",
                Some("2024-06-02T10:00:00Z"),
                Some(0.0),
                20.0,
            ),
            photo(
                "s1_proche",
                "s1",
                Some("2024-06-02T10:00:00Z"),
                Some(0.0),
                3.0,
            ),
        ];
        assert_eq!(choix(&photos, Some(0.0)), Some("s1_proche"));
    }

    #[test]
    fn ecart_de_cap_autour_du_nord() {
        assert_eq!(ecart_cap(350.0, 10.0), 20.0);
        assert_eq!(ecart_cap(10.0, 350.0), 20.0);
        assert_eq!(ecart_cap(0.0, 180.0), 180.0);
    }
}
