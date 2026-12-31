// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Écarts entre deux dessins par corrélation normée de blocs (FFT).
//!
//! Un bloc du premier dessin (le gabarit) est cherché dans une fenêtre plus large du second. Le score est la corrélation
//! normée (division par l'écart-type du gabarit et de la zone comparée). Le pic est affiné par une quadrique sur 5 × 5
//! scores ; seules comptent les directions propres où il est net (courbure sous [`COURBURE_MIN`]), car le long d'un
//! bord ou d'une ligne le décalage n'est connu que en travers.
//!
//! Deux blocs passent ensemble dans la même FFT inverse (la corrélation du second en partie imaginaire), et la fenêtre et
//! le gabarit d'un même bloc dans une seule FFT directe : `blockShifts`, `src/dessus-cv.js:777`. Sélection des blocs et
//! seuils : banc de l'étude D4 du 18/12/2026 (`blocs`), plus tolérant que le site sur la zone sûre de la fenêtre.

use std::sync::Arc;

use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};

use crate::dessus::raccords::dessin::{Dessin, PIXEL, Repere};
use crate::dessus::raccords::outils::resoudre;

/// Courbure du score au-dessus de laquelle un pic est plat dans sa direction (sous cette valeur, il est net) : `lam > -0.02`
/// de `blockShifts`, `src/dessus-cv.js:869`.
const COURBURE_MIN: f64 = -0.02;
/// Décalage (pixels) du sommet de la quadrique au-delà duquel le pic est refusé : `Math.abs(ds) > 1.5`, `blockShifts`.
const DECALAGE_MAX: f64 = 1.5;
/// Marge (pixels) autour d'un bloc du second dessin qui doit être sûre, au plus : banc de l'étude D4 (`min(S, 12)`).
const MARGE_SURE: usize = 12;
/// Écart-type minimal du gabarit (niveaux de gris, par pixel) pour qu'un bloc compte : `nt < 4 B²`, banc de l'étude D4
/// (le site demande 4, `norm < 16 B²`, sur la somme des carrés).
const CONTRASTE_MIN: f64 = 2.0;

/// Réglages de la recherche des blocs.
#[derive(Clone, Copy, Debug)]
pub struct Parametres {
    /// Côté du bloc (pixels).
    pub cote: usize,
    /// Recherche de part et d'autre (pixels).
    pub recherche: usize,
    /// Pas entre deux blocs (pixels).
    pub pas: usize,
    /// Score minimal du pic.
    pub seuil: f64,
    /// Part minimale du bloc dans la zone sûre.
    pub part: f64,
}

/// Blocs de 48 px (1,44 m) tous les 20 px, recherche à ±40 px, seuil 0,4, part sûre 95 % : `BLOCK`, `SEARCH`,
/// `BLOCK_STEP` de `src/dessus-cv.js:569`, `MIN_NCC` de `tools/ajustement_fenetre.py:113`, banc de l'étude D4.
pub const POUR_L_AJUSTEMENT: Parametres = Parametres {
    cote: 48,
    recherche: 40,
    pas: 20,
    seuil: 0.4,
    part: 0.95,
};

/// Blocs de 32 px (0,96 m) tous les 8 px, recherche à ±30 px, seuil 0,45, part sûre 90 % : banc de l'étude D4
/// (`mesurer`), qui juge l'écart au bord avec des blocs plus fins que ceux de l'ajustement.
pub const POUR_LE_CONTROLE: Parametres = Parametres {
    cote: 32,
    recherche: 30,
    pas: 8,
    seuil: 0.45,
    part: 0.9,
};

/// Écart mesuré en un point du sol.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mesure {
    /// (est, nord, altitude) du centre du bloc.
    pub point: [f64; 3],
    /// Direction (est, nord), unitaire, où l'écart est lu.
    pub direction: [f64; 2],
    /// Décalage (m) du contenu du second dessin par rapport au premier, le long de `direction`.
    pub ecart: f64,
}

/// Sommes cumulées d'une image, pour la somme d'un rectangle en quatre lectures.
struct Integrale {
    colonnes: usize,
    cumul: Vec<f64>,
}

impl Integrale {
    fn de(valeurs: impl Iterator<Item = f64>, lignes: usize, colonnes: usize) -> Self {
        let largeur = colonnes + 1;
        let mut cumul = vec![0.0; (lignes + 1) * largeur];
        let mut valeurs = valeurs;
        for l in 0..lignes {
            let mut ligne = 0.0;
            for c in 0..colonnes {
                ligne += valeurs.next().unwrap_or(0.0);
                cumul[(l + 1) * largeur + c + 1] = cumul[l * largeur + c + 1] + ligne;
            }
        }
        Self {
            colonnes: largeur,
            cumul,
        }
    }

    /// Somme du rectangle de `hauteur` × `largeur` pixels dont le coin haut-gauche est (`ligne`, `colonne`).
    fn rectangle(&self, ligne: usize, colonne: usize, hauteur: usize, largeur: usize) -> f64 {
        let au = |l: usize, c: usize| self.cumul[l * self.colonnes + c];
        au(ligne + hauteur, colonne + largeur)
            - au(ligne, colonne + largeur)
            - au(ligne + hauteur, colonne)
            + au(ligne, colonne)
    }
}

/// Centres (ligne, colonne) des blocs retenus : assez dans la zone sûre des deux dessins, `garder` (s'il est donné) vrai
/// au centre.
fn blocs_retenus(
    a: crate::dessus::raccords::dessin::VueDessin<'_>,
    b: crate::dessus::raccords::dessin::VueDessin<'_>,
    repere: &Repere,
    p: &Parametres,
    garder: Option<&[bool]>,
) -> Vec<(usize, usize)> {
    let (lignes, colonnes) = (repere.lignes, repere.colonnes);
    let sures = |d: crate::dessus::raccords::dessin::VueDessin<'_>| {
        Integrale::de(
            d.sur.iter().map(|&s| f64::from(u8::from(s))),
            lignes,
            colonnes,
        )
    };
    let (sure_a, sure_b) = (sures(a), sures(b));
    let demi = p.cote / 2;
    let debut = demi + p.recherche;
    let marge = p.recherche.min(MARGE_SURE);
    let large = p.cote + 2 * marge;
    let mut centres = Vec::new();
    for ligne in (debut..lignes.saturating_sub(debut)).step_by(p.pas) {
        for colonne in (debut..colonnes.saturating_sub(debut)).step_by(p.pas) {
            let bloc_sur = sure_a.rectangle(ligne - demi, colonne - demi, p.cote, p.cote)
                >= p.part * (p.cote * p.cote) as f64;
            let zone_sure =
                sure_b.rectangle(ligne - demi - marge, colonne - demi - marge, large, large)
                    >= p.part * (large * large) as f64;
            let retenu = garder.is_none_or(|g| g[ligne * colonnes + colonne]);
            if bloc_sur && zone_sure && retenu {
                centres.push((ligne, colonne));
            }
        }
    }
    centres
}

/// Fenêtre (du second dessin) et gabarit (du premier, moyenne ôtée) d'un bloc.
struct Entree {
    fenetre: Vec<f64>,
    gabarit: Vec<f64>,
    /// Somme des carrés du gabarit.
    energie: f64,
}

/// Plus petite taille de FFT, d'au moins `fenetre`, qui ne compte que les facteurs 2 et 3 (rapide). La fenêtre entière tient
/// dans la FFT : les corrélations lues (décalages de 0 à `2 × recherche`) n'enjambent pas le bord.
fn taille_de_fft(fenetre: usize) -> usize {
    let sans_facteur = |mut n: usize, facteur: usize| {
        while n.is_multiple_of(facteur) {
            n /= facteur;
        }
        n
    };
    (fenetre..)
        .find(|&n| sans_facteur(sans_facteur(n, 2), 3) == 1)
        .unwrap_or(fenetre.next_power_of_two())
}

/// FFT 2D de `n` × `n` (facteurs 2 et 3 seulement) et corrélation croisée de deux blocs à la fois.
struct Correlateur {
    n: usize,
    /// Côtés du gabarit, de la fenêtre et de la carte de corrélation lue (pixels).
    cote: usize,
    fenetre: usize,
    cotes: usize,
    direct: Arc<dyn Fft<f64>>,
    inverse: Arc<dyn Fft<f64>>,
    brouillon: Vec<Complex<f64>>,
}

impl Correlateur {
    fn nouveau(p: &Parametres) -> Self {
        let fenetre = p.cote + 2 * p.recherche;
        let n = taille_de_fft(fenetre);
        let mut planificateur = FftPlanner::new();
        let (direct, inverse) = (
            planificateur.plan_fft_forward(n),
            planificateur.plan_fft_inverse(n),
        );
        let brouillon = vec![
            Complex::new(0.0, 0.0);
            direct
                .get_inplace_scratch_len()
                .max(inverse.get_inplace_scratch_len())
        ];
        Self {
            n,
            cote: p.cote,
            fenetre,
            cotes: 2 * p.recherche + 1,
            direct,
            inverse,
            brouillon,
        }
    }

    /// FFT 2D en place : les lignes, la transposée, les lignes. Le résultat reste transposé ; une FFT inverse appliquée de
    /// la même façon à un tableau transposé rend le tableau d'origine.
    fn fft_2d(&mut self, tableau: &mut [Complex<f64>], sens: &Arc<dyn Fft<f64>>) {
        let n = self.n;
        for _ in 0..2 {
            sens.process_with_scratch(tableau, &mut self.brouillon);
            for l in 0..n {
                for c in l + 1..n {
                    tableau.swap(l * n + c, c * n + l);
                }
            }
        }
    }

    /// Spectre de corrélation croisée (fenêtre fois conjugué du gabarit) d'un bloc : la fenêtre en partie réelle et le
    /// gabarit en partie imaginaire passent dans une seule FFT, que la symétrie des signaux réels sépare.
    fn spectre_croise(&mut self, entree: &Entree) -> Vec<Complex<f64>> {
        let (n, cote, fenetre) = (self.n, self.cote, self.fenetre);
        let mut z = vec![Complex::new(0.0, 0.0); n * n];
        for l in 0..fenetre {
            for c in 0..fenetre {
                let gabarit = if l < cote && c < cote {
                    entree.gabarit[l * cote + c]
                } else {
                    0.0
                };
                z[l * n + c] = Complex::new(entree.fenetre[l * fenetre + c], gabarit);
            }
        }
        let direct = Arc::clone(&self.direct);
        self.fft_2d(&mut z, &direct);
        (0..n * n)
            .map(|k| {
                let miroir = z[((n - k / n) % n) * n + (n - k % n) % n];
                let (p, q, r, t) = (z[k].re, z[k].im, miroir.re, miroir.im);
                let (fr, fi) = ((p + r) / 2.0, (q - t) / 2.0);
                let (gr, gi) = ((q + t) / 2.0, (r - p) / 2.0);
                Complex::new(fr * gr + fi * gi, fi * gr - fr * gi)
            })
            .collect()
    }

    /// Corrélations (`cotes` × `cotes`, rangées par lignes) du bloc `premier` et, s'il y en a un, du bloc `second`.
    fn correler(
        &mut self,
        premier: &Entree,
        second: Option<&Entree>,
    ) -> (Vec<f64>, Option<Vec<f64>>) {
        let cotes = self.cotes;
        let mut somme = self.spectre_croise(premier);
        if let Some(second) = second {
            let autre = self.spectre_croise(second);
            for (s, a) in somme.iter_mut().zip(autre) {
                *s += Complex::new(0.0, 1.0) * a;
            }
        }
        let inverse = Arc::clone(&self.inverse);
        self.fft_2d(&mut somme, &inverse);
        let echelle = 1.0 / (self.n * self.n) as f64;
        let extraire = |partie: fn(&Complex<f64>) -> f64| {
            (0..cotes * cotes)
                .map(|k| partie(&somme[(k / cotes) * self.n + k % cotes]) * echelle)
                .collect::<Vec<f64>>()
        };
        (extraire(|z| z.re), second.map(|_| extraire(|z| z.im)))
    }
}

/// Ce qui sert à lire le score d'un bloc : sommes cumulées du second dessin et énergie du gabarit.
struct Normalisation<'a> {
    somme: &'a Integrale,
    carres: &'a Integrale,
    cote: usize,
}

impl Normalisation<'_> {
    /// Score normé du décalage (`dy`, `dx`) (indices dans la fenêtre) du bloc de coin haut-gauche de fenêtre (`l0`, `c0`).
    fn score(
        &self,
        correlation: &[f64],
        cotes: usize,
        energie: f64,
        (l0, c0): (usize, usize),
        (dy, dx): (usize, usize),
    ) -> f64 {
        let aire = (self.cote * self.cote) as f64;
        let s1 = self.somme.rectangle(l0 + dy, c0 + dx, self.cote, self.cote);
        let s2 = self
            .carres
            .rectangle(l0 + dy, c0 + dx, self.cote, self.cote);
        correlation[dy * cotes + dx] / ((s2 - s1 * s1 / aire).max(1e-9) * energie.max(1e-9)).sqrt()
    }
}

/// Matrice normale (6 × 6) de la quadrique `[1, x, y, x², xy, y²]` ajustée sur les 5 × 5 points de −2 à 2.
fn matrice_normale_quadrique() -> Vec<f64> {
    let base = |x: f64, y: f64| [1.0, x, y, x * x, x * y, y * y];
    let mut m = vec![0.0; 36];
    for y in -2..=2 {
        for x in -2..=2 {
            let b = base(f64::from(x), f64::from(y));
            for i in 0..6 {
                for j in 0..6 {
                    m[i * 6 + j] += b[i] * b[j];
                }
            }
        }
    }
    m
}

/// Quadrique `[c, gx, gy, hxx/2, hxy, hyy/2]` ajustée par moindres carrés sur les 5 × 5 scores `patch` (ligne par ligne).
fn quadrique(normale: &[f64], patch: &[f64; 25]) -> Option<Vec<f64>> {
    let mut second_membre = vec![0.0; 6];
    for (k, valeur) in patch.iter().enumerate() {
        let (x, y) = ((k % 5) as f64 - 2.0, (k / 5) as f64 - 2.0);
        for (s, b) in second_membre
            .iter_mut()
            .zip([1.0, x, y, x * x, x * y, y * y])
        {
            *s += b * valeur;
        }
    }
    resoudre(normale.to_vec(), second_membre)
}

/// Directions propres de la courbure `[[hxx, hxy], [hxy, hyy]]` : (valeur propre, vecteur propre unitaire), la plus basse
/// d'abord (`blockShifts`, `src/dessus-cv.js:866`).
fn directions_propres(hxx: f64, hxy: f64, hyy: f64) -> [(f64, [f64; 2]); 2] {
    let moyenne = (hxx + hyy) / 2.0;
    let ecart = (((hxx - hyy) / 2.0).powi(2) + hxy * hxy).sqrt();
    let propre = |valeur: f64, la_plus_basse: bool| {
        let v = if hxy.abs() > 1e-12 {
            [valeur - hyy, hxy]
        } else if (hxx <= hyy) == la_plus_basse {
            [1.0, 0.0]
        } else {
            [0.0, 1.0]
        };
        let norme = v[0].hypot(v[1]);
        (valeur, [v[0] / norme, v[1] / norme])
    };
    [
        propre(moyenne - ecart, true),
        propre(moyenne + ecart, false),
    ]
}

/// Écarts mesurés entre le dessin `a` (gabarits) et le dessin `b` (fenêtres) : une mesure par direction propre nette du
/// pic de chaque bloc retenu. `garder` : seuls les blocs dont le centre est vrai (même rangement que le repère).
pub fn mesurer(
    a: &Dessin,
    b: &Dessin,
    repere: &Repere,
    p: &Parametres,
    garder: Option<&[bool]>,
) -> Vec<Mesure> {
    mesurer_vues(a.vue(), b.vue(), repere, p, garder)
}

/// Comme [`mesurer`], sur des vues empruntées.
pub(crate) fn mesurer_vues(
    a: crate::dessus::raccords::dessin::VueDessin<'_>,
    b: crate::dessus::raccords::dessin::VueDessin<'_>,
    repere: &Repere,
    p: &Parametres,
    garder: Option<&[bool]>,
) -> Vec<Mesure> {
    let centres = blocs_retenus(a, b, repere, p, garder);
    if centres.is_empty() {
        return Vec::new();
    }
    let (lignes, colonnes) = (repere.lignes, repere.colonnes);
    let utile: Vec<f64> = b
        .passe_haut
        .iter()
        .zip(b.sur)
        .map(|(&v, &sur)| if sur { f64::from(v) } else { 0.0 })
        .collect();
    let somme = Integrale::de(utile.iter().copied(), lignes, colonnes);
    let carres = Integrale::de(utile.iter().map(|v| v * v), lignes, colonnes);
    let normalisation = Normalisation {
        somme: &somme,
        carres: &carres,
        cote: p.cote,
    };
    let (fenetre, cotes) = (p.cote + 2 * p.recherche, 2 * p.recherche + 1);
    let mut correlateur = Correlateur::nouveau(p);
    let normale = matrice_normale_quadrique();
    let entree = |&(ligne, colonne): &(usize, usize)| {
        let (l0, c0) = (ligne - p.cote / 2, colonne - p.cote / 2);
        let (f0, g0) = (
            ligne - p.cote / 2 - p.recherche,
            colonne - p.cote / 2 - p.recherche,
        );
        let patch =
            |image: &dyn Fn(usize) -> f64, debut: (usize, usize), cote: usize| -> Vec<f64> {
                (0..cote * cote)
                    .map(|k| image((debut.0 + k / cote) * colonnes + debut.1 + k % cote))
                    .collect()
            };
        let mut gabarit = patch(&|i| f64::from(a.passe_haut[i]), (l0, c0), p.cote);
        let moyenne = gabarit.iter().sum::<f64>() / gabarit.len() as f64;
        gabarit.iter_mut().for_each(|v| *v -= moyenne);
        let energie = gabarit.iter().map(|v| v * v).sum();
        Entree {
            fenetre: patch(&|i| utile[i], (f0, g0), fenetre),
            gabarit,
            energie,
        }
    };
    let mut mesures = Vec::new();
    for paire in centres.chunks(2) {
        let entrees: Vec<Entree> = paire.iter().map(entree).collect();
        let (premiere, seconde) = correlateur.correler(&entrees[0], entrees.get(1));
        let correlations = [Some(premiere), seconde];
        for ((centre, entree), correlation) in paire.iter().zip(&entrees).zip(correlations) {
            let correlation = correlation.unwrap_or_default();
            let coin = (
                centre.0 - p.cote / 2 - p.recherche,
                centre.1 - p.cote / 2 - p.recherche,
            );
            let score = |dy: usize, dx: usize| {
                normalisation.score(&correlation, cotes, entree.energie, coin, (dy, dx))
            };
            mesures.extend(pic_du_bloc(
                *centre,
                entree.energie,
                &score,
                p,
                &normale,
                repere,
            ));
        }
    }
    mesures
}

/// Mesures d'un bloc de centre `centre` : pic du score, quadrique, une mesure par direction propre nette.
fn pic_du_bloc(
    centre: (usize, usize),
    energie: f64,
    score: &dyn Fn(usize, usize) -> f64,
    p: &Parametres,
    normale: &[f64],
    repere: &Repere,
) -> Vec<Mesure> {
    if energie < CONTRASTE_MIN * CONTRASTE_MIN * (p.cote * p.cote) as f64 {
        return Vec::new();
    }
    let cotes = 2 * p.recherche + 1;
    let (mut meilleur, mut dy, mut dx) = (f64::NEG_INFINITY, 0, 0);
    for y in 0..cotes {
        for x in 0..cotes {
            let s = score(y, x);
            if s > meilleur {
                (meilleur, dy, dx) = (s, y, x);
            }
        }
    }
    let au_bord = dx.min(dy) < 2 || dx.max(dy) > cotes - 3;
    if meilleur < p.seuil || au_bord {
        return Vec::new();
    }
    let mut patch = [0.0; 25];
    for (k, v) in patch.iter_mut().enumerate() {
        *v = score(dy + k / 5 - 2, dx + k % 5 - 2);
    }
    let Some(q) = quadrique(normale, &patch) else {
        return Vec::new();
    };
    let point = repere.points[centre.0 * repere.colonnes + centre.1];
    directions_propres(2.0 * q[3], q[4], 2.0 * q[5])
        .into_iter()
        .filter(|(courbure, _)| *courbure <= COURBURE_MIN)
        .filter_map(|(courbure, e)| {
            let sommet = -(q[1] * e[0] + q[2] * e[1]) / courbure;
            (sommet.abs() <= DECALAGE_MAX).then(|| {
                let pixels = (dx as f64 - p.recherche as f64) * e[0]
                    + (dy as f64 - p.recherche as f64) * e[1]
                    + sommet;
                // e : (colonne = vers la droite, ligne = vers l'avant)
                Mesure {
                    point,
                    direction: [
                        e[0] * repere.droite[0] + e[1] * repere.devant[0],
                        e[0] * repere.droite[1] + e[1] * repere.devant[1],
                    ],
                    ecart: pixels * PIXEL,
                }
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_taille_de_fft_est_un_produit_de_2_et_de_3() {
        assert_eq!(taille_de_fft(128), 128);
        assert_eq!(taille_de_fft(92), 96);
        assert_eq!(taille_de_fft(129), 144);
        assert_eq!(taille_de_fft(1), 1);
    }

    #[test]
    fn les_directions_propres_d_une_courbure_a_axes_alignes_ou_non() {
        // Courbure −1 le long de x, −0,1 le long de y : la plus basse (−1) est l'axe x
        let [(basse, e), (haute, f)] = directions_propres(-1.0, 0.0, -0.1);
        assert!((basse + 1.0).abs() < 1e-12 && (haute + 0.1).abs() < 1e-12);
        assert!((e[0].abs() - 1.0).abs() < 1e-12 && f[1].abs() > 0.999);
        // Courbure à 45° : valeurs propres hxx ± hxy, vecteurs sur les diagonales
        let [(basse, e), (haute, f)] = directions_propres(-0.5, 0.3, -0.5);
        assert!((basse + 0.8).abs() < 1e-12 && (haute + 0.2).abs() < 1e-12);
        assert!((e[0].abs() - e[1].abs()).abs() < 1e-12 && (f[0].abs() - f[1].abs()).abs() < 1e-12);
        // L'un est perpendiculaire à l'autre
        assert!((e[0] * f[0] + e[1] * f[1]).abs() < 1e-12);
    }

    /// Repère de 260 × 260 pixels dont l'avant est le nord et la droite l'est : le pixel (ligne, colonne) est en
    /// (colonne, ligne) × 3 cm.
    fn repere_de_l_essai() -> Repere {
        let (lignes, colonnes) = (260, 260);
        Repere {
            lignes,
            colonnes,
            points: (0..lignes * colonnes)
                .map(|k| {
                    [
                        (k % colonnes) as f64 * PIXEL,
                        (k / colonnes) as f64 * PIXEL,
                        0.0,
                    ]
                })
                .collect(),
            devant: [0.0, 1.0],
            droite: [1.0, 0.0],
        }
    }

    /// Dessin d'un détail `f(ligne, colonne)` dans tout le repère.
    fn dessin_de(repere: &Repere, f: impl Fn(f64, f64) -> f64) -> Dessin {
        let n = repere.lignes * repere.colonnes;
        Dessin {
            passe_haut: (0..n)
                .map(|k| f((k / repere.colonnes) as f64, (k % repere.colonnes) as f64) as f32)
                .collect(),
            vu: vec![true; n],
            sur: vec![true; n],
        }
    }

    /// Somme de sinusoïdes de fréquences incommensurables : un détail sans période, de l'ordre de 5 à 20 pixels.
    fn detail(l: f64, c: f64) -> f64 {
        [
            (0.31, 0.17, 0.4),
            (0.13, -0.29, 1.3),
            (-0.23, 0.11, 2.1),
            (0.41, 0.37, 0.2),
            (0.07, 0.43, 3.0),
            (-0.37, -0.05, 1.0),
        ]
        .iter()
        .map(|(a, b, phase): &(f64, f64, f64)| 8.0 * (a * c + b * l + phase).sin())
        .sum()
    }

    #[test]
    fn un_decalage_connu_est_retrouve_au_sous_pixel_pres() {
        let repere = repere_de_l_essai();
        let (dl, dc) = (-2.6, 3.4); // le contenu de b est décalé de dl lignes et dc colonnes
        let a = dessin_de(&repere, detail);
        let b = dessin_de(&repere, |l, c| detail(l - dl, c - dc));
        let mesures = mesurer(&a, &b, &repere, &POUR_L_AJUSTEMENT, None);
        assert!(mesures.len() > 20, "{} mesures", mesures.len());
        for m in &mesures {
            // Décalage vrai (est = colonnes, nord = lignes), projeté sur la direction de lecture
            let attendu = (m.direction[0] * dc + m.direction[1] * dl) * PIXEL;
            assert!(
                (m.ecart - attendu).abs() < 0.15 * PIXEL,
                "{} contre {attendu}",
                m.ecart
            );
            assert!((m.direction[0].hypot(m.direction[1]) - 1.0).abs() < 1e-9);
        }
    }

    #[test]
    fn un_detail_qui_ne_varie_que_dans_un_sens_ne_donne_que_ce_sens() {
        // Détail sans variation le long des lignes : le décalage en lignes n'est pas mesurable, celui en colonnes l'est
        let repere = repere_de_l_essai();
        let f = |c: f64| detail(0.0, c) + 5.0 * (0.171 * c).cos();
        let a = dessin_de(&repere, |_, c| f(c));
        let b = dessin_de(&repere, |_, c| f(c - 6.0));
        let mesures = mesurer(&a, &b, &repere, &POUR_L_AJUSTEMENT, None);
        assert!(mesures.len() > 20);
        for m in &mesures {
            assert!(m.direction[0].abs() > 0.999, "{:?}", m.direction);
            assert!(
                (m.ecart * m.direction[0] - 6.0 * PIXEL).abs() < 0.2 * PIXEL,
                "{}",
                m.ecart
            );
        }
    }

    #[test]
    fn un_detail_sans_rapport_ne_donne_rien() {
        let repere = repere_de_l_essai();
        let a = dessin_de(&repere, detail);
        let b = dessin_de(&repere, |l, c| {
            8.0 * ((l * 0.77).sin() * (c * 1.13 + l * 0.29).cos() + (c * 0.51 + 0.3).sin())
        });
        let mesures = mesurer(&a, &b, &repere, &POUR_L_AJUSTEMENT, None);
        assert!(
            mesures.len() < 3,
            "{} mesures sur des détails sans rapport",
            mesures.len()
        );
        // Des zones qui ne sont pas sûres ne donnent aucun bloc
        let mut peu_sur = dessin_de(&repere, detail);
        peu_sur.sur.iter_mut().step_by(2).for_each(|s| *s = false);
        assert!(mesurer(&peu_sur, &a, &repere, &POUR_L_AJUSTEMENT, None).is_empty());
        // Un détail sans contraste non plus
        let plat = dessin_de(&repere, |_, _| 0.5);
        assert!(mesurer(&plat, &plat, &repere, &POUR_L_AJUSTEMENT, None).is_empty());
    }

    #[test]
    fn la_zone_gardee_limite_les_blocs() {
        let repere = repere_de_l_essai();
        let a = dessin_de(&repere, detail);
        let b = dessin_de(&repere, |l, c| detail(l - 1.5, c + 2.0));
        let tout = mesurer(&a, &b, &repere, &POUR_L_AJUSTEMENT, None);
        let gauche: Vec<bool> = (0..repere.lignes * repere.colonnes)
            .map(|k| k % repere.colonnes < 130)
            .collect();
        let moitie = mesurer(&a, &b, &repere, &POUR_L_AJUSTEMENT, Some(&gauche));
        assert!(!moitie.is_empty() && moitie.len() < tout.len());
        assert!(moitie.iter().all(|m| m.point[0] < 130.0 * PIXEL));
    }

    #[test]
    fn les_sommes_cumulees_donnent_la_somme_d_un_rectangle() {
        let integrale = Integrale::de((0..12).map(f64::from), 3, 4);
        // Lignes 1 et 2, colonnes 1 à 3 : 5 + 6 + 7 + 9 + 10 + 11
        assert_eq!(integrale.rectangle(1, 1, 2, 3), 48.0);
        assert_eq!(integrale.rectangle(0, 0, 3, 4), 66.0);
    }
}
