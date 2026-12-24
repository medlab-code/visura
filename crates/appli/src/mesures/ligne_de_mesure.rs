// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Fiche d'une mesure dans la liste de l'onglet « Mesures » : icône, nom, valeur en gras, précision, suppression.

use eframe::egui::{
    Align, CursorIcon, Id, Label, Layout, Rect, RichText, Sense, Ui, UiBuilder, vec2,
};
use interface::theme;

use crate::boite::fiche::{bouton_icone, fiche_selon, gras};
use crate::icones::Icone;
use crate::mesures::valeur_mesuree::ValeurMesuree;

/// Largeur sous laquelle la précision passe sous la valeur.
const LARGEUR_POUR_LA_PRECISION: f32 = 340.0;

pub struct LigneDeMesure<'a> {
    pub icone: Icone,
    pub nom: &'a str,
    /// La valeur, ou ce qu'il reste à faire pour l'obtenir (vide si les détails suffisent).
    pub resultat: Result<&'a ValeurMesuree, &'a str>,
    /// Mesure courante : cadre bleu.
    pub choisie: bool,
    pub infobulle: Option<&'a str>,
    /// Un clic ouvre la mesure ; sinon la ligne ne réagit pas.
    pub ouvrable: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionDeMesure {
    /// Clic sur la ligne.
    Ouvrir,
    Supprimer,
}

pub struct ReponseDeMesure {
    pub action: Option<ActionDeMesure>,
    pub survolee: bool,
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

    /// Icône, nom, valeur et suppression ; un clic ailleurs que sur la suppression ouvre la mesure.
    fn ligne_principale(&self, ui: &mut Ui) -> Option<ActionDeMesure> {
        let taille = vec2(ui.available_width(), ui.spacing().interact_size.y);
        let (zone, _) = ui.allocate_exact_size(taille, Sense::hover());
        // Avant le contenu : le bouton de suppression, posé par-dessus, garde ses propres clics.
        let sens = if self.ouvrable {
            Sense::click()
        } else {
            Sense::hover()
        };
        let mut ligne = ui.interact(zone, Id::unique(("mesure", self.nom)), sens);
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
        let supprimer = ui
            .with_layout(Layout::right_to_left(Align::Center), |ui| {
                let supprimer = bouton_icone(ui, Icone::Supprimer, "Supprimer cette mesure");
                if let Ok(valeur) = self.resultat {
                    if self.precision_sur_la_ligne(zone) {
                        texte(ui, RichText::new(&valeur.precision).small().weak());
                    }
                    texte(ui, gras(&valeur.valeur));
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(Label::new(gras(self.nom)).selectable(false).truncate());
                });
                supprimer.clicked()
            })
            .inner;
        if supprimer {
            Some(ActionDeMesure::Supprimer)
        } else {
            ligne.clicked().then_some(ActionDeMesure::Ouvrir)
        }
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
                        icone: Icone::Largeur,
                        nom: "Largeur 1",
                        resultat: Ok(&valeur),
                        choisie: false,
                        infobulle: None,
                        ouvrable,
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
    fn un_clic_ouvre_la_mesure_sauf_sur_la_suppression() {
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
}
