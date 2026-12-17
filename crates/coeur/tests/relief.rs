// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Relief : mêmes résultats que `py/core/relief.py` (cas de `tests/references/relief.json`).

mod commun;

use coeur::relief::{diagnostiquer, noeuds, points_de_lecture};
use commun::*;
use serde_json::Value;

fn fichier() -> Value {
    lire_cas(include_str!("references/relief.json"))
}

/// Les valeurs du Python sont arrondies à 1e-10 près à l'écriture.
const TOLERANCE_NOEUD: f64 = 1e-9;

#[test]
fn noeuds_comme_python() {
    let fichier = fichier();
    let mut ecarts = Ecarts::default();
    for c in cas(&fichier, "noeuds") {
        let obtenus = noeuds(nombre(&c["entree"]["cap"]));
        let attendus = c["sortie"].as_array().expect("liste");
        assert_eq!(obtenus.len(), attendus.len(), "cap {}", c["entree"]["cap"]);
        for (n, a) in obtenus.iter().zip(attendus) {
            ecarts.comparer("est (m)", n.est, nombre(&a[0]), TOLERANCE_NOEUD);
            ecarts.comparer("nord (m)", n.nord, nombre(&a[1]), TOLERANCE_NOEUD);
            ecarts.comparer("en long (m)", n.en_long, nombre(&a[2]), TOLERANCE_NOEUD);
            ecarts.comparer(
                "en travers (m)",
                n.en_travers,
                nombre(&a[3]),
                TOLERANCE_NOEUD,
            );
        }
    }
    ecarts.afficher("relief::noeuds");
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
    ecarts.afficher("relief::points_de_lecture");
}

#[test]
fn diagnostic_comme_python() {
    let fichier = fichier();
    let mut ecarts = Ecarts::default();
    for c in cas(&fichier, "diagnostiquer") {
        let e = &c["entree"];
        let altitudes: Vec<Option<f64>> = e["altitudes"]
            .as_array()
            .expect("liste")
            .iter()
            .map(option_nombre)
            .collect();
        let d = diagnostiquer(nombre(&e["cap"]), &altitudes);
        let s = &c["sortie"];
        ecarts.comparer(
            "part reçue",
            d.part_recue,
            nombre(&s["part_recue"]),
            SANS_UNITE,
        );
        ecarts.comparer_option(
            "écart au plan (m)",
            d.ecart_plan,
            &s["ecart_plan"],
            LONGUEUR,
        );
        ecarts.comparer_option("pente (%)", d.pente, &s["pente"], SANS_UNITE);
        ecarts.comparer_option("rupture (°)", d.rupture, &s["rupture"], ANGLE);
        let attendues: Vec<&str> = s["raisons"]
            .as_array()
            .expect("liste")
            .iter()
            .map(|r| r.as_str().expect("texte"))
            .collect();
        assert_eq!(d.raisons, attendues, "entrée {e}");
    }
    ecarts.afficher("relief::diagnostiquer");
}
