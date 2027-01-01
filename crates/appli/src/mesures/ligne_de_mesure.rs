// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Fiche d'une mesure dans la liste de l'onglet « Mesures » : icône, nom, valeur en gras, précision, copie,
//! renommage et suppression.

use std::time::Duration;

use eframe::egui::{
    Align, CursorIcon, Id, Key, Label, Layout, Rect, RichText, Sense, TextEdit, Ui, UiBuilder, vec2,
};
use interface::theme;

use crate::boite::fiche::{bouton_icone, bouton_icone_ou_raison, fiche_selon, gras};
use crate::icones::Icone;
use crate::mesures::mesure_hauteur::Mesures;
use crate::mesures::valeur_mesuree::ValeurMesuree;

/// Largeur sous laquelle la précision passe sous la valeur.
const LARGEUR_POUR_LA_PRECISION: f32 = 340.0;
const DUREE_COPIE: f64 = 2.0;
const AIDE_RENOMMAGE: &str =
    "Nom de la mesure (vide : nom automatique). Entrée enregistre, Échap annule";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GenreMesure {
    Hauteur,
    Largeur,
    Carte,
}

#[derive(Clone, Debug)]
pub struct RenommageMesure {
    pub genre: GenreMesure,
    pub indice: usize,
    pub saisie: String,
    pub focus_demande: bool,
}

impl RenommageMesure {
    /// Renommage de la mesure, champ prérempli de son nom actuel.
    pub fn nouveau(genre: GenreMesure, indice: usize, nom: &str) -> Self {
        Self {
            genre,
            indice,
            saisie: nom.to_owned(),
            focus_demande: true,
        }
    }

    /// Donne à la mesure le nom saisi.
    pub fn valider(self, mesures: &mut Mesures) {
        match self.genre {
            GenreMesure::Hauteur => mesures.renommer(self.indice, &self.saisie),
            GenreMesure::Largeur => mesures.renommer_largeur(self.indice, &self.saisie),
            GenreMesure::Carte => mesures.renommer_carte(self.indice, &self.saisie),
        }
    }
}

pub struct LigneDeMesure<'a> {
    pub id: usize,
    pub icone: Icone,
    pub nom: &'a str,
    /// La valeur, ou ce qu'il reste à faire pour l'obtenir (vide si les détails suffisent).
    pub resultat: Result<&'a ValeurMesuree, &'a str>,
    /// Mesure courante : cadre bleu.
    pub choisie: bool,
    pub infobulle: Option<&'a str>,
    /// Un clic ouvre la mesure ; sinon la ligne ne réagit pas.
    pub ouvrable: bool,
    pub copiable: bool,
    pub copiee: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionDeMesure {
    /// Clic sur la ligne.
    Ouvrir,
    Copier,
    Renommer,
    Supprimer,
}

pub struct ReponseDeMesure {
    pub action: Option<ActionDeMesure>,
    pub survolee: bool,
}

/// Vrai pendant [`DUREE_COPIE`] secondes après la copie de cette mesure (même genre, indice et nom).
pub fn est_copiee(ui: &Ui, genre: GenreMesure, indice: usize, nom: &str) -> bool {
    let cle = Id::unique("mesures : copie");
    let maintenant = ui.input(|i| i.time);
    let etat: Option<(GenreMesure, usize, String, f64)> = ui.data(|d| d.get_temp(cle));
    let Some(reste) = etat
        .filter(|(g, i, n, _)| *g == genre && *i == indice && n == nom)
        .map(|(_, _, _, heure)| heure + DUREE_COPIE - maintenant)
        .filter(|&reste| reste > 0.0)
    else {
        return false;
    };
    ui.ctx()
        .request_repaint_after(Duration::from_secs_f64(reste));
    true
}

/// Copie `texte` dans le presse-papiers et mémorise la confirmation pour l'icône.
pub fn copier_avec_retour(ui: &Ui, genre: GenreMesure, indice: usize, nom: &str, texte: String) {
    let cle = Id::unique("mesures : copie");
    let maintenant = ui.input(|i| i.time);
    ui.ctx().copy_text(texte);
    ui.data_mut(|d| d.insert_temp(cle, (genre, indice, nom.to_owned(), maintenant)));
    ui.ctx().request_repaint();
}

/// Oublie la confirmation de copie (après suppression d'une mesure, pour ne pas décaler la coche).
pub fn effacer_retour_copie(ui: &Ui) {
    ui.data_mut(|d| d.remove::<(GenreMesure, usize, String, f64)>(Id::unique("mesures : copie")));
}

/// Valide le renommage en cours, s'il y en a un, avant une action qui change la liste ou ouvre un autre champ.
pub fn terminer_le_renommage(renommage: &mut Option<RenommageMesure>, mesures: &mut Mesures) {
    if let Some(en_cours) = renommage.take() {
        en_cours.valider(mesures);
    }
}

/// Affiche le champ de saisie en place de la ligne principale ; rend le nouveau nom validé.
pub fn afficher_renommage(
    ui: &mut Ui,
    nom_actuel: &str,
    choisie: bool,
    etat: &mut Option<RenommageMesure>,
) -> Option<String> {
    let mut valide = None;
    fiche_selon(ui, choisie, |ui| {
        let Some(en_cours) = etat.as_mut() else {
            return;
        };
        let champ = ui
            .add(
                TextEdit::singleline(&mut en_cours.saisie)
                    .desired_width(ui.available_width())
                    .hint_text(nom_actuel),
            )
            .on_hover_text(AIDE_RENOMMAGE);
        if en_cours.focus_demande {
            champ.request_focus();
            en_cours.focus_demande = false;
        }
        if champ.lost_focus() {
            let annule = ui.input(|i| i.key_pressed(Key::Escape));
            if let Some(fini) = etat.take()
                && !annule
            {
                valide = Some(fini.saisie);
            }
        }
    });
    valide
}

impl LigneDeMesure<'_> {
    /// La fiche, avec `details` sous la ligne principale.
    pub fn afficher(&self, ui: &mut Ui, details: impl FnOnce(&mut Ui)) -> ReponseDeMesure {
        let haut = ui.cursor().min;
        let mut action = None;
        fiche_selon(ui, self.choisie, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            action = self.ligne_principale(ui);
            self.suite(ui);
            details(ui);
        });
        let zone = Rect::from_min_max(haut, ui.min_rect().max);
        ReponseDeMesure {
            action,
            survolee: ui.rect_contains_pointer(zone),
        }
    }

    /// Icône, nom, valeur, copie, renommage et suppression ; un clic ailleurs ouvre la mesure.
    fn ligne_principale(&self, ui: &mut Ui) -> Option<ActionDeMesure> {
        let taille = vec2(ui.available_width(), ui.spacing().interact_size.y);
        let (zone, _) = ui.allocate_exact_size(taille, Sense::hover());
        // Avant le contenu : les boutons d'action posés par-dessus gardent leurs propres clics.
        let sens = if self.ouvrable {
            Sense::click()
        } else {
            Sense::hover()
        };
        let mut ligne = ui.interact(zone, Id::unique(("mesure", self.icone, self.id)), sens);
        if self.ouvrable {
            ligne = ligne.on_hover_cursor(CursorIcon::PointingHand);
        }
        if let Some(infobulle) = self.infobulle {
            ligne = ligne.on_hover_text(infobulle);
        }
        let mut contenu = ui.new_child(
            UiBuilder::new()
                .max_rect(zone)
                .layout(Layout::left_to_right(Align::Center)),
        );
        let ui = &mut contenu;
        let couleur = if self.choisie {
            theme::bleu_texte(ui)
        } else {
            ui.visuals().weak_text_color()
        };
        self.icone.afficher(ui, couleur);
        let bouton_action = ui
            .with_layout(Layout::right_to_left(Align::Center), |ui| {
                let supprimer = bouton_icone(ui, Icone::Supprimer, "Supprimer cette mesure");
                let renommer = bouton_icone(ui, Icone::Crayon, "Renommer cette mesure");
                let (icone_copie, aide_copie) = if self.copiee {
                    (Icone::Copie, "Mesure copiée")
                } else {
                    (Icone::Copier, "Copier la mesure et ses coordonnées")
                };
                let raison_copie = (!self.copiable).then_some("Aucune valeur à copier");
                let copier = bouton_icone_ou_raison(ui, icone_copie, aide_copie, raison_copie);
                if let Ok(valeur) = self.resultat {
                    if self.precision_sur_la_ligne(zone) {
                        texte(ui, RichText::new(&valeur.precision).small().weak());
                    }
                    texte(ui, gras(&valeur.valeur));
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(Label::new(gras(self.nom)).selectable(false).truncate());
                });
                if supprimer.clicked() {
                    Some(ActionDeMesure::Supprimer)
                } else if renommer.clicked() {
                    Some(ActionDeMesure::Renommer)
                } else if copier.clicked() {
                    Some(ActionDeMesure::Copier)
                } else {
                    None
                }
            })
            .inner;
        bouton_action.or_else(|| ligne.clicked().then_some(ActionDeMesure::Ouvrir))
    }

    fn precision_sur_la_ligne(&self, zone: Rect) -> bool {
        zone.width() >= LARGEUR_POUR_LA_PRECISION
    }

    /// Sous la ligne : la précision si elle n'y tenait pas, ou ce qu'il reste à faire.
    fn suite(&self, ui: &mut Ui) {
        let texte = match self.resultat {
            Ok(_) if self.precision_sur_la_ligne(ui.max_rect()) => return,
            Err("") => return,
            Ok(valeur) => valeur.precision.as_str(),
            Err(reste_a_faire) => reste_a_faire,
        };
        ui.add(Label::new(RichText::new(texte).small().weak()).wrap());
    }
}

/// Texte non sélectionnable : le clic va à la ligne.
fn texte(ui: &mut Ui, texte: RichText) {
    ui.add(Label::new(texte).selectable(false));
}

#[cfg(test)]
mod tests {
    use eframe::egui::{CentralPanel, Context, Event, Pos2, RawInput, pos2};

    use super::*;
    use crate::boite::boite_infos::essais::{centre_du_texte, clic};

    /// Action demandée par un clic en `cible` sur une fiche ; sans cible, la place du nom.
    fn cliquer(
        contexte: &Context,
        ouvrable: bool,
        cible: Option<Pos2>,
    ) -> (Option<ActionDeMesure>, Pos2, Rect) {
        let valeur = ValeurMesuree::en_metres(8.38, 0.12);
        let (mut action, mut nom, mut cadre) = (None, Pos2::ZERO, Rect::NOTHING);
        let images = match cible {
            None => vec![Vec::new()],
            Some(cible) => vec![
                vec![Event::PointerMoved(cible)],
                vec![clic(cible, true)],
                vec![clic(cible, false)],
            ],
        };
        for events in images {
            let entree = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 200.0))),
                events,
                ..RawInput::default()
            };
            let mut sortie = contexte.run_ui(entree, |ui| {
                CentralPanel::default().show(ui, |ui| {
                    let ligne = LigneDeMesure {
                        id: 0,
                        icone: Icone::Largeur,
                        nom: "Largeur 1",
                        resultat: Ok(&valeur),
                        choisie: false,
                        infobulle: None,
                        ouvrable,
                        copiable: true,
                        copiee: false,
                    };
                    action = action.or(ligne.afficher(ui, |_| {}).action);
                    cadre = ui.min_rect();
                });
            });
            sortie.textures_delta.clear();
            nom = centre_du_texte(&sortie.shapes, "Largeur 1");
        }
        (action, nom, cadre)
    }

    #[test]
    fn un_clic_ouvre_la_mesure_sauf_sur_les_boutons_d_action() {
        let contexte = Context::default();
        let (rien, nom, cadre) = cliquer(&contexte, true, None);
        assert_eq!(rien, None);
        assert_eq!(
            cliquer(&contexte, true, Some(nom)).0,
            Some(ActionDeMesure::Ouvrir)
        );
        let suppression = pos2(cadre.right() - 20.0, nom.y);
        assert_eq!(
            cliquer(&contexte, true, Some(suppression)).0,
            Some(ActionDeMesure::Supprimer)
        );
        let renommer = pos2(suppression.x - 28.0, nom.y);
        assert_eq!(
            cliquer(&contexte, true, Some(renommer)).0,
            Some(ActionDeMesure::Renommer)
        );
        let copier = pos2(renommer.x - 28.0, nom.y);
        assert_eq!(
            cliquer(&contexte, true, Some(copier)).0,
            Some(ActionDeMesure::Copier)
        );
    }

    #[test]
    fn une_ligne_qui_n_ouvre_rien_garde_sa_suppression() {
        let contexte = Context::default();
        let (_, nom, cadre) = cliquer(&contexte, false, None);
        assert_eq!(cliquer(&contexte, false, Some(nom)).0, None);
        let suppression = pos2(cadre.right() - 20.0, nom.y);
        let action = cliquer(&contexte, false, Some(suppression)).0;
        assert_eq!(action, Some(ActionDeMesure::Supprimer));
    }

    #[test]
    fn est_copiee_ne_decale_pas_sur_un_autre_nom_au_meme_indice() {
        let contexte = Context::default();
        let mut apres_copie = false;
        let mut autre_nom = false;
        let mut apres_effacement = false;
        contexte
            .run_ui(RawInput::default(), |ui| {
                copier_avec_retour(ui, GenreMesure::Hauteur, 1, "Hauteur 2", "txt".to_owned());
                apres_copie = est_copiee(ui, GenreMesure::Hauteur, 1, "Hauteur 2");
                autre_nom = est_copiee(ui, GenreMesure::Hauteur, 1, "Hauteur 3");
                effacer_retour_copie(ui);
                apres_effacement = est_copiee(ui, GenreMesure::Hauteur, 1, "Hauteur 2");
            })
            .textures_delta
            .clear();
        assert!(apres_copie);
        assert!(!autre_nom);
        assert!(!apres_effacement);
    }
}
