// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Verticales : mêmes résultats que `py/web_tilt.py` et `py/core/autotilt.py` (cas de
//! `tests/references/verticales.json`, segments synthétiques passés à `web_tilt.estimate`), plus un essai à réponse
//! connue sur une petite bande synthétique d'une caméra penchée.

mod commun;

use coeur::decodage::Bande;
use coeur::inclinaison::{composantes, redresser, verticale_depuis_composantes};
use coeur::verticales::{
    Estimation, Segment, Verticales, estimer, estimer_bande, estimer_segments,
};
use commun::*;
use serde_json::Value;

fn fichier() -> Value {
    lire_cas(include_str!("references/verticales.json"))
}

fn segments(v: &Value) -> Vec<Segment> {
    v.as_array()
        .expect("liste")
        .iter()
        .map(|s| Segment {
            bas: (nombre(&s[0][0]), nombre(&s[0][1])),
            haut: (nombre(&s[1][0]), nombre(&s[1][1])),
        })
        .collect()
}

/// Compare des verticales aux champs que le Python rend pour des verticales à seuil élargi (`loose`) ou trouvées.
fn comparer_verticales(ecarts: &mut Ecarts, obtenues: &Verticales, attendues: &Value) {
    ecarts.comparer_vecteur(
        "verticale vraie",
        &obtenues.verticale_vraie,
        &attendues["verticale_vraie"],
        SANS_UNITE,
    );
    ecarts.comparer(
        "sigma (°)",
        obtenues.sigma,
        nombre(&attendues["sigma"]),
        ANGLE,
    );
    ecarts.comparer(
        "plus grand vide (°)",
        obtenues.plus_grand_vide,
        nombre(&attendues["plus_grand_vide"]),
        ANGLE,
    );
    ecarts.comparer(
        "sigma du tangage (°)",
        obtenues.sigma_tangage,
        nombre(&attendues["sigma_tangage"]),
        ANGLE,
    );
    ecarts.comparer(
        "sigma du roulis (°)",
        obtenues.sigma_roulis,
        nombre(&attendues["sigma_roulis"]),
        ANGLE,
    );
    assert_eq!(
        obtenues.nombre_segments as u64,
        attendues["nombre_segments"].as_u64().unwrap()
    );
    assert_eq!(
        obtenues.aretes as u64,
        attendues["aretes"].as_u64().unwrap()
    );
    assert_eq!(
        obtenues.raison_fragile.as_deref(),
        attendues["raison_fragile"].as_str()
    );
}

#[test]
fn estimation_comme_python() {
    let fichier = fichier();
    let mut ecarts = Ecarts::default();
    let (mut trouvees, mut fragiles, mut echecs, mut elargies, mut illisibles) = (0, 0, 0, 0, 0);
    for c in cas(&fichier, "estimer_segments") {
        let cap = nombre(&c["entree"]["cap"]);
        let obtenue = if c["entree"]["segments"].is_null() {
            // `host.decode_band` rend `None` : le JPEG n'est pas lisible
            estimer(b"pas un JPEG", cap)
        } else {
            estimer_segments(&segments(&c["entree"]["segments"]), cap)
        };
        let sortie = &c["sortie"];
        match obtenue {
            Estimation::Trouvees(v) => {
                let attendues = &sortie["trouvees"];
                comparer_verticales(&mut ecarts, &v, attendues);
                ecarts.comparer(
                    "inclinaison (°)",
                    v.inclinaison,
                    nombre(&attendues["inclinaison"]),
                    ANGLE,
                );
                ecarts.comparer_cap(
                    "cap vers lequel elle penche (°)",
                    v.vers_cap,
                    nombre(&attendues["vers_cap"]),
                    ANGLE,
                );
                ecarts.comparer(
                    "dispersion (°)",
                    v.dispersion,
                    nombre(&attendues["dispersion"]),
                    ANGLE,
                );
                trouvees += 1;
                fragiles += usize::from(v.fragile());
            }
            Estimation::Echec {
                raison,
                elargies: verticales,
            } => {
                let attendue = &sortie["echec"];
                assert_eq!(raison.to_string(), attendue["raison"].as_str().unwrap());
                match (verticales, attendue["elargies"].is_null()) {
                    (Some(v), false) => {
                        comparer_verticales(&mut ecarts, &v, &attendue["elargies"]);
                        elargies += 1;
                    }
                    (None, true) => {}
                    (v, _) => panic!(
                        "{v:?} au lieu de {} pour {}",
                        attendue["elargies"], c["nom"]
                    ),
                }
                illisibles += usize::from(c["entree"]["segments"].is_null());
                echecs += 1;
            }
        }
    }
    assert!(trouvees > 0 && fragiles > 0 && echecs > 0 && elargies > 0 && illisibles > 0);
    ecarts.afficher("verticales::estimer_segments");
}

/// Photo équirectangulaire synthétique de 1 440 × 720 pixels (0,25° par pixel) : des bandes verticales de 10° de large,
/// alternativement claires et sombres, vues par une caméra penchée de 1,5° vers l'avant et de −0,8° vers la droite
/// (cap 70°). Seule la bande de 3° à 45° d'élévation est gardée, comme au décodage.
fn bande_synthetique(avant: f64, droite: f64, cap: f64) -> Bande {
    let (largeur, hauteur) = (1440, 720);
    let verticale = verticale_depuis_composantes(avant, droite, cap);
    let (ligne0, ligne1) = (180, 348); // de 45° à 3° au-dessus de l'horizon
    let mut pixels = Vec::with_capacity((ligne1 - ligne0) * largeur);
    for y in ligne0..ligne1 {
        let elevation = 90.0 - (y as f64 + 0.5) * 0.25;
        for x in 0..largeur {
            let cap_vu = (x as f64 + 0.5) / largeur as f64 * 360.0 - 180.0 + cap;
            let (cap_vrai, _) = redresser(verticale, cap_vu, elevation);
            // Bandes de 10° aux bords adoucis (environ 2 pixels) : sans cela l'arête ne se place qu'au pixel près
            let onde = (6.0 * (cap_vrai * std::f64::consts::PI / 10.0).sin()).tanh();
            pixels.push((125.0 + 75.0 * onde) as f32);
        }
    }
    Bande {
        pixels,
        premiere_ligne: ligne0,
        hauteur,
        largeur,
    }
}

#[test]
fn inclinaison_retrouvee_sur_une_bande_synthetique() {
    let (avant, droite, cap) = (1.5, -0.8, 70.0);
    let estimation = estimer_bande(&bande_synthetique(avant, droite, cap), cap);
    let Estimation::Trouvees(v) = estimation else {
        panic!("verticales non trouvées : {estimation:?}");
    };
    // Un pixel vaut 0,25° et l'arête n'est placée qu'à une fraction de pixel près : 0,1° d'écart observé, 0,2° toléré
    let (avant_trouve, droite_trouvee) = composantes(v.verticale_vraie, cap);
    assert!((avant_trouve - avant).abs() < 0.2, "avant {avant_trouve}");
    assert!(
        (droite_trouvee - droite).abs() < 0.2,
        "droite {droite_trouvee}"
    );
    assert!(v.aretes >= 30 && v.nombre_segments >= 100);
}

#[test]
fn bande_de_niveau() {
    let Estimation::Trouvees(v) = estimer_bande(&bande_synthetique(0.0, 0.0, 200.0), 200.0) else {
        panic!("verticales non trouvées");
    };
    assert!(v.inclinaison < 0.1, "{}", v.inclinaison);
}
