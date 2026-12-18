// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Commandes posées sur la photo, en bas à droite, dépliées en une grille de 3 × 3 (le zoom reste à la molette et aux touches + et −) :
//!   demi-tour, photo suivante (flèche haut), « Suivre le cap » (témoin vert allumé) ;
//!   quart de tour à gauche, boussole, quart de tour à droite ;
//!   lecture ou pause, photo précédente (flèche bas).
//! Un clic sur la boussole replie les commandes : il ne reste qu'elle, et un nouveau clic les déplie.
//! Les icônes sont dessinées au pinceau : aucune police n'est nécessaire.

use std::f32::consts::{PI, TAU};

use eframe::egui::{
    Color32, CursorIcon, Id, Painter, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2,
};

/// Côté d'un bouton, en points.
const COTE: f32 = 34.0;
/// Espace entre deux boutons.
const ESPACE: f32 = 4.0;
/// Marge entre le panneau et le bord de la photo.
const MARGE: f32 = 12.0;
/// Marge entre le panneau et ses boutons.
const REMBOURRAGE: f32 = 6.0;
/// Bande ajoutée au-dessus de la boussole repliée pour le chevron « déplier » (valeur de départ, à ajuster à l'essai).
const BANDE_CHEVRON: f32 = 12.0;
/// Hauteur de zone sous laquelle les commandes sont masquées.
const HAUTEUR_MIN_ZONE: f32 = 230.0;
/// Largeur de zone sous laquelle les commandes sont masquées.
const LARGEUR_MIN_ZONE: f32 = 200.0;
/// Rayon des coins du panneau.
pub const RAYON_COINS: f32 = 10.0;
const RAYON_BOUSSOLE: f32 = 14.0;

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
    /// Replier les commandes (clic sur la boussole dépliée : il ne reste qu'elle).
    Replier,
    /// Déplier les commandes (clic sur la boussole repliée).
    Deplier,
    Suivante,
    Precedente,
    /// Interrupteur : chaque nouvelle photo s'ouvre face à son cap.
    SuivreLeCap,
    /// Lancer la lecture de la séquence, ou la mettre en pause ou la reprendre.
    Lecture,
}

/// Ce que les commandes ont besoin de savoir de la photo et de la fenêtre.
pub struct Etat {
    /// La photo est affichée (ni en chargement, ni en erreur).
    pub affichable: bool,
    pub a_360: bool,
    pub a_cap: bool,
    /// Cap regardé, en radians depuis le nord.
    pub cap_regarde: f64,
    pub plein_ecran: bool,
    /// Les commandes sont dépliées (sinon, seule la boussole est affichée).
    pub depliees: bool,
    /// L'interrupteur « Suivre le cap » est allumé.
    pub suivre_le_cap: bool,
    /// La photo a une suivante dans la séquence.
    pub a_suivante: bool,
    /// La photo a une précédente dans la séquence.
    pub a_precedente: bool,
    /// La photo a une voisine dans le sens de la marche (ou de la lecture en cours).
    pub a_voisine_dans_le_sens: bool,
    /// La lecture de la séquence tourne (elle n'est ni arrêtée ni en pause).
    pub lecture_en_cours: bool,
    /// Une lecture existe, en pause ou non.
    pub lecteur_ouvert: bool,
}

impl Etat {
    /// Le bouton peut-il agir, et sinon, pourquoi ; sinon, son infobulle.
    fn aide(&self, ordre: Ordre) -> Result<&'static str, &'static str> {
        const SANS_PHOTO: &str = "Aucune photo à afficher";
        const NON_PANORAMIQUE: &str = "Cette photo n'est pas panoramique";
        if ordre == Ordre::PleinEcran {
            return Ok(if self.plein_ecran {
                "Quitter le plein écran (Échap ou F11)"
            } else {
                "Plein écran (F11)"
            });
        }
        match ordre {
            Ordre::Replier => return Ok("Replier les commandes"),
            Ordre::Deplier => return Ok("Afficher les commandes"),
            _ => {}
        }
        if ordre == Ordre::SuivreLeCap {
            return Ok(if self.suivre_le_cap {
                "Suivre le cap : chaque nouvelle photo s'ouvre face à sa direction de prise de vue (C) — activé"
            } else {
                "Suivre le cap : chaque nouvelle photo s'ouvre face à sa direction de prise de vue (C)"
            });
        }
        if ordre == Ordre::Lecture {
            return match (self.lecture_en_cours, self.lecteur_ouvert) {
                _ if !self.affichable => Err(SANS_PHOTO),
                (true, _) => Ok("Mettre la lecture en pause (Entrée)"),
                (false, true) => Ok("Reprendre la lecture (Entrée)"),
                _ if !self.a_voisine_dans_le_sens => Err("Fin de la séquence dans ce sens"),
                _ => Ok("Lire la séquence dans le sens de la marche (Entrée)"),
            };
        }
        // Passer à une autre photo reste possible pendant le chargement : on peut enchaîner.
        match ordre {
            Ordre::Suivante if !self.a_suivante => return Err("Dernière photo de la séquence"),
            Ordre::Suivante => return Ok("Photo suivante (flèche haut ou espace)"),
            Ordre::Precedente if !self.a_precedente => {
                return Err("Première photo de la séquence");
            }
            Ordre::Precedente => return Ok("Photo précédente (flèche bas)"),
            _ => {}
        }
        if !self.affichable {
            return Err(SANS_PHOTO);
        }
        if !self.a_360 {
            return Err(NON_PANORAMIQUE);
        }
        match ordre {
            Ordre::QuartGauche => Ok("Quart de tour à gauche (Maj + flèche gauche)"),
            Ordre::QuartDroite => Ok("Quart de tour à droite (Maj + flèche droite)"),
            Ordre::DemiTour => Ok("Regarder derrière (Maj + flèche bas)"),
            Ordre::PleinEcran
            | Ordre::Replier
            | Ordre::Deplier
            | Ordre::SuivreLeCap
            | Ordre::Lecture
            | Ordre::Suivante
            | Ordre::Precedente
            | Ordre::ZoomPlus
            | Ordre::ZoomMoins => {
                unreachable!("traités plus haut ou sans bouton")
            }
        }
    }
}

/// Emplacement des panneaux (fonds) et de chaque bouton.
pub struct Disposition {
    pub panneaux: Vec<Rect>,
    boutons: Vec<(Ordre, Rect)>,
}

/// La zone de la photo est assez grande pour des commandes posées dessus.
pub fn zone_assez_grande(zone: Rect) -> bool {
    zone.height() >= HAUTEUR_MIN_ZONE && zone.width() >= LARGEUR_MIN_ZONE
}

/// Largeur d'un panneau de `colonnes` colonnes de boutons.
fn largeur_panneau(colonnes: f32) -> f32 {
    colonnes * COTE + (colonnes - 1.0) * ESPACE + 2.0 * REMBOURRAGE
}

/// Hauteur d'un panneau de `lignes` lignes de boutons.
fn hauteur_panneau(lignes: f32) -> f32 {
    largeur_panneau(lignes)
}

/// Largeur prise à droite de la zone par les commandes, marge comprise.
pub fn largeur_occupee(depliees: bool) -> f32 {
    let panneaux = if depliees {
        largeur_panneau(3.0)
    } else {
        largeur_panneau(1.0)
    };
    MARGE + panneaux
}

/// Emplacement des commandes dans la zone de la photo ; `None` si la zone est trop petite.
pub fn disposition(zone: Rect, depliees: bool) -> Option<Disposition> {
    if !zone_assez_grande(zone) {
        return None;
    }
    let bas = zone.bottom() - MARGE;
    let droite = zone.right() - MARGE;
    if !depliees {
        let cote = largeur_panneau(1.0);
        let panneau = Rect::from_min_size(
            pos2(droite - cote, bas - cote - BANDE_CHEVRON),
            vec2(cote, cote + BANDE_CHEVRON),
        );
        return Some(Disposition {
            panneaux: vec![panneau],
            boutons: vec![(Ordre::Deplier, panneau.shrink(REMBOURRAGE))],
        });
    }
    let grille = Rect::from_min_size(
        pos2(droite - largeur_panneau(3.0), bas - hauteur_panneau(3.0)),
        vec2(largeur_panneau(3.0), hauteur_panneau(3.0)),
    );
    let haut_grille = grille.min + Vec2::splat(REMBOURRAGE);
    let case = |colonne: f32, ligne: f32| {
        Rect::from_min_size(
            haut_grille + vec2(colonne * (COTE + ESPACE), ligne * (COTE + ESPACE)),
            Vec2::splat(COTE),
        )
    };
    Some(Disposition {
        panneaux: vec![grille],
        boutons: vec![
            (Ordre::DemiTour, case(0.0, 0.0)),
            (Ordre::Suivante, case(1.0, 0.0)),
            (Ordre::SuivreLeCap, case(2.0, 0.0)),
            (Ordre::QuartGauche, case(0.0, 1.0)),
            (Ordre::Replier, case(1.0, 1.0)),
            (Ordre::QuartDroite, case(2.0, 1.0)),
            (Ordre::Lecture, case(0.0, 2.0)),
            (Ordre::Precedente, case(1.0, 2.0)),
        ],
    })
}

/// Centre du bouton d'un ordre, pour les essais.
#[cfg(test)]
pub fn centre_du_bouton(zone: Rect, depliees: bool, ordre: Ordre) -> Option<Pos2> {
    disposition(zone, depliees)?
        .boutons
        .iter()
        .find(|(autre, _)| *autre == ordre)
        .map(|(_, rect)| rect.center())
}

/// Vrai si le pointeur est sur le panneau des commandes.
pub fn pointeur_dessus(ui: &Ui, zone: Rect, depliees: bool) -> bool {
    let position = ui.input(|i| i.pointer.interact_pos());
    disposition(zone, depliees)
        .zip(position)
        .is_some_and(|(disposition, position)| {
            disposition.panneaux.iter().any(|p| p.contains(position))
        })
}

/// Dessine les commandes ; retourne celle sur laquelle l'utilisateur vient de cliquer.
pub fn afficher(ui: &Ui, zone: Rect, etat: &Etat) -> Option<Ordre> {
    let disposition = disposition(zone, etat.depliees)?;
    let peintre = ui.painter_at(zone);
    for panneau in &disposition.panneaux {
        peintre.rect_filled(*panneau, RAYON_COINS, Color32::from_black_alpha(150));
    }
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
        if reponse.hovered() && actif {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            peintre.rect_filled(rect, 6.0, Color32::from_white_alpha(45));
        }
        let couleur = Color32::from_white_alpha(if actif { 235 } else { 80 });
        dessiner_icone(&peintre, ordre, rect.center(), couleur, etat);
        if reponse.clicked() && actif {
            demande = Some(ordre);
        }
    }
    demande
}

fn dessiner_icone(peintre: &Painter, ordre: Ordre, centre: Pos2, couleur: Color32, etat: &Etat) {
    let trait_ = Stroke::new(2.0, couleur);
    match ordre {
        // Le zoom n'a pas de bouton.
        Ordre::ZoomPlus | Ordre::ZoomMoins => {}
        Ordre::PleinEcran => dessiner_coins(peintre, centre, trait_, etat.plein_ecran),
        // Dépliée, la boussole seule ; repliée, un chevron vers le haut au-dessus d'elle, dans la bande ajoutée.
        Ordre::Replier => dessiner_boussole(peintre, centre, couleur, etat),
        Ordre::Deplier => {
            dessiner_boussole(
                peintre,
                centre + vec2(0.0, BANDE_CHEVRON / 2.0),
                couleur,
                etat,
            );
            dessiner_chevron(peintre, centre - vec2(0.0, COTE / 2.0), -1.0, trait_);
        }
        Ordre::QuartGauche => dessiner_quart_de_tour(peintre, centre, -1.0, trait_),
        Ordre::QuartDroite => dessiner_quart_de_tour(peintre, centre, 1.0, trait_),
        Ordre::DemiTour => dessiner_demi_tour(peintre, centre, trait_),
        Ordre::Suivante => dessiner_fleche_droite(peintre, centre, -1.0, trait_),
        Ordre::Precedente => dessiner_fleche_droite(peintre, centre, 1.0, trait_),
        Ordre::SuivreLeCap => dessiner_route(peintre, centre, trait_, etat.suivre_le_cap),
        Ordre::Lecture => dessiner_lecture(peintre, centre, couleur, etat.lecture_en_cours),
    }
}

/// Route en perspective (deux bords qui convergent vers le haut, ligne centrale pointillée) ; le témoin, en haut à droite,
/// est un disque vert quand l'interrupteur est allumé, un simple cercle quand il est éteint.
fn dessiner_route(peintre: &Painter, centre: Pos2, trait_: Stroke, allume: bool) {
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
    let temoin = centre + vec2(COTE / 2.0 - 6.0, -COTE / 2.0 + 6.0);
    if allume {
        peintre.circle_filled(temoin, 3.5, Color32::from_rgb(0x4c, 0xd9, 0x64));
    } else {
        peintre.circle_stroke(temoin, 3.5, Stroke::new(1.0, Color32::from_white_alpha(80)));
    }
}

/// Triangle de lecture, ou deux barres quand la lecture tourne.
fn dessiner_lecture(peintre: &Painter, centre: Pos2, couleur: Color32, en_cours: bool) {
    if en_cours {
        for decalage in [-4.5, 4.5] {
            let barre = Rect::from_center_size(centre + vec2(decalage, 0.0), vec2(4.0, 14.0));
            peintre.rect_filled(barre, 1.0, couleur);
        }
        return;
    }
    let points = [(-5.0, -8.0), (7.0, 0.0), (-5.0, 8.0)]
        .map(|(x, y)| centre + vec2(x, y))
        .to_vec();
    peintre.add(Shape::convex_polygon(points, couleur, Stroke::NONE));
}

/// Chevron large de 8 points ; `sens` vaut +1 pour une pointe vers le bas, -1 vers le haut.
fn dessiner_chevron(peintre: &Painter, centre: Pos2, sens: f32, trait_: Stroke) {
    let pointe = centre + vec2(0.0, sens * 3.0);
    peintre.line_segment([pointe, centre + vec2(-4.0, -sens * 3.0)], trait_);
    peintre.line_segment([pointe, centre + vec2(4.0, -sens * 3.0)], trait_);
}

/// Quatre coins aux bras tournés vers le centre ; l'inverse, près du centre, quand on est déjà en plein écran.
pub fn dessiner_coins(peintre: &Painter, centre: Pos2, trait_: Stroke, plein_ecran: bool) {
    let (ecart, bras) = if plein_ecran { (3.0, 5.0) } else { (8.0, -5.0) };
    for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
        let coin = centre + vec2(sx * ecart, sy * ecart);
        peintre.line_segment([coin, coin + vec2(sx * bras, 0.0)], trait_);
        peintre.line_segment([coin, coin + vec2(0.0, sy * bras)], trait_);
    }
}

/// Points d'un arc de cercle, de l'angle `debut` à l'angle `fin` (radians, y vers le bas).
pub fn arc(centre: Pos2, rayon: f32, debut: f32, fin: f32) -> Vec<Pos2> {
    const SEGMENTS: usize = 16;
    (0..=SEGMENTS)
        .map(|i| {
            let angle = debut + (fin - debut) * i as f32 / SEGMENTS as f32;
            centre + rayon * vec2(angle.cos(), angle.sin())
        })
        .collect()
}

/// Pointe de flèche au point `bout`, dirigée selon `direction` (non nulle).
pub fn pointe(peintre: &Painter, bout: Pos2, direction: Vec2, trait_: Stroke) {
    let direction = direction.normalized();
    for ecart in [-0.5_f32, 0.5] {
        let (sin, cos) = (PI - ecart).sin_cos();
        let cote = vec2(
            direction.x * cos - direction.y * sin,
            direction.x * sin + direction.y * cos,
        );
        peintre.line_segment([bout, bout + 6.0 * cote], trait_);
    }
}

/// Flèche courbe d'environ 200° ; `sens` vaut -1 pour un tour à gauche, +1 pour un tour à droite.
fn dessiner_quart_de_tour(peintre: &Painter, centre: Pos2, sens: f32, trait_: Stroke) {
    let debut = -160.0_f32.to_radians();
    let fin = 40.0_f32.to_radians();
    let points: Vec<Pos2> = arc(Pos2::ZERO, 9.0, debut, fin)
        .into_iter()
        .map(|p| centre + vec2(sens * p.x, p.y))
        .collect();
    let bout = points[points.len() - 1];
    peintre.add(Shape::line(points, trait_));
    pointe(peintre, bout, vec2(-sens * fin.sin(), fin.cos()), trait_);
}

/// Flèche droite verticale ; `sens` vaut -1 pour une pointe vers le haut, +1 vers le bas.
fn dessiner_fleche_droite(peintre: &Painter, centre: Pos2, sens: f32, trait_: Stroke) {
    let bout = centre + vec2(0.0, sens * 8.0);
    peintre.line_segment([centre - vec2(0.0, sens * 8.0), bout], trait_);
    pointe(peintre, bout, vec2(0.0, sens), trait_);
}

/// Flèche en U renversé : on avance, on fait demi-tour, on revient.
fn dessiner_demi_tour(peintre: &Painter, centre: Pos2, trait_: Stroke) {
    let sommet = centre + vec2(0.0, -2.0);
    let mut points = vec![centre + vec2(-6.0, 8.0)];
    points.extend(arc(sommet, 6.0, PI, TAU));
    let bout = centre + vec2(6.0, 8.0);
    points.push(bout);
    peintre.add(Shape::line(points, trait_));
    pointe(peintre, bout, vec2(0.0, 1.0), trait_);
}

/// Rond avec une aiguille : la pointe rouge montre le nord, qui tourne avec le cap regardé.
fn dessiner_boussole(peintre: &Painter, centre: Pos2, couleur: Color32, etat: &Etat) {
    peintre.circle(
        centre,
        RAYON_BOUSSOLE,
        Color32::from_black_alpha(120),
        Stroke::new(1.5, couleur),
    );
    let angle = if etat.a_cap {
        -etat.cap_regarde as f32
    } else {
        0.0
    };
    let direction = vec2(angle.sin(), -angle.cos());
    let travers = vec2(-direction.y, direction.x) * 4.0;
    let nord = if etat.a_cap && etat.affichable {
        Color32::from_rgb(0xe5, 0x39, 0x35)
    } else {
        couleur
    };
    let longueur = RAYON_BOUSSOLE - 3.0;
    peintre.add(Shape::convex_polygon(
        vec![
            centre + direction * longueur,
            centre + travers,
            centre - travers,
        ],
        nord,
        Stroke::NONE,
    ));
    peintre.add(Shape::convex_polygon(
        vec![
            centre - direction * longueur,
            centre + travers,
            centre - travers,
        ],
        couleur,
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
    fn les_commandes_tiennent_dans_la_zone_et_ne_se_chevauchent_pas() {
        let zone = zone(800.0, 500.0);
        let disposition = disposition(zone, true).expect("zone assez grande");
        assert_eq!(disposition.boutons.len(), 8);
        for panneau in &disposition.panneaux {
            assert!(zone.contains_rect(*panneau));
        }
        let droite = disposition
            .panneaux
            .iter()
            .map(|p| p.right())
            .fold(0.0, f32::max);
        let bas = disposition
            .panneaux
            .iter()
            .map(|p| p.bottom())
            .fold(0.0, f32::max);
        assert!((zone.right() - droite - MARGE).abs() < 1e-3);
        assert!((zone.bottom() - bas - MARGE).abs() < 1e-3);
        assert!(
            (largeur_occupee(true) - (zone.right() - disposition.panneaux[0].left())).abs() < 1e-3
        );
        for (i, (_, a)) in disposition.boutons.iter().enumerate() {
            assert!(disposition.panneaux.iter().any(|p| p.contains_rect(*a)));
            assert!(a.width() >= 34.0 && a.height() >= 34.0);
            for (_, b) in &disposition.boutons[i + 1..] {
                assert!(!a.intersects(*b));
            }
        }
    }

    #[test]
    fn repliees_il_ne_reste_que_la_boussole_dans_le_coin() {
        let zone = zone(800.0, 500.0);
        let disposition = disposition(zone, false).expect("zone assez grande");
        assert_eq!(disposition.panneaux.len(), 1);
        assert_eq!(disposition.boutons.len(), 1);
        assert_eq!(disposition.boutons[0].0, Ordre::Deplier);
        assert!(disposition.panneaux[0].contains_rect(disposition.boutons[0].1));
        assert!((zone.right() - disposition.panneaux[0].right() - MARGE).abs() < 1e-3);
        assert!(largeur_occupee(false) < largeur_occupee(true));
    }

    #[test]
    fn les_commandes_sont_masquees_dans_une_zone_trop_petite() {
        for depliees in [true, false] {
            assert!(disposition(zone(800.0, 200.0), depliees).is_none());
            assert!(disposition(zone(150.0, 500.0), depliees).is_none());
        }
    }

    fn etat() -> Etat {
        Etat {
            affichable: true,
            a_360: true,
            a_cap: true,
            cap_regarde: 0.0,
            plein_ecran: false,
            depliees: true,
            suivre_le_cap: false,
            a_suivante: true,
            a_precedente: true,
            a_voisine_dans_le_sens: true,
            lecture_en_cours: false,
            lecteur_ouvert: false,
        }
    }

    #[test]
    fn les_commandes_sont_grisees_quand_elles_ne_peuvent_rien() {
        assert!(etat().aide(Ordre::QuartGauche).is_ok());
        assert!(
            Etat {
                a_360: false,
                ..etat()
            }
            .aide(Ordre::DemiTour)
            .is_err()
        );
        let sans_photo = Etat {
            affichable: false,
            ..etat()
        };
        assert!(sans_photo.aide(Ordre::PleinEcran).is_ok());
        assert!(sans_photo.aide(Ordre::Replier).is_ok());
        assert!(sans_photo.aide(Ordre::Deplier).is_ok());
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
        assert!(etat().aide(Ordre::Lecture).is_ok());
        assert!(sans_photo.aide(Ordre::Lecture).is_err());
        let fin_de_sequence = Etat {
            a_voisine_dans_le_sens: false,
            ..etat()
        };
        assert!(fin_de_sequence.aide(Ordre::Lecture).is_err());
        let en_pause = Etat {
            lecteur_ouvert: true,
            ..fin_de_sequence
        };
        assert!(en_pause.aide(Ordre::Lecture).is_ok());
    }
}
