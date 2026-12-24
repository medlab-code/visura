// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Calage : mêmes résultats que `py/core/calibration.py`, classe `Calibration` (cas de `tests/references/calage.json` :
//! séquences de photos entières, `tilt` et `untilted`, `lidar` faux pour un pont, verticales à seuil élargi par le
//! crochet `loose_tilt`).

mod commun;

use coeur::calage::{Calage, PhotoCalage};
use coeur::relief::Diagnostic;
use coeur::sol_vehicule::{SolVehicule, SourceSol};
use coeur::verticales::Verticales;
use commun::*;
use serde_json::Value;

fn fichier() -> Value {
    lire_cas(include_str!("references/calage.json"))
}

/// Les champs de `Verticales` que le calage n'utilise pas sont remplis à vide.
fn verticales(v: &Value) -> Option<Verticales> {
    if v.is_null() {
        return None;
    }
    Some(Verticales {
        verticale_vraie: vecteur(&v["verticale_vraie"]),
        inclinaison: 0.0,
        vers_cap: 0.0,
        dispersion: 0.0,
        nombre_segments: 0,
        sigma: nombre(&v["sigma"]),
        aretes: 0,
        plus_grand_vide: 0.0,
        sigma_tangage: 0.0,
        sigma_roulis: 0.0,
        raison_fragile: v["fragile"]
            .as_bool()
            .unwrap_or(false)
            .then(|| "fragile".to_owned()),
    })
}

fn photo(p: &Value) -> PhotoCalage {
    PhotoCalage {
        sequence: p["sequence"].as_str().map(str::to_string),
        cap: nombre(&p["cap"]),
        verticales: verticales(&p["verticales"]),
        verticales_elargies: verticales(&p["verticales_elargies"]),
        sol: (!p["sol"].is_null()).then(|| SolVehicule {
            pente: nombre(&p["sol"]["pente"]),
            devers: nombre(&p["sol"]["devers"]),
            source: match p["sol"]["source"].as_str() {
                Some("LidarHd") => SourceSol::LidarHd,
                _ => SourceSol::RgeAlti,
            },
        }),
        relief: p["relief_raisons"].as_array().map(|raisons| Diagnostic {
            part_recue: 1.0,
            ecart_plan: None,
            pente: None,
            rupture: None,
            raisons: raisons
                .iter()
                .map(|r| r.as_str().unwrap().to_string())
                .collect(),
        }),
    }
}

#[test]
fn calage_comme_python() {
    let fichier = fichier();
    let mut ecarts = Ecarts::default();
    let (mut calees, mut non_calees) = (0, 0);
    for scene in cas(&fichier, "scenes") {
        let mut calage = Calage {
            sur_un_pont: scene["sur_un_pont"].as_bool().unwrap(),
            ..Calage::default()
        };
        for p in scene["photos"].as_array().unwrap() {
            calage
                .photos
                .insert(p["id"].as_str().unwrap().to_string(), photo(p));
        }
        let directions: Vec<(f64, f64)> = scene["directions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| (nombre(&d[0]), nombre(&d[1])))
            .collect();
        for p in scene["photos"].as_array().unwrap() {
            let id = p["id"].as_str().unwrap();
            let attendu = &scene["sortie"][id];
            match (calage.inclinaison(id), attendu["inclinaison"].is_null()) {
                (Some(i), false) => {
                    let a = &attendu["inclinaison"];
                    assert_eq!(i.source.nom(), a["source"].as_str().unwrap(), "photo {id}");
                    ecarts.comparer_vecteur(
                        "verticale vraie",
                        &i.verticale_vraie,
                        &a["verticale_vraie"],
                        SANS_UNITE,
                    );
                    ecarts.comparer(
                        "inclinaison (°)",
                        i.inclinaison,
                        nombre(&a["inclinaison"]),
                        ANGLE,
                    );
                    ecarts.comparer_cap(
                        "cap vers lequel elle penche (°)",
                        i.vers_cap,
                        nombre(&a["vers_cap"]),
                        ANGLE,
                    );
                    ecarts.comparer("sigma (°)", i.sigma, nombre(&a["sigma"]), ANGLE);
                    calees += 1;
                }
                (None, true) => non_calees += 1,
                (obtenue, _) => panic!(
                    "{obtenue:?} au lieu de {} pour la photo {id}",
                    attendu["inclinaison"]
                ),
            }
            for (k, &(cap, elevation)) in directions.iter().enumerate() {
                for (cle, obtenue) in [
                    ("redressees", calage.redresser(id, cap, elevation)),
                    ("inclinees", calage.incliner(id, cap, elevation)),
                ] {
                    let a = &attendu[cle][k];
                    ecarts.comparer_cap("cap des directions (°)", obtenue.0, nombre(&a[0]), ANGLE);
                    ecarts.comparer(
                        "élévation des directions (°)",
                        obtenue.1,
                        nombre(&a[1]),
                        ANGLE,
                    );
                }
            }
        }
    }
    assert!(calees > 0 && non_calees > 0);
    ecarts.afficher("calage::Calage");
}
