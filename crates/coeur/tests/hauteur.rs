// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Hauteur : mêmes résultats que `py/core/measures.py` calée par `anchor` (cas de `tests/references/hauteur.json`).

mod commun;

use coeur::hauteur::{
    Direction, ErreurHauteur, direction_a_la_hauteur, distance_du_pied, hauteur_de_la_direction,
    mesurer,
};
use coeur::points::ErreurPoints;
use commun::*;

fn fichier() -> serde_json::Value {
    lire_cas(include_str!("references/hauteur.json"))
}

fn direction(v: &serde_json::Value) -> Direction {
    Direction {
        cap: nombre(&v["cap"]),
        elevation: nombre(&v["elevation"]),
    }
}

/// Nom du refus dans le fichier de référence.
fn nom_du_refus(erreur: &ErreurHauteur) -> &'static str {
    match erreur {
        ErreurHauteur::SommetSousLePied => "sous_le_pied",
        ErreurHauteur::SommetTropHaut => "sommet_trop_haut",
        ErreurHauteur::TropImprecise { .. } => "trop_imprecise",
        ErreurHauteur::Plan(ErreurPoints::ParalleleAuPlan) => "parallele",
        ErreurHauteur::Plan(ErreurPoints::DerriereLePlan) => "derriere",
        ErreurHauteur::Plan(ErreurPoints::TropLoinSurLePlan) => "trop_loin",
        ErreurHauteur::Plan(ErreurPoints::TropProcheDeLaCamera) => "trop_proche",
        ErreurHauteur::Plan(ErreurPoints::FacadeTropCourte) => "facade_trop_courte",
    }
}

#[test]
fn mesurer_comme_python() {
    let fichier = fichier();
    let mut ecarts = Ecarts::default();
    let (mut mesures, mut refus) = (0, 0);
    for c in cas(&fichier, "mesurer") {
        let e = &c["entree"];
        let photo = lon_lat(&e["photo"]);
        let pied = direction(&e["pied"]);
        let point = lon_lat(&e["point"]);
        ecarts.comparer(
            "distance du pied (m)",
            distance_du_pied(photo, pied.cap, point),
            nombre(&c["distance_du_pied"]),
            LONGUEUR,
        );
        let resultat = mesurer(
            photo,
            pied,
            direction(&e["sommet"]),
            point,
            option_nombre(&e["incertitude_point"]),
            nombre(&e["sigma_inclinaison"]),
            0.0,
        );
        match (resultat, c["erreur"].as_str()) {
            (Ok(h), None) => {
                mesures += 1;
                let attendu = &c["sortie"];
                ecarts.comparer("valeur (m)", h.valeur, nombre(&attendu["valeur"]), LONGUEUR);
                ecarts.comparer_option(
                    "incertitude (m)",
                    h.incertitude,
                    &attendu["incertitude"],
                    LONGUEUR,
                );
                ecarts.comparer(
                    "distance (m)",
                    h.distance,
                    nombre(&attendu["distance"]),
                    LONGUEUR,
                );
            }
            (Err(erreur), Some(attendu)) => {
                refus += 1;
                assert_eq!(nom_du_refus(&erreur), attendu, "{e}");
            }
            (obtenu, attendu) => panic!("obtenu {obtenu:?}, attendu {attendu:?} : {e}"),
        }
    }
    assert!(
        mesures >= 200 && refus >= 50,
        "{mesures} mesures, {refus} refus"
    );
    eprintln!("hauteur : {mesures} mesures, {refus} refus");
    ecarts.afficher("hauteur::mesurer");
}

#[test]
fn verticale_comme_python() {
    let fichier = fichier();
    let mut ecarts = Ecarts::default();
    for c in cas(&fichier, "verticale") {
        let e = &c["entree"];
        let pied = direction(&e["pied"]);
        let (distance, h) = (nombre(&e["distance"]), nombre(&e["h"]));
        let d = direction_a_la_hauteur(pied, distance, 0.0, h);
        ecarts.comparer(
            "élévation (°)",
            d.elevation,
            nombre(&c["sortie"]["direction"]),
            ANGLE,
        );
        ecarts.comparer(
            "hauteur de la direction (m)",
            hauteur_de_la_direction(
                pied,
                distance,
                0.0,
                Direction {
                    elevation: nombre(&e["elevation"]),
                    ..pied
                },
            ),
            nombre(&c["sortie"]["hauteur"]),
            LONGUEUR,
        );
    }
    ecarts.afficher("hauteur::verticale");
}
