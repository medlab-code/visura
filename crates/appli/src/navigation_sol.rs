// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Navigation au sol dans la photo : chevrons blancs vers les rues qui partent de la route, et disque sous le pointeur pour aller à la photo de la séquence la plus proche du
//! point visé. Les calculs de géométrie sont dans `coeur::au_sol` ; ici, seulement la projection à l'écran, le dessin
//! et les clics.

use std::collections::HashSet;

use coeur::au_sol::{self, PointSol};
use coeur::vue::{Vue, normaliser_angle};
use eframe::egui::{Color32, CursorIcon, Painter, Pos2, Rect, Response, Shape, Stroke, Ui};
use geo::geodesie::LonLat;
use services::panoramax::date_lisible;

use crate::photo::PhotoOuverte;

/// Taille du chevron d'un embranchement (valeur de départ, à ajuster à l'essai).
const TAILLE_CHEVRON_EMBRANCHEMENT: f64 = 1.6;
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
/// Opacité du chevron blanc, au repos puis au survol (valeur de départ, à ajuster à l'essai).
const OPACITE_CHEVRON: u8 = 225;
const OPACITE_CHEVRON_SURVOLE: u8 = 255;
/// Indices, dans le contour d'un chevron, des deux bras convexes qui le remplissent.
const BRAS_CHEVRON: [[usize; 4]; 2] = [[5, 0, 1, 4], [4, 1, 2, 3]];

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

/// Chevron d'embranchement cliquable, projeté à l'écran.
pub struct Marque {
    /// Les six points du contour du chevron.
    pub contour: Vec<Pos2>,
    /// Photo ouverte par un clic.
    pub id: String,
    aide: String,
}

impl Marque {
    /// Le point est dans le chevron (l'un ou l'autre de ses bras).
    fn contient(&self, point: Pos2) -> bool {
        self.bras()
            .iter()
            .any(|bras| dans_polygone_convexe(bras, point))
    }

    fn bras(&self) -> [Vec<Pos2>; 2] {
        BRAS_CHEVRON.map(|indices| indices.map(|i| self.contour[i]).to_vec())
    }

    fn dessiner(&self, peintre: &Painter, survole: bool) {
        let opacite = if survole {
            OPACITE_CHEVRON_SURVOLE
        } else {
            OPACITE_CHEVRON
        };
        // Blanc plein, liseré sombre pour rester lisible sur une route claire.
        let remplissage = Color32::from_white_alpha(opacite);
        let trait_ = Stroke::new(1.0, Color32::from_black_alpha(120));
        for bras in self.bras() {
            peintre.add(polygone_convexe(bras, remplissage, Stroke::NONE));
        }
        peintre.add(Shape::closed_line(self.contour.clone(), trait_));
    }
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

/// Le point est dans le polygone convexe (bord compris).
fn dans_polygone_convexe(polygone: &[Pos2], point: Pos2) -> bool {
    let produits: Vec<f32> = polygone
        .iter()
        .zip(polygone.iter().cycle().skip(1))
        .map(|(a, b)| (b.x - a.x) * (point.y - a.y) - (b.y - a.y) * (point.x - a.x))
        .collect();
    produits.iter().all(|p| *p >= 0.0) || produits.iter().all(|p| *p <= 0.0)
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

/// Chevrons blancs vers les rues qui partent de la route, d'après les photos d'autres séquences.
fn marques_des_embranchements(photo: &PhotoOuverte, projection: &Projection) -> Vec<Marque> {
    let Some(axe) = axe_de_la_route(photo) else {
        return Vec::new();
    };
    let autres = &photo.alentours.autres_sequences;
    let points: Vec<PointSol> = autres
        .iter()
        .map(|autre| point_sol_de(photo, autre.position))
        .collect();
    au_sol::embranchements(axe, &points)
        .into_iter()
        .filter_map(|embranchement| {
            let autre = &autres[embranchement.indice];
            let chevron = au_sol::chevron(
                embranchement.position,
                embranchement.orientation,
                TAILLE_CHEVRON_EMBRANCHEMENT,
            );
            let aide = match &autre.date {
                Some(date) => format!("Autre séquence · {}", date_lisible(date)),
                None => "Autre séquence".to_owned(),
            };
            Some(Marque {
                contour: projection.forme(&chevron)?,
                id: autre.id.clone(),
                aide,
            })
        })
        .collect()
}

/// Tous les chevrons visibles : ceux des embranchements.
pub fn marques(photo: &PhotoOuverte, projection: &Projection) -> Vec<Marque> {
    marques_des_embranchements(photo, projection)
}

/// Photos de la séquence en cours (identifiant, position au sol) : celles des alentours, la précédente et la suivante.
fn photos_de_la_sequence(photo: &PhotoOuverte) -> Vec<(&str, PointSol)> {
    let voisines = [&photo.fiche.precedente, &photo.fiche.suivante]
        .into_iter()
        .flatten();
    let mut deja_vues = HashSet::new();
    photo
        .alentours
        .meme_sequence
        .iter()
        .chain(voisines)
        .filter(|voisine| deja_vues.insert(voisine.id.as_str()))
        .map(|voisine| (voisine.id.as_str(), point_sol_de(photo, voisine.position)))
        .collect()
}

/// Photo de la séquence la plus proche du sol visé en `ecran`, avec le point visé.
fn photo_sous_le_pointeur<'a>(
    photo: &'a PhotoOuverte,
    projection: &Projection,
    ecran: Pos2,
) -> Option<(&'a str, PointSol)> {
    let vise = projection.sol_sous(ecran)?;
    let candidates = photos_de_la_sequence(photo);
    let positions: Vec<PointSol> = candidates.iter().map(|(_, point)| *point).collect();
    let indice = au_sol::photo_visee(vise, &positions)?;
    Some((candidates[indice].0, vise))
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

/// Dessine les repères au sol et rend la photo à ouvrir si l'utilisateur vient de cliquer sur un chevron ou sur la
/// route. `reponse` est celle de la zone de la photo.
pub fn afficher(
    ui: &Ui,
    photo: &PhotoOuverte,
    projection: &Projection,
    reponse: &Response,
    sur_commandes: bool,
) -> Option<String> {
    let marques = marques(photo, projection);
    let pointeur = pointeur_disponible(ui, projection.zone, reponse, sur_commandes);
    let survolee = pointeur.and_then(|point| marques.iter().position(|m| m.contient(point)));
    let sur_la_route = pointeur
        .filter(|_| survolee.is_none())
        .and_then(|point| photo_sous_le_pointeur(photo, projection, point));
    let peintre = ui.painter_at(projection.zone);
    if let Some((_, vise)) = sur_la_route {
        dessiner_disque(&peintre, projection, vise);
    }
    for (indice, marque) in marques.iter().enumerate() {
        marque.dessiner(&peintre, Some(indice) == survolee);
    }
    let cible = match (survolee, sur_la_route) {
        (Some(indice), _) => {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            reponse.clone().on_hover_text(&marques[indice].aide);
            marques[indice].id.as_str()
        }
        (None, Some((id, _))) => {
            ui.ctx().set_cursor_icon(CursorIcon::None);
            id
        }
        (None, None) => return None,
    };
    reponse.clicked().then(|| cible.to_owned())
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
