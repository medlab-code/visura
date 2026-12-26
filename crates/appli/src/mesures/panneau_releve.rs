// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Relevé d'objets : consigne, fiche de l'objet en cours (précision, alertes, champs) et choix de la couche où il va.

use eframe::egui::{
    Align, Button, Color32, Context, Id, Label, Layout, Modal, RichText, Spinner, TextEdit, Ui,
    vec2,
};
use interface::theme::{self, COULEUR_VIGILANCE, nombre};

use crate::boite::fiche::{bouton_bleu, bouton_de_champ, gras, largeur_de_champ, reglage};
use crate::icones::Icone;
use crate::mesures::mesure_hauteur::SessionHauteur;
use crate::mesures::panneau_hauteur;
use crate::sig::SessionSig;
use crate::sig::objets_du_releve::{ChampsDuReleve, ObjetReleve, est_remplie_par_le_releve};
use crate::sig::panneau_sig::champ_attribut;

const ESPACE_LIGNES: f32 = 6.0;
const LARGEUR_DU_CHOIX: f32 = 400.0;
/// Place du bouton « Ajouter » à droite du nom d'un nouveau champ.
const PLACE_AJOUTER: f32 = 80.0;

/// Ce qu'il reste à faire pour l'objet en cours.
pub fn consigne(hauteur: &SessionHauteur) -> &'static str {
    match hauteur.pointage_en_cours() {
        None => "Objet placé : remplissez ses champs, ou cliquez au pied de l'objet suivant",
        Some(pointage) if pointage.courante().is_none_or(|m| m.est_vide()) => {
            "Cliquez au pied de l'objet à relever"
        }
        Some(_) if hauteur.visee_de_plus_demandee() => "Cliquez au même pied sur une autre photo",
        // Deux visées suffisent : seul le choix de la couche peut encore retenir l'objet.
        Some(_) if hauteur.place_de_l_objet().is_some() => "Choisissez la couche où placer l'objet",
        Some(pointage) => panneau_hauteur::consigne(pointage),
    }
}

/// Fiche de l'objet en cours. Rend la photo à afficher pour une visée de plus, si elle est demandée.
pub fn afficher(ui: &mut Ui, hauteur: &mut SessionHauteur, sig: &mut SessionSig) -> Option<String> {
    ui.spacing_mut().item_spacing.y = ESPACE_LIGNES;
    let titre = ui.horizontal(|ui| {
        Icone::Lieu.afficher(ui, theme::bleu_texte(ui));
        ui.label(gras("Relevé d'objets"));
        if hauteur.releve.lecture_en_cours() {
            ui.add(Spinner::new().size(14.0))
                .on_hover_text("Voie, PR, commune et altitude en cours de lecture");
        }
        hauteur.releve.objet().is_some() && bouton_valider(ui)
    });
    let Some(objet) = hauteur.releve.objet() else {
        ui.add(Label::new(consigne(hauteur)).wrap());
        if bouton_une_seule_photo(ui, hauteur) {
            hauteur.placer_depuis_une_photo();
        }
        return None;
    };
    precision(ui, hauteur);
    for alerte in alertes(hauteur) {
        let couleur = theme::texte_colore(ui, COULEUR_VIGILANCE);
        ui.add(Label::new(RichText::new(alerte).color(couleur).small()).wrap());
    }
    let valider = titre.inner;
    let entree = champs(ui, sig, objet);
    let demandee = hauteur.visee_de_plus_demandee();
    let viser = ui
        .add_enabled(
            !demandee,
            Button::new("Viser depuis une autre photo").min_size(vec2(ui.available_width(), 0.0)),
        )
        .on_hover_text("Une visée de plus améliore et contrôle la position de cet objet")
        .on_disabled_hover_text("Cliquez au même pied sur la photo de droite");
    let a_viser = viser
        .clicked()
        .then(|| hauteur.demander_une_visee_de_plus())
        .flatten();
    if valider || entree {
        hauteur.valider_l_objet();
    }
    a_viser
}

/// En haut de la fiche, à droite : visible quel que soit le nombre de champs.
fn bouton_valider(ui: &mut Ui) -> bool {
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.add(bouton_bleu("Valider"))
            .on_hover_text(
                "Passer à l'objet suivant (ou touche Entrée depuis un champ). L'objet est déjà dans la couche.",
            )
            .clicked()
    })
    .inner
}

fn precision(ui: &mut Ui, hauteur: &SessionHauteur) {
    let Some(place) = hauteur.place_de_l_objet() else {
        return;
    };
    ui.horizontal_wrapped(|ui| {
        if let Some(incertitude) = place.incertitude {
            ui.label(
                RichText::new(format!("± {} m", nombre(incertitude, 2)))
                    .size(20.0)
                    .strong(),
            )
            .on_hover_text("Rayon d'incertitude sur la carte, position GPS des photos comprise");
        }
        let photos = match place.photos.len() {
            1 => "placé depuis une seule photo, sol supposé plat".to_owned(),
            nombre => format!("vu de {nombre} photos"),
        };
        ui.weak(photos);
    });
}

fn alertes(hauteur: &SessionHauteur) -> Vec<String> {
    let mesure = hauteur.releve.pointage.courante();
    let mut alertes = mesure.map(panneau_hauteur::alertes).unwrap_or_default();
    if let Some(ecart) = hauteur.ecart_d_altitude().filter(|ecart| ecart.suspect()) {
        alertes.push(format!(
            "Les visées donnent des altitudes différentes de {} m : ont-elles visé le pied du même objet ?",
            nombre(ecart.valeur, 1)
        ));
    }
    alertes
}

/// Champs que l'utilisateur remplit, puis de quoi en ajouter un. Vrai si la touche Entrée est pressée dans l'un d'eux.
fn champs(ui: &mut Ui, sig: &mut SessionSig, objet: ObjetReleve) -> bool {
    let mut repris = std::mem::take(&mut sig.champs_du_releve);
    let entree = champs_de_l_objet(ui, sig, objet, &mut repris);
    sig.champs_du_releve = repris;
    nouveau_champ(ui, sig);
    entree
}

fn champs_de_l_objet(
    ui: &mut Ui,
    sig: &mut SessionSig,
    objet: ObjetReleve,
    champs_repris: &mut ChampsDuReleve,
) -> bool {
    let Some((couche, index)) = sig.couche_de_l_objet(objet) else {
        return false;
    };
    let mut entree = false;
    let colonnes = couche.couche.colonnes.clone();
    for colonne in colonnes
        .iter()
        .filter(|nom| !est_remplie_par_le_releve(nom))
    {
        reglage(ui, colonne, |ui| {
            let mut repris = champs_repris.contient(colonne);
            entree |= champ_attribut(ui, couche, Some(index), colonne, Some(&mut repris));
            champs_repris.reprendre(colonne, repris);
        })
        .response
        .on_hover_text(colonne);
    }
    entree
}

fn nouveau_champ(ui: &mut Ui, sig: &mut SessionSig) {
    let id = Id::unique("nouveau_champ_du_releve");
    let mut nom = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_default();
    ui.horizontal_wrapped(|ui| {
        ui.add(
            TextEdit::singleline(&mut nom)
                .desired_width(largeur_de_champ(ui, PLACE_AJOUTER))
                .hint_text("Nouveau champ"),
        );
        let ajouter = bouton_de_champ(ui, "Ajouter", PLACE_AJOUTER);
        let ajouter = ui
            .add_enabled(!nom.trim().is_empty(), ajouter)
            .on_hover_text("Ajouter ce champ à tous les objets de la couche")
            .on_disabled_hover_text("Écrivez d'abord le nom du champ");
        if ajouter.clicked() && sig.ajouter_un_champ(&nom) {
            nom.clear();
        }
    });
    ui.data_mut(|d| d.insert_temp(id, nom));
}

/// Bouton qui place l'objet d'après sa seule première visée, avec la précision à en attendre ; vrai s'il est cliqué. Rien
/// hors du relevé, sans première visée ou une fois l'objet placé.
pub fn bouton_une_seule_photo(ui: &mut Ui, hauteur: &SessionHauteur) -> bool {
    if hauteur.releve.objet().is_some() || hauteur.place_de_l_objet().is_some() {
        return false;
    }
    match hauteur.place_depuis_une_photo() {
        None => false,
        Some(Ok(pose)) => {
            let precision = nombre(pose.incertitude, 1);
            ui.button(format!("Placer depuis une seule photo (± {precision} m)"))
                .on_hover_text("Le sol est supposé plat jusqu'à l'objet")
                .clicked()
        }
        Some(Err(erreur)) => ui
            .add_enabled(false, Button::new("Placer depuis une seule photo"))
            .on_disabled_hover_text(erreur.to_string())
            .clicked(),
    }
}

/// Réponse à la question « dans quelle couche ? ».
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChoixDeLaCouche {
    Ajouter,
    Creer,
    Enregistrer,
    Renoncer,
}

/// Demande si les objets relevés vont dans la couche chargée ou dans une nouvelle, quand un objet attend de le savoir.
pub fn demander_la_couche(
    contexte: &Context,
    hauteur: &SessionHauteur,
    sig: &SessionSig,
) -> Option<ChoixDeLaCouche> {
    if !hauteur.attend_le_choix_de_la_couche(sig) {
        return None;
    }
    let couche = sig.couche()?;
    let fenetre = Modal::new(Id::unique("couche_du_releve")).show(contexte, |ui| {
        ui.set_width(LARGEUR_DU_CHOIX);
        ui.label(gras("Où placer les objets relevés ?"));
        ui.add_space(4.0);
        let nombre = couche.couche.objets.len();
        let texte = format!(
            "La couche « {} » est déjà chargée ({nombre} objet{}). Visura n'en montre qu'une à la fois.",
            couche.nom,
            if nombre > 1 { "s" } else { "" }
        );
        ui.add(Label::new(texte).wrap());
        ui.add_space(10.0);
        boutons_du_choix(ui, couche.modifiee, sig.en_cours_fichier())
    });
    let fermee = fenetre.should_close();
    fenetre
        .inner
        .or(fermee.then_some(ChoixDeLaCouche::Renoncer))
}

fn boutons_du_choix(ui: &mut Ui, modifiee: bool, en_cours: bool) -> Option<ChoixDeLaCouche> {
    let mut choix = None;
    let taille = vec2(ui.available_width(), 0.0);
    if ui
        .add(bouton_bleu("Ajouter à cette couche").min_size(taille))
        .clicked()
    {
        choix = Some(ChoixDeLaCouche::Ajouter);
    }
    let creer = Button::new("Créer une couche de relevé").min_size(taille);
    let creer = ui
        .add_enabled(!modifiee && !en_cours, creer)
        .on_hover_text("La couche chargée est retirée ; son fichier ne change pas")
        .on_disabled_hover_text(
            "Enregistrez d'abord la couche chargée : ses modifications seraient perdues",
        );
    if creer.clicked() {
        choix = Some(ChoixDeLaCouche::Creer);
    }
    if modifiee {
        let enregistrer = Button::new("Enregistrer la couche chargée…").min_size(taille);
        if ui.add_enabled(!en_cours, enregistrer).clicked() {
            choix = Some(ChoixDeLaCouche::Enregistrer);
        }
        let texte = RichText::new("Elle a des modifications non enregistrées.").small();
        ui.label(texte.color(theme::texte_colore(ui, COULEUR_VIGILANCE)));
    }
    if ui
        .add(
            Button::new("Annuler")
                .min_size(taille)
                .fill(Color32::TRANSPARENT),
        )
        .clicked()
    {
        choix = Some(ChoixDeLaCouche::Renoncer);
    }
    choix
}
