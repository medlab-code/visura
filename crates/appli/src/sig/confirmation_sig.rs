// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Confirmation des actions qui perdent du travail sur la couche SIG (suppression, retrait, remplacement).

use eframe::egui::{Align, Button, Color32, Context, Id, Label, Layout, Modal, RichText, vec2};
use interface::theme;

use crate::boite::fiche::gras;
use crate::sig::{ActionSensible, SessionSig};

const LARGEUR: f32 = 380.0;

/// Demande la confirmation de l'action en attente ; la rend une fois confirmée. Échap ou un clic à côté la refusent.
pub fn afficher(contexte: &Context, sig: &mut SessionSig) -> Option<ActionSensible> {
    let action = sig.a_confirmer()?;
    let (titre, question, bouton) = match action {
        ActionSensible::Supprimer(index) => {
            let objets = &sig.couche()?.couche.objets;
            let nom = objets.get(*index).map(|o| o.nom_affichage(*index));
            (
                "Supprimer cet objet ?",
                format!(
                    "L'objet {} sera retiré de la couche. Le fichier ne change qu'à l'enregistrement.",
                    nom.unwrap_or_default()
                ),
                "Supprimer",
            )
        }
        ActionSensible::Retirer => (
            "Retirer la couche ?",
            "La couche a des modifications non enregistrées : elles seront perdues.".to_owned(),
            "Retirer",
        ),
        ActionSensible::Importer | ActionSensible::ImporterChemins(_) => (
            "Remplacer la couche ?",
            "La couche a des modifications non enregistrées : elles seront perdues si une autre la remplace."
                .to_owned(),
            "Remplacer",
        ),
    };
    let fenetre = Modal::new(Id::unique("confirmation_sig")).show(contexte, |ui| {
        ui.set_width(LARGEUR);
        ui.label(gras(titre));
        ui.add_space(4.0);
        ui.add(Label::new(question).wrap());
        ui.add_space(10.0);
        ui.allocate_ui_with_layout(
            vec2(LARGEUR, ui.spacing().interact_size.y),
            Layout::right_to_left(Align::Center),
            |ui| {
                let texte = RichText::new(bouton).color(Color32::WHITE);
                let confirme = ui
                    .add(Button::new(texte).fill(theme::COULEUR_DANGER))
                    .clicked();
                let annule = ui.button("Annuler").clicked();
                (annule, confirme)
            },
        )
        .inner
    });
    let (annule, confirme) = fenetre.inner;
    if confirme {
        return sig.prendre_a_confirmer();
    }
    if annule || fenetre.should_close() {
        sig.prendre_a_confirmer();
    }
    None
}
