// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Carte des dates en bas à gauche de la photo : repliée, la date de la photo et le nombre d'autres passages ; dépliée,
//! une rangée de vignettes, une par passage. Dessin et clics seulement : les passages viennent de `dates`.

use std::sync::Arc;

use eframe::egui::{
    Align2, Color32, CursorIcon, FontId, Galley, Id, Painter, Pos2, Rect, Sense, Shape, Stroke,
    StrokeKind, Ui, Vec2, pos2, text::LayoutJob, vec2,
};
use interface::theme::famille_grasse;
use services::panoramax::mois_annee;

use crate::commandes_photo::{RAYON_COINS, zone_assez_grande};
use crate::dates::{Dates, Passage};
use crate::vignettes::Vignettes;

/// Marge entre la carte et le bord de la photo.
const MARGE: f32 = 12.0;
const HAUTEUR_CARTE: f32 = 28.0;
/// Hauteur de la ligne du lieu, au-dessus de la carte.
const HAUTEUR_LIEU: f32 = 22.0;
/// Largeur maximale de l'étiquette du lieu, en part de la largeur de la photo ; au-delà, elle est coupée par « … »
/// (valeur de départ, à ajuster à l'essai).
const LARGEUR_MAX_LIEU: f32 = 0.45;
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
    /// Ligne de la date, sur toute la largeur de l'encart.
    carte: Rect,
    /// Ligne du lieu, au-dessus de la carte ; `None` sans lieu.
    lieu: Option<Rect>,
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

impl Disposition {
    /// Encart : la carte et, au-dessus, la ligne du lieu.
    fn encart(&self) -> Rect {
        self.lieu.map_or(self.carte, |lieu| self.carte.union(lieu))
    }
}

/// Emplacements dans la zone de la photo, pour un encart de `largeur` (avec une ligne de lieu si `avec_lieu`) et
/// `passages` passages ; `None` si la zone est trop petite. Quand toutes les vignettes ne tiennent pas, les plus
/// récentes restent.
fn disposition(
    zone: Rect,
    largeur: f32,
    avec_lieu: bool,
    passages: usize,
    depliee: bool,
) -> Option<Disposition> {
    if !zone_assez_grande(zone) {
        return None;
    }
    let carte = Rect::from_min_size(
        pos2(zone.left() + MARGE, zone.bottom() - MARGE - HAUTEUR_CARTE),
        vec2(largeur, HAUTEUR_CARTE),
    );
    let lieu = avec_lieu.then(|| {
        Rect::from_min_size(
            carte.left_top() - vec2(0.0, HAUTEUR_LIEU),
            vec2(largeur, HAUTEUR_LIEU),
        )
    });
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
        let haut_encart = lieu.map_or(carte.top(), |lieu| lieu.top());
        let bas_gauche = pos2(carte.left(), haut_encart - ESPACE);
        (
            Rect::from_min_size(bas_gauche - vec2(0.0, taille.y), taille),
            visibles,
        )
    });
    Some(Disposition {
        carte,
        lieu,
        rangee,
    })
}

fn id_etat() -> Id {
    Id::unique("carte_dates_depliee")
}

/// La carte est dépliée (l'état survit au changement de photo).
fn depliee(ui: &Ui) -> bool {
    ui.data(|d| d.get_temp(id_etat())).unwrap_or(false)
}

/// Textes de l'encart : la date et, si le lieu est connu, son étiquette.
struct Textes {
    date: Arc<Galley>,
    lieu: Option<Arc<Galley>>,
}

/// Textes de l'encart, la date de la couleur voulue. L'étiquette du lieu, en gras sur une ligne, est coupée par « … »
/// à `LARGEUR_MAX_LIEU` de la largeur de la zone.
fn textes(ui: &Ui, zone: Rect, dates: &Dates, lieu: Option<&str>, couleur: Color32) -> Textes {
    let date =
        ui.painter()
            .layout_no_wrap(dates.libelle.clone(), FontId::proportional(13.0), couleur);
    let lieu = lieu.map(|texte| {
        let police = FontId::new(13.0, famille_grasse());
        let mut ligne = LayoutJob::simple_singleline(texte.to_owned(), police, Color32::WHITE);
        ligne.wrap.max_width = zone.width() * LARGEUR_MAX_LIEU - 2.0 * REMBOURRAGE;
        ligne.wrap.max_rows = 1;
        ligne.wrap.break_anywhere = true;
        ligne.wrap.overflow_character = Some('…');
        ui.painter().layout_job(ligne)
    });
    Textes { date, lieu }
}

impl Textes {
    /// Largeur de l'encart : la plus large des deux lignes, avec leurs marges et, si la carte se déplie, la place de la
    /// flèche.
    fn largeur(&self, depliable: bool) -> f32 {
        let fleche = if depliable { 18.0 } else { 0.0 };
        let date = self.date.size().x + 2.0 * REMBOURRAGE + fleche;
        let lieu = self
            .lieu
            .as_ref()
            .map_or(0.0, |lieu| lieu.size().x + 2.0 * REMBOURRAGE);
        date.max(lieu)
    }
}

/// Largeur de l'encart (date et lieu), pour que la barre de lecture le laisse libre.
pub fn largeur_encart(ui: &Ui, zone: Rect, dates: &Dates, lieu: Option<&str>) -> f32 {
    textes(ui, zone, dates, lieu, Color32::WHITE).largeur(dates.autres() > 0)
}

fn couleur_du_texte(depliable: bool) -> Color32 {
    Color32::from_white_alpha(if depliable { 255 } else { 120 })
}

/// Vrai si le pointeur est sur l'encart ou sur la rangée de vignettes.
pub fn pointeur_dessus(ui: &Ui, zone: Rect, dates: &Dates, lieu: Option<&str>) -> bool {
    let depliable = dates.autres() > 0;
    let textes = textes(ui, zone, dates, lieu, Color32::WHITE);
    let disposition = disposition(
        zone,
        textes.largeur(depliable),
        textes.lieu.is_some(),
        dates.passages.len(),
        depliable && depliee(ui),
    );
    let position = ui.input(|i| i.pointer.interact_pos());
    disposition
        .zip(position)
        .is_some_and(|(disposition, position)| {
            disposition.encart().contains(position)
                || disposition
                    .rangee
                    .is_some_and(|(rangee, _)| rangee.contains(position))
        })
}

/// Dessine l'encart ; rend la photo à ouvrir si l'utilisateur vient de cliquer sur une vignette.
pub fn afficher(
    ui: &mut Ui,
    zone: Rect,
    dates: &Dates,
    lieu: Option<&str>,
    vignettes: &mut Vignettes,
) -> Option<String> {
    let depliable = dates.autres() > 0;
    let textes = textes(ui, zone, dates, lieu, couleur_du_texte(depliable));
    let depliee = depliable && depliee(ui);
    let disposition = disposition(
        zone,
        textes.largeur(depliable),
        textes.lieu.is_some(),
        dates.passages.len(),
        depliee,
    )?;
    let peintre = ui.painter_at(zone);
    let a_ouvrir = disposition.rangee.and_then(|(rangee, visibles)| {
        afficher_rangee(ui, &peintre, rangee, dates, visibles, vignettes)
    });
    peintre.rect_filled(
        disposition.encart(),
        RAYON_COINS,
        Color32::from_black_alpha(150),
    );
    if let (Some(rect), Some(galley), Some(texte)) = (disposition.lieu, textes.lieu, lieu) {
        afficher_lieu(ui, &peintre, rect, galley, texte);
    }
    afficher_carte(ui, &peintre, &disposition, textes.date, depliable, depliee);
    a_ouvrir
}

/// Dessine la ligne du lieu, le texte entier en infobulle ; clic et glisser ne doivent pas atteindre la photo dessous.
fn afficher_lieu(ui: &Ui, peintre: &Painter, rect: Rect, galley: Arc<Galley>, texte: &str) {
    ui.interact(rect, Id::unique("lieu_photo"), Sense::click_and_drag())
        .on_hover_text(texte);
    let position = pos2(
        rect.left() + REMBOURRAGE,
        rect.center().y - galley.size().y / 2.0,
    );
    peintre.galley(position, galley, Color32::WHITE);
}

/// Dessine la ligne de la date, repliée ou dépliée ; un clic la replie ou la déplie.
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
    disposition(zone, 20.0, false, 2, false)
        .expect("zone assez grande")
        .carte
        .center()
}

/// Centre de la vignette de rang `rang` (parmi `passages`, tous visibles) de la rangée dépliée, pour les essais.
#[cfg(test)]
pub fn centre_de_la_vignette(zone: Rect, passages: usize, rang: usize) -> Pos2 {
    let (rangee, _) = disposition(zone, 20.0, false, passages, true)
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
        let (_, visibles) = disposition(zone, 100.0, false, 12, true)
            .and_then(|d| d.rangee)
            .expect("dépliée");
        assert!((1..12).contains(&visibles));
        let (rangee, _) = disposition(zone, 100.0, false, 12, true)
            .and_then(|d| d.rangee)
            .expect("dépliée");
        assert!(rangee.right() <= zone.right() - MARGE - LARGEUR_RESERVEE + 1e-3);
    }

    #[test]
    fn la_rangee_reste_au_dessus_de_l_etiquette_du_lieu() {
        let zone = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 500.0));
        let d = disposition(zone, 200.0, true, 3, true).expect("zone assez grande");
        let lieu = d.lieu.expect("lieu");
        let (rangee, _) = d.rangee.expect("dépliée");
        assert_eq!(lieu.bottom(), d.carte.top());
        assert!(rangee.bottom() < lieu.top());
        assert_eq!(d.encart().height(), HAUTEUR_LIEU + HAUTEUR_CARTE);
    }

    #[test]
    fn rien_n_est_dessine_dans_une_zone_trop_petite() {
        let zone = Rect::from_min_size(Pos2::ZERO, vec2(150.0, 150.0));
        assert!(disposition(zone, 100.0, false, 3, true).is_none());
    }
}
