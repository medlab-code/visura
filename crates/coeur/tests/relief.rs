// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Relief : mêmes résultats que `py/core/relief.py` (cas de `tests/references/relief.json`).

mod commun;

use coeur::relief::{Noeud, diagnostiquer, noeuds, points_de_lecture};
use commun::*;
use serde_json::Value;

fn fichier() -> Value {
    lire_cas(include_str!("references/relief.json"))
}

/// Les valeurs du Python sont arrondies à 1e-10 près à l'écriture.
const TOLERANCE_NOEUD: f64 = 1e-9;

/// Nœud pile sur le bord de la zone utile (0 à 12 m devant, 3 m de part et d'autre) : le dernier arrondi du sinus et du
/// cosinus, qui dépend de la machine, décide s'il est retenu (à 45° : 75 nœuds sous Linux, 77 sous Windows).
fn au_bord(en_long: f64, en_travers: f64) -> bool {
    let distances = [en_long, en_long - 12.0, en_travers.abs() - 3.0];
    distances.iter().any(|d| d.abs() < TOLERANCE_NOEUD)
}

/// Nœuds du Python pour ce cap, s'il fait partie des cas « noeuds ».
fn noeuds_du_python(fichier: &Value, cap: f64) -> Option<Vec<Vec<f64>>> {
    let cas_du_cap = cas(fichier, "noeuds")
        .iter()
        .find(|c| nombre(&c["entree"]["cap"]) == cap)?;
    let liste = cas_du_cap["sortie"].as_array().expect("liste");
    Some(liste.iter().map(nombres).collect())
}

/// Rangs (obtenu, attendu) des nœuds communs ; les autres doivent être au bord de la zone.
fn rangs_communs(obtenus: &[Noeud], attendus: &[Vec<f64>]) -> Vec<(usize, usize)> {
    let meme = |n: &Noeud, a: &[f64]| {
        (n.est - a[0]).abs() < TOLERANCE_NOEUD && (n.nord - a[1]).abs() < TOLERANCE_NOEUD
    };
    for a in attendus {
        let trouve = obtenus.iter().any(|n| meme(n, a));
        assert!(trouve || au_bord(a[2], a[3]), "nœud manquant : {a:?}");
    }
    let mut communs = Vec::new();
    for (i, n) in obtenus.iter().enumerate() {
        match attendus.iter().position(|a| meme(n, a)) {
            Some(j) => communs.push((i, j)),
            None => assert!(au_bord(n.en_long, n.en_travers), "nœud en trop : {n:?}"),
        }
    }
    assert!(communs.is_sorted_by_key(|c| c.1), "ordre des nœuds");
    communs
}

#[test]
fn noeuds_comme_python() {
    let fichier = fichier();
    let mut ecarts = Ecarts::default();
    for c in cas(&fichier, "noeuds") {
        let cap = nombre(&c["entree"]["cap"]);
        let obtenus = noeuds(cap);
        let attendus = noeuds_du_python(&fichier, cap).expect("cap de référence");
        for (i, j) in rangs_communs(&obtenus, &attendus) {
            let (n, a) = (&obtenus[i], &attendus[j]);
            ecarts.comparer("est (m)", n.est, a[0], TOLERANCE_NOEUD);
            ecarts.comparer("nord (m)", n.nord, a[1], TOLERANCE_NOEUD);
            ecarts.comparer("en long (m)", n.en_long, a[2], TOLERANCE_NOEUD);
            ecarts.comparer("en travers (m)", n.en_travers, a[3], TOLERANCE_NOEUD);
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
        let cap = nombre(&e["cap"]);
        let points = points_de_lecture(lon_lat(e), cap);
        let attendus = c["sortie"].as_array().expect("liste");
        let noeuds_python = noeuds_du_python(&fichier, cap).expect("cap de référence");
        assert_eq!(attendus.len(), noeuds_python.len());
        let obtenus = noeuds(cap);
        assert_eq!(points.len(), obtenus.len());
        for (i, j) in rangs_communs(&obtenus, &noeuds_python) {
            ecarts.comparer_lon_lat(points[i], &attendus[j]);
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
        let cap = nombre(&e["cap"]);
        // Les altitudes suivent les nœuds du Python : sans les mêmes nœuds au bord, le cas n'est pas comparable.
        if let Some(attendus) = noeuds_du_python(&fichier, cap) {
            let obtenus = noeuds(cap);
            let communs = rangs_communs(&obtenus, &attendus).len();
            if communs != obtenus.len() || communs != attendus.len() {
                eprintln!("cap {cap} : nœuds du bord différents, cas laissé de côté");
                continue;
            }
        }
        let altitudes: Vec<Option<f64>> = e["altitudes"]
            .as_array()
            .expect("liste")
            .iter()
            .map(option_nombre)
            .collect();
        let d = diagnostiquer(cap, &altitudes);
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
