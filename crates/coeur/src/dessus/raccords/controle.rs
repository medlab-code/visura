// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Contrôle d'une correction : écart au bord du véhicule masqué de la photo affichée.
//!
//! Là, la photo affichée et ses voisines voient le même sol (juste hors du véhicule de la photo affichée) : c'est le
//! raccord qu'on verra sur l'image. L'écart est le décalage médian (valeur absolue) des blocs fins de chaque voisine contre
//! la photo affichée, dans la bande de [`LARGEUR_DE_BANDE`] m autour du véhicule masqué : `bande` et `mesurer` du banc de
//! l'étude D4 du 18/12/2026.

use crate::dessus::raccords::ajustement::{EcartRestant, Entree};
use crate::dessus::raccords::blocs::{self, POUR_LE_CONTROLE};
use crate::dessus::raccords::camera::Correction;
use crate::dessus::raccords::dessin::{
    Dessin, PIXEL, PORTEE_DU_CONTROLE, Repere, VueDessin, dessiner,
};
use crate::dessus::raccords::outils::en_parallele;
use crate::mediane::mediane;
use crate::repere::PointLocal;

/// Largeur (m) de la bande hors du véhicule masqué où l'écart est jugé : banc de l'étude D4 (`bande`, `k = 1,2 / res`).
pub const LARGEUR_DE_BANDE: f64 = 1.2;
/// Mesures au bord au moins pour juger : `>= 3` de l'étude D4 (`bord`, `etude3.py`).
pub const MESURES_AU_BORD_MIN: usize = 3;

/// Pixels vus de la photo affichée qui touchent, à [`LARGEUR_DE_BANDE`] m près (carré), un pixel qu'elle ne voit pas.
fn bande(vu: &[bool], lignes: usize, colonnes: usize) -> Vec<bool> {
    let rayon = (LARGEUR_DE_BANDE / PIXEL).round() as usize;
    let cumul = {
        let largeur = colonnes + 1;
        let mut cumul = vec![0_u32; (lignes + 1) * largeur];
        for l in 0..lignes {
            let mut ligne = 0;
            for c in 0..colonnes {
                ligne += u32::from(!vu[l * colonnes + c]);
                cumul[(l + 1) * largeur + c + 1] = cumul[l * largeur + c + 1] + ligne;
            }
        }
        cumul
    };
    let au = |l: usize, c: usize| cumul[l * (colonnes + 1) + c];
    (0..lignes * colonnes)
        .map(|k| {
            let (l, c) = (k / colonnes, k % colonnes);
            let (l0, l1) = (l.saturating_sub(rayon), (l + rayon + 1).min(lignes));
            let (c0, c1) = (c.saturating_sub(rayon), (c + rayon + 1).min(colonnes));
            vu[k] && au(l1, c1) + au(l0, c0) > au(l0, c1) + au(l1, c0)
        })
        .collect()
}

/// Mesures du contrôle au bord : écart médian (m, valeur absolue) et écarts mesurés contre la photo affichée.
pub struct ControleBord {
    pub mediane: f64,
    pub ecarts: Vec<EcartRestant>,
}

/// Contrôle au bord sur des vues déjà dessinées (`vues[0]` : la photo affichée, `vues[1..]` : les `voisines`).
pub(crate) fn controler_depuis_vues(
    vues: &[VueDessin<'_>],
    voisines: &[usize],
    repere: &Repere,
) -> Option<ControleBord> {
    let bande = bande(vues[0].vu, repere.lignes, repere.colonnes);
    let mesures: Vec<Vec<EcartRestant>> = en_parallele(
        &voisines.iter().copied().zip(&vues[1..]).collect::<Vec<_>>(),
        |&(v, voisine)| {
            blocs::mesurer_vues(vues[0], *voisine, repere, &POUR_LE_CONTROLE, Some(&bande))
                .into_iter()
                .map(|m| EcartRestant {
                    paire: (0, v),
                    point: PointLocal {
                        est: m.point[0],
                        nord: m.point[1],
                    },
                    direction: m.direction,
                    valeur: m.ecart,
                })
                .collect()
        },
    );
    let ecarts: Vec<EcartRestant> = mesures.into_iter().flatten().collect();
    if ecarts.len() < MESURES_AU_BORD_MIN {
        return None;
    }
    let mediane = mediane(ecarts.iter().map(|e| e.valeur.abs()))?;
    Some(ControleBord { mediane, ecarts })
}

/// Écart médian (m, valeur absolue) et écarts au bord du véhicule masqué de `entrees[0]`, les photos corrigées de
/// `corrections`. `None` s'il y a moins de [`MESURES_AU_BORD_MIN`] mesures. Seules comptent les paires de la photo
/// affichée avec chacune des voisines `voisines` (rangs dans `entrees`).
pub fn controler_au_bord(
    entrees: &[Entree],
    voisines: &[usize],
    corrections: &[Correction],
    repere: &Repere,
) -> Option<ControleBord> {
    let rangs: Vec<usize> = std::iter::once(0).chain(voisines.iter().copied()).collect();
    let dessins: Vec<Dessin> = en_parallele(&rangs, |&k| {
        dessiner(
            &entrees[k].camera,
            &corrections[k],
            entrees[k].panorama,
            repere,
            PORTEE_DU_CONTROLE,
        )
    });
    let vues: Vec<VueDessin<'_>> = dessins.iter().map(Dessin::vue).collect();
    controler_depuis_vues(&vues, voisines, repere)
}

/// Écart médian (m, valeur absolue) au bord du véhicule masqué sur des vues déjà dessinées.
pub(crate) fn ecart_au_bord_depuis_vues(
    vues: &[VueDessin<'_>],
    voisines: &[usize],
    repere: &Repere,
) -> Option<f64> {
    controler_depuis_vues(vues, voisines, repere).map(|c| c.mediane)
}

/// Écart médian (m, valeur absolue) au bord du véhicule masqué de `entrees[0]`, les photos corrigées de `corrections`.
/// `None` s'il y a moins de [`MESURES_AU_BORD_MIN`] mesures. Seules comptent les paires de la photo affichée avec chacune
/// des voisines `voisines` (rangs dans `entrees`).
pub fn ecart_au_bord(
    entrees: &[Entree],
    voisines: &[usize],
    corrections: &[Correction],
    repere: &Repere,
) -> Option<f64> {
    controler_au_bord(entrees, voisines, corrections, repere).map(|c| c.mediane)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_bande_entoure_la_zone_cachee_et_reste_dans_la_zone_vue() {
        // 200 × 200 pixels, un carré caché de 20 × 20 au milieu : la bande est à 40 px au plus du carré, hors de lui
        let (lignes, colonnes) = (200, 200);
        let vu: Vec<bool> = (0..lignes * colonnes)
            .map(|k| !((90..110).contains(&(k / colonnes)) && (90..110).contains(&(k % colonnes))))
            .collect();
        let b = bande(&vu, lignes, colonnes);
        let dans = |l: usize, c: usize| b[l * colonnes + c];
        assert!(!dans(100, 100), "dans le carré caché");
        assert!(dans(89, 100) && dans(100, 89), "contre le carré");
        assert!(dans(100, 149), "à 40 px du carré (110 + 39)");
        assert!(!dans(100, 150), "à plus de 40 px du carré");
        assert!(!dans(10, 10));
    }

    #[test]
    fn sans_zone_cachee_il_n_y_a_pas_de_bande() {
        assert!(bande(&vec![true; 50 * 50], 50, 50).iter().all(|&b| !b));
    }
}
