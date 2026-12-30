// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Cartes d'une lame D21 et d'un panneau D29.

use coeur::simulation::direction::{Hameau, Lame, Mention, MentionHameau, PanneauCompose, Sens};
use eframe::egui::Ui;

use super::commandes::{bascule, couleurs};
use super::formulaire::{Ajout, Formulaire};
use super::parties::villes_au_plus;

const SENS: [(Sens, &str); 2] = [(Sens::Gauche, "← Gauche"), (Sens::Droite, "Droite →")];

pub(super) fn lame(
    ui: &mut Ui,
    formulaire: &mut Formulaire,
    saisie: &mut PanneauCompose,
    rang: usize,
) {
    let PanneauCompose::Fleches { sens, lames, .. } = saisie else {
        return;
    };
    ui.label("Direction (toutes les lames)");
    bascule(ui, formulaire, sens, SENS);
    let Lame { fond, mentions } = &mut lames[rang];
    couleurs(ui, formulaire, fond, &[], true, false);
    let seule = mentions.len() == 1;
    let mut otee = None;
    for (i, mention) in mentions.iter_mut().enumerate() {
        let Mention {
            texte,
            italique,
            distance,
        } = mention;
        if formulaire.destination(ui, (rang, i), texte, Some(distance), seule) {
            otee = Some(i);
        }
        formulaire.italique(ui, (rang, i), italique);
    }
    if let Some(i) = otee {
        mentions.remove(i);
    }
    let villes = mentions.len();
    let ajout = Ajout::Destination {
        partie: rang,
        bloc: 0,
    };
    let refus = villes_au_plus(saisie, villes);
    formulaire.bouton_d_ajout(ui, "+ Ville", ajout, refus);
}

pub(super) fn hameau(
    ui: &mut Ui,
    formulaire: &mut Formulaire,
    saisie: &mut PanneauCompose,
    rang: usize,
) {
    let PanneauCompose::Hameaux { panneaux, .. } = saisie else {
        return;
    };
    let Hameau { sens, mentions } = &mut panneaux[rang];
    ui.label("Direction");
    bascule(ui, formulaire, sens, SENS);
    let seule = mentions.len() == 1;
    let mut otee = None;
    for (i, mention) in mentions.iter_mut().enumerate() {
        let MentionHameau { texte, distance } = mention;
        if formulaire.destination(ui, (rang, i), texte, Some(distance), seule) {
            otee = Some(i);
        }
    }
    if let Some(i) = otee {
        mentions.remove(i);
    }
    let villes = mentions.len();
    let ajout = Ajout::Destination {
        partie: rang,
        bloc: 0,
    };
    let refus = villes_au_plus(saisie, villes);
    formulaire.bouton_d_ajout(ui, "+ Ville", ajout, refus);
}
