// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Style commun des barres et des étiquettes sombres posées sur la photo et sur la carte : mêmes fond, coins, tailles et
//! couleurs partout, quel que soit le thème, pour rester lisibles sur l'image.

use eframe::egui::{Color32, Painter, Rect};
use interface::requeteur::MARGE_CARTE;
use interface::theme;

/// Côté d'un bouton carré, en points.
pub const COTE: f32 = 32.0;
/// Côté d'une icône : plus grande que dans la boîte d'informations, le fond étant une photo.
pub const COTE_ICONE: f32 = 22.0;
/// Trait des icônes dessinées au pinceau, celui des icônes de [`COTE_ICONE`].
pub const TRAIT: f32 = 1.7;
/// Espace entre deux boutons.
pub const ESPACE: f32 = 4.0;
/// Marge entre une barre et ses boutons.
pub const REMBOURRAGE: f32 = 6.0;
/// Marge entre une barre et le bord de la photo.
pub const MARGE: f32 = MARGE_CARTE;
const RAYON: f32 = 8.0;
const RAYON_BOUTON: f32 = 6.0;

/// Fond d'une barre ou d'une étiquette.
pub fn fond(peintre: &Painter, rect: Rect) {
    peintre.rect_filled(rect, RAYON, Color32::from_black_alpha(165));
}

/// Fond d'un bouton : bleu s'il est allumé, éclairci sous le pointeur.
pub fn fond_du_bouton(peintre: &Painter, rect: Rect, allume: bool, survole: bool) {
    if allume {
        peintre.rect_filled(rect, RAYON_BOUTON, theme::COULEUR_ACTION);
    }
    if survole {
        peintre.rect_filled(rect, RAYON_BOUTON, Color32::from_white_alpha(45));
    }
}

/// Fond d'un bouton allumé en permanence : gris clair, sans couleur, pour ne pas attirer l'œil sur la photo.
pub fn fond_allume_discret(peintre: &Painter, rect: Rect) {
    peintre.rect_filled(rect, RAYON_BOUTON, Color32::from_white_alpha(50));
}

/// Couleur de l'icône ou du texte d'un bouton, atténuée s'il ne peut pas agir.
pub fn encre(actif: bool) -> Color32 {
    Color32::from_white_alpha(if actif { 235 } else { 80 })
}
