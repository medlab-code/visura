// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Les panneaux de la photo affichée : leur maillage, refait seulement quand il change, leur silhouette, la saisie de
//! leur pied, leurs alertes, le soleil et les dessins importés.

use std::sync::Arc;

use coeur::dessus::incertitude::instant_iso;
use coeur::hauteur::Direction;
use coeur::simulation::alertes::{Alerte, alertes};
use coeur::simulation::milieu::Milieu;
use coeur::simulation::objets::{Marque, Objet, ObjetPose, Panneau, TypeSupport};
use coeur::simulation::panneau::{
    Demande, Glissement, ScenePanneaux, contours, direction_du_pied, glisser, glisser_le_pied,
};
use coeur::simulation::soleil::Soleil;
use services::panoramax::Photo;

use crate::simulation::calcul::{Calcul, place_de_la_camera};
use crate::simulation::import::DessinImporte;
use crate::simulation::{DECALAGE_MAX, Simulation};

/// Appareils qui écrivent l'heure universelle dans leurs photos sans le dire : l'API la prend pour l'heure locale.
/// Constaté sur l'ombre de l'appareil, visible sur le véhicule, à cinq dates.
const HORLOGES_EN_TEMPS_UNIVERSEL: [&str; 1] = ["imajbox"];

/// Instant de la prise de vue (secondes Unix).
fn instant_de(fiche: &Photo) -> Option<f64> {
    let date = fiche.date.as_deref()?;
    let appareil = fiche.appareil.as_deref().unwrap_or_default().to_lowercase();
    let universelle = HORLOGES_EN_TEMPS_UNIVERSEL
        .iter()
        .any(|a| appareil.contains(a));
    // L'heure lue sans son fuseau
    let horloge = date
        .find('T')
        .and_then(|t| Some(&date[..t + date[t..].find(['+', '-'])?]))
        .filter(|_| universelle);
    instant_iso(horloge.unwrap_or(date))
}

/// Soleil à la prise de vue ; `None` si la photo n'est pas datée.
pub fn soleil_de(fiche: &Photo) -> Option<Soleil> {
    Some(Soleil::a(instant_de(fiche)?, fiche.position))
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
    cartouches: Vec<f64>,
    supports: Vec<TypeSupport>,
}

/// Les panneaux dressés d'un calcul.
#[derive(Default)]
pub struct Dresses {
    /// `None` : aucun panneau visible.
    pub scene: Option<Arc<ScenePanneaux>>,
    dependances: Option<Dependances>,
}

/// Ce que les dessins importés apportent au placement, à leur rang.
#[derive(Clone, Copy)]
pub struct Importes<'a> {
    pub dimensions: &'a [[f64; 2]],
    pub cartouches: &'a [f64],
    pub supports: &'a [TypeSupport],
}

/// Appelle `avec` sur la demande de placement. Sans ligne de référence (`milieu` alors inconnu), seuls les panneaux au
/// carrefour se placent.
pub fn demander<T>(
    calcul: &Calcul,
    milieu: Option<&Milieu>,
    importes: Importes,
    soleil: Option<Soleil>,
    objets: &[ObjetPose],
    avec: impl FnOnce(&Demande) -> T,
) -> T {
    let demande = Demande {
        sol: &calcul.sol,
        reference: calcul.reference.as_ref(),
        position: calcul.sol.pose().position,
        milieu: &|s| milieu.map_or(0.0, |m| m.a(s)),
        objets,
        dimensions_importees: importes.dimensions,
        cartouches_importes: importes.cartouches,
        supports_importes: importes.supports,
        soleil,
    };
    avec(&demande)
}

/// Silhouettes d'un panneau, une par exemplaire.
pub fn silhouettes(
    calcul: &Calcul,
    milieu: Option<&Milieu>,
    importes: Importes,
    panneau: &Panneau,
) -> Vec<Vec<Direction>> {
    demander(calcul, milieu, importes, None, &[], |d| {
        contours(d, panneau)
    })
}

/// Distance (m) de la caméra au pied d'un panneau : les plus proches se saisissent d'abord.
pub fn distance_du_pied(calcul: &Calcul, panneau: &Panneau) -> f64 {
    if let Some(carrefour) = panneau.carrefour {
        return carrefour.distance(calcul.sol.pose().position);
    }
    let Some(reference) = &calcul.reference else {
        return f64::INFINITY;
    };
    let droit = place_de_la_camera(reference).0;
    let pied = reference
        .courbe()
        .point(droit + panneau.abscisse, panneau.decalage);
    pied.est.hypot(pied.nord)
}

impl Simulation {
    /// Peint le marquage et dresse les panneaux de la photo `photo`, si ce dont ils dépendent a changé.
    pub(super) fn dresser(&mut self, photo: &str) {
        let dimensions = self.dimensions_importees();
        let cartouches = self.cartouches_importes();
        let supports = self.supports_importes();
        let affichage = self.affichage;
        let soleil = self.soleil().filter(|_| affichage.ombres);
        let Some((calcul, etat)) = self.calcul.as_mut().zip(self.photos.get(photo)) else {
            return;
        };
        let objets = &etat.saisie.objets;
        calcul.peindre(objets, affichage.u_cm, etat.repere);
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
            cartouches,
            supports,
        };
        if calcul.dresses.dependances.as_ref() == Some(&voulues) {
            return;
        }
        let dresse = voulues
            .objets
            .iter()
            .any(|p| p.visible && matches!(p.objet, Objet::Panneau(_)));
        calcul.dresses.scene = dresse
            .then(|| {
                let milieu = calcul.milieu(objets, affichage.u_cm);
                let importes = Importes {
                    dimensions: &voulues.dimensions,
                    cartouches: &voulues.cartouches,
                    supports: &voulues.supports,
                };
                let nouvelle = ScenePanneaux::nouvelle;
                demander(calcul, milieu.as_ref(), importes, soleil, objets, nouvelle)
            })
            .filter(|scene| !scene.vide())
            .map(Arc::new);
        calcul.dresses.dependances = Some(voulues);
    }

    /// (largeur, hauteur) des dessins importés, à leur rang.
    pub fn dimensions_importees(&self) -> Vec<[f64; 2]> {
        self.importes.iter().map(|d| d.taille).collect()
    }

    /// Hauteur (m) prise par le cartouche de chaque dessin importé, à son rang.
    pub fn cartouches_importes(&self) -> Vec<f64> {
        self.importes.iter().map(|d| d.cartouche).collect()
    }

    /// Famille officielle de support de chaque dessin importé, à son rang.
    pub fn supports_importes(&self) -> Vec<TypeSupport> {
        self.importes
            .iter()
            .map(|d| {
                d.compose.as_ref().map_or_else(
                    || {
                        if d.taille[0] > 2.50 {
                            TypeSupport::Sd3
                        } else {
                            TypeSupport::Sd2
                        }
                    },
                    |c| c.type_support(d.taille[0]),
                )
            })
            .collect()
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
        self.sur_le_panneau(rang, direction_du_pied)?
    }

    /// Direction de la marque au sol `marque`, où la saisie s'accroche.
    pub fn direction_de_la_marque(&self, marque: &Marque) -> Option<Direction> {
        let calcul = self.calcul()?;
        let reference = calcul.reference.as_ref()?;
        let droit = place_de_la_camera(reference).0;
        let point = reference
            .courbe()
            .point(droit + marque.abscisse, marque.decalage);
        calcul.sol.direction_du_point(point)
    }

    /// L'objet de rang `rang`, panneau ou marque, glissé au plus près de `visee`.
    pub fn place_glissee(
        &self,
        rang: usize,
        visee: Direction,
        glissement: Glissement,
    ) -> Option<Objet> {
        let bornes = || {
            Some(match glissement {
                Glissement::EnLong => self.calcul()?.etendue().map(|(de, a)| [de, a])?,
                Glissement::EnTravers => [-DECALAGE_MAX, DECALAGE_MAX],
            })
        };
        if let Objet::Marque(marque) = self.objets().get(rang)?.objet {
            let avec = |valeur: f64| {
                let mut essai = marque;
                match glissement {
                    Glissement::EnLong => essai.abscisse = valeur,
                    Glissement::EnTravers => essai.decalage = valeur,
                }
                essai
            };
            let vers = |valeur: f64| self.direction_de_la_marque(&avec(valeur));
            let valeur = glisser(vers, visee, glissement, bornes()?)?;
            return Some(Objet::Marque(avec((valeur * 100.0).round() / 100.0)));
        }
        self.sur_le_panneau(rang, |demande, panneau| {
            // Au carrefour, les bornes sont celles de la distance et de l'azimut, sans ligne de référence
            let bornes = match panneau.carrefour {
                Some(_) => [0.0; 2],
                None => bornes()?,
            };
            glisser_le_pied(demande, panneau, visee, glissement, bornes).map(Objet::Panneau)
        })?
    }

    pub(super) fn sur_le_panneau<T>(
        &self,
        rang: usize,
        avec: impl FnOnce(&Demande, &Panneau) -> T,
    ) -> Option<T> {
        let Some(Objet::Panneau(panneau)) = self.objets().get(rang).map(|pose| pose.objet) else {
            return None;
        };
        let calcul = self.calcul()?;
        let milieu = calcul.milieu(self.objets(), self.affichage.u_cm);
        let (dimensions, cartouches, supports) = (
            self.dimensions_importees(),
            self.cartouches_importes(),
            self.supports_importes(),
        );
        let importes = Importes {
            dimensions: &dimensions,
            cartouches: &cartouches,
            supports: &supports,
        };
        Some(demander(
            calcul,
            milieu.as_ref(),
            importes,
            None,
            &[],
            |d| avec(d, &panneau),
        ))
    }

    /// Règles que le panneau ne suit pas ; aucune sans ligne de référence, sauf au carrefour.
    pub fn alertes_de(&self, panneau: &Panneau) -> Vec<Alerte> {
        let milieu = self
            .calcul()
            .and_then(|calcul| calcul.milieu(self.objets(), self.affichage.u_cm));
        if milieu.is_none() && panneau.carrefour.is_none() {
            return Vec::new();
        }
        let oppose = |s| milieu.as_ref().map_or(0.0, |m| m.oppose(s));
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
        self.normaliser_sections_panneaux();
        self.annulation.noter_un_changement();
        self.actualiser();
    }
}

#[cfg(test)]
mod tests;
