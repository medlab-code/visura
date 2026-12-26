// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Triangulation : mêmes résultats que `py/core/triangulation.py` (cas de `tests/references/triangulation.json`).

mod commun;

use std::collections::BTreeMap;

use coeur::triangulation::{
    AltitudeSol, Methode, OrigineSol, Visee, angle_de_croisement, erreur_de_cap, trianguler,
    trianguler_3d, visees_utilisables_en_3d,
};
use commun::*;
use serde_json::Value;

/// Visées presque parallèles : en dessous de cet angle (degrés), le dernier arrondi d'un cap déplace l'écart rapporté de
/// 3e-9 et la covariance d'un milliardième de sa valeur ; les tolérances y sont élargies.
const ANGLE_PRESQUE_PARALLELE: f64 = 0.5;
const ECART_PRESQUE_PARALLELE: f64 = 1e-7;
const COVARIANCE_PRESQUE_PARALLELE: f64 = 1e-8;

fn fichier() -> Value {
    lire_cas(include_str!("references/triangulation.json"))
}

fn visee(v: &Value) -> Visee {
    Visee {
        precision_gps: option_nombre(&v["accuracy"]),
        cap_precis: v["precise"].as_bool().unwrap_or(false),
        erreur_cap: option_nombre(&v["heading_error"]),
        sequence: v["sequence"].as_str().map(str::to_string),
        inclinaison: option_nombre(&v["elev"]),
        altitude: option_nombre(&v["alt"]),
        erreur_inclinaison: option_nombre(&v["elev_error"]),
        altitude_sol: option_nombre(&v["ground"]),
        dispersion_sol: option_nombre(&v["ground_spread"]),
        ..Visee::new(lon_lat(v), nombre(&v["heading"]))
    }
}

fn visees(v: &Value) -> Vec<Visee> {
    v.as_array().expect("visées").iter().map(visee).collect()
}

/// Altitude du sol lue au point : un nombre (MNT LiDAR HD) ou `[altitude, incertitude]` (autre source).
fn altitude_sol(v: &Value) -> Option<AltitudeSol> {
    match v {
        Value::Null => None,
        Value::Array(paire) => Some(AltitudeSol {
            altitude: nombre(&paire[0]),
            incertitude: nombre(&paire[1]),
        }),
        nombre_seul => Some(AltitudeSol::lidar(nombre(nombre_seul))),
    }
}

#[test]
fn trianguler_comme_python() {
    let fichier = fichier();
    let mut ecarts = Ecarts::default();
    let mut repartition: BTreeMap<String, usize> = BTreeMap::new();
    for c in cas(&fichier, "trianguler") {
        let e = &c["entree"];
        let resultat = trianguler(
            &visees(&e["visees"]),
            e["au_sol"].as_bool().unwrap(),
            altitude_sol(&e["altitude_sol"]),
        );
        let nom = match (&resultat, c["erreur"].as_str()) {
            (Ok(r), None) => {
                comparer_resultat(&mut ecarts, r, &c["sortie"]);
                format!("{:?}", r.methode)
            }
            (Err(erreur), Some(message)) => {
                assert_eq!(erreur.to_string(), message, "entrée {e}");
                "erreur".to_string()
            }
            (resultat, attendu) => panic!("{resultat:?} au lieu de {attendu:?} pour {e}"),
        };
        *repartition.entry(nom).or_default() += 1;
    }
    for nom in ["Plan", "Espace", "erreur"] {
        assert!(
            repartition.get(nom).copied().unwrap_or(0) > 0,
            "aucun cas {nom}"
        );
    }
    eprintln!("triangulation::trianguler : répartition {repartition:?}");
    ecarts.afficher("triangulation::trianguler");
}

fn comparer_resultat(ecarts: &mut Ecarts, r: &coeur::triangulation::Triangulation, s: &Value) {
    let presque_paralleles = nombre(&s["angle"]) < ANGLE_PRESQUE_PARALLELE;
    let (tolerance_ecart, covariance_relative) = if presque_paralleles {
        (ECART_PRESQUE_PARALLELE, COVARIANCE_PRESQUE_PARALLELE)
    } else {
        (SANS_UNITE, 0.0)
    };
    ecarts.comparer_lon_lat(r.position, s);
    ecarts.comparer(
        "écart rapporté à l'erreur attendue (sans unité)",
        r.ecart,
        nombre(&s["ecart"]),
        tolerance_ecart,
    );
    ecarts.comparer_option("altitude (m)", r.altitude, &s["altitude"], LONGUEUR);
    let methode = match r.methode {
        Methode::Plan => "plan",
        Methode::Espace => "3d",
    };
    assert_eq!(Some(methode), s["methode"].as_str());
    let origine = r.origine_sol.map(|o| match o {
        OrigineSol::LueAuPoint => "lidar",
        OrigineSol::Photos => "photos",
    });
    assert_eq!(origine, s["origine_sol"].as_str());
    ecarts.comparer_vecteur("distances (m)", &r.distances, &s["distances"], LONGUEUR);
    ecarts.comparer("angle (°)", r.angle, nombre(&s["angle"]), ANGLE);
    ecarts.comparer("écart moyen (m)", r.rms, nombre(&s["rms"]), LONGUEUR);
    // Écart voulu : en 3D, l'incertitude du site ne compte pas l'erreur de cap commune à une séquence et peut passer sous
    // `incertitude_relative` ; Visura prend alors celle-ci.
    match (r.methode, r.incertitude_relative, s["incertitude"].as_f64()) {
        (Methode::Espace, Some(relative), Some(du_site)) if relative > du_site => {
            assert_eq!(r.incertitude, Some(relative));
        }
        _ => ecarts.comparer_option(
            "incertitude (m)",
            r.incertitude,
            &s["incertitude"],
            LONGUEUR,
        ),
    }
    match (&r.covariance, s["covariance"].is_null()) {
        (Some(c), false) => {
            let plus_grande = nombres(&s["covariance"])
                .iter()
                .fold(0.0, |m: f64, v| m.max(v.abs()));
            let tolerance = LONGUEUR.max(covariance_relative * plus_grande);
            ecarts.comparer_vecteur("covariance (m²)", c, &s["covariance"], tolerance)
        }
        (None, true) => {}
        (c, _) => panic!("covariance {c:?} au lieu de {}", s["covariance"]),
    }
    ecarts.comparer("précision GPS (m)", r.gps, nombre(&s["gps"]), LONGUEUR);
    assert_eq!(Some(r.gps_suppose), s["gps_suppose"].as_bool());
    ecarts.comparer_option(
        "inclinaison commune (m)",
        r.inclinaison_commune,
        &s["inclinaison_commune"],
        LONGUEUR,
    );
}

#[test]
fn trianguler_3d_comme_python() {
    let fichier = fichier();
    let mut ecarts = Ecarts::default();
    let (mut resolus, mut singuliers) = (0, 0);
    for c in cas(&fichier, "trianguler_3d") {
        let e = &c["entree"];
        let solution = trianguler_3d(
            &visees(&e["visees"]),
            e["au_sol"].as_bool().unwrap(),
            altitude_sol(&e["altitude_sol"]),
        );
        match (solution, c["sortie"].is_null()) {
            (Some(r), false) => {
                let s = &c["sortie"];
                ecarts.comparer("x (m)", r.x, nombre(&s["x"]), LONGUEUR);
                ecarts.comparer("y (m)", r.y, nombre(&s["y"]), LONGUEUR);
                ecarts.comparer("z (m)", r.z, nombre(&s["z"]), LONGUEUR);
                for (ligne, attendue) in
                    r.covariance.iter().zip(s["covariance"].as_array().unwrap())
                {
                    ecarts.comparer_vecteur("covariance 3D (m²)", ligne, attendue, LONGUEUR);
                }
                ecarts.comparer_vecteur("distances (m)", &r.distances, &s["distances"], LONGUEUR);
                let origine = nombres(&s["origine"]);
                ecarts.comparer(
                    "longitude de l'origine",
                    r.origine.lon,
                    origine[0],
                    DEGRES_LON_LAT,
                );
                ecarts.comparer(
                    "latitude de l'origine",
                    r.origine.lat,
                    origine[1],
                    DEGRES_LON_LAT,
                );
                resolus += 1;
            }
            (None, true) => singuliers += 1,
            (r, _) => panic!("{r:?} au lieu de {} pour {e}", c["sortie"]),
        }
    }
    assert!(resolus > 0 && singuliers > 0);
    ecarts.afficher("triangulation::trianguler_3d");
}

#[test]
fn utilisables_en_3d_comme_python() {
    let fichier = fichier();
    let (mut oui, mut non) = (0, 0);
    for c in cas(&fichier, "visees_utilisables_en_3d") {
        let e = &c["entree"];
        let utilisable = visees_utilisables_en_3d(
            &visees(&e["visees"]),
            e["au_sol"].as_bool().unwrap(),
            altitude_sol(&e["altitude_sol"]),
        );
        assert_eq!(Some(utilisable), c["sortie"].as_bool(), "entrée {e}");
        if utilisable { oui += 1 } else { non += 1 }
    }
    assert!(oui > 0 && non > 0);
}

#[test]
fn angle_de_croisement_comme_python() {
    let fichier = fichier();
    let mut ecarts = Ecarts::default();
    for c in cas(&fichier, "angle_de_croisement") {
        let e = &c["entree"];
        let angle = angle_de_croisement(nombre(&e["cap1"]), nombre(&e["cap2"]));
        ecarts.comparer("angle (°)", angle, nombre(&c["sortie"]), ANGLE);
    }
    ecarts.afficher("triangulation::angle_de_croisement");
}

#[test]
fn erreur_de_cap_comme_python() {
    let fichier = fichier();
    let mut ecarts = Ecarts::default();
    for c in cas(&fichier, "erreur_de_cap") {
        let erreur = erreur_de_cap(&visee(&c["entree"]));
        ecarts.comparer("erreur de cap (°)", erreur, nombre(&c["sortie"]), ANGLE);
    }
    ecarts.afficher("triangulation::erreur_de_cap");
}
