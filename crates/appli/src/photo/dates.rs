// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Autres passages sur la route de la photo ouverte (une photo par séquence, à la même date près), pour la carte des
//! dates de la visionneuse.

use std::collections::HashSet;

use coeur::au_sol::{self, ECART_LATERAL_ROUTE, PointSol};
use services::panoramax::mois_annee;

use crate::photo::navigation_sol::{axe_de_la_route, point_sol_de};
use crate::photo::{PhotoOuverte, PhotoProche};

/// Nombre maximal de passages montrés, la photo ouverte comprise : les plus récents sont gardés (valeur de départ, à
/// ajuster à l'essai).
pub const PASSAGES_MAX: usize = 12;

/// Un passage sur la route : une photo et sa date.
#[derive(Clone, Debug, PartialEq)]
pub struct Passage {
    /// Photo à ouvrir (UUID entier).
    pub id: String,
    /// Date de prise de vue, au format ISO 8601 de l'API.
    pub date: String,
    pub url_vignette: Option<String>,
    /// C'est la photo ouverte.
    pub ouvert: bool,
}

/// Passages sur la route de la photo ouverte, du plus ancien au plus récent, et libellé de la carte repliée.
#[derive(Clone, Debug, PartialEq)]
pub struct Dates {
    pub passages: Vec<Passage>,
    /// `juin 2025 · 3 autres dates` (sans la fin si aucun autre passage).
    pub libelle: String,
}

impl Dates {
    /// Nombre de passages autres que la photo ouverte.
    pub fn autres(&self) -> usize {
        self.passages.len() - 1
    }
}

/// Dates de la photo ouverte et des autres passages ; `None` si la photo ouverte n'a pas de date.
pub fn dates(photo: &PhotoOuverte) -> Option<Dates> {
    let date = photo.fiche.date.clone()?;
    let ouvert = Passage {
        id: photo.fiche.id.clone(),
        date,
        url_vignette: photo.fiche.url_vignette.clone(),
        ouvert: true,
    };
    let candidates: Vec<(&PhotoProche, PointSol)> = photo
        .alentours
        .autres_sequences
        .iter()
        .map(|autre| (autre, point_sol_de(photo, autre.position)))
        .collect();
    let passages = passages(ouvert, &candidates, axe_de_la_route(photo));
    let libelle = libelle(&passages);
    Some(Dates { passages, libelle })
}

/// Passages : la photo `ouvert` et, pour chaque autre séquence datée (ou chaque autre jour, pour les photos sans
/// séquence), la photo la plus proche sur la route d'axe `axe`.
/// Sans axe connu, les photos à moins de `ECART_LATERAL_ROUTE` de la photo ouverte. Triés par date croissante, au plus
/// `PASSAGES_MAX` (les plus récents, la photo ouverte toujours comprise).
fn passages(
    ouvert: Passage,
    candidates: &[(&PhotoProche, PointSol)],
    axe: Option<f64>,
) -> Vec<Passage> {
    let sur_la_route = |point: PointSol| match axe {
        Some(axe) => au_sol::sur_la_route(axe, point),
        None => point.distance <= ECART_LATERAL_ROUTE,
    };
    let mut proches: Vec<&(&PhotoProche, PointSol)> = candidates
        .iter()
        .filter(|(autre, point)| autre.date.is_some() && sur_la_route(*point))
        .collect();
    proches.sort_by(|a, b| a.1.distance.total_cmp(&b.1.distance));
    // Sans séquence, les photos d'un même jour font un seul passage, comme celles d'une séquence.
    let mut passages_vus = HashSet::from([jour(&ouvert.date).to_owned()]);
    let mut passages = vec![ouvert];
    for (autre, _) in proches {
        let date = autre.date.clone().unwrap_or_default();
        let passage = autre.sequence.as_deref().unwrap_or(jour(&date));
        if passages_vus.insert(passage.to_owned()) {
            passages.push(Passage {
                id: autre.id.clone(),
                date,
                url_vignette: autre.url_vignette.clone(),
                ouvert: false,
            });
        }
    }
    passages.sort_by(|a, b| a.date.cmp(&b.date));
    // Au-delà du maximum, les plus anciens passages s'effacent, jamais la photo ouverte.
    while passages.len() > PASSAGES_MAX {
        let plus_ancien = passages
            .iter()
            .position(|passage| !passage.ouvert)
            .expect("au-delà du maximum, il reste un autre passage que la photo ouverte");
        passages.remove(plus_ancien);
    }
    passages
}

/// Jour d'une date ISO 8601 (« 2025-06-14 »).
fn jour(date: &str) -> &str {
    date.get(..10).unwrap_or(date)
}

/// `juin 2025 · 3 autres dates` : mois et année de la photo ouverte, puis le nombre d'autres passages.
fn libelle(passages: &[Passage]) -> String {
    let ouvert = passages.iter().find(|p| p.ouvert);
    let date = ouvert.map_or_else(String::new, |p| mois_annee(&p.date));
    match passages.len() - 1 {
        0 => date,
        1 => format!("{date} · 1 autre date"),
        n => format!("{date} · {n} autres dates"),
    }
}

#[cfg(test)]
mod tests {
    use geo::geodesie::LonLat;

    use super::*;

    fn ouvert(date: &str) -> Passage {
        Passage {
            id: "ouverte".to_owned(),
            date: date.to_owned(),
            url_vignette: None,
            ouvert: true,
        }
    }

    fn proche(id: &str, sequence: &str, date: Option<&str>) -> PhotoProche {
        PhotoProche {
            id: id.to_owned(),
            position: LonLat { lon: 0.0, lat: 0.0 },
            date: date.map(str::to_owned),
            sequence: Some(sequence.to_owned()),
            url_vignette: None,
            precedente: None,
            suivante: None,
        }
    }

    /// Point à `distance` mètres, dans le sens du lacet (0 : devant, positif à droite).
    fn sol(lacet: f64, distance: f64) -> PointSol {
        PointSol { lacet, distance }
    }

    fn ids(passages: &[Passage]) -> Vec<&str> {
        passages.iter().map(|p| p.id.as_str()).collect()
    }

    #[test]
    fn la_photo_la_plus_proche_de_chaque_sequence_est_gardee_par_date_croissante() {
        let (a1, a2, b1) = (
            proche("a1", "a", Some("2023-03-01T10:00:00Z")),
            proche("a2", "a", Some("2023-03-01T10:00:05Z")),
            proche("b1", "b", Some("2021-07-01T10:00:00Z")),
        );
        let candidates = [
            (&a1, sol(0.0, 4.0)),
            (&a2, sol(0.0, 2.0)),
            (&b1, sol(0.1, 5.0)),
        ];
        let resultat = passages(ouvert("2025-06-14T10:00:00Z"), &candidates, Some(0.0));
        assert_eq!(ids(&resultat), ["b1", "a2", "ouverte"]);
    }

    #[test]
    fn une_rue_parallele_ou_sans_date_n_est_pas_un_passage() {
        let (rue, loin, sans_date) = (
            proche("rue", "a", Some("2023-03-01T10:00:00Z")),
            proche("loin", "b", Some("2023-03-01T10:00:00Z")),
            proche("sans", "c", None),
        );
        let candidates = [
            // À 8 m à droite : une rue parallèle.
            (&rue, sol(std::f64::consts::FRAC_PI_2, 8.0)),
            // À 30 m devant : plus au même endroit.
            (&loin, sol(0.0, 30.0)),
            (&sans_date, sol(0.0, 2.0)),
        ];
        let resultat = passages(ouvert("2025-06-14T10:00:00Z"), &candidates, Some(0.0));
        assert_eq!(ids(&resultat), ["ouverte"]);
    }

    #[test]
    fn sans_axe_seules_les_photos_a_moins_de_5_metres_comptent() {
        let (pres, loin) = (
            proche("pres", "a", Some("2023-03-01T10:00:00Z")),
            proche("loin", "b", Some("2023-03-01T10:00:00Z")),
        );
        let candidates = [(&pres, sol(1.0, 3.0)), (&loin, sol(1.0, 7.0))];
        let resultat = passages(ouvert("2025-06-14T10:00:00Z"), &candidates, None);
        assert_eq!(ids(&resultat), ["pres", "ouverte"]);
    }

    #[test]
    fn au_plus_douze_passages_les_plus_recents_sont_gardes() {
        let photos: Vec<PhotoProche> = (1..=14)
            .map(|n| {
                proche(
                    &format!("p{n}"),
                    &format!("s{n}"),
                    Some(&format!("20{:02}-01-01T00:00:00Z", 10 + n)),
                )
            })
            .collect();
        let candidates: Vec<(&PhotoProche, PointSol)> =
            photos.iter().map(|p| (p, sol(0.0, 1.0))).collect();
        let resultat = passages(ouvert("2030-01-01T00:00:00Z"), &candidates, Some(0.0));
        assert_eq!(resultat.len(), PASSAGES_MAX);
        assert_eq!(resultat.last().map(|p| p.id.as_str()), Some("ouverte"));
        assert_eq!(resultat.first().map(|p| p.id.as_str()), Some("p4"));
    }

    #[test]
    fn une_photo_ouverte_ancienne_reste_dans_la_rangee() {
        let photos: Vec<PhotoProche> = (1..=14)
            .map(|n| {
                proche(
                    &format!("p{n}"),
                    &format!("s{n}"),
                    Some(&format!("20{:02}-01-01T00:00:00Z", 10 + n)),
                )
            })
            .collect();
        let candidates: Vec<(&PhotoProche, PointSol)> =
            photos.iter().map(|p| (p, sol(0.0, 1.0))).collect();
        let resultat = passages(ouvert("2000-01-01T00:00:00Z"), &candidates, Some(0.0));
        assert_eq!(resultat.len(), PASSAGES_MAX);
        assert_eq!(resultat.first().map(|p| p.id.as_str()), Some("ouverte"));
        assert_eq!(resultat.get(1).map(|p| p.id.as_str()), Some("p4"));
    }

    fn passage(ouvert: bool, date: &str) -> Passage {
        Passage {
            id: date.to_owned(),
            date: date.to_owned(),
            url_vignette: None,
            ouvert,
        }
    }

    #[test]
    fn le_libelle_accorde_autre_date_au_singulier_et_au_pluriel() {
        let ouverte = passage(true, "2025-06-14T10:00:00Z");
        let autre = passage(false, "2023-03-01T10:00:00Z");
        assert_eq!(libelle(std::slice::from_ref(&ouverte)), "juin 2025");
        assert_eq!(
            libelle(&[autre.clone(), ouverte.clone()]),
            "juin 2025 · 1 autre date"
        );
        assert_eq!(
            libelle(&[autre.clone(), autre, ouverte]),
            "juin 2025 · 2 autres dates"
        );
    }

    #[test]
    fn les_photos_sans_sequence_font_un_passage_par_jour() {
        let sans_sequence = |id: &str, date: &str| PhotoProche {
            sequence: None,
            ..proche(id, "", Some(date))
        };
        let photos = [
            sans_sequence("p1", "2024-01-01T10:00:00Z"),
            sans_sequence("p2", "2024-01-01T10:00:05Z"),
            sans_sequence("p3", "2025-01-01T10:00:00Z"),
            // Le jour de la photo ouverte : pas une autre date.
            sans_sequence("p4", "2026-01-01T10:00:05Z"),
        ];
        let candidates = [4.0, 2.0, 3.0, 1.0].map(|distance| sol(0.0, distance));
        let candidates: Vec<_> = photos.iter().zip(candidates).collect();
        let resultat = passages(ouvert("2026-01-01T10:00:00Z"), &candidates, Some(0.0));
        assert_eq!(ids(&resultat), ["p2", "p3", "ouverte"]);
    }
}
