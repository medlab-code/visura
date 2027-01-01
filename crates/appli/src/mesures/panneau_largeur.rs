// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Mesure de largeur dans la boîte d'informations (`boite_infos`) : valeur, distances de la droite, source de la pose,
//! commandes, liste des largeurs. La consigne est dans la barre en haut de la photo.

use eframe::egui::{Button, Label, RichText, Ui, vec2};
use interface::theme::{self, COULEUR_CONFORT, COULEUR_VIGILANCE, nombre, nombre_signe};

use crate::boite::fiche::{
    Ligne, bouton_bleu, grande_valeur, gras, largeur_de_bouton, lignes, repliable, voyant,
};
use crate::dessus::vue_dessus::{texte_hauteur_de_la_photo, texte_inclinaison};
use crate::icones::Icone;
use crate::mesures::ligne_de_mesure::{
    ActionDeMesure, GenreMesure, LigneDeMesure, RenommageMesure, afficher_renommage,
    copier_avec_retour, effacer_retour_copie, est_copiee, terminer_le_renommage,
};
use crate::mesures::mesure_carte::INFOBULLE_INCERTITUDE;
use crate::mesures::mesure_hauteur::Mesures;
use crate::mesures::mesure_largeur::{Bilan, Largeur, ROTATION_NEGLIGEABLE};

/// Alerte d'une largeur de la liste mesurée sur une photo non calée.
pub const ALERTE_NON_CALEE: &str = "Photo non calée : largeur peu sûre";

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

/// Titre des détails repliés.
pub const DETAILS: &str = "Détails de la largeur";

/// Distances de la droite à la photo, une ligne chacune.
fn lignes_du_bilan(bilan: &Bilan) -> Vec<Ligne<'static>> {
    let [gauche, droit] = bilan.bords;
    vec![
        Ligne::new(
            "Bords",
            format!(
                "{} m et {} m de l'axe du véhicule",
                nombre_signe(gauche, 2),
                nombre_signe(droit, 2)
            ),
        ),
        Ligne::new(
            "Droite",
            format!(
                "à {} m devant la photo, le long de la route",
                nombre(bilan.distance, 1)
            ),
        ),
    ]
}

/// Rotation de la droite, si elle n'est pas perpendiculaire à la route.
fn ligne_de_la_rotation(bilan: &Bilan) -> Option<Ligne<'static>> {
    if bilan.rotation.abs() >= ROTATION_NEGLIGEABLE {
        let sens = if bilan.rotation > 0.0 {
            "gauche"
        } else {
            "droite"
        };
        return Some(Ligne::new(
            "Rotation",
            format!(
                "{}° vers la {sens} par rapport à la perpendiculaire à la route",
                nombre(bilan.rotation.abs(), 1)
            ),
        ));
    }
    None
}

/// Valeur, distances, source de la pose, alerte et commandes de la largeur : l'onglet « Mesures » de la boîte ;
/// la visionneuse les montre dans un panneau flottant quand la colonne de la carte est masquée.
pub fn commandes_et_bilan(ui: &mut Ui, mesures: &mut Mesures) {
    ui.spacing_mut().item_spacing.y = 6.0;
    entete(ui, mesures);
    valeur(ui, mesures);
    let bilan = mesures.bilan();
    if let Some(rotation) = bilan.as_ref().and_then(ligne_de_la_rotation) {
        ui.scope(|ui| lignes(ui, &[rotation]));
    }
    let mut details = bilan.as_ref().map_or_else(Vec::new, lignes_du_bilan);
    let description = mesures.description();
    if let Some(description) = &description {
        let hauteur = texte_hauteur_de_la_photo(description.pose, description.fiche);
        details.push(Ligne::new("Caméra", format!("hauteur {hauteur}")));
        details.push(Ligne::new(
            "Inclinaison",
            texte_inclinaison(description.pose),
        ));
    }
    let non_calee = description.is_some_and(|description| !description.calee);
    if non_calee {
        theme::alerte(
            ui,
            theme::texte_colore(ui, COULEUR_VIGILANCE),
            "Photo non calée : l'inclinaison n'a été lue ni sur la route, ni sur les verticales, ni sur les raccords. \
             La largeur est peu sûre.",
        );
    }
    if !details.is_empty() {
        repliable(ui, DETAILS, "", |ui| lignes(ui, &details));
    }
    commandes(ui, mesures);
}

/// Icône, nom de la largeur en cours, et l'état du calage de la photo.
fn entete(ui: &mut Ui, mesures: &Mesures) {
    ui.horizontal_wrapped(|ui| {
        Icone::Largeur.afficher(ui, theme::bleu_texte(ui));
        let nom = mesures.largeur_courante().map_or("Largeur", |l| &l.nom);
        ui.label(gras(nom));
        if let Some(description) = mesures.description() {
            let (couleur, texte) = if description.calee {
                (COULEUR_CONFORT, "photo calée")
            } else {
                (COULEUR_VIGILANCE, "photo non calée")
            };
            voyant(ui, couleur);
            ui.label(RichText::new(texte).small());
        }
    });
}

/// La largeur en grand, ou ce qu'il faut faire pour l'obtenir.
fn valeur(ui: &mut Ui, mesures: &Mesures) {
    match mesures.largeur_courante() {
        Some(largeur) => {
            grande_valeur(ui, &largeur.resume()).on_hover_text(INFOBULLE_INCERTITUDE);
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
    let taille = vec2(largeur_de_bouton(ui), 0.0);
    ui.spacing_mut().item_spacing.y = ui.spacing().item_spacing.x;
    ui.horizontal_wrapped(|ui| {
        let a_garder = mesures.largeur_courante().is_some();
        if ui
            .add_enabled(a_garder, bouton_bleu("Nouvelle largeur").min_size(taille))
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
            .add_enabled(
                tournee,
                Button::new("Remettre perpendiculaire").min_size(taille),
            )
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

/// Une fiche par largeur (l'infobulle dit d'où vient l'incertitude). Retourne la photo à ouvrir après un clic.
/// `suivant` : renommage demandé par un crayon.
pub fn liste(
    ui: &mut Ui,
    mesures: &mut Mesures,
    renommage: &mut Option<RenommageMesure>,
    suivant: &mut Option<RenommageMesure>,
) -> Option<String> {
    let (mut a_ouvrir, mut a_supprimer) = (None, None);
    let mut a_renommer = None;
    let mut a_copier = None;
    let courante = mesures.indice_largeur_courante();
    let infobulle = format!(
        "Rendre cette largeur courante et ouvrir sa photo. Incertitude : {}",
        INFOBULLE_INCERTITUDE.to_lowercase()
    );
    for (indice, largeur) in mesures.largeurs().iter().enumerate() {
        let choisie = !mesures.outil_de_photo_actif() && courante == Some(indice);
        if renommage
            .as_ref()
            .is_some_and(|r| r.genre == GenreMesure::Largeur && r.indice == indice)
        {
            if let Some(nouveau) = afficher_renommage(ui, &largeur.nom, choisie, renommage) {
                a_renommer = Some((indice, nouveau));
            }
            continue;
        }
        let ligne = LigneDeMesure {
            id: indice,
            icone: Icone::Largeur,
            nom: &largeur.nom,
            resultat: Ok(&largeur.resume()),
            choisie,
            infobulle: Some(&infobulle),
            ouvrable: true,
            copiable: true,
            copiee: est_copiee(ui, GenreMesure::Largeur, indice, &largeur.nom),
        };
        let en_cours = mesures.largeur_active() && courante == Some(indice);
        let clic = ligne.afficher(ui, |ui| {
            if !largeur.calee && !en_cours {
                let couleur = theme::texte_colore(ui, COULEUR_VIGILANCE);
                theme::alerte(ui, couleur, ALERTE_NON_CALEE);
            }
        });
        match clic.action {
            Some(ActionDeMesure::Ouvrir) => a_ouvrir = Some(indice),
            Some(ActionDeMesure::Copier) => {
                a_copier = Some((indice, largeur.nom.clone(), texte_largeur_a_copier(largeur)))
            }
            Some(ActionDeMesure::Renommer) => {
                *suivant = Some(RenommageMesure::nouveau(
                    GenreMesure::Largeur,
                    indice,
                    &largeur.nom,
                ));
            }
            Some(ActionDeMesure::Supprimer) => a_supprimer = Some(indice),
            None => {}
        }
    }
    if let Some((indice, nom, texte)) = a_copier {
        copier_avec_retour(ui, GenreMesure::Largeur, indice, &nom, texte);
    }
    if let Some((indice, nouveau)) = a_renommer {
        mesures.renommer_largeur(indice, &nouveau);
    }
    if let Some(indice) = a_supprimer {
        terminer_le_renommage(renommage, mesures);
        effacer_retour_copie(ui);
        mesures.supprimer_largeur(indice);
        return None;
    }
    let indice = a_ouvrir?;
    mesures.choisir_largeur(indice);
    mesures.largeur_courante().map(|l| l.fiche.id.clone())
}

fn texte_largeur_a_copier(largeur: &Largeur) -> String {
    let r = largeur.resume();
    let [a, b] = largeur.bords_sur_la_carte();
    let lat = (a.lat + b.lat) * 0.5;
    let lon = (a.lon + b.lon) * 0.5;
    format!(
        "{} : {} {} · {lat:.6}, {lon:.6}",
        largeur.nom, r.valeur, r.precision
    )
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
        assert!(ligne_de_la_rotation(&bilan).is_none());
        assert_eq!(lignes[0].valeur, "−3,33 m et +1,67 m de l'axe du véhicule");
        assert_eq!(
            lignes[1].valeur,
            "à 5,0 m devant la photo, le long de la route"
        );
        bilan.rotation = -12.34;
        let rotation = |bilan: &Bilan| ligne_de_la_rotation(bilan).unwrap().valeur;
        assert_eq!(
            rotation(&bilan),
            "12,3° vers la droite par rapport à la perpendiculaire à la route"
        );
        bilan.rotation = 3.0;
        assert!(rotation(&bilan).contains("vers la gauche"));
    }
}
