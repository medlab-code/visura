// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Menu de la carte : thème, filaire Panoramax, cadastre et vidage du cache.

use eframe::egui::{Button, Popup, PopupCloseBehavior, Ui, vec2};
use interface::theme;

use crate::barre_outils_carte::bouton_de_barre;
use crate::fiche::{interrupteur, intertitre};
use crate::icones::Icone;

const LARGEUR: f32 = 280.0;

/// Ce que le menu règle.
pub struct Reglages<'a> {
    pub filaire: &'a mut bool,
    pub cadastre: &'a mut bool,
    /// Numéro de la parcelle visée dans la visionneuse.
    pub parcelle: &'a mut bool,
    /// Aucun vidage du cache n'est en cours.
    pub cache_libre: bool,
}

/// Bouton et menu ; vrai si « Vider le cache » vient d'être cliqué. Le menu reste ouvert pour régler plusieurs options.
pub fn afficher(ui: &mut Ui, reglages: Reglages) -> bool {
    let bouton = bouton_de_barre(ui, Icone::Menu, None, false, "Menu");
    Popup::menu(&bouton)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| contenu(ui, reglages))
        .is_some_and(|menu| menu.inner)
}

/// Contenu du menu ; vrai si « Vider le cache » vient d'être cliqué.
pub fn contenu(ui: &mut Ui, reglages: Reglages) -> bool {
    ui.set_width(LARGEUR);
    theme::choix_jour_nuit(ui);
    intertitre(ui, "Sur la carte");
    ui.add(interrupteur(LARGEUR, reglages.filaire, "Filaire Panoramax"))
        .on_hover_text("Afficher ou masquer les lignes orange des photos Panoramax sur la carte");
    ui.add(interrupteur(LARGEUR, reglages.cadastre, "Cadastre"))
        .on_hover_text(
            "Parcelles et, de plus près, bâtiments, bornes et numéros du Parcellaire Express (IGN). \
             Limites indicatives. En vert, la parcelle regardée par la photo, à 50 m au plus ; en jaune, \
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
    ui.separator();
    let taille = vec2(LARGEUR, ui.spacing().interact_size.y);
    let clic = ui
        .add_enabled_ui(reglages.cache_libre, |ui| {
            ui.add_sized(taille, Button::new("Vider le cache"))
        })
        .inner
        .on_hover_text("Supprimer les tuiles et données IGN mises en cache")
        .on_disabled_hover_text("Vidage du cache en cours")
        .clicked();
    if clic {
        ui.close();
    }
    clic
}
