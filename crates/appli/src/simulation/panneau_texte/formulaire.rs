// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Ce que partagent les champs d'un panneau à texte : quand prendre la saisie en compte, qui prend la main, et ce qu'on
//! demande d'ajouter.

use std::fmt::Debug;
use std::hash::Hash;

use eframe::egui::{Align, Button, Id, Layout, Response, TextEdit, Ui, vec2};

use crate::boite::fiche::{bouton_icone, gras};
use crate::icones::Icone;

/// Largeur (points) d'un champ de distance.
const LARGEUR_DE_LA_DISTANCE: f32 = 48.0;
/// Largeur (points) des champs « Annoncé à » et « Cartouche de la route ».
const LARGEUR_DU_CHAMP_EN_LIGNE: f32 = 110.0;

/// Ajouter ne valide rien : la ligne vide attend son nom. L'ajout est fait après la prise en compte de la frappe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ajout {
    /// Branche, registre, lame ou panneau.
    Partie,
    /// Destination de la couleur de rang `bloc` d'une branche ; 0 ailleurs.
    Destination { partie: usize, bloc: usize },
    /// Couleur d'une branche.
    Couleur { partie: usize },
}

/// Ce qui est arrivé aux champs d'un formulaire à cette image.
pub(super) struct Formulaire {
    /// De quoi nommer les champs : ils gardent la main d'un dessin au suivant.
    pub cle: (usize, usize),
    pub en_frappe: Option<Id>,
    pub frappe_modifiee: bool,
    pub a_valider: bool,
    /// Le premier champ de texte affiché prend la main.
    pub prendre_la_main: bool,
    pub ajout: Option<Ajout>,
}

impl Formulaire {
    pub fn id(&self, champ: impl Hash + Debug + Copy) -> Id {
        Id::unique(("panneau_texte", self.cle, champ))
    }

    pub fn suivre(&mut self, reponse: &Response) {
        if reponse.changed() {
            self.en_frappe = Some(reponse.id);
            self.frappe_modifiee = true;
        }
        self.a_valider |= reponse.lost_focus();
        if std::mem::take(&mut self.prendre_la_main) {
            reponse.request_focus();
        }
    }

    /// Un champ d'une ligne, sur la largeur `largeur`.
    pub fn champ(
        &mut self,
        ui: &mut Ui,
        champ: impl Hash + Debug + Copy,
        texte: &mut String,
        indication: &str,
        largeur: f32,
    ) {
        let saisie = TextEdit::singleline(texte)
            .id(self.id(champ))
            .hint_text(indication.to_owned())
            .desired_width(largeur);
        let reponse = ui.add(saisie);
        self.suivre(&reponse);
    }

    /// [`Self::champ`] laissé vide : absent.
    pub fn champ_facultatif(
        &mut self,
        ui: &mut Ui,
        champ: impl Hash + Debug + Copy,
        valeur: &mut Option<String>,
        indication: &str,
        largeur: f32,
    ) {
        let mut texte = valeur.clone().unwrap_or_default();
        self.champ(ui, champ, &mut texte, indication, largeur);
        *valeur = Some(texte).filter(|t| !t.is_empty());
    }

    /// Une ville : son nom, sa distance s'il y en a une et, si elle n'est pas seule, de quoi l'ôter ; vrai s'il faut
    /// l'ôter.
    pub fn destination(
        &mut self,
        ui: &mut Ui,
        (groupe, rang): (usize, usize),
        texte: &mut String,
        distance: Option<&mut Option<String>>,
        seule: bool,
    ) -> bool {
        let mut oter = false;
        // La main va au nom, pas à la distance ajoutée avant lui
        let main = std::mem::take(&mut self.prendre_la_main);
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !seule {
                    oter = bouton_icone(ui, Icone::Supprimer, "Ôter la ville").clicked();
                }
                if let Some(distance) = distance {
                    let cle = ("distance", groupe, rang);
                    self.champ_facultatif(ui, cle, distance, "km", LARGEUR_DE_LA_DISTANCE);
                }
                self.prendre_la_main = main;
                let cle = ("nom", groupe, rang);
                self.champ(ui, cle, texte, "Ville", f32::INFINITY);
            });
        });
        self.a_valider |= oter;
        oter
    }

    /// La case « Italique » d'une ville.
    pub fn italique(&mut self, ui: &mut Ui, (groupe, rang): (usize, usize), italique: &mut bool) {
        let case = ui.push_id(("italique", groupe, rang), |ui| {
            ui.checkbox(italique, "Italique")
                .on_hover_text("Pour une destination qui n'est pas une agglomération")
        });
        self.a_valider |= case.inner.changed();
    }

    /// Bouton d'ajout, grisé avec sa raison au maximum.
    pub fn bouton_d_ajout(
        &mut self,
        ui: &mut Ui,
        libelle: &str,
        ajout: Ajout,
        refus: Option<&str>,
    ) {
        // Sans portée propre : elle casserait le retour à la ligne des onglets
        let bouton = Button::new(libelle).min_size(vec2(0.0, ui.spacing().interact_size.y));
        let mut reponse = ui.add_enabled(refus.is_none(), bouton);
        if let Some(raison) = refus {
            reponse = reponse.on_disabled_hover_text(raison);
        }
        if reponse.clicked() {
            self.ajout = Some(ajout);
        }
    }

    /// « Annoncé à » ou « Cartouche de la route » : le libellé à gauche, le champ à droite.
    pub fn champ_en_ligne(
        &mut self,
        ui: &mut Ui,
        libelle: &str,
        texte: &mut String,
        indication: &str,
    ) {
        ui.horizontal(|ui| {
            ui.label(libelle);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                self.champ(ui, libelle, texte, indication, LARGEUR_DU_CHAMP_EN_LIGNE);
            });
        });
    }

    /// Le numéro qu'un cartouche porte au-dessus de l'ensemble ; vide : pas de cartouche.
    pub fn route(&mut self, ui: &mut Ui, route: &mut Option<String>) {
        let mut texte = route.clone().unwrap_or_default();
        // La main va aux villes, pas à ce champ qui les précède
        let main = std::mem::take(&mut self.prendre_la_main);
        let ligne = ui.scope(|ui| {
            self.champ_en_ligne(ui, "Cartouche de la route", &mut texte, "ex. D 974");
        });
        ligne.response.on_hover_text(
            "Le numéro, posé au-dessus de l'ensemble. Sa lettre donne la couleur : D jaune, N et A rouge, C blanc, \
             M bleu. Vide : pas de cartouche",
        );
        self.prendre_la_main = main;
        *route = Some(texte).filter(|t| !t.is_empty());
    }
}

/// Le titre d'une carte et, si on peut ôter sa partie, la corbeille ; vrai s'il faut l'ôter.
pub(super) fn titre_de_carte(ui: &mut Ui, texte: &str, corbeille: Option<&str>) -> bool {
    ui.horizontal(|ui| {
        ui.label(gras(texte));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            corbeille.is_some_and(|bulle| bouton_icone(ui, Icone::Supprimer, bulle).clicked())
        })
        .inner
    })
    .inner
}
