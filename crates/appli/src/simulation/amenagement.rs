// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Les objets posés sur la photo affichée, les réglages de leur affichage, et ce que la carte graphique doit peindre.

use std::sync::Arc;

use coeur::simulation::objets::{Objet, ObjetPose};

use crate::photo::rendu_photo::Image;
use crate::simulation::rendu_peinture::PeintureAPoser;
use crate::simulation::{Pointage, Simulation};

/// Largeur (cm) de l'unité u au départ : la plus répandue (IISR 7e partie, § C).
const U_DE_DEPART: f64 = 5.0;
/// Usure et éclaircissement à l'ombre au départ (0 à 1) : choix de Visura, un projet se montre presque
/// neuf.
const USURE_DE_DEPART: f32 = 0.15;
const ECLAIRCISSEMENT_DE_DEPART: f32 = 0.25;

/// Réglages communs à toutes les photos.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affichage {
    /// Largeur de l'unité u (cm).
    pub u_cm: f64,
    /// Peinture neuve (0) à usagée (1).
    pub usure: f32,
    /// Part de l'ombre ôtée de la peinture (0 à 1).
    pub eclaircissement: f32,
    /// Lignes verte et bleue, traits en travers et points cliqués.
    pub reperes: bool,
    /// Marquage peint ; sans lui, la photo d'origine.
    pub projet_visible: bool,
}

impl Default for Affichage {
    fn default() -> Self {
        Self {
            u_cm: U_DE_DEPART,
            usure: USURE_DE_DEPART,
            eclaircissement: ECLAIRCISSEMENT_DE_DEPART,
            reperes: true,
            projet_visible: true,
        }
    }
}

impl Simulation {
    /// La ligne de référence de la photo affichée est tracée : on peut y poser des objets.
    pub fn reference_connue(&self) -> bool {
        self.calcul()
            .is_some_and(|calcul| calcul.reference.is_some())
    }

    pub fn affichage(&self) -> Affichage {
        self.affichage
    }

    pub fn regler_l_affichage(&mut self, affichage: Affichage) {
        self.affichage = affichage;
        self.actualiser();
    }

    /// Rang de l'objet choisi sur la photo affichée.
    pub fn choisi(&self) -> Option<usize> {
        let etat = self.etat_affiche()?;
        etat.choisi.filter(|&rang| rang < etat.saisie.objets.len())
    }

    /// Objets de la photo affichée.
    pub fn objets(&self) -> &[ObjetPose] {
        self.etat_affiche()
            .map_or(&[], |etat| etat.saisie.objets.as_slice())
    }

    /// Pose un objet du côté de la chaussée, le choisit et fait porter les gestes sur l'aménagement.
    pub fn ajouter(&mut self, mut objet: Objet) {
        let Some(calcul) = self.calcul().filter(|calcul| calcul.reference.is_some()) else {
            return;
        };
        let cote = calcul.cote();
        match &mut objet {
            // La bande se place d'elle-même du côté de la chaussée
            Objet::Bande(_) => {}
            Objet::Ligne(ligne) => ligne.decalage = cote * ligne.decalage.abs(),
            Objet::Marque(marque) => marque.decalage = cote * marque.decalage.abs(),
        }
        self.modifier(|etat| {
            etat.saisie.objets.push(ObjetPose {
                objet,
                visible: true,
            });
            etat.choisi = Some(etat.saisie.objets.len() - 1);
            etat.pointage = Pointage::Objets;
        });
    }

    pub fn choisir(&mut self, rang: usize) {
        self.modifier(|etat| {
            etat.choisi = Some(rang);
            etat.pointage = Pointage::Objets;
        });
    }

    pub fn changer(&mut self, rang: usize, objet: Objet) {
        self.modifier(|etat| {
            if let Some(pose) = etat.saisie.objets.get_mut(rang) {
                pose.objet = objet;
            }
        });
    }

    pub fn basculer_la_visibilite(&mut self, rang: usize) {
        self.modifier(|etat| {
            if let Some(pose) = etat.saisie.objets.get_mut(rang) {
                pose.visible = !pose.visible;
            }
        });
    }

    pub fn supprimer(&mut self, rang: usize) {
        self.modifier(|etat| {
            if rang >= etat.saisie.objets.len() {
                return;
            }
            etat.saisie.objets.remove(rang);
            etat.choisi = etat
                .choisi
                .filter(|&choisi| choisi != rang)
                .map(|choisi| choisi - usize::from(choisi > rang));
        });
    }

    /// Le marquage de la photo `photo` est peint.
    pub fn peint(&self, photo: &str) -> bool {
        self.affichage.projet_visible
            && self
                .calcul()
                .is_some_and(|c| c.entrees.photo == photo && c.peinture.is_some())
    }

    /// Ce que la carte graphique doit peindre sur la photo `photo`, dont `image` est la SD.
    pub fn peinture_a_poser(
        &mut self,
        photo: &str,
        image: Option<&Arc<Image>>,
    ) -> Option<PeintureAPoser> {
        if !self.peint(photo) {
            return None;
        }
        let affichage = self.affichage;
        let calcul = self.calcul.as_mut()?;
        Some(PeintureAPoser {
            maillage: Arc::clone(calcul.peinture.as_ref()?),
            enrobe: calcul.enrobe(image),
            usure: affichage.usure,
            eclaircissement: affichage.eclaircissement,
        })
    }
}

#[cfg(test)]
mod tests {
    use coeur::simulation::objets::{BandeCyclable, Ligne, Marque};

    use super::*;
    use crate::dessus::vue_dessus::EtatCalage;
    use crate::mesures::mesure_largeur::essais::{fiche, posee};
    use crate::simulation::essais::scene;

    fn bande() -> Objet {
        Objet::Bande(BandeCyclable::default())
    }

    #[test]
    fn la_peinture_suit_les_objets_la_photo_et_le_projet() {
        let (mut simulation, photo) = scene();
        assert!(simulation.peinture_a_poser(&photo.id, None).is_none());
        simulation.ajouter(bande());
        assert_eq!(simulation.pointage(), Pointage::Objets);
        assert_eq!(simulation.choisi(), Some(0));
        let posee_une = simulation.peinture_a_poser(&photo.id, None).expect("bande");
        let encore = simulation.peinture_a_poser(&photo.id, None).expect("bande");
        assert!(posee_une == encore, "maillage gardé");
        assert!(simulation.peinture_a_poser("autre", None).is_none());

        simulation.basculer_la_visibilite(0);
        assert!(simulation.peinture_a_poser(&photo.id, None).is_none());
        simulation.basculer_la_visibilite(0);
        let sans_projet = Affichage {
            projet_visible: false,
            ..simulation.affichage()
        };
        simulation.regler_l_affichage(sans_projet);
        assert!(simulation.peinture_a_poser(&photo.id, None).is_none());
        simulation.regler_l_affichage(Affichage::default());

        let autre = fiche("b", 5.0);
        simulation.suivre(Some(&autre), Some(posee(&autre, 2.0, EtatCalage::Calee)));
        assert!(simulation.peinture_a_poser("b", None).is_none());
        assert!(simulation.peinture_a_poser(&photo.id, None).is_none());
    }

    #[test]
    fn les_objets_se_posent_du_cote_de_la_chaussee_et_se_suppriment() {
        let (mut simulation, _) = scene();
        simulation.ajouter(Objet::Ligne(Ligne::default()));
        simulation.ajouter(Objet::Marque(Marque::default()));
        // Le bord cliqué est à droite : la chaussée est à sa gauche
        for pose in simulation.objets() {
            let decalage = match pose.objet {
                Objet::Ligne(ligne) => ligne.decalage,
                Objet::Marque(marque) => marque.decalage,
                Objet::Bande(_) => continue,
            };
            assert!(decalage < 0.0, "{decalage}");
        }
        simulation.supprimer(0);
        assert_eq!(simulation.choisi(), Some(0));
        simulation.supprimer(0);
        assert_eq!(simulation.choisi(), None);
        assert!(simulation.objets().is_empty());
    }

    #[test]
    fn une_saisie_sans_objets_se_relit() {
        let (simulation, _) = scene();
        let mut valeur = serde_json::to_value(simulation.saisie()).expect("écriture");
        valeur.as_object_mut().expect("objet").remove("objets");
        let relue: crate::simulation::Saisie = serde_json::from_value(valeur).expect("lecture");
        assert!(relue.objets.is_empty());
    }
}
