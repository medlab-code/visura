// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Mesure de largeur dans la boîte d'informations (`boite_infos`) : valeur, distances de la droite, source de la pose,
//! commandes, liste des largeurs. La consigne est dans la barre en haut de la photo.

use eframe::egui::{Align, Button, Label, Layout, RichText, Ui};
use interface::theme::{self, COULEUR_VIGILANCE, nombre, nombre_signe};

use crate::mesure_carte::INFOBULLE_INCERTITUDE;
use crate::mesure_hauteur::Mesures;
use crate::mesure_largeur::{Bilan, ROTATION_NEGLIGEABLE};
use crate::vue_dessus::{texte_hauteur_de_la_photo, texte_inclinaison};

/// Message en haut de la photo : le calage en cours, sinon ce qu'il reste à faire.
pub fn consigne(mesures: &Mesures) -> &'static str {
    if mesures.calage_en_cours() {
        return "Calage de la photo en cours…";
    }
    if mesures.largeur_courante().is_some() {
        "Réglez les bords par leurs poignées rouges, glissez la droite pour l'avancer (Maj + glisser : la tourner), \
         ou commencez une nouvelle largeur"
    } else {
        "Glissez les poignées rouges sur les bords de la route"
    }
}

/// Distances de la droite à la photo, une ligne chacune.
fn lignes_du_bilan(bilan: &Bilan) -> Vec<String> {
    let [gauche, droit] = bilan.bords;
    let mut lignes = vec![
        format!(
            "Bords à {} m et {} m de l'axe du véhicule (positif à droite)",
            nombre_signe(gauche, 2),
            nombre_signe(droit, 2)
        ),
        format!(
            "Droite à {} m devant la photo, le long de la route",
            nombre(bilan.distance, 1)
        ),
    ];
    if bilan.rotation.abs() >= ROTATION_NEGLIGEABLE {
        let sens = if bilan.rotation > 0.0 {
            "gauche"
        } else {
            "droite"
        };
        lignes.push(format!(
            "Droite tournée de {}° vers la {sens} par rapport à la perpendiculaire à la route",
            nombre(bilan.rotation.abs(), 1)
        ));
    }
    lignes
}

/// Valeur, distances, source de la pose, alerte et commandes de la largeur : l'onglet « Informations » de la boîte ;
/// la visionneuse les montre dans un panneau flottant quand la colonne de la carte est masquée.
pub fn commandes_et_bilan(ui: &mut Ui, mesures: &mut Mesures) {
    ui.spacing_mut().item_spacing.y = 4.0;
    if !mesures.largeur_active() {
        ui.add(
            Label::new(
                RichText::new("Mesure arrêtée : les largeurs faites restent affichées").strong(),
            )
            .wrap(),
        );
    }
    valeur(ui, mesures);
    if let Some(bilan) = mesures.bilan() {
        for ligne in lignes_du_bilan(&bilan) {
            ui.add(Label::new(RichText::new(ligne).small()).wrap());
        }
    }
    if let Some(description) = mesures.description() {
        let petit = |texte: String| Label::new(RichText::new(texte).small().weak()).wrap();
        ui.add(petit(format!(
            "Hauteur de la caméra : {}",
            texte_hauteur_de_la_photo(description.pose, description.fiche)
        )));
        ui.add(petit(format!(
            "Inclinaison : {}",
            texte_inclinaison(description.pose)
        )));
        if !description.calee {
            theme::alerte(
                ui,
                COULEUR_VIGILANCE,
                "Photo non calée : l'inclinaison n'a été lue ni sur la route, ni sur les verticales, ni sur les raccords. \
                 La largeur est peu sûre.",
            );
        }
    }
    commandes(ui, mesures);
}

/// « 6,42 m ± 0,38 m », ou ce qu'il faut faire pour l'obtenir.
fn valeur(ui: &mut Ui, mesures: &Mesures) {
    match mesures.largeur_courante() {
        Some(largeur) => {
            ui.add(Label::new(
                RichText::new(largeur.resume()).strong().size(18.0),
            ))
            .on_hover_text(INFOBULLE_INCERTITUDE);
        }
        None => {
            ui.add(
                Label::new(
                    RichText::new("Pas encore de largeur : déplacez un bord pour la commencer")
                        .weak(),
                )
                .wrap(),
            );
        }
    }
}

/// « Nouvelle largeur » et « Remettre perpendiculaire ».
fn commandes(ui: &mut Ui, mesures: &mut Mesures) {
    ui.horizontal_wrapped(|ui| {
        let a_garder = mesures.largeur_courante().is_some();
        if ui
            .add_enabled(a_garder, Button::new("Nouvelle largeur"))
            .on_hover_text("Garde cette largeur et propose une nouvelle droite devant la photo")
            .on_disabled_hover_text("Déplacez d'abord un bord : la largeur en cours est vide")
            .clicked()
        {
            mesures.nouvelle_largeur();
        }
        let tournee = mesures
            .rotation_de_la_droite()
            .is_some_and(|rotation| rotation.abs() >= ROTATION_NEGLIGEABLE);
        if ui
            .add_enabled(tournee, Button::new("Remettre perpendiculaire"))
            .on_hover_text(
                "Remet la droite perpendiculaire à la route (double clic sur la droite : de même)",
            )
            .on_disabled_hover_text("La droite est déjà perpendiculaire à la route")
            .clicked()
        {
            mesures.remettre_perpendiculaire();
        }
    });
}

/// Une ligne par largeur : nom, résultat (avec l'infobulle de l'incertitude), « × ». Retourne la photo à ouvrir après un
/// clic sur le nom.
pub fn liste(ui: &mut Ui, mesures: &mut Mesures) -> Option<String> {
    let (mut a_ouvrir, mut a_supprimer) = (None, None);
    let courante = mesures.indice_largeur_courante();
    for (indice, largeur) in mesures.largeurs().iter().enumerate() {
        ui.horizontal(|ui| {
            let nom = RichText::new(&largeur.nom);
            if ui
                .add(Button::selectable(courante == Some(indice), nom))
                .on_hover_text("Rendre cette largeur courante et ouvrir sa photo")
                .clicked()
            {
                a_ouvrir = Some(indice);
            }
            ui.add(Label::new(largeur.resume()).wrap())
                .on_hover_text(INFOBULLE_INCERTITUDE);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .small_button("×")
                    .on_hover_text("Supprimer cette largeur")
                    .clicked()
                {
                    a_supprimer = Some(indice);
                }
            });
        });
    }
    if let Some(indice) = a_supprimer {
        mesures.supprimer_largeur(indice);
        return None;
    }
    let indice = a_ouvrir?;
    mesures.choisir_largeur(indice);
    mesures.largeur_courante().map(|l| l.fiche.id.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_consigne_dit_d_attendre_le_calage() {
        let mesures = Mesures::default();
        assert_eq!(consigne(&mesures), "Calage de la photo en cours…");
    }

    #[test]
    fn le_bilan_dit_les_distances_et_la_rotation_si_elle_compte() {
        let mut bilan = Bilan {
            bords: [-3.333, 1.667],
            distance: 5.0,
            rotation: 0.0,
        };
        let lignes = lignes_du_bilan(&bilan);
        assert_eq!(lignes.len(), 2);
        assert_eq!(
            lignes[0],
            "Bords à −3,33 m et +1,67 m de l'axe du véhicule (positif à droite)"
        );
        assert_eq!(
            lignes[1],
            "Droite à 5,0 m devant la photo, le long de la route"
        );
        bilan.rotation = -12.34;
        let lignes = lignes_du_bilan(&bilan);
        assert_eq!(lignes.len(), 3);
        assert_eq!(
            lignes[2],
            "Droite tournée de 12,3° vers la droite par rapport à la perpendiculaire à la route"
        );
        bilan.rotation = 3.0;
        assert!(lignes_du_bilan(&bilan)[2].contains("vers la gauche"));
    }
}
