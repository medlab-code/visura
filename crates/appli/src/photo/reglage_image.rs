// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Luminosité et contraste de l'affichage de la photo (comme les curseurs du site d'origine) : valeurs en pour cent,
//! gardées d'une séance à l'autre, petit panneau de deux curseurs sous la barre du haut. Le calcul se fait dans le
//! shader (`photo.wgsl`) : seule la photo est concernée, ni les tracés ni l'interface.

use eframe::egui::{Align2, Area, Button, Frame, Id, Order, Pos2, Rect, Sense, Slider, Ui, vec2};

use crate::boite::fiche::reglage_au_libelle_de;
use crate::photo::barre_photo;

/// Bornes des curseurs, en pour cent (celles du site d'origine).
pub const MIN: u32 = 50;
pub const MAX: u32 = 150;
/// Valeur qui laisse la photo inchangée.
pub const NEUTRE: u32 = 100;
/// Clés des valeurs gardées dans le stockage de l'application (pour cent, texte).
pub const CLE_LUMINOSITE: &str = "luminosite";
pub const CLE_CONTRASTE: &str = "contraste";
/// Largeur du panneau, en points (valeur de départ, à ajuster à l'essai).
const LARGEUR_PANNEAU: f32 = 320.0;
const LARGEUR_LIBELLE: f32 = 78.0;
/// Écart entre le bouton de la barre et le panneau (valeur de départ, à ajuster à l'essai).
const ECART_PANNEAU: f32 = 6.0;
/// Place laissée à droite du curseur pour sa valeur (« 150 % »), en points (valeur de départ, à ajuster à l'essai).
const LARGEUR_VALEUR: f32 = 60.0;

/// Réglage de l'image et état du panneau.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReglageImage {
    /// Pour cent, de `MIN` à `MAX`.
    pub luminosite: u32,
    /// Pour cent, de `MIN` à `MAX`.
    pub contraste: u32,
    /// Le panneau est ouvert.
    pub ouvert: bool,
}

impl Default for ReglageImage {
    fn default() -> Self {
        Self {
            luminosite: NEUTRE,
            contraste: NEUTRE,
            ouvert: false,
        }
    }
}

impl ReglageImage {
    /// Réglage relu du stockage ; une valeur absente ou invalide vaut 100 %.
    pub fn lu(luminosite: Option<&str>, contraste: Option<&str>) -> Self {
        Self {
            luminosite: valeur_lue(luminosite),
            contraste: valeur_lue(contraste),
            ouvert: false,
        }
    }

    /// Au moins une valeur diffère de 100 %.
    pub fn modifie(&self) -> bool {
        self.luminosite != NEUTRE || self.contraste != NEUTRE
    }

    /// Luminosité et contraste en facteurs (1 = inchangé), tels que le shader les attend.
    pub fn facteurs(&self) -> [f32; 2] {
        [self.luminosite, self.contraste].map(|pour_cent| pour_cent as f32 / 100.0)
    }

    fn remettre(&mut self) {
        self.luminosite = NEUTRE;
        self.contraste = NEUTRE;
    }
}

/// Valeur gardée relue : un entier de `MIN` à `MAX`, sinon 100 %.
fn valeur_lue(texte: Option<&str>) -> u32 {
    texte
        .and_then(|t| t.trim().parse::<u32>().ok())
        .filter(|v| (MIN..=MAX).contains(v))
        .unwrap_or(NEUTRE)
}

/// Dessine le panneau s'il est ouvert, son coin haut droit sous `ancre`, et le referme par Échap ou par un clic hors
/// de lui et de `bouton`.
pub fn afficher(ui: &Ui, bouton: Rect, ancre: Pos2, reglage: &mut ReglageImage) {
    if !reglage.ouvert {
        return;
    }
    let contexte = ui.ctx();
    let reponse = Area::new(Id::unique("panneau_reglage_image"))
        .order(Order::Foreground)
        .pivot(Align2::RIGHT_TOP)
        .fixed_pos(ancre + vec2(0.0, ECART_PANNEAU))
        .sense(Sense::click_and_drag())
        .show(contexte, |ui| {
            Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_width(LARGEUR_PANNEAU);
                curseur(ui, "Luminosité", &mut reglage.luminosite);
                curseur(ui, "Contraste", &mut reglage.contraste);
                let taille = vec2(LARGEUR_PANNEAU, ui.spacing().interact_size.y);
                let clic = ui
                    .add_enabled_ui(reglage.modifie(), |ui| {
                        ui.add_sized(taille, Button::new("Remettre à 100 %"))
                    })
                    .inner
                    .clicked();
                if clic {
                    reglage.remettre();
                }
            });
        })
        .response;
    if barre_photo::doit_se_fermer(contexte, reponse.rect, bouton) {
        reglage.ouvert = false;
    }
}

/// Un curseur étiqueté de `MIN` à `MAX` % ; un double-clic le remet à 100 %.
fn curseur(ui: &mut Ui, nom: &str, valeur: &mut u32) {
    let reponse = reglage_au_libelle_de(ui, LARGEUR_LIBELLE, nom, |ui| {
        ui.spacing_mut().interact_size.x = LARGEUR_VALEUR;
        let place = LARGEUR_VALEUR + ui.spacing().item_spacing.x + 1.0;
        ui.spacing_mut().slider_width = ui.available_width() - place;
        ui.add(
            Slider::new(valeur, MIN..=MAX)
                .suffix(" %")
                .step_by(1.0)
                .trailing_fill(false),
        )
    })
    .inner;
    if reponse.double_clicked() {
        *valeur = NEUTRE;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn une_valeur_gardee_valide_est_reprise() {
        assert_eq!(valeur_lue(Some("120")), 120);
        assert_eq!(valeur_lue(Some(" 50 ")), MIN);
        assert_eq!(valeur_lue(Some("150")), MAX);
    }

    #[test]
    fn une_valeur_gardee_absente_invalide_ou_hors_bornes_vaut_cent() {
        for texte in [
            None,
            Some(""),
            Some("abc"),
            Some("-5"),
            Some("12,5"),
            Some("49"),
            Some("151"),
            Some("9999999999"),
        ] {
            assert_eq!(valeur_lue(texte), NEUTRE, "{texte:?}");
        }
    }

    #[test]
    fn le_reglage_est_modifie_si_une_valeur_differe_de_cent() {
        assert!(!ReglageImage::default().modifie());
        assert!(ReglageImage::lu(Some("80"), None).modifie());
        assert!(ReglageImage::lu(None, Some("101")).modifie());
    }

    #[test]
    fn les_facteurs_valent_un_a_cent_pour_cent() {
        assert_eq!(ReglageImage::default().facteurs(), [1.0, 1.0]);
        assert_eq!(
            ReglageImage::lu(Some("50"), Some("150")).facteurs(),
            [0.5, 1.5]
        );
    }

    #[test]
    fn remettre_rend_les_deux_valeurs_neutres() {
        let mut reglage = ReglageImage::lu(Some("70"), Some("130"));
        reglage.remettre();
        assert_eq!(reglage, ReglageImage::default());
    }
}
