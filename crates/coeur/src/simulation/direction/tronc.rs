// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Tronc d'un carrefour D42a courbé vers la direction principale (`d42.py`, `TroncCourbe`) et flèches des branches.
//! La courbe finit en (`x_fin`, 0) dans l'axe de la branche principale ; le tronc est vertical sous `y_debut`.
//! Cotes en multiples de Hb ; un côté vaut 1 à droite du tronc et -1 à gauche.

const LARGEUR: f64 = 0.87;
const HAUTEUR_COURBE: f64 = 2.73;
const LARGEUR_LATERALE: f64 = 0.50;
const TETE_LATERALE: f64 = 0.54;
const CONGE: f64 = 1.10;
pub const FUT_PRINCIPAL: f64 = 3.30;

/// Longueur de la pointe d'une flèche au-delà du bout de son fût, en multiples de la taille de la tête.
const AVANCE_DE_LA_POINTE: f64 = 1.166;

/// Fût et tête de flèche normalisée partant de `[x, y]` dans la direction unitaire `[ux, uy]` : (tracé, pointe).
pub fn fleche_de_branche(
    [x, y]: [f64; 2],
    [ux, uy]: [f64; 2],
    fut: f64,
    largeur: f64,
    hb: f64,
) -> (String, [f64; 2]) {
    let [nx, ny] = [uy, -ux];
    let demi = largeur / 2.0;
    let [xf, yf] = [x + ux * fut, y + uy * fut];
    // (le long du fût, en travers), en multiples de Hb.
    let tete = [
        (0.000, demi / hb),
        (-0.700, 1.050),
        (0.233, 1.050),
        (AVANCE_DE_LA_POINTE, 0.000),
        (0.233, -1.050),
        (-0.700, -1.050),
        (0.000, -demi / hb),
    ];
    let pied = [
        [x - nx * demi, y - ny * demi],
        [x + nx * demi, y + ny * demi],
    ];
    let points = pied.into_iter().chain(
        tete.into_iter()
            .map(|(u, n)| [xf + (u * ux + n * nx) * hb, yf + (u * uy + n * ny) * hb]),
    );
    let pointe = [
        xf + AVANCE_DE_LA_POINTE * hb * ux,
        yf + AVANCE_DE_LA_POINTE * hb * uy,
    ];
    (polygone(points), pointe)
}

fn polygone(points: impl Iterator<Item = [f64; 2]>) -> String {
    let parties: Vec<String> = points
        .enumerate()
        .map(|(i, [x, y])| format!("{} {x:.1},{y:.1}", if i == 0 { 'M' } else { 'L' }))
        .collect();
    parties.join(" ") + " Z"
}

pub struct TroncCourbe {
    hb: f64,
    pub largeur: f64,
    /// 1 quand le tronc se courbe vers la droite, -1 vers la gauche.
    pub sens: f64,
    pub y_debut: f64,
    rayon: f64,
    pub x_fin: f64,
}

impl TroncCourbe {
    pub fn new(angle: f64, hb: f64) -> Self {
        let sens = if angle > 0.0 { 1.0 } else { -1.0 };
        let angle = angle.abs().to_radians();
        let y_debut = HAUTEUR_COURBE * hb;
        let rayon = y_debut / angle.sin();
        Self {
            hb,
            largeur: LARGEUR * hb,
            sens,
            y_debut,
            rayon,
            x_fin: sens * rayon * (1.0 - angle.cos()),
        }
    }

    /// Abscisse de l'axe à la hauteur `y`, et cap (radians, 0 vers le haut).
    fn axe(&self, y: f64) -> (f64, f64) {
        let theta = ((self.y_debut - y).min(self.y_debut).max(0.0) / self.rayon).asin();
        (
            self.sens * self.rayon * (1.0 - theta.cos()),
            self.sens * theta,
        )
    }

    /// Point du bord au droit de l'axe à la hauteur `y`, et cap de ce bord.
    fn bord(&self, y: f64, cote: f64) -> ([f64; 2], f64) {
        let (x, cap) = self.axe(y);
        let demi = cote * self.largeur / 2.0;
        ([x + demi * cap.cos(), y + demi * cap.sin()], cap)
    }

    /// Contour du tronc, prolongé jusqu'à `y_bas`.
    pub fn chemin(&self, y_bas: f64) -> String {
        let [[xg0, yg0], [xg1, yg1]] = [self.y_debut, 0.0].map(|y| self.bord(y, -1.0).0);
        let [[xd0, _], [xd1, yd1]] = [self.y_debut, 0.0].map(|y| self.bord(y, 1.0).0);
        let [r_g, r_d] = [1.0, -1.0].map(|s| self.rayon + s * self.sens * self.largeur / 2.0);
        let (aller, retour) = if self.sens > 0.0 { (1, 0) } else { (0, 1) };
        format!(
            "M {xg0:.1},{y_bas:.1} V {yg0:.1} A {r_g:.1},{r_g:.1} 0 0 {aller} {xg1:.1},{yg1:.1} \
             L {xd1:.1},{yd1:.1} A {r_d:.1},{r_d:.1} 0 0 {retour} {xd0:.1},{yg0:.1} V {y_bas:.1} Z"
        )
    }

    /// De l'axe à la pointe d'une branche secondaire partant à la hauteur `y`.
    pub fn longueur_laterale(&self, y: f64) -> f64 {
        (if y >= self.y_debut { 4.80 } else { 4.60 }) * self.hb
    }

    /// Branche secondaire partant de l'axe à la hauteur `y` : (tracés de la flèche et du congé, pointe).
    pub fn laterale(&self, angle: f64, y: f64, cote: f64) -> ([String; 2], [f64; 2]) {
        let b = angle.to_radians();
        let [ux, uy] = [b.sin(), -b.cos()];
        let (x, _) = self.axe(y);
        let (largeur, tete) = (LARGEUR_LATERALE * self.hb, TETE_LATERALE * self.hb);
        let fut = self.longueur_laterale(y) - AVANCE_DE_LA_POINTE * tete;
        let (fleche, pointe) = fleche_de_branche([x, y], [ux, uy], fut, largeur, tete);

        // Congé sous la branche, tangent au bord du tronc et au bord inférieur de la branche.
        let xb = x + cote * largeur / 2.0 * b.cos();
        let yb = y + cote * largeur / 2.0 * b.sin();
        // Intersection du bord du tronc (point, cap) et du bord inférieur de la branche.
        let rencontre = |([px, py], cap): ([f64; 2], f64)| {
            let [vx, vy] = [cap.sin(), -cap.cos()];
            let t = ((px - xb) * vy - (py - yb) * vx) / (ux * vy - uy * vx);
            [xb + t * ux, yb + t * uy]
        };
        let (point, cap) = self.bord(y, cote);
        let tangente = CONGE * self.hb * ((b - cap).abs() / 2.0).tan();
        let depart = self.bord(rencontre((point, cap))[1] + tangente * cap.cos(), cote);
        let [x1, y1] = depart.0;
        let [xc, yc] = rencontre(depart);
        let conge = format!(
            "M {x:.1},{y:.1} L {x1:.1},{y1:.1} Q {xc:.1},{yc:.1} {:.1},{:.1} Z",
            xc + tangente * ux,
            yc + tangente * uy,
        );
        ([fleche, conge], pointe)
    }
}
