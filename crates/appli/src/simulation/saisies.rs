// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Les points cliqués de la photo affichée, liste par liste, et les effacements, tampons et masques qu'ils dessinent.

use coeur::hauteur::Direction;
use coeur::simulation::effacement::{Copie, Effacement};
use coeur::simulation::masque::Masque;
use coeur::simulation::tampon::{SourceDuTampon, Tampon};

use crate::simulation::{EtatDeLaPhoto, Pointage, Simulation};

impl EtatDeLaPhoto {
    /// La liste que les clics allongent ; aucune quand ils servent à l'aménagement, ni sans effacement, tampon ou masque
    /// choisi.
    pub(super) fn liste(&mut self) -> Option<&mut Vec<Direction>> {
        let saisie = &mut self.saisie;
        match self.pointage {
            Pointage::Traits => Some(&mut saisie.traits),
            Pointage::Bord => Some(&mut saisie.bord),
            Pointage::BordOppose => Some(&mut saisie.bord_oppose),
            Pointage::Objets => None,
            Pointage::Effacements => saisie
                .effacements
                .get_mut(self.effacement?)
                .map(|e| &mut e.points),
            Pointage::Tampons => saisie.tampons.get_mut(self.tampon?).map(|t| &mut t.points),
            Pointage::Masques => saisie.masques.get_mut(self.masque?).map(|m| &mut m.points),
        }
    }

    /// Commence l'effacement, le tampon ou le masque que les clics vont allonger, s'il n'y en a pas de choisi.
    fn commencer(&mut self) {
        let saisie = &mut self.saisie;
        match self.pointage {
            Pointage::Effacements
                if self
                    .effacement
                    .is_none_or(|r| r >= saisie.effacements.len()) =>
            {
                saisie.effacements.push(Effacement::default());
                self.effacement = Some(saisie.effacements.len() - 1);
                self.depart.clear();
            }
            Pointage::Tampons if self.tampon.is_none_or(|r| r >= saisie.tampons.len()) => {
                saisie.tampons.push(Tampon::default());
                self.tampon = Some(saisie.tampons.len() - 1);
                self.depart.clear();
            }
            Pointage::Masques if self.masque.is_none_or(|r| r >= saisie.masques.len()) => {
                saisie.masques.push(Masque {
                    points: Vec::new(),
                    visible: true,
                });
                self.masque = Some(saisie.masques.len() - 1);
                self.depart.clear();
            }
            _ => {}
        }
    }

    /// Ôte l'effacement, le tampon ou le masque choisi s'il n'a plus de point.
    pub(super) fn oter_le_vide(&mut self) {
        if !self.liste().is_some_and(|liste| liste.is_empty()) {
            return;
        }
        match self.pointage {
            Pointage::Effacements => {
                if let Some(rang) = self.effacement.take() {
                    self.saisie.effacements.remove(rang);
                }
            }
            Pointage::Tampons => {
                if let Some(rang) = self.tampon.take() {
                    self.saisie.tampons.remove(rang);
                }
            }
            Pointage::Masques => {
                if let Some(rang) = self.masque.take() {
                    self.saisie.masques.remove(rang);
                }
            }
            _ => {}
        }
    }
}

/// Le choix après la suppression de l'élément `rang`.
fn apres_suppression(choisi: Option<usize>, rang: usize) -> Option<usize> {
    choisi
        .filter(|&choisi| choisi != rang)
        .map(|choisi| choisi - usize::from(choisi > rang))
}

impl Simulation {
    /// Un clic dans la photo `photo` : un point de plus dans la liste en cours.
    pub fn pointer(&mut self, photo: &str, direction: Direction) {
        if self.attend_le_pied().is_some() && self.photo_affichee().as_deref() == Some(photo) {
            self.poser_le_pied(direction);
            return;
        }
        let etat = self.toucher(photo);
        etat.commencer();
        if let Some(liste) = etat.liste() {
            liste.push(direction);
        }
        self.annulation.noter_un_changement();
        self.actualiser();
    }

    /// Les points de la liste en cours de pointage.
    pub fn points_en_cours(&self) -> Vec<Direction> {
        let Some(etat) = self.etat_affiche() else {
            return Vec::new();
        };
        let saisie = &etat.saisie;
        match etat.pointage {
            Pointage::Traits => saisie.traits.clone(),
            Pointage::Bord => saisie.bord.clone(),
            Pointage::BordOppose => saisie.bord_oppose.clone(),
            Pointage::Objets => Vec::new(),
            Pointage::Effacements => self
                .effacement_choisi()
                .map_or_else(Vec::new, |r| saisie.effacements[r].points.clone()),
            Pointage::Tampons => self
                .tampon_choisi()
                .map_or_else(Vec::new, |r| saisie.tampons[r].points.clone()),
            Pointage::Masques => self
                .masque_choisi()
                .map_or_else(Vec::new, |r| saisie.masques[r].points.clone()),
        }
    }

    /// Déplace le point `rang` de la liste en cours.
    pub fn deplacer_le_point(&mut self, rang: usize, direction: Direction) {
        self.modifier(|etat| {
            if let Some(point) = etat.liste().and_then(|liste| liste.get_mut(rang)) {
                *point = direction;
            }
        });
    }

    pub fn retirer_le_dernier_point(&mut self) {
        self.modifier(|etat| {
            if let Some(liste) = etat.liste() {
                liste.pop();
                etat.oter_le_vide();
            }
        });
    }

    /// Efface la liste en cours de pointage.
    pub fn effacer_la_liste(&mut self) {
        self.modifier(|etat| {
            if let Some(liste) = etat.liste() {
                liste.clear();
                etat.oter_le_vide();
                if etat.saisie.traits.is_empty() {
                    etat.saisie.allure = None;
                }
            }
        });
    }

    pub fn effacement_choisi(&self) -> Option<usize> {
        let etat = self.etat_affiche()?;
        etat.effacement
            .filter(|&rang| rang < etat.saisie.effacements.len())
    }

    pub fn tampon_choisi(&self) -> Option<usize> {
        let etat = self.etat_affiche()?;
        etat.tampon.filter(|&rang| rang < etat.saisie.tampons.len())
    }

    pub fn masque_choisi(&self) -> Option<usize> {
        let etat = self.etat_affiche()?;
        etat.masque.filter(|&rang| rang < etat.saisie.masques.len())
    }

    /// Le prochain clic commencera un autre effacement, tampon ou masque.
    pub fn commencer_un_autre(&mut self) {
        self.modifier(|etat| match etat.pointage {
            Pointage::Effacements => etat.effacement = None,
            Pointage::Tampons => etat.tampon = None,
            Pointage::Masques => etat.masque = None,
            _ => {}
        });
    }

    pub fn basculer_l_effacement(&mut self, rang: usize) {
        self.modifier(|etat| {
            if let Some(effacement) = etat.saisie.effacements.get_mut(rang) {
                effacement.visible = !effacement.visible;
            }
        });
    }

    pub fn basculer_le_tampon(&mut self, rang: usize) {
        self.modifier(|etat| {
            if let Some(tampon) = etat.saisie.tampons.get_mut(rang) {
                tampon.visible = !tampon.visible;
            }
        });
    }

    pub fn basculer_le_masque(&mut self, rang: usize) {
        self.modifier(|etat| {
            if let Some(masque) = etat.saisie.masques.get_mut(rang) {
                masque.visible = !masque.visible;
            }
        });
    }

    pub fn supprimer_l_effacement(&mut self, rang: usize) {
        self.modifier(|etat| {
            if rang < etat.saisie.effacements.len() {
                etat.saisie.effacements.remove(rang);
                etat.effacement = apres_suppression(etat.effacement, rang);
            }
        });
    }

    pub fn supprimer_le_tampon(&mut self, rang: usize) {
        self.modifier(|etat| {
            if rang < etat.saisie.tampons.len() {
                etat.saisie.tampons.remove(rang);
                etat.tampon = apres_suppression(etat.tampon, rang);
            }
        });
    }

    pub fn regler_la_source(&mut self, rang: usize, source: SourceDuTampon) {
        self.modifier(|etat| {
            if let Some(tampon) = etat.saisie.tampons.get_mut(rang) {
                tampon.source = source;
            }
        });
    }

    pub fn supprimer_le_masque(&mut self, rang: usize) {
        self.modifier(|etat| {
            if rang < etat.saisie.masques.len() {
                etat.saisie.masques.remove(rang);
                etat.masque = apres_suppression(etat.masque, rang);
            }
        });
    }

    /// Largeur effacée (m), zone copiée et « Effacer toute la bande » de l'effacement `rang`.
    pub fn regler_l_effacement(
        &mut self,
        rang: usize,
        largeur: f64,
        copie: Copie,
        toute_la_bande: bool,
    ) {
        self.modifier(|etat| {
            if let Some(effacement) = etat.saisie.effacements.get_mut(rang) {
                effacement.largeur = largeur;
                effacement.copie = copie;
                effacement.toute_la_bande = toute_la_bande;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::essais::scene;

    fn direction(cap: f64) -> Direction {
        Direction {
            cap,
            elevation: -10.0,
        }
    }

    #[test]
    fn le_premier_clic_commence_un_element_et_le_dernier_retrait_l_ote() {
        let (mut simulation, photo) = scene();
        for pointage in [Pointage::Effacements, Pointage::Tampons, Pointage::Masques] {
            simulation.choisir_le_pointage(pointage);
            simulation.pointer(&photo.id, direction(1.0));
            simulation.pointer(&photo.id, direction(2.0));
            assert_eq!(simulation.points_en_cours().len(), 2);
            simulation.commencer_un_autre();
            assert!(simulation.points_en_cours().is_empty());
            simulation.pointer(&photo.id, direction(3.0));
            assert_eq!(simulation.points_en_cours().len(), 1);
            simulation.retirer_le_dernier_point();
        }
        let saisie = simulation.saisie();
        assert_eq!((saisie.effacements.len(), saisie.masques.len()), (1, 1));
        assert_eq!(saisie.tampons.len(), 1);
        simulation.choisir_le_pointage(Pointage::Effacements);
        simulation.supprimer_l_effacement(0);
        assert_eq!(simulation.effacement_choisi(), None);
        assert!(simulation.saisie().effacements.is_empty());
    }

    #[test]
    fn un_point_se_deplace_dans_la_liste_en_cours() {
        let (mut simulation, _) = scene();
        simulation.deplacer_le_point(1, direction(12.0));
        assert_eq!(simulation.saisie().bord[1], direction(12.0));
        assert_eq!(simulation.saisie().bord.len(), 4);
    }
}
