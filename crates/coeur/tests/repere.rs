// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Repère local : mêmes résultats que `py/core/triangulation.py` (cas de `tests/references/repere.json`).

mod commun;

use coeur::repere::{PointLocal, decaler, vers_geographique, vers_local};
use commun::*;

fn fichier() -> serde_json::Value {
    lire_cas(include_str!("references/repere.json"))
}

#[test]
fn vers_local_comme_python() {
    let fichier = fichier();
    let mut ecarts = Ecarts::default();
    for c in cas(&fichier, "vers_local") {
        let e = &c["entree"];
        let p = vers_local(
            lon_lat(e),
            point_lon_lat(nombre(&e["lon0"]), nombre(&e["lat0"])),
        );
        ecarts.comparer("est (m)", p.est, nombre(&c["sortie"]["est"]), LONGUEUR);
        ecarts.comparer("nord (m)", p.nord, nombre(&c["sortie"]["nord"]), LONGUEUR);
    }
    ecarts.afficher("repere::vers_local");
}

#[test]
fn vers_geographique_comme_python() {
    let fichier = fichier();
    let mut ecarts = Ecarts::default();
    for c in cas(&fichier, "vers_geographique") {
        let e = &c["entree"];
        let point = PointLocal {
            est: nombre(&e["est"]),
            nord: nombre(&e["nord"]),
        };
        let p = vers_geographique(point, point_lon_lat(nombre(&e["lon0"]), nombre(&e["lat0"])));
        ecarts.comparer_lon_lat(p, &c["sortie"]);
    }
    ecarts.afficher("repere::vers_geographique");
}

#[test]
fn decaler_comme_python() {
    let fichier = fichier();
    let mut ecarts = Ecarts::default();
    for c in cas(&fichier, "decaler") {
        let e = &c["entree"];
        let p = decaler(lon_lat(e), nombre(&e["cap"]), nombre(&e["distance"]));
        ecarts.comparer_lon_lat(p, &c["sortie"]);
    }
    ecarts.afficher("repere::decaler");
}
