// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Essais lourds des verticales sur des photos HD réelles, repris de `mesures-core` (`web-measures`, vérifiés contre
//! Python et Pillow). Les cas sont écrits par `tools/cas-autotilt.py` et `tools/cas-decodage.py` de `web-measures` dans
//! `~/.cache/web-measures/cas-rust/` (hors du dépôt) : bandes de Pillow en `f32`, JPEG dans `hd/`, résultats du Python.
//!
//! Lancer en `--release` (le mode debug est trop lent sur des bandes de 6 144 colonnes) :
//! `cargo test --release -p coeur --test verticales_reelles -- --ignored --nocapture`

use coeur::decodage::{Bande, decoder_bande};
use coeur::verticales::{
    ELEVATION_MAX, ELEVATION_MIN, Estimation, LARGEUR, Verticales, estimer, estimer_bande, segments,
};
use serde_json::Value;
use std::path::PathBuf;
use std::time::Instant;

/// Écart absolu toléré sur un segment (degrés) : les deux programmes font les mêmes opérations dans le même ordre.
const TOLERANCE_ANGLE: f64 = 1e-9;
/// Écart toléré sur un champ du résultat, absolu ou relatif.
const TOLERANCE_CHAMP: f64 = 1e-9;
/// Écart toléré entre les verticales trouvées sur la bande de Rust et sur celle de Pillow (degrés) : 0,02 à 0,11°
/// mesurés sur 6 photos (11/12/2026), sous l'incertitude propre des photos (0,12 à 0,37°). La réduction 1/2 au
/// décodage (IDCT 4×4) de `jpeg-decoder` diffère de celle de libjpeg-turbo (écart moyen d'environ un niveau de gris) :
/// l'égalité au pixel près n'est pas visée.
const ECART_MAX_APRES_DECODAGE: f64 = 0.15;

fn racine() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".cache/web-measures/cas-rust")
}

/// Noms des cas d'un dossier ; échoue avec la marche à suivre si le dossier manque ou est vide.
fn noms_des_cas(dossier: &str, outil: &str) -> Vec<String> {
    let chemin = racine().join(dossier);
    let mut noms: Vec<String> = std::fs::read_dir(&chemin)
        .map(|d| {
            d.flatten()
                .filter_map(|e| {
                    let nom = e.file_name().to_string_lossy().into_owned();
                    nom.strip_suffix(".json").map(str::to_string)
                })
                .collect()
        })
        .unwrap_or_default();
    noms.sort();
    assert!(
        !noms.is_empty(),
        "aucun cas dans {} : les produire avec `{outil}` de ~/claude/web-measures",
        chemin.display()
    );
    noms
}

fn lire_json(chemin: PathBuf) -> Value {
    serde_json::from_slice(
        &std::fs::read(&chemin).unwrap_or_else(|e| panic!("{} : {e}", chemin.display())),
    )
    .expect("JSON valide")
}

fn lire_bande(dossier: &str, nom: &str, json: &Value) -> Bande {
    let entier = |c: &str| json[c].as_u64().unwrap() as usize;
    let octets = std::fs::read(racine().join(dossier).join(format!("{nom}.f32"))).unwrap();
    let pixels: Vec<f32> = octets
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect();
    assert_eq!(
        pixels.len(),
        entier("rows") * entier("width"),
        "{nom} : taille de bande incohérente"
    );
    Bande {
        pixels,
        premiere_ligne: entier("row0"),
        hauteur: entier("height"),
        largeur: entier("width"),
    }
}

/// Égalité à `tolerance` près, absolue ou relative.
fn proche(a: f64, b: f64, tolerance: f64) -> bool {
    let d = (a - b).abs();
    d <= tolerance || d <= tolerance * a.abs().max(b.abs())
}

/// Compare des verticales aux champs d'un résultat du Python (`fit` complet, ou `loose` sans inclinaison, cap et
/// dispersion).
fn comparer_verticales(
    chemin: &str,
    py: &Value,
    rs: &Verticales,
    complet: bool,
    ecarts: &mut Vec<String>,
) {
    let mut nombre = |nom: &str, obtenu: f64| match py[nom].as_f64() {
        Some(attendu) if proche(attendu, obtenu, TOLERANCE_CHAMP) => {}
        attendu => ecarts.push(format!(
            "{chemin}.{nom} : Python {attendu:?}, Rust {obtenu:e}"
        )),
    };
    if complet {
        nombre("tilt", rs.inclinaison);
        nombre("toward", rs.vers_cap);
        nombre("residual", rs.dispersion);
    }
    nombre("sigma", rs.sigma);
    nombre("gap", rs.plus_grand_vide);
    nombre("sigma_pitch", rs.sigma_tangage);
    nombre("sigma_roll", rs.sigma_roulis);
    for (i, v) in rs.verticale_vraie.iter().enumerate() {
        nombre(&format!("up.{i}"), *v);
    }
    let mut entier = |nom: &str, obtenu: usize| {
        if py[nom].as_u64() != Some(obtenu as u64) {
            ecarts.push(format!(
                "{chemin}.{nom} : Python {}, Rust {obtenu}",
                py[nom]
            ));
        }
    };
    entier("count", rs.nombre_segments);
    entier("edges", rs.aretes);
    if py["fragile"].as_bool() != Some(rs.fragile())
        || py["fragile_reason"].as_str() != rs.raison_fragile.as_deref()
    {
        ecarts.push(format!(
            "{chemin}.fragile : Python {} {}, Rust {:?}",
            py["fragile"], py["fragile_reason"], rs.raison_fragile
        ));
    }
}

/// Le dictionnaire `up` du Python est une liste : on le met à plat sous les clés `up.0`, `up.1`, `up.2`.
fn aplatir_up(v: &Value) -> Value {
    let mut copie = v.clone();
    if let (Some(objet), Some(up)) = (copie.as_object_mut(), v["up"].as_array()) {
        for (i, valeur) in up.iter().enumerate() {
            objet.insert(format!("up.{i}"), valeur.clone());
        }
    }
    copie
}

fn verifier_cas(json: &Value, bande: &Bande) -> (Vec<String>, f64) {
    let mut ecarts = Vec::new();
    let cap = json["azimuth"].as_f64().unwrap();

    // Segments
    let attendus = json["pairs"].as_array().unwrap();
    let obtenus = segments(bande, cap);
    if attendus.len() != obtenus.len() {
        ecarts.push(format!(
            "segments : {} en Python, {} en Rust",
            attendus.len(),
            obtenus.len()
        ));
    }
    let mut differents = 0;
    for (i, (p, r)) in attendus.iter().zip(&obtenus).enumerate() {
        let p4 = [&p[0][0], &p[0][1], &p[1][0], &p[1][1]].map(|v| v.as_f64().unwrap());
        let r4 = [r.bas.0, r.bas.1, r.haut.0, r.haut.1];
        if p4
            .iter()
            .zip(&r4)
            .any(|(a, b)| (a - b).abs() > TOLERANCE_ANGLE)
        {
            if differents == 0 {
                ecarts.push(format!(
                    "premier segment différent : indice {i}, Python {p4:?}, Rust {r4:?}"
                ));
            }
            differents += 1;
        }
    }
    if differents > 0 {
        ecarts.push(format!(
            "{differents} segments différents (sur les communs)"
        ));
    }

    // Estimation, avec sa durée (la recherche des segments y est comprise)
    let debut = Instant::now();
    let estimation = estimer_bande(bande, cap);
    let duree = debut.elapsed().as_secs_f64();
    let py = &json["resultat"];
    match (&estimation, py.get("reason")) {
        (Estimation::Trouvees(v), None) => {
            comparer_verticales("résultat", &aplatir_up(py), v, true, &mut ecarts);
        }
        (Estimation::Echec { raison, elargies }, Some(attendue)) => {
            if attendue.as_str() != Some(&raison.to_string()) {
                ecarts.push(format!("raison : Python {attendue}, Rust {raison}"));
            }
            match (elargies, py.get("loose")) {
                (Some(v), Some(l)) => {
                    comparer_verticales("loose", &aplatir_up(l), v, false, &mut ecarts)
                }
                (None, None) => {}
                (v, l) => ecarts.push(format!(
                    "verticales à seuil élargi : Python {l:?}, Rust {v:?}"
                )),
            }
        }
        (obtenue, _) => ecarts.push(format!(
            "famille différente : Python {py}, Rust {obtenue:?}"
        )),
    }
    (ecarts, duree)
}

#[test]
#[ignore = "lourd : cas réels dans ~/.cache/web-measures/cas-rust/autotilt, à lancer en --release"]
fn segments_et_estimation_comme_python() {
    let noms = noms_des_cas("autotilt", "tools/cas-autotilt.py");
    let mut en_echec = 0;
    let mut durees = Vec::new();
    for nom in &noms {
        let json = lire_json(racine().join("autotilt").join(format!("{nom}.json")));
        let bande = lire_bande("autotilt", nom, &json);
        let (ecarts, duree) = verifier_cas(&json, &bande);
        durees.push(duree);
        if ecarts.is_empty() {
            eprintln!("{nom} : ok, estimation en {duree:.3} s");
        } else {
            en_echec += 1;
            eprintln!("{nom} : {} écart(s)", ecarts.len());
            for e in &ecarts {
                eprintln!("    {e}");
            }
        }
    }
    let moyenne = durees.iter().sum::<f64>() / durees.len() as f64;
    eprintln!(
        "durée moyenne d'une estimation sur une bande décodée : {moyenne:.3} s ({} cas)",
        noms.len()
    );
    assert!(
        en_echec == 0,
        "{en_echec} cas sur {} avec des écarts",
        noms.len()
    );
}

/// Famille, verticales (haut, sigma, nombre de segments) d'un résultat du Python, `loose` compris.
fn resume_python(v: &Value) -> (String, Option<([f64; 3], f64, u64)>) {
    let (donnees, famille) = match v.get("reason") {
        None => (Some(v), "succès".to_string()),
        Some(r) => (
            v.get("loose"),
            format!("échec ({})", r.as_str().unwrap_or("?")),
        ),
    };
    let verticales = donnees.and_then(|d| {
        let a = d.get("up")?.as_array()?;
        Some((
            [a[0].as_f64()?, a[1].as_f64()?, a[2].as_f64()?],
            d.get("sigma")?.as_f64()?,
            d.get("count")?.as_u64()?,
        ))
    });
    (famille, verticales)
}

fn resume_rust(e: &Estimation) -> (String, Option<([f64; 3], f64, u64)>) {
    let resume = |v: &Verticales| (v.verticale_vraie, v.sigma, v.nombre_segments as u64);
    match e {
        Estimation::Trouvees(v) => ("succès".to_string(), Some(resume(v))),
        Estimation::Echec { raison, elargies } => {
            (format!("échec ({raison})"), elargies.as_ref().map(resume))
        }
    }
}

/// Angle (degrés) entre deux verticales.
fn angle(a: [f64; 3], b: [f64; 3]) -> f64 {
    let norme = |v: [f64; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    let cos = (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]) / (norme(a) * norme(b));
    cos.clamp(-1.0, 1.0).acos().to_degrees()
}

#[test]
#[ignore = "lourd : photos HD réelles dans ~/.cache/web-measures/cas-rust, à lancer en --release"]
fn decodage_et_estimation_comme_pillow() {
    let noms = noms_des_cas("decodage", "tools/cas-decodage.py");
    let mut dimensions_differentes = 0;
    let mut hors_tolerance = 0;
    for nom in &noms {
        let json = lire_json(racine().join("decodage").join(format!("{nom}.json")));
        let pillow = lire_bande("decodage", nom, &json);
        let cap = json["azimuth"].as_f64().unwrap();
        let jpeg = std::fs::read(racine().join(format!("hd/{nom}.jpg"))).expect("JPEG de hd/");

        // Décodage : meilleur de trois temps
        let mut meilleur = f64::INFINITY;
        let mut lue = None;
        for _ in 0..3 {
            let debut = Instant::now();
            lue = decoder_bande(&jpeg, LARGEUR, ELEVATION_MIN, ELEVATION_MAX);
            meilleur = meilleur.min(debut.elapsed().as_secs_f64());
        }
        let Some(bande) = lue else {
            eprintln!("{nom} : décodage Rust refusé");
            dimensions_differentes += 1;
            continue;
        };
        let memes_dimensions = (
            bande.premiere_ligne,
            bande.hauteur,
            bande.largeur,
            bande.pixels.len(),
        ) == (
            pillow.premiere_ligne,
            pillow.hauteur,
            pillow.largeur,
            pillow.pixels.len(),
        );
        if !memes_dimensions {
            eprintln!(
                "{nom} : dimensions différentes, Pillow ligne {} hauteur {} largeur {}, Rust ligne {} hauteur {} largeur {}",
                pillow.premiere_ligne,
                pillow.hauteur,
                pillow.largeur,
                bande.premiere_ligne,
                bande.hauteur,
                bande.largeur
            );
            dimensions_differentes += 1;
            continue;
        }
        let (mut maximum, mut somme, mut differents) = (0.0f32, 0.0f64, 0usize);
        for (a, b) in pillow.pixels.iter().zip(&bande.pixels) {
            let d = (a - b).abs();
            maximum = maximum.max(d);
            somme += f64::from(d);
            differents += usize::from(d > 0.0);
        }
        let n = bande.pixels.len() as f64;

        // Estimation sur la bande de Rust, puis depuis les octets du JPEG (décodage compris) pour la durée totale
        let debut = Instant::now();
        let estimation = estimer_bande(&bande, cap);
        let duree_estimation = debut.elapsed().as_secs_f64();
        let debut = Instant::now();
        let depuis_les_octets = estimer(&jpeg, cap);
        let duree_totale = debut.elapsed().as_secs_f64();
        assert_eq!(
            depuis_les_octets, estimation,
            "{nom} : estimer et estimer_bande diffèrent"
        );

        let (famille_py, verticales_py) = resume_python(&json["resultat"]);
        let (famille_rs, verticales_rs) = resume_rust(&estimation);
        let ecart = match (verticales_py, verticales_rs) {
            (Some(a), Some(b)) => Some(angle(a.0, b.0)),
            _ => None,
        };
        eprintln!(
            "{nom:<36} pixels : max {maximum:.0}, moyenne {:.3}, différents {:.1} %, haut à {} ° de Python, {} / Python {famille_py}, \
             Pillow {:.3} s, décodage Rust {meilleur:.3} s, estimation {duree_estimation:.3} s, totale (octets) {duree_totale:.3} s",
            somme / n,
            100.0 * differents as f64 / n,
            ecart.map_or("-".into(), |a| format!("{a:.4}")),
            famille_rs,
            json["temps_pillow"].as_f64().unwrap(),
        );
        if famille_py != famille_rs || verticales_py.is_some() != verticales_rs.is_some() {
            eprintln!("    familles différentes : Python {famille_py}, Rust {famille_rs}");
            hors_tolerance += 1;
        } else if ecart.is_some_and(|a| a > ECART_MAX_APRES_DECODAGE) {
            eprintln!(
                "    verticales à {ecart:?}° de Python (tolérance {ECART_MAX_APRES_DECODAGE}°)"
            );
            hors_tolerance += 1;
        }
    }
    assert!(
        dimensions_differentes == 0,
        "{dimensions_differentes} cas avec des dimensions différentes"
    );
    assert!(hors_tolerance == 0, "{hors_tolerance} cas hors tolérance");
}
