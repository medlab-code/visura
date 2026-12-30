// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Barre de lecture, toujours là en bas au centre de la photo : lire en arrière, lecture ou pause, lire en avant,
//! vitesse. Même style que la carte des dates. Dessin et clics seulement : l'état est dans `lecteur`.

use eframe::egui::{
    Align2, Color32, CursorIcon, FontId, Id, Painter, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2,
    vec2,
};

use crate::barre_sombre::{self, COTE, ESPACE, MARGE, REMBOURRAGE};
use crate::photo::commandes_photo::{largeur_occupee, zone_assez_grande};
use crate::photo::lecteur::{Commande, Lecteur, VITESSES};
use crate::photo::voisines::Sens;

/// Largeur du badge de vitesse.
const LARGEUR_VITESSE: f32 = 44.0;
/// Écart laissé entre la barre et les commandes de droite (valeur de départ, à ajuster à l'essai).
const ECART_COMMANDES: f32 = 16.0;

/// Hauteur de la barre, posée à `MARGE` du bas de la photo.
pub const HAUTEUR: f32 = COTE + 2.0 * REMBOURRAGE;

/// Ce que la barre a besoin de savoir de la lecture et de la photo.
pub struct Etat {
    /// Lecture en cours ou en pause ; `None` si elle est arrêtée.
    pub lecteur: Option<Lecteur>,
    /// Vitesse choisie, en photos par seconde.
    pub vitesse: u32,
    /// Il reste une photo à lire en arrière.
    pub arriere: bool,
    /// Il reste une photo à lire en avant.
    pub avant: bool,
}

impl Etat {
    /// La lecture tourne : elle n'est ni arrêtée ni en pause.
    fn en_lecture(&self) -> bool {
        self.lecteur.is_some_and(|lecteur| !lecteur.en_pause)
    }

    /// Le bouton peut-il agir ?
    fn actif(&self, commande: Commande) -> bool {
        match commande {
            Commande::Sens(Sens::Arriere) => self.arriere,
            Commande::Sens(Sens::Avant) => self.avant,
            Commande::Lecture => self.arriere || self.avant || self.en_lecture(),
            Commande::Vitesse | Commande::ChoisirVitesse(_) => true,
        }
    }

    /// Le bouton est-il bleu : celui du sens dans lequel la lecture tourne.
    fn allume(&self, commande: Commande) -> bool {
        self.en_lecture()
            && self
                .lecteur
                .is_some_and(|lecteur| commande == Commande::Sens(lecteur.sens))
    }

    fn aide(&self, commande: Commande) -> String {
        match commande {
            Commande::Sens(Sens::Arriere) => {
                "Lire en arrière (la barre d'espace suit ce sens)".to_owned()
            }
            Commande::Sens(Sens::Avant) => "Lire en avant".to_owned(),
            Commande::Lecture if !self.actif(commande) => {
                "Aucune autre photo dans la séquence".to_owned()
            }
            Commande::Lecture if self.en_lecture() => "Mettre en pause".to_owned(),
            Commande::Lecture if self.lecteur.is_some() => "Reprendre la lecture".to_owned(),
            Commande::Lecture => "Lire la séquence".to_owned(),
            Commande::Vitesse => format!("Vitesse : {} photo(s) par seconde", self.vitesse),
            Commande::ChoisirVitesse(vitesse) => format!("{vitesse} photo(s) par seconde"),
        }
    }
}

/// Emplacement de la barre et de ses boutons, dans l'ordre : lire en arrière, lecture, lire en avant, vitesse.
struct Disposition {
    barre: Rect,
    boutons: [(Commande, Rect); 4],
}

/// Emplacements dans la zone de la photo. La barre est centrée, et décalée si elle recouvrirait la carte des dates ou
/// les commandes ; `None` si la zone est trop petite ou s'il n'y a pas la place entre les deux.
fn disposition(zone: Rect, largeur_encart: f32) -> Option<Disposition> {
    if !zone_assez_grande(zone) {
        return None;
    }
    let largeur = 3.0 * COTE + LARGEUR_VITESSE + 3.0 * ESPACE + 2.0 * REMBOURRAGE;
    let plus_a_gauche = zone.left() + MARGE + largeur_encart + ESPACE;
    let plus_a_droite = zone.right() - largeur_occupee() - ECART_COMMANDES - largeur;
    if plus_a_droite < plus_a_gauche {
        return None;
    }
    let gauche = (zone.center().x - largeur / 2.0).clamp(plus_a_gauche, plus_a_droite);
    let barre = Rect::from_min_size(
        pos2(gauche, zone.bottom() - MARGE - HAUTEUR),
        vec2(largeur, HAUTEUR),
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
        ],
    })
}

/// Fond de la barre, à côté duquel se rangent les boutons qui l'accompagnent.
pub fn rectangle(zone: Rect, largeur_encart: f32) -> Option<Rect> {
    disposition(zone, largeur_encart).map(|disposition| disposition.barre)
}

/// Centre du bouton d'une commande, pour les essais.
#[cfg(test)]
pub fn centre_du_bouton(zone: Rect, largeur_encart: f32, commande: Commande) -> Option<Pos2> {
    disposition(zone, largeur_encart)?
        .boutons
        .iter()
        .find(|(autre, _)| *autre == commande)
        .map(|(_, rect)| rect.center())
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

/// Referme le sélecteur de vitesse quand la barre n'est plus affichée.
pub fn fermer_selecteur(ui: &Ui) {
    ui.data_mut(|d| d.insert_temp(Id::unique(ID_SELECTEUR_OUVERT), false));
}

/// Vrai si le pointeur est sur la barre, ou sur le sélecteur de vitesse ouvert.
pub fn pointeur_dessus(ui: &Ui, zone: Rect, largeur_encart: f32) -> bool {
    let position = ui.input(|i| i.pointer.interact_pos());
    let ouvert = ui.data(|d| {
        d.get_temp::<bool>(Id::unique(ID_SELECTEUR_OUVERT))
            .unwrap_or(false)
    });
    disposition(zone, largeur_encart)
        .zip(position)
        .is_some_and(|(disposition, position)| {
            disposition.barre.contains(position)
                || (ouvert && zone_du_selecteur(&disposition).contains(position))
        })
}

/// Dessine la barre ; retourne la commande sur laquelle l'utilisateur vient de cliquer.
pub fn afficher(ui: &Ui, zone: Rect, largeur_encart: f32, etat: &Etat) -> Option<Commande> {
    let disposition = disposition(zone, largeur_encart)?;
    let peintre = ui.painter_at(zone);
    barre_sombre::fond(&peintre, disposition.barre);
    // Sous les boutons : le fond de la barre garde clics et glissés.
    ui.interact(
        disposition.barre,
        Id::unique("barre_lecture"),
        Sense::click_and_drag(),
    );
    let mut demande = None;
    for (commande, rect) in disposition.boutons {
        let actif = etat.actif(commande);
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
            reponse.on_hover_text(etat.aide(commande))
        };
        let survole = actif && reponse.hovered();
        if survole {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        barre_sombre::fond_du_bouton(&peintre, rect, etat.allume(commande), survole);
        dessiner_icone(&peintre, commande, rect.center(), etat);
        if actif && reponse.clicked() {
            demande = Some(commande);
        }
    }
    if selecteur_ouvert(ui, &disposition) {
        demande = demande.or(afficher_selecteur(ui, &peintre, &disposition, etat.vitesse));
    }
    demande
}

/// Dessine le sélecteur de vitesse ouvert ; rend la vitesse choisie.
fn afficher_selecteur(
    ui: &Ui,
    peintre: &Painter,
    disposition: &Disposition,
    vitesse_choisie: u32,
) -> Option<Commande> {
    let badge = badge(disposition);
    let (fond, cases) = selecteur(disposition.barre, badge);
    barre_sombre::fond(peintre, fond);
    ui.interact(
        fond,
        Id::unique("selecteur_vitesse"),
        Sense::click_and_drag(),
    );
    let blanc = barre_sombre::encre(true);
    for (vitesse, case) in cases {
        let reponse = ui
            .interact(
                case,
                Id::unique(("selecteur_vitesse", vitesse)),
                Sense::click_and_drag(),
            )
            .on_hover_text(format!("{vitesse} photo(s) par seconde"));
        if reponse.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let choisie = vitesse == vitesse_choisie;
        barre_sombre::fond_du_bouton(peintre, case, choisie, reponse.hovered());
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

fn dessiner_icone(peintre: &Painter, commande: Commande, centre: Pos2, etat: &Etat) {
    let blanc = barre_sombre::encre(etat.actif(commande));
    match commande {
        Commande::Sens(Sens::Arriere) => {
            triangle(peintre, centre - vec2(4.0, 0.0), -1.0, blanc);
            triangle(peintre, centre + vec2(4.0, 0.0), -1.0, blanc);
        }
        Commande::Sens(Sens::Avant) => {
            triangle(peintre, centre - vec2(4.0, 0.0), 1.0, blanc);
            triangle(peintre, centre + vec2(4.0, 0.0), 1.0, blanc);
        }
        Commande::Lecture => dessiner_lecture(peintre, centre, etat.en_lecture(), blanc),
        Commande::Vitesse => {
            peintre.text(
                centre,
                Align2::CENTER_CENTER,
                format!("{}×", etat.vitesse),
                FontId::proportional(14.0),
                blanc,
            );
        }
        // Pas de bouton dans la barre : cases du sélecteur, dessinées à part.
        Commande::ChoisirVitesse(_) => {}
    }
}

/// Triangle plein centré en `centre`, pointe vers la droite (`sens` = 1) ou vers la gauche (`sens` = -1).
fn triangle(peintre: &Painter, centre: Pos2, sens: f32, couleur: Color32) {
    let points = [(-4.0, -6.0), (4.0, 0.0), (-4.0, 6.0)]
        .map(|(x, y)| centre + vec2(sens * x, y))
        .to_vec();
    peintre.add(Shape::convex_polygon(points, couleur, Stroke::NONE));
}

/// Deux barres quand la lecture tourne, sinon le triangle de lecture.
fn dessiner_lecture(peintre: &Painter, centre: Pos2, en_lecture: bool, couleur: Color32) {
    if !en_lecture {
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
    use std::time::Instant;

    use super::*;

    fn zone(largeur: f32) -> Rect {
        Rect::from_min_size(pos2(100.0, 50.0), vec2(largeur, 500.0))
    }

    #[test]
    fn la_barre_tient_dans_la_zone_sans_chevaucher_les_boutons() {
        let zone = zone(900.0);
        let disposition = disposition(zone, 0.0).expect("zone assez grande");
        assert!(zone.contains_rect(disposition.barre));
        assert!((disposition.barre.center().x - zone.center().x).abs() < 1e-3);
        for (i, (_, a)) in disposition.boutons.iter().enumerate() {
            assert!(disposition.barre.contains_rect(*a));
            for (_, b) in &disposition.boutons[i + 1..] {
                assert!(!a.intersects(*b));
            }
        }
    }

    #[test]
    fn la_barre_ne_recouvre_jamais_l_encart_ni_les_commandes() {
        for largeur in 300..=1400 {
            let zone = zone(largeur as f32);
            for encart in [0.0, 150.0, 400.0] {
                let Some(disposition) = disposition(zone, encart) else {
                    continue;
                };
                let barre = disposition.barre;
                assert!(barre.left() >= zone.left() + MARGE + encart + ESPACE - 1e-3);
                let commandes = zone.right() - largeur_occupee();
                assert!(barre.right() <= commandes - ECART_COMMANDES + 1e-3);
            }
        }
    }

    #[test]
    fn la_barre_s_ecarte_d_un_encart_large_ou_se_masque_faute_de_place() {
        let zone = zone(900.0);
        let barre = disposition(zone, 400.0).expect("zone assez grande").barre;
        assert!((barre.left() - (zone.left() + MARGE + 400.0 + ESPACE)).abs() < 1e-3);
        assert!(disposition(zone, 700.0).is_none());
    }

    #[test]
    fn le_selecteur_de_vitesse_monte_au_dessus_du_badge_dans_la_zone() {
        let zone = zone(900.0);
        let disposition = disposition(zone, 0.0).expect("zone assez grande");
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

    fn etat(lecteur: Option<Lecteur>, arriere: bool, avant: bool) -> Etat {
        Etat {
            lecteur,
            vitesse: 1,
            arriere,
            avant,
        }
    }

    #[test]
    fn un_bouton_sans_photo_a_lire_est_grise() {
        let arriere = Commande::Sens(Sens::Arriere);
        let avant = Commande::Sens(Sens::Avant);
        assert!(!etat(None, false, true).actif(arriere));
        assert!(etat(None, false, true).actif(avant));
        assert!(etat(None, true, false).actif(arriere));
        assert!(!etat(None, true, false).actif(avant));
        assert!(etat(None, true, false).actif(Commande::Lecture));
        assert!(!etat(None, false, false).actif(Commande::Lecture));
        // En lecture, on peut toujours mettre en pause.
        let lecteur = Lecteur::nouveau(Sens::Avant, 1, Instant::now());
        assert!(etat(Some(lecteur), false, false).actif(Commande::Lecture));
    }

    #[test]
    fn le_sens_n_est_bleu_que_pendant_la_lecture() {
        let avant = Commande::Sens(Sens::Avant);
        let mut lecteur = Lecteur::nouveau(Sens::Avant, 1, Instant::now());
        assert!(etat(Some(lecteur), true, true).allume(avant));
        assert!(!etat(Some(lecteur), true, true).allume(Commande::Sens(Sens::Arriere)));
        assert!(!etat(None, true, true).allume(avant));
        assert_eq!(
            etat(None, true, true).aide(Commande::Lecture),
            "Lire la séquence"
        );
        lecteur.basculer_pause(Instant::now());
        assert!(!etat(Some(lecteur), true, true).allume(avant));
        assert_eq!(
            etat(Some(lecteur), true, true).aide(Commande::Lecture),
            "Reprendre la lecture"
        );
    }

    #[test]
    fn la_barre_est_masquee_dans_une_zone_trop_petite() {
        assert!(disposition(zone(150.0), 0.0).is_none());
    }
}
