// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Les trous à reboucher dans un panorama : places, fenêtre de pixels autour d'eux et remplissage de leurs contours.
//! Une place est normalisée (0 à 1 en largeur et en hauteur du panorama) ; une suite de places est déroulée : sa
//! largeur peut sortir de cet intervalle plutôt que de sauter d'un bord à l'autre.

use std::f64::consts::{PI, TAU};

use crate::dessus::contour::COLONNES;
use crate::hauteur::Direction;
use crate::points::{Vecteur, direction};

pub type Place = [f64; 2];

/// Pas (degrés) des côtés d'un contour : au-delà, leur image dans le panorama s'écarte d'une droite.
const PAS_DU_COTE: f64 = 0.3;

/// Place dans le panorama d'une direction du repère de la photo (x à droite, y en haut, z devant), comme
/// `place_equirectangulaire` de `panorama.wgsl`.
pub fn place([x, y, z]: Vecteur) -> (f64, f64) {
    let lacet = x.atan2(z);
    let tangage = y.atan2(x.hypot(z));
    (lacet / TAU + 0.5, 0.5 - tangage / PI)
}

/// La direction (vecteur unitaire du repère de la photo) d'une place.
pub fn direction_de_la_place([x, y]: Place) -> Vecteur {
    let (lacet, tangage) = ((x - 0.5) * TAU, (0.5 - y) * PI);
    [
        tangage.cos() * lacet.sin(),
        tangage.sin(),
        tangage.cos() * lacet.cos(),
    ]
}

/// Ramène chaque place à moins d'un demi-tour de la précédente, la première de `depart`.
pub fn derouler(places: &mut [Place], depart: f64) {
    let mut avant = depart;
    for p in places {
        p[0] += (avant - p[0]).round();
        avant = p[0];
    }
}

/// Le contour cliqué sur la photo de cap `cap` (degrés), ses côtés suivis pas à pas : droits à l'écran, ils sont
/// courbes dans le panorama.
pub fn contour_en_places(points: &[Direction], cap: f64) -> Vec<Place> {
    let vecteur = |d: &Direction| {
        let [est, nord, haut] = direction(d.cap - cap, d.elevation);
        [est, haut, nord]
    };
    let mut places = Vec::new();
    for (i, d) in points.iter().enumerate() {
        let (a, b) = (vecteur(d), vecteur(&points[(i + 1) % points.len()]));
        let angle = (0..3).map(|k| a[k] * b[k]).sum::<f64>().clamp(-1.0, 1.0);
        let parts = (angle.acos().to_degrees() / PAS_DU_COTE).ceil().max(1.0) as u32;
        places.extend((0..parts).map(|k| {
            let part = f64::from(k) / f64::from(parts);
            let (x, y) = place(std::array::from_fn(|j| a[j] + (b[j] - a[j]) * part));
            [x, y]
        }));
    }
    let depart = places.first().map_or(0.0, |p| p[0]);
    derouler(&mut places, depart);
    places
}

/// La place est-elle sous le véhicule, ou à moins de `marge` degrés au-dessus de lui ? `elevations` : celles du bord du
/// véhicule, colonne par colonne depuis le bord gauche du panorama.
pub fn sous_le_vehicule(elevations: &[f32; COLONNES], [x, y]: Place, marge: f64) -> bool {
    let place = x.rem_euclid(1.0) * COLONNES as f64;
    let k = place.floor() as usize % COLONNES;
    let (a, b) = (elevations[k], elevations[(k + 1) % COLONNES]);
    let limite = f64::from(a) + f64::from(b - a) * place.fract();
    (0.5 - y) * 180.0 < limite + marge
}

/// Rectangle de pixels du panorama ; ses colonnes bouclent d'un bord à l'autre.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fenetre {
    /// Colonne de gauche, qui peut être négative.
    pub gauche: i64,
    pub haut: usize,
    pub largeur: usize,
    pub hauteur: usize,
    /// Largeur et hauteur du panorama.
    pub image: [usize; 2],
}

impl Fenetre {
    /// La fenêtre qui entoure `places` (déroulées), élargie de `marge` pixels ; `None` sans place.
    pub fn autour(
        places: impl Iterator<Item = Place>,
        image: [usize; 2],
        marge: usize,
    ) -> Option<Self> {
        let [colonnes, lignes] = image;
        let (mut bas, mut haut) = ([f64::MAX; 2], [f64::MIN; 2]);
        for p in places {
            for k in 0..2 {
                bas[k] = bas[k].min(p[k]);
                haut[k] = haut[k].max(p[k]);
            }
        }
        if bas[0] > haut[0] {
            return None;
        }
        let marge = marge as i64;
        let pixel = |v: f64, n: usize| (v * n as f64).floor() as i64;
        let mut gauche = pixel(bas[0], colonnes) - marge;
        let mut largeur = (pixel(haut[0], colonnes) + 1 + marge - gauche) as usize;
        if largeur >= colonnes {
            (gauche, largeur) = (0, colonnes);
        }
        let dessus = (pixel(bas[1], lignes) - marge).clamp(0, lignes as i64 - 1) as usize;
        let dessous = (pixel(haut[1], lignes) + 1 + marge).clamp(0, lignes as i64) as usize;
        Some(Self {
            gauche,
            haut: dessus,
            largeur,
            hauteur: dessous.saturating_sub(dessus).max(1),
            image,
        })
    }

    /// Une place en pixels de la fenêtre, prise au tour le plus proche d'elle.
    pub fn en_pixels(&self, [x, y]: Place) -> [f64; 2] {
        let [colonnes, lignes] = self.image.map(|n| n as f64);
        let centre = self.gauche as f64 + self.largeur as f64 / 2.0;
        let x = x * colonnes;
        let x = x - ((x - centre) / colonnes).round() * colonnes;
        [x - self.gauche as f64, y * lignes - self.haut as f64]
    }

    /// La place du centre du pixel (`x`, `y`) de la fenêtre.
    pub fn place_du_pixel(&self, x: usize, y: usize) -> Place {
        let [colonnes, lignes] = self.image.map(|n| n as f64);
        [
            (self.gauche as f64 + x as f64 + 0.5) / colonnes,
            (self.haut as f64 + y as f64 + 0.5) / lignes,
        ]
    }

    /// Colonne du panorama de la colonne `x` de la fenêtre.
    pub fn colonne(&self, x: usize) -> usize {
        (self.gauche + x as i64).rem_euclid(self.image[0] as i64) as usize
    }
}

/// Met à vrai les pixels de `masque` (lignes de `largeur`) dont le centre est dans `polygone`, en pixels.
pub fn remplir_le_polygone(masque: &mut [bool], largeur: usize, polygone: &[[f64; 2]]) {
    let n = polygone.len();
    if n < 3 || largeur == 0 {
        return;
    }
    let hauteur = masque.len() / largeur;
    let (bas, haut) = polygone
        .iter()
        .fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p[1]), b.max(p[1])));
    let lignes = (bas.floor().max(0.0) as usize)..(haut.ceil().max(0.0) as usize).min(hauteur);
    let mut coupes = Vec::new();
    for y in lignes {
        let h = y as f64 + 0.5;
        coupes.clear();
        for i in 0..n {
            let (a, b) = (polygone[i], polygone[(i + 1) % n]);
            if (a[1] <= h) != (b[1] <= h) {
                coupes.push(a[0] + (h - a[1]) / (b[1] - a[1]) * (b[0] - a[0]));
            }
        }
        coupes.sort_by(f64::total_cmp);
        for paire in coupes.as_chunks::<2>().0 {
            let de = (paire[0] - 0.5).ceil().max(0.0) as usize;
            let a = ((paire[1] - 0.5).floor() + 1.0).max(0.0) as usize;
            let a = a.min(largeur);
            if de < a {
                masque[y * largeur + de..y * largeur + a].fill(true);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_place_et_sa_direction_sont_inverses() {
        for p in [[0.1, 0.3], [0.5, 0.5], [0.99, 0.8]] {
            let (x, y) = place(direction_de_la_place(p));
            assert!((x - p[0]).abs() < 1e-9 && (y - p[1]).abs() < 1e-9);
        }
        let (x, y) = place([1.0, -1.0, 0.0]);
        assert!((x - 0.75).abs() < 1e-9 && (y - 0.75).abs() < 1e-9);
    }

    #[test]
    fn un_contour_a_cheval_sur_la_couture_reste_d_un_seul_tenant() {
        let points = [(178.0, -5.0), (-178.0, -5.0), (-178.0, -9.0), (178.0, -9.0)]
            .map(|(cap, elevation)| Direction { cap, elevation });
        let places = contour_en_places(&points, 0.0);
        assert!(places.len() > 8, "côtés suivis pas à pas");
        let fenetre = Fenetre::autour(places.iter().copied(), [3600, 1800], 10).expect("fenêtre");
        assert!(fenetre.largeur < 70, "{}", fenetre.largeur);
        assert_eq!(fenetre.colonne((3600 - fenetre.gauche) as usize), 0);
        let polygone: Vec<_> = places.iter().map(|&p| fenetre.en_pixels(p)).collect();
        let mut masque = vec![false; fenetre.largeur * fenetre.hauteur];
        remplir_le_polygone(&mut masque, fenetre.largeur, &polygone);
        // 4° sur 4° à 10 pixels par degré, les côtés un peu bombés
        let dedans = masque.iter().filter(|&&m| m).count();
        assert!((1450..1750).contains(&dedans), "{dedans}");
    }

    #[test]
    fn sous_le_vehicule_avec_sa_marge() {
        let elevations = [-40.0; COLONNES];
        let a = |degres: f64| [0.3, 0.5 - degres / 180.0];
        assert!(sous_le_vehicule(&elevations, a(-41.0), 0.0));
        assert!(!sous_le_vehicule(&elevations, a(-39.0), 0.0));
        assert!(sous_le_vehicule(&elevations, a(-39.0), 2.5));
    }
}
