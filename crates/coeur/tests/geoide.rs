// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Géoïde RAF20 : mêmes résultats que `py/geoid.py` (cas de `tests/references/geoide.json`).

mod commun;

use coeur::geoide::{Grille, altitude_ngf, ondulation};
use commun::*;

/// Ondulation et altitude : mêmes opérations des deux côtés sur les mêmes valeurs 32 bits, seuls les arrondis
/// d'une addition ou d'une multiplication peuvent différer (1e-9 m laisse de la marge sans cacher une erreur).
const TOLERANCE: f64 = 1e-9;

fn fichier() -> serde_json::Value {
    lire_cas(include_str!("references/geoide.json"))
}

#[test]
fn ondulation_comme_python() {
    let fichier = fichier();
    let mut ecarts = Ecarts::default();
    let (mut dans_la_grille, mut hors_grille) = (0, 0);
    for c in cas(&fichier, "ondulation") {
        let e = &c["entree"];
        let n = ondulation(nombre(&e["lon"]), nombre(&e["lat"]));
        ecarts.comparer_option("ondulation (m)", n, &c["sortie"], TOLERANCE);
        if n.is_some() {
            dans_la_grille += 1;
        } else {
            hors_grille += 1;
        }
    }
    assert!(dans_la_grille > 0 && hors_grille > 0);
    ecarts.afficher("geoide::ondulation");
}

#[test]
fn altitude_ngf_comme_python() {
    let fichier = fichier();
    let mut ecarts = Ecarts::default();
    for c in cas(&fichier, "altitude_ngf") {
        let e = &c["entree"];
        let h = altitude_ngf(
            nombre(&e["lon"]),
            nombre(&e["lat"]),
            nombre(&e["ellipsoidale"]),
        );
        ecarts.comparer_option("altitude NGF (m)", h, &c["sortie"], TOLERANCE);
    }
    ecarts.afficher("geoide::altitude_ngf");
}

#[test]
fn fichiers_refuses_avec_le_message_de_python() {
    let fichier = fichier();
    for c in cas(&fichier, "refus") {
        let octets: Vec<u8> = nombres(&c["entree"]["octets"])
            .iter()
            .map(|&b| b as u8)
            .collect();
        let erreur = Grille::decoder(&octets).err().expect("fichier refusé");
        assert_eq!(erreur.to_string(), c["erreur"].as_str().unwrap());
    }
}
