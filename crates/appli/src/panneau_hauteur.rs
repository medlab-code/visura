// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Mesure de hauteur dans la boîte d'informations (`boite_infos`) : état de la photo, alertes de la triangulation, liste
//! des mesures.
//! La consigne d'étape est dans la barre en haut de la photo.

use coeur::precision::texte_etat;
use coeur::triangulation::{
    ANGLE_FAIBLE, ECART_ALERTE, Methode, PRECISION_GPS_ALERTE, PRECISION_GPS_SUPPOSEE,
    Triangulation,
};
use eframe::egui::{Align, Button, Checkbox, Label, Layout, RichText, Ui};
use interface::theme::{self, COULEUR_VIGILANCE, nombre};

use crate::mesure_carte::{INFOBULLE_INCERTITUDE, MesureCarte, Resultat};
use crate::mesure_hauteur::{Detail, Mesure, Mesures, est_inclinee};
use crate::panneau_largeur;
use crate::photo::PhotoOuverte;
use crate::preparation::Preparations;

/// Retrait (points) des lignes de détail sous une mesure.
const RETRAIT_DETAIL: f32 = 16.0;

/// Ce qu'il reste à faire pour la mesure courante.
pub fn consigne(mesures: &Mesures) -> &'static str {
    let Some(mesure) = mesures.courante().filter(|m| !m.est_vide()) else {
        return "Cliquez au pied de l'objet";
    };
    match (mesure.saisie.visees.len(), &mesure.calcul.triangulation) {
        (1, _) => "Passez à une autre photo et cliquez au même pied",
        (_, Err(_)) => "Cliquez au même pied depuis une autre photo, plus de côté",
        (_, Ok(_)) if mesure.saisie.sommets.is_empty() => {
            "Glissez le curseur rouge jusqu'au sommet"
        }
        (_, Ok(_)) if mesure.saisie.ajout => {
            "Glissez le nouveau curseur rouge jusqu'au sommet à ajouter"
        }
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

/// Commandes de la mesure (« Nouvelle mesure », « Ajouter un sommet »…), état de la photo et alertes : l'onglet « Informations » de la
/// boîte ; la visionneuse les montre dans un panneau flottant quand la colonne de la carte est masquée.
pub fn commandes_et_alertes(
    ui: &mut Ui,
    mesures: &mut Mesures,
    preparations: &mut Preparations,
    photo: &PhotoOuverte,
) {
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
}

/// Ce que veut dire une droite inclinée de `axe` degrés pour la mesure.
fn information_inclinaison(axe: f64) -> String {
    format!(
        "Droite inclinée de {}° : la mesure est la longueur entre les curseurs, le long de la droite. \
         L'objet est supposé pencher de côté seulement : vers la photo ou en arrière, cela ne se voit pas.",
        nombre(axe.abs(), 1)
    )
}

/// « Nouvelle mesure », « Ajouter un sommet », « Droite verticale » et « Sur un pont » sur une ligne (« Annuler » est
/// dans la barre en haut de la photo).
/// `photo` : identifiant de la photo affichée.
fn entete(ui: &mut Ui, mesures: &mut Mesures, preparations: &mut Preparations, photo: &str) {
    // La consigne de l'étape est affichée en haut de la photo (`visionneuse`).
    if !mesures.active() {
        ui.add(
            Label::new(
                RichText::new("Mesure arrêtée : les mesures faites restent affichées").strong(),
            )
            .wrap(),
        );
    }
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
        bouton_ajouter_un_sommet(ui, mesures);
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
        // La détection (photo posée sur un tablier) coche la case et la grise : la décocher n'aurait pas d'effet.
        let automatique = preparations.sur_un_pont_automatique();
        let mut pont = preparations.sur_un_pont();
        let case = ui
            .add_enabled(!automatique, Checkbox::new(&mut pont, "Sur un pont"))
            .on_hover_text(
                "Le LiDAR décrit le sol sous l'ouvrage : ni inclinaison déduite du sol, ni lecture du sol au point",
            );
        let case = if automatique {
            case.on_disabled_hover_text(
                "La photo est détectée posée sur un tablier : le cas est déjà pris en compte",
            )
        } else {
            case
        };
        if case.changed() {
            preparations.definir_sur_un_pont(pont);
            mesures.marquer_a_recalculer();
        }
    });
}

/// « Ajouter un sommet » : grisé tant qu'aucun sommet n'est posé et tant qu'un curseur attend déjà.
fn bouton_ajouter_un_sommet(ui: &mut Ui, mesures: &mut Mesures) {
    let saisie = mesures.courante().map(|m| &m.saisie);
    let aucun_sommet = saisie.is_none_or(|s| s.sommets.is_empty());
    let possible = saisie.is_some_and(|s| !s.sommets.is_empty() && !s.ajout);
    let pourquoi = if aucun_sommet {
        "Posez d'abord le premier sommet"
    } else {
        "Un curseur attend déjà : glissez-le jusqu'au sommet à mesurer"
    };
    if ui
        .add_enabled(possible, Button::new("Ajouter un sommet"))
        .on_hover_text(
            "Mesure un autre point du même objet, par exemple le haut et le bas d'un panneau",
        )
        .on_disabled_hover_text(pourquoi)
        .clicked()
    {
        mesures.ajouter_sommet();
    }
}

/// Liste des mesures ; retourne la photo à ouvrir après un clic sur une ligne.
pub fn liste(ui: &mut Ui, mesures: &mut Mesures) -> Option<String> {
    let mut a_ouvrir = None;
    let mut a_supprimer = None;
    let mut sommet_a_supprimer = None;
    let courante = mesures.indice_courante();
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
        for detail in mesure.details() {
            if ligne_de_detail(ui, &detail) {
                sommet_a_supprimer = detail.sommet.map(|sommet| (indice, sommet));
            }
        }
    }
    let largeur_a_ouvrir = panneau_largeur::liste(ui, mesures);
    let (carte_a_supprimer, survol) = lignes_des_mesures_de_la_carte(ui, mesures.cartes());
    mesures.survoler_carte(survol);
    if let Some(indice) = carte_a_supprimer {
        mesures.supprimer_carte(indice);
        return None;
    }
    if let Some((mesure, sommet)) = sommet_a_supprimer {
        mesures.supprimer_sommet(mesure, sommet);
        return None;
    }
    if let Some(indice) = a_supprimer {
        mesures.supprimer(indice);
        return None;
    }
    if largeur_a_ouvrir.is_some() {
        return largeur_a_ouvrir;
    }
    let indice = a_ouvrir?;
    mesures.choisir(indice);
    mesures.courante()?.photo_a_ouvrir().map(str::to_owned)
}

/// Une ligne par mesure de la carte : nom, résultat (avec l'infobulle de l'incertitude), « × ». Retourne la mesure dont
/// le « × » est cliqué et celle que le pointeur survole.
fn lignes_des_mesures_de_la_carte(
    ui: &mut Ui,
    cartes: &[MesureCarte],
) -> (Option<usize>, Option<usize>) {
    let (mut a_supprimer, mut survolee) = (None, None);
    for (indice, mesure) in cartes.iter().enumerate() {
        let ligne = ui.horizontal(|ui| {
            ui.label(RichText::new(&mesure.nom).strong());
            let texte = ui.add(Label::new(mesure.resultat.texte()).wrap());
            if matches!(
                mesure.resultat,
                Resultat::Longueur {
                    incertitude: Some(_),
                    ..
                }
            ) {
                texte.on_hover_text(INFOBULLE_INCERTITUDE);
            }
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
        if ligne.response.contains_pointer() {
            survolee = Some(indice);
        }
    }
    (a_supprimer, survolee)
}

/// Ligne en retrait d'un sommet, du curseur en attente ou d'un écart. Vrai si son « × » est cliqué.
fn ligne_de_detail(ui: &mut Ui, detail: &Detail) -> bool {
    ui.horizontal(|ui| {
        ui.add_space(RETRAIT_DETAIL);
        let texte = format!("{} : {}", detail.nom, detail.texte);
        ui.add(Label::new(RichText::new(texte).small()).wrap());
        if detail.sommet.is_none() {
            return false;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.small_button("×")
                .on_hover_text("Supprimer ce sommet")
                .clicked()
        })
        .inner
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;
    use coeur::hauteur::Direction;
    use coeur::repere::{PointLocal, vers_geographique};
    use geo::geodesie::LonLat;
    use services::panoramax::Photo;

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

    /// Mesure de deux photos visant le même pied à 2 m sous les caméras.
    fn mesures_a_deux_visees() -> (Mesures, Preparations) {
        let origine = LonLat {
            lon: 5.0415,
            lat: 47.322,
        };
        let pied = (6.0_f64, 25.0_f64);
        let preparations = Preparations::default();
        let mut mesures = Mesures::default();
        for (id, est, nord) in [("a", 0.0, 0.0), ("b", 14.0, 6.0)] {
            let fiche = Photo {
                id: id.to_owned(),
                position: vers_geographique(PointLocal { est, nord }, origine),
                ..fiche_a_360(Some(0.0))
            };
            let (de_l_est, du_nord) = (pied.0 - est, pied.1 - nord);
            mesures.poser_visee(
                &fiche,
                Direction {
                    cap: de_l_est.atan2(du_nord).to_degrees().rem_euclid(360.0),
                    elevation: (-2.0_f64).atan2(de_l_est.hypot(du_nord)).to_degrees(),
                },
            );
        }
        mesures.actualiser(&preparations);
        (mesures, preparations)
    }

    #[test]
    fn la_consigne_demande_le_nouveau_curseur_apres_un_premier_sommet() {
        let (mut mesures, preparations) = mesures_a_deux_visees();
        assert_eq!(
            consigne(&mesures),
            "Glissez le curseur rouge jusqu'au sommet"
        );
        mesures.poser_sommet(preparations.calage(), "a", 0, 3.0);
        assert!(consigne(&mesures).starts_with("Réglez le sommet ou le pied"));
        mesures.ajouter_sommet();
        assert_eq!(
            consigne(&mesures),
            "Glissez le nouveau curseur rouge jusqu'au sommet à ajouter"
        );
    }

    #[test]
    fn l_information_dit_l_inclinaison_et_la_limite_de_la_mesure() {
        let texte = information_inclinaison(-3.2);
        assert!(texte.starts_with(
            "Droite inclinée de 3,2° : la mesure est la longueur entre les curseurs, le long de la droite."
        ));
        assert!(texte.ends_with("vers la photo ou en arrière, cela ne se voit pas."));
    }
}
