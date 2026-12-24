// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Menu de la carte : thème, filaire Panoramax et cadastre.

use eframe::egui::{Popup, PopupCloseBehavior, Ui};
use interface::theme;

use crate::boite::fiche::{interrupteur, intertitre};
use crate::carte::barre_outils_carte::bouton_de_barre;
use crate::icones::Icone;

const LARGEUR: f32 = 280.0;

/// Ce que le menu règle.
pub struct Reglages<'a> {
    pub filaire: &'a mut bool,
    pub cadastre: &'a mut bool,
    /// Numéro de la parcelle visée dans la visionneuse.
    pub parcelle: &'a mut bool,
}

/// Bouton et menu, qui reste ouvert pour régler plusieurs options.
pub fn afficher(ui: &mut Ui, reglages: Reglages) {
    let bouton = bouton_de_barre(ui, Icone::Menu, None, false, "Menu");
    Popup::menu(&bouton)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| contenu(ui, reglages));
}

pub fn contenu(ui: &mut Ui, reglages: Reglages) {
    ui.set_width(LARGEUR);
    theme::choix_jour_nuit(ui);
    intertitre(ui, "Sur la carte");
    ui.add(interrupteur(LARGEUR, reglages.filaire, "Filaire Panoramax"))
        .on_hover_text("Afficher ou masquer les lignes orange des photos Panoramax sur la carte");
    ui.add(interrupteur(LARGEUR, reglages.cadastre, "Cadastre"))
        .on_hover_text(
            "Sections cadastrales, puis de plus près parcelles, bâtiments, bornes et numéros du Parcellaire \
             Express (IGN). Limites indicatives. En vert, la parcelle regardée par la photo, à 50 m au plus ; en jaune, \
             celle où se tient la caméra.",
        );
    intertitre(ui, "Dans la photo");
    ui.add_enabled(
        *reglages.cadastre,
        interrupteur(LARGEUR, reglages.parcelle, "Parcelle visée"),
    )
    .on_hover_text(
        "Section et numéro de la parcelle regardée, à 1,50 m du sol dans la photo, et croix au centre de la vue",
    )
    .on_disabled_hover_text("Affichez d'abord le cadastre sur la carte");
}
