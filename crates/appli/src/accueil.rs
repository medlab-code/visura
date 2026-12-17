// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Écran d'accueil : planche de Visura et avertissement de pré-version, à valider pour accéder à l'interface.

use eframe::egui::{
    Area, Color32, Context, Frame, Id, Image, Label, Margin, Order, Rect, RichText, Sense, Shadow,
    Theme, Ui, UiBuilder, Vec2, include_image, pos2, vec2,
};
use interface::theme;

/// Fond de `assets/planche-accueil-nuit.svg`, pour que l'image se fonde dans la fenêtre.
const FOND: Color32 = Color32::from_rgb(0x1f, 0x1f, 0x1f);
const TAILLE_PLANCHE: Vec2 = vec2(720.0, 460.0);
/// Espace entre la planche et l'avertissement.
const ESPACE: f32 = 12.0;
const LARGEUR_AVERTISSEMENT: f32 = 360.0;
/// Hauteur de l'avertissement, marges comprises : elle sert à centrer l'ensemble.
const HAUTEUR_AVERTISSEMENT: f32 = 206.0;
const MARGE: i8 = 20;
const COTE_ICONE: f32 = 36.0;

/// Affiche l'écran d'accueil ; seul son bouton le ferme.
pub fn afficher(contexte: &Context, ouvert: &mut bool) {
    if !*ouvert {
        return;
    }
    let fenetre = contexte.content_rect();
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
                Image::new(include_image!("../../../assets/planche-accueil-nuit.svg")),
            );
            let largeur = LARGEUR_AVERTISSEMENT + 2.0 * f32::from(MARGE);
            let avertissement = Rect::from_min_size(
                pos2(
                    fenetre.center().x - 0.5 * largeur,
                    planche.bottom() + ESPACE,
                ),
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

/// Planche réduite au besoin pour laisser la place de l'avertissement, l'ensemble centré dans la fenêtre.
fn rect_planche(fenetre: Rect) -> Rect {
    let reste = ESPACE + HAUTEUR_AVERTISSEMENT;
    let echelle = (fenetre.width() / TAILLE_PLANCHE.x)
        .min((fenetre.height() - reste).max(160.0) / TAILLE_PLANCHE.y)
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
