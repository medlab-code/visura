// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Étape « Présenter » : avant, volet ou après, aspect de la peinture et des ombres, puis les images à enregistrer
//! ([`panneau_images`]).

use coeur::simulation::soleil::Soleil;
use eframe::egui::Ui;
use interface::theme::{nombre, selecteur_segmente};

use crate::simulation::panneau_composants::{aide, glissiere, pourcentage, reglages_fins, titre};
use crate::simulation::volet::Comparaison;
use crate::simulation::{Simulation, panneau_images};

/// Usure des trois crans : neuve, un peu usée (celle du départ), usée. Choix de Visura.
const USURES: [(f32, &str, &str); 3] = [
    (0.0, "Neuve", "Peinture juste posée"),
    (0.15, "Un peu usée", "Après quelques mois"),
    (0.5, "Usée", "Après plusieurs années"),
];
/// Bornes de la luminosité des panneaux (%) : choix de Visura.
const LUMINOSITES: [f64; 2] = [50.0, 150.0];
const ETEINDRE_PAR_CIEL_COUVERT: &str = "D'après l'heure de la photo. À éteindre par ciel couvert : les faces sont \
                                         alors éclairées également.";

pub fn afficher(ui: &mut Ui, simulation: &mut Simulation) {
    let mut comparaison = simulation.comparaison();
    selecteur_segmente(
        ui,
        &mut comparaison,
        &[
            (Comparaison::Avant, "Avant", "La photo d'origine"),
            (
                Comparaison::Volet,
                "Volet",
                "La photo à gauche, le projet à droite d'un trait qu'on glisse",
            ),
            (Comparaison::Apres, "Après", "Avec le projet"),
        ],
    );
    if comparaison != simulation.comparaison() {
        simulation.choisir_la_comparaison(comparaison);
    }
    let mut reglages = simulation.affichage();
    titre(ui, "Aspect");
    ui.label("Peinture");
    let mut usure = reglages.usure;
    selecteur_segmente(ui, &mut usure, &USURES);
    reglages.usure = usure;
    ui.checkbox(&mut reglages.ombres, "Ombres des panneaux")
        .on_hover_text(ETEINDRE_PAR_CIEL_COUVERT);
    aide(ui, &texte_du_soleil(simulation.soleil()));
    ui.checkbox(&mut reglages.image_redressee, "Image redressée")
        .on_hover_text(
            "Corrige l'appareil penché, à l'écran et dans l'export ; décochée : la photo telle quelle",
        );
    let resume = format!(
        "Usure {} % · ombres {} % · panneaux {} %",
        nombre(f64::from(reglages.usure * 100.0), 0),
        nombre(f64::from(reglages.force_des_ombres * 100.0), 0),
        nombre(f64::from(reglages.luminosite_des_panneaux * 100.0), 0)
    );
    reglages_fins(ui, "fins de la présentation", &resume, |ui| {
        pourcentage(ui, "Usure de la peinture", &mut reglages.usure);
        ui.add_enabled_ui(reglages.ombres, |ui| {
            pourcentage(ui, "Force des ombres", &mut reglages.force_des_ombres);
        });
        luminosite(ui, &mut reglages.luminosite_des_panneaux);
        pourcentage(ui, "Éclaircir à l'ombre", &mut reglages.eclaircissement);
    });
    if reglages != simulation.affichage() {
        simulation.regler_l_affichage(reglages);
    }
    panneau_images::afficher(ui, simulation);
}

fn luminosite(ui: &mut Ui, part: &mut f32) {
    let mut cent = f64::from(*part * 100.0).round();
    let [min, max] = LUMINOSITES;
    let libelle = "Luminosité des panneaux";
    if glissiere(ui, libelle, libelle, &mut cent, min..=max, (1.0, 0, " %")) {
        *part = (cent / 100.0) as f32;
    }
}

/// « Soleil : 43° de haut, au sud-ouest ».
fn texte_du_soleil(soleil: Option<Soleil>) -> String {
    const POINTS: [&str; 8] = [
        "au nord",
        "au nord-est",
        "à l'est",
        "au sud-est",
        "au sud",
        "au sud-ouest",
        "à l'ouest",
        "au nord-ouest",
    ];
    let Some(soleil) = soleil else {
        return "Photo sans date : pas d'ombre".to_owned();
    };
    if soleil.hauteur <= 0.0 {
        return "Soleil : sous l'horizon, pas d'ombre".to_owned();
    }
    let point = POINTS[(soleil.azimut / 45.0).round() as usize % POINTS.len()];
    format!("Soleil : {}° de haut, {point}", nombre(soleil.hauteur, 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_soleil_se_dit_en_une_ligne() {
        let soleil = Soleil {
            azimut: 230.0,
            hauteur: 43.2,
        };
        assert_eq!(
            texte_du_soleil(Some(soleil)),
            "Soleil : 43° de haut, au sud-ouest"
        );
        assert!(texte_du_soleil(None).contains("sans date"));
    }
}
