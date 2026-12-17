// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Visée : mêmes résultats que `photo_sighting` de `py/core/tools.py` (cas de `tests/references/visee.json`).

mod commun;

use coeur::calage::{Calage, PhotoCalage};
use coeur::precision::{Resultat, Terrain};
use coeur::sol_vehicule::SourceSol;
use coeur::verticales::Verticales;
use coeur::visee::{PhotoVisee, viser};
use commun::*;
use serde_json::Value;

fn fichier() -> Value {
    lire_cas(include_str!("references/visee.json"))
}

fn photo(v: &Value) -> PhotoVisee {
    PhotoVisee {
        id: v["id"].as_str().expect("identifiant").to_string(),
        sequence: v["sequence"].as_str().map(str::to_string),
        position: lon_lat(v),
        precision_declaree: option_nombre(&v["precision_declaree"]),
        gps_de_releve: false,
        cap_precis: v["cap_precis"].as_bool().expect("booléen"),
        altitude_ellipsoidale: option_nombre(&v["altitude_ellipsoidale"]),
    }
}

/// Calage d'une seule photo, inclinée par les verticales données ; les champs de `Verticales` que la visée n'utilise
/// pas sont remplis à vide.
fn calage(id: &str, inclinaison: &Value) -> Calage {
    let mut calage = Calage::default();
    if inclinaison.is_null() {
        return calage;
    }
    let verticales = Verticales {
        verticale_vraie: vecteur(&inclinaison["verticale"]),
        inclinaison: 0.0,
        vers_cap: 0.0,
        dispersion: 0.0,
        nombre_segments: 0,
        sigma: nombre(&inclinaison["sigma"]),
        aretes: 0,
        plus_grand_vide: 0.0,
        sigma_tangage: 0.0,
        sigma_roulis: 0.0,
        raison_fragile: None,
    };
    calage.photos.insert(
        id.to_string(),
        PhotoCalage {
            sequence: None,
            cap: 0.0,
            verticales: Some(verticales),
            verticales_elargies: None,
            sol: None,
            relief: None,
        },
    );
    calage
}

fn verification(v: &Value) -> Option<Resultat> {
    if v.is_null() {
        return None;
    }
    Some(Resultat {
        precision: option_nombre(&v["precision"]),
        terrain: match v["terrain"].as_str().expect("terrain") {
            "lidar" => Terrain::Connu(SourceSol::LidarHd),
            "rge" => Terrain::Connu(SourceSol::RgeAlti),
            "absent" => Terrain::Absent,
            _ => Terrain::Inconnu,
        },
        motif: String::new(),
        nombre_photos: 0,
        dispersion: option_nombre(&v["dispersion"]),
        hauteur_camera: option_nombre(&v["hauteur_camera"]),
        provisoire: false,
    })
}

#[test]
fn viser_comme_python() {
    let fichier = fichier();
    let mut ecarts = Ecarts::default();
    for c in cas(&fichier, "viser") {
        let e = &c["entree"];
        let photo = photo(&e["photo"]);
        let calage = calage(&photo.id, &e["inclinaison"]);
        let visee = viser(
            &photo,
            nombre(&e["cap_brut"]),
            nombre(&e["elevation_brute"]),
            &calage,
            verification(&e["verification"]).as_ref(),
        );
        let attendu = &c["sortie"];
        assert_eq!(visee.position, photo.position);
        assert_eq!(visee.sequence.as_deref(), attendu["sequence"].as_str());
        assert_eq!(visee.cap_precis, attendu["cap_precis"].as_bool().unwrap());
        assert_eq!(visee.erreur_cap, None);
        ecarts.comparer_cap("cap (°)", visee.cap, nombre(&attendu["cap"]), ANGLE);
        ecarts.comparer_option(
            "précision GPS (m)",
            visee.precision_gps,
            &attendu["precision_gps"],
            LONGUEUR,
        );
        ecarts.comparer_option(
            "élévation (°)",
            visee.inclinaison,
            &attendu["inclinaison"],
            ANGLE,
        );
        ecarts.comparer_option(
            "altitude (m)",
            visee.altitude,
            &attendu["altitude"],
            LONGUEUR,
        );
        ecarts.comparer_option(
            "erreur d'inclinaison (°)",
            visee.erreur_inclinaison,
            &attendu["erreur_inclinaison"],
            ANGLE,
        );
        ecarts.comparer_option(
            "altitude du sol (m)",
            visee.altitude_sol,
            &attendu["altitude_sol"],
            LONGUEUR,
        );
        ecarts.comparer_option(
            "dispersion du sol (m)",
            visee.dispersion_sol,
            &attendu["dispersion_sol"],
            LONGUEUR,
        );
    }
    ecarts.afficher("visee::viser");
}
