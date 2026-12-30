// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Panneaux au carrefour : posés d'un clic n'importe où au sol, sans ligne de référence. Les calculs sont ceux de
//! `coeur::simulation::panneau`.

use coeur::hauteur::Direction;
use coeur::repere::{PointLocal, decaler, vers_geographique};
use coeur::simulation::objets::{AuCarrefour, Objet, Panneau};
use coeur::simulation::panneau::{DISTANCE_AU_CARREFOUR, lieu_du_pied};

use crate::simulation::Simulation;
use crate::simulation::calcul::Calcul;

/// Distance (m) devant la caméra d'un panneau pas encore placé : choix de Visura.
const DEVANT_LA_CAMERA: f64 = 10.0;

/// (point du sol, distance) sous la direction visée ; `None` dans le ciel, hors de portée ou trop près.
pub fn pied_vise(calcul: &Calcul, direction: Direction) -> Option<(PointLocal, f64)> {
    let point = calcul.sol.point_de_la_direction(direction)?;
    let distance = point.est.hypot(point.nord);
    let [min, max] = DISTANCE_AU_CARREFOUR;
    (min..=max).contains(&distance).then_some((point, distance))
}

/// Face à la caméra, à [`DEVANT_LA_CAMERA`] au cap de la photo.
fn devant_la_camera(calcul: &Calcul) -> AuCarrefour {
    let pose = calcul.entrees.pose;
    let pied = decaler(pose.position, pose.cap, DEVANT_LA_CAMERA);
    AuCarrefour::face_a(pied, pose.position)
}

impl Simulation {
    /// Rang du panneau qui attend le clic de son pied : seulement quand sa photo et sa page sont montrées.
    pub fn attend_le_pied(&self) -> Option<usize> {
        let (photo, rang) = self.pied_attendu.as_ref()?;
        let rang = *rang;
        let montre = self.photo_affichee().as_ref() == Some(photo)
            && self.objet_en_page() == Some(rang)
            && matches!(
                self.objets().get(rang)?.objet,
                Objet::Panneau(p) if p.carrefour.is_some()
            );
        montre.then_some(rang)
    }

    /// Le prochain clic au sol posera le pied du panneau `rang`.
    pub fn attendre_le_pied(&mut self, rang: usize) {
        self.pied_attendu = self.photo_affichee().map(|photo| (photo, rang));
    }

    /// Pose le panneau attendu au point du sol vu, face à la caméra ; un clic dans le ciel ou trop loin ne fait rien.
    pub(super) fn poser_le_pied(&mut self, direction: Direction) {
        let Some(rang) = self.attend_le_pied() else {
            return;
        };
        let Some(calcul) = self.calcul() else {
            return;
        };
        let Some((point, _)) = pied_vise(calcul, direction) else {
            return;
        };
        let position = calcul.sol.pose().position;
        let Some(Objet::Panneau(mut panneau)) = self.objets().get(rang).map(|p| p.objet) else {
            return;
        };
        let pied = vers_geographique(point, position);
        panneau.carrefour = Some(AuCarrefour::face_a(pied, position));
        self.pied_attendu = None;
        self.changer(rang, Objet::Panneau(panneau));
    }

    /// Ajoute `panneau` sans bord de route : devant la caméra, en attendant le clic.
    pub(super) fn ajouter_au_carrefour(&mut self, mut panneau: Panneau) {
        let Some(calcul) = self.calcul() else {
            return;
        };
        panneau.carrefour = Some(devant_la_camera(calcul));
        self.poser(Objet::Panneau(panneau));
        self.attendre_le_pied(self.objets().len() - 1);
    }

    /// Passe le panneau `rang` au carrefour là où il est dressé, face à la caméra, et attend le clic ; ou le remet le
    /// long de la route.
    pub fn placer_au_carrefour(&mut self, rang: usize, au_carrefour: bool) {
        let Some(Objet::Panneau(mut panneau)) = self.objets().get(rang).map(|p| p.objet) else {
            return;
        };
        if panneau.carrefour.is_some() == au_carrefour {
            return;
        }
        if au_carrefour {
            let lieu = self.sur_le_panneau(rang, lieu_du_pied).flatten();
            let Some(calcul) = self.calcul() else {
                return;
            };
            let position = calcul.sol.pose().position;
            let carrefour = lieu.map_or_else(
                || devant_la_camera(calcul),
                |pied| AuCarrefour::face_a(pied, position),
            );
            // Dressé le long de la route au-delà de la portée, il disparaîtrait : on le rapproche
            panneau.carrefour = Some(if carrefour.distance(position) > DISTANCE_AU_CARREFOUR[1] {
                carrefour.pousser(position, 0.0, 0.0)
            } else {
                carrefour
            });
        } else {
            panneau.carrefour = None;
        }
        self.pied_attendu = None;
        self.changer(rang, Objet::Panneau(panneau));
        if au_carrefour {
            self.attendre_le_pied(rang);
        }
    }
}

#[cfg(test)]
mod tests;
