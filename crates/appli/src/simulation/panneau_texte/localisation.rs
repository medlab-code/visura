// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Cartes des panneaux d'un seul tenant : agglomération (EB10, EB20) et lieu-dit (E31).

use coeur::simulation::direction::{LIGNES_MAX, PanneauCompose};
use eframe::egui::{TextEdit, Ui};

use super::commandes::bascule;
use super::formulaire::Formulaire;

pub(super) fn carte(ui: &mut Ui, formulaire: &mut Formulaire, saisie: &mut PanneauCompose) {
    match saisie {
        PanneauCompose::Agglomeration {
            sortie,
            nom,
            commune,
            ..
        } => {
            bascule(
                ui,
                formulaire,
                sortie,
                [(false, "Entrée"), (true, "Sortie")],
            );
            ui.label("Nom");
            formulaire.champ(ui, "nom", nom, "BOURG", f32::INFINITY);
            ui.label("Commune de rattachement");
            formulaire.champ_facultatif(ui, "commune", commune, "de SAINT-AUBIN", f32::INFINITY);
        }
        PanneauCompose::LieuDit { texte, .. } => {
            ui.label("Texte, une ligne par ligne du panneau");
            let champ = TextEdit::multiline(texte)
                .id(formulaire.id("lieu"))
                .desired_rows(LIGNES_MAX)
                .desired_width(f32::INFINITY);
            let reponse = ui.add(champ);
            formulaire.suivre(&reponse);
        }
        _ => {}
    }
}
