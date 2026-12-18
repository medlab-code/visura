// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Barre de lecture en bas au centre de la photo, visible seulement pendant la lecture ou la pause : lire en arrière,
//! pause ou reprise, lire en avant, vitesse, arrêt. Même style que la carte des dates. Dessin et clics seulement :
//! l'état est dans `lecteur`.

use eframe::egui::{
    Align2, Color32, CursorIcon, FontId, Id, Painter, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2,
    vec2,
};

use crate::commandes_photo::{RAYON_COINS, largeur_occupee, zone_assez_grande};
use crate::lecteur::{Commande, Lecteur, VITESSES};
use crate::voisines::Sens;

/// Côté d'un bouton.
const COTE: f32 = 30.0;
/// Largeur du badge de vitesse.
const LARGEUR_VITESSE: f32 = 44.0;
const ESPACE: f32 = 4.0;
const REMBOURRAGE: f32 = 6.0;
/// Marge entre la barre et le bas de la photo (celle de la carte des dates).
const MARGE: f32 = 12.0;
/// Largeur laissée libre à gauche pour la carte des dates, au moins ; la barre tient compte de l'encart réel s'il est
/// plus large (valeur de départ, à ajuster à l'essai).
const RESERVE_GAUCHE: f32 = 260.0;
/// Écart laissé entre la barre et les commandes de droite (valeur de départ, à ajuster à l'essai).
const ECART_COMMANDES: f32 = 16.0;
const BLEU_SENS: Color32 = Color32::from_rgba_premultiplied(34, 76, 144, 150);

/// Emplacement de la barre et de ses boutons, dans l'ordre : lire en arrière, pause, lire en avant, vitesse, arrêt.
struct Disposition {
    barre: Rect,
    boutons: [(Commande, Rect); 5],
}

/// Emplacements dans la zone de la photo ; `None` si la zone est trop petite. La barre est centrée, et décalée si elle
/// recouvrirait la carte des dates ou le panneau de commandes.
fn disposition(zone: Rect, commandes_depliees: bool, largeur_encart: f32) -> Option<Disposition> {
    if !zone_assez_grande(zone) {
        return None;
    }
    let largeur = 3.0 * COTE + LARGEUR_VITESSE + COTE + 4.0 * ESPACE + 2.0 * REMBOURRAGE;
    let hauteur = COTE + 2.0 * REMBOURRAGE;
    let plus_a_gauche = zone.left() + MARGE + RESERVE_GAUCHE.max(largeur_encart + ESPACE);
    let reserve_droite = largeur_occupee(commandes_depliees) + ECART_COMMANDES;
    let plus_a_droite = zone.right() - reserve_droite - largeur;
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

/// Sélecteur de vitesse, en colonne au-dessus du badge de vitesse `badge` posé dans la barre `barre` : son fond et une
/// case par vitesse, la plus lente en bas.
fn selecteur(barre: Rect, badge: Rect) -> (Rect, Vec<(u32, Rect)>) {
    let bas = barre.top() - ESPACE - REMBOURRAGE;
    let cases: Vec<(u32, Rect)> = VITESSES
        .iter()
        .enumerate()
        .map(|(rang, vitesse)| {
            let haut = bas - (rang as f32 + 1.0) * COTE - rang as f32 * ESPACE;
            let case = Rect::from_min_size(pos2(badge.left(), haut), vec2(badge.width(), COTE));
            (*vitesse, case)
        })
        .collect();
    let haut = cases.last().map_or(bas, |(_, case)| case.top());
    let fond =
        Rect::from_min_max(pos2(badge.left(), haut), pos2(badge.right(), bas)).expand(REMBOURRAGE);
    (fond, cases)
}

/// Badge de vitesse de la disposition.
fn badge(disposition: &Disposition) -> Rect {
    disposition
        .boutons
        .iter()
        .find(|(commande, _)| *commande == Commande::Vitesse)
        .map(|(_, rect)| *rect)
        .expect("la barre a un badge de vitesse")
}

/// Zone qui garde le sélecteur ouvert une fois qu'il l'est : le badge, le sélecteur et l'écart entre eux.
fn zone_du_selecteur(disposition: &Disposition) -> Rect {
    let badge = badge(disposition);
    selecteur(disposition.barre, badge).0.union(badge)
}

/// Clé, dans la mémoire d'egui, de l'état du sélecteur de vitesse à l'image précédente.
const ID_SELECTEUR_OUVERT: &str = "selecteur_vitesse_ouvert";

/// Le sélecteur de vitesse s'ouvre au survol du badge et reste ouvert tant que le pointeur est sur le badge ou sur lui.
fn selecteur_ouvert(ui: &Ui, disposition: &Disposition) -> bool {
    let id = Id::unique(ID_SELECTEUR_OUVERT);
    let position = ui.input(|i| i.pointer.hover_pos());
    let deja_ouvert = ui.data(|d| d.get_temp::<bool>(id).unwrap_or(false));
    let sur_badge = position.is_some_and(|p| badge(disposition).contains(p));
    let dans_la_zone = position.is_some_and(|p| zone_du_selecteur(disposition).contains(p));
    let ouvert = sur_badge || (deja_ouvert && dans_la_zone);
    ui.data_mut(|d| d.insert_temp(id, ouvert));
    ouvert
}

/// Vrai si le pointeur est sur la barre, ou sur le sélecteur de vitesse ouvert.
pub fn pointeur_dessus(ui: &Ui, zone: Rect, commandes_depliees: bool, largeur_encart: f32) -> bool {
    let position = ui.input(|i| i.pointer.interact_pos());
    let ouvert = ui.data(|d| {
        d.get_temp::<bool>(Id::unique(ID_SELECTEUR_OUVERT))
            .unwrap_or(false)
    });
    disposition(zone, commandes_depliees, largeur_encart)
        .zip(position)
        .is_some_and(|(disposition, position)| {
            disposition.barre.contains(position)
                || (ouvert && zone_du_selecteur(&disposition).contains(position))
        })
}

/// Vrai si le bouton de sens `commande` a une photo à lire dans son sens (`arriere`, `avant` : il y en a une).
fn sens_possible(commande: Commande, arriere: bool, avant: bool) -> bool {
    match commande {
        Commande::Sens(Sens::Arriere) => arriere,
        Commande::Sens(Sens::Avant) => avant,
        _ => true,
    }
}

/// Dessine la barre ; retourne la commande sur laquelle l'utilisateur vient de cliquer. `arriere` et `avant` disent
/// s'il reste une photo dans chaque sens : sinon le bouton de ce sens est grisé.
pub fn afficher(
    ui: &Ui,
    zone: Rect,
    lecteur: &Lecteur,
    (commandes_depliees, largeur_encart): (bool, f32),
    (arriere, avant): (bool, bool),
) -> Option<Commande> {
    let disposition = disposition(zone, commandes_depliees, largeur_encart)?;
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
        let actif = sens_possible(commande, arriere, avant);
        let sens = if actif {
            Sense::click_and_drag()
        } else {
            Sense::hover()
        };
        let reponse = ui.interact(rect, Id::unique(("barre_lecture", commande)), sens);
        // Le badge de vitesse n'a pas d'infobulle : elle cacherait le sélecteur qu'il ouvre.
        let reponse = if commande == Commande::Vitesse {
            reponse
        } else {
            reponse.on_hover_text(aide(commande, lecteur))
        };
        if actif && reponse.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            peintre.rect_filled(rect, 6.0, Color32::from_white_alpha(45));
        }
        if commande == Commande::Sens(lecteur.sens) {
            peintre.rect_filled(rect, 6.0, BLEU_SENS);
        }
        dessiner_icone(&peintre, commande, rect, lecteur, actif);
        if actif && reponse.clicked() {
            demande = Some(commande);
        }
    }
    if selecteur_ouvert(ui, &disposition) {
        demande = demande.or(afficher_selecteur(ui, &peintre, &disposition, lecteur));
    }
    demande
}

/// Dessine le sélecteur de vitesse ouvert ; rend la vitesse choisie.
fn afficher_selecteur(
    ui: &Ui,
    peintre: &Painter,
    disposition: &Disposition,
    lecteur: &Lecteur,
) -> Option<Commande> {
    let badge = badge(disposition);
    let (fond, cases) = selecteur(disposition.barre, badge);
    peintre.rect_filled(fond, RAYON_COINS, Color32::from_black_alpha(150));
    ui.interact(
        fond,
        Id::unique("selecteur_vitesse"),
        Sense::click_and_drag(),
    );
    let blanc = Color32::from_white_alpha(235);
    for (vitesse, case) in cases {
        let reponse = ui
            .interact(
                case,
                Id::unique(("selecteur_vitesse", vitesse)),
                Sense::click_and_drag(),
            )
            .on_hover_text(format!("{vitesse} photo(s) par seconde"));
        if vitesse == lecteur.vitesse() {
            peintre.rect_filled(case, 6.0, BLEU_SENS);
        }
        if reponse.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            peintre.rect_filled(case, 6.0, Color32::from_white_alpha(45));
        }
        peintre.text(
            case.center(),
            Align2::CENTER_CENTER,
            format!("{vitesse}×"),
            FontId::proportional(14.0),
            blanc,
        );
        if reponse.clicked() {
            return Some(Commande::ChoisirVitesse(vitesse));
        }
    }
    None
}

fn aide(commande: Commande, lecteur: &Lecteur) -> String {
    match commande {
        Commande::Sens(Sens::Arriere) => "Lire en arrière".to_owned(),
        Commande::Sens(Sens::Avant) => "Lire en avant".to_owned(),
        Commande::Lecture if lecteur.en_pause => "Reprendre la lecture (Entrée)".to_owned(),
        Commande::Lecture => "Mettre en pause (Entrée)".to_owned(),
        Commande::Vitesse => format!("Vitesse : {} photo(s) par seconde", lecteur.vitesse()),
        Commande::ChoisirVitesse(vitesse) => format!("{vitesse} photo(s) par seconde"),
        Commande::Arreter => "Arrêter la lecture".to_owned(),
    }
}

fn dessiner_icone(
    peintre: &Painter,
    commande: Commande,
    rect: Rect,
    lecteur: &Lecteur,
    actif: bool,
) {
    let centre = rect.center();
    let blanc = Color32::from_white_alpha(if actif { 235 } else { 70 });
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
        // Pas de bouton dans la barre : cases du sélecteur, dessinées à part.
        Commande::ChoisirVitesse(_) => {}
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
        let disposition = disposition(zone, true, 0.0).expect("zone assez grande");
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
        let barre = disposition(zone, true, 0.0)
            .expect("zone assez grande")
            .barre;
        assert!(barre.left() >= zone.left() + MARGE + RESERVE_GAUCHE);
        assert!(barre.right() <= zone.right() - largeur_occupee(true) - ECART_COMMANDES);
        // Commandes repliées : la barre peut aller plus à droite.
        let repliees = disposition(zone, false, 0.0)
            .expect("zone assez grande")
            .barre;
        assert!(repliees.right() <= zone.right() - largeur_occupee(false) - ECART_COMMANDES);
        // Zone étroite : la barre ne passe pas sur la carte des dates.
        let etroite = self::zone(450.0);
        let barre = disposition(etroite, true, 0.0)
            .expect("zone assez grande")
            .barre;
        assert!(barre.left() >= etroite.left() + MARGE + RESERVE_GAUCHE);
    }

    #[test]
    fn la_barre_s_ecarte_d_un_encart_plus_large_que_la_reserve() {
        let zone = zone(900.0);
        let barre = disposition(zone, true, 400.0)
            .expect("zone assez grande")
            .barre;
        assert!(barre.left() >= zone.left() + MARGE + 400.0);
    }

    #[test]
    fn le_selecteur_de_vitesse_monte_au_dessus_du_badge_dans_la_zone() {
        let zone = zone(900.0);
        let disposition = disposition(zone, true, 0.0).expect("zone assez grande");
        let badge = badge(&disposition);
        let (fond, cases) = selecteur(disposition.barre, badge);
        assert_eq!(cases.len(), VITESSES.len());
        assert!(zone.contains_rect(fond));
        assert!(fond.bottom() < disposition.barre.top());
        for (i, (vitesse, case)) in cases.iter().enumerate() {
            assert_eq!(*vitesse, VITESSES[i]);
            assert!(fond.contains_rect(*case));
            assert!((case.center().x - badge.center().x).abs() < 1e-3);
            // La plus lente en bas : chaque vitesse est au-dessus de la précédente.
            if let Some((_, plus_lente)) = i.checked_sub(1).map(|j| cases[j]) {
                assert!(case.bottom() < plus_lente.top());
            }
        }
    }

    #[test]
    fn un_bouton_de_sens_est_grise_sans_photo_dans_son_sens() {
        let arriere = Commande::Sens(Sens::Arriere);
        let avant = Commande::Sens(Sens::Avant);
        assert!(!sens_possible(arriere, false, true));
        assert!(sens_possible(avant, false, true));
        assert!(sens_possible(arriere, true, false));
        assert!(!sens_possible(avant, true, false));
        assert!(sens_possible(Commande::Lecture, false, false));
    }

    #[test]
    fn la_barre_est_masquee_dans_une_zone_trop_petite() {
        assert!(disposition(zone(150.0), true, 0.0).is_none());
    }
}
