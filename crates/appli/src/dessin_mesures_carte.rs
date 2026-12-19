// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Dessin des mesures de la carte (longueurs et surfaces) et du tracé en cours, au-dessus de la vue du dessus et du
//! filaire. Style du site (`src/carte-styles.js`, `src/dessus.js` et `src/style.css` de web-measures) : mesure faite en
//! trait rouge, croix jaunes à ses points, étiquette sombre à côté ; tracé en cours en tirets rouges, étiquette blanche
//! au pointeur ; liseré jaune autour de la carte tant qu'un outil est actif. Dessin seulement : l'état est dans
//! `mesure_carte`.

use coeur::dessus::surface::{MESURE_MIN, aire, longueur};
use eframe::egui::{
    Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2, vec2,
};
use geo::geodesie::LonLat;
use interface::theme::nombre;
use walkers::Projector;

use crate::carte::projeter;
use crate::dessin_hauteur::{EPAISSEUR_CURSEUR, trait_de_curseur};
use crate::mesure_carte::{MesureCarte, Outil, Resultat};
use crate::mesure_largeur::{DroiteDeLaCarte, Largeur};

/// Trait d'une mesure et tracé en cours (`ROUGE` du site).
const ROUGE: Color32 = Color32::from_rgb(0xe5, 0x39, 0x35);
/// Croix des points et liseré de la carte (`JAUNE` du site).
const JAUNE: Color32 = Color32::from_rgb(0xff, 0xeb, 0x00);
const EPAISSEUR: f32 = 3.0;
/// Droite de largeur en cours, plus fine que la largeur entre ses bords.
const EPAISSEUR_DROITE: f32 = 1.5;
const VERT: Color32 = Color32::from_rgb(0x39, 0xff, 0x14);
/// Mesure survolée dans la liste.
const EPAISSEUR_EVIDENCE: f32 = 5.0;
const EPAISSEUR_TRACE: f32 = 2.0;
/// Tirets du tracé en cours : trois et deux fois son épaisseur.
const TIRET: f32 = 6.0;
const ECART_TIRET: f32 = 4.0;
/// Croix d'un point : demi-longueur, puis épaisseurs du bord sombre et du trait jaune.
const DEMI_CROIX: f32 = 8.0;
const EPAISSEUR_BORD_CROIX: f32 = 4.0;
const EPAISSEUR_CROIX: f32 = 2.0;
const EPAISSEUR_LISERE: f32 = 4.0;
/// Distance au pointeur (points d'écran) sous laquelle un clic ferme la surface sur son premier sommet (`CLOSE_PX` du
/// site).
pub const RAYON_FERMETURE_PX: f32 = 10.0;
const POLICE_ETIQUETTE: f32 = 12.0;
/// Écart entre le centre d'une surface et celui de son étiquette, et entre le pointeur et celui de l'étiquette du tracé.
const ECART_SURFACE: f32 = 26.0;
const ECART_POINTEUR: f32 = 14.0;
/// Écart entre un trait et le bord de son étiquette, et demi-taille d'une croix avec sa marge.
const ECART_TRAIT: f32 = 5.0;
const DEMI_CROIX_ET_MARGE: f32 = 10.0;
/// Écart maximal de l'étiquette d'un trait court, qui s'éloigne tant qu'elle touche une croix.
const ECART_MAX: f32 = 80.0;

/// Ce que la carte dessine des mesures.
#[derive(Clone, Copy)]
pub struct Mesurage<'a> {
    /// Outil actif.
    pub outil: Option<Outil>,
    /// Points posés du tracé en cours.
    pub trace: &'a [LonLat],
    /// Mesures terminées.
    pub mesures: &'a [MesureCarte],
    /// Mesure survolée dans la liste.
    pub en_evidence: Option<usize>,
    /// Largeurs mesurées sur la photo : un trait entre leurs deux bords.
    pub largeurs: &'a [Largeur],
    /// Droite de largeur en cours, sur toute sa longueur.
    pub droite: Option<DroiteDeLaCarte>,
}

/// Mesures terminées, puis, avec un outil actif, tracé en cours jusqu'au pointeur (`pointeur` : sa place à l'écran et
/// sur la Terre, s'il est sur la carte) et liseré de la carte.
pub fn dessiner(
    peintre: &Painter,
    projector: &Projector,
    zone: Rect,
    mesurage: &Mesurage,
    pointeur: Option<(Pos2, LonLat)>,
) {
    for (indice, mesure) in mesurage.mesures.iter().enumerate() {
        let en_evidence = mesurage.en_evidence == Some(indice);
        dessiner_mesure(peintre, projector, mesure, en_evidence);
    }
    for largeur in mesurage.largeurs {
        let bords = largeur.bords_sur_la_carte().map(|p| projeter(projector, p));
        let trait_ = Stroke::new(EPAISSEUR, couleur_de_la_droite(largeur.calee));
        peintre.line_segment(bords, trait_);
        dessiner_curseurs(peintre, bords);
        dessiner_etiquette(peintre, &bords, largeur.etiquette());
    }
    if let Some(droite) = mesurage.droite {
        let bouts = droite.bouts.map(|p| projeter(projector, p));
        let trait_ = Stroke::new(EPAISSEUR_DROITE, couleur_de_la_droite(droite.calee));
        peintre.line_segment(bouts, trait_);
        // Ceux d'une largeur de la liste sont déjà dessinés avec elle.
        if droite.proposee {
            dessiner_curseurs(peintre, droite.bords.map(|p| projeter(projector, p)));
        }
    }
    if let Some(outil) = mesurage.outil {
        dessiner_trace(peintre, projector, outil, mesurage.trace, pointeur);
        let lisere = Stroke::new(EPAISSEUR_LISERE, JAUNE);
        peintre.rect_stroke(zone, 0.0, lisere, StrokeKind::Inside);
    }
}

fn dessiner_mesure(
    peintre: &Painter,
    projector: &Projector,
    mesure: &MesureCarte,
    en_evidence: bool,
) {
    let points: Vec<Pos2> = mesure
        .points
        .iter()
        .map(|&p| projeter(projector, p))
        .collect();
    let epaisseur = if en_evidence {
        EPAISSEUR_EVIDENCE
    } else {
        EPAISSEUR
    };
    let trait_ = Stroke::new(epaisseur, ROUGE);
    peintre.add(match mesure.resultat {
        Resultat::Longueur { .. } => Shape::line(points.clone(), trait_),
        Resultat::Surface { .. } => Shape::closed_line(points.clone(), trait_),
    });
    for &point in &points {
        dessiner_croix(peintre, point);
    }
    dessiner_etiquette(peintre, &points, mesure.resultat.etiquette());
}

/// Une largeur est verte si sa photo est calée, rouge sinon, comme sur la photo, que l'outil soit actif ou non.
fn couleur_de_la_droite(calee: bool) -> Color32 {
    if calee { VERT } else { ROUGE }
}

/// Curseurs rouges à point blanc aux deux bords d'une largeur, perpendiculaires à elle, comme sur la photo.
fn dessiner_curseurs(peintre: &Painter, bords: [Pos2; 2]) {
    for bouts in traits_des_curseurs(bords) {
        trait_de_curseur(peintre, bouts, EPAISSEUR_CURSEUR, ROUGE);
    }
}

/// Bouts des deux curseurs, de la taille d'une croix : l'étiquette les évite de même.
fn traits_des_curseurs([a, b]: [Pos2; 2]) -> [[Pos2; 2]; 2] {
    let demi = (b - a).normalized().rot90() * DEMI_CROIX;
    [a, b].map(|bord| [bord - demi, bord + demi])
}

/// Étiquette sombre : à côté du trait pour deux points, au-dessus du centre sinon.
fn dessiner_etiquette(peintre: &Painter, points: &[Pos2], etiquette: String) {
    let galerie = peintre.layout_no_wrap(
        etiquette,
        FontId::proportional(POLICE_ETIQUETTE),
        Color32::WHITE,
    );
    let taille = galerie.size() + vec2(12.0, 4.0);
    let centre = match points[..] {
        [a, b] => centre_a_cote_du_trait(a, b, taille),
        _ => centre_des_points(points) - vec2(0.0, ECART_SURFACE),
    };
    let fond = Rect::from_center_size(centre, taille);
    // rgba(32, 33, 36, 0,85) du site
    let couleur = Color32::from_rgba_unmultiplied(32, 33, 36, 217);
    peintre.rect_filled(fond, 3.0, couleur);
    let coin = Align2::CENTER_CENTER
        .anchor_size(centre, galerie.size())
        .min;
    peintre.galley(coin, galerie, Color32::WHITE);
}

/// Tracé en cours : tirets jusqu'au pointeur (contour refermé pour une surface), points posés et valeur du moment.
fn dessiner_trace(
    peintre: &Painter,
    projector: &Projector,
    outil: Outil,
    trace: &[LonLat],
    pointeur: Option<(Pos2, LonLat)>,
) {
    let posees: Vec<Pos2> = trace.iter().map(|&p| projeter(projector, p)).collect();
    let Some(&premier) = posees.first() else {
        return;
    };
    let mut ligne = posees.clone();
    ligne.extend(pointeur.map(|(ecran, _)| ecran));
    if outil == Outil::Surface {
        ligne.push(premier);
    }
    let trait_ = Stroke::new(EPAISSEUR_TRACE, ROUGE);
    peintre.extend(Shape::dashed_line(&ligne, trait_, TIRET, ECART_TIRET));
    for &point in &posees {
        peintre.circle(point, 3.0, ROUGE, Stroke::new(1.0, Color32::WHITE));
    }
    if let Some((ecran, terre)) = pointeur
        && let Some(texte) = valeur_du_moment(outil, trace, terre)
    {
        etiquette_du_trace(peintre, ecran - vec2(0.0, ECART_POINTEUR), texte);
    }
}

/// Valeur du tracé s'il finissait au pointeur ; `None` s'il est trop petit pour être une mesure.
fn valeur_du_moment(outil: Outil, trace: &[LonLat], pointeur: LonLat) -> Option<String> {
    match outil {
        Outil::Longueur => {
            let metres = longueur(*trace.first()?, pointeur);
            (metres >= MESURE_MIN).then(|| format!("{} m", nombre(metres, 2)))
        }
        Outil::Surface => {
            if trace.len() < 2 {
                return None;
            }
            let contour: Vec<LonLat> = trace.iter().copied().chain([pointeur]).collect();
            let aire = aire(&contour);
            (aire >= MESURE_MIN).then(|| format!("{} m²", nombre(aire, 1)))
        }
    }
}

/// Texte sombre sur fond blanc, centré sur `centre`.
fn etiquette_du_trace(peintre: &Painter, centre: Pos2, texte: String) {
    let police = FontId::proportional(POLICE_ETIQUETTE);
    let couleur = Color32::from_gray(0x11);
    let galerie = peintre.layout_no_wrap(texte, police, couleur);
    let place = Align2::CENTER_CENTER.anchor_size(centre, galerie.size());
    peintre.rect_filled(place.expand2(vec2(4.0, 1.0)), 4.0, Color32::WHITE);
    peintre.galley(place.min, galerie, couleur);
}

/// Croix jaune à bord sombre, sur un point de mesure.
fn dessiner_croix(peintre: &Painter, centre: Pos2) {
    for trait_ in [
        Stroke::new(EPAISSEUR_BORD_CROIX, Color32::from_black_alpha(178)),
        Stroke::new(EPAISSEUR_CROIX, JAUNE),
    ] {
        for bras in [vec2(DEMI_CROIX, 0.0), vec2(0.0, DEMI_CROIX)] {
            peintre.line_segment([centre - bras, centre + bras], trait_);
        }
    }
}

fn centre_des_points(points: &[Pos2]) -> Pos2 {
    let somme = points
        .iter()
        .fold(Vec2::ZERO, |somme, p| somme + p.to_vec2());
    (somme / points.len().max(1) as f32).to_pos2()
}

/// Centre de l'étiquette d'un trait (`besideLine` du site) : à côté de son milieu, perpendiculairement et vers le haut,
/// assez loin pour ne toucher ni le trait ni les croix de ses bouts.
fn centre_a_cote_du_trait(a: Pos2, b: Pos2, taille: Vec2) -> Pos2 {
    let milieu = a + (b - a) / 2.0;
    if a.distance(b) < 1.0 {
        return milieu - vec2(0.0, ECART_SURFACE);
    }
    let mut normale = (b - a).normalized().rot90();
    if normale.y > 0.0 || (normale.y == 0.0 && normale.x < 0.0) {
        normale = -normale;
    }
    let demi = taille / 2.0;
    let mut ecart = demi.x * normale.x.abs() + demi.y * normale.y.abs() + ECART_TRAIT;
    let touche = |croix: Pos2, ecart: f32| {
        let d = croix - (milieu + normale * ecart);
        d.x.abs() < demi.x + DEMI_CROIX_ET_MARGE && d.y.abs() < demi.y + DEMI_CROIX_ET_MARGE
    };
    while ecart < ECART_MAX && (touche(a, ecart) || touche(b, ecart)) {
        ecart += 2.0;
    }
    milieu + normale * ecart
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::pos2;

    #[test]
    fn l_etiquette_d_un_trait_se_place_au_dessus_sans_toucher_les_croix() {
        let taille = vec2(60.0, 18.0);
        for (a, b) in [
            (pos2(0.0, 0.0), pos2(300.0, 0.0)),
            (pos2(300.0, 0.0), pos2(0.0, 0.0)),
            (pos2(0.0, 0.0), pos2(20.0, 5.0)),
        ] {
            let centre = centre_a_cote_du_trait(a, b, taille);
            assert!(centre.y < a.y.min(b.y), "{a:?} {b:?}");
            let fond = Rect::from_center_size(centre, taille).expand(DEMI_CROIX);
            assert!(!fond.contains(a) && !fond.contains(b), "{a:?} {b:?}");
        }
        // Trait vertical : à droite
        let centre = centre_a_cote_du_trait(pos2(0.0, 0.0), pos2(0.0, 300.0), taille);
        assert_eq!(centre, pos2(35.0, 150.0));
    }

    #[test]
    fn les_curseurs_sont_centres_sur_les_bords_et_perpendiculaires_a_la_largeur() {
        let bords = [pos2(10.0, 20.0), pos2(40.0, 60.0)];
        for ([a, b], bord) in traits_des_curseurs(bords).into_iter().zip(bords) {
            assert!((a + (b - a) / 2.0).distance(bord) < 1e-3);
            assert!((b - a).dot(bords[1] - bords[0]).abs() < 1e-2);
            assert!((a.distance(b) - 2.0 * DEMI_CROIX).abs() < 1e-3);
        }
    }

    #[test]
    fn la_valeur_du_moment_manque_tant_que_le_trace_est_trop_petit() {
        let a = LonLat {
            lon: 5.0,
            lat: 47.0,
        };
        let b = LonLat { lon: 5.0001, ..a };
        let c = LonLat { lat: 47.0001, ..b };
        assert_eq!(valeur_du_moment(Outil::Longueur, &[a], a), None);
        assert!(valeur_du_moment(Outil::Longueur, &[a], b).is_some_and(|t| t.ends_with(" m")));
        assert_eq!(valeur_du_moment(Outil::Surface, &[a], b), None);
        assert!(valeur_du_moment(Outil::Surface, &[a, b], c).is_some_and(|t| t.ends_with(" m²")));
    }
}
