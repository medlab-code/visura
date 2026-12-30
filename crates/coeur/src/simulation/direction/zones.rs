// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Zones cliquables d'un panneau composé : où se trouve chaque partie que l'on peut modifier (branche, registre, lame,
//! panneau), en fractions du dessin, donc quelle que soit l'échelle à laquelle il est montré.

use super::Compose;
use super::dimensions::UNITES_PAR_MM;

/// Un rectangle d'une partie du panneau. Une partie peut en avoir plusieurs ; le premier est celui de son texte.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zone {
    /// Rang de la partie dans la saisie.
    pub partie: usize,
    /// x, y, largeur et hauteur, de 0 à 1 depuis le coin haut gauche du dessin.
    pub rect: [f64; 4],
}

impl Compose {
    /// Ajoute le rectangle `[x, y, largeur, hauteur]` (unités du SVG) à la partie `partie`, ramené au dessin.
    pub(super) fn ajouter_une_zone(&mut self, partie: usize, [x, y, w, h]: [f64; 4]) {
        let [largeur, hauteur] = self.taille.map(|m| m * 1000.0 * UNITES_PAR_MM);
        let [x0, y0] = [x / largeur, y / hauteur].map(|v| v.clamp(0.0, 1.0));
        let [x1, y1] = [(x + w) / largeur, (y + h) / hauteur].map(|v| v.clamp(0.0, 1.0));
        self.zones.push(Zone {
            partie,
            rect: [x0, y0, x1 - x0, y1 - y0],
        });
    }

    /// Le dessin entier n'a qu'une partie.
    pub(super) fn une_seule_partie(mut self) -> Self {
        self.zones = vec![Zone {
            partie: 0,
            rect: [0.0, 0.0, 1.0, 1.0],
        }];
        self
    }
}

/// La partie au point `[x, y]` (fractions du dessin). Là où deux zones se recouvrent, celle dont le milieu est le plus
/// près.
pub fn partie_au_point(zones: &[Zone], [x, y]: [f64; 2]) -> Option<usize> {
    let ecart = |[gauche, haut, w, h]: [f64; 4]| (x - gauche - w / 2.0).hypot(y - haut - h / 2.0);
    zones
        .iter()
        .filter(|z| {
            let [gauche, haut, w, h] = z.rect;
            (gauche..=gauche + w).contains(&x) && (haut..=haut + h).contains(&y)
        })
        .min_by(|a, b| ecart(a.rect).total_cmp(&ecart(b.rect)))
        .map(|z| z.partie)
}
