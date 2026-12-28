// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Les panneaux de la photo affichée : leur maillage, refait seulement quand il change, leur silhouette, la saisie de
//! leur pied, leurs alertes, le soleil et les dessins importés.

use std::sync::Arc;

use coeur::dessus::incertitude::instant_iso;
use coeur::hauteur::Direction;
use coeur::repere::PointLocal;
use coeur::simulation::alertes::{Alerte, alertes};
use coeur::simulation::milieu::Milieu;
use coeur::simulation::objets::{Objet, ObjetPose, Panneau};
use coeur::simulation::panneau::{Demande, ScenePanneaux, contours, direction_du_pied};
use coeur::simulation::soleil::Soleil;
use services::panoramax::Photo;

use crate::simulation::Simulation;
use crate::simulation::calcul::{Calcul, place_de_la_camera};
use crate::simulation::import::DessinImporte;

/// Soleil à la prise de vue ; `None` si la photo n'est pas datée.
pub fn soleil_de(fiche: &Photo) -> Option<Soleil> {
    let instant = instant_iso(fiche.date.as_deref()?)?;
    Some(Soleil::a(instant, fiche.position))
}

/// De quoi le maillage des panneaux dépend, outre le calcul entier.
#[derive(PartialEq)]
struct Dependances {
    /// Panneaux et bandes, qui déplacent le milieu de la chaussée.
    objets: Vec<ObjetPose>,
    u_cm: f64,
    decalage: f64,
    bord_oppose: Vec<Direction>,
    soleil: Option<Soleil>,
    dimensions: Vec<[f64; 2]>,
}

/// Les panneaux dressés d'un calcul.
#[derive(Default)]
pub struct Dresses {
    /// `None` : aucun panneau visible.
    pub scene: Option<Arc<ScenePanneaux>>,
    dependances: Option<Dependances>,
}

/// Appelle `avec` sur la demande de placement ; `None` sans ligne de référence.
fn demander<T>(
    calcul: &Calcul,
    milieu: &Milieu,
    dimensions: &[[f64; 2]],
    soleil: Option<Soleil>,
    objets: &[ObjetPose],
    avec: impl FnOnce(&Demande) -> T,
) -> Option<T> {
    let reference = calcul.reference.as_ref()?;
    let demande = Demande {
        sol: &calcul.sol,
        reference,
        milieu: &|s| milieu.a(s),
        objets,
        dimensions_importees: dimensions,
        soleil,
    };
    Some(avec(&demande))
}

/// Silhouettes d'un panneau, une par exemplaire.
pub fn silhouettes(
    calcul: &Calcul,
    milieu: &Milieu,
    dimensions: &[[f64; 2]],
    panneau: &Panneau,
) -> Vec<Vec<Direction>> {
    demander(calcul, milieu, dimensions, None, &[], |d| {
        contours(d, panneau)
    })
    .unwrap_or_default()
}

/// Distance (m) de la caméra au pied d'un panneau : les plus proches se saisissent d'abord.
pub fn distance_du_pied(calcul: &Calcul, panneau: &Panneau) -> f64 {
    let Some(reference) = &calcul.reference else {
        return f64::INFINITY;
    };
    let droit = place_de_la_camera(reference).0;
    let pied = reference
        .courbe()
        .point(droit + panneau.abscisse, panneau.decalage);
    pied.est.hypot(pied.nord)
}

/// (abscisse depuis le droit de la caméra, décalage) du pied à `hauteur` m vu dans `direction`, l'abscisse ramenée
/// aux bouts de la ligne de référence.
pub fn place_du_pied(calcul: &Calcul, direction: Direction, hauteur: f64) -> Option<(f64, f64)> {
    let pied: PointLocal = calcul.sol.point_a_hauteur(direction, hauteur)?;
    let reference = calcul.reference.as_ref()?;
    let (s, decalage) = reference.courbe().projeter(pied);
    let (premier, dernier) = calcul.etendue()?;
    let abscisse = s - place_de_la_camera(reference).0;
    Some((abscisse.max(premier).min(dernier), decalage))
}

impl Simulation {
    /// Peint le marquage et dresse les panneaux de la photo `photo`, si ce dont ils dépendent a changé.
    pub(super) fn dresser(&mut self, photo: &str) {
        let dimensions = self.dimensions_importees();
        let affichage = self.affichage;
        let soleil = self.soleil().filter(|_| affichage.ombres);
        let Some((calcul, etat)) = self.calcul.as_mut().zip(self.photos.get(photo)) else {
            return;
        };
        let objets = &etat.saisie.objets;
        calcul.peindre(objets, affichage.u_cm);
        let voulues = Dependances {
            objets: objets
                .iter()
                .filter(|pose| matches!(pose.objet, Objet::Bande(_) | Objet::Panneau(_)))
                .copied()
                .collect(),
            u_cm: affichage.u_cm,
            decalage: calcul.traces.decalage,
            bord_oppose: etat.saisie.bord_oppose.clone(),
            soleil,
            dimensions,
        };
        if calcul.dresses.dependances.as_ref() == Some(&voulues) {
            return;
        }
        let dresse = voulues
            .objets
            .iter()
            .any(|p| p.visible && matches!(p.objet, Objet::Panneau(_)));
        calcul.dresses.scene = dresse
            .then(|| calcul.milieu(objets, affichage.u_cm))
            .flatten()
            .and_then(|milieu| {
                let dimensions = &voulues.dimensions;
                let nouvelle = ScenePanneaux::nouvelle;
                demander(calcul, &milieu, dimensions, soleil, objets, nouvelle)
            })
            .filter(|scene| !scene.vide())
            .map(Arc::new);
        calcul.dresses.dependances = Some(voulues);
    }

    /// (largeur, hauteur) des dessins importés, à leur rang.
    pub fn dimensions_importees(&self) -> Vec<[f64; 2]> {
        self.importes.iter().map(|d| d.taille).collect()
    }

    pub fn importes(&self) -> &[DessinImporte] {
        &self.importes
    }

    /// Soleil à la prise de vue de la photo affichée.
    pub fn soleil(&self) -> Option<Soleil> {
        self.affichee.as_ref()?.soleil
    }

    /// Direction du pied du panneau de rang `rang`, où la saisie s'accroche.
    pub fn pied_du_panneau(&self, rang: usize) -> Option<Direction> {
        let Some(Objet::Panneau(panneau)) = self.objets().get(rang).map(|pose| pose.objet) else {
            return None;
        };
        let calcul = self.calcul()?;
        let milieu = calcul.milieu(self.objets(), self.affichage.u_cm)?;
        let dimensions = self.dimensions_importees();
        demander(calcul, &milieu, &dimensions, None, &[], |d| {
            direction_du_pied(d, &panneau)
        })?
    }

    /// Règles que le panneau ne suit pas ; aucune sans ligne de référence.
    pub fn alertes_de(&self, panneau: &Panneau) -> Vec<Alerte> {
        let milieu = self
            .calcul()
            .and_then(|calcul| calcul.milieu(self.objets(), self.affichage.u_cm));
        let Some(milieu) = milieu else {
            return Vec::new();
        };
        let oppose = |s| milieu.oppose(s);
        let dimensions = self.dimensions_importees();
        alertes(panneau, self.affichage.lieu, &oppose, &dimensions)
    }

    /// Demande à choisir un fichier à importer ; la fenêtre s'ouvre à la fin de l'image.
    pub fn demander_un_import(&mut self) {
        self.import.message = None;
        self.import.demander();
    }

    pub fn lancer_l_import(&mut self, contexte: &eframe::egui::Context, cadre: &eframe::Frame) {
        self.import.lancer(contexte, cadre);
    }

    pub fn message_de_l_import(&self) -> Option<&str> {
        self.import.message.as_deref()
    }

    pub(super) fn relever_l_import(&mut self) {
        if let Some(dessin) = self.import.relever() {
            self.ajouter_un_dessin_importe(dessin);
        }
    }

    /// Garde le dessin et pose un panneau qui le porte.
    pub fn ajouter_un_dessin_importe(&mut self, dessin: DessinImporte) {
        let rang = self.importes.len() as u32;
        Arc::make_mut(&mut self.importes).push(dessin);
        self.ajouter(Objet::Panneau(Panneau {
            dessins: [
                Some(coeur::simulation::objets::Dessin::Importe(rang)),
                None,
                None,
            ],
            ..Panneau::default()
        }));
    }

    /// Change la largeur d'un dessin importé, sur tous les panneaux qui le portent.
    pub fn regler_la_largeur_importee(&mut self, rang: usize, largeur: f64) {
        if let Some(dessin) = Arc::make_mut(&mut self.importes).get_mut(rang) {
            dessin.regler_la_largeur(largeur);
        }
        self.actualiser();
    }
}

#[cfg(test)]
mod tests;
