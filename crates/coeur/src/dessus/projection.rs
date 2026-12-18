// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Projection d'un point du sol dans le panorama de la photo.
//!
//! Une matrice 3 × 3 envoie une direction vraie (est, nord, haut) dans le repère de la photo de
//! `crates/appli/src/photo.wgsl` : x à droite, y en haut, z devant le centre de l'image. Elle compose l'inclinaison
//! (la rotation de [`crate::inclinaison::incliner`]) puis le cap. Le shader de la vue reçoit la même matrice
//! ([`Projection::matrice_f32`]) : une seule formule, vérifiée par les tests.
//!
//! Porté de `web-measures` (`src/dessus-terrain.js` : `rotation`, `view`).

use std::f64::consts::{PI, TAU};

use crate::inclinaison::{produit_scalaire, produit_vectoriel};
use crate::points::Vecteur;

/// Tangage (degrés) sous lequel le sol de la vue se trouve : la vue ne lit que le panorama plus bas que −7°, où est le
/// sol à 15 m d'une caméra à 2 m (atan(2 / 15) = 7,6°).
const TANGAGE_DU_SOL: f64 = -7.0;

/// Lignes d'une grille de `lignes` lignes de tuiles (la première est en haut du panorama) qui contiennent du sol : celles
/// dont le bord bas est sous [`TANGAGE_DU_SOL`].
pub fn lignes_de_tuiles_du_sol(lignes: u32) -> std::ops::Range<u32> {
    let premiere = (90.0 - TANGAGE_DU_SOL) / 180.0 * f64::from(lignes);
    premiere.floor() as u32..lignes
}

/// Matrice 3 × 3 (par lignes) : direction vraie (est, nord, haut) vers le repère de la photo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Projection {
    matrice: [[f64; 3]; 3],
}

/// Rotation de [`crate::inclinaison::incliner`] appliquée à un vecteur : rotation de Rodrigues autour de l'axe
/// horizontal `verticale × zénith`, d'angle l'inclinaison, dans le sens qui incline la direction.
fn incliner_vecteur(verticale: Vecteur, v: Vecteur) -> Vecteur {
    let sinus_brut = verticale[0].hypot(verticale[1]);
    if sinus_brut < 1e-12 {
        return v; // caméra de niveau
    }
    let axe = [verticale[1] / sinus_brut, -verticale[0] / sinus_brut, 0.0];
    let (cosinus, sinus) = (verticale[2], -sinus_brut);
    let axe_vectoriel_v = produit_vectoriel(axe, v);
    let axe_scalaire_v = produit_scalaire(axe, v);
    std::array::from_fn(|i| {
        v[i] * cosinus + axe_vectoriel_v[i] * sinus + axe[i] * axe_scalaire_v * (1.0 - cosinus)
    })
}

impl Projection {
    /// Projection d'une caméra de verticale vraie `verticale_vraie` et de cap `cap` (degrés, centre de l'image).
    pub fn nouvelle(verticale_vraie: Vecteur, cap: f64) -> Self {
        let (sin, cos) = cap.to_radians().sin_cos();
        // Cap : x = est cos − nord sin, y = haut, z = est sin + nord cos (le cap d'arrivée est au centre, z).
        let cap_lignes = [[cos, -sin, 0.0], [0.0, 0.0, 1.0], [sin, cos, 0.0]];
        let base: [Vecteur; 3] = std::array::from_fn(|k| {
            incliner_vecteur(verticale_vraie, std::array::from_fn(|i| f64::from(i == k)))
        });
        // matrice = cap × inclinaison ; les colonnes de l'inclinaison sont les images de la base.
        let matrice = std::array::from_fn(|r| {
            std::array::from_fn(|c| (0..3).map(|k| cap_lignes[r][k] * base[c][k]).sum())
        });
        Self { matrice }
    }

    /// Direction (est, nord, haut) vue dans le repère de la photo.
    pub fn direction_photo(&self, v: Vecteur) -> Vecteur {
        std::array::from_fn(|r| produit_scalaire(self.matrice[r], v))
    }

    /// Pixel du panorama, en coordonnées normalisées dans [0, 1] (x vers la droite depuis la gauche de l'image
    /// équirectangulaire, y vers le bas depuis le haut), de la direction vraie `v` (est, nord, haut) depuis la caméra :
    /// comme `couleur_equirectangulaire` de `photo.wgsl`. Le point du sol est `v` = point − caméra.
    pub fn pixel(&self, v: Vecteur) -> (f64, f64) {
        let d = self.direction_photo(v);
        let lacet = d[0].atan2(d[2]);
        let tangage = d[1].atan2(d[0].hypot(d[2]));
        (lacet / TAU + 0.5, 0.5 - tangage / PI)
    }

    /// Direction vraie (est, nord, haut), unitaire, du pixel normalisé (`x`, `y`) du panorama : l'inverse de
    /// [`Projection::pixel`] (la transposée de la matrice, qui est une rotation).
    pub fn direction_vraie(&self, x: f64, y: f64) -> Vecteur {
        let (lacet, tangage) = ((x - 0.5) * TAU, (0.5 - y) * PI);
        let d = [
            tangage.cos() * lacet.sin(),
            tangage.sin(),
            tangage.cos() * lacet.cos(),
        ];
        std::array::from_fn(|c| (0..3).map(|r| self.matrice[r][c] * d[r]).sum())
    }

    /// Matrice pour le shader : trois lignes de quatre flottants (la quatrième colonne, nulle, complète la ligne).
    pub fn matrice_f32(&self) -> [[f32; 4]; 3] {
        std::array::from_fn(|r| {
            let l = self.matrice[r];
            [l[0] as f32, l[1] as f32, l[2] as f32, 0.0]
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inclinaison::{incliner, verticale_depuis_composantes};
    use crate::points::direction;

    /// Direction (cap, élévation) vue de la photo de cap `cap`, dans le repère de la photo (x droite, y haut, z devant).
    fn repere_photo(cap_vu: f64, elevation: f64, cap: f64) -> Vecteur {
        let d = direction(cap_vu - cap, elevation);
        [d[0], d[2], d[1]]
    }

    #[test]
    fn la_projection_rend_la_direction_de_incliner_et_du_cap() {
        for (avant, droite, cap) in [(0.0, 0.0, 0.0), (2.0, -1.5, 70.0), (-3.0, 4.0, 215.0)] {
            let verticale = verticale_depuis_composantes(avant, droite, cap);
            let projection = Projection::nouvelle(verticale, cap);
            for (cap_vrai, elevation) in
                [(10.0, -30.0), (300.0, -5.0), (170.0, 20.0), (70.0, -60.0)]
            {
                let (cap_vu, elevation_vue) = incliner(verticale, cap_vrai, elevation);
                let attendu = repere_photo(cap_vu, elevation_vue, cap);
                let obtenu = projection.direction_photo(direction(cap_vrai, elevation));
                for k in 0..3 {
                    assert!(
                        (obtenu[k] - attendu[k]).abs() < 1e-12,
                        "{avant} {droite} {cap} : {obtenu:?} {attendu:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn les_tuiles_du_sol_sont_la_moitie_basse_sous_moins_7_degres() {
        // 8 lignes de 22,5° : la ligne 4 va de 0° à −22,5°, elle contient du sol
        assert_eq!(lignes_de_tuiles_du_sol(8), 4..8);
        // 4 lignes de 45° : la ligne 2 va de 0° à −45°
        assert_eq!(lignes_de_tuiles_du_sol(4), 2..4);
        // 12 lignes de 15° : la ligne 6 (0° à −15°) contient du sol, la 5 s'arrête à 0°
        assert_eq!(lignes_de_tuiles_du_sol(12), 6..12);
        // 20 lignes de 9° : la ligne 10 va de 0° à −9°, sous −7° ; la ligne 9 s'arrête à 0°
        assert_eq!(lignes_de_tuiles_du_sol(20), 10..20);
        assert_eq!(lignes_de_tuiles_du_sol(1), 0..1);
    }

    #[test]
    fn le_cap_est_au_centre_et_le_nadir_en_bas() {
        let projection = Projection::nouvelle([0.0, 0.0, 1.0], 120.0);
        let (x, y) = projection.pixel(direction(120.0, 0.0));
        assert!((x - 0.5).abs() < 1e-12 && (y - 0.5).abs() < 1e-12);
        let (_, y) = projection.pixel([0.0, 0.0, -1.0]);
        assert!((y - 1.0).abs() < 1e-12);
        // À droite du cap, le pixel est à droite du centre
        let (x, _) = projection.pixel(direction(150.0, 0.0));
        assert!(x > 0.5);
    }

    /// Sol en dévers (scène de `tests/essai-dessus.html` du site) vu d'une caméra penchée : sol → pixel → rayon → sol.
    #[test]
    fn aller_retour_sol_pixel_sol_sur_un_sol_en_devers() {
        let (pente_est, pente_nord) = (0.05, -0.08);
        let hauteur = 2.0;
        let cap = 33.0;
        let verticale = verticale_depuis_composantes(1.2, -2.5, cap);
        let projection = Projection::nouvelle(verticale, cap);
        for (est, nord) in [
            (3.0, 4.0),
            (-7.5, 2.0),
            (10.0, -12.0),
            (-1.0, -3.0),
            (14.0, 14.0),
        ] {
            let altitude = pente_est * est + pente_nord * nord;
            let (x, y) = projection.pixel([est, nord, altitude - hauteur]);
            // Rayon du pixel, ramené en direction vraie (transposée de la matrice)
            let (lacet, tangage) = ((x - 0.5) * TAU, (0.5 - y) * PI);
            let d = [
                tangage.cos() * lacet.sin(),
                tangage.sin(),
                tangage.cos() * lacet.cos(),
            ];
            let rayon: Vecteur =
                std::array::from_fn(|c| (0..3).map(|r| projection.matrice[r][c] * d[r]).sum());
            // Intersection avec le plan z = pente_est × est + pente_nord × nord, la caméra étant à (0, 0, hauteur)
            let t = -hauteur / (rayon[2] - pente_est * rayon[0] - pente_nord * rayon[1]);
            let (e, n, z) = (t * rayon[0], t * rayon[1], hauteur + t * rayon[2]);
            assert!(
                (e - est).abs() < 1e-3 && (n - nord).abs() < 1e-3,
                "{est} {nord} : {e} {n}"
            );
            assert!((z - altitude).abs() < 1e-3);
        }
    }

    #[test]
    fn la_direction_vraie_d_un_pixel_est_l_inverse_de_pixel() {
        let projection =
            Projection::nouvelle(verticale_depuis_composantes(1.0, -2.0, 140.0), 140.0);
        for v in [[3.0, 4.0, -2.0], [-7.0, 1.0, -1.5], [0.5, -9.0, 0.3]] {
            let (x, y) = projection.pixel(v);
            let d = projection.direction_vraie(x, y);
            let norme = produit_scalaire(v, v).sqrt();
            for k in 0..3 {
                assert!((d[k] - v[k] / norme).abs() < 1e-12, "{v:?} {d:?}");
            }
        }
    }

    #[test]
    fn la_matrice_du_shader_est_celle_du_calcul() {
        let verticale = verticale_depuis_composantes(1.0, 2.0, 50.0);
        let projection = Projection::nouvelle(verticale, 50.0);
        let m = projection.matrice_f32();
        for r in 0..3 {
            assert_eq!(m[r][3], 0.0);
            for c in 0..3 {
                assert!((f64::from(m[r][c]) - projection.matrice[r][c]).abs() < 1e-6);
            }
        }
    }
}
