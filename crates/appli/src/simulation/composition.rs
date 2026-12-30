// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Images de l'export composées sur le processeur : bandeau du bas, étiquettes « Avant » et « Après », côte à côte.

use ab_glyph::{Font, ScaleFont, point};

use crate::profil::export::polices::Polices;

/// Hauteur du bandeau, en part de celle de l'image : choix de Visura, lisible sans masquer la route.
const PART_DU_BANDEAU: f32 = 0.03;
/// Hauteur des étiquettes « Avant » et « Après », en part de celle de l'image : choix de Visura.
const PART_DE_L_ETIQUETTE: f32 = 0.045;
/// Corps du texte, en part de la hauteur de son fond : choix de Visura.
const PART_DU_TEXTE: f32 = 0.68;
/// Opacité du fond sombre sous le texte : choix de Visura.
const OPACITE_DU_FOND: f32 = 0.65;
/// Filet blanc entre les deux images côte à côte, en part de la hauteur : choix de Visura (4 pixels en 1080).
const PART_DU_FILET: f32 = 1.0 / 270.0;
const BLANC: [u8; 4] = [255; 4];

/// Image RGBA opaque, ligne par ligne depuis le haut.
#[derive(Clone)]
pub struct Image {
    pub largeur: u32,
    pub hauteur: u32,
    pub rgba: Vec<u8>,
}

/// Rectangle en pixels : gauche, haut, largeur, hauteur.
#[derive(Clone, Copy)]
struct Zone {
    x: u32,
    y: u32,
    largeur: u32,
    hauteur: u32,
}

impl Image {
    /// Mêle `couleur` au pixel (`x`, `y`) selon `part` ; hors de l'image, rien.
    fn meler(&mut self, x: i64, y: i64, couleur: [u8; 4], part: f32) {
        if x < 0 || y < 0 || x >= i64::from(self.largeur) || y >= i64::from(self.hauteur) {
            return;
        }
        let debut = 4 * (y as usize * self.largeur as usize + x as usize);
        let part = part.clamp(0.0, 1.0);
        for (canal, &dessus) in self.rgba[debut..debut + 3].iter_mut().zip(&couleur) {
            *canal = (f32::from(*canal) * (1.0 - part) + f32::from(dessus) * part).round() as u8;
        }
    }

    fn remplir(&mut self, zone: Zone, couleur: [u8; 4], opacite: f32) {
        for y in zone.y..zone.y + zone.hauteur {
            for x in zone.x..zone.x + zone.largeur {
                self.meler(i64::from(x), i64::from(y), couleur, opacite);
            }
        }
    }

    /// Recopie `source` à partir de la colonne `gauche` ; les hauteurs sont les mêmes.
    fn poser(&mut self, source: &Image, gauche: u32) {
        let ligne = 4 * source.largeur as usize;
        for (y, pixels) in source.rgba.chunks_exact(ligne).enumerate() {
            let debut = 4 * (y * self.largeur as usize + gauche as usize);
            self.rgba[debut..debut + ligne].copy_from_slice(pixels);
        }
    }
}

/// Largeur (pixels) de `texte` au corps `taille`.
fn largeur_du_texte(polices: &Polices, texte: &str, taille: f32) -> f32 {
    polices.largeur(texte, taille, false)
}

/// Écrit `texte` en blanc, au corps `taille`, à partir de `gauche`, centré sur la hauteur de `zone`.
fn ecrire(image: &mut Image, polices: &Polices, texte: &str, taille: f32, gauche: f32, zone: Zone) {
    let echelle = polices.echelle(taille, false);
    let police = polices.font(false).as_scaled(echelle);
    let base = zone.y as f32 + (zone.hauteur as f32 + police.ascent() + police.descent()) / 2.0;
    let mut x = gauche;
    let mut precedent = None;
    for caractere in texte.chars() {
        let glyphe = police.glyph_id(caractere);
        if let Some(precedent) = precedent {
            x += police.kern(precedent, glyphe);
        }
        let pose = glyphe.with_scale_and_position(echelle, point(x, base));
        if let Some(contour) = police.font.outline_glyph(pose) {
            let cadre = contour.px_bounds();
            contour.draw(|dx, dy, couverture| {
                let x = cadre.min.x as i64 + i64::from(dx);
                let y = cadre.min.y as i64 + i64::from(dy);
                image.meler(x, y, BLANC, couverture);
            });
        }
        x += police.h_advance(glyphe);
        precedent = Some(glyphe);
    }
}

/// Bandeau sombre au bas de l'image, et `texte` en blanc, réduit s'il ne tient pas.
pub fn poser_le_bandeau(image: &mut Image, polices: &Polices, texte: &str) {
    let hauteur = (image.hauteur as f32 * PART_DU_BANDEAU).round() as u32;
    let zone = Zone {
        x: 0,
        y: image.hauteur.saturating_sub(hauteur),
        largeur: image.largeur,
        hauteur,
    };
    image.remplir(zone, [0, 0, 0, 255], OPACITE_DU_FOND);
    let marge = hauteur as f32 / 2.0;
    let mut taille = hauteur as f32 * PART_DU_TEXTE;
    let place = image.largeur as f32 - 2.0 * marge;
    let largeur = largeur_du_texte(polices, texte, taille);
    if largeur > place {
        taille *= place / largeur;
    }
    ecrire(image, polices, texte, taille, marge, zone);
}

/// Étiquette sur fond sombre, en haut à gauche de la moitié qui commence à la colonne `gauche`.
fn etiqueter(image: &mut Image, polices: &Polices, texte: &str, gauche: u32) {
    let hauteur = (image.hauteur as f32 * PART_DE_L_ETIQUETTE).round() as u32;
    let marge = hauteur / 3;
    let taille = hauteur as f32 * PART_DU_TEXTE;
    let largeur = largeur_du_texte(polices, texte, taille).ceil() as u32 + 2 * marge;
    let zone = Zone {
        x: gauche + marge,
        y: marge,
        largeur,
        hauteur,
    };
    image.remplir(zone, [0, 0, 0, 255], OPACITE_DU_FOND);
    ecrire(image, polices, texte, taille, (zone.x + marge) as f32, zone);
}

/// Les deux images de même taille, avec leurs bandeaux, l'une à côté de l'autre : filet blanc et étiquettes.
pub fn cote_a_cote(avant: &Image, apres: &Image, polices: &Polices) -> Image {
    let filet = ((avant.hauteur as f32 * PART_DU_FILET).round() as u32).max(1);
    let largeur = avant.largeur + filet + apres.largeur;
    let mut image = Image {
        largeur,
        hauteur: avant.hauteur,
        rgba: vec![255; 4 * largeur as usize * avant.hauteur as usize],
    };
    let droite = avant.largeur + filet;
    image.poser(avant, 0);
    image.poser(apres, droite);
    etiqueter(&mut image, polices, "Avant", 0);
    etiqueter(&mut image, polices, "Après", droite);
    image
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRIS: u8 = 200;

    fn unie(largeur: u32, hauteur: u32) -> Image {
        Image {
            largeur,
            hauteur,
            rgba: vec![GRIS; 4 * (largeur * hauteur) as usize],
        }
    }

    /// Rouge du pixel (`x`, `y`).
    fn rouge(image: &Image, x: u32, y: u32) -> u8 {
        image.rgba[4 * (y * image.largeur + x) as usize]
    }

    /// Colonnes du bandeau qui portent du texte.
    fn colonnes_ecrites(image: &Image) -> Vec<u32> {
        let haut = image.hauteur - (image.hauteur as f32 * PART_DU_BANDEAU).round() as u32;
        (0..image.largeur)
            .filter(|&x| (haut..image.hauteur).any(|y| rouge(image, x, y) > 150))
            .collect()
    }

    #[test]
    fn le_bandeau_assombrit_le_bas_et_un_texte_long_y_tient() {
        let polices = Polices::charger().expect("polices");
        let mut image = unie(640, 1080);
        poser_le_bandeau(
            &mut image,
            polices,
            &"Simulation, image retouchée ".repeat(6),
        );
        assert_eq!(rouge(&image, 320, 1000), GRIS);
        assert!(rouge(&image, 1, 1079) < 100);
        let ecrites = colonnes_ecrites(&image);
        assert!(!ecrites.is_empty());
        assert!(*ecrites.last().expect("texte") < 640 - 8, "{ecrites:?}");
    }

    #[test]
    fn cote_a_cote_double_la_largeur_avec_un_filet_blanc() {
        let polices = Polices::charger().expect("polices");
        let image = cote_a_cote(&unie(1920, 1080), &unie(1920, 1080), polices);
        assert_eq!((image.largeur, image.hauteur), (3844, 1080));
        assert_eq!(rouge(&image, 1921, 500), 255);
        assert_eq!(rouge(&image, 100, 500), GRIS);
        // Les étiquettes, en haut à gauche de chaque moitié
        assert!(rouge(&image, 20, 20) < 100);
        assert!(rouge(&image, 1944, 20) < 100);
    }
}
