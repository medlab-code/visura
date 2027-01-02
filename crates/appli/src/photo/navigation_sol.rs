// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Navigation au sol dans la photo : disque sous le pointeur pour aller à la photo de la séquence la plus proche du
//! point visé, ou d'une autre là où la séquence s'arrête. Les calculs de géométrie sont dans `coeur::au_sol` ; ici, seulement la projection à l'écran, le dessin
//! et les clics.

use coeur::au_sol::{self, PointSol};
use coeur::vue::{Vue, normaliser_angle};
use eframe::egui::{Color32, CursorIcon, Painter, Pos2, Rect, Response, Shape, Stroke, Ui};
use geo::geodesie::LonLat;

use crate::photo::PhotoOuverte;
use crate::photo::voisines::Sens;

/// Distance, en mètres, à laquelle le disque sous le pointeur est dessiné en vraie perspective : plus loin, il garde
/// cette forme et ne fait que rétrécir (valeur de départ, à ajuster à l'essai).
const DISTANCE_REFERENCE_DISQUE: f64 = 5.0;
/// Rayon au sol du disque à la distance de référence, en mètres (valeur de départ, à ajuster à l'essai).
const RAYON_DISQUE: f64 = 0.3;
/// Vitesse de rétrécissement du disque avec la distance : 0 le laisse constant, 1 suit la perspective (valeur de
/// départ, à ajuster à l'essai).
const EXPOSANT_RETRECISSEMENT: f64 = 0.5;
/// Rayon du petit disque central, en part du rayon du disque (valeur de départ, à ajuster à l'essai).
const PART_RAYON_CENTRE: f64 = 0.25;
/// Nombre de côtés des disques dessinés.
const COTES_DISQUE: usize = 32;

/// Passage entre le sol autour de la caméra et l'écran, pour la vue actuelle.
pub struct Projection {
    pub vue: Vue,
    pub zone: Rect,
    pub rapport: f64,
}

impl Projection {
    /// Position à l'écran d'un point du sol ; `None` s'il est derrière la caméra.
    pub fn ecran(&self, point: PointSol) -> Option<Pos2> {
        let (lacet, tangage) = au_sol::direction(point);
        let position = self.vue.position(lacet, tangage, self.rapport)?;
        Some(vers_ecran(self.zone, position))
    }

    /// Positions à l'écran d'une forme au sol ; `None` si un de ses points est derrière la caméra.
    pub fn forme(&self, points: &[PointSol]) -> Option<Vec<Pos2>> {
        points.iter().map(|&point| self.ecran(point)).collect()
    }

    /// Point du sol vu à la position `ecran` ; `None` si le regard n'atteint pas le sol à portée.
    fn sol_sous(&self, ecran: Pos2) -> Option<PointSol> {
        let (x, y) = depuis_ecran(self.zone, ecran);
        let (lacet, tangage) = self.vue.direction(x, y, self.rapport);
        au_sol::point_vise(lacet, tangage)
    }
}

/// Position à l'écran, en points, d'une position normalisée de la vue.
fn vers_ecran(zone: Rect, (x, y): (f64, f64)) -> Pos2 {
    Pos2::new(
        zone.left() + (x as f32 + 1.0) / 2.0 * zone.width(),
        zone.top() + (1.0 - y as f32) / 2.0 * zone.height(),
    )
}

/// Position normalisée de la vue d'un point de l'écran : inverse de `vers_ecran`.
fn depuis_ecran(zone: Rect, point: Pos2) -> (f64, f64) {
    (
        f64::from((point.x - zone.left()) / zone.width() * 2.0 - 1.0),
        f64::from(1.0 - (point.y - zone.top()) / zone.height() * 2.0),
    )
}

/// Polygone plein en sens horaire à l'écran, comme l'attend egui pour un remplissage net.
fn polygone_convexe(mut points: Vec<Pos2>, remplissage: Color32, trait_: Stroke) -> Shape {
    if aire_signee(&points) < 0.0 {
        points.reverse();
    }
    Shape::convex_polygon(points, remplissage, trait_)
}

/// Aire signée du polygone (positive en sens horaire à l'écran, où y descend).
fn aire_signee(points: &[Pos2]) -> f32 {
    let suivants = points.iter().cycle().skip(1);
    points
        .iter()
        .zip(suivants)
        .map(|(a, b)| a.x * b.y - b.x * a.y)
        .sum::<f32>()
        / 2.0
}

/// Position d'un lieu vu depuis la photo ouverte.
pub fn point_sol_de(photo: &PhotoOuverte, position: LonLat) -> PointSol {
    au_sol::point_sol_de(photo.fiche.position, photo.cap_photo(), position)
}

/// Lacet de la route : vers la photo suivante, à défaut à l'opposé de la précédente.
pub fn axe_de_la_route(photo: &PhotoOuverte) -> Option<f64> {
    let fiche = &photo.fiche;
    match (&fiche.suivante, &fiche.precedente) {
        (Some(suivante), _) => Some(point_sol_de(photo, suivante.position).lacet),
        (None, Some(precedente)) => Some(normaliser_angle(
            point_sol_de(photo, precedente.position).lacet + std::f64::consts::PI,
        )),
        (None, None) => None,
    }
}

/// Photos de la séquence en cours (identifiant, position au sol) : celles des alentours, la précédente et la suivante.
fn photos_de_la_sequence(photo: &PhotoOuverte) -> impl Iterator<Item = (&str, PointSol)> {
    let sequence = &photo.alentours.meme_sequence;
    let precedente = photo
        .fiche
        .precedente
        .as_ref()
        .filter(|p| !sequence.iter().any(|s| s.id == p.id));
    let id_precedente = precedente.map(|p| p.id.as_str());
    let suivante =
        photo.fiche.suivante.as_ref().filter(|s| {
            id_precedente != Some(s.id.as_str()) && !sequence.iter().any(|v| v.id == s.id)
        });
    sequence
        .iter()
        .chain(precedente)
        .chain(suivante)
        .map(|voisine| (voisine.id.as_str(), point_sol_de(photo, voisine.position)))
}

/// Photo d'une autre séquence qui prolonge la marche dans le sens `sens` : la plus proche, pour continuer au-delà du bout de
/// la séquence.
pub fn relais(photo: &PhotoOuverte, sens: Sens) -> Option<&str> {
    let axe = axe_de_la_route(photo)?;
    let marche = match sens {
        Sens::Avant => axe,
        Sens::Arriere => normaliser_angle(axe + std::f64::consts::PI),
    };
    let autres = photo.alentours.autres_sequences.iter();
    autres
        .filter_map(|autre| {
            let prochaine = match sens {
                Sens::Avant => autre.suivante.as_ref(),
                Sens::Arriere => autre.precedente.as_ref(),
            }?;
            let point = point_sol_de(photo, autre.position);
            au_sol::prolonge_la_marche(marche, point, point_sol_de(photo, prochaine.position))
                .then_some((autre.id.as_str(), point.distance))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(id, _)| id)
}

/// Photo à ouvrir pour le point visé : dans la séquence ; là où elle s'arrête, du côté visé seulement, et à défaut dans
/// une autre séquence.
fn photo_visee(photo: &PhotoOuverte, vise: PointSol) -> Option<&str> {
    if !photo.au_bout_de_la_sequence() {
        return au_sol::photo_visee_parmi(vise, photos_de_la_sequence(photo));
    }
    let du_cote_vise = |(_, point): &(&str, PointSol)| au_sol::du_cote_vise(vise, *point);
    let autres = photo.alentours.autres_sequences.iter();
    let autres = autres.map(|autre| (autre.id.as_str(), point_sol_de(photo, autre.position)));
    au_sol::photo_visee_parmi(vise, photos_de_la_sequence(photo).filter(du_cote_vise))
        .or_else(|| au_sol::photo_visee_parmi(vise, autres.filter(du_cote_vise)))
}

/// Photo à ouvrir pour le sol visé en `ecran`, avec le point visé.
fn photo_sous_le_pointeur<'a>(
    photo: &'a PhotoOuverte,
    projection: &Projection,
    ecran: Pos2,
) -> Option<(&'a str, PointSol)> {
    let vise = projection.sol_sous(ecran)?;
    let id = photo_visee(photo, vise)?;
    Some((id, vise))
}

/// Échelle à l'écran du disque visé à `distance` mètres, par rapport à son dessin à la distance de référence : 1 en
/// deçà, puis de plus en plus petite.
fn echelle_disque(distance: f64) -> f64 {
    (DISTANCE_REFERENCE_DISQUE / distance.max(DISTANCE_REFERENCE_DISQUE))
        .powf(EXPOSANT_RETRECISSEMENT)
}

/// Disque sous le pointeur, avec son petit disque central : la forme d'un disque couché au sol à la distance de
/// référence, dans la même direction, rétrécie selon la distance et posée sur le point visé.
fn dessiner_disque(peintre: &Painter, projection: &Projection, centre: PointSol) {
    let reference = PointSol {
        lacet: centre.lacet,
        distance: DISTANCE_REFERENCE_DISQUE,
    };
    let (Some(origine), Some(cible)) = (projection.ecran(reference), projection.ecran(centre))
    else {
        return;
    };
    let echelle = echelle_disque(centre.distance) as f32;
    let disques = [
        (
            RAYON_DISQUE,
            Color32::from_white_alpha(35),
            Stroke::new(1.5, Color32::from_white_alpha(200)),
        ),
        (
            RAYON_DISQUE * PART_RAYON_CENTRE,
            Color32::from_white_alpha(110),
            Stroke::NONE,
        ),
    ];
    for (rayon, remplissage, trait_) in disques {
        let cercle = au_sol::cercle(reference, rayon, COTES_DISQUE);
        if let Some(points) = projection.forme(&cercle) {
            let points = points
                .into_iter()
                .map(|point| cible + (point - origine) * echelle)
                .collect();
            peintre.add(polygone_convexe(points, remplissage, trait_));
        }
    }
}

/// Pointeur disponible pour la navigation : dans la photo, hors commandes, sans glisser en cours.
fn pointeur_disponible(
    ui: &Ui,
    zone: Rect,
    reponse: &Response,
    sur_commandes: bool,
) -> Option<Pos2> {
    if sur_commandes || reponse.dragged() || !(reponse.hovered() || reponse.clicked()) {
        return None;
    }
    ui.input(|i| i.pointer.interact_pos())
        .filter(|point| zone.contains(*point))
}

/// Dessine le disque au sol sous le pointeur et rend la photo à ouvrir si l'utilisateur vient de cliquer sur la route.
/// `reponse` est celle de la zone de la photo.
pub fn afficher(
    ui: &Ui,
    photo: &PhotoOuverte,
    projection: &Projection,
    reponse: &Response,
    sur_commandes: bool,
) -> Option<String> {
    let pointeur = pointeur_disponible(ui, projection.zone, reponse, sur_commandes)?;
    let (id, vise) = photo_sous_le_pointeur(photo, projection, pointeur)?;
    dessiner_disque(&ui.painter_at(projection.zone), projection, vise);
    ui.ctx().set_cursor_icon(CursorIcon::None);
    reponse.clicked().then(|| id.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_disque_retrecit_au_loin_sans_grossir_de_pres() {
        assert_eq!(echelle_disque(1.0), 1.0);
        assert_eq!(echelle_disque(DISTANCE_REFERENCE_DISQUE), 1.0);
        assert!((echelle_disque(4.0 * DISTANCE_REFERENCE_DISQUE) - 0.5).abs() < 1e-9);
        assert!(echelle_disque(80.0) < echelle_disque(40.0));
    }
}
