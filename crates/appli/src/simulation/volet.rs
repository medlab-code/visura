// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Le volet de l'étape « Présenter » : la photo d'origine à gauche d'un trait vertical, le projet à sa droite. La carte
//! graphique coupe le dessin au trait (`rendu`) ; ici, sa place, le glissement et les repères.

use eframe::egui::{Align2, Color32, CursorIcon, FontId, Id, Rect, Sense, Stroke, Ui, pos2, vec2};
use interface::theme;

use crate::simulation::etape::Etape;
use crate::simulation::{Simulation, amenagement::Affichage};

/// Demi-largeur (points) de la prise, autour du trait.
const DEMI_PRISE: f32 = 10.0;
/// Rayon (points) de la poignée ronde.
const RAYON_DE_POIGNEE: f32 = 22.0;
/// Le trait reste à cette distance (points) au moins des bords et du panneau.
const MARGE: f32 = 32.0;
/// Hauteur (points) des étiquettes sous le haut de la photo : sous les barres d'outils.
const HAUT_DES_ETIQUETTES: f32 = 72.0;
const ECART_DES_ETIQUETTES: f32 = 16.0;
const FOND_DES_ETIQUETTES: Color32 = Color32::from_black_alpha(170);
const OMBRE: Color32 = Color32::from_black_alpha(90);
const TRAIT_DE_LA_FLECHE: Color32 = Color32::from_gray(30);

/// Ce que montre l'étape « Présenter ».
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Comparaison {
    Avant,
    Volet,
    Apres,
}

/// L'état du volet, gardé le temps de la séance.
pub struct Volet {
    choisi: bool,
    /// Place du trait, en part de la largeur de la photo.
    place: f32,
    /// Place à laquelle la photo de cette image est coupée ; `None` : pas de volet à l'écran.
    pub coupe: Option<f32>,
}

impl Default for Volet {
    fn default() -> Self {
        Self {
            choisi: false,
            place: 0.5,
            coupe: None,
        }
    }
}

/// `place` ramenée là où le trait se saisit : à `MARGE` au moins de la droite, et à droite de `couvert` points pris par
/// le panneau à gauche.
fn borner(place: f32, largeur: f32, couvert: f32) -> f32 {
    let max = ((largeur - MARGE) / largeur).max(0.0);
    let min = ((couvert + MARGE) / largeur).min(max);
    place.clamp(min, max)
}

impl Simulation {
    pub fn comparaison(&self) -> Comparaison {
        match (self.affichage().projet_visible, self.volet.choisi) {
            (false, _) => Comparaison::Avant,
            (true, true) => Comparaison::Volet,
            (true, false) => Comparaison::Apres,
        }
    }

    pub fn choisir_la_comparaison(&mut self, comparaison: Comparaison) {
        self.volet.choisi = comparaison == Comparaison::Volet;
        let affichage = Affichage {
            projet_visible: comparaison != Comparaison::Avant,
            ..self.affichage()
        };
        if affichage != self.affichage() {
            self.regler_l_affichage(affichage);
        }
    }

    /// Le volet n'existe qu'à l'étape « Présenter ».
    pub fn volet_voulu(&self) -> bool {
        self.etape() == Etape::Presenter && self.comparaison() == Comparaison::Volet
    }
}

/// Place du trait à l'écran, et ce qu'il faut pour le saisir. `couvert` : bord droit du panneau flottant (points).
pub struct Trait {
    pub x: f32,
    zone: Rect,
    couvert: f32,
}

impl Trait {
    pub fn nouveau(simulation: &Simulation, zone: Rect, couvert: Option<f32>) -> Self {
        let couvert = couvert.map_or(0.0, |x| (x - zone.left()).max(0.0));
        let place = borner(simulation.volet.place, zone.width(), couvert);
        Self {
            x: zone.left() + place * zone.width(),
            zone,
            couvert: zone.left() + couvert,
        }
    }

    pub fn part(&self) -> f32 {
        (self.x - self.zone.left()) / self.zone.width()
    }

    /// Saisit le trait : le glisser le déplace, deux clics le remettent au milieu. Vrai si la souris est à lui, qui ne
    /// tourne alors pas la vue.
    pub fn saisir(&mut self, ui: &Ui, simulation: &mut Simulation) -> bool {
        let bande = Rect::from_center_size(
            pos2(self.x, self.zone.center().y),
            vec2(2.0 * DEMI_PRISE, self.zone.height()),
        );
        let poignee = Rect::from_center_size(
            pos2(self.x, self.zone.center().y),
            vec2(2.0 * RAYON_DE_POIGNEE, 2.0 * RAYON_DE_POIGNEE),
        );
        let reponse = ui
            .interact(bande, Id::unique("volet : trait"), Sense::click_and_drag())
            .union(ui.interact(
                poignee,
                Id::unique("volet : poignée"),
                Sense::click_and_drag(),
            ));
        let prise = reponse.dragged() || reponse.hovered() || reponse.is_pointer_button_down_on();
        if prise {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        let place = if reponse.double_clicked() {
            Some(0.5)
        } else {
            reponse
                .interact_pointer_pos()
                .filter(|_| reponse.dragged())
                .map(|p| (p.x - self.zone.left()) / self.zone.width())
        };
        if let Some(place) = place {
            let largeur = self.zone.width();
            simulation.volet.place = borner(place, largeur, self.couvert - self.zone.left());
            self.x = self.zone.left() + simulation.volet.place * largeur;
            ui.ctx().request_repaint();
        }
        prise
    }

    /// Le trait, sa poignée et les étiquettes « Avant » et « Après ».
    pub fn dessiner(&self, ui: &Ui) {
        let peintre = ui.painter_at(self.zone);
        let (haut, bas) = (self.zone.top(), self.zone.bottom());
        peintre.vline(self.x, haut..=bas, Stroke::new(5.0, OMBRE));
        peintre.vline(self.x, haut..=bas, Stroke::new(3.0, Color32::WHITE));
        let centre = pos2(self.x, self.zone.center().y);
        peintre.circle_filled(centre, RAYON_DE_POIGNEE + 2.0, OMBRE);
        peintre.circle_filled(centre, RAYON_DE_POIGNEE, Color32::WHITE);
        // « ↔ » dessinée : la police n'est pas sûre de l'avoir
        let trait_ = Stroke::new(2.0, TRAIT_DE_LA_FLECHE);
        let bout = vec2(10.0, 0.0);
        peintre.line_segment([centre - bout, centre + bout], trait_);
        for sens in [-1.0_f32, 1.0] {
            let pointe = centre + bout * sens;
            for dy in [-4.0, 4.0] {
                peintre.line_segment([pointe, pointe + vec2(-4.0 * sens, dy)], trait_);
            }
        }
        let y = haut + HAUT_DES_ETIQUETTES;
        let police = FontId::new(15.0, theme::famille_grasse());
        let etiquette = |texte: &str, x: f32, ancre: Align2| {
            let texte = peintre.layout_no_wrap(texte.to_owned(), police.clone(), Color32::WHITE);
            let fond = ancre.anchor_size(pos2(x, y), texte.size() + vec2(24.0, 10.0));
            // Trop près du trait ou du panneau : elle se tait
            let libre = fond.left() > self.couvert && fond.right() < self.zone.right();
            let du_bon_cote = fond.right() < self.x - 4.0 || fond.left() > self.x + 4.0;
            if libre && du_bon_cote {
                peintre.rect_filled(fond, 4.0, FOND_DES_ETIQUETTES);
                peintre.galley(fond.center() - texte.size() / 2.0, texte, Color32::WHITE);
            }
        };
        let gauche = self.couvert.max(self.zone.left()) + ECART_DES_ETIQUETTES;
        etiquette("Avant", gauche, Align2::LEFT_TOP);
        etiquette(
            "Après",
            self.zone.right() - ECART_DES_ETIQUETTES,
            Align2::RIGHT_TOP,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::essais::scene;

    #[test]
    fn le_volet_reste_atteignable_a_droite_du_panneau() {
        assert_eq!(borner(0.5, 1000.0, 0.0), 0.5);
        assert_eq!(borner(0.0, 1000.0, 0.0), 0.032);
        assert_eq!(borner(1.0, 1000.0, 0.0), 0.968);
        assert_eq!(borner(0.1, 1000.0, 380.0), 0.412);
        // Panneau plus large que la photo : le trait reste à droite
        assert_eq!(borner(0.5, 200.0, 400.0), 0.84);
    }

    #[test]
    fn le_volet_n_est_voulu_qu_a_la_presentation() {
        let (mut simulation, _) = scene();
        simulation.aller_a(Etape::Presenter);
        assert_eq!(simulation.comparaison(), Comparaison::Apres);
        simulation.choisir_la_comparaison(Comparaison::Volet);
        assert!(simulation.volet_voulu() && simulation.affichage().projet_visible);
        simulation.choisir_la_comparaison(Comparaison::Avant);
        assert!(!simulation.volet_voulu() && !simulation.affichage().projet_visible);
        simulation.choisir_la_comparaison(Comparaison::Volet);
        simulation.aller_a(Etape::Amenager);
        assert!(!simulation.volet_voulu());
        simulation.aller_a(Etape::Presenter);
        assert!(simulation.volet_voulu(), "le choix tient");
    }
}
