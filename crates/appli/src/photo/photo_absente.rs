// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! La zone de la photo tant qu'aucune n'est ouverte : la barre d'outils habituelle, grisée, et ce qu'il faut faire, au
//! centre.

use eframe::egui::{Align2, Rect, Ui, UiBuilder, vec2};

use crate::Visura;
use crate::boite::fiche::{MARGE_CONTENU, fiche_vide};
use crate::icones::Icone;
use crate::photo::barre_photo;

const LARGEUR_CONSIGNE: f32 = 340.0;
/// Hauteur approchée de la consigne, pour la centrer.
const HAUTEUR_CONSIGNE: f32 = 130.0;

impl Visura {
    /// `reduite` : la photo est dans la colonne, sans barre d'outils.
    pub fn zone_sans_photo(&mut self, ui: &mut Ui, reduite: bool) {
        let zone = ui.available_rect_before_wrap();
        if !reduite {
            let etat = barre_photo::Etat {
                sans_photo: true,
                ..self.etat_des_gestes()
            };
            if let Some(demande) = barre_photo::afficher(ui, zone, &etat).demande {
                self.executer_le_geste(demande);
            }
        }
        self.consigne(ui, zone);
    }

    fn consigne(&self, ui: &mut Ui, zone: Rect) {
        let largeur = LARGEUR_CONSIGNE.min(zone.width() - 2.0 * f32::from(MARGE_CONTENU));
        let place =
            Align2::CENTER_CENTER.anchor_size(zone.center(), vec2(largeur, HAUTEUR_CONSIGNE));
        let (titre, texte) = if self.recherches.photo_attendue() {
            ("Ouverture de la photo…", "Elle s'affichera ici.")
        } else if self.carte.afficher_filaire {
            (
                "Aucune photo ouverte",
                "Cliquez sur une ligne orange de la carte pour afficher une photo Panoramax.",
            )
        } else {
            (
                "Aucune photo ouverte",
                "Cliquez sur une route de la carte pour afficher une photo Panoramax.",
            )
        };
        ui.scope_builder(UiBuilder::new().max_rect(place), |ui| {
            fiche_vide(ui, Icone::Photo, titre, texte);
        });
    }
}
