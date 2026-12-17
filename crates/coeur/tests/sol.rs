// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Sol : mêmes résultats que `py/core/ground.py` (cas de `tests/references/sol.json`).

mod commun;

use coeur::sol::{ancrer, intersecter, profil_plat};
use commun::*;

fn fichier() -> serde_json::Value {
    lire_cas(include_str!("references/sol.json"))
}

#[test]
fn profil_plat_comme_python() {
    let fichier = fichier();
    for c in cas(&fichier, "profil_plat") {
        assert_eq!(profil_plat(), profil(&c["sortie"]));
    }
}

#[test]
fn intersecter_comme_python() {
    let fichier = fichier();
    let mut ecarts = Ecarts::default();
    let (mut reussis, mut erreurs) = (0, 0);
    for c in cas(&fichier, "intersecter") {
        let e = &c["entree"];
        let resultat = intersecter(
            &profil(&e["profil"]),
            nombre(&e["hauteur_camera"]),
            nombre(&e["elevation"]),
        );
        match (resultat, c["erreur"].as_str()) {
            (Ok((distance, altitude)), None) => {
                ecarts.comparer(
                    "distance (m)",
                    distance,
                    nombre(&c["sortie"]["distance"]),
                    LONGUEUR,
                );
                ecarts.comparer(
                    "altitude (m)",
                    altitude,
                    nombre(&c["sortie"]["altitude"]),
                    LONGUEUR,
                );
                reussis += 1;
            }
            (Err(erreur), Some(message)) => {
                assert_eq!(erreur.to_string(), message);
                erreurs += 1;
            }
            (resultat, attendu) => panic!("{resultat:?} au lieu de {attendu:?} pour {e}"),
        }
    }
    assert!(reussis > 0 && erreurs > 0);
    ecarts.afficher("sol::intersecter");
}

#[test]
fn ancrer_comme_python() {
    let fichier = fichier();
    let mut ecarts = Ecarts::default();
    for c in cas(&fichier, "ancrer") {
        let e = &c["entree"];
        let obtenu = ancrer(&profil(&e["profil"]), option_nombre(&e["altitude_sol"]));
        let attendu = profil(&c["sortie"]);
        assert_eq!(obtenu.len(), attendu.len());
        for (o, a) in obtenu.iter().zip(attendu) {
            assert_eq!(o.0, a.0);
            ecarts.comparer("altitude (m)", o.1, a.1, LONGUEUR);
        }
    }
    ecarts.afficher("sol::ancrer");
}
