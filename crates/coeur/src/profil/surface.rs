// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Dessus du tablier d'un pont sous les travers, lu dans les points classés pont du nuage LiDAR HD : le modèle de terrain,
//! lui, y donne le fond franchi.
//!
//! Un tablier a la même forme sur toute sa longueur : chaque travers réunit les points de plusieurs mètres de pont, leur
//! pente en long retirée. Les bordures en sortent nettes, et un bout de tablier de biais ne raccourcit pas le travers.
//!
//! Le bord se cherche autrement que sur le terrain, dont le bruit et le pas de 50 cm cachent une bordure basse. Règle réglée
//! sur 42 ponts de Côte-d'Or le 26/12/2026 : sur 31 bords relevés à l'œil, 0,11 m d'écart en moyenne, 0,25 m au plus ;
//! l'algorithme du terrain en manquait un quart.

use std::collections::BTreeMap;

use crate::repere::PointLocal;

use super::route::scalaire;
use super::travers::{DemiTravers, Lecture, PAS};

/// Largeur d'une colonne (m), et colonnes par point de terrain.
pub(super) const COLONNE: f64 = 0.25;
const COLONNES_PAR_PAS: usize = (PAS / COLONNE) as usize;

/// Points réunis jusqu'à cette distance de part et d'autre du travers, le long de la route (m).
const DEMI_BANDE: f64 = 5.0;
/// Points au moins par colonne, et part au moins de ce que compte la colonne médiane : le reste est un point
/// mal classé ou un coin du tablier.
const POINTS_MIN: usize = 3;
const PART_MIN: f64 = 0.25;
/// Pente en long lue jusqu'à cette distance de l'origine (m), si les points s'étalent assez le long de la route (écart type,
/// m).
const PENTE_PORTEE: f64 = 2.0;
const PENTE_ETALEMENT: f64 = 0.5;
/// Un trou de lecture plus large que ce nombre de colonnes finit le tablier : au-delà, c'est un autre.
const TROU: usize = 6;
/// Une chute plus forte d'une colonne à l'autre (m) finit le tablier : au-delà, c'est son flanc.
const FLANC: f64 = 0.5;
/// Bord : la surface quitte de plus que cela (m), sur ce nombre de colonnes, la droite des colonnes de chaussée qui les
/// précèdent. Une droite courte suit le bombement de la chaussée sans le prendre pour un bord.
const RESSAUT: f64 = 0.05;
const RESSAUT_COLONNES: usize = 2;
const CHAUSSEE_COLONNES: usize = 8;
const CHAUSSEE_MIN: usize = 4;

/// Point classé pont : position et altitude.
pub type PointDuTablier = (PointLocal, f64);

/// Dessus du tablier sous un demi-travers.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Dessus {
    /// Une altitude par [`COLONNE`] depuis l'origine, jusqu'à la fin du tablier ; vide s'il n'est pas lu.
    altitudes: Vec<f64>,
    /// Bord de la chaussée (m depuis l'origine) : une bordure, sinon la fin du tablier. `None` s'il finit avant l'autre
    /// chaussée, ou presque sous l'origine.
    pub bord: Option<f64>,
}

impl Dessus {
    /// Altitude à l'origine du travers.
    pub fn niveau(&self) -> Option<f64> {
        self.altitudes.first().copied()
    }

    /// (distance à l'origine, altitude) de chaque colonne.
    pub fn points(&self) -> Vec<(f64, f64)> {
        self.altitudes
            .iter()
            .enumerate()
            .map(|(k, &z)| (k as f64 * COLONNE, z))
            .collect()
    }

    /// Altitudes tous les [`PAS`], comme celles du terrain.
    pub fn comme_le_terrain(&self) -> Vec<Option<f64>> {
        self.altitudes
            .iter()
            .step_by(COLONNES_PAR_PAS)
            .copied()
            .map(Some)
            .collect()
    }
}

/// Dessus du tablier sous les demi-travers d'une [`Lecture`], dans leur ordre.
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceDuTablier(Vec<Dessus>);

impl SurfaceDuTablier {
    /// `None` si aucun travers n'est sur le tablier.
    pub fn lire(lecture: &Lecture, points: &[PointDuTablier]) -> Option<Self> {
        let dessus: Vec<Dessus> = lecture
            .travers
            .iter()
            .map(|t| {
                let altitudes = altitudes(t, points).unwrap_or_default();
                let bord = chercher_bord(&altitudes, t.autre_axe.unwrap_or(0.0));
                Dessus { altitudes, bord }
            })
            .collect();
        dessus
            .iter()
            .any(|d| d.niveau().is_some())
            .then_some(Self(dessus))
    }

    /// Dessus du demi-travers de rang `rang` dans la lecture.
    pub(super) fn du_travers(&self, rang: usize) -> Option<&Dessus> {
        self.0.get(rang)
    }

    /// Altitude du tablier à l'origine de chaque travers lu : (distance devant la photo, altitude).
    pub(super) fn niveaux(&self, lecture: &Lecture) -> Vec<(f64, f64)> {
        let mut niveaux: Vec<(f64, f64)> = lecture
            .travers
            .iter()
            .zip(&self.0)
            .filter_map(|(t, dessus)| Some((t.le_long, dessus.niveau()?)))
            .collect();
        niveaux.dedup_by(|a, b| a.0 == b.0);
        niveaux
    }
}

/// Altitude de chaque colonne, de l'origine du demi-travers à la fin du tablier ; `None` si l'origine n'est pas dessus.
fn altitudes(travers: &DemiTravers, points: &[PointDuTablier]) -> Option<Vec<f64>> {
    let sens = PointLocal {
        est: -travers.vers.nord,
        nord: travers.vers.est,
    };
    // (rang de la colonne, distance le long de la route, altitude)
    let dans_la_bande: Vec<(i64, f64, f64)> = points
        .iter()
        .filter_map(|&(p, z)| {
            let ecart = PointLocal {
                est: p.est - travers.origine.est,
                nord: p.nord - travers.origine.nord,
            };
            let le_long = scalaire(ecart, sens);
            let colonne = (scalaire(ecart, travers.vers) / COLONNE).round() as i64;
            (le_long.abs() <= DEMI_BANDE).then_some((colonne, le_long, z))
        })
        .collect();
    let pente = pente_en_long(&dans_la_bande);
    let mut colonnes: BTreeMap<i64, Vec<f64>> = BTreeMap::new();
    for (colonne, le_long, z) in dans_la_bande {
        if colonne >= 0 {
            colonnes
                .entry(colonne)
                .or_default()
                .push(z - pente * le_long);
        }
    }
    let nombre_median = mediane(colonnes.values().map(|c| c.len() as f64).collect())?;
    let assez = (PART_MIN * nombre_median).max(POINTS_MIN as f64);
    colonnes.retain(|_, c| c.len() as f64 >= assez);

    let mut colonnes = colonnes.into_iter();
    let (_, a_l_origine) = colonnes.next().filter(|(colonne, _)| *colonne == 0)?;
    let mut derniere = mediane(a_l_origine)?;
    let mut altitudes = vec![derniere];
    for (colonne, colonne_lue) in colonnes {
        let altitude = mediane(colonne_lue)?;
        let trou = colonne as usize - altitudes.len();
        if trou > TROU || derniere - altitude > FLANC {
            break;
        }
        let pas = (altitude - derniere) / (trou + 1) as f64;
        altitudes.extend((1..=trou).map(|k| derniere + pas * k as f64));
        altitudes.push(altitude);
        derniere = altitude;
    }
    Some(altitudes)
}

/// Bord de la chaussée (m) au-delà de `au_dela`, l'axe de l'autre chaussée s'il y en a une : dernière colonne avant une
/// bordure, sinon la dernière du tablier. `None` si elle est trop courte : au bout d'un pont de biais, un travers n'est lu
/// que d'un côté.
fn chercher_bord(altitudes: &[f64], au_dela: f64) -> Option<f64> {
    let depart = (au_dela / COLONNE).ceil() as usize;
    let chaussee = altitudes.get(depart..).filter(|c| c.len() > CHAUSSEE_MIN)?;
    let bordure = (CHAUSSEE_MIN + 1..chaussee.len()).find(|&i| {
        let precedentes = &chaussee[(i - 1).saturating_sub(CHAUSSEE_COLONNES)..i - 1];
        let ecarts = ecarts_a_la_droite(precedentes, &chaussee[i..]);
        ecarts.iter().all(|&e| e > RESSAUT) || ecarts.iter().all(|&e| e < -RESSAUT)
    });
    let rang = bordure.unwrap_or(chaussee.len()) - 1;
    Some((depart + rang) as f64 * COLONNE)
}

/// Écarts des [`RESSAUT_COLONNES`] premières `suivantes` à la droite des moindres carrés des `precedentes`. Une colonne les
/// sépare, à cheval sur la bordure.
fn ecarts_a_la_droite(precedentes: &[f64], suivantes: &[f64]) -> Vec<f64> {
    let n = precedentes.len() as f64;
    let milieu = (n - 1.0) / 2.0;
    let moyenne = precedentes.iter().sum::<f64>() / n;
    let (mut sxx, mut sxz) = (0.0, 0.0);
    for (k, z) in precedentes.iter().enumerate() {
        let x = k as f64 - milieu;
        sxx += x * x;
        sxz += x * (z - moyenne);
    }
    suivantes
        .iter()
        .take(RESSAUT_COLONNES)
        .enumerate()
        .map(|(k, z)| {
            let x = n + 1.0 + k as f64 - milieu;
            z - moyenne - sxz / sxx * x
        })
        .collect()
}

/// Pente du tablier le long de la route, près de l'origine : chaque colonne est comparée à elle-même, le dévers n'y entre
/// donc pas. Nulle si les points sont trop peu étalés.
fn pente_en_long(points: &[(i64, f64, f64)]) -> f64 {
    let mut colonnes: BTreeMap<i64, Vec<(f64, f64)>> = BTreeMap::new();
    for &(colonne, le_long, z) in points {
        if colonne.abs() as f64 * COLONNE <= PENTE_PORTEE {
            colonnes.entry(colonne).or_default().push((le_long, z));
        }
    }
    let (mut nombre, mut sdd, mut sdz) = (0.0, 0.0, 0.0);
    for colonne in colonnes.values() {
        let n = colonne.len() as f64;
        let md = colonne.iter().map(|p| p.0).sum::<f64>() / n;
        let mz = colonne.iter().map(|p| p.1).sum::<f64>() / n;
        nombre += n;
        sdd += colonne.iter().map(|p| (p.0 - md).powi(2)).sum::<f64>();
        sdz += colonne.iter().map(|p| (p.0 - md) * (p.1 - mz)).sum::<f64>();
    }
    if sdd > nombre * PENTE_ETALEMENT.powi(2) {
        sdz / sdd
    } else {
        0.0
    }
}

fn mediane(mut valeurs: Vec<f64>) -> Option<f64> {
    valeurs.sort_by(f64::total_cmp);
    valeurs.get(valeurs.len() / 2).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Altitudes d'une chaussée d'après leur valeur en `x` mètres.
    fn chaussee(fin: f64, z: impl Fn(f64) -> f64) -> Vec<f64> {
        (0..=(fin / COLONNE) as usize)
            .map(|k| z(k as f64 * COLONNE))
            .collect()
    }

    /// Bordure presque noyée par les rechargements d'enrobé : 7 cm repris en 50 cm après le caniveau (D959, D961).
    #[test]
    fn une_bordure_basse_est_vue() {
        let z = chaussee(4.5, |x| {
            -0.025 * x + ((x - 3.0).clamp(0.0, 0.5)) * 0.28 / 2.0
        });
        assert_eq!(chercher_bord(&z, 0.0), Some(3.25));
    }

    /// Depuis la caméra, dans sa voie, le sommet du bombement n'est pas un bord.
    #[test]
    fn le_sommet_du_bombement_n_est_pas_un_bord() {
        let toit = |x: f64| -0.025 * (x - 1.75).abs();
        let z = chaussee(6.0, |x| toit(x) + if x > 5.0 { 0.12 } else { 0.0 });
        assert_eq!(chercher_bord(&z, 0.0), Some(5.0));
    }

    /// Le tablier ne va pas jusqu'à l'autre chaussée : elle a son propre pont, rien n'est dit de son bord.
    #[test]
    fn sans_l_autre_chaussee_pas_de_bord() {
        let z = chaussee(6.0, |_| 0.0);
        assert_eq!(chercher_bord(&z, 10.0), None);
        assert_eq!(chercher_bord(&[], 0.0), None);
    }

    /// Bout d'un pont de biais : une ou deux colonnes lues ne font pas un bord au pied de la caméra.
    #[test]
    fn un_tablier_lu_a_peine_n_a_pas_de_bord() {
        assert_eq!(chercher_bord(&chaussee(0.0, |_| 0.0), 0.0), None);
        assert_eq!(chercher_bord(&chaussee(0.5, |_| 0.0), 0.0), None);
        assert_eq!(chercher_bord(&chaussee(1.5, |_| 0.0), 0.0), Some(1.5));
    }
}
