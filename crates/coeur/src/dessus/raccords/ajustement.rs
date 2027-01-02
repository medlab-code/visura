// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Ajustement commun des poses : les écarts mesurés entre les photos, deux à deux, déterminent la correction de chaque
//! inconnue libre, avec un a priori sur chacune.
//!
//! Chaque mesure est un écart le long d'une direction, en un point du sol, entre le dessin de la photo `i` et celui de la
//! photo `j`. Une correction `s` des inconnues déplace le contenu de chaque dessin ; la jacobienne ([`Camera::jacobienne`])
//! donne ce déplacement par unité d'inconnue, relief compris. L'écart devient nul quand `Σ J_i s_i − Σ J_j s_j = écart`.
//! Moindres carrés robustes (coupure à 3 écarts), a priori ajouté à la diagonale, puis deuxième tour sur des images
//! redessinées avec la première correction (la jacobienne et les blocs changent un peu).
//!
//! Méthode : cas « incl » de l'étude D4 du 18/12/2026 (`ajuster`, `moindres`, `lignes_de` du banc).

use std::sync::atomic::{AtomicBool, Ordering};

use crate::dessus::raccords::blocs::{self, POUR_L_AJUSTEMENT};
use crate::dessus::raccords::camera::{Camera, Correction, INCONNUES};
use crate::dessus::raccords::dessin::{Dessin, PORTEE_SURE, Repere, dessiner};
use crate::dessus::raccords::gris::Panorama;
use crate::dessus::raccords::outils::{en_parallele, resoudre};
use crate::mediane::mediane;
use crate::repere::PointLocal;

/// Tours de l'ajustement : un premier, puis un second sur les images redessinées avec la correction du premier.
const TOURS: usize = 2;
/// Distance (m) entre deux photos au-delà de laquelle on ne les apparie pas : banc de l'étude D4 (`ajuster`, 13 m).
const DISTANCE_MAX_DE_LA_PAIRE: f64 = 13.0;
/// Écart-type (m) d'une mesure de bloc, pour pondérer l'a priori : `sigma=.02` de `moindres` (banc), et `0.02 / s` de
/// `JOIN_PRIOR`, `src/dessus-cv.js:614`.
const SIGMA_DE_LA_MESURE: f64 = 0.02;
/// Passes de la coupure robuste : `passes=6` de `moindres` (banc).
const PASSES: usize = 6;
/// Mesures conservées au moins pour résoudre : `16` de `moindres` (banc), `keep.filter(Boolean).length < 16` de `alignJoin`.
const MESURES_MIN: usize = 16;
/// Coupure (écarts robustes) au-delà de laquelle une mesure est une fausse correspondance : `3 * sd`, `alignJoin`.
const COUPURE: f64 = 3.0;
/// Écart-type robuste = 1,4826 × médiane des écarts absolus, plus un plancher (m) : `alignJoin`.
const FACTEUR_MAD: f64 = 1.4826;
const PLANCHER_DE_L_ECART: f64 = 0.005;

/// Une inconnue libre : (photo, inconnue) et son écart-type a priori (m ou degrés).
#[derive(Clone, Copy, Debug)]
pub struct Libre {
    pub photo: usize,
    pub inconnue: usize,
    pub a_priori: f64,
}

/// Un écart mesuré entre les dessins des photos `paire.0` et `paire.1`, avec l'effet de chaque inconnue de ces photos.
struct Equation {
    paire: (usize, usize),
    mesure: blocs::Mesure,
    effets: (Correction, Correction),
}

/// Ce qui reste d'un écart après la correction : le point, la direction où il est lu, sa valeur (m).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EcartRestant {
    /// Photos comparées : rangs dans la liste donnée (0 : la photo affichée). La valeur est le décalage du contenu de la
    /// seconde par rapport à la première.
    pub paire: (usize, usize),
    pub point: PointLocal,
    pub direction: [f64; 2],
    pub valeur: f64,
}

/// Résultat de l'ajustement.
#[derive(Clone, Debug)]
pub struct Ajuste {
    /// Correction de chaque photo (zéro pour une inconnue non libre).
    pub corrections: Vec<Correction>,
    /// Mesures retenues par la coupure robuste du dernier tour, et mesures faites.
    pub retenues: usize,
    pub faites: usize,
    /// Écart-type robuste (m) des résidus du dernier tour.
    pub dispersion: f64,
    /// Écarts qui restent aux mesures retenues du dernier tour.
    pub restes: Vec<EcartRestant>,
}

/// Pas assez de mesures pour ajuster (photo sans texture, sans recouvrement) : moins de [`MESURES_MIN`] retenues.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PeuDeMesures {
    pub faites: usize,
    pub retenues: usize,
}

/// Solution des moindres carrés robustes.
struct Solution {
    inconnues: Vec<f64>,
    retenues: Vec<bool>,
    ecart_type: f64,
}

/// Moindres carrés robustes de `lignes · s = y` (`lignes` : `y.len()` lignes de `a_priori.len()` colonnes), avec un a priori
/// d'écart-type `a_priori[c]` sur chaque inconnue (sa raideur est `(σ / a_priori)²`). Les mesures à plus de [`COUPURE`]
/// écarts robustes sont écartées, jusqu'à stabilité ou [`PASSES`] passes. `Err(retenues)` s'il en reste moins de
/// [`MESURES_MIN`].
fn moindres_carres(lignes: &[f64], y: &[f64], a_priori: &[f64]) -> Result<Solution, usize> {
    let k = a_priori.len();
    if k == 0 {
        return Err(0);
    }
    let mut retenues = vec![true; y.len()];
    let mut solution = Vec::new();
    let mut ecart_type = 0.0;
    let assez = |retenues: &[bool]| {
        let nombre = retenues.iter().filter(|&&r| r).count();
        if nombre < MESURES_MIN {
            Err(nombre)
        } else {
            Ok(nombre)
        }
    };
    for _ in 0..PASSES {
        let nombre = assez(&retenues)?;
        let mut normale = vec![0.0; k * k];
        let mut second_membre = vec![0.0; k];
        for (n, ligne) in lignes
            .chunks_exact(k)
            .enumerate()
            .filter(|(n, _)| retenues[*n])
        {
            for i in 0..k {
                second_membre[i] += ligne[i] * y[n];
                for j in 0..k {
                    normale[i * k + j] += ligne[i] * ligne[j];
                }
            }
        }
        for (i, sigma) in a_priori.iter().enumerate() {
            normale[i * k + i] += (SIGMA_DE_LA_MESURE / sigma).powi(2);
        }
        let Some(inconnues) = resoudre(normale, second_membre) else {
            return Err(nombre);
        };
        let residus: Vec<f64> = lignes
            .chunks_exact(k)
            .zip(y)
            .map(|(ligne, y)| {
                y - ligne
                    .iter()
                    .zip(&inconnues)
                    .map(|(l, s)| l * s)
                    .sum::<f64>()
            })
            .collect();
        let mad = mediane(
            residus
                .iter()
                .zip(&retenues)
                .filter(|(_, r)| **r)
                .map(|(r, _)| r.abs()),
        );
        ecart_type = FACTEUR_MAD * mad.unwrap_or(0.0) + PLANCHER_DE_L_ECART;
        let nouvelles: Vec<bool> = residus
            .iter()
            .map(|r| r.abs() < COUPURE * ecart_type)
            .collect();
        let stable = nouvelles == retenues;
        retenues = nouvelles;
        solution = inconnues;
        if stable {
            break;
        }
    }
    // Sans stabilité, la dernière passe a encore pu en écarter.
    assez(&retenues)?;
    Ok(Solution {
        inconnues: solution,
        retenues,
        ecart_type,
    })
}

/// Photo à ajuster : sa caméra et son panorama.
pub struct Entree<'a> {
    pub camera: Camera<'a>,
    pub panorama: &'a Panorama,
}

/// Paires de photos assez proches pour se recouvrir, `i < j`.
fn paires(entrees: &[Entree]) -> Vec<(usize, usize)> {
    let distance = |i: usize, j: usize| {
        let (a, b) = (
            entrees[i].camera.photo.position,
            entrees[j].camera.photo.position,
        );
        (a.est - b.est).hypot(a.nord - b.nord)
    };
    (0..entrees.len())
        .flat_map(|i| (i + 1..entrees.len()).map(move |j| (i, j)))
        .filter(|&(i, j)| distance(i, j) <= DISTANCE_MAX_DE_LA_PAIRE)
        .collect()
}

/// Équations d'une paire : écarts entre les dessins `i` et `j`, avec l'effet de chaque inconnue (la direction de lecture
/// appliquée à la jacobienne).
fn equations_de_la_paire(
    (i, j): (usize, usize),
    entrees: &[Entree],
    dessins: &[crate::dessus::raccords::dessin::VueDessin<'_>],
    corrections: &[Correction],
    repere: &Repere,
) -> Vec<Equation> {
    let effet = |k: usize, mesure: &blocs::Mesure| {
        let jacobienne = entrees[k].camera.jacobienne(&corrections[k], mesure.point);
        std::array::from_fn(|q| {
            jacobienne[q][0] * mesure.direction[0] + jacobienne[q][1] * mesure.direction[1]
        })
    };
    blocs::mesurer_vues(dessins[i], dessins[j], repere, &POUR_L_AJUSTEMENT, None)
        .into_iter()
        .map(|mesure| Equation {
            paire: (i, j),
            effets: (effet(i, &mesure), effet(j, &mesure)),
            mesure,
        })
        .collect()
}

/// Ajuste les inconnues `libres` des photos `entrees` sur les écarts de leurs dessins deux à deux. `repere` : grille
/// commune.
pub fn ajuster(
    entrees: &[Entree],
    libres: &[Libre],
    repere: &Repere,
) -> Result<Ajuste, PeuDeMesures> {
    ajuster_avec_arret(entrees, libres, repere, &AtomicBool::new(false))
        .expect("sans demande d'arrêt")
}

/// Comme [`ajuster`], mais s'interrompt et renvoie `None` dès que `arret` passe à `true` entre deux tours.
pub(crate) fn ajuster_avec_arret(
    entrees: &[Entree],
    libres: &[Libre],
    repere: &Repere,
    arret: &AtomicBool,
) -> Option<Result<Ajuste, PeuDeMesures>> {
    ajuster_avec_initiaux(entrees, libres, repere, None, arret)
}

/// Comme [`ajuster_avec_arret`], en réutilisant les dessins initiaux `initiaux` au premier tour lorsqu'ils sont fournis.
pub(crate) fn ajuster_avec_initiaux(
    entrees: &[Entree],
    libres: &[Libre],
    repere: &Repere,
    initiaux: Option<&[crate::dessus::raccords::dessin::VueDessin<'_>]>,
    arret: &AtomicBool,
) -> Option<Result<Ajuste, PeuDeMesures>> {
    let paires = paires(entrees);
    let mut corrections = vec![[0.0; INCONNUES]; entrees.len()];
    let a_priori: Vec<f64> = libres.iter().map(|l| l.a_priori).collect();
    let mut dernier = None;
    for tour in 0..TOURS {
        if arret.load(Ordering::Relaxed) {
            return None;
        }
        let equations: Vec<Equation> = if tour == 0
            && let Some(vues) = initiaux
        {
            en_parallele(&paires, |&paire| {
                equations_de_la_paire(paire, entrees, vues, &corrections, repere)
            })
            .into_iter()
            .flatten()
            .collect()
        } else {
            let dessins = en_parallele(&(0..entrees.len()).collect::<Vec<_>>(), |&k| {
                dessiner(
                    &entrees[k].camera,
                    &corrections[k],
                    entrees[k].panorama,
                    repere,
                    PORTEE_SURE,
                )
            });
            let vues: Vec<crate::dessus::raccords::dessin::VueDessin<'_>> =
                dessins.iter().map(Dessin::vue).collect();
            en_parallele(&paires, |&paire| {
                equations_de_la_paire(paire, entrees, &vues, &corrections, repere)
            })
            .into_iter()
            .flatten()
            .collect()
        };
        let (lignes, y) = systeme(&equations, libres, &corrections);
        let solution = match moindres_carres(&lignes, &y, &a_priori) {
            Ok(solution) => solution,
            Err(retenues) => {
                return Some(Err(PeuDeMesures {
                    faites: equations.len(),
                    retenues,
                }));
            }
        };
        for (libre, valeur) in libres.iter().zip(&solution.inconnues) {
            corrections[libre.photo][libre.inconnue] = *valeur;
        }
        dernier = Some((equations, lignes, y, solution));
    }
    let (equations, lignes, y, solution) = dernier.expect("au moins un tour");
    Some(Ok(Ajuste {
        corrections,
        retenues: solution.retenues.iter().filter(|&&r| r).count(),
        faites: equations.len(),
        dispersion: solution.ecart_type,
        restes: ecarts_restants(&equations, &lignes, &y, &solution),
    }))
}

/// Lignes (une par équation, une colonne par inconnue libre) et second membre du système, ramené à la correction totale :
/// les images ayant été dessinées avec `corrections`, on ajoute l'effet de ces corrections aux écarts mesurés.
fn systeme(
    equations: &[Equation],
    libres: &[Libre],
    corrections: &[Correction],
) -> (Vec<f64>, Vec<f64>) {
    let mut lignes = Vec::with_capacity(equations.len() * libres.len());
    let mut y = Vec::with_capacity(equations.len());
    for e in equations {
        let ligne: Vec<f64> = libres
            .iter()
            .map(|l| match (l.photo == e.paire.0, l.photo == e.paire.1) {
                (true, _) => e.effets.0[l.inconnue],
                (_, true) => -e.effets.1[l.inconnue],
                _ => 0.0,
            })
            .collect();
        let deja_corrige: f64 = libres
            .iter()
            .zip(&ligne)
            .map(|(l, effet)| effet * corrections[l.photo][l.inconnue])
            .sum();
        y.push(e.mesure.ecart + deja_corrige);
        lignes.extend(ligne);
    }
    (lignes, y)
}

/// Écarts qui restent aux mesures retenues : `y − lignes · s`, avec le point et la direction de chaque mesure.
fn ecarts_restants(
    equations: &[Equation],
    lignes: &[f64],
    y: &[f64],
    solution: &Solution,
) -> Vec<EcartRestant> {
    let k = solution.inconnues.len();
    equations
        .iter()
        .enumerate()
        .filter(|(n, _)| solution.retenues[*n])
        .map(|(n, e)| {
            let predit: f64 = lignes[n * k..(n + 1) * k]
                .iter()
                .zip(&solution.inconnues)
                .map(|(l, s)| l * s)
                .sum();
            EcartRestant {
                paire: e.paire,
                point: PointLocal {
                    est: e.mesure.point[0],
                    nord: e.mesure.point[1],
                },
                direction: e.mesure.direction,
                valeur: y[n] - predit,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Génère `n` lignes de deux inconnues et `y = 2 x0 − 1 x1` plus un petit bruit déterministe.
    fn droite(n: usize, bruit: f64) -> (Vec<f64>, Vec<f64>) {
        let mut lignes = Vec::new();
        let mut y = Vec::new();
        for k in 0..n {
            let (a, b) = ((k as f64 * 0.37).sin(), (k as f64 * 0.91).cos());
            lignes.extend([a, b]);
            y.push(2.0 * a - b + bruit * ((k * 7919 % 13) as f64 - 6.0) / 6.0);
        }
        (lignes, y)
    }

    #[test]
    fn les_moindres_carres_retrouvent_les_inconnues() {
        let (lignes, y) = droite(200, 0.002);
        let s = moindres_carres(&lignes, &y, &[10.0, 10.0]).unwrap();
        assert!((s.inconnues[0] - 2.0).abs() < 0.01 && (s.inconnues[1] + 1.0).abs() < 0.01);
        assert!(s.retenues.iter().all(|&r| r));
    }

    #[test]
    fn les_fausses_correspondances_sont_ecartees() {
        let (lignes, mut y) = droite(200, 0.002);
        // Un quart des mesures est faux, de 0,3 à 1,2 m
        for (k, v) in y.iter_mut().enumerate().filter(|(k, _)| k % 4 == 0) {
            *v += 0.3 + 0.9 * ((k * 31 % 17) as f64 / 17.0);
        }
        let s = moindres_carres(&lignes, &y, &[10.0, 10.0]).unwrap();
        assert!(
            (s.inconnues[0] - 2.0).abs() < 0.02 && (s.inconnues[1] + 1.0).abs() < 0.02,
            "{:?}",
            s.inconnues
        );
        assert!(
            s.retenues
                .iter()
                .enumerate()
                .all(|(k, &r)| r == (k % 4 != 0))
        );
    }

    #[test]
    fn trop_peu_de_mesures_apres_la_derniere_passe() {
        // Chaque passe écarte la plus grande mesure : encore 16 à la sixième, qui en laisse 15
        let y: Vec<f64> = (0..21).map(|k| 0.01 * 1.7_f64.powi(k)).collect();
        assert_eq!(moindres_carres(&[1.0; 21], &y, &[10.0]).err(), Some(15));
    }

    #[test]
    fn l_a_priori_retient_une_inconnue_que_les_mesures_ne_voient_pas() {
        // La seconde colonne est nulle : sans a priori le système serait singulier ; avec, l'inconnue reste à 0
        let lignes: Vec<f64> = (0..40)
            .flat_map(|k| [(k as f64 * 0.3).sin(), 0.0])
            .collect();
        let y: Vec<f64> = (0..40).map(|k| 3.0 * (k as f64 * 0.3).sin()).collect();
        let s = moindres_carres(&lignes, &y, &[10.0, 0.5]).unwrap();
        assert!((s.inconnues[0] - 3.0).abs() < 0.01 && s.inconnues[1].abs() < 1e-9);
    }

    #[test]
    fn un_a_priori_serre_tient_l_inconnue() {
        // Deux colonnes égales : l'a priori serré sur la première rejette tout sur la seconde
        let lignes: Vec<f64> = (0..40).flat_map(|k| [(k as f64 * 0.3).sin(); 2]).collect();
        let y: Vec<f64> = (0..40).map(|k| 3.0 * (k as f64 * 0.3).sin()).collect();
        let s = moindres_carres(&lignes, &y, &[1e-4, 10.0]).unwrap();
        assert!(
            s.inconnues[0].abs() < 0.01 && (s.inconnues[1] - 3.0).abs() < 0.01,
            "{:?}",
            s.inconnues
        );
    }

    #[test]
    fn trop_peu_de_mesures_est_refuse() {
        let (lignes, y) = droite(15, 0.0);
        assert_eq!(moindres_carres(&lignes, &y, &[1.0, 1.0]).err(), Some(15));
    }

    #[test]
    fn aucune_inconnue_libre_est_refuse_sans_panique() {
        assert_eq!(moindres_carres(&[], &[], &[]).err(), Some(0));
    }
}
