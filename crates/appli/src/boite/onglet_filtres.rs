// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Onglet « Filtres » de la boîte d'informations.

use eframe::egui::{Align, Button, ComboBox, Label, Layout, RichText, TextEdit, Ui};
use geo::departements::{DEPARTEMENTS, Departement};
use interface::theme;
use services::panoramax::SITE_IGN;

use crate::boite::boite_infos::{ReponseBoite, texte_grise};
use crate::boite::fiche::{
    ESPACE_FICHES, bouton_de_champ, fiche, gras, intertitre, largeur_de_champ, reglage,
};
use crate::boite::onglet_photo::{identifiant_photo, texte_du_presse_papiers};
use crate::filtres::{FiltrePhotos, Filtres, TypePhoto, valider_date};
use crate::icones::Icone;

/// Place d'un bouton à droite d'un champ.
const PLACE_BOUTON: f32 = 80.0;

/// Hauteur d'une liste déroulante au plus, si la fenêtre le permet : celle des départements est longue.
const HAUTEUR_LISTE: f32 = 420.0;

/// Avertissement quand les photos ne sont pas réduites à celles du conseil départemental.
const AUTRE_PRODUCTEUR: &str =
    "Mesures peu fiables hors des photos RTK du conseil départemental, que demandent les calculs.";
/// Avertissement hors Côte-d'Or quand aucun producteur de référence n'est filtré.
const AUTRE_DEPARTEMENT: &str =
    "Mesures peu fiables hors des photos à 360° géolocalisées RTK issues d'un véhicule calibré.";
const INSTANCE: &str = "Par défaut : l'IGN, qui sert les photos du conseil départemental, plus vite que le méta-catalogue";
const PORTEE: &str =
    "Valent pour les lignes orange de la carte et pour les photos ouvertes d'un clic sur elle";

/// Onglet « Filtres » : instance Panoramax, critères sur les photos et filtre par séquence.
pub fn onglet_filtres(
    ui: &mut Ui,
    filtres: &mut Filtres,
    date_saisie: &mut String,
    sequence_saisie: &mut String,
) -> ReponseBoite {
    ui.spacing_mut().item_spacing.y = ESPACE_FICHES;
    let mut reponse = ReponseBoite::default();
    if resume_des_filtres(ui, filtres) {
        reponse.departement_modifie = filtres.departement != Departement::cote_dor();
        filtres.reinitialiser();
        date_saisie.clear();
        sequence_saisie.clear();
        reponse.instance_modifiee = true;
        reponse.filtres_modifies = true;
    }
    intertitre(ui, "Territoire");
    fiche(ui, |ui| {
        reponse.departement_modifie |= choix_du_departement(ui, filtres);
        case_des_metropoles(ui, filtres);
    });
    intertitre(ui, "Source");
    fiche(ui, |ui| {
        reponse.instance_modifiee |= choix_de_l_instance(ui, filtres);
    });
    intertitre(ui, "Photos");
    fiche(ui, |ui| {
        reponse.filtres_modifies |= criteres_des_photos(ui, filtres, date_saisie);
        filtre_par_sequence(ui, filtres, sequence_saisie, &mut reponse);
    });
    if let Some(alerte) = avertissement_producteur(filtres) {
        let couleur = theme::texte_colore(ui, theme::COULEUR_VIGILANCE);
        theme::alerte(ui, couleur, alerte);
    }
    reponse
}

/// Message de vigilance si les photos ne sont pas restreintes au producteur par défaut.
fn avertissement_producteur(filtres: &Filtres) -> Option<&'static str> {
    if filtres.est_le_producteur_par_defaut() {
        None
    } else if filtres.departement == Departement::cote_dor() {
        Some(AUTRE_PRODUCTEUR)
    } else {
        Some(AUTRE_DEPARTEMENT)
    }
}

fn note(ui: &mut Ui, texte: &str) {
    ui.add(Label::new(RichText::new(texte).small().weak()).wrap());
}

/// Critères des photos, précédés du département s'il n'est pas celui par défaut.
fn resume(filtres: &Filtres) -> String {
    if filtres.departement == Departement::cote_dor() {
        return filtres.criteres.resume();
    }
    let departement = format!("département « {} »", filtres.departement.nom);
    if filtres.criteres.est_actif() {
        format!("{departement}, {}", filtres.criteres.resume())
    } else {
        departement
    }
}

/// Critères en vigueur ; vrai si « Réinitialiser » est cliqué.
fn resume_des_filtres(ui: &mut Ui, filtres: &Filtres) -> bool {
    fiche(ui, |ui| {
        let clic = ui.horizontal(|ui| {
            Icone::Filtres.afficher(ui, ui.visuals().weak_text_color());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let clic = ui.add_enabled(!filtres.est_par_defaut(), Button::new("Réinitialiser"))
                    .on_hover_text(
                        "Rétablir les filtres par défaut (département de la Côte-d'Or, IGN, Conseil départemental de la \
                         Côte-d'Or)",
                    )
                    .on_disabled_hover_text("Ce sont les filtres par défaut")
                    .clicked();
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(Label::new(gras("Filtres appliqués")).truncate())
                        .on_hover_text(PORTEE);
                });
                clic
            })
            .inner
        });
        note(ui, &resume(filtres));
        clic.inner
    })
}

/// Liste déroulante sur toute la place restante.
fn liste_deroulante(ui: &mut Ui, id: &str, choisi: &str, choix: impl FnOnce(&mut Ui)) {
    ComboBox::from_id_salt(id)
        .width(ui.available_width())
        .truncate()
        .height(HAUTEUR_LISTE)
        .selected_text(choisi)
        .show_ui(ui, choix);
}

fn libelle_du_departement(departement: &Departement) -> String {
    format!("{} – {}", departement.code, departement.nom)
}

/// Choix du département ; vrai s'il a changé.
fn choix_du_departement(ui: &mut Ui, filtres: &mut Filtres) -> bool {
    let mut choisi = filtres.departement;
    reglage(ui, "Département", |ui| {
        liste_deroulante(
            ui,
            "filtre_departement",
            &libelle_du_departement(choisi),
            |ui| {
                for departement in &DEPARTEMENTS {
                    let libelle = libelle_du_departement(departement);
                    ui.selectable_value(&mut choisi, departement, libelle);
                }
            },
        );
    });
    let modifie = choisi != filtres.departement;
    if modifie {
        filtres.choisir_departement(choisi);
    }
    modifie
}

/// Noms des métropoles du département, ou `None` s'il n'en a pas.
fn noms_des_metropoles(departement: &Departement) -> Option<String> {
    let noms: Vec<&str> = departement.metropoles().map(|m| m.nom).collect();
    (!noms.is_empty()).then(|| noms.join(", "))
}

fn case_des_metropoles(ui: &mut Ui, filtres: &mut Filtres) {
    let noms = noms_des_metropoles(filtres.departement);
    let case = ui.add_enabled_ui(noms.is_some(), |ui| {
        ui.checkbox(&mut filtres.masquer_metropoles, "Masquer les métropoles")
    });
    if let Some(noms) = noms {
        case.inner
            .on_hover_text(format!("Voile léger sur : {noms}"));
    } else {
        case.inner
            .on_disabled_hover_text("Ce département n'a pas de métropole");
    }
}

/// Choix de l'instance ; vrai si elle a changé.
fn choix_de_l_instance(ui: &mut Ui, filtres: &mut Filtres) -> bool {
    let instance_avant = filtres.instance.clone();
    let choisie = filtres.nom_instance_courante().to_owned();
    reglage(ui, "Instance", |ui| {
        liste_deroulante(ui, "filtre_instance", &choisie, |ui| {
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
    })
    .response
    .on_hover_text(INSTANCE);
    filtres.instance != instance_avant
}

/// Réglages des critères ; vrai si l'un a changé.
fn criteres_des_photos(ui: &mut Ui, filtres: &mut Filtres, date_saisie: &mut String) -> bool {
    let producteur = reglage(ui, "Producteur", |ui| choix_du_producteur(ui, filtres)).inner;
    let criteres = &mut filtres.criteres;
    let precision = reglage(ui, "Précision GPS", |ui| {
        choix_de_la_precision(ui, criteres)
    })
    .inner;
    let type_photo = reglage(ui, "Type", |ui| choix_du_type(ui, criteres)).inner;
    let date = reglage(ui, "Depuis le", |ui| {
        choix_de_la_date(ui, criteres, date_saisie)
    })
    .inner;
    producteur || precision || type_photo || date
}

fn choix_du_producteur(ui: &mut Ui, filtres: &mut Filtres) -> bool {
    let producteur_avant = filtres.criteres.producteur.clone();
    let nom_producteur = filtres
        .criteres
        .producteur
        .as_ref()
        .map_or("Tous", |p| p.nom.as_str())
        .to_owned();
    liste_deroulante(ui, "filtre_producteur", &nom_producteur, |ui| {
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
    liste_deroulante(ui, "filtre_gps", nom_gps, |ui| {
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
    liste_deroulante(ui, "filtre_type", nom_type, |ui| {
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
    let edit = TextEdit::singleline(date_saisie)
        .desired_width(largeur_de_champ(ui, PLACE_BOUTON))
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
        .add_enabled(peut_effacer, bouton_de_champ(ui, "Effacer", PLACE_BOUTON))
        .clicked()
    {
        date_saisie.clear();
        if criteres.depuis.is_some() {
            criteres.depuis = None;
            modifie = true;
        }
    }
    if !date_saisie.trim().is_empty() && valider_date(date_saisie).is_none() {
        ui.label(
            RichText::new("Format : JJ/MM/AAAA")
                .small()
                .color(theme::COULEUR_DANGER),
        );
    }
    modifie
}

/// Une seule séquence sur la carte : saisie de son identifiant, application et retrait.
fn filtre_par_sequence(
    ui: &mut Ui,
    filtres: &Filtres,
    sequence_saisie: &mut String,
    reponse: &mut ReponseBoite,
) {
    reglage(ui, "Séquence", |ui| {
        let identifiant = identifiant_photo(sequence_saisie);
        let champ = TextEdit::singleline(sequence_saisie)
            .desired_width(largeur_de_champ(ui, 2.0 * PLACE_BOUTON))
            .hint_text("Identifiant ou lien")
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
        let entree = champ.lost_focus() && ui.input(|i| i.key_pressed(eframe::egui::Key::Enter));
        let peut_appliquer = identifiant.is_some() && !filtres.resolution_en_cours();
        if (entree && peut_appliquer)
            || ui
                .add_enabled(peut_appliquer, bouton_de_champ(ui, "Afficher", PLACE_BOUTON))
                .on_hover_text("Afficher cette séquence seule sur la carte")
                .on_disabled_hover_text(
                    "Collez l'identifiant (UUID) d'une séquence ou d'une photo, ou un lien Panoramax",
                )
                .clicked()
        {
            reponse.appliquer_sequence = identifiant;
        }
        if ui
            .add_enabled(
                filtres.criteres.sequence.is_some(),
                bouton_de_champ(ui, "Retirer", PLACE_BOUTON),
            )
            .on_hover_text(
                "Retirer le filtre par séquence : tout le filaire est de nouveau affiché",
            )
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn les_metropoles_du_departement_sont_nommees() {
        let de = |code| noms_des_metropoles(Departement::trouver(code).expect("département"));
        assert_eq!(de("21").as_deref(), Some("Dijon Métropole"));
        assert_eq!(de("39"), None);
    }

    #[test]
    fn le_resume_nomme_un_autre_departement() {
        let mut filtres = Filtres::par_defaut();
        assert!(!resume(&filtres).contains("département «"));
        filtres.choisir_departement(Departement::trouver("26").expect("Drôme"));
        assert_eq!(resume(&filtres), "département « Drôme »");
        filtres.criteres.type_photo = Some(TypePhoto::Panoramique);
        assert_eq!(resume(&filtres), "département « Drôme », 360°");
    }

    #[test]
    fn l_avertissement_producteur_s_adapte_au_departement() {
        let mut filtres = Filtres::par_defaut();
        assert_eq!(avertissement_producteur(&filtres), None);

        filtres.criteres.producteur = None;
        assert_eq!(avertissement_producteur(&filtres), Some(AUTRE_PRODUCTEUR));

        filtres.choisir_departement(Departement::trouver("26").expect("Drôme"));
        let hors = avertissement_producteur(&filtres);
        assert_eq!(hors, Some(AUTRE_DEPARTEMENT));
        assert!(!hors.unwrap().contains("conseil départemental"));
    }
}
