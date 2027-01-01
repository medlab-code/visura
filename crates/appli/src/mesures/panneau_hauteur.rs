// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Mesure de hauteur dans la boîte d'informations (`boite_infos`) : état de la photo, alertes de la triangulation, liste
//! des mesures.
//! La consigne d'étape est dans la barre en haut de la photo.

use std::cmp::Ordering;

use coeur::precision::texte_etat;
use coeur::triangulation::{
    ANGLE_FAIBLE, ECART_ALERTE, Methode, PRECISION_GPS_ALERTE, PRECISION_GPS_SUPPOSEE,
    Triangulation,
};
use eframe::egui::{Align, Button, Color32, Label, Layout, RichText, Ui, Vec2, vec2};
use interface::theme::{self, COULEUR_CONFORT, COULEUR_VIGILANCE, nombre};

use crate::boite::fiche::{
    Ligne, bouton_bleu, bouton_icone, grande_valeur, gras, interrupteur, largeur_de_bouton, lignes,
    voyant,
};
use crate::icones::Icone;
use crate::mesures::ligne_de_mesure::{
    ActionDeMesure, GenreMesure, LigneDeMesure, RenommageMesure, afficher_renommage,
    copier_avec_retour, effacer_retour_copie, est_copiee, terminer_le_renommage,
};
use crate::mesures::mesure_carte::{INFOBULLE_INCERTITUDE, MesureCarte, Resultat};
use crate::mesures::mesure_hauteur::{Detail, Mesure, Mesures, est_inclinee};
use crate::mesures::panneau_largeur;
use crate::mesures::preparation::Preparations;
use crate::photo::PhotoOuverte;

/// Retrait (points) des lignes de détail sous une mesure.
const RETRAIT_DETAIL: f32 = 20.0;
/// Espace vertical entre les éléments de la fiche d'une mesure en cours.
const ESPACE_LIGNES: f32 = 6.0;

/// Ce qu'il reste à faire pour la mesure courante.
pub fn consigne(mesures: &Mesures) -> &'static str {
    let Some(mesure) = mesures.courante().filter(|m| !m.est_vide()) else {
        return "Cliquez au pied de l'objet";
    };
    match (mesure.saisie.visees.len(), &mesure.calcul.triangulation) {
        (1, _) => "Cliquez au même pied sur une autre photo",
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

/// Commandes de la mesure (« Nouvelle mesure », « Ajouter un sommet »…), état de la photo et alertes : l'onglet « Mesures » de la
/// boîte ; la visionneuse les montre dans un panneau flottant quand la colonne de la carte est masquée.
pub fn commandes_et_alertes(
    ui: &mut Ui,
    mesures: &mut Mesures,
    preparations: &mut Preparations,
    photo: &PhotoOuverte,
) {
    ui.spacing_mut().item_spacing.y = ESPACE_LIGNES;
    entete(ui, mesures);
    resultat(ui, mesures);
    ui.horizontal_top(|ui| {
        voyant(ui, couleur_de_l_etat(preparations, photo));
        let etat = etat_de_la_photo(preparations, photo);
        // Le voyant orange remplace le signe d'alerte du texte.
        let etat = etat.trim_start_matches("⚠ ");
        let texte = if photo_sure(preparations, photo) {
            "Photo fiable : position et inclinaison vérifiées"
        } else {
            etat
        };
        ui.add(Label::new(RichText::new(texte).small()).wrap())
            .on_hover_text(etat);
    });
    if let Some(mesure) = mesures.courante() {
        let axe = mesure.axe_qui_compte(&photo.fiche.id);
        if est_inclinee(axe) {
            ui.add(Label::new(RichText::new(information_inclinaison(axe)).small()).wrap());
        }
        for alerte in alertes(mesure) {
            let couleur = theme::texte_colore(ui, COULEUR_VIGILANCE);
            theme::alerte(ui, couleur, &alerte);
        }
    }
    commandes(ui, mesures, preparations, &photo.fiche.id);
}

/// Vert si la position et l'inclinaison de la photo sont sûres, orange sinon ou en attendant de le savoir.
fn couleur_de_l_etat(preparations: &Preparations, photo: &PhotoOuverte) -> Color32 {
    if photo_sure(preparations, photo) {
        COULEUR_CONFORT
    } else {
        COULEUR_VIGILANCE
    }
}

/// La position et l'inclinaison de la photo sont vérifiées.
fn photo_sure(preparations: &Preparations, photo: &PhotoOuverte) -> bool {
    let fiche = &photo.fiche;
    let position_sure = preparations
        .precision(fiche)
        .is_some_and(|resultat| !resultat.degrade());
    position_sure && preparations.calage().inclinaison(&fiche.id).is_some()
}

/// Étapes d'une mesure de hauteur, dans l'ordre.
const ETAPES: [&str; 3] = ["Pied", "2e photo", "Sommet"];

/// Rang dans [`ETAPES`] de ce qu'il reste à faire ; `ETAPES.len()` si tout est posé.
fn etape_en_cours(mesures: &Mesures) -> usize {
    let Some(mesure) = mesures.courante().filter(|m| !m.est_vide()) else {
        return 0;
    };
    if mesure.calcul.triangulation.is_err() {
        1
    } else if mesure.saisie.curseur_en_attente() {
        2
    } else {
        ETAPES.len()
    }
}

/// Icône, nom de la mesure courante et ses étapes : faites en vert, celle en cours dans une pastille bleue.
fn entete(ui: &mut Ui, mesures: &Mesures) {
    ui.horizontal_wrapped(|ui| {
        Icone::Hauteur.afficher(ui, theme::bleu_texte(ui));
        let nom = mesures.courante().map_or("Hauteur", |m| &m.saisie.nom);
        ui.label(gras(nom));
        let en_cours = etape_en_cours(mesures);
        for (rang, etape) in ETAPES.into_iter().enumerate() {
            let vert = theme::texte_colore(ui, COULEUR_CONFORT);
            let texte = match rang.cmp(&en_cours) {
                Ordering::Less => RichText::new(format!("✓ {etape}")).color(vert),
                Ordering::Equal => RichText::new(format!(" {etape} "))
                    .color(Color32::WHITE)
                    .background_color(theme::COULEUR_ACTION),
                Ordering::Greater => RichText::new(etape).weak(),
            };
            ui.label(texte.small());
        }
    });
}

/// Hauteur mesurée, en grand ; à plusieurs sommets, une ligne pour chacun et pour chaque écart.
fn resultat(ui: &mut Ui, mesures: &Mesures) {
    let Some(mesure) = mesures.courante() else {
        return;
    };
    if let Some(valeur) = mesure.valeur() {
        grande_valeur(ui, &valeur);
    }
    let details = mesure.details();
    let details: Vec<Ligne> = details
        .iter()
        .map(|detail| Ligne::new(&detail.nom, detail.texte.as_str()))
        .collect();
    ui.scope(|ui| lignes(ui, &details));
}

/// Ce que veut dire une droite inclinée de `axe` degrés pour la mesure.
pub fn information_inclinaison(axe: f64) -> String {
    format!(
        "Droite inclinée de {}° : la mesure est la longueur entre les curseurs, le long de la droite. \
         L'objet est supposé pencher de côté seulement : vers la photo ou en arrière, cela ne se voit pas.",
        nombre(axe.abs(), 1)
    )
}

/// « Nouvelle mesure », « Ajouter un sommet », « Droite verticale » et « Sur un pont » (« Annuler » est dans la barre en
/// haut de la photo). `photo` : identifiant de la photo affichée.
fn commandes(ui: &mut Ui, mesures: &mut Mesures, preparations: &mut Preparations, photo: &str) {
    let taille = vec2(largeur_de_bouton(ui), 0.0);
    ui.spacing_mut().item_spacing.y = ui.spacing().item_spacing.x;
    ui.horizontal_wrapped(|ui| {
        let vide = mesures.courante().is_none_or(Mesure::est_vide);
        if ui
            .add_enabled(!vide, bouton_bleu("Nouvelle mesure").min_size(taille))
            .on_hover_text("Garde cette mesure et en commence une autre")
            .on_disabled_hover_text("La mesure en cours est vide : visez d'abord le pied d'un objet")
            .clicked()
        {
            mesures.nouvelle_mesure();
        }
        bouton_ajouter_un_sommet(ui, mesures, taille);
        let axe = mesures
            .courante()
            .and_then(|m| m.calcul.verticale(photo))
            .map(|v| v.axe);
        if ui
            .add_enabled(axe.is_some_and(est_inclinee), Button::new("Droite verticale").min_size(taille))
            .on_hover_text("Remet la droite verte à la verticale (double clic sur la droite : de même)")
            .on_disabled_hover_text(
                "La droite est déjà verticale : glissez-la entre les curseurs pour suivre un objet penché",
            )
            .clicked()
        {
            mesures.incliner_droite(preparations.calage(), photo, 0.0, true);
        }
        // La détection (photo posée sur un tablier) allume l'interrupteur et le grise : l'éteindre n'aurait pas d'effet.
        let automatique = preparations.sur_un_pont_automatique(photo);
        let mut pont = preparations.sur_un_pont(photo);
        let case = ui
            .add_enabled(!automatique, interrupteur(taille.x, &mut pont, "Sur un pont"))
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
            let mut photos = mesures.courante().map_or(Vec::new(), |m| m.saisie.photos());
            photos.push(photo);
            preparations.definir_sur_un_pont(pont, &photos);
            mesures.marquer_a_recalculer();
        }
    });
}

/// « Ajouter un sommet » : grisé tant qu'aucun sommet n'est posé et tant qu'un curseur attend déjà.
fn bouton_ajouter_un_sommet(ui: &mut Ui, mesures: &mut Mesures, taille: Vec2) {
    let saisie = mesures.courante().map(|m| &m.saisie);
    let aucun_sommet = saisie.is_none_or(|s| s.sommets.is_empty());
    let possible = saisie.is_some_and(|s| !s.sommets.is_empty() && !s.ajout);
    let pourquoi = if aucun_sommet {
        "Posez d'abord le premier sommet"
    } else {
        "Un curseur attend déjà : glissez-le jusqu'au sommet à mesurer"
    };
    if ui
        .add_enabled(possible, Button::new("Ajouter un sommet").min_size(taille))
        .on_hover_text(
            "Mesure un autre point du même objet, par exemple le haut et le bas d'un panneau",
        )
        .on_disabled_hover_text(pourquoi)
        .clicked()
    {
        mesures.ajouter_sommet();
    }
}

/// Oublie un renommage dont l'indice ne correspond plus à aucune mesure existante.
fn nettoyer_renommage(mesures: &Mesures, renommage: &mut Option<RenommageMesure>) {
    let valide = renommage.as_ref().is_some_and(|r| match r.genre {
        GenreMesure::Hauteur => r.indice < mesures.liste().len(),
        GenreMesure::Largeur => r.indice < mesures.largeurs().len(),
        GenreMesure::Carte => r.indice < mesures.cartes().len(),
    });
    if !valide {
        *renommage = None;
    }
}

/// Liste des mesures ; retourne la photo à ouvrir après un clic sur une ligne.
pub fn liste(
    ui: &mut Ui,
    mesures: &mut Mesures,
    renommage: &mut Option<RenommageMesure>,
) -> Option<String> {
    nettoyer_renommage(mesures, renommage);
    let mut a_ouvrir = None;
    let mut a_supprimer = None;
    let mut sommet_a_supprimer = None;
    let mut a_renommer = None;
    // Crayon cliqué : son champ s'ouvre après la lecture de celui en cours, parfois plus bas dans la liste
    let mut suivant = None;
    let mut a_copier = None;
    let courante = mesures.indice_courante();
    for (indice, mesure) in mesures.liste().iter().enumerate() {
        let choisie = !mesures.outil_de_photo_actif() && courante == Some(indice);
        if renommage
            .as_ref()
            .is_some_and(|r| r.genre == GenreMesure::Hauteur && r.indice == indice)
        {
            if let Some(nouveau) = afficher_renommage(ui, &mesure.saisie.nom, choisie, renommage) {
                a_renommer = Some((indice, nouveau));
            }
            continue;
        }
        let valeur = mesure.valeur();
        let details_multi = if mesure.saisie.sommets.len() >= 2 {
            mesure.details()
        } else {
            Vec::new()
        };
        let copiable = valeur.is_some() || !details_multi.is_empty();
        // Plusieurs sommets : les lignes de détail disent tout.
        let resume = if mesure.saisie.sommets.len() >= 2 {
            String::new()
        } else {
            mesure.resume()
        };
        let ligne = LigneDeMesure {
            id: indice,
            icone: Icone::Hauteur,
            nom: &mesure.saisie.nom,
            resultat: valeur.as_ref().ok_or(resume.as_str()),
            // Pendant une mesure, sa fiche est encadrée au-dessus : pas de second cadre.
            choisie,
            infobulle: Some("Rendre cette mesure courante et ouvrir sa photo"),
            ouvrable: true,
            copiable,
            copiee: est_copiee(ui, GenreMesure::Hauteur, indice, &mesure.saisie.nom),
        };
        let clic = ligne.afficher(ui, |ui| {
            for detail in mesure.details() {
                if ligne_de_detail(ui, &detail) {
                    sommet_a_supprimer = detail.sommet.map(|sommet| (indice, sommet));
                }
            }
            // La fiche de la mesure en cours, au-dessus, dit déjà les siennes.
            if !(mesures.active() && courante == Some(indice)) {
                for alerte in alertes(mesure) {
                    let couleur = theme::texte_colore(ui, COULEUR_VIGILANCE);
                    theme::alerte(ui, couleur, &alerte);
                }
            }
        });
        match clic.action {
            Some(ActionDeMesure::Ouvrir) => a_ouvrir = Some(indice),
            Some(ActionDeMesure::Copier) => {
                a_copier = Some((
                    indice,
                    mesure.saisie.nom.clone(),
                    texte_hauteur_a_copier(mesure),
                ))
            }
            Some(ActionDeMesure::Renommer) => {
                suivant = Some(RenommageMesure::nouveau(
                    GenreMesure::Hauteur,
                    indice,
                    &mesure.saisie.nom,
                ));
            }
            Some(ActionDeMesure::Supprimer) => a_supprimer = Some(indice),
            None => {}
        }
    }
    if let Some((indice, nom, texte)) = a_copier {
        copier_avec_retour(ui, GenreMesure::Hauteur, indice, &nom, texte);
    }
    if let Some((indice, nouveau)) = a_renommer {
        mesures.renommer(indice, &nouveau);
    }
    let largeur_a_ouvrir = panneau_largeur::liste(ui, mesures, renommage, &mut suivant);
    let (carte_a_supprimer, carte_a_renommer, survol) =
        lignes_des_mesures_de_la_carte(ui, mesures.cartes(), renommage, &mut suivant);
    mesures.survoler_carte(survol);
    if let Some((indice, nouveau)) = carte_a_renommer {
        mesures.renommer_carte(indice, &nouveau);
    }
    if suivant.is_some() {
        terminer_le_renommage(renommage, mesures);
        *renommage = suivant;
    }
    if let Some(indice) = carte_a_supprimer {
        terminer_le_renommage(renommage, mesures);
        effacer_retour_copie(ui);
        mesures.supprimer_carte(indice);
        return None;
    }
    if let Some((mesure, sommet)) = sommet_a_supprimer {
        mesures.supprimer_sommet(mesure, sommet);
        return None;
    }
    if let Some(indice) = a_supprimer {
        terminer_le_renommage(renommage, mesures);
        effacer_retour_copie(ui);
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

/// Une fiche par mesure de la carte (l'infobulle dit d'où vient l'incertitude). Retourne la mesure à supprimer,
/// un renommage validé éventuel et celle que le pointeur survole. `suivant` : renommage demandé par un crayon.
fn lignes_des_mesures_de_la_carte(
    ui: &mut Ui,
    cartes: &[MesureCarte],
    renommage: &mut Option<RenommageMesure>,
    suivant: &mut Option<RenommageMesure>,
) -> (Option<usize>, Option<(usize, String)>, Option<usize>) {
    let (mut a_supprimer, mut a_renommer, mut survolee) = (None, None, None);
    let mut a_copier = None;
    for (indice, mesure) in cartes.iter().enumerate() {
        if renommage
            .as_ref()
            .is_some_and(|r| r.genre == GenreMesure::Carte && r.indice == indice)
        {
            if let Some(nouveau) = afficher_renommage(ui, &mesure.nom, false, renommage) {
                a_renommer = Some((indice, nouveau));
            }
            continue;
        }
        let (icone, infobulle) = match mesure.resultat {
            Resultat::Longueur { incertitude, .. } => {
                (Icone::Mesures, incertitude.map(|_| INFOBULLE_INCERTITUDE))
            }
            Resultat::Surface { .. } => (Icone::Surface, None),
        };
        let ligne = LigneDeMesure {
            id: indice,
            icone,
            nom: &mesure.nom,
            resultat: Ok(&mesure.resultat.valeur()),
            choisie: false,
            infobulle,
            ouvrable: false,
            copiable: true,
            copiee: est_copiee(ui, GenreMesure::Carte, indice, &mesure.nom),
        };
        let clic = ligne.afficher(ui, |_| {});
        match clic.action {
            Some(ActionDeMesure::Copier) => {
                a_copier = Some((indice, mesure.nom.clone(), texte_carte_a_copier(mesure)))
            }
            Some(ActionDeMesure::Renommer) => {
                *suivant = Some(RenommageMesure::nouveau(
                    GenreMesure::Carte,
                    indice,
                    &mesure.nom,
                ));
            }
            Some(ActionDeMesure::Supprimer) => a_supprimer = Some(indice),
            Some(ActionDeMesure::Ouvrir) | None => {}
        }
        if clic.survolee {
            survolee = Some(indice);
        }
    }
    if let Some((indice, nom, texte)) = a_copier {
        copier_avec_retour(ui, GenreMesure::Carte, indice, &nom, texte);
    }
    (a_supprimer, a_renommer, survolee)
}

fn texte_hauteur_a_copier(mesure: &Mesure) -> String {
    let corps = if let Some(v) = mesure.valeur() {
        format!("{} {}", v.valeur, v.precision).trim().to_owned()
    } else {
        mesure
            .details()
            .into_iter()
            .map(|d| format!("{} {}", d.nom, d.texte))
            .collect::<Vec<_>>()
            .join(" ; ")
    };
    let mut texte = format!("{} : {corps}", mesure.saisie.nom);
    if let Ok(t) = &mesure.calcul.triangulation {
        texte.push_str(&format!(" · {:.6}, {:.6}", t.position.lat, t.position.lon));
    }
    texte
}

fn texte_carte_a_copier(mesure: &MesureCarte) -> String {
    let v = mesure.resultat.valeur();
    let corps = format!("{} {}", v.valeur, v.precision).trim().to_owned();
    let mut texte = format!("{} : {corps}", mesure.nom);
    if !mesure.points.is_empty() {
        let n = mesure.points.len() as f64;
        let lat = mesure.points.iter().map(|p| p.lat).sum::<f64>() / n;
        let lon = mesure.points.iter().map(|p| p.lon).sum::<f64>() / n;
        texte.push_str(&format!(" · {lat:.6}, {lon:.6}"));
    }
    texte
}

/// Ligne en retrait d'un sommet, du curseur en attente ou d'un écart. Vrai si sa croix est cliquée.
fn ligne_de_detail(ui: &mut Ui, detail: &Detail) -> bool {
    ui.horizontal(|ui| {
        ui.add_space(RETRAIT_DETAIL);
        ui.label(RichText::new(&detail.nom).small().weak());
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let supprimer = if detail.sommet.is_some() {
                bouton_icone(ui, Icone::Croix, "Supprimer ce sommet").clicked()
            } else {
                // Même alignement que les lignes qui ont une croix.
                ui.add_space(ui.spacing().interact_size.y + ui.spacing().item_spacing.x);
                false
            };
            ui.add(Label::new(RichText::new(&detail.texte).small()).truncate());
            supprimer
        })
        .inner
    })
    .inner
}

#[cfg(test)]
pub mod essais {
    use coeur::hauteur::Direction;
    use coeur::repere::{PointLocal, vers_geographique};
    use geo::geodesie::LonLat;
    use services::panoramax::Photo;

    use super::*;
    use crate::photo::essais::fiche_a_360;

    /// Mesure de deux photos visant le même pied à 2 m sous les caméras.
    pub fn mesures_a_deux_visees() -> (Mesures, Preparations) {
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
}

#[cfg(test)]
mod tests {
    use super::essais::mesures_a_deux_visees;
    use super::*;
    use coeur::hauteur::Direction;
    use eframe::egui::{CentralPanel, Context, Event, Pos2, RawInput, Rect, Shape, pos2};

    use crate::boite::boite_infos::essais::{centre_du_texte, clic};
    use crate::photo::essais::fiche_a_360;

    #[test]
    fn la_consigne_suit_les_etapes() {
        let mut mesures = Mesures::default();
        assert_eq!(consigne(&mesures), "Cliquez au pied de l'objet");
        assert_eq!(etape_en_cours(&mesures), 0);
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
            "Cliquez au même pied sur une autre photo"
        );
        assert_eq!(etape_en_cours(&mesures), 1);
    }

    #[test]
    fn la_consigne_demande_le_nouveau_curseur_apres_un_premier_sommet() {
        let (mut mesures, preparations) = mesures_a_deux_visees();
        assert_eq!(
            consigne(&mesures),
            "Glissez le curseur rouge jusqu'au sommet"
        );
        assert_eq!(etape_en_cours(&mesures), 2);
        mesures.poser_sommet(preparations.calage(), "a", 0, 3.0);
        assert_eq!(etape_en_cours(&mesures), ETAPES.len());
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

    /// Textes de la liste des mesures, mesure arrêtée ou en cours.
    fn textes_de_la_liste(active: bool, cible: &str) -> bool {
        fn contient(forme: &Shape, cible: &str) -> bool {
            match forme {
                Shape::Text(texte) => texte.galley.text() == cible,
                Shape::Vec(formes) => formes.iter().any(|forme| contient(forme, cible)),
                _ => false,
            }
        }
        let (mut mesures, _) = mesures_a_deux_visees();
        mesures.definir_active(active);
        let mut renommage = None;
        let mut sortie = Context::default().run_ui(RawInput::default(), |ui| {
            CentralPanel::default().show(ui, |ui| liste(ui, &mut mesures, &mut renommage));
        });
        sortie.textures_delta.clear();
        sortie
            .shapes
            .iter()
            .any(|forme| contient(&forme.shape, cible))
    }

    #[test]
    fn la_liste_garde_les_alertes_d_une_mesure_arretee() {
        let (mesures, _) = mesures_a_deux_visees();
        let alertes = alertes(mesures.courante().unwrap());
        let alerte = alertes.first().expect("une alerte sur le GPS");
        assert!(textes_de_la_liste(false, alerte));
        assert!(!textes_de_la_liste(true, alerte), "déjà dans la fiche");
    }

    #[test]
    fn texte_copie_contient_nom_valeur_et_coordonnees() {
        let (mut mesures, preparations) = mesures_a_deux_visees();
        mesures.poser_sommet(preparations.calage(), "a", 0, 3.0);
        mesures.actualiser(&preparations);
        let texte = texte_hauteur_a_copier(mesures.courante().unwrap());
        assert!(texte.starts_with("Hauteur 1 : "));
        assert!(texte.contains(" m"));
        assert!(texte.contains(" · 47."));
    }

    /// Une largeur de la liste, et le bouton d'une ligne à `rang` depuis la droite : 0, supprimer ; 1, renommer.
    const LARGEUR: f32 = 320.0;

    fn bouton(nom: Pos2, rang: f32) -> Pos2 {
        // Marges du panneau et de la fiche, puis boutons et écarts par défaut d'egui
        pos2(LARGEUR - 18.0 - 9.0 - rang * 26.0, nom.y)
    }

    /// Deux longueurs de la carte, la seconde en cours de renommage en « Trottoir » ; clic sur le bouton de la première.
    fn cliquer_pendant_un_renommage(rang: f32) -> (Vec<String>, Option<RenommageMesure>) {
        let mut mesures = Mesures::default();
        for _ in 0..2 {
            mesures.ajouter_carte(MesureCarte {
                nom: String::new(),
                points: Vec::new(),
                resultat: Resultat::Longueur {
                    metres: 3.0,
                    incertitude: None,
                },
                photo: None,
            });
        }
        let mut renommage = Some(RenommageMesure {
            genre: GenreMesure::Carte,
            indice: 1,
            saisie: "Trottoir".to_owned(),
            focus_demande: true,
        });
        let contexte = Context::default();
        let mut image = |evenements: Vec<Event>| {
            let entree = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(LARGEUR, 400.0))),
                events: evenements,
                ..RawInput::default()
            };
            let mut sortie = contexte.run_ui(entree, |ui| {
                CentralPanel::default().show(ui, |ui| liste(ui, &mut mesures, &mut renommage));
            });
            sortie.textures_delta.clear();
            sortie.shapes
        };
        image(Vec::new());
        let p = bouton(centre_du_texte(&image(Vec::new()), "Longueur 1"), rang);
        image(vec![Event::PointerMoved(p)]);
        image(vec![clic(p, true)]);
        image(vec![clic(p, false)]);
        image(Vec::new());
        let noms = mesures.cartes().iter().map(|m| m.nom.clone()).collect();
        (noms, renommage)
    }

    #[test]
    fn renommer_une_autre_mesure_garde_le_nom_en_cours_de_saisie() {
        let (noms, renommage) = cliquer_pendant_un_renommage(1.0);
        assert_eq!(noms, ["Longueur 1", "Trottoir"]);
        assert_eq!(renommage.map(|r| r.indice), Some(0));
    }

    #[test]
    fn supprimer_une_mesure_pendant_un_renommage_fait_les_deux() {
        let (noms, renommage) = cliquer_pendant_un_renommage(0.0);
        assert_eq!(noms, ["Trottoir"]);
        assert!(renommage.is_none());
    }

    #[test]
    fn un_renommage_hors_bornes_est_nettoye() {
        let (mesures, _) = mesures_a_deux_visees();
        let mut renommage = Some(RenommageMesure {
            genre: GenreMesure::Hauteur,
            indice: 3,
            saisie: "Ancien".to_owned(),
            focus_demande: false,
        });
        nettoyer_renommage(&mesures, &mut renommage);
        assert!(renommage.is_none());

        let mut valide = Some(RenommageMesure {
            genre: GenreMesure::Hauteur,
            indice: 0,
            saisie: "Valide".to_owned(),
            focus_demande: false,
        });
        nettoyer_renommage(&mesures, &mut valide);
        assert!(valide.is_some());
    }
}
