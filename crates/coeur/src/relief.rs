// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Diagnostic du relief sous la route, devant la caméra.
//!
//! Il dit si le terrain devant la caméra est assez net pour y prendre la pente de la route : la pente du sol sous le
//! véhicule ne sert à caler la photo que s'il ne trouve rien d'anormal. Mêmes seuils que la vue du dessus de
//! `web-measures` (constantes ci-dessous : toute modification se fait des deux côtés).
//!
//! Lu sur les altitudes brutes, dans la zone utile : la chaussée devant la caméra, `EN_LONG` m en long dans le sens du
//! cap, ± `EN_TRAVERS` m en travers, sur les nœuds d'une maille de `MAILLE` m alignée sur l'est et le nord (comme la
//! grille de la vue du dessus). Un plan est ajusté sur la zone : l'« écart au plan » est le résidu de cet ajustement,
//! pas une précision du MNT. Seuils provisoires, à caler.
//!
//! Différence avec la vue du dessus : la part de points reçus est comptée sur les nœuds de la zone utile seulement, la
//! vue du dessus la comptant sur toute sa grille (±15 m) ; l'écart au plan, la pente et la rupture sont calculés sur les
//! mêmes nœuds, donc identiques. Le Python écarte aussi les nœuds sous l'emprise d'un pont voisin : pas porté, les
//! ponts viendront avec la BD TOPO.
//!
//! Porté de `web-measures` (`py/core/relief.py`).

use geo::geodesie::LonLat;
use serde::{Deserialize, Serialize};

use crate::repere::{PointLocal, vers_geographique};
use crate::somme::somme;

/// Maille du terrain (m).
const MAILLE: f64 = 1.0;
/// Portée de la grille de la vue du dessus (m).
const PORTEE: f64 = 15.0;
/// Zone utile, en long devant la caméra (m).
const EN_LONG: f64 = 12.0;
/// Zone utile, de part et d'autre (m).
const EN_TRAVERS: f64 = 3.0;
/// Part des points reçus (grille partielle en deçà) ; provisoire, à caler.
const PART_RECUE_MIN: f64 = 0.9;
/// Écart quadratique au plan (m) : relief irrégulier au-delà ; provisoire, à caler.
const ECART_PLAN_MAX: f64 = 0.10;
/// Pente du plan (%) : pente forte au-delà ; provisoire, à caler.
const PENTE_MAX: f64 = 8.0;
/// Écart (degrés) entre les pentes de la moitié proche et de la moitié lointaine : rupture au-delà ; provisoire, à
/// caler.
const RUPTURE_MAX: f64 = 2.0;
/// Points au moins pour ajuster un plan (comme dans la vue du dessus).
const POINTS_MIN: usize = 6;

/// Nœud de la zone utile : position en mètres autour de la caméra, et par rapport à son cap.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Noeud {
    pub est: f64,
    pub nord: f64,
    /// Devant la caméra (positif).
    pub en_long: f64,
    /// À droite de la caméra (positif).
    pub en_travers: f64,
}

/// Nœuds de la maille dans la zone utile du cap `cap` (degrés), les lignes du sud au nord, chacune de l'ouest à l'est.
pub fn noeuds(cap: f64) -> Vec<Noeud> {
    let h = cap.to_radians();
    let devant = (h.sin(), h.cos());
    let n = (PORTEE / MAILLE).round_ties_even() as i32;
    let mut sortie = Vec::new();
    for j in -n..=n {
        for i in -n..=n {
            let (est, nord) = (f64::from(i) * MAILLE, f64::from(j) * MAILLE);
            let en_long = est * devant.0 + nord * devant.1;
            let en_travers = est * devant.1 - nord * devant.0;
            if (0.0..=EN_LONG).contains(&en_long) && en_travers.abs() <= EN_TRAVERS {
                sortie.push(Noeud {
                    est,
                    nord,
                    en_long,
                    en_travers,
                });
            }
        }
    }
    sortie
}

/// Points du sol où lire les altitudes, dans l'ordre de [`noeuds`].
pub fn points_de_lecture(position: LonLat, cap: f64) -> Vec<LonLat> {
    noeuds(cap)
        .iter()
        .map(|n| {
            vers_geographique(
                PointLocal {
                    est: n.est,
                    nord: n.nord,
                },
                position,
            )
        })
        .collect()
}

/// Plan z = a + b·x + c·y des moindres carrés sur [(x, y, z)] : (a, b, c), ou `None` sans assez de points ou de
/// répartition.
fn plan(points: &[(f64, f64, f64)]) -> Option<(f64, f64, f64)> {
    if points.len() < POINTS_MIN {
        return None;
    }
    let mut m = [[0.0_f64; 3]; 3];
    let mut v = [0.0_f64; 3];
    for &(x, y, z) in points {
        let ligne = [1.0, x, y];
        for r in 0..3 {
            v[r] += ligne[r] * z;
            for c in 0..3 {
                m[r][c] += ligne[r] * ligne[c];
            }
        }
    }
    // Élimination de Gauss avec pivot
    let mut a = [[0.0_f64; 4]; 3];
    for r in 0..3 {
        a[r] = [m[r][0], m[r][1], m[r][2], v[r]];
    }
    for colonne in 0..3 {
        let mut pivot = colonne;
        for r in colonne + 1..3 {
            if a[r][colonne].abs() > a[pivot][colonne].abs() {
                pivot = r; // le premier maximum, comme `max` de Python
            }
        }
        if a[pivot][colonne].abs() < 1e-12 {
            return None;
        }
        a.swap(colonne, pivot);
        for r in 0..3 {
            if r != colonne {
                let k = a[r][colonne] / a[colonne][colonne];
                for c in 0..4 {
                    a[r][c] -= k * a[colonne][c];
                }
            }
        }
    }
    Some((a[0][3] / a[0][0], a[1][3] / a[1][1], a[2][3] / a[2][2]))
}

/// Diagnostic du relief devant la caméra.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Diagnostic {
    /// Part des altitudes reçues sur la zone utile.
    pub part_recue: f64,
    /// Écart quadratique au plan ajusté (m), `None` si trop peu de points pour un plan.
    pub ecart_plan: Option<f64>,
    /// Pente du plan (%).
    pub pente: Option<f64>,
    /// Écart (degrés) entre les pentes en long des moitiés proche et lointaine.
    pub rupture: Option<f64>,
    /// Pourquoi le relief est douteux, en français ; vide si rien d'anormal.
    pub raisons: Vec<String>,
}

/// Diagnostic du relief devant la caméra de cap `cap` : `altitudes` lues aux nœuds de [`noeuds`] (`None` : pas
/// d'altitude, de même si la liste est trop courte).
pub fn diagnostiquer(cap: f64, altitudes: &[Option<f64>]) -> Diagnostic {
    let noeuds = noeuds(cap);
    let mut recues = 0;
    // Moitié proche, moitié lointaine : (en travers, en long, altitude)
    let mut proche = Vec::new();
    let mut lointaine = Vec::new();
    for (k, noeud) in noeuds.iter().enumerate() {
        let Some(&Some(z)) = altitudes.get(k) else {
            continue;
        };
        recues += 1;
        let point = (noeud.en_travers, noeud.en_long, z);
        if noeud.en_long < EN_LONG / 2.0 {
            proche.push(point);
        } else {
            lointaine.push(point);
        }
    }
    let part_recue = if noeuds.is_empty() {
        0.0
    } else {
        recues as f64 / noeuds.len() as f64
    };
    let tous: Vec<_> = proche.iter().chain(&lointaine).copied().collect();
    let (mut ecart_plan, mut pente, mut rupture) = (None, None, None);
    if let Some((a, b, c)) = plan(&tous) {
        let residus = tous.iter().map(|&(x, y, z)| z - a - b * x - c * y);
        ecart_plan = Some((somme(residus.map(|r| r * r)) / tous.len() as f64).sqrt());
        pente = Some(100.0 * b.hypot(c));
        if let (Some(proche), Some(lointain)) = (plan(&proche), plan(&lointaine)) {
            rupture = Some((lointain.2.atan() - proche.2.atan()).to_degrees().abs());
        }
    }
    let mut raisons = Vec::new();
    if part_recue < PART_RECUE_MIN {
        raisons.push(format!(
            "grille partielle ({} %)",
            (100.0 * part_recue).round_ties_even()
        ));
    }
    match ecart_plan {
        None => raisons.push("relief non lisible".to_string()), // trop peu de points pour un plan : on ne s'y fie pas
        Some(e) if e > ECART_PLAN_MAX => raisons.push(format!(
            "relief irrégulier ({} cm)",
            (100.0 * e).round_ties_even()
        )),
        Some(_) => {}
    }
    if let Some(p) = pente.filter(|&p| p > PENTE_MAX) {
        raisons.push(format!("pente forte ({} %)", p.round_ties_even()));
    }
    if let Some(r) = rupture.filter(|&r| r > RUPTURE_MAX) {
        raisons.push(format!("rupture de pente ({:.1}°)", r).replace('.', ","));
    }
    Diagnostic {
        part_recue,
        ecart_plan,
        pente,
        rupture,
        raisons,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Altitudes d'un plan à `pente` % en long et `devers` % en travers, avec une `perturbation` sur un nœud sur deux.
    fn plan_de_route(cap: f64, pente: f64, devers: f64, perturbation: f64) -> Vec<Option<f64>> {
        noeuds(cap)
            .iter()
            .enumerate()
            .map(|(k, n)| {
                let bruit = if k % 2 == 0 { perturbation } else { 0.0 };
                Some(100.0 + n.en_long * pente / 100.0 + n.en_travers * devers / 100.0 + bruit)
            })
            .collect()
    }

    #[test]
    fn zone_devant_la_camera() {
        let nord = noeuds(0.0);
        // 13 lignes de 7 nœuds : de 0 à 12 m devant, de -3 à 3 m en travers
        assert_eq!(nord.len(), 13 * 7);
        assert!(
            nord.iter()
                .all(|n| (n.en_long - n.nord).abs() < 1e-9 && (n.en_travers - n.est).abs() < 1e-9)
        );
        // Cap est : devant vaut l'est, la droite est au sud
        let est = noeuds(90.0);
        // Au bord de la zone, cos(90°) n'est pas tout à fait nul : les nœuds à 0 m devant et au sud de l'axe sortent de la
        // zone, comme en Python
        assert_eq!(est.len(), 79);
        assert!(
            est.iter()
                .all(|n| (n.en_long - n.est).abs() < 1e-9 && (n.en_travers + n.nord).abs() < 1e-9)
        );
        assert_eq!(
            points_de_lecture(
                LonLat {
                    lon: 5.0,
                    lat: 47.0
                },
                90.0
            )
            .len(),
            est.len()
        );
    }

    #[test]
    fn route_reguliere_sans_raison() {
        let d = diagnostiquer(37.0, &plan_de_route(37.0, 3.0, 2.0, 0.0));
        assert!(d.raisons.is_empty(), "{:?}", d.raisons);
        assert!(
            (d.pente.unwrap() - 100.0 * (0.03_f64.powi(2) + 0.02_f64.powi(2)).sqrt()).abs() < 1e-6
        );
        assert!(d.ecart_plan.unwrap() < 1e-9 && d.part_recue == 1.0);
    }

    #[test]
    fn chaque_raison() {
        let cap = 10.0;
        let irregulier = diagnostiquer(cap, &plan_de_route(cap, 0.0, 0.0, 0.3));
        assert!(irregulier.raisons[0].starts_with("relief irrégulier ("));
        let forte = diagnostiquer(cap, &plan_de_route(cap, 12.0, 0.0, 0.0));
        assert_eq!(forte.raisons, ["pente forte (12 %)"]);
        let mut partielle = plan_de_route(cap, 0.0, 0.0, 0.0);
        partielle.iter_mut().step_by(4).for_each(|z| *z = None);
        assert_eq!(
            diagnostiquer(cap, &partielle).raisons,
            ["grille partielle (75 %)"]
        );
        // Presque rien de lu : pas de plan
        let illisible = diagnostiquer(cap, &[Some(100.0); 3]);
        assert_eq!(illisible.ecart_plan, None);
        assert!(
            illisible
                .raisons
                .contains(&"relief non lisible".to_string())
        );
        // Rupture : plat sur la moitié proche, puis une montée de 5° sur la moitié lointaine
        let rupture: Vec<Option<f64>> = noeuds(cap)
            .iter()
            .map(|n| Some(100.0 + 5.0_f64.to_radians().tan() * (n.en_long - 6.0).max(0.0)))
            .collect();
        let d = diagnostiquer(cap, &rupture);
        assert!(
            d.raisons.iter().any(|r| r == "rupture de pente (5,0°)"),
            "{:?}",
            d.raisons
        );
    }
}
