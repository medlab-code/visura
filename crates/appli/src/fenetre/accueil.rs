// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Écran d'accueil : planche de Visura, présentation et avertissement de pré-version, à valider pour accéder à l'interface.

use eframe::egui::{
    Area, Color32, Context, Frame, Id, Image, Label, Margin, Order, Rect, RichText, Sense, Shadow,
    Theme, Ui, UiBuilder, Vec2, ViewportCommand, include_image, pos2, vec2,
};
use interface::theme;

use crate::fenetre::partage::FENETRE_MIN;
use crate::fenetre::presentation;

/// Fond de `assets/planche-accueil-nuit.svg`, pour que l'image se fonde dans la fenêtre.
const FOND: Color32 = Color32::from_rgb(0x1f, 0x1f, 0x1f);
const TAILLE_PLANCHE: Vec2 = vec2(720.0, 460.0);
/// Part de la planche dans la plus petite fenêtre d'ouverture : la fenêtre tient sur un écran de portable.
const ECHELLE_A_L_OUVERTURE: f32 = 0.8;
/// Présentation, sous la planche : elle sert à centrer l'ensemble.
const TAILLE_PRESENTATION: Vec2 = vec2(450.0, 98.0);
/// Espace entre la présentation et l'avertissement.
const ESPACE: f32 = 20.0;
const LARGEUR_AVERTISSEMENT: f32 = 360.0;
/// Hauteur de l'avertissement, marges comprises : elle sert à centrer l'ensemble.
const HAUTEUR_AVERTISSEMENT: f32 = 206.0;
const MARGE: i8 = 20;
const COTE_ICONE: f32 = 36.0;
/// Marge autour de l'accueil.
const MARGE_FENETRE: f32 = 24.0;
/// Hauteur de ce qui suit la planche.
const HAUTEUR_SOUS_LA_PLANCHE: f32 = TAILLE_PRESENTATION.y + ESPACE + HAUTEUR_AVERTISSEMENT;
/// Plus petite fenêtre à l'ouverture : la planche un peu réduite et ce qui la suit, avec une marge, sans être plus étroite que la
/// plus petite fenêtre permise ensuite ([`FENETRE_MIN`]).
pub const TAILLE_MIN_OUVERTURE: Vec2 = vec2(
    (TAILLE_PLANCHE.x + 2.0 * MARGE_FENETRE).max(FENETRE_MIN.x),
    ECHELLE_A_L_OUVERTURE * TAILLE_PLANCHE.y + HAUTEUR_SOUS_LA_PLANCHE + 2.0 * MARGE_FENETRE,
);
/// Hauteur laissée à la barre de titre et à la barre des tâches, qui cacheraient sinon le bouton sur un petit écran.
const HAUTEUR_BARRES: f32 = 96.0;

/// Affiche l'écran d'accueil ; seul son bouton le ferme.
pub fn afficher(contexte: &Context, ouvert: &mut bool) {
    if !*ouvert {
        return;
    }
    let fenetre = contexte.content_rect();
    if contexte.cumulative_frame_nr() == 0 {
        agrandir_si_trop_petite(contexte, fenetre.size());
    }
    Area::new(Id::unique("accueil"))
        .order(Order::Foreground)
        .fixed_pos(fenetre.min)
        .show(contexte, |ui| {
            // La planche est sombre : l'avertissement l'est aussi, quel que soit le thème.
            ui.set_visuals(contexte.style_of(Theme::Dark).visuals.clone());
            // Occupe toute la fenêtre : les clics n'atteignent pas la carte dessous.
            ui.allocate_rect(fenetre, Sense::click());
            ui.painter().rect_filled(fenetre, 0.0, FOND);

            let planche = rect_planche(fenetre);
            ui.put(
                planche,
                Image::new(include_image!(
                    "../../../../assets/planche-accueil-nuit.svg"
                )),
            );
            let zone = Rect::from_min_size(
                pos2(
                    fenetre.center().x - 0.5 * TAILLE_PRESENTATION.x,
                    planche.bottom(),
                ),
                TAILLE_PRESENTATION,
            );
            ui.scope_builder(UiBuilder::new().max_rect(zone), |ui| {
                ui.vertical_centered(presentation::afficher)
            });
            let largeur = LARGEUR_AVERTISSEMENT + 2.0 * f32::from(MARGE);
            let avertissement = Rect::from_min_size(
                pos2(fenetre.center().x - 0.5 * largeur, zone.bottom() + ESPACE),
                vec2(largeur, HAUTEUR_AVERTISSEMENT),
            );
            let compris = ui
                .scope_builder(
                    UiBuilder::new().max_rect(avertissement),
                    afficher_avertissement,
                )
                .inner;
            if compris {
                *ouvert = false;
                ui.ctx().request_repaint();
            }
        });
}

/// Agrandit la fenêtre si elle a été laissée trop petite à la séance précédente.
fn agrandir_si_trop_petite(contexte: &Context, fenetre: Vec2) {
    let ecran = contexte.input(|i| i.viewport().monitor_size);
    let voulue = taille_a_l_ouverture(fenetre, ecran);
    if voulue != fenetre {
        contexte.send_viewport_cmd(ViewportCommand::InnerSize(voulue));
    }
}

/// Taille de la fenêtre portée au besoin à [`TAILLE_MIN_OUVERTURE`], dans la limite de l'écran s'il est connu.
fn taille_a_l_ouverture(fenetre: Vec2, ecran: Option<Vec2>) -> Vec2 {
    let place = ecran.map_or(Vec2::INFINITY, |ecran| ecran - vec2(0.0, HAUTEUR_BARRES));
    fenetre.max(TAILLE_MIN_OUVERTURE.min(place))
}

/// Planche réduite au besoin pour laisser la place de ce qui la suit, l'ensemble centré dans la fenêtre.
fn rect_planche(fenetre: Rect) -> Rect {
    let reste = HAUTEUR_SOUS_LA_PLANCHE;
    let place = fenetre.height() - reste - 2.0 * MARGE_FENETRE;
    let echelle = (fenetre.width() / TAILLE_PLANCHE.x)
        .min(place.max(160.0) / TAILLE_PLANCHE.y)
        .min(1.0);
    let taille = TAILLE_PLANCHE * echelle;
    let haut = fenetre.top() + (0.5 * (fenetre.height() - taille.y - reste)).max(0.0);
    Rect::from_min_size(pos2(fenetre.center().x - 0.5 * taille.x, haut), taille)
}

/// Avertissement de pré-version ; rend vrai s'il est validé.
fn afficher_avertissement(ui: &mut Ui) -> bool {
    Frame::window(ui.style())
        .shadow(Shadow::NONE)
        .inner_margin(Margin::same(MARGE))
        .show(ui, |ui| {
            ui.set_width(LARGEUR_AVERTISSEMENT);
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.vertical_centered(|ui| {
                theme::icone_attention(ui, COTE_ICONE);
                ui.add_space(10.0);
                ui.label(
                    RichText::new("Démonstrateur en pré-version")
                        .text_style(theme::style_valeur_moyenne()),
                );
                ui.add_space(6.0);
                ui.add(Label::new("Ne pas utiliser pour des cas réels.").wrap());
            });
            ui.add_space(18.0);
            theme::bouton_principal(ui, "J'ai compris").clicked()
        })
        .inner
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRAND_ECRAN: Option<Vec2> = Some(vec2(1920.0, 1080.0));

    #[test]
    fn la_plus_petite_fenetre_contient_la_planche_reduite_et_ce_qui_la_suit() {
        let fenetre = Rect::from_min_size(pos2(0.0, 0.0), TAILLE_MIN_OUVERTURE);
        let planche = rect_planche(fenetre);
        let voulue = ECHELLE_A_L_OUVERTURE * TAILLE_PLANCHE;
        assert!((planche.size() - voulue).length() < 1e-3);
        let bas = planche.bottom() + HAUTEUR_SOUS_LA_PLANCHE;
        assert!((planche.top() - MARGE_FENETRE).abs() < 1e-3);
        assert!((fenetre.bottom() - bas - MARGE_FENETRE).abs() < 1e-3);
    }

    #[test]
    fn une_fenetre_trop_petite_est_agrandie_une_grande_est_gardee() {
        let petite = vec2(500.0, 400.0);
        assert_eq!(
            taille_a_l_ouverture(petite, GRAND_ECRAN),
            TAILLE_MIN_OUVERTURE
        );
        assert_eq!(taille_a_l_ouverture(petite, None), TAILLE_MIN_OUVERTURE);
        let grande = vec2(1600.0, 900.0);
        assert_eq!(taille_a_l_ouverture(grande, GRAND_ECRAN), grande);
    }

    #[test]
    fn sur_un_petit_ecran_la_fenetre_laisse_la_place_des_barres() {
        // 1920 × 1080 affiché à 150 %.
        let taille = taille_a_l_ouverture(vec2(500.0, 400.0), Some(vec2(1280.0, 720.0)));
        assert_eq!(taille, vec2(TAILLE_MIN_OUVERTURE.x, 720.0 - HAUTEUR_BARRES));
    }
}
