// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Inclinaison : mêmes résultats que `py/core/calibration.py` (cas de `tests/references/inclinaison.json`).

mod commun;

use coeur::inclinaison::{angles, composantes, incliner, redresser, verticale_depuis_composantes};
use commun::*;

fn fichier() -> serde_json::Value {
    lire_cas(include_str!("references/inclinaison.json"))
}

#[test]
fn angles_comme_python() {
    let fichier = fichier();
    let mut ecarts = Ecarts::default();
    for c in cas(&fichier, "angles") {
        let (cap, elevation) = angles(vecteur(&c["entree"]));
        ecarts.comparer_cap("cap (°)", cap, nombre(&c["sortie"]["cap"]), ANGLE);
        ecarts.comparer(
            "élévation (°)",
            elevation,
            nombre(&c["sortie"]["elevation"]),
            ANGLE,
        );
    }
    ecarts.afficher("inclinaison::angles");
}

#[test]
fn composantes_comme_python() {
    let fichier = fichier();
    let mut ecarts = Ecarts::default();
    for c in cas(&fichier, "composantes") {
        let e = &c["entree"];
        let (avant, droite) = composantes(vecteur(&e["verticale"]), nombre(&e["cap"]));
        ecarts.comparer("avant (°)", avant, nombre(&c["sortie"]["avant"]), ANGLE);
        ecarts.comparer("droite (°)", droite, nombre(&c["sortie"]["droite"]), ANGLE);
    }
    ecarts.afficher("inclinaison::composantes");
}

#[test]
fn verticale_depuis_composantes_comme_python() {
    let fichier = fichier();
    let mut ecarts = Ecarts::default();
    for c in cas(&fichier, "verticale_depuis_composantes") {
        let e = &c["entree"];
        let verticale = verticale_depuis_composantes(
            nombre(&e["avant"]),
            nombre(&e["droite"]),
            nombre(&e["cap"]),
        );
        ecarts.comparer_vecteur("verticale", &verticale, &c["sortie"], SANS_UNITE);
    }
    ecarts.afficher("inclinaison::verticale_depuis_composantes");
}

#[test]
fn redresser_et_incliner_comme_python() {
    let fichier = fichier();
    let mut ecarts = Ecarts::default();
    for (fonction, nom) in [
        (redresser as fn(_, _, _) -> _, "redresser"),
        (incliner, "incliner"),
    ] {
        for c in cas(&fichier, nom) {
            let e = &c["entree"];
            let (cap, elevation) = fonction(
                vecteur(&e["verticale"]),
                nombre(&e["cap"]),
                nombre(&e["elevation"]),
            );
            ecarts.comparer_cap("cap (°)", cap, nombre(&c["sortie"]["cap"]), ANGLE);
            ecarts.comparer(
                "élévation (°)",
                elevation,
                nombre(&c["sortie"]["elevation"]),
                ANGLE,
            );
        }
    }
    ecarts.afficher("inclinaison::redresser, incliner");
}
