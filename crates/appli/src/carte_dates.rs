// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Carte des dates en bas à gauche de la photo : repliée, la date de la photo et le nombre d'autres passages ; dépliée,
//! une rangée de vignettes, une par passage. Dessin et clics seulement : les passages viennent de `dates`.

use std::sync::Arc;

use eframe::egui::{
    Align2, Color32, CursorIcon, FontId, Galley, Id, Painter, Pos2, Rect, Sense, Shape, Stroke,
    StrokeKind, Ui, Vec2, pos2, vec2,
};
use services::panoramax::mois_annee;

use crate::commandes_photo::{RAYON_COINS, zone_assez_grande};
use crate::dates::{Dates, Passage};
use crate::vignettes::Vignettes;

/// Marge entre la carte et le bord de la photo.
const MARGE: f32 = 12.0;
const HAUTEUR_CARTE: f32 = 28.0;
/// Marge intérieure de la carte et de la rangée de vignettes.
const REMBOURRAGE: f32 = 8.0;
/// Espace entre la carte et la rangée, et entre deux vignettes.
const ESPACE: f32 = 6.0;
/// Taille d'une vignette (valeur de départ, à ajuster à l'essai).
const TAILLE_VIGNETTE: Vec2 = vec2(96.0, 58.0);
/// Hauteur de la date sous une vignette.
const HAUTEUR_DATE: f32 = 16.0;
/// Largeur laissée libre à droite de la rangée pour le panneau de commandes.
const LARGEUR_RESERVEE: f32 = 150.0;
const BLEU_OUVERTE: Color32 = Color32::from_rgb(0x3b, 0x82, 0xf6);
const GRIS_ATTENTE: Color32 = Color32::from_gray(70);

/// Emplacements de la carte et de la rangée de vignettes.
struct Disposition {
    carte: Rect,
    /// Rangée dépliée, avec le nombre de vignettes qui y tiennent ; `None` si elle est repliée.
    rangee: Option<(Rect, usize)>,
}

impl Disposition {
    /// Emplacement de la vignette de rang `rang` dans la rangée.
    fn vignette(rangee: Rect, rang: usize) -> Rect {
        let decalage = vec2(
            REMBOURRAGE + rang as f32 * (TAILLE_VIGNETTE.x + ESPACE),
            REMBOURRAGE,
        );
        Rect::from_min_size(rangee.min + decalage, TAILLE_VIGNETTE)
    }
}

/// Emplacements dans la zone de la photo, pour une carte de `largeur_carte` et `passages` passages ; `None` si la zone
/// est trop petite. Quand toutes les vignettes ne tiennent pas, les plus récentes restent.
fn disposition(
    zone: Rect,
    largeur_carte: f32,
    passages: usize,
    depliee: bool,
) -> Option<Disposition> {
    if !zone_assez_grande(zone) {
        return None;
    }
    let carte = Rect::from_min_size(
        pos2(zone.left() + MARGE, zone.bottom() - MARGE - HAUTEUR_CARTE),
        vec2(largeur_carte, HAUTEUR_CARTE),
    );
    let rangee = depliee.then(|| {
        let place = zone.width() - 2.0 * MARGE - LARGEUR_RESERVEE - 2.0 * REMBOURRAGE;
        let tiennent = ((place + ESPACE) / (TAILLE_VIGNETTE.x + ESPACE))
            .floor()
            .max(1.0) as usize;
        let visibles = passages.min(tiennent);
        let taille = vec2(
            visibles as f32 * (TAILLE_VIGNETTE.x + ESPACE) - ESPACE + 2.0 * REMBOURRAGE,
            TAILLE_VIGNETTE.y + HAUTEUR_DATE + 2.0 * REMBOURRAGE,
        );
        let bas_gauche = pos2(carte.left(), carte.top() - ESPACE);
        (
            Rect::from_min_size(bas_gauche - vec2(0.0, taille.y), taille),
            visibles,
        )
    });
    Some(Disposition { carte, rangee })
}

fn id_etat() -> Id {
    Id::unique("carte_dates_depliee")
}

/// La carte est dépliée (l'état survit au changement de photo).
fn depliee(ui: &Ui) -> bool {
    ui.data(|d| d.get_temp(id_etat())).unwrap_or(false)
}

/// Texte de la carte, de la couleur voulue.
fn texte(ui: &Ui, dates: &Dates, couleur: Color32) -> Arc<Galley> {
    ui.painter()
        .layout_no_wrap(dates.libelle.clone(), FontId::proportional(13.0), couleur)
}

/// Largeur de la carte : texte, marges et, si elle se déplie, la place de la flèche.
fn largeur_carte(galley: &Galley, depliable: bool) -> f32 {
    let fleche = if depliable { 18.0 } else { 0.0 };
    galley.size().x + 2.0 * REMBOURRAGE + fleche
}

fn couleur_du_texte(depliable: bool) -> Color32 {
    Color32::from_white_alpha(if depliable { 255 } else { 120 })
}

/// Vrai si le pointeur est sur la carte ou sur la rangée de vignettes.
pub fn pointeur_dessus(ui: &Ui, zone: Rect, dates: &Dates) -> bool {
    let depliable = dates.autres() > 0;
    let largeur = largeur_carte(&texte(ui, dates, Color32::WHITE), depliable);
    let disposition = disposition(
        zone,
        largeur,
        dates.passages.len(),
        depliable && depliee(ui),
    );
    let position = ui.input(|i| i.pointer.interact_pos());
    disposition
        .zip(position)
        .is_some_and(|(disposition, position)| {
            disposition.carte.contains(position)
                || disposition
                    .rangee
                    .is_some_and(|(rangee, _)| rangee.contains(position))
        })
}

/// Dessine la carte ; rend la photo à ouvrir si l'utilisateur vient de cliquer sur une vignette.
pub fn afficher(
    ui: &mut Ui,
    zone: Rect,
    dates: &Dates,
    vignettes: &mut Vignettes,
) -> Option<String> {
    let depliable = dates.autres() > 0;
    let galley = texte(ui, dates, couleur_du_texte(depliable));
    let depliee = depliable && depliee(ui);
    let disposition = disposition(
        zone,
        largeur_carte(&galley, depliable),
        dates.passages.len(),
        depliee,
    )?;
    let peintre = ui.painter_at(zone);
    if let Some((rangee, visibles)) = disposition.rangee {
        let a_ouvrir = afficher_rangee(ui, &peintre, rangee, dates, visibles, vignettes);
        afficher_carte(ui, &peintre, &disposition, galley, depliable, depliee);
        return a_ouvrir;
    }
    afficher_carte(ui, &peintre, &disposition, galley, depliable, depliee);
    None
}

/// Dessine la carte repliée ou dépliée ; un clic la replie ou la déplie.
fn afficher_carte(
    ui: &Ui,
    peintre: &Painter,
    disposition: &Disposition,
    galley: Arc<Galley>,
    depliable: bool,
    depliee: bool,
) {
    let carte = disposition.carte;
    // Clic et glisser ne doivent jamais atteindre la photo dessous, même grisée.
    let reponse = ui
        .interact(carte, Id::unique("carte_dates"), Sense::click_and_drag())
        .on_hover_text(if depliable {
            "Autres passages sur cette route"
        } else {
            "Aucun autre passage ici"
        });
    if depliable {
        if reponse.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if reponse.clicked() {
            ui.data_mut(|d| d.insert_temp(id_etat(), !depliee));
        }
    }
    peintre.rect_filled(carte, RAYON_COINS, Color32::from_black_alpha(150));
    let position = pos2(
        carte.left() + REMBOURRAGE,
        carte.center().y - galley.size().y / 2.0,
    );
    peintre.galley(position, galley, Color32::WHITE);
    if depliable {
        let centre = pos2(carte.right() - REMBOURRAGE - 4.0, carte.center().y);
        peintre.add(fleche(centre, depliee));
    }
}

/// Petit triangle plein, tourné vers la droite (carte repliée) ou vers le bas (dépliée), en sens horaire à l'écran.
fn fleche(centre: Pos2, depliee: bool) -> Shape {
    let points = if depliee {
        [(-5.0, -3.0), (5.0, -3.0), (0.0, 3.0)]
    } else {
        [(-3.0, -5.0), (3.0, 0.0), (-3.0, 5.0)]
    };
    let points = points.map(|(x, y)| centre + vec2(x, y)).to_vec();
    Shape::convex_polygon(points, Color32::WHITE, Stroke::NONE)
}

/// Dessine la rangée de vignettes (les `visibles` plus récentes) ; rend la photo de la vignette cliquée.
fn afficher_rangee(
    ui: &Ui,
    peintre: &Painter,
    rangee: Rect,
    dates: &Dates,
    visibles: usize,
    vignettes: &mut Vignettes,
) -> Option<String> {
    peintre.rect_filled(rangee, RAYON_COINS, Color32::from_black_alpha(150));
    // Sous les vignettes : le fond de la rangée garde clics et glissés.
    ui.interact(rangee, Id::unique("rangee_dates"), Sense::click_and_drag());
    let premier = dates.passages.len() - visibles;
    let mut a_ouvrir = None;
    for (rang, passage) in dates.passages[premier..].iter().enumerate() {
        let rect = Disposition::vignette(rangee, rang);
        if afficher_vignette(ui, peintre, rect, passage, vignettes) {
            a_ouvrir = Some(passage.id.clone());
        }
    }
    a_ouvrir
}

/// Dessine une vignette et sa date ; vrai si l'utilisateur vient d'y cliquer (sans effet sur la photo ouverte).
fn afficher_vignette(
    ui: &Ui,
    peintre: &Painter,
    rect: Rect,
    passage: &Passage,
    vignettes: &mut Vignettes,
) -> bool {
    let reponse = ui.interact(
        rect,
        Id::unique(("vignette_date", &passage.id)),
        Sense::click(),
    );
    if reponse.hovered() && !passage.ouvert {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    match vignettes.texture(ui.ctx(), &passage.id, passage.url_vignette.as_deref()) {
        Some(texture) => {
            let uv = uv_recadre(texture.resolution_vec2(), TAILLE_VIGNETTE);
            peintre.image(texture.id(), rect, uv, Color32::WHITE);
        }
        None => {
            peintre.rect_filled(rect, 2.0, GRIS_ATTENTE);
        }
    }
    if passage.ouvert {
        let trait_ = Stroke::new(2.5, BLEU_OUVERTE);
        peintre.rect_stroke(rect, 2.0, trait_, StrokeKind::Outside);
    }
    peintre.text(
        pos2(rect.center().x, rect.bottom() + 2.0),
        Align2::CENTER_TOP,
        mois_annee(&passage.date),
        FontId::proportional(12.0),
        Color32::WHITE,
    );
    reponse.clicked() && !passage.ouvert
}

/// Partie de l'image (en coordonnées de texture, de 0 à 1) qui remplit une `cible` sans déformation : l'excédent est
/// coupé de part et d'autre.
fn uv_recadre(image: Vec2, cible: Vec2) -> Rect {
    let (rapport_image, rapport_cible) = (image.x / image.y, cible.x / cible.y);
    if rapport_image > rapport_cible {
        let part = rapport_cible / rapport_image;
        Rect::from_min_max(pos2((1.0 - part) / 2.0, 0.0), pos2((1.0 + part) / 2.0, 1.0))
    } else {
        let part = rapport_image / rapport_cible;
        Rect::from_min_max(pos2(0.0, (1.0 - part) / 2.0), pos2(1.0, (1.0 + part) / 2.0))
    }
}

/// Un point de la carte repliée, pour les essais (le texte n'est pas mesuré).
#[cfg(test)]
pub fn point_de_la_carte(zone: Rect) -> Pos2 {
    disposition(zone, 20.0, 2, false)
        .expect("zone assez grande")
        .carte
        .center()
}

/// Centre de la vignette de rang `rang` (parmi `passages`, tous visibles) de la rangée dépliée, pour les essais.
#[cfg(test)]
pub fn centre_de_la_vignette(zone: Rect, passages: usize, rang: usize) -> Pos2 {
    let (rangee, _) = disposition(zone, 20.0, passages, true)
        .and_then(|d| d.rangee)
        .expect("zone assez grande");
    Disposition::vignette(rangee, rang).center()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn l_image_large_est_coupee_sur_les_cotes() {
        let uv = uv_recadre(vec2(500.0, 100.0), vec2(96.0, 58.0));
        assert!(uv.min.x > 0.0 && uv.max.x < 1.0);
        assert_eq!((uv.min.y, uv.max.y), (0.0, 1.0));
        let (largeur, hauteur) = (uv.width() * 500.0, uv.height() * 100.0);
        assert!((largeur / hauteur - 96.0 / 58.0).abs() < 1e-3);
    }

    #[test]
    fn l_image_haute_est_coupee_en_haut_et_en_bas() {
        let uv = uv_recadre(vec2(100.0, 500.0), vec2(96.0, 58.0));
        assert_eq!((uv.min.x, uv.max.x), (0.0, 1.0));
        assert!(uv.min.y > 0.0 && uv.max.y < 1.0);
    }

    #[test]
    fn la_rangee_garde_les_plus_recentes_quand_elle_ne_tient_pas() {
        let zone = Rect::from_min_size(Pos2::ZERO, vec2(500.0, 400.0));
        let (_, visibles) = disposition(zone, 100.0, 12, true)
            .and_then(|d| d.rangee)
            .expect("dépliée");
        assert!((1..12).contains(&visibles));
        let (rangee, _) = disposition(zone, 100.0, 12, true)
            .and_then(|d| d.rangee)
            .expect("dépliée");
        assert!(rangee.right() <= zone.right() - MARGE - LARGEUR_RESERVEE + 1e-3);
    }

    #[test]
    fn rien_n_est_dessine_dans_une_zone_trop_petite() {
        let zone = Rect::from_min_size(Pos2::ZERO, vec2(150.0, 150.0));
        assert!(disposition(zone, 100.0, 3, true).is_none());
    }
}
