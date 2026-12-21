// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Place de la carte et de la photo, et les boutons de la carte qui les échangent ou détachent la carte.

use eframe::egui::{Button, Pos2, Response, Shape, Stroke, Ui, vec2};

/// Clé de la disposition dans le stockage de l'application (voir [`Disposition::en_chaine`]).
pub const CLE_DISPOSITION: &str = "disposition";

/// Où sont la carte et la photo ; la boîte d'informations reste en bas de la colonne de droite.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Disposition {
    /// Photo en grand, carte dans la colonne.
    #[default]
    Normale,
    /// Carte en grand, photo dans la colonne.
    Echangee,
    /// Photo en grand, carte dans sa propre fenêtre.
    Detachee,
}

impl Disposition {
    const TOUTES: [Self; 3] = [Self::Normale, Self::Echangee, Self::Detachee];

    /// Disposition où la carte et la photo ont changé de place (sans effet sur une carte détachée).
    pub fn echangee(self) -> Self {
        match self {
            Self::Normale => Self::Echangee,
            Self::Echangee => Self::Normale,
            Self::Detachee => Self::Detachee,
        }
    }

    /// Détache la carte, ou la remet au-dessus du panneau si elle l'est déjà.
    pub fn detachee(self) -> Self {
        match self {
            Self::Detachee => Self::Normale,
            Self::Normale | Self::Echangee => Self::Detachee,
        }
    }

    pub fn en_chaine(self) -> &'static str {
        match self {
            Self::Normale => "normale",
            Self::Echangee => "echangee",
            Self::Detachee => "detachee",
        }
    }

    /// Disposition normale pour une valeur inconnue.
    pub fn depuis_chaine(chaine: &str) -> Self {
        Self::TOUTES
            .into_iter()
            .find(|disposition| disposition.en_chaine() == chaine)
            .unwrap_or_default()
    }
}

/// Bouton « échanger la carte et la photo » (deux flèches opposées), enfoncé quand elles le sont ; vrai s'il vient
/// d'être cliqué.
pub fn bouton_echange(ui: &mut Ui, disposition: Disposition) -> bool {
    let echangee = disposition == Disposition::Echangee;
    // Bouton sans texte : les flèches sont dessinées par-dessus.
    let hauteur = ui.spacing().interact_size.y.max(24.0);
    let bouton = Button::selectable(echangee, "").min_size(vec2(34.0, hauteur));
    let reponse = ui
        .add_enabled(disposition != Disposition::Detachee, bouton)
        .on_hover_text(if echangee {
            "Remettre la carte au-dessus du panneau et la photo en grand"
        } else {
            "Échanger la carte et la photo (place et taille)"
        })
        .on_disabled_hover_text("La carte est déjà dans sa propre fenêtre");
    let trait_ = trait_d_icone(ui, &reponse, echangee);
    let centre = reponse.rect.center();
    for sens in [1.0, -1.0] {
        // Flèche du haut vers la droite, flèche du bas vers la gauche.
        let point = |x: f32, y: f32| -> Pos2 { centre + sens * vec2(x, y) };
        let bout = point(8.0, -3.5);
        let segments = [point(-7.0, -3.5), point(4.5, -7.0), point(4.5, 0.0)];
        for depart in segments {
            ui.painter().line_segment([depart, bout], trait_);
        }
    }
    reponse.clicked()
}

/// Bouton « détacher la carte » (un cadre et une flèche qui en sort), enfoncé quand elle l'est ; vrai s'il vient d'être
/// cliqué.
pub fn bouton_detacher(ui: &mut Ui, disposition: Disposition) -> bool {
    let detachee = disposition == Disposition::Detachee;
    let hauteur = ui.spacing().interact_size.y.max(24.0);
    let bouton = Button::selectable(detachee, "").min_size(vec2(34.0, hauteur));
    let reponse = ui.add(bouton).on_hover_text(if detachee {
        "Remettre la carte dans la fenêtre principale"
    } else {
        "Détacher la carte dans une fenêtre à part (second écran)"
    });
    let trait_ = trait_d_icone(ui, &reponse, detachee);
    let centre = reponse.rect.center();
    let ligne = |points: &[(f32, f32)]| {
        let points = points.iter().map(|&(x, y)| centre + vec2(x, y)).collect();
        ui.painter().add(Shape::line(points, trait_));
    };
    ligne(&[
        (-1.0, -5.0),
        (-7.0, -5.0),
        (-7.0, 7.0),
        (5.0, 7.0),
        (5.0, 1.0),
    ]);
    ligne(&[(-1.0, 1.0), (7.0, -7.0)]);
    ligne(&[(2.0, -7.0), (7.0, -7.0), (7.0, -2.0)]);
    reponse.clicked()
}

/// Trait des icônes, à la couleur du texte du bouton.
fn trait_d_icone(ui: &Ui, reponse: &Response, enfonce: bool) -> Stroke {
    let visuels = ui.style().interact_selectable(reponse, enfonce);
    let couleur = visuels.text_color();
    Stroke::new(
        1.8,
        if reponse.enabled() {
            couleur
        } else {
            couleur.gamma_multiply(0.4)
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn echanger_deux_fois_remet_la_carte_a_sa_place() {
        let normale = Disposition::default();
        assert_eq!(normale.echangee(), Disposition::Echangee);
        assert_eq!(normale.echangee().echangee(), normale);
    }

    #[test]
    fn la_carte_detachee_revient_au_dessus_du_panneau() {
        for depart in [Disposition::Normale, Disposition::Echangee] {
            let detachee = depart.detachee();
            assert_eq!(detachee, Disposition::Detachee);
            assert_eq!(detachee.echangee(), detachee, "rien à échanger");
            assert_eq!(detachee.detachee(), Disposition::Normale);
        }
    }

    #[test]
    fn la_disposition_est_relue_et_une_valeur_inconnue_est_normale() {
        for disposition in Disposition::TOUTES {
            assert_eq!(
                Disposition::depuis_chaine(disposition.en_chaine()),
                disposition
            );
        }
        assert_eq!(Disposition::depuis_chaine("?"), Disposition::Normale);
    }
}
