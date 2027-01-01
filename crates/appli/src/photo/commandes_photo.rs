// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Commandes posées sur la photo, en bas à droite : une colonne d'un bouton de large, en deux panneaux.
//!   En haut : la boussole (un clic revient face au cap de la photo), puis « Suivre le cap » (fond gris clair quand il est
//!   allumé). Aucune couleur : toujours visibles, elles ne doivent pas distraire de la photo.
//!   En bas, dans le coin : photo suivante (flèche haut), puis photo précédente (flèche bas).
//! Les quarts de tour, le demi-tour, le zoom et le plein écran n'ont pas de bouton ici : ils se donnent au clavier. La
//! lecture est dans `barre_lecture`.
//! Les icônes sont dessinées au pinceau : la boussole tourne avec le cap regardé.

use std::f32::consts::PI;

use eframe::egui::{
    Color32, CursorIcon, Id, Painter, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2,
};

use crate::barre_sombre::{self, COTE, ESPACE, MARGE, REMBOURRAGE};
use crate::photo::voisines::Sens;

/// Hauteur de zone sous laquelle les commandes sont masquées.
pub const HAUTEUR_MIN_ZONE: f32 = 240.0;
/// Largeur de zone sous laquelle les commandes sont masquées.
const LARGEUR_MIN_ZONE: f32 = 200.0;
const RAYON_BOUSSOLE: f32 = 11.0;
/// Écart entre les deux panneaux de la colonne.
const ECART_PANNEAUX: f32 = 8.0;
/// Épaisseur des flèches avant/arrière, plus soutenue que celle des autres icônes de la colonne.
const TRAIT_FLECHE: f32 = 2.6;

/// Ce que l'utilisateur demande à la vue, par une commande ou par le clavier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ordre {
    QuartGauche,
    QuartDroite,
    DemiTour,
    /// Zoom avant : touches + et =, sans bouton.
    ZoomPlus,
    /// Zoom arrière : touche −, sans bouton.
    ZoomMoins,
    PleinEcran,
    Suivante,
    Precedente,
    /// Interrupteur : chaque nouvelle photo s'ouvre face à son cap.
    SuivreLeCap,
    /// Ramener la vue face au cap de la photo (clic sur la boussole).
    FaceAuCap,
}

/// Ce que les commandes ont besoin de savoir de la photo.
pub struct Etat {
    /// La photo est affichée (ni en chargement, ni en erreur).
    pub affichable: bool,
    pub a_360: bool,
    pub a_cap: bool,
    /// Cap regardé, en radians depuis le nord.
    pub cap_regarde: f64,
    /// L'interrupteur « Suivre le cap » est allumé.
    pub suivre_le_cap: bool,
    /// La photo a une suivante dans la séquence.
    pub a_suivante: bool,
    /// La photo a une précédente dans la séquence.
    pub a_precedente: bool,
    /// La visionneuse est coupée en deux : la photo de départ reste affichée.
    pub vue_partagee: bool,
}

impl Etat {
    /// Le bouton peut-il agir, et sinon, pourquoi ; sinon, son infobulle.
    fn aide(&self, ordre: Ordre) -> Result<&'static str, &'static str> {
        // Passer à une autre photo reste possible pendant le chargement : on peut enchaîner.
        match ordre {
            Ordre::Suivante | Ordre::Precedente if self.vue_partagee => {
                Err("La photo reste affichée : fermez d'abord celle de droite (Échap)")
            }
            Ordre::SuivreLeCap => Ok(if self.suivre_le_cap {
                "Suivre le cap : chaque nouvelle photo s'ouvre face à sa direction de prise de vue (C) — activé"
            } else {
                "Suivre le cap : chaque nouvelle photo s'ouvre face à sa direction de prise de vue (C)"
            }),
            Ordre::Suivante if !self.a_suivante => Err(Sens::Avant.bout_de_sequence()),
            Ordre::Suivante => {
                Ok("Photo suivante (flèche haut, ou espace sauf en lecture arrière)")
            }
            Ordre::Precedente if !self.a_precedente => Err(Sens::Arriere.bout_de_sequence()),
            Ordre::Precedente => Ok("Photo précédente (flèche bas)"),
            Ordre::FaceAuCap if !self.affichable => Err("Aucune photo à afficher"),
            Ordre::FaceAuCap if !self.a_360 => Err("Cette photo n'est pas panoramique"),
            Ordre::FaceAuCap if !self.a_cap => Err("Cette photo n'a pas de cap"),
            Ordre::FaceAuCap => Ok("Revenir face au cap de la photo"),
            Ordre::QuartGauche
            | Ordre::QuartDroite
            | Ordre::DemiTour
            | Ordre::ZoomPlus
            | Ordre::ZoomMoins
            | Ordre::PleinEcran => unreachable!("ordres sans bouton"),
        }
    }
}

/// Emplacement des deux panneaux (fonds) et de chaque bouton.
pub struct Disposition {
    panneaux: [Rect; 2],
    boutons: [(Ordre, Rect); 4],
}

impl Disposition {
    /// Les deux panneaux et l'écart entre eux.
    fn colonne(&self) -> Rect {
        let [haut, bas] = self.panneaux;
        haut.union(bas)
    }
}

/// La zone de la photo est assez grande pour des commandes posées dessus.
pub fn zone_assez_grande(zone: Rect) -> bool {
    zone.height() >= HAUTEUR_MIN_ZONE && zone.width() >= LARGEUR_MIN_ZONE
}

/// Largeur d'un panneau, d'une colonne de boutons.
fn largeur_panneau() -> f32 {
    COTE + 2.0 * REMBOURRAGE
}

/// Largeur prise à droite de la zone par les commandes, marge comprise.
pub fn largeur_occupee() -> f32 {
    MARGE + largeur_panneau()
}

/// Panneau de deux boutons dont le bas est à l'ordonnée `bas`, avec l'emplacement de ses boutons, de haut en bas.
fn panneau(droite: f32, bas: f32) -> (Rect, [Rect; 2]) {
    let taille = vec2(largeur_panneau(), 2.0 * COTE + ESPACE + 2.0 * REMBOURRAGE);
    let fond = Rect::from_min_size(pos2(droite, bas) - taille, taille);
    let haut = Rect::from_min_size(fond.min + Vec2::splat(REMBOURRAGE), Vec2::splat(COTE));
    (fond, [haut, haut.translate(vec2(0.0, COTE + ESPACE))])
}

/// Emplacement des commandes dans la zone de la photo ; `None` si la zone est trop petite.
pub fn disposition(zone: Rect) -> Option<Disposition> {
    if !zone_assez_grande(zone) {
        return None;
    }
    let droite = zone.right() - MARGE;
    let (bas, [suivante, precedente]) = panneau(droite, zone.bottom() - MARGE);
    let (haut, [boussole, suivre]) = panneau(droite, bas.top() - ECART_PANNEAUX);
    Some(Disposition {
        panneaux: [haut, bas],
        boutons: [
            (Ordre::FaceAuCap, boussole),
            (Ordre::SuivreLeCap, suivre),
            (Ordre::Suivante, suivante),
            (Ordre::Precedente, precedente),
        ],
    })
}

/// Centre du bouton d'un ordre, pour les essais.
#[cfg(test)]
pub fn centre_du_bouton(zone: Rect, ordre: Ordre) -> Option<Pos2> {
    disposition(zone)?
        .boutons
        .iter()
        .find(|(autre, _)| *autre == ordre)
        .map(|(_, rect)| rect.center())
}

/// Point du premier panneau hors de ses boutons, pour les essais.
#[cfg(test)]
pub fn marge_d_un_panneau(zone: Rect) -> Pos2 {
    let disposition = disposition(zone).expect("commandes visibles");
    disposition.panneaux[0].min + Vec2::splat(REMBOURRAGE / 2.0)
}

/// Vrai si le pointeur est sur la colonne des commandes, écart entre les panneaux compris.
pub fn pointeur_dessus(ui: &Ui, zone: Rect) -> bool {
    let position = ui.input(|i| i.pointer.interact_pos());
    disposition(zone)
        .zip(position)
        .is_some_and(|(disposition, position)| disposition.colonne().contains(position))
}

/// Dessine les commandes ; retourne celle sur laquelle l'utilisateur vient de cliquer.
pub fn afficher(ui: &Ui, zone: Rect, etat: &Etat) -> Option<Ordre> {
    let disposition = disposition(zone)?;
    let peintre = ui.painter_at(zone);
    for panneau in &disposition.panneaux {
        barre_sombre::fond(&peintre, *panneau);
    }
    // Sous les boutons : la colonne garde clics et glissés.
    ui.interact(
        disposition.colonne(),
        Id::unique("commandes_photo"),
        Sense::click_and_drag(),
    );
    let mut demande = None;
    for (ordre, rect) in disposition.boutons {
        let aide = etat.aide(ordre);
        let actif = aide.is_ok();
        // Grisé ou non, le bouton garde clic et glisser : ils ne doivent jamais atteindre la photo dessous.
        let reponse = ui
            .interact(
                rect,
                Id::unique(("commande_photo", ordre)),
                Sense::click_and_drag(),
            )
            .on_hover_text(aide.unwrap_or_else(|raison| raison));
        let survole = reponse.hovered() && actif;
        if survole {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if ordre == Ordre::SuivreLeCap && etat.suivre_le_cap {
            barre_sombre::fond_allume_discret(&peintre, rect);
        }
        barre_sombre::fond_du_bouton(&peintre, rect, false, survole);
        let couleur = barre_sombre::encre(actif);
        dessiner_icone(&peintre, ordre, rect.center(), couleur, etat);
        if reponse.clicked() && actif {
            demande = Some(ordre);
        }
    }
    demande
}

fn dessiner_icone(peintre: &Painter, ordre: Ordre, centre: Pos2, couleur: Color32, etat: &Etat) {
    let trait_ = Stroke::new(barre_sombre::TRAIT, couleur);
    match ordre {
        // Pas de bouton ici.
        Ordre::QuartGauche
        | Ordre::QuartDroite
        | Ordre::DemiTour
        | Ordre::ZoomPlus
        | Ordre::ZoomMoins
        | Ordre::PleinEcran => {}
        Ordre::FaceAuCap => dessiner_boussole(peintre, centre, couleur, etat),
        Ordre::Suivante => {
            dessiner_fleche_droite(peintre, centre, -1.0, Stroke::new(TRAIT_FLECHE, couleur));
        }
        Ordre::Precedente => {
            dessiner_fleche_droite(peintre, centre, 1.0, Stroke::new(TRAIT_FLECHE, couleur));
        }
        Ordre::SuivreLeCap => dessiner_route(peintre, centre, trait_),
    }
}

/// Route en perspective : deux bords qui convergent vers le haut, ligne centrale pointillée.
fn dessiner_route(peintre: &Painter, centre: Pos2, trait_: Stroke) {
    peintre.line_segment(
        [centre + vec2(-9.0, 9.0), centre + vec2(-2.0, -8.0)],
        trait_,
    );
    peintre.line_segment([centre + vec2(9.0, 9.0), centre + vec2(2.0, -8.0)], trait_);
    for (haut, bas) in [(-5.0, -1.0), (3.0, 7.0)] {
        peintre.line_segment(
            [centre + vec2(0.0, haut), centre + vec2(0.0, bas)],
            Stroke::new(1.5, trait_.color),
        );
    }
}

/// Pointe de flèche au point `bout`, dirigée selon `direction` (non nulle).
fn pointe(peintre: &Painter, bout: Pos2, direction: Vec2, trait_: Stroke) {
    let direction = direction.normalized();
    for ecart in [-0.5_f32, 0.5] {
        let (sin, cos) = (PI - ecart).sin_cos();
        let cote = vec2(
            direction.x * cos - direction.y * sin,
            direction.x * sin + direction.y * cos,
        );
        peintre.line_segment([bout, bout + 6.5 * cote], trait_);
    }
}

/// Flèche droite verticale ; `sens` vaut -1 pour une pointe vers le haut, +1 vers le bas.
fn dessiner_fleche_droite(peintre: &Painter, centre: Pos2, sens: f32, trait_: Stroke) {
    let bout = centre + vec2(0.0, sens * 8.0);
    peintre.line_segment([centre - vec2(0.0, sens * 8.0), bout], trait_);
    pointe(peintre, bout, vec2(0.0, sens), trait_);
}

/// Rond avec une aiguille : la moitié claire montre le nord, qui tourne avec le cap regardé ; l'autre est estompée.
fn dessiner_boussole(peintre: &Painter, centre: Pos2, couleur: Color32, etat: &Etat) {
    peintre.circle_stroke(
        centre,
        RAYON_BOUSSOLE,
        Stroke::new(barre_sombre::TRAIT, couleur),
    );
    let angle = if etat.a_cap {
        -etat.cap_regarde as f32
    } else {
        0.0
    };
    let direction = vec2(angle.sin(), -angle.cos());
    let travers = vec2(-direction.y, direction.x) * 3.0;
    let longueur = 8.5;
    peintre.add(Shape::convex_polygon(
        vec![
            centre + direction * longueur,
            centre + travers,
            centre - travers,
        ],
        couleur,
        Stroke::NONE,
    ));
    peintre.add(Shape::convex_polygon(
        vec![
            centre - direction * longueur,
            centre + travers,
            centre - travers,
        ],
        couleur.gamma_multiply(0.4),
        Stroke::NONE,
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zone(largeur: f32, hauteur: f32) -> Rect {
        Rect::from_min_size(pos2(100.0, 50.0), vec2(largeur, hauteur))
    }

    #[test]
    fn les_commandes_forment_une_colonne_dans_le_coin() {
        let zone = zone(800.0, 500.0);
        let disposition = disposition(zone).expect("zone assez grande");
        let [haut, bas] = disposition.panneaux;
        assert!(zone.contains_rect(haut) && zone.contains_rect(bas));
        assert!((zone.right() - bas.right() - MARGE).abs() < 1e-3);
        assert!((zone.bottom() - bas.bottom() - MARGE).abs() < 1e-3);
        assert!((bas.top() - haut.bottom() - ECART_PANNEAUX).abs() < 1e-3);
        assert_eq!((haut.left(), haut.right()), (bas.left(), bas.right()));
        assert!((largeur_occupee() - (zone.right() - haut.left())).abs() < 1e-3);
        for (i, (_, a)) in disposition.boutons.iter().enumerate() {
            assert!(disposition.panneaux.iter().any(|p| p.contains_rect(*a)));
            assert_eq!(a.size(), Vec2::splat(COTE));
            for (_, b) in &disposition.boutons[i + 1..] {
                assert!(a.bottom() < b.top());
            }
        }
    }

    #[test]
    fn les_commandes_sont_masquees_dans_une_zone_trop_petite() {
        assert!(disposition(zone(800.0, 230.0)).is_none());
        assert!(disposition(zone(150.0, 500.0)).is_none());
    }

    fn etat() -> Etat {
        Etat {
            affichable: true,
            a_360: true,
            a_cap: true,
            cap_regarde: 0.0,
            suivre_le_cap: false,
            a_suivante: true,
            a_precedente: true,
            vue_partagee: false,
        }
    }

    #[test]
    fn les_commandes_sont_grisees_quand_elles_ne_peuvent_rien() {
        assert!(etat().aide(Ordre::FaceAuCap).is_ok());
        let non_panoramique = Etat {
            a_360: false,
            ..etat()
        };
        assert!(non_panoramique.aide(Ordre::FaceAuCap).is_err());
        let sans_cap = Etat {
            a_cap: false,
            ..etat()
        };
        assert_eq!(
            sans_cap.aide(Ordre::FaceAuCap),
            Err("Cette photo n'a pas de cap")
        );
        let sans_photo = Etat {
            affichable: false,
            ..etat()
        };
        assert!(sans_photo.aide(Ordre::FaceAuCap).is_err());
        assert!(sans_photo.aide(Ordre::SuivreLeCap).is_ok());
        assert!(sans_photo.aide(Ordre::Suivante).is_ok());
        assert!(sans_photo.aide(Ordre::Precedente).is_ok());
        let sans_voisine = Etat {
            a_suivante: false,
            a_precedente: false,
            ..etat()
        };
        assert!(sans_voisine.aide(Ordre::Suivante).is_err());
        assert!(sans_voisine.aide(Ordre::Precedente).is_err());
    }
}
