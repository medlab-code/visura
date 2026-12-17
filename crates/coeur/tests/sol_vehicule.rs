// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Sol sous le véhicule : mêmes résultats que `py/core/calibration.py` (cas de `tests/references/sol_vehicule.json`).

mod commun;

use coeur::sol_vehicule::{
    Observation, modele_sequence, pentes, points_de_lecture, roulis_depuis_devers,
};
use commun::*;
use serde_json::Value;

fn fichier() -> Value {
    lire_cas(include_str!("references/sol_vehicule.json"))
}

fn altitudes(v: &Value) -> Vec<Option<f64>> {
    v.as_array()
        .expect("liste")
        .iter()
        .map(option_nombre)
        .collect()
}

#[test]
fn points_de_lecture_comme_python() {
    let fichier = fichier();
    let mut ecarts = Ecarts::default();
    for c in cas(&fichier, "points_de_lecture") {
        let e = &c["entree"];
        let points = points_de_lecture(lon_lat(e), nombre(&e["cap"]));
        let attendus = c["sortie"].as_array().expect("liste");
        assert_eq!(points.len(), attendus.len());
        for (p, a) in points.into_iter().zip(attendus) {
            ecarts.comparer_lon_lat(p, a);
        }
    }
    ecarts.afficher("sol_vehicule::points_de_lecture");
}

#[test]
fn pentes_comme_python() {
    let fichier = fichier();
    let mut ecarts = Ecarts::default();
    let (mut avec_plan, mut sans_plan) = (0, 0);
    for c in cas(&fichier, "pentes") {
        let obtenu = pentes(&altitudes(&c["entree"]["altitudes"]));
        match (obtenu, c["sortie"].is_null()) {
            (Some((pente, devers)), false) => {
                ecarts.comparer("pente (°)", pente, nombre(&c["sortie"]["pente"]), ANGLE);
                ecarts.comparer("dévers (°)", devers, nombre(&c["sortie"]["devers"]), ANGLE);
                avec_plan += 1;
            }
            (None, true) => sans_plan += 1,
            (obtenu, _) => panic!("{obtenu:?} au lieu de {} pour {}", c["sortie"], c["entree"]),
        }
    }
    assert!(avec_plan > 0 && sans_plan > 0);
    ecarts.afficher("sol_vehicule::pentes");
}

#[test]
fn roulis_comme_python() {
    let fichier = fichier();
    let mut ecarts = Ecarts::default();
    for c in cas(&fichier, "roulis_depuis_devers") {
        ecarts.comparer(
            "roulis (°)",
            roulis_depuis_devers(nombre(&c["entree"]["devers"])),
            nombre(&c["sortie"]),
            ANGLE,
        );
    }
    ecarts.afficher("sol_vehicule::roulis_depuis_devers");
}

#[test]
fn modele_sequence_comme_python() {
    let fichier = fichier();
    let mut ecarts = Ecarts::default();
    let (mut acceptes, mut refuses) = (0, 0);
    for c in cas(&fichier, "modele_sequence") {
        let observations: Vec<Observation> = c["entree"]["observations"]
            .as_array()
            .expect("liste")
            .iter()
            .map(|o| Observation {
                cap: nombre(&o["cap"]),
                verticale_vraie: vecteur(&o["verticale_vraie"]),
                pente: nombre(&o["pente"]),
                devers: nombre(&o["devers"]),
            })
            .collect();
        match (modele_sequence(&observations), c["sortie"].is_null()) {
            (Some(m), false) => {
                let s = &c["sortie"];
                ecarts.comparer(
                    "décalage du tangage (°)",
                    m.decalage_tangage,
                    nombre(&s["decalage_tangage"]),
                    ANGLE,
                );
                ecarts.comparer(
                    "décalage du roulis (°)",
                    m.decalage_roulis,
                    nombre(&s["decalage_roulis"]),
                    ANGLE,
                );
                ecarts.comparer("sigma (°)", m.sigma, nombre(&s["sigma"]), ANGLE);
                ecarts.comparer(
                    "sigma du tangage (°)",
                    m.sigma_tangage,
                    nombre(&s["sigma_tangage"]),
                    ANGLE,
                );
                ecarts.comparer(
                    "sigma du roulis (°)",
                    m.sigma_roulis,
                    nombre(&s["sigma_roulis"]),
                    ANGLE,
                );
                assert_eq!(m.nombre_photos as u64, s["nombre_photos"].as_u64().unwrap());
                acceptes += 1;
            }
            (None, true) => refuses += 1,
            (obtenu, _) => panic!("{obtenu:?} au lieu de {} pour {}", c["sortie"], c["entree"]),
        }
    }
    assert!(acceptes > 0 && refuses > 0);
    ecarts.afficher("sol_vehicule::modele_sequence");
}
