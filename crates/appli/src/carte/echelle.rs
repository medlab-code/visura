// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Barre d'échelle graphique affichée en bas à gauche de la carte.

use eframe::egui::{Align2, Color32, Painter, Rect, Stroke, TextStyle, Ui, Vec2, pos2, vec2};

use crate::barre_sombre;
use crate::carte::metres_par_point;

/// Espace minimal entre la barre d'échelle à gauche et l'attribution à droite.
const ECART_ATTRIBUTION: f32 = 8.0;
/// Largeur maximale (points) de la barre d'échelle.
const LONGUEUR_MAX_PX: f32 = 110.0;
/// Largeur minimale (points) de la barre d'échelle.
const LONGUEUR_MIN_PX: f32 = 28.0;
/// Largeur minimale de carte (points) pour afficher la barre d'échelle.
pub const LARGEUR_MIN_CARTE: f32 = 220.0;
/// Hauteur minimale de carte (points) pour afficher la barre d'échelle.
const HAUTEUR_MIN_CARTE: f32 = 120.0;
/// Largeur minimale à gauche pour ne pas déplacer la barre au-dessus de l'attribution.
const PLACE_MIN_A_GAUCHE: f32 = 72.0;
/// Hauteur de la coche aux deux extrémités du trait d'échelle.
const HAUTEUR_COCHE: f32 = 4.0;
const ECART_TEXTE_TRAIT: f32 = 3.0;
const REMBOURRAGE: Vec2 = vec2(8.0, 4.0);

/// Distance arrondie (1, 2, 5 × 10^n) et sa largeur exacte à l'écran.
#[derive(Clone, Debug, PartialEq)]
pub struct Echelle {
    pub longueur_px: f32,
    pub libelle: String,
}

/// Calcule une échelle lisible (1, 2 ou 5 × 10^n m) tenant dans `largeur_max_px` à la latitude et au zoom donnés.
pub fn calculer(latitude: f64, zoom: f64, largeur_max_px: f32) -> Option<Echelle> {
    let mpp = metres_par_point(latitude, zoom);
    if !mpp.is_finite() || mpp <= 0.0 || largeur_max_px < LONGUEUR_MIN_PX {
        return None;
    }
    let mut retenue = None;
    for puissance in 0..=6 {
        let facteur = 10.0_f64.powi(puissance);
        for multiple in [1.0, 2.0, 5.0] {
            let distance_m = multiple * facteur;
            let px = (distance_m / mpp) as f32;
            if px <= largeur_max_px {
                if px >= LONGUEUR_MIN_PX {
                    retenue = Some((distance_m, px));
                }
            } else {
                break;
            }
        }
    }
    let (distance_m, longueur_px) = retenue?;
    let libelle = if distance_m >= 1000.0 {
        format!("{} km", (distance_m / 1000.0).round() as u64)
    } else {
        format!("{} m", distance_m.round() as u64)
    };
    Some(Echelle {
        longueur_px,
        libelle,
    })
}

/// Dessine la barre d'échelle en bas à gauche de `zone` (ou au-dessus de `attribution` si la largeur manque).
/// Retourne sa hauteur prise en bas à gauche (0 si elle est placée au-dessus de l'attribution ou masquée).
pub fn afficher(ui: &Ui, zone: Rect, attribution: Rect, latitude: f64, zoom: f64) -> f32 {
    if !visible(zone) {
        return 0.0;
    }
    let place_gauche = attribution.left() - ECART_ATTRIBUTION - (zone.left() + barre_sombre::MARGE);
    let a_gauche = place_gauche >= PLACE_MIN_A_GAUCHE;
    let largeur_dispo = if a_gauche {
        place_gauche - 2.0 * REMBOURRAGE.x
    } else {
        zone.width() - 2.0 * barre_sombre::MARGE - 2.0 * REMBOURRAGE.x
    };
    let largeur_max = LONGUEUR_MAX_PX.min(zone.width() * 0.28).min(largeur_dispo);
    let Some(echelle) = calculer(latitude, zoom, largeur_max) else {
        return 0.0;
    };
    let peintre = ui.painter();
    let encre = barre_sombre::encre(true);
    let police = TextStyle::Small.resolve(ui.style());
    let texte = peintre.layout_no_wrap(echelle.libelle, police, encre);
    let largeur_utile = texte.size().x.max(echelle.longueur_px);
    let hauteur_utile = texte.size().y + ECART_TEXTE_TRAIT + HAUTEUR_COCHE;
    let taille = vec2(largeur_utile, hauteur_utile) + 2.0 * REMBOURRAGE;
    let fond = if a_gauche {
        Align2::LEFT_BOTTOM.anchor_size(
            zone.left_bottom() + vec2(barre_sombre::MARGE, -barre_sombre::MARGE),
            taille,
        )
    } else {
        Align2::RIGHT_BOTTOM.anchor_size(
            pos2(zone.right() - barre_sombre::MARGE, attribution.top() - 6.0),
            taille,
        )
    };
    barre_sombre::fond(peintre, fond);

    let x_texte = fond.center().x - texte.size().x * 0.5;
    let y_texte = fond.top() + REMBOURRAGE.y;
    peintre.galley(pos2(x_texte, y_texte), texte, encre);

    let x0 = fond.center().x - echelle.longueur_px * 0.5;
    let x1 = x0 + echelle.longueur_px;
    let y_bas = fond.bottom() - REMBOURRAGE.y;
    let y_haut = y_bas - HAUTEUR_COCHE;
    dessiner_trait(peintre, x0, x1, y_haut, y_bas, encre);
    if a_gauche {
        fond.height() + barre_sombre::MARGE + 6.0
    } else {
        0.0
    }
}

/// Vrai si la carte est assez grande pour afficher la barre d'échelle sans gêner.
pub fn visible(zone: Rect) -> bool {
    zone.width() >= LARGEUR_MIN_CARTE && zone.height() >= HAUTEUR_MIN_CARTE
}

fn dessiner_trait(peintre: &Painter, x0: f32, x1: f32, y_haut: f32, y_bas: f32, encre: Color32) {
    let trait_ = Stroke::new(1.5, encre);
    peintre.hline(x0..=x1, y_bas, trait_);
    peintre.vline(x0, y_haut..=y_bas, trait_);
    peintre.vline(x1, y_haut..=y_bas, trait_);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn echelle_choisit_un_palier_metrique_propre() {
        let zoom17 = calculer(47.0, 17.0, 110.0).expect("échelle à z17");
        assert!(zoom17.longueur_px >= LONGUEUR_MIN_PX && zoom17.longueur_px <= 110.0);
        assert!(zoom17.libelle.ends_with(" m"));

        let zoom10 = calculer(47.0, 10.0, 110.0).expect("échelle à z10");
        assert!(zoom10.longueur_px >= LONGUEUR_MIN_PX && zoom10.longueur_px <= 110.0);
        assert!(zoom10.libelle.ends_with(" km"));
    }

    #[test]
    fn echelle_refuse_une_place_trop_etroite() {
        assert_eq!(calculer(47.0, 17.0, 15.0), None);
        assert!(!visible(Rect::from_min_size(
            pos2(0.0, 0.0),
            vec2(180.0, 200.0)
        )));
    }
}
