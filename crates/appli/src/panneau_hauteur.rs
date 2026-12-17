// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Bloc de la mesure de hauteur sous la barre de la photo : consigne d'étape, état de la photo, alertes de la
//! triangulation, liste des mesures.

use coeur::precision::texte_etat;
use coeur::triangulation::{
    ANGLE_FAIBLE, ECART_ALERTE, Methode, PRECISION_GPS_ALERTE, PRECISION_GPS_SUPPOSEE,
    Triangulation,
};
use eframe::egui::{
    Align, Button, CornerRadius, Frame, Label, Layout, Margin, RichText, ScrollArea, Ui,
};
use interface::theme::{self, COULEUR_VIGILANCE, nombre};

use crate::mesure_hauteur::{Mesure, Mesures, est_inclinee};
use crate::photo::PhotoOuverte;
use crate::preparation::Preparations;

/// Hauteur maximale de la liste des mesures avant défilement.
const HAUTEUR_LISTE_MAX: f32 = 96.0;

/// Ce qu'il reste à faire pour la mesure courante.
pub fn consigne(mesures: &Mesures) -> &'static str {
    let Some(mesure) = mesures.courante().filter(|m| !m.est_vide()) else {
        return "Cliquez au pied de l'objet";
    };
    match (mesure.saisie.visees.len(), &mesure.calcul.triangulation) {
        (1, _) => "Passez à une autre photo et cliquez au même pied",
        (_, Err(_)) => "Cliquez au même pied depuis une autre photo, plus de côté",
        (_, Ok(_)) if mesure.saisie.sommet.is_none() => "Glissez le curseur rouge jusqu'au sommet",
        _ => {
            "Réglez le sommet ou le pied par leur curseur, glissez la droite pour suivre un objet penché, ou \
             commencez une nouvelle mesure"
        }
    }
}

/// Alertes de la triangulation (`Triangulator.status` de `web-measures`, abrégées).
pub fn alertes(mesure: &Mesure) -> Vec<String> {
    let visees = mesure.saisie.visees.len();
    let t: &Triangulation = match &mesure.calcul.triangulation {
        Ok(t) => t,
        Err(erreur) if visees >= 2 => return vec![erreur.to_string()],
        Err(_) => return Vec::new(),
    };
    let mut alertes = Vec::new();
    if visees > 2 && t.ecart > ECART_ALERTE {
        alertes.push(
            "Une visée s'écarte nettement des autres : autre objet visé ? Revisez-la depuis sa photo, avant le sommet."
                .to_owned(),
        );
    }
    if t.methode == Methode::Plan && t.angle < ANGLE_FAIBLE {
        alertes.push(format!(
            "Croisement faible ({}°) : le point est imprécis en profondeur. Visez depuis une photo prise avant l'objet \
             et une autre après, quand il est sur le côté.",
            nombre(t.angle, 0)
        ));
    }
    if t.gps > PRECISION_GPS_ALERTE {
        alertes.push(format!(
            "GPS imprécis (±{} m) : visez depuis des photos mieux positionnées, ou d'autres séquences.",
            nombre(t.gps, 1)
        ));
    }
    if t.gps_suppose {
        alertes.push(format!(
            "Précision GPS inconnue pour certaines photos : {} m supposés.",
            nombre(PRECISION_GPS_SUPPOSEE, 0)
        ));
    }
    alertes
}

/// État de la photo affichée : inclinaison, lecture en cours, position vérifiée.
pub fn etat_de_la_photo(preparations: &Preparations, photo: &PhotoOuverte) -> String {
    let fiche = &photo.fiche;
    let (inclinaison, manquante) = match preparations.calage().inclinaison(&fiche.id) {
        Some(i) => (format!("inclinaison calée ±{}°", nombre(i.sigma, 1)), false),
        None => ("inclinaison non calée".to_owned(), true),
    };
    let texte = texte_etat(
        preparations.precision(fiche),
        fiche.precision_horizontale,
        &inclinaison,
        manquante,
    );
    if preparations.en_cours(&fiche.id) {
        format!("{texte} · lecture en cours…")
    } else {
        texte
    }
}

/// Affiche le bloc ; retourne la photo à ouvrir si l'utilisateur a cliqué sur une mesure de la liste.
pub fn afficher(
    ui: &mut Ui,
    mesures: &mut Mesures,
    preparations: &mut Preparations,
    photo: &PhotoOuverte,
) -> Option<String> {
    if !mesures.visible() {
        return None;
    }
    let mut a_ouvrir = None;
    let visuels = ui.visuals();
    let fond = visuels.panel_fill.lerp_to_gamma(visuels.text_color(), 0.11);
    Frame::NONE
        .fill(fond)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.0;
            entete(ui, mesures, preparations, &photo.fiche.id);
            ui.add(
                Label::new(
                    RichText::new(etat_de_la_photo(preparations, photo))
                        .small()
                        .weak(),
                )
                .wrap(),
            );
            if let Some(mesure) = mesures.courante() {
                let axe = mesure.axe_qui_compte(&photo.fiche.id);
                if est_inclinee(axe) {
                    ui.add(Label::new(RichText::new(information_inclinaison(axe)).small()).wrap());
                }
                for alerte in alertes(mesure) {
                    theme::alerte(ui, COULEUR_VIGILANCE, &alerte);
                }
            }
            if !mesures.liste().is_empty() {
                ui.separator();
                a_ouvrir = liste(ui, mesures);
            }
        });
    a_ouvrir
}

/// Ce que veut dire une droite inclinée de `axe` degrés pour la mesure.
fn information_inclinaison(axe: f64) -> String {
    format!(
        "Droite inclinée de {}° : la mesure est la longueur entre les deux curseurs. L'objet est supposé pencher de \
         côté seulement : vers la photo ou en arrière, cela ne se voit pas.",
        nombre(axe.abs(), 1)
    )
}

/// Consigne, puis « Nouvelle mesure », « Annuler », « Droite verticale » et « Sur un pont » sur une ligne.
/// `photo` : identifiant de la photo affichée.
fn entete(ui: &mut Ui, mesures: &mut Mesures, preparations: &mut Preparations, photo: &str) {
    let texte = if mesures.active() {
        consigne(mesures)
    } else {
        "Mesure arrêtée : les mesures faites restent affichées"
    };
    ui.add(Label::new(RichText::new(texte).strong()).wrap());
    ui.horizontal_wrapped(|ui| {
        let vide = mesures.courante().is_none_or(Mesure::est_vide);
        if ui
            .add_enabled(!vide, Button::new("Nouvelle mesure"))
            .on_hover_text("Garde cette mesure et en commence une autre")
            .on_disabled_hover_text("La mesure en cours est vide : visez d'abord le pied d'un objet")
            .clicked()
        {
            mesures.nouvelle_mesure();
        }
        if ui
            .add_enabled(mesures.peut_annuler(), Button::new("Annuler"))
            .on_hover_text("Défait le dernier geste (Ctrl+Z)")
            .on_disabled_hover_text("Rien à annuler")
            .clicked()
        {
            mesures.annuler();
        }
        let axe = mesures
            .courante()
            .and_then(|m| m.calcul.verticale(photo))
            .map(|v| v.axe);
        if ui
            .add_enabled(axe.is_some_and(est_inclinee), Button::new("Droite verticale"))
            .on_hover_text("Remet la droite verte à la verticale (double clic sur la droite : de même)")
            .on_disabled_hover_text(
                "La droite est déjà verticale : glissez-la entre les curseurs pour suivre un objet penché",
            )
            .clicked()
        {
            mesures.incliner_droite(preparations.calage(), photo, 0.0, true);
        }
        let mut pont = preparations.sur_un_pont();
        if ui
            .checkbox(&mut pont, "Sur un pont")
            .on_hover_text(
                "Le LiDAR décrit le sol sous l'ouvrage : ni inclinaison déduite du sol, ni lecture du sol au point",
            )
            .changed()
        {
            preparations.definir_sur_un_pont(pont);
            mesures.marquer_a_recalculer();
        }
    });
}

/// Liste des mesures ; retourne la photo à ouvrir après un clic sur une ligne.
fn liste(ui: &mut Ui, mesures: &mut Mesures) -> Option<String> {
    let mut a_ouvrir = None;
    let mut a_supprimer = None;
    let courante = mesures.indice_courante();
    ScrollArea::vertical()
        .max_height(HAUTEUR_LISTE_MAX)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for (indice, mesure) in mesures.liste().iter().enumerate() {
                ui.horizontal(|ui| {
                    let nom = RichText::new(&mesure.saisie.nom);
                    if ui
                        .add(Button::selectable(courante == Some(indice), nom))
                        .on_hover_text("Rendre cette mesure courante et ouvrir sa photo")
                        .clicked()
                    {
                        a_ouvrir = Some(indice);
                    }
                    ui.add(Label::new(mesure.resume()).wrap());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .small_button("×")
                            .on_hover_text("Supprimer cette mesure")
                            .clicked()
                        {
                            a_supprimer = Some(indice);
                        }
                    });
                });
            }
        });
    if let Some(indice) = a_supprimer {
        mesures.supprimer(indice);
        return None;
    }
    let indice = a_ouvrir?;
    mesures.choisir(indice);
    mesures.courante()?.photo_a_ouvrir().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use coeur::hauteur::Direction;

    use crate::photo::essais::fiche_a_360;

    #[test]
    fn la_consigne_suit_les_etapes() {
        let mut mesures = Mesures::default();
        assert_eq!(consigne(&mesures), "Cliquez au pied de l'objet");
        let fiche = fiche_a_360(Some(0.0));
        mesures.poser_visee(
            &fiche,
            Direction {
                cap: 0.0,
                elevation: -5.0,
            },
        );
        assert_eq!(
            consigne(&mesures),
            "Passez à une autre photo et cliquez au même pied"
        );
    }

    #[test]
    fn l_information_dit_l_inclinaison_et_la_limite_de_la_mesure() {
        let texte = information_inclinaison(-3.2);
        assert!(texte.starts_with(
            "Droite inclinée de 3,2° : la mesure est la longueur entre les deux curseurs."
        ));
        assert!(texte.ends_with("vers la photo ou en arrière, cela ne se voit pas."));
    }
}
