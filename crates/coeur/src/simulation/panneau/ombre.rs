// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Ombres portées : chaque point descend le long du rayon du soleil jusqu'au sol, relevé comme le pied.

use crate::points::Vecteur;
use crate::repere::PointLocal;
use crate::simulation::sol::SolSimulation;
use crate::simulation::soleil::Soleil;

use super::maillage::{
    Chantier, Element, OMBRE_DE_DESSIN, OMBRE_DE_MAT, coin_du_tube, maille_du_dessin,
};
use super::{Exemplaire, a_droite_de, avance};

/// Hauteur (degrés) du soleil sous laquelle les ombres ne sont plus tracées : choix de Visura.
const HAUTEUR_MIN_DU_SOLEIL: f64 = 3.0;
/// Itérations sur l'altitude du sol sous un point d'ombre : choix de Visura, la pente d'une route est faible.
const ITERATIONS: usize = 4;
/// Mailles d'un côté d'un dessin, et longueur (m) d'un tronçon de mât : choix de Visura, pour suivre le sol.
const MAILLES: usize = 6;
const TRONCON_DE_MAT: f64 = 0.25;
/// Demi-largeur du quadrilatère de l'ombre d'un mât, en rayons, et débord de l'ombre d'un dessin de chaque côté, en part
/// de celui-ci : choix de Visura. Au ras du sol, une ombre fait moins d'un pixel d'épaisseur ; trop juste, elle serait
/// hachée. Ce qui dépasse est transparent.
const BORD_DE_L_OMBRE_DU_MAT: f64 = 12.0;
const DEBORD_DE_L_OMBRE: f64 = 0.25;
/// Distance (m) du pied au-delà de laquelle l'ombre est coupée : choix de Visura.
const PORTEE_DE_L_OMBRE: f64 = 30.0;

/// Projection sur le sol d'un exemplaire.
struct Sol<'a> {
    sol: &'a SolSimulation,
    /// Vers le soleil.
    soleil: Vecteur,
    /// Hauteur (m) du sol qui reçoit l'ombre au-dessus du sol prolongé de la chaussée.
    releve: f64,
}

impl Sol<'_> {
    fn ombre_de(&self, q: Vecteur) -> Vecteur {
        let s = self.soleil;
        let mut p = PointLocal {
            est: q[0],
            nord: q[1],
        };
        let mut altitude = self.sol.altitude(p) + self.releve;
        for _ in 0..ITERATIONS {
            let lambda = ((q[2] - altitude) / s[2]).max(0.0);
            p = PointLocal {
                est: q[0] - lambda * s[0],
                nord: q[1] - lambda * s[1],
            };
            altitude = self.sol.altitude(p) + self.releve;
        }
        [p.est, p.nord, altitude]
    }
}

/// Ajoute les ombres d'un exemplaire.
pub(super) fn porter(
    chantier: &mut Chantier,
    sol: &SolSimulation,
    exemplaire: &Exemplaire,
    soleil: Soleil,
) {
    if soleil.hauteur <= HAUTEUR_MIN_DU_SOLEIL {
        return;
    }
    let sous_le_pied = sol.altitude(exemplaire.pied);
    let sol = Sol {
        sol,
        soleil: soleil.direction(),
        releve: exemplaire.altitude - sous_le_pied,
    };
    let pied = exemplaire.pied;
    let portee = |p: Vecteur| (p[0] - pied.est).hypot(p[1] - pied.nord) <= PORTEE_DE_L_OMBRE;
    // En travers du soleil, pour ce qui est rond
    let travers = a_droite_de(PointLocal {
        est: sol.soleil[0],
        nord: sol.soleil[1],
    });
    mats(chantier, &sol, exemplaire, travers, portee);
    for plaque in &exemplaire.plaques {
        let coin = |x: f64, z: f64| {
            if exemplaire.cylindre {
                let p = avance(pied, travers, x);
                [p.est, p.nord, exemplaire.altitude + z]
            } else {
                exemplaire.point_de_face(x, z)
            }
        };
        let indices = chantier.grille(
            (MAILLES + 1, MAILLES + 1),
            (OMBRE_DE_DESSIN, 1.0),
            |rang, colonne| {
                let (q, uv) =
                    maille_du_dessin(plaque, (MAILLES, DEBORD_DE_L_OMBRE), (rang, colonne), coin);
                (sol.ombre_de(q), uv)
            },
            portee,
        );
        chantier.scene.ombres.push(Element {
            dessin: Some(plaque.dessin),
            indices,
        });
    }
}

/// Les mâts s'arrêtent au bas de la pile : plus haut, leur ombre doublerait celle des dessins.
fn mats(
    chantier: &mut Chantier,
    sol: &Sol,
    exemplaire: &Exemplaire,
    travers: PointLocal,
    portee: impl Fn(Vecteur) -> bool + Copy,
) {
    let haut = exemplaire.bas_de_la_pile();
    let troncons = (haut / TRONCON_DE_MAT).ceil().max(1.0) as usize;
    let rayon = exemplaire.rayon_du_mat();
    for ecart in exemplaire.mats() {
        let centre = avance(exemplaire.pied, exemplaire.travers(), ecart);
        let indices = chantier.grille(
            (troncons + 1, 2),
            (OMBRE_DE_MAT, 1.0),
            |rang, colonne| {
                let z = haut * rang as f64 / troncons as f64;
                let (q, uv) = coin_du_tube(
                    centre,
                    travers,
                    exemplaire.altitude,
                    (colonne, BORD_DE_L_OMBRE_DU_MAT),
                    rayon,
                    z,
                );
                (sol.ombre_de(q), uv)
            },
            portee,
        );
        chantier.scene.ombres.push(Element {
            dessin: None,
            indices,
        });
    }
}
