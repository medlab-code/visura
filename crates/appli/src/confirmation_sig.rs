// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Confirmation des actions qui perdent du travail sur la couche SIG (suppression, retrait, remplacement).

use eframe::egui::{Button, Context, Id, Modal, RichText};
use interface::theme;

use crate::sig::{ActionSensible, SessionSig};

const LARGEUR: f32 = 380.0;

/// Demande la confirmation de l'action en attente ; la rend une fois confirmée. Échap ou un clic à côté la refusent.
pub fn afficher(contexte: &Context, sig: &mut SessionSig) -> Option<ActionSensible> {
    let action = sig.a_confirmer()?;
    let (question, bouton) = match action {
        ActionSensible::Supprimer(index) => {
            let objets = &sig.couche()?.couche.objets;
            let nom = objets.get(*index).map(|o| o.nom_affichage(*index));
            (
                format!(
                    "L'objet {} sera retiré de la couche. Le fichier ne change qu'à l'enregistrement.",
                    nom.unwrap_or_default()
                ),
                "Supprimer",
            )
        }
        ActionSensible::Retirer => (
            "La couche a des modifications non enregistrées : elles seront perdues.".to_owned(),
            "Retirer",
        ),
        ActionSensible::Importer | ActionSensible::ImporterChemins(_) => (
            "La couche a des modifications non enregistrées : elles seront perdues si une autre la remplace."
                .to_owned(),
            "Remplacer",
        ),
    };
    let fenetre = Modal::new(Id::unique("confirmation_sig")).show(contexte, |ui| {
        ui.set_width(LARGEUR);
        ui.label(question);
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            let annule = ui.button("Annuler").clicked();
            let confirme = ui
                .add(Button::new(
                    RichText::new(bouton).color(theme::COULEUR_DANGER),
                ))
                .clicked();
            (annule, confirme)
        })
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
