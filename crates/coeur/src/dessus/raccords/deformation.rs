// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Champ de déformation légère d'une voisine (lot D4c, `docs/VUE-DU-DESSUS.md` § 3quinquies).
//!
//! À partir des écarts restants entre la photo affichée et une voisine, lisse un déplacement 2D `(dx_est, dy_nord)` sur
//! une grille centrée sur la photo affichée. L'affichage seulement déplace la lecture de la voisine pour résorber les
//! petits défauts de raccord ; les mesures ne s'en servent pas.

use crate::dessus::raccords::ajustement::EcartRestant;
use crate::repere::PointLocal;

/// Côté de la grille (cases) : 128 × 128 sur ±15 m, soit un pas d'environ 23,4 cm.
pub const COTE: usize = 128;
/// Demi-emprise de la grille (m), centrée sur la photo affichée en `(est, nord)`.
pub const DEMI_EMPRISE: f64 = 15.0;
/// Écart-type du lissage gaussien (m), étude D4.
pub const SIGMA: f64 = 0.8;
/// Plafond de norme du déplacement (m) pour garantir une déformation légère.
pub const DEPLACEMENT_MAX: f64 = 0.15;

/// Rayon de troncature du noyau gaussien (m).
const RAYON: f64 = 3.0 * SIGMA;
/// Régularisation de Tikhonov vers zéro : retient le champ loin des mesures et dans les directions sans contrainte.
const RAIDEUR: f64 = 0.25;

/// Champ de déplacement 2D `(est, nord)` en mètres, sur une grille régulière centrée sur la photo affichée.
#[derive(Clone, Debug, PartialEq)]
pub struct ChampDeformation {
    pub cote: usize,
    pub demi_emprise: f64,
    deplacements: Vec<[f32; 2]>,
}

impl ChampDeformation {
    /// Champ nul partout.
    pub fn nul() -> Self {
        Self {
            cote: COTE,
            demi_emprise: DEMI_EMPRISE,
            deplacements: vec![[0.0, 0.0]; COTE * COTE],
        }
    }

    /// Déplacements par case, ligne par ligne du sud au nord, et d'ouest en est.
    pub fn deplacements(&self) -> &[[f32; 2]] {
        &self.deplacements
    }

    /// Déplacement interpolé en bilinéaire au `point` (m depuis la photo affichée), comme l'échantillonneur GPU
    /// (bords des centres prolongés à l'intérieur de `[-demi_emprise, +demi_emprise]²`, nul au-delà).
    pub fn au_point(&self, point: PointLocal) -> [f64; 2] {
        if !(point.est.abs() <= self.demi_emprise && point.nord.abs() <= self.demi_emprise) {
            return [0.0, 0.0];
        }
        let pas = 2.0 * self.demi_emprise / self.cote as f64;
        let max = (self.cote - 1) as f64;
        let tx = ((point.est + self.demi_emprise) / pas - 0.5).clamp(0.0, max);
        let ty = ((point.nord + self.demi_emprise) / pas - 0.5).clamp(0.0, max);
        let i0 = (tx.floor() as usize).min(self.cote - 1);
        let j0 = (ty.floor() as usize).min(self.cote - 1);
        let i1 = (i0 + 1).min(self.cote - 1);
        let j1 = (j0 + 1).min(self.cote - 1);
        let fx = tx - i0 as f64;
        let fy = ty - j0 as f64;
        let lire = |i: usize, j: usize| {
            let v = self.deplacements[j * self.cote + i];
            [f64::from(v[0]), f64::from(v[1])]
        };
        let c00 = lire(i0, j0);
        let c10 = lire(i1, j0);
        let c01 = lire(i0, j1);
        let c11 = lire(i1, j1);
        [
            (1.0 - fy) * ((1.0 - fx) * c00[0] + fx * c10[0])
                + fy * ((1.0 - fx) * c01[0] + fx * c11[0]),
            (1.0 - fy) * ((1.0 - fx) * c00[1] + fx * c10[1])
                + fy * ((1.0 - fx) * c01[1] + fx * c11[1]),
        ]
    }

    /// Encodage en entiers signés sur 8 bits (`Rg8Snorm`, `±127` pour `±DEPLACEMENT_MAX`), avec `0` exact.
    pub fn vers_snorm8(&self) -> Vec<[i8; 2]> {
        self.deplacements
            .iter()
            .map(|&[dx, dy]| [encoder_snorm8(dx), encoder_snorm8(dy)])
            .collect()
    }
}

fn encoder_snorm8(v: f32) -> i8 {
    ((f64::from(v) / DEPLACEMENT_MAX).clamp(-1.0, 1.0) * 127.0).round() as i8
}

/// Calcule le champ de déformation de la voisine `voisine` à partir des écarts restants `ecarts` (seules les paires
/// `(0, voisine)` aux valeurs finies sont retenues).
pub fn calculer(ecarts: &[EcartRestant], voisine: usize) -> ChampDeformation {
    let retenus: Vec<&EcartRestant> = ecarts
        .iter()
        .filter(|e| {
            e.paire == (0, voisine)
                && e.point.est.is_finite()
                && e.point.nord.is_finite()
                && e.valeur.is_finite()
                && e.direction[0].is_finite()
                && e.direction[1].is_finite()
        })
        .collect();
    if retenus.is_empty() {
        return ChampDeformation::nul();
    }

    let n = COTE * COTE;
    let mut axx = vec![0.0_f64; n];
    let mut axy = vec![0.0_f64; n];
    let mut ayy = vec![0.0_f64; n];
    let mut bx = vec![0.0_f64; n];
    let mut by = vec![0.0_f64; n];

    let pas = 2.0 * DEMI_EMPRISE / COTE as f64;
    let deux_sigma2 = 2.0 * SIGMA * SIGMA;
    let rayon2 = RAYON * RAYON;

    for e in retenus {
        let i_min = ((e.point.est - RAYON + DEMI_EMPRISE) / pas - 0.5).floor();
        let i_max = ((e.point.est + RAYON + DEMI_EMPRISE) / pas - 0.5).ceil();
        let j_min = ((e.point.nord - RAYON + DEMI_EMPRISE) / pas - 0.5).floor();
        let j_max = ((e.point.nord + RAYON + DEMI_EMPRISE) / pas - 0.5).ceil();
        if i_max < 0.0 || j_max < 0.0 || i_min >= COTE as f64 || j_min >= COTE as f64 {
            continue;
        }
        let i0 = (i_min.max(0.0) as usize).min(COTE - 1);
        let i1 = (i_max.max(0.0) as usize).min(COTE - 1);
        let j0 = (j_min.max(0.0) as usize).min(COTE - 1);
        let j1 = (j_max.max(0.0) as usize).min(COTE - 1);

        let (ex, ey, r) = (e.direction[0], e.direction[1], e.valeur);
        for j in j0..=j1 {
            let nord = -DEMI_EMPRISE + (j as f64 + 0.5) * pas;
            let dn = nord - e.point.nord;
            let dn2 = dn * dn;
            for i in i0..=i1 {
                let est = -DEMI_EMPRISE + (i as f64 + 0.5) * pas;
                let de = est - e.point.est;
                let d2 = de * de + dn2;
                if d2 > rayon2 {
                    continue;
                }
                let w = (-d2 / deux_sigma2).exp();
                let k = j * COTE + i;
                axx[k] += w * ex * ex;
                axy[k] += w * ex * ey;
                ayy[k] += w * ey * ey;
                bx[k] += w * ex * r;
                by[k] += w * ey * r;
            }
        }
    }

    let mut deplacements = Vec::with_capacity(n);
    for k in 0..n {
        let a00 = axx[k] + RAIDEUR;
        let a11 = ayy[k] + RAIDEUR;
        let a01 = axy[k];
        let det = a00 * a11 - a01 * a01;
        let (mut dx, mut dy) = if det.abs() > 1e-18 {
            (
                (a11 * bx[k] - a01 * by[k]) / det,
                (a00 * by[k] - a01 * bx[k]) / det,
            )
        } else {
            (0.0, 0.0)
        };
        let norme = dx.hypot(dy);
        if norme > DEPLACEMENT_MAX {
            let facteur = DEPLACEMENT_MAX / norme;
            dx *= facteur;
            dy *= facteur;
        }
        deplacements.push([dx as f32, dy as f32]);
    }

    ChampDeformation {
        cote: COTE,
        demi_emprise: DEMI_EMPRISE,
        deplacements,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ecart(
        paire: (usize, usize),
        est: f64,
        nord: f64,
        direction: [f64; 2],
        valeur: f64,
    ) -> EcartRestant {
        EcartRestant {
            paire,
            point: PointLocal { est, nord },
            direction,
            valeur,
        }
    }

    #[test]
    fn sans_ecarts_le_champ_est_nul() {
        let champ = calculer(&[], 1);
        assert_eq!(champ, ChampDeformation::nul());
        assert_eq!(
            champ.au_point(PointLocal {
                est: 0.0,
                nord: 0.0
            }),
            [0.0, 0.0]
        );
    }

    #[test]
    fn retrouve_un_deplacement_2d_et_retombe_a_zero_au_loin() {
        let ecarts = vec![
            ecart((0, 1), 2.0, -1.0, [1.0, 0.0], 0.05),
            ecart((0, 1), 2.0, -1.0, [0.0, 1.0], -0.03),
        ];
        let champ = calculer(&ecarts, 1);
        let v = champ.au_point(PointLocal {
            est: 2.0,
            nord: -1.0,
        });
        assert!((v[0] - 0.05 / (1.0 + RAIDEUR)).abs() < 2e-3, "{v:?}");
        assert!((v[1] + 0.03 / (1.0 + RAIDEUR)).abs() < 2e-3, "{v:?}");
        let loin = champ.au_point(PointLocal {
            est: 10.0,
            nord: 10.0,
        });
        assert!(loin[0].abs() < 1e-6 && loin[1].abs() < 1e-6, "{loin:?}");
        assert_eq!(
            champ.au_point(PointLocal {
                est: 16.0,
                nord: 0.0
            }),
            [0.0, 0.0]
        );
    }

    #[test]
    fn probleme_d_ouverture_garde_l_axe_contraint_et_annule_l_autre() {
        let ecarts = vec![ecart((0, 1), 0.0, 0.0, [1.0, 0.0], 0.04)];
        let champ = calculer(&ecarts, 1);
        let v = champ.au_point(PointLocal {
            est: 0.0,
            nord: 0.0,
        });
        assert!((v[0] - 0.04 / (1.0 + RAIDEUR)).abs() < 2e-3, "{v:?}");
        assert!(v[1].abs() < 1e-12, "{v:?}");
    }

    #[test]
    fn filtre_uniquement_la_paire_de_la_voisine() {
        let ecarts = vec![
            ecart((0, 2), 0.0, 0.0, [1.0, 0.0], 0.08),
            ecart((1, 2), 0.0, 0.0, [0.0, 1.0], 0.08),
        ];
        let champ = calculer(&ecarts, 1);
        assert_eq!(champ, ChampDeformation::nul());
    }

    #[test]
    fn plafonne_les_grands_deplacements_en_gardant_la_direction() {
        let ecarts = vec![
            ecart((0, 1), 0.0, 0.0, [1.0, 0.0], 0.50),
            ecart((0, 1), 0.0, 0.0, [0.0, 1.0], -0.50),
        ];
        let champ = calculer(&ecarts, 1);
        let v = champ.au_point(PointLocal {
            est: 0.0,
            nord: 0.0,
        });
        let norme = v[0].hypot(v[1]);
        assert!((norme - DEPLACEMENT_MAX).abs() < 1e-5, "norme={norme}");
        assert!((v[0] + v[1]).abs() < 1e-5, "{v:?}");
    }

    #[test]
    fn encodage_snorm8_exact_a_zero_et_borne() {
        let champ = ChampDeformation {
            cote: 2,
            demi_emprise: 1.0,
            deplacements: vec![
                [0.0, 0.0],
                [DEPLACEMENT_MAX as f32, -DEPLACEMENT_MAX as f32],
                [0.04, -0.07],
                [0.5, -0.5],
            ],
        };
        let enc = champ.vers_snorm8();
        assert_eq!(enc[0], [0, 0]);
        assert_eq!(enc[1], [127, -127]);
        assert_eq!(enc[3], [127, -127]);
        let dx = f64::from(enc[2][0]) / 127.0 * DEPLACEMENT_MAX;
        let dy = f64::from(enc[2][1]) / 127.0 * DEPLACEMENT_MAX;
        assert!((dx - 0.04).abs() < 0.0015 && (dy + 0.07).abs() < 0.0015);
    }

    #[test]
    fn ignore_les_nan_dans_calcul_et_lecture() {
        let ecarts = vec![
            ecart((0, 1), f64::NAN, 0.0, [1.0, 0.0], 0.05),
            ecart((0, 1), 0.0, f64::NAN, [1.0, 0.0], 0.05),
            ecart((0, 1), 0.0, 0.0, [1.0, 0.0], 0.04),
        ];
        let champ = calculer(&ecarts, 1);
        let au_bord = champ.au_point(PointLocal {
            est: -DEMI_EMPRISE,
            nord: -DEMI_EMPRISE,
        });
        assert!(au_bord[0].is_finite() && au_bord[1].is_finite());
        assert_eq!(
            champ.au_point(PointLocal {
                est: f64::NAN,
                nord: 0.0,
            }),
            [0.0, 0.0]
        );
    }
}
