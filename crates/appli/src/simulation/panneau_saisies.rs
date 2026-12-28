// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Réglages des anciennes lignes à effacer et des masques : la liste, l'élément choisi et l'affichage.

use coeur::simulation::effacement::{Copie, DECALAGE_IMPOSE_MAX, Effacement};
use eframe::egui::{Button, Ui};
use interface::theme::nombre;

use crate::boite::fiche::gras;
use crate::simulation::Simulation;
use crate::simulation::panneau::{
    PAS_AU_CENTIMETRE, glissiere_en_metres, points_cliques, vigilance,
};
use crate::simulation::panneau_amenagement::{Demande, affichage, ligne_de_la_liste};

/// Bornes (m) de la largeur effacée : choix de Visura, d'une ligne fine à une large bande.
const LARGEURS_EFFACEES: [f64; 2] = [0.10, 1.50];
/// Décalage (m) proposé quand on décoche « automatique » : choix de Visura, le deuxième candidat.
const DECALAGE_PROPOSE: f64 = 0.85;
const SANS_SOURCE: &str = "Rien à copier ici : réglez la zone copiée";
const RAPPEL_DES_MASQUES: &str =
    "Entourez ce qui passe devant la peinture : voiture, branche, herbe";

pub fn effacements(ui: &mut Ui, simulation: &mut Simulation) {
    ui.label(gras("Lignes à effacer"));
    let saisie = simulation.saisie();
    let choisi = simulation.effacement_choisi();
    boutons(ui, simulation, "Nouvelle ligne", choisi.is_some());
    let mut demande = None;
    for (rang, effacement) in saisie.effacements.iter().enumerate() {
        let nom = format!("Ligne {} : {} points", rang + 1, effacement.points.len());
        let visible = effacement.visible;
        let ligne = ligne_de_la_liste(ui, rang, nom, visible, choisi == Some(rang));
        demande = ligne.or(demande);
    }
    match demande {
        Some(Demande::Choisir(rang)) => simulation.choisir_l_effacement(rang),
        Some(Demande::Basculer(rang)) => simulation.basculer_l_effacement(rang),
        Some(Demande::Supprimer(rang)) => simulation.supprimer_l_effacement(rang),
        None => {}
    }
    if let Some(rang) = simulation.effacement_choisi() {
        reglages(ui, simulation, rang);
    }
    ui.separator();
    affichage(ui, simulation);
}

pub fn masques(ui: &mut Ui, simulation: &mut Simulation) {
    ui.label(gras("Masques"));
    ui.label(RAPPEL_DES_MASQUES);
    let saisie = simulation.saisie();
    let choisi = simulation.masque_choisi();
    boutons(ui, simulation, "Nouveau masque", choisi.is_some());
    let mut demande = None;
    for (rang, masque) in saisie.masques.iter().enumerate() {
        let nom = format!("Masque {} : {} points", rang + 1, masque.points.len());
        let ligne = ligne_de_la_liste(ui, rang, nom, masque.visible, choisi == Some(rang));
        demande = ligne.or(demande);
    }
    match demande {
        Some(Demande::Choisir(rang)) => simulation.choisir_le_masque(rang),
        Some(Demande::Basculer(rang)) => simulation.basculer_le_masque(rang),
        Some(Demande::Supprimer(rang)) => simulation.supprimer_le_masque(rang),
        None => {}
    }
    ui.separator();
    affichage(ui, simulation);
}

/// « Nouvelle ligne » ou « Nouveau masque », et « Retirer le dernier point » de celui qui est choisi.
fn boutons(ui: &mut Ui, simulation: &mut Simulation, nouveau: &str, choisi: bool) {
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(choisi, Button::new(nouveau))
            .on_disabled_hover_text("Le prochain clic dans la photo le commence")
            .clicked()
        {
            simulation.commencer_un_autre();
        }
        let points = !simulation.points_en_cours().is_empty();
        if ui
            .add_enabled(points, Button::new("Retirer le dernier point"))
            .clicked()
        {
            simulation.retirer_le_dernier_point();
        }
    });
}

fn reglages(ui: &mut Ui, simulation: &mut Simulation, rang: usize) {
    let effacement: Effacement = simulation.saisie().effacements[rang].clone();
    let compte = simulation.calcul().and_then(|calcul| calcul.compte(rang));
    let (sans_source, hors, choisi) = compte.map_or((false, 0, None), |compte| {
        let premier = compte.troncons.iter().flatten().next();
        (
            compte.sans_source,
            compte.hors_du_sol,
            premier.map(|station| station.decalage),
        )
    });
    points_cliques(ui, effacement.points.len(), hors);
    let (mut largeur, mut copie) = (effacement.largeur, effacement.copie);
    ui.push_id(("effacement", rang), |ui| {
        ui.label("Largeur effacée");
        let [min, max] = LARGEURS_EFFACEES;
        let aide = format!("Molette : {} m par cran", nombre(PAS_AU_CENTIMETRE, 2));
        glissiere_en_metres(ui, &mut largeur, min..=max, PAS_AU_CENTIMETRE, &aide);
        zone_copiee(ui, &mut copie, choisi);
    });
    if sans_source {
        vigilance(ui, SANS_SOURCE);
    }
    if (largeur, copie) != (effacement.largeur, effacement.copie) {
        simulation.regler_l_effacement(rang, largeur, copie);
    }
}

/// Case « automatique » et, décochée, le décalage imposé ; `choisi` : celui que l'automatisme a pris.
fn zone_copiee(ui: &mut Ui, copie: &mut Copie, choisi: Option<f64>) {
    ui.label("Zone copiée");
    let mut auto = *copie == Copie::Auto;
    if ui.checkbox(&mut auto, "automatique").changed() {
        let depart = choisi.unwrap_or(DECALAGE_PROPOSE);
        *copie = if auto {
            Copie::Auto
        } else {
            Copie::Decalage((depart * 100.0).round() / 100.0)
        };
    }
    if let Copie::Decalage(decalage) = copie {
        let bornes = -DECALAGE_IMPOSE_MAX..=DECALAGE_IMPOSE_MAX;
        let aide = "Décalage de l'enrobé copié ; positif : à droite. Molette : 1 cm par cran";
        ui.push_id("copie", |ui| {
            glissiere_en_metres(ui, decalage, bornes, PAS_AU_CENTIMETRE, aide);
        });
    }
}
