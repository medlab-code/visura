// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Étiquettes des mesures, sur la photo et sur la carte : texte blanc sur fond sombre, sans qu'une étiquette en recouvre
//! une autre. Celle qui n'a pas la place glisse le long de sa mesure ou, à défaut, s'en écarte, reliée à elle par un trait
//! fin.

use eframe::egui::layers::ShapeIdx;
use eframe::egui::{Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, Vec2, vec2};

use crate::barre_sombre;

const REMBOURRAGE: Vec2 = vec2(8.0, 3.0);
/// Vide laissé entre deux étiquettes empilées.
const ECART: f32 = 2.0;
/// Rangées de secours, de la hauteur de l'étiquette, de chaque côté de sa place.
const RANGEES: [f32; 4] = [1.0, 2.0, 3.0, 4.0];
/// Endroits d'un trait où son étiquette peut se poser, du milieu vers les bouts.
pub const LE_LONG_DU_TRAIT: [f32; 5] = [0.5, 0.35, 0.65, 0.2, 0.8];

/// Étiquettes déjà posées sur l'image en cours ; les premières servies gardent leur place.
#[derive(Default)]
pub struct Etiquettes {
    placees: Vec<Rect>,
    masque: Option<Rect>,
    /// Traits des étiquettes écartées, dessinés d'un bloc sous toutes les étiquettes : aucun n'en barre une.
    traits: Vec<Shape>,
    place_des_traits: Option<ShapeIdx>,
}

impl Etiquettes {
    /// Zone de la loupe : elle montre aussi la valeur, aucune étiquette ne s'y dessine.
    pub fn masquer(&mut self, zone: Option<Rect>) {
        self.masque = zone;
    }

    /// Écrit `texte` dans le premier cadre libre de ceux que `cadres` donne pour sa taille, le meilleur en tête, ou à
    /// l'écart s'ils sont tous pris. `attache` : point de la mesure d'où part alors le trait.
    pub fn ecrire(
        &mut self,
        peintre: &Painter,
        texte: &str,
        police: f32,
        attache: Pos2,
        cadres: impl FnOnce(Vec2) -> Vec<Rect>,
    ) {
        let police = FontId::proportional(police);
        let galerie = peintre.layout_no_wrap(texte.to_owned(), police, Color32::WHITE);
        let voulus = cadres(galerie.size() + 2.0 * REMBOURRAGE);
        let place_des_traits = *self
            .place_des_traits
            .get_or_insert_with(|| peintre.add(Shape::Noop));
        let Some(fond) = self.placer(&voulus, peintre.clip_rect()) else {
            return;
        };
        if !voulus.contains(&fond) {
            let trait_ = Stroke::new(1.0, Color32::WHITE);
            let bouts = [attache, fond.clamp(attache)];
            self.traits.push(Shape::line_segment(bouts, trait_));
            peintre.set(place_des_traits, Shape::Vec(self.traits.clone()));
        }
        barre_sombre::fond(peintre, fond);
        peintre.galley(fond.min + REMBOURRAGE, galerie, Color32::WHITE);
    }

    /// Réserve le premier libre des cadres `voulus`, ou à défaut une rangée voisine du meilleur, dans `limites` ; `None`
    /// si le meilleur est sous la loupe ou si tout est pris.
    fn placer(&mut self, voulus: &[Rect], limites: Rect) -> Option<Rect> {
        let voulu = *voulus.first()?;
        let sous_la_loupe = |zone: Rect| self.masque.is_some_and(|m| m.intersects(zone));
        if sous_la_loupe(voulu) {
            return None;
        }
        // Du côté opposé à l'étiquette qui gêne : deux hauteurs voisines gardent leur ordre.
        let genee_par_le_haut = self
            .placees
            .iter()
            .find(|p| p.intersects(voulu))
            .is_some_and(|p| p.center().y < voulu.center().y);
        let sens = if genee_par_le_haut { 1.0 } else { -1.0 };
        let pas = voulu.height() + ECART;
        let rangees = [sens, -sens]
            .into_iter()
            .flat_map(|sens| RANGEES.map(|rangee| voulu.translate(vec2(0.0, sens * rangee * pas))));
        let libre = voulus.iter().copied().chain(rangees).find(|&zone| {
            (zone == voulu || limites.contains_rect(zone))
                && !sous_la_loupe(zone)
                && !self.placees.iter().any(|p| p.intersects(zone))
        })?;
        self.placees.push(libre);
        Some(libre)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::pos2;

    const LIMITES: Rect = Rect {
        min: Pos2::ZERO,
        max: pos2(400.0, 400.0),
    };

    fn zone(x: f32, y: f32) -> Rect {
        Rect::from_min_size(pos2(x, y), vec2(50.0, 20.0))
    }

    #[test]
    fn deux_etiquettes_au_meme_endroit_s_empilent() {
        let mut etiquettes = Etiquettes::default();
        let poser = |e: &mut Etiquettes, z| e.placer(&[z], LIMITES);
        assert_eq!(
            poser(&mut etiquettes, zone(100.0, 200.0)),
            Some(zone(100.0, 200.0))
        );
        assert_eq!(
            poser(&mut etiquettes, zone(120.0, 205.0)),
            Some(zone(120.0, 227.0))
        );
        assert_eq!(
            poser(&mut etiquettes, zone(300.0, 200.0)),
            Some(zone(300.0, 200.0))
        );
    }

    #[test]
    fn une_etiquette_glisse_le_long_de_sa_mesure_avant_de_s_en_ecarter() {
        let mut etiquettes = Etiquettes::default();
        let voulus = [zone(100.0, 200.0), zone(40.0, 201.0), zone(160.0, 199.0)];
        for attendu in voulus {
            assert_eq!(etiquettes.placer(&voulus, LIMITES), Some(attendu));
        }
        assert_eq!(
            etiquettes.placer(&voulus, LIMITES),
            Some(zone(100.0, 178.0))
        );
    }

    #[test]
    fn deux_etiquettes_voisines_gardent_leur_ordre() {
        for (premiere, seconde) in [(200.0, 212.0), (212.0, 200.0)] {
            let mut etiquettes = Etiquettes::default();
            let a = etiquettes.placer(&[zone(100.0, premiere)], LIMITES);
            let b = etiquettes.placer(&[zone(100.0, seconde)], LIMITES);
            let (a, b) = (a.expect("posée"), b.expect("posée"));
            assert_eq!(a.top() < b.top(), premiere < seconde);
            assert!(!a.intersects(b));
        }
    }

    #[test]
    fn dix_mesures_voisines_n_ont_aucune_etiquette_sur_une_autre() {
        let mut etiquettes = Etiquettes::default();
        for i in 0..10 {
            etiquettes.placer(
                &[zone(100.0 + 9.0 * i as f32, 200.0 + 7.0 * i as f32)],
                LIMITES,
            );
        }
        let placees = &etiquettes.placees;
        assert!(placees.len() >= 8, "{} étiquettes", placees.len());
        for (i, a) in placees.iter().enumerate() {
            assert!(placees[..i].iter().all(|b| !a.intersects(*b)));
        }
    }

    #[test]
    fn une_etiquette_en_haut_de_l_image_se_decale_vers_le_bas() {
        let mut etiquettes = Etiquettes::default();
        etiquettes.placer(&[zone(100.0, 5.0)], LIMITES);
        assert_eq!(
            etiquettes.placer(&[zone(100.0, 5.0)], LIMITES),
            Some(zone(100.0, 27.0))
        );
    }

    #[test]
    fn rien_ne_s_ecrit_sous_la_loupe() {
        let mut etiquettes = Etiquettes::default();
        etiquettes.masquer(Some(Rect::from_min_size(
            pos2(90.0, 90.0),
            vec2(100.0, 100.0),
        )));
        assert_eq!(etiquettes.placer(&[zone(100.0, 100.0)], LIMITES), None);
        etiquettes.placer(&[zone(100.0, 200.0)], LIMITES);
        // Au-dessus, la loupe : la seconde descend.
        assert_eq!(
            etiquettes.placer(&[zone(100.0, 200.0)], LIMITES),
            Some(zone(100.0, 222.0))
        );
    }
}
