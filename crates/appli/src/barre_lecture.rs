// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Barre de lecture en bas au centre de la photo, visible seulement pendant la lecture ou la pause : lire en arrière,
//! pause ou reprise, lire en avant, vitesse, arrêt. Même style que la carte des dates. Dessin et clics seulement :
//! l'état est dans `lecteur`.

use eframe::egui::{
    Align2, Color32, CursorIcon, FontId, Id, Painter, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2,
    vec2,
};

use crate::commandes_photo::{RAYON_COINS, zone_assez_grande};
use crate::lecteur::{Commande, Lecteur};
use crate::voisines::Sens;

/// Côté d'un bouton.
const COTE: f32 = 30.0;
/// Largeur du badge de vitesse.
const LARGEUR_VITESSE: f32 = 44.0;
const ESPACE: f32 = 4.0;
const REMBOURRAGE: f32 = 6.0;
/// Marge entre la barre et le bas de la photo (celle de la carte des dates).
const MARGE: f32 = 12.0;
/// Largeur laissée libre à gauche pour la carte des dates (valeur de départ, à ajuster à l'essai).
const RESERVE_GAUCHE: f32 = 260.0;
/// Largeur laissée libre à droite pour le panneau de commandes.
const RESERVE_DROITE: f32 = 150.0;
const BLEU_SENS: Color32 = Color32::from_rgba_premultiplied(34, 76, 144, 150);

/// Emplacement de la barre et de ses boutons, dans l'ordre : lire en arrière, pause, lire en avant, vitesse, arrêt.
struct Disposition {
    barre: Rect,
    boutons: [(Commande, Rect); 5],
}

/// Emplacements dans la zone de la photo ; `None` si la zone est trop petite. La barre est centrée, et décalée si elle
/// recouvrirait la carte des dates ou le panneau de commandes.
fn disposition(zone: Rect) -> Option<Disposition> {
    if !zone_assez_grande(zone) {
        return None;
    }
    let largeur = 3.0 * COTE + LARGEUR_VITESSE + COTE + 4.0 * ESPACE + 2.0 * REMBOURRAGE;
    let hauteur = COTE + 2.0 * REMBOURRAGE;
    let plus_a_gauche = zone.left() + MARGE + RESERVE_GAUCHE;
    let plus_a_droite = zone.right() - RESERVE_DROITE - largeur;
    let gauche =
        (zone.center().x - largeur / 2.0).clamp(plus_a_gauche, plus_a_droite.max(plus_a_gauche));
    let barre = Rect::from_min_size(
        pos2(gauche, zone.bottom() - MARGE - hauteur),
        vec2(largeur, hauteur),
    );
    let mut x = barre.left() + REMBOURRAGE;
    let mut case = |largeur_case: f32| {
        let rect =
            Rect::from_min_size(pos2(x, barre.top() + REMBOURRAGE), vec2(largeur_case, COTE));
        x += largeur_case + ESPACE;
        rect
    };
    Some(Disposition {
        barre,
        boutons: [
            (Commande::Sens(Sens::Arriere), case(COTE)),
            (Commande::Lecture, case(COTE)),
            (Commande::Sens(Sens::Avant), case(COTE)),
            (Commande::Vitesse, case(LARGEUR_VITESSE)),
            (Commande::Arreter, case(COTE)),
        ],
    })
}

/// Vrai si le pointeur est sur la barre.
pub fn pointeur_dessus(ui: &Ui, zone: Rect) -> bool {
    let position = ui.input(|i| i.pointer.interact_pos());
    disposition(zone)
        .zip(position)
        .is_some_and(|(disposition, position)| disposition.barre.contains(position))
}

/// Dessine la barre ; retourne la commande sur laquelle l'utilisateur vient de cliquer.
pub fn afficher(ui: &Ui, zone: Rect, lecteur: &Lecteur) -> Option<Commande> {
    let disposition = disposition(zone)?;
    let peintre = ui.painter_at(zone);
    peintre.rect_filled(
        disposition.barre,
        RAYON_COINS,
        Color32::from_black_alpha(150),
    );
    // Sous les boutons : le fond de la barre garde clics et glissés.
    ui.interact(
        disposition.barre,
        Id::unique("barre_lecture"),
        Sense::click_and_drag(),
    );
    let mut demande = None;
    for (commande, rect) in disposition.boutons {
        let reponse = ui
            .interact(
                rect,
                Id::unique(("barre_lecture", commande)),
                Sense::click_and_drag(),
            )
            .on_hover_text(aide(commande, lecteur));
        if reponse.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            peintre.rect_filled(rect, 6.0, Color32::from_white_alpha(45));
        }
        if commande == Commande::Sens(lecteur.sens) {
            peintre.rect_filled(rect, 6.0, BLEU_SENS);
        }
        dessiner_icone(&peintre, commande, rect, lecteur);
        if reponse.clicked() {
            demande = Some(commande);
        }
    }
    demande
}

fn aide(commande: Commande, lecteur: &Lecteur) -> String {
    match commande {
        Commande::Sens(Sens::Arriere) => "Lire en arrière".to_owned(),
        Commande::Sens(Sens::Avant) => "Lire en avant".to_owned(),
        Commande::Lecture if lecteur.en_pause => "Reprendre la lecture (Entrée)".to_owned(),
        Commande::Lecture => "Mettre en pause (Entrée)".to_owned(),
        Commande::Vitesse => format!(
            "Vitesse : {} photo(s) par seconde (cliquer pour changer)",
            lecteur.vitesse()
        ),
        Commande::Arreter => "Arrêter la lecture".to_owned(),
    }
}

fn dessiner_icone(peintre: &Painter, commande: Commande, rect: Rect, lecteur: &Lecteur) {
    let centre = rect.center();
    let blanc = Color32::from_white_alpha(235);
    match commande {
        Commande::Sens(Sens::Arriere) => {
            triangle(peintre, centre - vec2(4.0, 0.0), -1.0, blanc);
            triangle(peintre, centre + vec2(4.0, 0.0), -1.0, blanc);
        }
        Commande::Sens(Sens::Avant) => {
            triangle(peintre, centre - vec2(4.0, 0.0), 1.0, blanc);
            triangle(peintre, centre + vec2(4.0, 0.0), 1.0, blanc);
        }
        Commande::Lecture => dessiner_lecture(peintre, centre, lecteur.en_pause, blanc),
        Commande::Vitesse => {
            peintre.text(
                centre,
                Align2::CENTER_CENTER,
                format!("{}×", lecteur.vitesse()),
                FontId::proportional(14.0),
                blanc,
            );
        }
        Commande::Arreter => {
            let trait_ = Stroke::new(2.0, blanc);
            peintre.line_segment([centre + vec2(-5.0, -5.0), centre + vec2(5.0, 5.0)], trait_);
            peintre.line_segment([centre + vec2(-5.0, 5.0), centre + vec2(5.0, -5.0)], trait_);
        }
    }
}

/// Triangle plein centré en `centre`, pointe vers la droite (`sens` = 1) ou vers la gauche (`sens` = -1).
fn triangle(peintre: &Painter, centre: Pos2, sens: f32, couleur: Color32) {
    let points = [(-4.0, -6.0), (4.0, 0.0), (-4.0, 6.0)]
        .map(|(x, y)| centre + vec2(sens * x, y))
        .to_vec();
    peintre.add(Shape::convex_polygon(points, couleur, Stroke::NONE));
}

/// Triangle de lecture quand la lecture est en pause, deux barres quand elle tourne.
fn dessiner_lecture(peintre: &Painter, centre: Pos2, en_pause: bool, couleur: Color32) {
    if en_pause {
        triangle(peintre, centre, 1.0, couleur);
        return;
    }
    for decalage in [-4.0, 4.0] {
        let barre = Rect::from_center_size(centre + vec2(decalage, 0.0), vec2(4.0, 13.0));
        peintre.rect_filled(barre, 1.0, couleur);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zone(largeur: f32) -> Rect {
        Rect::from_min_size(pos2(100.0, 50.0), vec2(largeur, 500.0))
    }

    #[test]
    fn la_barre_tient_dans_la_zone_sans_chevaucher_les_boutons() {
        let zone = zone(900.0);
        let disposition = disposition(zone).expect("zone assez grande");
        assert!(zone.contains_rect(disposition.barre));
        for (i, (_, a)) in disposition.boutons.iter().enumerate() {
            assert!(disposition.barre.contains_rect(*a));
            for (_, b) in &disposition.boutons[i + 1..] {
                assert!(!a.intersects(*b));
            }
        }
    }

    #[test]
    fn la_barre_laisse_la_place_de_la_carte_des_dates_et_du_panneau() {
        let zone = zone(900.0);
        let barre = disposition(zone).expect("zone assez grande").barre;
        assert!(barre.left() >= zone.left() + MARGE + RESERVE_GAUCHE);
        assert!(barre.right() <= zone.right() - RESERVE_DROITE);
        // Zone étroite : la barre ne passe pas sur la carte des dates.
        let etroite = self::zone(450.0);
        let barre = disposition(etroite).expect("zone assez grande").barre;
        assert!(barre.left() >= etroite.left() + MARGE + RESERVE_GAUCHE);
    }

    #[test]
    fn la_barre_est_masquee_dans_une_zone_trop_petite() {
        assert!(disposition(zone(150.0)).is_none());
    }
}
