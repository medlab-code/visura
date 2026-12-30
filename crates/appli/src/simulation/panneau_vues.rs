// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Plusieurs vues d'un même projet : la proposition de reprise en haut du panneau, et le menu de l'en-tête pour passer
//! d'une vue à l'autre, les recaler et les séparer.

use eframe::egui::{Align, Layout, RichText, Ui};
use interface::theme::nombre;

use crate::boite::fiche::gras;
use crate::simulation::Simulation;
use crate::simulation::panneau_composants::{
    aide, bouton_large, carte, glissiere_en_metres, vigilance,
};
use crate::simulation::vues::{RECALAGE_MAX, VueProche};

/// Pas (m) du recalage : un cran de molette.
const PAS_DU_RECALAGE: f64 = 0.05;
/// Largeur (points) du menu.
const LARGEUR_DU_MENU: f32 = 300.0;
const AIDE_DE_LA_REPRISE: &str = "Montre ici les mêmes objets, placés d'après les positions des deux photos. Cliquez \
                                  le même bord de chaussée dans les deux ; ce qu'on change dans l'une change dans l'autre.";
const AIDE_DU_RECALAGE: &str = "Corrige l'erreur du GPS ; positif : les objets avancent dans cette vue. Molette : \
                                0,05 m par cran";
const AIDE_DU_DETACHEMENT: &str =
    "Cette photo garde une copie des objets, qui ne suit plus les autres";

/// « 42 m devant », « 18 m derrière ».
fn texte_de_la_distance(distance: f64) -> String {
    let metres = nombre(distance.abs(), 0);
    match distance {
        d if d.abs() < 0.5 => "Au même endroit".to_owned(),
        d if d > 0.0 => format!("{metres} m devant"),
        _ => format!("{metres} m derrière"),
    }
}

/// En haut du panneau : la reprise proposée, et le bord qui ne semble pas être celui de l'autre vue.
pub fn en_haut(ui: &mut Ui, simulation: &mut Simulation) {
    if let Some(vue) = simulation.proposition() {
        let texte = format!(
            "Reprendre l'aménagement de la photo à {} m",
            nombre(vue.distance, 0)
        );
        carte(ui, true, |ui| {
            aide(ui, "Une photo voisine a déjà un projet.");
            if bouton_large(ui, &texte, false)
                .on_hover_text(AIDE_DE_LA_REPRISE)
                .clicked()
            {
                simulation.reprendre_l_amenagement(&vue.photo);
            }
        });
    }
    if let Some(ecart) = simulation.autre_bord_probable() {
        vigilance(
            ui,
            &format!(
                "Ce bord est à {} m de celui de l'autre vue : cliquez le même bord",
                nombre(ecart, 1)
            ),
        );
    }
}

/// Le contenu du menu « Vue 2 sur 2 ».
pub fn menu(ui: &mut Ui, simulation: &mut Simulation, vues: &[VueProche]) {
    ui.set_width(LARGEUR_DU_MENU);
    // Un menu rend ses boutons transparents : ceux d'ici doivent se voir comme tels
    let fond = ui
        .ctx()
        .global_style()
        .visuals
        .widgets
        .inactive
        .weak_bg_fill;
    ui.visuals_mut().widgets.inactive.weak_bg_fill = fond;
    ui.label(gras("Le même projet, vu d'ailleurs"));
    let ici = simulation.photo_affichee();
    for (rang, vue) in vues.iter().enumerate() {
        let affichee = Some(&vue.photo) == ici.as_ref();
        carte(ui, affichee, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(format!("Vue {}", rang + 1));
                    let detail = if affichee {
                        "affichée".to_owned()
                    } else {
                        texte_de_la_distance(vue.distance)
                    };
                    ui.label(RichText::new(detail).small().weak());
                });
                if affichee {
                    return;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Ouvrir").clicked() {
                        simulation.demander_la_vue(&vue.photo);
                        ui.close();
                    }
                });
            });
        });
    }
    aide(
        ui,
        "Ce que vous posez ou déplacez change dans toutes les vues. Pour en ajouter une, avancez de quelques mètres : \
         Visura proposera de reprendre le projet.",
    );
    if let Some(mut metres) = simulation.recalage() {
        let bornes = -RECALAGE_MAX..=RECALAGE_MAX;
        if glissiere_en_metres(
            ui,
            "recalage",
            "Décaler cette vue le long de la route",
            &mut metres,
            bornes,
            PAS_DU_RECALAGE,
            AIDE_DU_RECALAGE,
        ) {
            simulation.recaler(metres);
        }
        aide(
            ui,
            "Si un panneau n'est pas au même endroit de la route d'une vue à l'autre.",
        );
    }
    if ui
        .button("Séparer cette vue du projet")
        .on_hover_text(AIDE_DU_DETACHEMENT)
        .clicked()
    {
        simulation.detacher();
        ui.close();
    }
}
