// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Section « Export » du panneau de la simulation.

use eframe::egui::{Button, Label, RichText, Ui};
use interface::theme::{self, COULEUR_DANGER};

use crate::boite::fiche::gras;
use crate::simulation::Simulation;
use crate::simulation::export::Taille;

const CONSEIL_DU_VEHICULE: &str =
    "Masquez le véhicule pour effacer et peindre jusqu'en bas de l'image";

pub fn afficher(ui: &mut Ui, simulation: &mut Simulation) {
    ui.separator();
    ui.label(gras("Export"));
    ui.horizontal_wrapped(|ui| {
        for taille in Taille::TOUTES {
            ui.selectable_value(&mut simulation.export.taille, taille, taille.nom());
        }
    });
    bouton(ui, simulation);
    let situation = simulation.export.situation;
    if situation.is_some_and(|s| s.vehicule_a_masquer) {
        ui.label(RichText::new(CONSEIL_DU_VEHICULE).small().weak());
    }
    message(ui, simulation);
}

fn bouton(ui: &mut Ui, simulation: &mut Simulation) {
    let raison = simulation
        .export
        .raison_de_l_interdiction(simulation.retouche_la_photo());
    let mut reponse = ui.add_enabled(raison.is_none(), Button::new("Exporter avant/après"));
    if let Some(raison) = raison {
        reponse = reponse.on_disabled_hover_text(raison);
    }
    if reponse.clicked() {
        simulation.export.demander();
        ui.ctx().request_repaint();
    }
    // Un bouton grisé se dit survolé aussi.
    if reponse.enabled() && reponse.hovered() {
        let image = ui.ctx().cumulative_pass_nr();
        if !simulation.export.cadre_a_montrer(image) {
            ui.ctx().request_repaint();
        }
        simulation.export.noter_le_survol(image);
    }
}

fn message(ui: &mut Ui, simulation: &Simulation) {
    if simulation.export.en_cours() {
        ui.label("Export en cours…");
        return;
    }
    match simulation.export.issue() {
        // Sélectionnable : le chemin se copie.
        Some(Ok(dossier)) => {
            let texte = format!("Trois images enregistrées dans {}", dossier.display());
            ui.add(Label::new(texte).selectable(true).wrap());
        }
        Some(Err(erreur)) => {
            let couleur = theme::texte_colore(ui, COULEUR_DANGER);
            theme::alerte(ui, couleur, erreur);
        }
        None => {}
    }
}
