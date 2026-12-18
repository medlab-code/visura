// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Une caméra dont la pose se corrige de six inconnues, le sol qu'elle voit et l'effet de chaque inconnue sur le sol.
//!
//! Repère : mètres (est, nord) depuis la caméra de la photo affichée, altitudes absolues (celles de la grille du
//! terrain). Sans grille (sol plat), le sol est à l'altitude 0 et chaque caméra est à sa hauteur.

use crate::dessus::pose::PoseDessus;
use crate::dessus::projection::Projection;
use crate::dessus::source::PhotoDessus;
use crate::dessus::terrain::Grille;
use crate::inclinaison::{composantes, verticale_depuis_composantes};
use crate::points::Vecteur;

/// Nombre d'inconnues d'une photo.
pub const INCONNUES: usize = 6;
/// Indices des inconnues dans une [`Correction`].
pub const LE_LONG: usize = 0;
pub const A_GAUCHE: usize = 1;
pub const TANGAGE: usize = 2;
pub const LACET: usize = 3;
pub const HAUTEUR: usize = 4;
pub const ROULIS: usize = 5;

/// Correction de la pose d'une photo : déplacement le long de son cap (m), à sa gauche (m), tangage (degrés, positif :
/// avant relevé), lacet (degrés, positif : vers la droite), hauteur (m), roulis (degrés, positif : penché à droite).
/// Tangage et roulis sont ceux de [`PoseDessus::tangage_et_roulis`].
pub type Correction = [f64; INCONNUES];

/// Pas (m ou degrés) de la différence centrée de la jacobienne, par inconnue : choix du banc de l'étude D4 (18/12/2026),
/// assez petits pour la linéarité, assez grands pour des différences sans bruit.
const PAS_JACOBIENNE: Correction = [0.02, 0.02, 0.05, 0.05, 0.01, 0.05];
/// Portée horizontale (m) d'un rayon vers le sol : `max_range=25` de `jac`, banc de l'étude D4.
const PORTEE_RAYON: f64 = 25.0;
/// Itérations de la recherche du croisement : `NEWTON_ITERATIONS`, `tools/ajustement_fenetre.py:102`.
const ITERATIONS: usize = 8;
/// Écart (m) toléré entre le rayon et le sol au croisement : `_intersect`, `tools/ajustement_fenetre.py:197`.
const TOLERANCE: f64 = 2e-3;

/// Le sol : une grille d'altitudes absolues autour de la photo affichée, ou un plan à l'altitude 0.
#[derive(Clone, Copy, Debug)]
pub struct Sol<'a> {
    grille: Option<&'a Grille>,
}

impl<'a> Sol<'a> {
    pub fn nouveau(grille: Option<&'a Grille>) -> Self {
        Self { grille }
    }

    /// Altitude du sol (m) et sa pente (vers l'est, vers le nord).
    pub fn altitude_et_pente(&self, est: f64, nord: f64) -> (f64, f64, f64) {
        match self.grille {
            Some(grille) => grille.altitude_et_pente(est, nord),
            None => (0.0, 0.0, 0.0),
        }
    }

    pub fn altitude(&self, est: f64, nord: f64) -> f64 {
        self.altitude_et_pente(est, nord).0
    }

    /// Point où le rayon d'origine `origine` et de direction `direction` rejoint le sol, à `portee` m au plus en horizontal,
    /// ou `None`. Départ sur le plan horizontal du sol sous l'origine, puis Newton sur la grille (`_intersect`,
    /// `tools/ajustement_fenetre.py:197`).
    pub fn croiser(&self, origine: [f64; 3], direction: Vecteur, portee: f64) -> Option<[f64; 3]> {
        let norme = direction.iter().map(|c| c * c).sum::<f64>().sqrt();
        let d = direction.map(|c| c / norme);
        let horizontale = d[0].hypot(d[1]);
        if d[2] >= -1e-6 {
            return None;
        }
        let t_max = portee / horizontale.max(1e-9) * 1.5;
        let ecart = |t: f64| {
            let (e, n) = (origine[0] + t * d[0], origine[1] + t * d[1]);
            let (z, vers_l_est, vers_le_nord) = self.altitude_et_pente(e, n);
            (
                origine[2] + t * d[2] - z,
                d[2] - (vers_l_est * d[0] + vers_le_nord * d[1]),
            )
        };
        let mut t = (self.altitude(origine[0], origine[1]) - origine[2]) / d[2];
        for _ in 0..ITERATIONS {
            let courant = t.clamp(0.0, t_max);
            let (f, derivee) = ecart(courant);
            if derivee.abs() <= 1e-6 {
                return None;
            }
            t = courant - f / derivee;
        }
        let (f, _) = ecart(t.clamp(0.0, t_max));
        let bon = t.is_finite() && f.abs() < TOLERANCE && t > 0.0 && t * horizontale <= portee;
        bon.then(|| std::array::from_fn(|k| origine[k] + t * d[k]))
    }
}

/// Une photo et sa pose de départ : de quoi construire sa caméra pour toute [`Correction`].
#[derive(Clone, Copy, Debug)]
pub struct Camera<'a> {
    pub photo: PhotoDessus<'a>,
    pub sol: Sol<'a>,
    /// Altitude du sol sous la caméra (m) : `niveau_sol` de la pose si le terrain est connu, sinon 0.
    pub niveau: f64,
    /// Composantes (avant, droite) de la verticale vraie de la pose, en degrés, dans le repère de son cap.
    avant: f64,
    droite: f64,
}

/// Une caméra corrigée : position, pose et projection.
#[derive(Clone, Copy, Debug)]
pub struct Vue {
    /// (est, nord, altitude absolue) de la caméra.
    pub position: [f64; 3],
    pub pose: PoseDessus,
    pub projection: Projection,
}

impl<'a> Camera<'a> {
    pub fn nouvelle(photo: PhotoDessus<'a>, sol: Sol<'a>) -> Self {
        let niveau = match (sol.grille, photo.pose.niveau_sol) {
            (Some(_), Some(niveau)) => niveau,
            _ => 0.0,
        };
        let (avant, droite) = composantes(photo.pose.verticale_vraie, photo.pose.cap);
        Self {
            photo,
            sol,
            niveau,
            avant,
            droite,
        }
    }

    /// Caméra corrigée de `d`. Le tangage et le roulis se comptent dans le repère du véhicule : tourner le cap emporte
    /// l'inclinaison. Le niveau du sol sous la caméra reste celui de la pose de départ ; la hauteur seule compense.
    pub fn vue(&self, d: &Correction) -> Vue {
        let pose = &self.photo.pose;
        let (sin, cos) = pose.cap.to_radians().sin_cos();
        let cap = pose.cap + d[LACET];
        let verticale_vraie =
            verticale_depuis_composantes(self.avant + d[TANGAGE], self.droite - d[ROULIS], cap);
        let hauteur = pose.hauteur + d[HAUTEUR];
        let position = [
            self.photo.position.est + d[LE_LONG] * sin - d[A_GAUCHE] * cos,
            self.photo.position.nord + d[LE_LONG] * cos + d[A_GAUCHE] * sin,
            self.niveau + hauteur,
        ];
        Vue {
            position,
            pose: PoseDessus {
                cap,
                hauteur,
                verticale_vraie,
                ..**pose
            },
            projection: Projection::nouvelle(verticale_vraie, cap),
        }
    }

    /// Point du sol que cette caméra, corrigée de `d`, voit au pixel normalisé `pixel`.
    fn sol_au_pixel(&self, d: &Correction, pixel: (f64, f64)) -> Option<[f64; 3]> {
        let vue = self.vue(d);
        let direction = vue.projection.direction_vraie(pixel.0, pixel.1);
        self.sol.croiser(vue.position, direction, PORTEE_RAYON)
    }

    /// Déplacement au sol (est, nord) du contenu de l'image dessiné au point `point` pour une unité de chaque inconnue,
    /// autour de la correction `d` : le contenu d'un pixel est fixe, la caméra change, le point du sol qu'il montre bouge.
    /// Différences centrées ; zéro quand un rayon manque le sol.
    pub fn jacobienne(&self, d: &Correction, point: [f64; 3]) -> [[f64; 2]; INCONNUES] {
        let vue = self.vue(d);
        let pixel = vue
            .projection
            .pixel(std::array::from_fn(|k| point[k] - vue.position[k]));
        std::array::from_fn(|k| {
            let pas = PAS_JACOBIENNE[k];
            let (mut plus, mut moins) = (*d, *d);
            plus[k] += pas;
            moins[k] -= pas;
            match (
                self.sol_au_pixel(&plus, pixel),
                self.sol_au_pixel(&moins, pixel),
            ) {
                (Some(p), Some(m)) => [(p[0] - m[0]) / (2.0 * pas), (p[1] - m[1]) / (2.0 * pas)],
                _ => [0.0; 2],
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dessus::contour::Contour;
    use crate::dessus::scenes::une_pose;
    use crate::repere::PointLocal;

    const H_CAMERA: f64 = 2.0;

    /// Caméra de cap `cap` en (`est`, `nord`) sur un sol plat (altitude 0).
    /// (Pose et contour gardés pour toute la durée de l'essai : `Box::leak`, sans conséquence dans un test.)
    fn sur_sol_plat(est: f64, nord: f64, cap: f64, pose: &PoseDessus) -> Camera<'static> {
        let pose: &'static PoseDessus = Box::leak(Box::new(PoseDessus {
            hauteur: H_CAMERA,
            cap,
            niveau_sol: None,
            ..*pose
        }));
        let contour: &'static Contour = Box::leak(Box::new(Contour::Ellipse));
        let photo = PhotoDessus::nouvelle(PointLocal { est, nord }, pose, contour);
        Camera::nouvelle(photo, Sol::nouveau(None))
    }

    fn a_plat(cap: f64) -> Camera<'static> {
        sur_sol_plat(0.0, 0.0, cap, &une_pose(H_CAMERA, cap, 0.0, 0.0))
    }

    #[test]
    fn chaque_inconnue_a_le_sens_annonce() {
        // Cap de 30° (ni sur un axe ni son opposé) : devant = (sin 30°, cos 30°), à gauche = (−cos 30°, sin 30°)
        let camera = sur_sol_plat(1.0, 2.0, 30.0, &une_pose(H_CAMERA, 30.0, 0.5, -0.3));
        let (tangage0, roulis0) = camera.vue(&[0.0; 6]).pose.tangage_et_roulis();
        let sens = |inconnue: usize, valeur: f64| {
            let mut d = [0.0; 6];
            d[inconnue] = valeur;
            camera.vue(&d)
        };
        let (s, c) = (0.5, 3.0_f64.sqrt() / 2.0);
        let le_long = sens(LE_LONG, 1.0).position;
        assert!((le_long[0] - 1.0 - s).abs() < 1e-12 && (le_long[1] - 2.0 - c).abs() < 1e-12);
        let a_gauche = sens(A_GAUCHE, 1.0).position;
        assert!((a_gauche[0] - 1.0 + c).abs() < 1e-12 && (a_gauche[1] - 2.0 - s).abs() < 1e-12);
        // Hauteur vers le haut ; lacet vers la droite (le cap augmente)
        assert!((sens(HAUTEUR, 0.1).position[2] - 2.1).abs() < 1e-12);
        assert!((sens(LACET, 2.0).pose.cap - 32.0).abs() < 1e-12);
        // Tangage positif : avant relevé ; roulis positif : penché à droite
        let (tangage, roulis) = sens(TANGAGE, 1.0).pose.tangage_et_roulis();
        assert!((tangage - tangage0 - 1.0).abs() < 1e-9 && (roulis - roulis0).abs() < 1e-9);
        let (tangage, roulis) = sens(ROULIS, 1.0).pose.tangage_et_roulis();
        assert!((tangage - tangage0).abs() < 1e-9 && (roulis - roulis0 - 1.0).abs() < 1e-9);
    }

    #[test]
    fn le_lacet_emporte_l_inclinaison_du_vehicule() {
        // L'inclinaison est comptée dans le repère du véhicule : (tangage, roulis) ne bougent pas quand le cap tourne
        let camera = a_plat(30.0);
        let camera = Camera {
            avant: 1.2,
            droite: -0.7,
            ..camera
        };
        let (tangage, roulis) = camera
            .vue(&[0.0, 0.0, 0.0, 15.0, 0.0, 0.0])
            .pose
            .tangage_et_roulis();
        assert!((tangage - 1.2).abs() < 1e-9 && (roulis - 0.7).abs() < 1e-9);
    }

    #[test]
    fn le_croisement_avec_un_sol_incline_est_exact() {
        // Sol z = 0,1 est ; rayon d'origine (0, 0, 2) vers l'est et le bas : 2 − t s = 0,1 t c
        let grille = Grille::nouvelle(
            31,
            (0..31 * 31)
                .map(|k| 0.1 * ((k % 31) as f64 - 15.0))
                .collect(),
        )
        .unwrap();
        let sol = Sol::nouveau(Some(&grille));
        let (s, c) = (0.5_f64.sin(), 0.5_f64.cos());
        let point = sol.croiser([0.0, 0.0, 2.0], [c, 0.0, -s], 25.0).unwrap();
        let t = 2.0 / (s + 0.1 * c);
        assert!((point[0] - t * c).abs() < 1e-6 && (point[2] - 0.1 * point[0]).abs() < 1e-6);
        // Un rayon qui monte ou qui part trop loin ne croise rien
        assert!(sol.croiser([0.0, 0.0, 2.0], [c, 0.0, s], 25.0).is_none());
        assert!(
            sol.croiser([0.0, 0.0, 2.0], [1.0, 0.0, -0.01], 25.0)
                .is_none()
        );
    }

    /// Jacobienne sur sol plat comparée aux formules du site (petits angles, sol plan, `row` de `alignJoin`,
    /// `src/dessus-cv.js:944`) : pour un point à `u` devant et `v` à droite de la caméra de hauteur `H`.
    #[test]
    fn la_jacobienne_suit_les_formules_du_site_sur_sol_plat() {
        let cap = 0.0_f64; // devant = nord, à droite = est
        let camera = a_plat(cap);
        let (u, v, h) = (7.0, 2.5, H_CAMERA);
        let j = camera.jacobienne(&[0.0; 6], [v, u, 0.0]);
        let rad = std::f64::consts::PI / 180.0;
        // (est, nord) = (à droite, devant). Le long : le contenu suit la caméra ; à gauche : idem vers l'ouest
        assert!((j[LE_LONG][1] - 1.0).abs() < 1e-3 && j[LE_LONG][0].abs() < 1e-3);
        assert!((j[A_GAUCHE][0] + 1.0).abs() < 1e-3 && j[A_GAUCHE][1].abs() < 1e-3);
        // Hauteur : le point s'écarte de la caméra en proportion, (u, v) / H
        assert!((j[HAUTEUR][1] - u / h).abs() < 2e-3 && (j[HAUTEUR][0] - v / h).abs() < 2e-3);
        // Tangage (degrés) : formules du site, en radians, en (devant, droite) = (nord, est)
        let (devant, droite) = ((h * h + u * u) / h * rad, u * v / h * rad);
        assert!(
            (j[TANGAGE][1] - devant).abs() < 3e-3 * devant,
            "{:?}",
            j[TANGAGE]
        );
        assert!((j[TANGAGE][0] - droite).abs() < 3e-3 * devant);
        // Lacet (degrés) : le cap tourne vers la droite, le point montré tourne avec lui autour de la caméra : le vecteur
        // (est, nord) = (v, u) devient (u, −v) pour un radian
        assert!((j[LACET][0] - u * rad).abs() < 3e-3 && (j[LACET][1] + v * rad).abs() < 3e-3);
        // Roulis (degrés) : en (devant, droite), (u v / H, (H² + v²) / H) ; signe contraire (penché à droite)
        let (devant, droite) = (u * v / h * rad, (h * h + v * v) / h * rad);
        assert!(
            (j[ROULIS][1] + devant).abs() < 3e-3 * droite,
            "{:?}",
            j[ROULIS]
        );
        assert!((j[ROULIS][0] + droite).abs() < 3e-3 * droite);
    }

    #[test]
    fn la_jacobienne_suit_une_difference_directe_sur_un_relief() {
        // Sol en dévers et bosse : même effet qu'une différence sur une grande variation de l'inconnue
        let altitudes = (0..31 * 31)
            .map(|k| {
                let (e, n) = ((k % 31) as f64 - 15.0, (k / 31) as f64 - 15.0);
                0.04 * e - 0.03 * n + 0.15 * (0.4 * e).sin() * (0.3 * n).cos()
            })
            .collect();
        let grille = Grille::nouvelle(31, altitudes).unwrap();
        let pose = PoseDessus {
            niveau_sol: Some(grille.altitude(0.0, 0.0)),
            ..une_pose(H_CAMERA, 40.0, 0.4, -0.6)
        };
        let contour = Contour::Ellipse;
        let photo = PhotoDessus::nouvelle(
            PointLocal {
                est: 1.0,
                nord: -2.0,
            },
            &pose,
            &contour,
        );
        let camera = Camera::nouvelle(photo, Sol::nouveau(Some(&grille)));
        let d = [0.1, -0.05, 0.2, 0.3, 0.02, -0.1];
        let point = {
            let vue = camera.vue(&d);
            let direction = vue.projection.direction_vraie(0.55, 0.8);
            camera.sol.croiser(vue.position, direction, 25.0).unwrap()
        };
        let j = camera.jacobienne(&d, point);
        let pixel = camera.vue(&d).projection.pixel(std::array::from_fn(|k| {
            point[k] - camera.vue(&d).position[k]
        }));
        for (k, pas) in [
            (LE_LONG, 0.1),
            (A_GAUCHE, 0.1),
            (TANGAGE, 0.2),
            (LACET, 0.2),
            (HAUTEUR, 0.04),
            (ROULIS, 0.2),
        ] {
            let (mut plus, mut moins) = (d, d);
            plus[k] += pas;
            moins[k] -= pas;
            let p = camera.sol_au_pixel(&plus, pixel).unwrap();
            let m = camera.sol_au_pixel(&moins, pixel).unwrap();
            for axe in 0..2 {
                let direct = (p[axe] - m[axe]) / (2.0 * pas);
                assert!(
                    (j[k][axe] - direct).abs() < 0.03 * direct.abs().max(0.2),
                    "inconnue {k} axe {axe} : {} contre {direct}",
                    j[k][axe]
                );
            }
        }
    }
}
