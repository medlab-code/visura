// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Points 3D : mêmes résultats que `py/core/geometry.py` (cas de `tests/references/points.json`).

mod commun;

use coeur::points::{
    PlanDeMesure, au_sol, camera, decomposer, direction, plan_face_camera, plan_vertical,
    sur_le_plan, vers_geographique_3d,
};
use commun::*;
use serde_json::Value;

fn fichier() -> Value {
    lire_cas(include_str!("references/points.json"))
}

/// Compare un résultat à la sortie ou au message d'erreur du cas ; rend vrai si c'était un succès.
fn resultat_attendu<T, E: ToString>(
    resultat: Result<T, E>,
    c: &Value,
    verifier: impl FnOnce(T, &Value),
) -> bool {
    match (resultat, c["erreur"].as_str()) {
        (Ok(valeur), None) => {
            verifier(valeur, &c["sortie"]);
            true
        }
        (Err(erreur), Some(message)) => {
            assert_eq!(erreur.to_string(), message, "entrée {}", c["entree"]);
            false
        }
        (Ok(_), Some(message)) => panic!(
            "succès au lieu de l'erreur « {message} » pour {}",
            c["entree"]
        ),
        (Err(erreur), None) => panic!(
            "erreur « {} » inattendue pour {}",
            erreur.to_string(),
            c["entree"]
        ),
    }
}

/// Paramètres communs des fonctions qui prennent un clic.
fn parametres_clic(e: &Value) -> (coeur::sol::Clic, f64, geo::geodesie::LonLat, Option<f64>) {
    let origine = nombres(&e["origine"]);
    (
        clic(&e["clic"]),
        nombre(&e["hauteur_camera"]),
        point_lon_lat(origine[0], origine[1]),
        option_nombre(&e["altitude_sol"]),
    )
}

#[test]
fn direction_comme_python() {
    let fichier = fichier();
    let mut ecarts = Ecarts::default();
    for c in cas(&fichier, "direction") {
        let e = &c["entree"];
        let d = direction(nombre(&e["cap"]), nombre(&e["elevation"]));
        ecarts.comparer_vecteur("direction (sans unité)", &d, &c["sortie"], SANS_UNITE);
    }
    ecarts.afficher("points::direction");
}

#[test]
fn vers_geographique_3d_comme_python() {
    let fichier = fichier();
    let mut ecarts = Ecarts::default();
    for c in cas(&fichier, "vers_geographique_3d") {
        let e = &c["entree"];
        let origine = nombres(&e["origine"]);
        let (position, altitude) =
            vers_geographique_3d(vecteur(&e["point"]), point_lon_lat(origine[0], origine[1]));
        ecarts.comparer_lon_lat(position, &c["sortie"]);
        ecarts.comparer(
            "altitude (m)",
            altitude,
            nombre(&c["sortie"]["altitude"]),
            LONGUEUR,
        );
    }
    ecarts.afficher("points::vers_geographique_3d");
}

#[test]
fn camera_comme_python() {
    let fichier = fichier();
    let mut ecarts = Ecarts::default();
    for c in cas(&fichier, "camera") {
        let (clic, hauteur, origine, altitude_sol) = parametres_clic(&c["entree"]);
        let (centre, dir) = camera(&clic, hauteur, origine, altitude_sol);
        ecarts.comparer_vecteur("centre (m)", &centre, &c["sortie"]["centre"], LONGUEUR);
        ecarts.comparer_vecteur(
            "direction (sans unité)",
            &dir,
            &c["sortie"]["direction"],
            SANS_UNITE,
        );
    }
    ecarts.afficher("points::camera");
}

#[test]
fn au_sol_comme_python() {
    let fichier = fichier();
    let mut ecarts = Ecarts::default();
    let (mut reussis, mut erreurs) = (0, 0);
    for c in cas(&fichier, "au_sol") {
        let (clic, hauteur, origine, altitude_sol) = parametres_clic(&c["entree"]);
        let resultat = au_sol(&clic, hauteur, origine, altitude_sol);
        let reussi = resultat_attendu(resultat, c, |(point, incidence), s| {
            ecarts.comparer_vecteur("point (m)", &point, &s["point"], LONGUEUR);
            ecarts.comparer("incidence (°)", incidence, nombre(&s["incidence"]), ANGLE);
        });
        if reussi { reussis += 1 } else { erreurs += 1 }
    }
    assert!(reussis > 0 && erreurs > 0);
    ecarts.afficher("points::au_sol");
}

#[test]
fn sur_le_plan_comme_python() {
    let fichier = fichier();
    let mut ecarts = Ecarts::default();
    let (mut reussis, mut erreurs) = (0, 0);
    for c in cas(&fichier, "sur_le_plan") {
        let e = &c["entree"];
        let (clic, hauteur, origine, altitude_sol) = parametres_clic(e);
        let plan = PlanDeMesure {
            point: vecteur(&e["plan"]["point"]),
            normale: vecteur(&e["plan"]["normale"]),
        };
        let resultat = sur_le_plan(&clic, hauteur, origine, &plan, altitude_sol);
        let reussi = resultat_attendu(resultat, c, |(point, incidence), s| {
            ecarts.comparer_vecteur("point (m)", &point, &s["point"], LONGUEUR);
            ecarts.comparer("incidence (°)", incidence, nombre(&s["incidence"]), ANGLE);
        });
        if reussi { reussis += 1 } else { erreurs += 1 }
    }
    assert!(reussis > 0 && erreurs > 0);
    ecarts.afficher("points::sur_le_plan");
}

#[test]
fn plans_comme_python() {
    let fichier = fichier();
    let mut ecarts = Ecarts::default();
    let mut erreurs = 0;
    for c in cas(&fichier, "plan_vertical") {
        let e = &c["entree"];
        let resultat = plan_vertical(vecteur(&e["a"]), vecteur(&e["b"]));
        let reussi = resultat_attendu(resultat, c, |plan, s| {
            ecarts.comparer_vecteur("point du plan (m)", &plan.point, &s["point"], LONGUEUR);
            ecarts.comparer_vecteur("normale (m)", &plan.normale, &s["normale"], LONGUEUR);
        });
        erreurs += usize::from(!reussi);
    }
    for c in cas(&fichier, "plan_face_camera") {
        let e = &c["entree"];
        let resultat = plan_face_camera(vecteur(&e["camera"]), vecteur(&e["point"]));
        let reussi = resultat_attendu(resultat, c, |plan, s| {
            ecarts.comparer_vecteur("point du plan (m)", &plan.point, &s["point"], LONGUEUR);
            ecarts.comparer_vecteur("normale (m)", &plan.normale, &s["normale"], LONGUEUR);
        });
        erreurs += usize::from(!reussi);
    }
    assert!(erreurs > 0);
    ecarts.afficher("points::plans");
}

#[test]
fn decomposer_comme_python() {
    let fichier = fichier();
    let mut ecarts = Ecarts::default();
    for c in cas(&fichier, "decomposer") {
        let e = &c["entree"];
        let d = decomposer(vecteur(&e["p"]), vecteur(&e["q"]), option_nombre(&e["axe"]));
        let s = &c["sortie"];
        ecarts.comparer(
            "distance 3D (m)",
            d.distance_3d,
            nombre(&s["distance_3d"]),
            LONGUEUR,
        );
        ecarts.comparer(
            "horizontale (m)",
            d.horizontale,
            nombre(&s["horizontale"]),
            LONGUEUR,
        );
        ecarts.comparer(
            "verticale (m)",
            d.verticale,
            nombre(&s["verticale"]),
            LONGUEUR,
        );
        ecarts.comparer_option("le long (m)", d.le_long, &s["le_long"], LONGUEUR);
        ecarts.comparer_option("en travers (m)", d.en_travers, &s["en_travers"], LONGUEUR);
    }
    ecarts.afficher("points::decomposer");
}
