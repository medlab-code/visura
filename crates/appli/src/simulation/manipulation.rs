// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! L'objet de la page : sa copie (Ctrl+D) et les flèches du clavier qui le déplacent. Les calculs sont ceux de
//! `coeur::simulation::manipulation`.

use coeur::simulation::manipulation::{Bornes, copie, pousser};
use coeur::simulation::objets::{Objet, ObjetPose};
use eframe::egui::{Key, Modifiers, Popup, Ui};

use crate::simulation::gestes::LARGEURS_DE_BANDE;
use crate::simulation::{DECALAGE_MAX, Simulation};

/// Pas (m) des flèches en travers et le long de la route ; Maj les multiplie.
const PAS_EN_TRAVERS: f64 = 0.01;
const PAS_EN_LONG: f64 = 0.1;
const AVEC_MAJ: f64 = 10.0;

impl Simulation {
    fn zone_calculee(&self) -> Option<[f64; 2]> {
        let (premier, dernier) = self.calcul()?.etendue()?;
        Some([premier, dernier])
    }

    /// La copie que donnerait « Dupliquer » ; sinon, pourquoi il n'y en a pas.
    pub fn copie_de(&self, rang: usize) -> Result<Objet, &'static str> {
        const SANS_ZONE: &str = "La copie demande la ligne de référence";
        let Some(pose) = self.objets().get(rang) else {
            return Err(SANS_ZONE);
        };
        // Au carrefour, la copie se pose sur le côté : aucune zone n'est nécessaire
        let zone = match pose.objet {
            Objet::Panneau(p) if p.carrefour.is_some() => [0.0; 2],
            _ => self.zone_calculee().ok_or(SANS_ZONE)?,
        };
        copie(&pose.objet, zone).ok_or(match pose.objet {
            Objet::Panneau(_) | Objet::Marque(_) => "Pas de place le long de la route",
            _ => "L'objet va jusqu'au bout : donnez-lui une fin pour le dupliquer",
        })
    }

    /// Pose la copie de l'objet `rang` et la choisit : un seul geste.
    pub fn dupliquer(&mut self, rang: usize) {
        let Ok(objet) = self.copie_de(rang) else {
            return;
        };
        let gardees = self.objets()[rang].gardees;
        self.annulation.commencer_un_geste();
        self.modifier(|etat| {
            etat.saisie.objets.push(ObjetPose {
                objet,
                visible: true,
                gardees,
            });
            etat.choisi = Some(etat.saisie.objets.len() - 1);
        });
    }

    /// Les flèches déplacent l'objet de la page, à lire avant la vue et les photos, qu'elles commandent sans lui.
    /// `saisie` : un champ, un menu ou une fenêtre a le clavier.
    pub fn prendre_les_fleches(&mut self, ui: &Ui, saisie: bool) {
        let Some(rang) = self.objet_en_page() else {
            return;
        };
        let contexte = ui.ctx();
        if saisie
            || self.catalogue_ouvert()
            || contexte.text_edit_focused()
            || Popup::is_any_open(contexte)
            || ui.input(|i| i.modifiers.command || i.modifiers.alt)
        {
            return;
        }
        let [gauche, droite, bas, haut] = ui.input_mut(|i| {
            [
                Key::ArrowLeft,
                Key::ArrowRight,
                Key::ArrowDown,
                Key::ArrowUp,
            ]
            .map(|touche| {
                // Maj d'abord : une touche sans modificateur les accepte aussi
                let grands = i.count_and_consume_key(Modifiers::SHIFT, touche);
                let petits = i.count_and_consume_key(Modifiers::NONE, touche);
                // Tenue, elle ne doit pas non plus tourner la vue
                i.keys_down.remove(&touche);
                grands as f64 * AVEC_MAJ + petits as f64
            })
        });
        let (travers, long) = (droite - gauche, haut - bas);
        if travers != 0.0 || long != 0.0 {
            self.pousser_l_objet(rang, travers * PAS_EN_TRAVERS, long * PAS_EN_LONG);
        }
    }

    fn pousser_l_objet(&mut self, rang: usize, droite: f64, avant: f64) {
        let Some(&pose) = self.objets().get(rang) else {
            return;
        };
        if let Objet::Panneau(mut panneau) = pose.objet
            && let Some(carrefour) = panneau.carrefour
        {
            let Some(position) = self.calcul().map(|c| c.sol.pose().position) else {
                return;
            };
            panneau.carrefour = Some(carrefour.pousser(position, droite, avant));
            self.changer(rang, Objet::Panneau(panneau));
            return;
        }
        let Some(zone) = self.zone_calculee() else {
            return;
        };
        let bornes = Bornes {
            zone,
            decalage: DECALAGE_MAX,
            largeur_de_bande: LARGEURS_DE_BANDE,
        };
        let pousse = pousser(
            &pose.objet,
            droite,
            avant,
            self.cote_de_la_chaussee(),
            bornes,
        );
        if pousse != pose.objet {
            self.changer(rang, pousse);
        }
    }

    /// Rang de l'objet de la page que la photo montre et laisse régler : outils et projet visibles.
    pub fn objet_reglable(&self) -> Option<usize> {
        self.objet_en_page().filter(|&rang| {
            self.outils_montres()
                && self.affichage().projet_visible
                && !self.avant_tenu
                && self.objets()[rang].visible
        })
    }
}

#[cfg(test)]
mod tests;
