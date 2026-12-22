// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Tests du profil en long, sur des scènes synthétiques à réponse connue.

use super::*;

use crate::profil::route::{Carrefour, Fin, Troncon};

/// Route droite du sud au nord, la photo au milieu, regardant le nord.
fn route() -> Route {
    let troncons = [troncon("D16", &[(0.0, -100.0), (0.0, 100.0)])];
    Route::de_la_photo(&troncons, Some(0.0)).unwrap()
}

/// La même, avec des fins et carrefours posés à la main (m devant la photo).
fn route_mains(fins: Vec<Fin>, carrefours: Vec<Carrefour>) -> Route {
    Route {
        nom: Some("D16".to_owned()),
        largeur_type: 5.5,
        abords_de_pont: false,
        carrefours,
        fins,
        noms_de_ponts: Vec::new(),
        ligne: vec![
            PointLocal {
                est: 0.0,
                nord: -100.0,
            },
            PointLocal {
                est: 0.0,
                nord: 100.0,
            },
        ],
        abscisse: 100.0,
        autres_chaussees: vec![],
        ouvrages: Vec::new(),
    }
}

fn troncon(nom: &str, points: &[(f64, f64)]) -> Troncon {
    Troncon {
        ligne: points
            .iter()
            .map(|&(est, nord)| PointLocal { est, nord })
            .collect(),
        nom: Some(nom.to_owned()),
        rue: None,
        nature: "Route à 1 chaussée".to_owned(),
        importance: "4".to_owned(),
        niveau: 0,
        carrossable: true,
    }
}

/// Altitudes régulières d'un profil en deux pentes, tous les [`PAS`] m de -50 à +50.
fn altitudes_deux_pentes() -> Vec<(f64, Option<f64>)> {
    (-25..=25)
        .map(|k| {
            let d = k as f64 * PAS;
            let z = if d <= 24.0 {
                0.05 * d
            } else {
                0.05 * 24.0 - 0.02 * (d - 24.0)
            };
            (d, Some(z))
        })
        .collect()
}

/// Un pont plus long que la fenêtre : ses culées sont lues en plus, hors de la fenêtre (`lectures_en_plus`),
/// sans quoi le tablier ne peut pas être posé.
#[test]
fn les_culees_d_un_pont_long_sont_lues_en_plus() {
    let mut route = route();
    route.ouvrages = vec![(
        1,
        PointLocal {
            est: 0.0,
            nord: -81.0,
        },
        PointLocal {
            est: 0.0,
            nord: 88.0,
        },
    )];
    let lecture = crate::profil::Lecture::preparer(&route, crate::profil::Origine::Axe);
    let lus: Vec<f64> = lecture.en_long.iter().map(|&(d, _)| d).collect();
    for culée in [-84.0, -94.0, -104.0, 91.0, 101.0, 111.0] {
        assert!(
            lus.iter().any(|&d| (d - culée).abs() < 0.01),
            "culée à {culée} m pas lue"
        );
    }
}

#[test]
fn points_lus_sur_la_route_a_la_distance_de_la_camera() {
    let route = route();
    assert_eq!(
        distances(&route),
        (-25..=25).map(|k| k as f64 * PAS).collect::<Vec<_>>()
    );
    // La caméra est 3 m à droite de l'axe : les points d'axe se voient à -3 m
    let points = points_a_lire(&route, 3.0);
    assert!(points.iter().all(|(_, p)| (p.est + 3.0).abs() < 1e-9));
}

#[test]
fn pente_moyenne_et_la_plus_forte_d_une_droite() {
    let points: Vec<_> = (-25..=25)
        .map(|k| {
            let d = k as f64 * PAS;
            (d, Some(10.0 + 0.031 * d))
        })
        .collect();
    let en_long = calculer(&route(), &points, None, &Lue::default(), None).unwrap();
    assert!((en_long.pente - 3.1).abs() < 1e-9);
    let (pente, de, a) = en_long.la_plus_forte.unwrap();
    assert!((pente - 3.1).abs() < 1e-9);
    assert!((a - de - FENETRE).abs() < 1e-6);
    assert!(!en_long.cassure.unwrap().nette);
}

#[test]
fn cassure_nette_en_deux_pentes() {
    let en_long = calculer(
        &route(),
        &altitudes_deux_pentes(),
        None,
        &Lue::default(),
        None,
    )
    .unwrap();
    let cassure = en_long.cassure.unwrap();
    assert!(cassure.nette);
    let [gauche, droite] = cassure.parties[..] else {
        panic!("deux parties attendues");
    };
    assert!((gauche.pente - 5.0).abs() < 1e-6);
    assert!((droite.pente + 2.0).abs() < 1e-6);
    assert!((gauche.a - 24.0).abs() < 1e-9);
    assert!((droite.de - 24.0).abs() < 1e-9);
}

#[test]
fn sans_assez_de_points_pas_de_pente() {
    let points = [(-4.0, Some(0.0)), (-2.0, Some(0.1)), (0.0, Some(0.2))];
    assert_eq!(
        calculer(&route(), &points, None, &Lue::default(), None),
        None
    );
    // Des trous dans le terrain : trois points seulement, ça ne suffit pas
    let trous: Vec<_> = (-25..=25)
        .map(|k| {
            let d = k as f64 * PAS;
            (d, (k % 13 == 0).then_some(0.0))
        })
        .collect();
    assert_eq!(
        calculer(&route(), &trous, None, &Lue::default(), None),
        None
    );
}

#[test]
fn fins_et_carrefours_sans_doublon_ni_isolat() {
    // Îlot séparateur : deux carrefours de la même voie à 20 m sont réunis ; un repère hors du terrain lu est écarté
    let route = route_mains(
        vec![Fin {
            distance: 80.0,
            voies: vec![],
        }],
        vec![
            Carrefour {
                distance: 0.0,
                voies: vec!["D70".to_owned()],
            },
            Carrefour {
                distance: 20.0,
                voies: vec!["D70".to_owned()],
            },
            Carrefour {
                distance: 80.0,
                voies: vec!["D905".to_owned()],
            },
        ],
    );
    let points: Vec<_> = distances(&route)
        .into_iter()
        .map(|d| (d, Some(0.0)))
        .collect();
    let en_long = calculer(&route, &points, Some("D16"), &Lue::default(), None).unwrap();
    assert_eq!(
        en_long.reperes.len(),
        1,
        "îlot réuni, fins et carrefours à 80 m écartés"
    );
    let ilot = &en_long.reperes[0];
    assert_eq!(ilot.genre, GenreRepere::Carrefour);
    assert!((ilot.distance - 10.0).abs() < 1e-9);
    assert_eq!(ilot.voies, ["D70"]);

    // À moins d'un mètre d'une fin, un carrefour n'est pas posé : la fin garde son nom de route
    let route = route_mains(
        vec![Fin {
            distance: 50.0,
            voies: vec!["D70".to_owned()],
        }],
        vec![Carrefour {
            distance: 50.4,
            voies: vec!["D70".to_owned()],
        }],
    );
    let points: Vec<_> = distances(&route)
        .into_iter()
        .map(|d| (d, Some(0.0)))
        .collect();
    let en_long = calculer(&route, &points, Some("D16"), &Lue::default(), None).unwrap();
    assert_eq!(en_long.reperes.len(), 1);
    assert_eq!(en_long.reperes[0].genre, GenreRepere::Fin);
    assert!((en_long.reperes[0].distance - 50.0).abs() < 1e-9);
    assert_eq!(en_long.reperes[0].voie.as_deref(), Some("D16"));
    assert_eq!(en_long.reperes[0].voies, ["D70"]);
}
