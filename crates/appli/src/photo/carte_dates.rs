// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Carte des dates en bas à gauche de la photo : repliée, la date de la photo et le nombre d'autres passages ; dépliée,
//! une rangée de vignettes, une par passage. Au-dessus, le lieu et, sur un pont, son nom, sa hauteur de chute et ce qu'il
//! franchit. Dessin et clics seulement : les passages viennent de `dates`.

use std::sync::Arc;

#[cfg(test)]
use eframe::egui::Pos2;
use eframe::egui::{
    Align2, Color32, CursorIcon, FontId, Galley, Id, Painter, Rect, Sense, Stroke, StrokeKind, Ui,
    Vec2, pos2, text::LayoutJob, vec2,
};
use interface::theme::{COULEUR_ACTION, famille_grasse};
use services::panoramax::mois_annee;

use crate::barre_sombre::{self, MARGE};
use crate::icones::{COTE, Icone};
use crate::photo::barre_lecture;
use crate::photo::commandes_photo::{largeur_occupee, zone_assez_grande};
use crate::photo::dates::{Dates, Passage};
use crate::photo::vignettes::Vignettes;
use crate::ponts::{Chute, Pont};

const HAUTEUR_CARTE: f32 = 28.0;
/// Hauteur d'une ligne de la légende (pont, lieu), au-dessus de la carte.
const HAUTEUR_LIGNE: f32 = 22.0;
/// Largeur maximale de la légende, en part de la largeur de la photo ; au-delà, elle est coupée par « … »
/// (valeur de départ, à ajuster à l'essai).
const LARGEUR_MAX_LEGENDE: f32 = 0.45;
/// Marge intérieure de la carte et de la rangée de vignettes.
const REMBOURRAGE: f32 = 8.0;
/// Espace entre la carte et la rangée, et entre deux vignettes.
const ESPACE: f32 = 6.0;
/// Taille d'une vignette (valeur de départ, à ajuster à l'essai).
const TAILLE_VIGNETTE: Vec2 = vec2(96.0, 58.0);
/// Hauteur de la date sous une vignette.
const HAUTEUR_DATE: f32 = 16.0;
const GRIS_ATTENTE: Color32 = Color32::from_gray(70);

/// Ce que l'encart dit de la photo, au-dessus de sa date.
#[derive(Clone, Copy, Default)]
pub struct Legende<'a> {
    /// Étiquette du lieu.
    pub lieu: Option<&'a str>,
    /// Pont sur lequel la photo est posée.
    pub pont: Option<&'a Pont>,
}

/// Ligne de la légende : son texte, son infobulle, et si elle est mise en avant.
struct Ligne {
    texte: String,
    aide: String,
    grasse: bool,
}

impl Legende<'_> {
    /// Lignes de haut en bas. La chute suit le nom du pont : coupée, la ligne la plus longue est celle de ce qu'il franchit.
    fn lignes(self) -> Vec<Ligne> {
        let mut lignes = Vec::new();
        if let Some(pont) = self.pont {
            let chute = pont.chute();
            let texte = match chute {
                Chute::Inconnue => pont.nom().to_owned(),
                _ => format!("{} · chute {}", pont.nom(), chute.texte()),
            };
            lignes.push(Ligne {
                texte,
                aide: chute.explication(),
                grasse: true,
            });
            lignes.extend(pont.franchi().map(|franchi| Ligne {
                texte: franchi.to_owned(),
                aide: franchi.to_owned(),
                grasse: false,
            }));
        }
        lignes.extend(self.lieu.map(|lieu| Ligne {
            texte: lieu.to_owned(),
            aide: lieu.to_owned(),
            grasse: true,
        }));
        lignes
    }
}

/// Emplacements de la carte et de la rangée de vignettes.
struct Disposition {
    /// Ligne de la date, sur toute la largeur de l'encart.
    carte: Rect,
    /// Lignes de la légende, au-dessus de la carte, de haut en bas.
    legende: Vec<Rect>,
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
    /// Encart : la carte et, au-dessus, la légende.
    fn encart(&self) -> Rect {
        self.legende
            .iter()
            .fold(self.carte, |encart, ligne| encart.union(*ligne))
    }
}

/// Emplacements dans la zone de la photo, pour un encart de `largeur` (avec `lignes` lignes de légende) et
/// `passages` passages ; `None` si la zone est trop petite. Quand toutes les vignettes ne tiennent pas, les plus
/// récentes restent.
fn disposition(
    zone: Rect,
    largeur: f32,
    lignes: usize,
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
    let haut_encart = carte.top() - lignes as f32 * HAUTEUR_LIGNE;
    let legende = (0..lignes)
        .map(|rang| {
            let haut = haut_encart + rang as f32 * HAUTEUR_LIGNE;
            Rect::from_min_size(pos2(carte.left(), haut), vec2(largeur, HAUTEUR_LIGNE))
        })
        .collect();
    let rangee = depliee.then(|| {
        // La rangée s'arrête avant les commandes de droite.
        let place = zone.width() - MARGE - largeur_occupee() - ESPACE - 2.0 * REMBOURRAGE;
        let tiennent = ((place + ESPACE) / (TAILLE_VIGNETTE.x + ESPACE))
            .floor()
            .max(1.0) as usize;
        let visibles = passages.min(tiennent);
        let taille = vec2(
            visibles as f32 * (TAILLE_VIGNETTE.x + ESPACE) - ESPACE + 2.0 * REMBOURRAGE,
            TAILLE_VIGNETTE.y + HAUTEUR_DATE + 2.0 * REMBOURRAGE,
        );
        // Au-dessus de l'encart, et de la barre de lecture, plus haute que la seule ligne de date.
        let barre = zone.bottom() - MARGE - barre_lecture::HAUTEUR;
        let bas_gauche = pos2(carte.left(), haut_encart.min(barre) - ESPACE);
        (
            Rect::from_min_size(bas_gauche - vec2(0.0, taille.y), taille),
            visibles,
        )
    });
    Some(Disposition {
        carte,
        legende,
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

#[cfg(test)]
pub fn deplier_pour_essai(ui: &Ui) {
    ui.data_mut(|d| d.insert_temp(id_etat(), true));
}

/// Textes de l'encart : la date, et la légende mise en page.
struct Textes {
    date: Arc<Galley>,
    legende: Vec<(Ligne, Arc<Galley>)>,
}

/// Textes de l'encart, la date de la couleur voulue. Une ligne de la légende est coupée par « … » à
/// `LARGEUR_MAX_LEGENDE` de la largeur de la zone.
fn textes(ui: &Ui, zone: Rect, dates: &Dates, legende: Legende, couleur: Color32) -> Textes {
    let date =
        ui.painter()
            .layout_no_wrap(dates.libelle.clone(), FontId::proportional(13.0), couleur);
    let mettre_en_page = |ligne: Ligne| {
        let police = if ligne.grasse {
            FontId::new(13.0, famille_grasse())
        } else {
            FontId::proportional(13.0)
        };
        let mut texte = LayoutJob::simple_singleline(ligne.texte.clone(), police, Color32::WHITE);
        texte.wrap.max_width = zone.width() * LARGEUR_MAX_LEGENDE - 2.0 * REMBOURRAGE;
        texte.wrap.max_rows = 1;
        texte.wrap.break_anywhere = true;
        texte.wrap.overflow_character = Some('…');
        (ligne, ui.painter().layout_job(texte))
    };
    let legende = legende.lignes().into_iter().map(mettre_en_page).collect();
    Textes { date, legende }
}

impl Textes {
    /// Largeur de l'encart : la plus large des lignes, avec leurs marges et, si la carte se déplie, la place de la
    /// flèche.
    fn largeur(&self, depliable: bool) -> f32 {
        let fleche = if depliable { 18.0 } else { 0.0 };
        self.legende
            .iter()
            .map(|(_, ligne)| ligne.size().x)
            .fold(self.date.size().x + fleche, f32::max)
            + 2.0 * REMBOURRAGE
    }
}

/// Encart préparé pour une image : textes déjà mis en page et largeur calculée.
pub struct Encart {
    depliable: bool,
    textes: Textes,
    largeur: f32,
}

/// Met en page les textes de l'encart une seule fois par image.
pub fn preparer(ui: &Ui, zone: Rect, dates: &Dates, legende: Legende) -> Encart {
    let depliable = dates.autres() > 0;
    let textes = textes(ui, zone, dates, legende, couleur_du_texte(depliable));
    let largeur = textes.largeur(depliable);
    Encart {
        depliable,
        textes,
        largeur,
    }
}

impl Encart {
    /// Largeur de l'encart (date et légende), pour que la barre de lecture le laisse libre.
    pub fn largeur(&self) -> f32 {
        self.largeur
    }

    /// Vrai si le pointeur est sur l'encart ou sur la rangée de vignettes.
    pub fn pointeur_dessus(&self, ui: &Ui, zone: Rect, passages: usize) -> bool {
        let disposition = disposition(
            zone,
            self.largeur,
            self.textes.legende.len(),
            passages,
            self.depliable && depliee(ui),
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
        self,
        ui: &mut Ui,
        zone: Rect,
        dates: &Dates,
        vignettes: &mut Vignettes,
    ) -> Option<String> {
        let depliee = self.depliable && depliee(ui);
        let disposition = disposition(
            zone,
            self.largeur,
            self.textes.legende.len(),
            dates.passages.len(),
            depliee,
        )?;
        let peintre = ui.painter_at(zone);
        let a_ouvrir = disposition.rangee.and_then(|(rangee, visibles)| {
            afficher_rangee(ui, &peintre, rangee, dates, visibles, vignettes)
        });
        barre_sombre::fond(&peintre, disposition.encart());
        for (rang, (rect, (ligne, galley))) in disposition
            .legende
            .iter()
            .zip(self.textes.legende)
            .enumerate()
        {
            afficher_ligne(ui, &peintre, rang, *rect, &ligne, galley);
        }
        afficher_carte(
            ui,
            &peintre,
            &disposition,
            self.textes.date,
            self.depliable,
            depliee,
        );
        a_ouvrir
    }
}

/// Largeur de l'encart (date et légende), pour que la barre de lecture le laisse libre.
#[cfg(test)]
pub fn largeur_encart(ui: &Ui, zone: Rect, dates: &Dates, legende: Legende) -> f32 {
    preparer(ui, zone, dates, legende).largeur()
}

fn couleur_du_texte(depliable: bool) -> Color32 {
    Color32::from_white_alpha(if depliable { 255 } else { 120 })
}

/// Dessine l'encart ; rend la photo à ouvrir si l'utilisateur vient de cliquer sur une vignette.
#[cfg(test)]
pub fn afficher(
    ui: &mut Ui,
    zone: Rect,
    dates: &Dates,
    legende: Legende,
    vignettes: &mut Vignettes,
) -> Option<String> {
    preparer(ui, zone, dates, legende).afficher(ui, zone, dates, vignettes)
}

/// Dessine une ligne de la légende ; clic et glisser ne doivent pas atteindre la photo dessous.
fn afficher_ligne(
    ui: &Ui,
    peintre: &Painter,
    rang: usize,
    rect: Rect,
    ligne: &Ligne,
    galley: Arc<Galley>,
) {
    ui.interact(
        rect,
        Id::unique(("legende_photo", rang)),
        Sense::click_and_drag(),
    )
    .on_hover_text(&ligne.aide);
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
        let centre = pos2(carte.right() - REMBOURRAGE - 5.0, carte.center().y);
        let zone = Rect::from_center_size(centre, Vec2::splat(COTE));
        // La rangée s'ouvre au-dessus de la carte.
        let fleche = if depliee {
            Icone::Replier
        } else {
            Icone::Deplier
        };
        fleche.dessiner(ui, zone, Color32::WHITE);
    }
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
    barre_sombre::fond(peintre, rangee);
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
            peintre.rect_filled(rect, 4.0, GRIS_ATTENTE);
        }
    }
    if passage.ouvert {
        let trait_ = Stroke::new(2.5, COULEUR_ACTION);
        peintre.rect_stroke(rect, 4.0, trait_, StrokeKind::Outside);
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
    disposition(zone, 20.0, 0, 2, false)
        .expect("zone assez grande")
        .carte
        .center()
}

/// Centre de la vignette de rang `rang` (parmi `passages`, tous visibles) de la rangée dépliée, pour les essais.
#[cfg(test)]
pub fn centre_de_la_vignette(zone: Rect, passages: usize, rang: usize) -> Pos2 {
    let (rangee, _) = disposition(zone, 20.0, 0, passages, true)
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
        let (_, visibles) = disposition(zone, 100.0, 0, 12, true)
            .and_then(|d| d.rangee)
            .expect("dépliée");
        assert!((1..12).contains(&visibles));
        let (rangee, _) = disposition(zone, 100.0, 0, 12, true)
            .and_then(|d| d.rangee)
            .expect("dépliée");
        assert!(rangee.right() <= zone.right() - largeur_occupee() - ESPACE + 1e-3);
    }

    #[test]
    fn la_rangee_reste_au_dessus_de_la_legende() {
        let zone = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 500.0));
        let d = disposition(zone, 200.0, 3, 3, true).expect("zone assez grande");
        let (premiere, derniere) = (d.legende[0], d.legende[2]);
        let (rangee, _) = d.rangee.expect("dépliée");
        assert_eq!(derniere.bottom(), d.carte.top());
        assert!(rangee.bottom() < premiere.top());
        assert_eq!(d.encart().height(), 3.0 * HAUTEUR_LIGNE + HAUTEUR_CARTE);
    }

    #[test]
    fn la_rangee_reste_au_dessus_de_la_barre_de_lecture() {
        let zone = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 500.0));
        let (rangee, _) = disposition(zone, 200.0, 0, 3, true)
            .and_then(|d| d.rangee)
            .expect("dépliée");
        assert!(rangee.bottom() < zone.bottom() - MARGE - barre_lecture::HAUTEUR);
    }

    #[test]
    fn rien_n_est_dessine_dans_une_zone_trop_petite() {
        let zone = Rect::from_min_size(Pos2::ZERO, vec2(150.0, 150.0));
        assert!(disposition(zone, 100.0, 0, 3, true).is_none());
    }
}
