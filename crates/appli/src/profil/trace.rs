// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Tracé du profil en travers sur la carte : ses travers, les talus et les pieds de chute, aux couleurs du graphique.

use coeur::profil::{Cote, Profil};
use coeur::repere::vers_geographique;
use eframe::egui::{Color32, Painter, Pos2, Stroke};
use geo::geodesie::LonLat;
use walkers::Projector;

use super::coupe::{Coupe, Etendue};
use super::dessin::{CHUTE, SOL, TALUS};
use super::lecture::Releve;
use super::preferences::{Element, Preferences};
use super::recalage::Curseur;
use crate::carte::projeter;

const GRIS: Color32 = Color32::from_rgb(0x9a, 0xa0, 0xa6);
/// Liseré clair sous les traits : lisibles sur l'orthophoto comme sur le plan.
const LISERE: Color32 = Color32::from_rgba_premultiplied(191, 191, 191, 191);
const SURVOL: Color32 = Color32::from_rgb(0x3d, 0xae, 0xe9);

/// Segment, sa couleur et son épaisseur.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Segment {
    bouts: [LonLat; 2],
    couleur: Color32,
    epaisseur: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Trace {
    /// Dans l'ordre du dessin.
    segments: Vec<Segment>,
    pieds_de_chute: Vec<LonLat>,
    /// Bouts du travers de la photo, et leurs abscisses (m).
    photo: [(f64, LonLat); 2],
}

impl Trace {
    pub fn new(
        releve: &Releve,
        profil: &Profil,
        coupes: &[Coupe],
        etendue: &Etendue,
        preferences: &Preferences,
    ) -> Self {
        // Point de la Terre à une distance de l'origine, sur un demi-travers.
        let lieu = |le_long: f64, cote: Cote, distance: f64| -> Option<LonLat> {
            let travers = releve.lecture.travers.iter();
            let demi = travers
                .into_iter()
                .find(|t| t.le_long == le_long && t.cote == cote)?;
            Some(vers_geographique(
                demi.point(distance),
                releve.photo.position,
            ))
        };
        // Une abscisse négative est à gauche ; le travers est droit, un seul demi-travers suffit à le situer.
        let bouts = |le_long: f64| -> Option<[LonLat; 2]> {
            Some([
                lieu(le_long, Cote::Droit, etendue.gauche)?,
                lieu(le_long, Cote::Droit, etendue.droite)?,
            ])
        };
        let mut segments: Vec<Segment> = coupes
            .iter()
            .filter(|c| c.le_long != 0.0)
            .filter_map(|c| {
                Some(Segment {
                    bouts: bouts(c.le_long)?,
                    couleur: GRIS,
                    epaisseur: 2.0,
                })
            })
            .collect();
        let photo = bouts(0.0).unwrap_or([releve.photo.position; 2]);
        segments.push(Segment {
            bouts: photo,
            couleur: SOL,
            epaisseur: 3.5,
        });
        let bord = |le_long: f64, cote: Cote| {
            let coupe = coupes.iter().find(|c| c.le_long == le_long)?;
            coupe.bords.du(cote).map(|b| b.distance)
        };
        let mut pieds_de_chute = Vec::new();
        for cote in Cote::TOUS {
            let resultat = profil.cotes.du(cote);
            let talus = resultat
                .talus
                .filter(|_| preferences.montre(Element::Talus));
            if let Some(talus) = talus
                && let Some(bord) = bord(talus.le_long, cote)
                && let Some(haut) = lieu(talus.le_long, cote, bord + talus.pente.haut.distance)
                && let Some(pied) = lieu(talus.le_long, cote, bord + talus.pente.pied.distance)
            {
                segments.push(Segment {
                    bouts: [haut, pied],
                    couleur: TALUS,
                    epaisseur: 5.0,
                });
            }
            let chute = resultat
                .chute
                .filter(|_| preferences.montre(Element::Chute));
            if let Some(chute) = chute
                && let Some(bord) = bord(chute.le_long, cote)
            {
                pieds_de_chute.extend(lieu(chute.le_long, cote, bord + chute.distance));
            }
        }
        Self {
            segments,
            pieds_de_chute,
            photo: [(etendue.gauche, photo[0]), (etendue.droite, photo[1])],
        }
    }

    /// Point du travers de la photo à l'abscisse `x` (m) ; `None` hors de son tracé.
    fn point(&self, x: f64) -> Option<LonLat> {
        let [(xa, _), (xb, _)] = self.photo;
        (xa..=xb).contains(&x).then(|| self.lieu(x))
    }

    /// Même chose, tracé prolongé : un curseur peut être réglé au-delà.
    pub(super) fn lieu(&self, x: f64) -> LonLat {
        let [(xa, a), (xb, b)] = self.photo;
        let t = (x - xa) / (xb - xa);
        LonLat {
            lon: a.lon + (b.lon - a.lon) * t,
            lat: a.lat + (b.lat - a.lat) * t,
        }
    }
}

/// Ce que la carte dessine du profil.
#[derive(Clone, Copy)]
pub struct SurLaCarte<'a> {
    pub trace: &'a Trace,
    /// Abscisse du point survolé sur le graphique (m).
    pub survol: Option<f64>,
    pub curseurs: &'a [Curseur],
}

impl SurLaCarte<'_> {
    pub fn dessiner(&self, peintre: &Painter, projector: &Projector) {
        for segment in &self.trace.segments {
            let bouts: [Pos2; 2] = segment.bouts.map(|p| projeter(projector, p));
            peintre.line_segment(bouts, Stroke::new(segment.epaisseur + 2.5, LISERE));
            peintre.line_segment(bouts, Stroke::new(segment.epaisseur, segment.couleur));
        }
        let disque = |point: LonLat, rayon: f32, couleur: Color32| {
            let contour = Stroke::new(2.0, Color32::WHITE);
            peintre.circle(projeter(projector, point), rayon, couleur, contour);
        };
        for &pied in &self.trace.pieds_de_chute {
            disque(pied, 6.0, CHUTE);
        }
        if let Some(point) = self.survol.and_then(|x| self.trace.point(x)) {
            disque(point, 5.0, SURVOL);
        }
    }
}

#[cfg(test)]
mod tests {
    use coeur::repere::vers_local;

    use super::*;
    use crate::profil::essais::Cas;

    #[test]
    fn le_trace_suit_le_travers_et_le_point_survole_y_est() {
        let cas = Cas::en_remblai();
        let trace = &cas.calcule.trace;
        // Quatre voisins, la photo et le talus de droite.
        assert_eq!(trace.segments.len(), 6);
        assert_eq!(trace.pieds_de_chute.len(), 1);
        let photo = cas.releve.photo.position;
        let point = vers_local(trace.point(4.0).expect("sur le travers"), photo);
        assert!((point.est - 4.0).abs() < 1e-6 && point.nord.abs() < 1e-6);
        assert!(trace.point(80.0).is_none());
        let pied = vers_local(trace.pieds_de_chute[0], photo);
        assert!(pied.est > 3.5, "au-delà du bord droit : {pied:?}");
    }

    #[test]
    fn un_element_masque_quitte_aussi_la_carte() {
        let mut cas = Cas::en_remblai();
        cas.preferences.montrer(Element::Talus, false);
        cas.preferences.montrer(Element::Chute, false);
        cas.recalculer();
        assert_eq!(cas.calcule.trace.segments.len(), 5);
        assert!(cas.calcule.trace.pieds_de_chute.is_empty());
    }
}
