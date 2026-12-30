// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Cartes d'une branche (D42a, D42b) et d'un registre (D43).

use coeur::simulation::direction::{ANGLE_MAX, Bloc, Destination, PanneauCompose, Registre};
use eframe::egui::{Align, Id, Layout, Slider, SliderClamping, Ui};
use interface::theme::nombre;

use super::commandes::{couleurs, fleches};
use super::formulaire::{Ajout, Formulaire};
use super::parties::{couleurs_au_plus, villes_au_plus};

/// Pas (degrés) du curseur d'angle d'une branche.
const PAS_DE_L_ANGLE: f64 = 5.0;

/// « −90° », « 0° », « 45° ».
fn angle_en_clair(angle: f64) -> String {
    format!("{}°", nombre(angle, 0))
}

/// Angle minimal (degrés) d'une branche de giratoire (au-delà, c'est la place de l'entrée).
const ANGLE_MIN_GIRATOIRE: f64 = -110.0;

/// Un glissement ne compose le panneau qu'au relâchement : un seul geste à annuler.
fn curseur_d_angle(ui: &mut Ui, formulaire: &mut Formulaire, angle: &mut f64, giratoire: bool) {
    ui.horizontal(|ui| {
        ui.label("Direction")
            .on_hover_text("0° tout droit, négatif vers la gauche");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(angle_en_clair(*angle));
        });
    });
    ui.spacing_mut().slider_width = ui.available_width();
    let min = if giratoire {
        ANGLE_MIN_GIRATOIRE
    } else {
        -ANGLE_MAX
    };
    let curseur = Slider::new(angle, min..=ANGLE_MAX)
        .step_by(PAS_DE_L_ANGLE)
        .clamping(SliderClamping::Edits)
        .show_value(false);
    let reponse = ui.add(curseur);
    // Pour les essais, qui glissent le curseur
    ui.data_mut(|d| d.insert_temp(id_du_curseur(), reponse.rect));
    if !reponse.is_pointer_button_down_on() {
        formulaire.a_valider |= reponse.changed() || reponse.drag_stopped();
    }
}

pub(super) fn id_du_curseur() -> Id {
    Id::unique("panneau_texte : curseur d'angle")
}

/// Les villes d'une couleur ou d'un registre ; `cle` les distingue des autres.
fn villes(
    ui: &mut Ui,
    formulaire: &mut Formulaire,
    cle: (usize, usize),
    mentions: &mut Vec<Destination>,
) {
    let seule = mentions.len() == 1;
    let mut otee = None;
    for (rang, Destination { texte, italique }) in mentions.iter_mut().enumerate() {
        let groupe = (cle.0 * 10 + cle.1, rang);
        if formulaire.destination(ui, groupe, texte, None, seule) {
            otee = Some(rang);
        }
        formulaire.italique(ui, groupe, italique);
    }
    if let Some(rang) = otee {
        mentions.remove(rang);
    }
}

pub(super) fn branche(
    ui: &mut Ui,
    formulaire: &mut Formulaire,
    saisie: &mut PanneauCompose,
    rang: usize,
) {
    let PanneauCompose::Carrefour {
        giratoire,
        branches,
        ..
    } = saisie
    else {
        return;
    };
    let branche = &mut branches[rang];
    curseur_d_angle(ui, formulaire, &mut branche.angle, *giratoire);
    let nombre_de_blocs = branche.blocs.len();
    let tailles: Vec<usize> = branche.blocs.iter().map(|b| b.mentions.len()).collect();
    let fonds_utilises: Vec<_> = branche.blocs.iter().map(|b| b.fond).collect();
    let mut ote = None;
    for (i, Bloc { fond, mentions }) in branche.blocs.iter_mut().enumerate() {
        let interdits: Vec<_> = fonds_utilises
            .iter()
            .enumerate()
            .filter_map(|(j, &f)| (j != i).then_some(f))
            .collect();
        ui.push_id(("couleur", rang, i), |ui| {
            if couleurs(
                ui,
                formulaire,
                fond,
                &interdits,
                i == 0,
                nombre_de_blocs > 1,
            ) {
                ote = Some(i);
            }
        });
        villes(ui, formulaire, (rang, i), mentions);
        if i + 1 < nombre_de_blocs {
            ajout_de_ville(ui, formulaire, (rang, i), tailles[i]);
        }
    }
    if let Some(i) = ote {
        branche.blocs.remove(i);
        formulaire.a_valider = true;
    }
    ui.horizontal(|ui| {
        let dernier = nombre_de_blocs - 1;
        ajout_de_ville(ui, formulaire, (rang, dernier), tailles[dernier]);
        let ajout = Ajout::Couleur { partie: rang };
        let refus = couleurs_au_plus(nombre_de_blocs);
        formulaire.bouton_d_ajout(ui, "+ Autre couleur", ajout, refus);
    });
}

fn ajout_de_ville(
    ui: &mut Ui,
    formulaire: &mut Formulaire,
    (partie, bloc): (usize, usize),
    villes: usize,
) {
    let ajout = Ajout::Destination { partie, bloc };
    let refus = villes_au_plus(&PanneauCompose::carrefour(), villes);
    formulaire.bouton_d_ajout(ui, "+ Ville", ajout, refus);
}

pub(super) fn registre(
    ui: &mut Ui,
    formulaire: &mut Formulaire,
    saisie: &mut PanneauCompose,
    rang: usize,
) {
    let PanneauCompose::Presignalisation { registres, .. } = saisie else {
        return;
    };
    let Registre {
        fond,
        fleche,
        mentions,
    } = &mut registres[rang];
    ui.label("Direction");
    fleches(ui, formulaire, fleche);
    couleurs(ui, formulaire, fond, &[], true, false);
    villes(ui, formulaire, (rang, 0), mentions);
    ajout_de_ville(ui, formulaire, (rang, 0), mentions.len());
}
