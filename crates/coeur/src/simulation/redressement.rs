// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Bord de chaussée redressé : la courbe la plus tendue qui reste à la précision d'un clic des points cliqués. Une
//! courbe passant par chaque point suivrait l'imprécision de la main, et la peinture ondulerait.
//!
//! Spline cubique de lissage de Reinsch (« Smoothing by spline functions », Numerische Mathematik 10, 1967), dont la
//! tension est réglée par l'écart admis. À la limite, c'est la droite des moindres carrés.

use serde::{Deserialize, Serialize};

use crate::repere::PointLocal;

/// Écart-type (m) d'un bord de chaussée, dont l'arête est irrégulière : choix de Visura.
const IRREGULARITE: f64 = 0.05;
/// Écart-type (degrés) d'un clic dans la photo : choix de Visura, deux ou trois pixels à l'écran.
const PRECISION_DU_CLIC: f64 = 0.1;
/// Bornes de la tension essayée (puissances de 10) et nombre de dichotomies : choix de Visura, bien au-delà des routes.
const TENSIONS: [f64; 2] = [-9.0, 12.0];
const DICHOTOMIES: usize = 60;
/// Reprises de l'écart restant (« twicing » de Tukey) : choix de Visura. Tendue, la courbe coupe les virages ; l'écart,
/// lissé à son tour, l'y ramène sans rendre l'ondulation des clics.
const REPRISES: usize = 8;

/// Façon de relier les points cliqués d'un bord.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TraceDuBord {
    /// La courbe la plus tendue à la précision des clics.
    #[default]
    Redresse,
    /// La courbe qui passe par chaque clic.
    ParLesClics,
}

/// Écart-type (m) en travers de la route de chaque point cliqué, vu d'une caméra à `hauteur` m du sol : loin, une même
/// erreur de clic déplace plus le point.
fn ecarts_types(points: &[PointLocal], hauteur: f64) -> Vec<f64> {
    let clic = PRECISION_DU_CLIC.to_radians();
    (0..points.len())
        .map(|i| {
            let p = points[i];
            let (a, b) = (
                points[i.saturating_sub(1)],
                points[(i + 1).min(points.len() - 1)],
            );
            let (de, dn) = (b.est - a.est, b.nord - a.nord);
            let distance = p.est.hypot(p.nord);
            let produit = (distance * de.hypot(dn)).max(1e-9);
            let en_travers = (p.est * dn - p.nord * de) / produit;
            let en_long = (p.est * de + p.nord * dn) / produit;
            let cote = distance * clic * en_long;
            let profondeur = distance.powi(2) / hauteur.max(0.5) * clic * en_travers;
            IRREGULARITE.hypot(cote).hypot(profondeur)
        })
        .collect()
}

/// Spline cubique naturelle : valeurs et dérivées secondes aux nœuds `t`.
struct Spline {
    t: Vec<f64>,
    valeurs: Vec<[f64; 2]>,
    secondes: Vec<[f64; 2]>,
}

impl Spline {
    /// Spline de lissage de tension `alpha`, et la somme des carrés des écarts réduits aux points.
    fn lissee(t: &[f64], points: &[[f64; 2]], sigma: &[f64], alpha: f64) -> (Self, f64) {
        let n = t.len();
        let m = n - 2;
        let h: Vec<f64> = t.windows(2).map(|p| p[1] - p[0]).collect();
        // Colonne j de Q : trois termes, aux nœuds j, j + 1 et j + 2
        let q = |j: usize| {
            let (a, b) = (1.0 / h[j], 1.0 / h[j + 1]);
            [a, -a - b, b]
        };
        let v: Vec<f64> = sigma.iter().map(|s| s * s).collect();
        // Diagonales de R + alpha Qᵀ D² Q, factorisée en L D Lᵀ
        let (mut d, mut l1, mut l2) = (vec![0.0; m], vec![0.0; m], vec![0.0; m]);
        let mut x = vec![[0.0; 2]; m];
        for j in 0..m {
            let c = q(j);
            let mut diagonale = (h[j] + h[j + 1]) / 3.0
                + alpha * (0..3).map(|k| c[k] * c[k] * v[j + k]).sum::<f64>();
            let mut second = [0, 1]
                .map(|k| c[0] * points[j][k] + c[1] * points[j + 1][k] + c[2] * points[j + 2][k]);
            if j >= 2 {
                let e = alpha * c[0] * q(j - 2)[2] * v[j];
                l2[j] = e / d[j - 2];
                diagonale -= l2[j] * e;
                for (s, avant) in second.iter_mut().zip(x[j - 2]) {
                    *s -= l2[j] * avant;
                }
            }
            if j >= 1 {
                let p = q(j - 1);
                let mut e = h[j] / 6.0 + alpha * (c[0] * p[1] * v[j] + c[1] * p[2] * v[j + 1]);
                if j >= 2 {
                    e -= l2[j] * l1[j - 1] * d[j - 2];
                }
                l1[j] = e / d[j - 1];
                diagonale -= l1[j] * e;
                for (s, avant) in second.iter_mut().zip(x[j - 1]) {
                    *s -= l1[j] * avant;
                }
            }
            d[j] = diagonale;
            x[j] = second;
        }
        for j in (0..m).rev() {
            for k in 0..2 {
                x[j][k] /= d[j];
                if j + 1 < m {
                    x[j][k] -= l1[j + 1] * x[j + 1][k];
                }
                if j + 2 < m {
                    x[j][k] -= l2[j + 2] * x[j + 2][k];
                }
            }
        }
        let mut valeurs = points.to_vec();
        for (j, seconde) in x.iter().enumerate() {
            for (i, c) in q(j).into_iter().enumerate() {
                for k in 0..2 {
                    valeurs[j + i][k] -= alpha * v[j + i] * c * seconde[k];
                }
            }
        }
        let ecart = somme_des_ecarts(points, &valeurs, sigma);
        let mut secondes = vec![[0.0; 2]];
        secondes.extend(x);
        secondes.push([0.0; 2]);
        let spline = Self {
            t: t.to_vec(),
            valeurs,
            secondes,
        };
        (spline, ecart)
    }

    /// Point du segment `i`, à la fraction `u`.
    fn point(&self, i: usize, u: f64) -> PointLocal {
        let h = self.t[i + 1] - self.t[i];
        let w = 1.0 - u;
        let [est, nord] = [0, 1].map(|k| {
            w * self.valeurs[i][k]
                + u * self.valeurs[i + 1][k]
                + h * h / 6.0
                    * ((w.powi(3) - w) * self.secondes[i][k]
                        + (u.powi(3) - u) * self.secondes[i + 1][k])
        });
        PointLocal { est, nord }
    }

    /// Ajoute à la courbe l'écart qui reste aux points, lissé de même.
    fn reprendre(&mut self, points: &[[f64; 2]], sigma: &[f64], tension: f64) {
        let restes: Vec<[f64; 2]> = points
            .iter()
            .zip(&self.valeurs)
            .map(|(p, v)| [p[0] - v[0], p[1] - v[1]])
            .collect();
        let (reste, _) = Self::lissee(&self.t, &restes, sigma, tension);
        for (ici, ajout) in [
            (&mut self.valeurs, &reste.valeurs),
            (&mut self.secondes, &reste.secondes),
        ] {
            for (a, b) in ici.iter_mut().zip(ajout) {
                a[0] += b[0];
                a[1] += b[1];
            }
        }
    }

    /// Points de la courbe tous les `pas` m environ, nœuds compris.
    fn sommets(&self, pas: f64) -> Vec<PointLocal> {
        let mut sommets = vec![self.point(0, 0.0)];
        for (i, paire) in self.t.windows(2).enumerate() {
            let morceaux = ((paire[1] - paire[0]) / pas).ceil().max(1.0) as usize;
            sommets.extend((1..=morceaux).map(|k| self.point(i, k as f64 / morceaux as f64)));
        }
        sommets
    }
}

/// Somme des carrés des écarts, chacun rapporté à son écart-type.
fn somme_des_ecarts(points: &[[f64; 2]], valeurs: &[[f64; 2]], sigma: &[f64]) -> f64 {
    points
        .iter()
        .zip(valeurs)
        .zip(sigma)
        .map(|((p, v), s)| ((p[0] - v[0]).powi(2) + (p[1] - v[1]).powi(2)) / (s * s))
        .sum()
}

/// Droite des moindres carrés pondérés, aux nœuds `t`.
fn droite(t: &[f64], points: &[[f64; 2]], sigma: &[f64]) -> Vec<[f64; 2]> {
    let poids: Vec<f64> = sigma.iter().map(|s| 1.0 / (s * s)).collect();
    let total: f64 = poids.iter().sum();
    let moyenne =
        |f: &dyn Fn(usize) -> f64| (0..t.len()).map(|i| poids[i] * f(i)).sum::<f64>() / total;
    let milieu = moyenne(&|i| t[i]);
    let inertie = moyenne(&|i| (t[i] - milieu).powi(2));
    let [est, nord] = [0, 1].map(|k| {
        let centre = moyenne(&|i| points[i][k]);
        let pente = moyenne(&|i| (t[i] - milieu) * points[i][k]) / inertie;
        (centre, pente)
    });
    t.iter()
        .map(|&s| [est, nord].map(|(centre, pente)| centre + pente * (s - milieu)))
        .collect()
}

/// Sommets, tous les `pas` m environ, de la courbe redressée passant près des `points` distincts et ordonnés, cliqués
/// d'une caméra à `hauteur` m du sol, à l'origine du repère.
pub(super) fn redresser(points: &[PointLocal], hauteur: f64, pas: f64) -> Vec<PointLocal> {
    let n = points.len();
    if n < 3 {
        return points.to_vec();
    }
    let sigma = ecarts_types(points, hauteur);
    let mut t = vec![0.0];
    for paire in points.windows(2) {
        let longueur = (paire[1].est - paire[0].est).hypot(paire[1].nord - paire[0].nord);
        t.push(t[t.len() - 1] + longueur);
    }
    let points: Vec<[f64; 2]> = points.iter().map(|p| [p.est, p.nord]).collect();
    // Écart attendu de clics à cette précision, borne haute de Reinsch
    let admis = n as f64 + (2.0 * n as f64).sqrt();
    let valeurs = droite(&t, &points, &sigma);
    if somme_des_ecarts(&points, &valeurs, &sigma) <= admis {
        let secondes = vec![[0.0; 2]; n];
        return Spline {
            t,
            valeurs,
            secondes,
        }
        .sommets(pas);
    }
    // L'écart croît avec la tension : la plus grande qui le garde admis
    let [mut bas, mut haut] = TENSIONS;
    for _ in 0..DICHOTOMIES {
        let milieu = f64::midpoint(bas, haut);
        if Spline::lissee(&t, &points, &sigma, 10_f64.powf(milieu)).1 <= admis {
            bas = milieu;
        } else {
            haut = milieu;
        }
    }
    let tension = 10_f64.powf(bas);
    let (mut spline, _) = Spline::lissee(&t, &points, &sigma, tension);
    for _ in 0..REPRISES {
        spline.reprendre(&points, &sigma, tension);
    }
    spline.sommets(pas)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::courbe::Courbe;
    use crate::simulation::essais::{point, sur_la_route};

    const HAUTEUR: f64 = 2.0;

    fn redressee(points: &[PointLocal]) -> Courbe {
        Courbe::redressee(points, HAUTEUR).expect("courbe")
    }

    /// Plus grand écart (m) en travers, tous les mètres, entre `courbe` et la route de rayon `rayon`.
    fn ecart_a_la_route(courbe: &Courbe, rayon: Option<f64>, jusqu_a: f64) -> f64 {
        (0..=(jusqu_a as usize))
            .map(|s| courbe.projeter(sur_la_route(rayon, s as f64)).1.abs())
            .fold(0.0, f64::max)
    }

    #[test]
    fn des_clics_hesitants_le_long_d_une_droite_donnent_une_droite() {
        // Écarts (m) relevés sur un bord droit cliqué à la main
        let clics = [
            (0.01, 3.0),
            (-0.03, 4.2),
            (-0.07, 5.6),
            (0.0, 9.3),
            (0.06, 15.0),
            (0.08, 26.8),
            (-0.05, 53.0),
        ]
        .map(|(ecart, nord)| point(3.5 + ecart, nord));
        let courbe = redressee(&clics);
        let [a, b, c] = [0.0, 0.5, 1.0].map(|u| courbe.point(u * courbe.longueur(), 0.0));
        let fleche = (a.est + c.est) / 2.0 - b.est;
        assert!(fleche.abs() < 1e-9, "{fleche}");
        for p in clics {
            // Le dernier clic, à 53 m, vaut moins : la même erreur de main y déplace plus le point
            let ecart = courbe.projeter(p).1.abs();
            assert!(
                ecart < if p.nord < 30.0 { 0.12 } else { 0.25 },
                "{p:?} {ecart}"
            );
        }
    }

    #[test]
    fn un_virage_reste_un_virage() {
        for rayon in [60.0, -60.0, 150.0, 400.0] {
            let clics: Vec<_> = (0..9)
                .map(|k| sur_la_route(Some(rayon), f64::from(k) * 7.0))
                .collect();
            let ecart = ecart_a_la_route(&redressee(&clics), Some(rayon), 25.0);
            assert!(ecart < 0.15, "{rayon} : {ecart}");
        }
    }

    #[test]
    fn plus_de_clics_ne_font_pas_onduler_un_virage() {
        let mut graine = 7_u64;
        let mut hasard = || {
            graine = graine
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (graine >> 40) as f64 / f64::from(1_u32 << 24) * 2.0 - 1.0
        };
        let clics: Vec<_> = (0..25)
            .map(|k| {
                let p = sur_la_route(Some(200.0), f64::from(k) * 2.0);
                point(p.est + 0.06 * hasard(), p.nord + 0.06 * hasard())
            })
            .collect();
        let ondulation = |courbe: &Courbe| {
            // Changements de cap (radians) tous les mètres, à comparer à ceux d'un arc de 200 m
            let caps: Vec<f64> = (1..47)
                .map(|s| {
                    let [a, b] = [0.0, 1.0].map(|d| courbe.point(f64::from(s) + d, 0.0));
                    (b.est - a.est).atan2(b.nord - a.nord)
                })
                .collect();
            caps.windows(2)
                .map(|c| (c[1] - c[0]).abs())
                .fold(0.0, f64::max)
        };
        let exacte = ondulation(&Courbe::par(&clics).expect("courbe"));
        let redressee = ondulation(&redressee(&clics));
        assert!(
            redressee < 0.012 && exacte > 3.0 * redressee,
            "{redressee} {exacte}"
        );
    }

    #[test]
    fn les_cas_limites_donnent_une_courbe_ou_rien() {
        assert!(Courbe::redressee(&[point(1.0, 1.0)], HAUTEUR).is_none());
        assert!(Courbe::redressee(&[point(1.0, 1.0); 5], HAUTEUR).is_none());
        let deux = redressee(&[point(1.0, 1.0), point(1.0, 21.0)]);
        assert!((deux.longueur() - 20.0).abs() < 1e-9);
        // Un angle droit, des points très serrés, un point sous la caméra
        for clics in [
            vec![point(0.0, 0.0), point(0.0, 20.0), point(20.0, 20.0)],
            (0..200).map(|k| point(3.0, f64::from(k) * 0.02)).collect(),
            vec![point(0.0, 0.0), point(0.0, 0.02), point(0.0, 80.0)],
        ] {
            let courbe = redressee(&clics);
            assert!(courbe.longueur().is_finite() && courbe.longueur() > 1.0);
        }
    }
}
