// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Outils communs aux essais de référence : lecture des cas produits par `tools/cas-reference.py` et comparaison
//! avec une tolérance écrite, en gardant le plus grand écart observé par grandeur.
//!
//! Chaque fichier d'essai n'utilise qu'une partie de ces fonctions.
#![allow(dead_code)]

use std::collections::BTreeMap;

use coeur::sol::Clic;
use geo::geodesie::LonLat;
use serde_json::Value;

/// Tolérance sur une longueur, en mètres : l'ordre de grandeur des erreurs d'arrondi des deux langages.
pub const LONGUEUR: f64 = 1e-6;
/// Tolérance sur une longitude ou une latitude, en degrés (1e-11° vaut environ 1 µm).
pub const DEGRES_LON_LAT: f64 = 1e-11;
/// Tolérance sur un angle en degrés.
pub const ANGLE: f64 = 1e-9;
/// Tolérance sur une grandeur sans unité (composantes d'un vecteur unitaire, rapports).
pub const SANS_UNITE: f64 = 1e-9;

pub fn lire_cas(texte: &str) -> Value {
    serde_json::from_str(texte).expect("fichier de référence en JSON valide")
}

/// Cas d'une fonction ; leur nombre ne doit pas être nul.
pub fn cas<'a>(fichier: &'a Value, fonction: &str) -> &'a [Value] {
    let liste = fichier[fonction].as_array().expect("liste de cas");
    assert!(!liste.is_empty(), "aucun cas lu pour {fonction}");
    liste
}

pub fn nombre(v: &Value) -> f64 {
    v.as_f64().expect("nombre")
}

pub fn option_nombre(v: &Value) -> Option<f64> {
    if v.is_null() { None } else { Some(nombre(v)) }
}

pub fn nombres(v: &Value) -> Vec<f64> {
    v.as_array().expect("liste").iter().map(nombre).collect()
}

pub fn vecteur(v: &Value) -> [f64; 3] {
    let n = nombres(v);
    [n[0], n[1], n[2]]
}

pub fn point_lon_lat(lon: f64, lat: f64) -> LonLat {
    LonLat { lon, lat }
}

pub fn lon_lat(v: &Value) -> LonLat {
    LonLat {
        lon: nombre(&v["lon"]),
        lat: nombre(&v["lat"]),
    }
}

pub fn profil(v: &Value) -> Vec<(f64, f64)> {
    v.as_array()
        .expect("profil")
        .iter()
        .map(|p| (nombre(&p[0]), nombre(&p[1])))
        .collect()
}

pub fn clic(v: &Value) -> Clic {
    Clic {
        position: lon_lat(v),
        cap: nombre(&v["cap"]),
        elevation: nombre(&v["elevation"]),
        profil: if v["profil"].is_null() {
            None
        } else {
            Some(profil(&v["profil"]))
        },
    }
}

/// Plus grand écart observé pour chaque grandeur comparée.
#[derive(Default)]
pub struct Ecarts(BTreeMap<&'static str, f64>);

impl Ecarts {
    /// Compare `obtenu` à `attendu` ; échoue au-delà de `tolerance` (écart absolu, ou valeur non numérique).
    pub fn comparer(&mut self, grandeur: &'static str, obtenu: f64, attendu: f64, tolerance: f64) {
        let ecart = (obtenu - attendu).abs();
        assert!(
            ecart <= tolerance,
            "{grandeur} : obtenu {obtenu}, attendu {attendu}, écart {ecart:e} > {tolerance:e}"
        );
        let plus_grand = self.0.entry(grandeur).or_insert(0.0);
        *plus_grand = plus_grand.max(ecart);
    }

    /// Comme `comparer` pour un cap en degrés : l'écart se mesure sur le cercle (359,999999° est proche de 0°).
    pub fn comparer_cap(
        &mut self,
        grandeur: &'static str,
        obtenu: f64,
        attendu: f64,
        tolerance: f64,
    ) {
        let ecart = (obtenu - attendu).rem_euclid(360.0);
        self.comparer(grandeur, ecart.min(360.0 - ecart), 0.0, tolerance);
    }

    /// Comme `comparer`, pour une grandeur absente (`None` / `null`) ou présente.
    pub fn comparer_option(
        &mut self,
        grandeur: &'static str,
        obtenu: Option<f64>,
        attendu: &Value,
        tolerance: f64,
    ) {
        match (obtenu, option_nombre(attendu)) {
            (None, None) => {}
            (Some(o), Some(a)) => self.comparer(grandeur, o, a, tolerance),
            (o, a) => panic!("{grandeur} : obtenu {o:?}, attendu {a:?}"),
        }
    }

    pub fn comparer_lon_lat(&mut self, obtenu: LonLat, attendu: &Value) {
        self.comparer(
            "longitude",
            obtenu.lon,
            nombre(&attendu["lon"]),
            DEGRES_LON_LAT,
        );
        self.comparer(
            "latitude",
            obtenu.lat,
            nombre(&attendu["lat"]),
            DEGRES_LON_LAT,
        );
    }

    pub fn comparer_vecteur(
        &mut self,
        grandeur: &'static str,
        obtenu: &[f64],
        attendu: &Value,
        tolerance: f64,
    ) {
        let attendu = nombres(attendu);
        assert_eq!(
            obtenu.len(),
            attendu.len(),
            "{grandeur} : longueurs différentes"
        );
        for (o, a) in obtenu.iter().zip(attendu) {
            self.comparer(grandeur, *o, a, tolerance);
        }
    }

    /// Affiche les plus grands écarts (visibles avec `cargo test -- --nocapture`).
    pub fn afficher(&self, essai: &str) {
        for (grandeur, ecart) in &self.0 {
            eprintln!("{essai} : plus grand écart sur {grandeur} : {ecart:e}");
        }
    }
}
