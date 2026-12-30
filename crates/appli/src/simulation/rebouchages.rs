// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! De la saisie aux rebouchages : quels objets et quelles lignes de la photo affichée se calculent d'après les
//! alentours ([`crate::simulation::retrait`]), et lesquels restent à l'ancienne méthode.

use coeur::simulation::effacement::{Copie, Effacement};
use coeur::simulation::rebouchage::Trou;
use coeur::simulation::tampon::{SourceDuTampon, Tampon};
use coeur::simulation::trous::contour_en_places;
use eframe::egui::Context;

use crate::simulation::retrait::{Autour, Avancement, Element, Genre};
use crate::simulation::retrait_pixels::Sources;
use crate::simulation::source::direction_sous_le_vehicule;
use crate::simulation::{EtatDeLaPhoto, Pointage, Simulation};

impl EtatDeLaPhoto {
    /// L'élément est en train d'être tracé pour la première fois : il ne se calcule qu'une fois terminé.
    fn en_trace(&self, genre: Genre, rang: usize) -> bool {
        let (outil, choisi) = match genre {
            Genre::Objet => (Pointage::Tampons, self.tampon),
            Genre::Ligne => (Pointage::Effacements, self.effacement),
        };
        self.pointage == outil && choisi == Some(rang) && self.depart.is_empty()
    }
}

/// Quels effacements et quels tampons d'une saisie une pièce rebouchée remplace.
#[derive(Default)]
pub struct Remplaces {
    pub effacements: Vec<bool>,
    pub tampons: Vec<bool>,
}

impl Simulation {
    /// Ceux qui se calculent d'après les alentours, sauf échec ; aucun sans image.
    pub(super) fn remplaces(
        &self,
        effacements: &[Effacement],
        tampons: &[Tampon],
        image: bool,
    ) -> Remplaces {
        let reussi = |genre, rang| {
            !matches!(
                self.retraits.avancement(genre, rang),
                Some(Avancement::Echec(_))
            )
        };
        let vehicule = self
            .calcul
            .as_ref()
            .map(|c| (c.entrees.contour, c.entrees.pose.cap));
        let touche_vehicule = |t: &Tampon| {
            vehicule.is_some_and(|(contour, cap)| {
                t.points
                    .iter()
                    .any(|&d| direction_sous_le_vehicule(contour, cap, d))
            })
        };
        Remplaces {
            effacements: effacements
                .iter()
                .enumerate()
                .map(|(r, e)| image && e.copie == Copie::Auto && reussi(Genre::Ligne, r))
                .collect(),
            tampons: tampons
                .iter()
                .enumerate()
                .map(|(r, t)| {
                    image
                        && t.source == SourceDuTampon::Auto
                        && reussi(Genre::Objet, r)
                        && !touche_vehicule(t)
                        && !matches!(
                            self.retraits.avancement(Genre::Objet, r),
                            Some(Avancement::Pret(0))
                        )
                })
                .collect(),
        }
    }

    /// Où en est le rebouchage d'un objet ou d'une ligne de la photo affichée.
    pub fn avancement(&self, genre: Genre, rang: usize) -> Option<&Avancement> {
        self.retraits.avancement(genre, rang)
    }

    /// Un rebouchage de la photo affichée n'est pas fini.
    pub fn calcul_en_attente(&self) -> bool {
        self.retraits.en_attente()
    }

    /// Plus de photo à l'écran : le calcul en cours ne sert plus.
    pub fn quitter_les_rebouchages(&mut self) {
        self.retraits.quitter();
    }

    /// À chaque image, après l'interface : fait avancer les rebouchages de la photo `photo`. `sources` : `None` tant
    /// que son image n'est pas là ; `libre` : rien n'est en train d'être glissé. Vrai si quelque chose a changé.
    pub fn avancer_les_rebouchages(
        &mut self,
        contexte: &Context,
        photo: &str,
        sources: Option<&Sources>,
        libre: bool,
    ) -> bool {
        let Some(etat) = self.photos.get(photo) else {
            self.retraits.quitter();
            return false;
        };
        let (effacements, tampons) = (etat.saisie.effacements.clone(), etat.saisie.tampons.clone());
        let remplaces = self.remplaces(&effacements, &tampons, sources.is_some());
        let Some(calcul) = self.calcul.as_mut().filter(|c| c.entrees.photo == photo) else {
            self.retraits.quitter();
            return false;
        };
        calcul.effacer(&effacements, sources.map(|s| &s.sd), &remplaces.effacements);
        let cap = calcul.entrees.pose.cap;
        let mut elements = Vec::new();
        let mut autour = Autour {
            interdits: Vec::new(),
            vehicule: calcul.vehicule(),
        };
        for (rang, tampon) in tampons.iter().enumerate() {
            if !tampon.visible || tampon.points.len() < 3 {
                continue;
            }
            let trou = Trou::Objet(contour_en_places(&tampon.points, cap));
            if tampon.source != SourceDuTampon::Auto {
                autour.interdits.push(trou);
            } else if !etat.en_trace(Genre::Objet, rang) {
                let tous_sous = tampon
                    .points
                    .iter()
                    .all(|&d| direction_sous_le_vehicule(calcul.entrees.contour, cap, d));
                if !tous_sous {
                    elements.push(Element {
                        genre: Genre::Objet,
                        rang,
                        points: tampon.points.clone(),
                        trous: vec![trou],
                    });
                }
            }
        }
        for (rang, effacement) in effacements.iter().enumerate() {
            if !effacement.visible {
                continue;
            }
            if effacement.copie != Copie::Auto {
                autour
                    .interdits
                    .extend_from_slice(calcul.trous_de_l_effacement(rang));
            } else if !etat.en_trace(Genre::Ligne, rang) {
                let trous = calcul.trous_de_l_effacement(rang).to_vec();
                if !trous.is_empty() {
                    elements.push(Element {
                        genre: Genre::Ligne,
                        rang,
                        points: effacement.points.clone(),
                        trous,
                    });
                }
            }
        }
        self.retraits
            .avancer(contexte, photo, &elements, &autour, sources, libre)
    }
}

#[cfg(test)]
mod tests;
