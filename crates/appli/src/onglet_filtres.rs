// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Onglet « Filtres » de la boîte d'informations.

use eframe::egui::{Align, Button, ComboBox, Grid, Label, Layout, RichText, TextEdit, Ui};
use interface::theme;
use services::panoramax::SITE_IGN;

use crate::boite_infos::{ReponseBoite, identifiant_photo, texte_du_presse_papiers, texte_grise};
use crate::filtres::{FiltrePhotos, Filtres, TypePhoto, valider_date};

/// Onglet « Filtres » : instance Panoramax, critères sur les photos et filtre par séquence.
pub fn onglet_filtres(
    ui: &mut Ui,
    filtres: &mut Filtres,
    date_saisie: &mut String,
    sequence_saisie: &mut String,
) -> ReponseBoite {
    let mut reponse = ReponseBoite::default();
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(RichText::new("Filtres appliqués").strong());
            ui.add(Label::new(RichText::new(filtres.criteres.resume()).weak()).wrap());
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .add_enabled(!filtres.est_par_defaut(), Button::new("Réinitialiser"))
                .on_hover_text(
                    "Rétablir les filtres par défaut (IGN, Conseil départemental de la Côte-d'Or)",
                )
                .clicked()
            {
                filtres.reinitialiser();
                date_saisie.clear();
                sequence_saisie.clear();
                reponse.instance_modifiee = true;
                reponse.filtres_modifies = true;
            }
        });
    });

    ui.add_space(4.0);
    reponse.instance_modifiee |= choix_de_l_instance(ui, filtres);
    texte_grise(
        ui,
        "Par défaut : l'IGN, qui sert les photos du conseil départemental (plus rapide que le méta-catalogue).",
    );

    ui.separator();
    ui.label(RichText::new("Photos").strong());
    reponse.filtres_modifies |= criteres_des_photos(ui, filtres, date_saisie);
    ui.add_space(4.0);
    filtre_par_sequence(ui, filtres, sequence_saisie, &mut reponse);
    ui.separator();
    texte_grise(
        ui,
        "S'applique au filaire et aux photos ouvertes par un clic sur la carte. Par défaut : photos RTK du conseil départemental de la Côte-d'Or, ce que demandent les calculs (autres producteurs : mesures peu fiables).",
    );
    reponse
}

/// Choix de l'instance ; vrai si elle a changé.
fn choix_de_l_instance(ui: &mut Ui, filtres: &mut Filtres) -> bool {
    let instance_avant = filtres.instance.clone();
    ui.horizontal(|ui| {
        ui.label("Instance Panoramax");
        ComboBox::from_id_salt("filtre_instance")
            .selected_text(filtres.nom_instance_courante())
            .show_ui(ui, |ui| {
                ui.selectable_value(
                    &mut filtres.instance,
                    None,
                    "Toutes les instances (méta-catalogue)",
                );
                if filtres.instances_connues.is_empty() {
                    ui.selectable_value(
                        &mut filtres.instance,
                        Some(SITE_IGN.to_owned()),
                        "IGN (panoramax.ign.fr)",
                    );
                    if let Some(url) = instance_avant.as_ref().filter(|u| u.as_str() != SITE_IGN) {
                        ui.selectable_value(&mut filtres.instance, Some(url.clone()), url);
                    }
                } else {
                    for instance in &filtres.instances_connues {
                        ui.selectable_value(
                            &mut filtres.instance,
                            Some(instance.url.clone()),
                            &instance.nom,
                        );
                    }
                }
            });
    });
    filtres.instance != instance_avant
}

/// Grille des critères ; vrai si l'un a changé.
fn criteres_des_photos(ui: &mut Ui, filtres: &mut Filtres, date_saisie: &mut String) -> bool {
    let mut modifie = false;
    Grid::new("grille_filtres").num_columns(2).show(ui, |ui| {
        ui.label("Producteur");
        modifie |= choix_du_producteur(ui, filtres);
        ui.end_row();
        ui.label("Précision GPS");
        modifie |= choix_de_la_precision(ui, &mut filtres.criteres);
        ui.end_row();
        ui.label("Type");
        modifie |= choix_du_type(ui, &mut filtres.criteres);
        ui.end_row();
        ui.label("Depuis le");
        modifie |= choix_de_la_date(ui, &mut filtres.criteres, date_saisie);
        ui.end_row();
    });
    modifie
}

fn choix_du_producteur(ui: &mut Ui, filtres: &mut Filtres) -> bool {
    let producteur_avant = filtres.criteres.producteur.clone();
    let nom_producteur = filtres
        .criteres
        .producteur
        .as_ref()
        .map_or("Tous", |p| p.nom.as_str());
    ComboBox::from_id_salt("filtre_producteur")
        .selected_text(nom_producteur)
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut filtres.criteres.producteur, None, "Tous");
            for producteur in &filtres.producteurs_connus {
                ui.selectable_value(
                    &mut filtres.criteres.producteur,
                    Some(producteur.clone()),
                    &producteur.nom,
                );
            }
        });
    filtres.criteres.producteur != producteur_avant
}

fn choix_de_la_precision(ui: &mut Ui, criteres: &mut FiltrePhotos) -> bool {
    let gps_avant = criteres.precision_gps_max;
    let nom_gps = match criteres.precision_gps_max {
        None => "Toute précision GPS",
        Some(v) if (v - 2.0).abs() < 1e-6 => "GPS ≤ 2 m (relevé)",
        Some(v) if (v - 4.0).abs() < 1e-6 => "GPS ≤ 4 m",
        Some(_) => "Personnalisée",
    };
    ComboBox::from_id_salt("filtre_gps")
        .selected_text(nom_gps)
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut criteres.precision_gps_max, None, "Toute précision GPS");
            ui.selectable_value(
                &mut criteres.precision_gps_max,
                Some(2.0),
                "GPS ≤ 2 m (relevé)",
            );
            ui.selectable_value(&mut criteres.precision_gps_max, Some(4.0), "GPS ≤ 4 m");
        });
    criteres.precision_gps_max != gps_avant
}

fn choix_du_type(ui: &mut Ui, criteres: &mut FiltrePhotos) -> bool {
    let type_avant = criteres.type_photo;
    let nom_type = criteres.type_photo.map_or("Tous types", TypePhoto::libelle);
    ComboBox::from_id_salt("filtre_type")
        .selected_text(nom_type)
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut criteres.type_photo, None, "Tous types");
            ui.selectable_value(
                &mut criteres.type_photo,
                Some(TypePhoto::Panoramique),
                TypePhoto::Panoramique.libelle(),
            );
            ui.selectable_value(
                &mut criteres.type_photo,
                Some(TypePhoto::Classique),
                TypePhoto::Classique.libelle(),
            );
        });
    criteres.type_photo != type_avant
}

/// Saisie de la date ; vrai si le critère a changé (une date incomplète le laisse tel quel).
fn choix_de_la_date(ui: &mut Ui, criteres: &mut FiltrePhotos, date_saisie: &mut String) -> bool {
    let mut modifie = false;
    ui.vertical(|ui| {
        ui.horizontal(|ui| {
            let edit = TextEdit::singleline(date_saisie)
                .desired_width(110.0)
                .hint_text("JJ/MM/AAAA")
                .show(ui)
                .response;
            if edit.changed() {
                if date_saisie.trim().is_empty() {
                    if criteres.depuis.is_some() {
                        criteres.depuis = None;
                        modifie = true;
                    }
                } else if let Some(iso) = valider_date(date_saisie)
                    && criteres.depuis.as_deref() != Some(iso.as_str())
                {
                    criteres.depuis = Some(iso);
                    modifie = true;
                }
            }
            let peut_effacer = !date_saisie.is_empty() || criteres.depuis.is_some();
            if ui
                .add_enabled(peut_effacer, Button::new("Effacer"))
                .clicked()
            {
                date_saisie.clear();
                if criteres.depuis.is_some() {
                    criteres.depuis = None;
                    modifie = true;
                }
            }
        });
        if !date_saisie.trim().is_empty() && valider_date(date_saisie).is_none() {
            ui.label(
                RichText::new("Format : JJ/MM/AAAA")
                    .small()
                    .color(theme::COULEUR_DANGER),
            );
        }
    });
    modifie
}

/// Une seule séquence sur la carte : saisie de son identifiant, application et retrait.
fn filtre_par_sequence(
    ui: &mut Ui,
    filtres: &Filtres,
    sequence_saisie: &mut String,
    reponse: &mut ReponseBoite,
) {
    ui.horizontal(|ui| {
        ui.label("Séquence");
        let identifiant = identifiant_photo(sequence_saisie);
        let champ = TextEdit::singleline(sequence_saisie)
            .desired_width(210.0)
            .hint_text("UUID de la séquence ou de la photo")
            .show(ui)
            .response;
        let mut colle = None;
        champ.context_menu(|ui| {
            if ui.button("Coller").clicked() {
                colle = texte_du_presse_papiers();
                ui.close();
            }
        });
        if let Some(texte) = colle {
            *sequence_saisie = texte;
        }
        let entree = champ.lost_focus()
            && ui.input(|i| i.key_pressed(eframe::egui::Key::Enter));
        let peut_appliquer = identifiant.is_some() && !filtres.resolution_en_cours();
        if (entree && peut_appliquer)
            || ui
                .add_enabled(peut_appliquer, Button::new("Afficher"))
                .on_hover_text("Afficher cette séquence seule sur la carte")
                .on_disabled_hover_text(
                    "Collez l'identifiant (UUID) d'une séquence ou d'une photo, ou un lien Panoramax",
                )
                .clicked()
        {
            reponse.appliquer_sequence = identifiant;
        }
        if ui
            .add_enabled(filtres.criteres.sequence.is_some(), Button::new("Retirer"))
            .on_hover_text("Retirer le filtre par séquence : tout le filaire est de nouveau affiché")
            .clicked()
        {
            sequence_saisie.clear();
            reponse.retirer_sequence = true;
        }
    });
    if let Some((message, est_erreur)) = &filtres.message_sequence {
        if *est_erreur {
            ui.add(Label::new(RichText::new(message).color(theme::COULEUR_DANGER)).wrap());
        } else {
            texte_grise(ui, message);
        }
    }
}
