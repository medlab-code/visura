// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Cadre de l'image de la vue du dessus : axe de la route, emprise, taille en pixels, coins sur la carte.
//!
//! L'image est alignée sur la route : son haut est le sens de l'axe, sa droite est la droite de l'axe.
//!
//! Porté de `web-measures` (`src/dessus-terrain.js` : `roadAxis` ; `src/dessus-webgl.js` : `BEST.wide`).

use geo::geodesie::LonLat;

use crate::repere::{PointLocal, vers_geographique, vers_local};

/// Demi-longueur de l'emprise le long de l'axe (m) : `REACH`, `src/dessus.js:23`.
pub const DEMI_LONG: f64 = 15.0;
/// Demi-largeur de l'emprise en travers de l'axe (m) : `BEST.wide`, `src/dessus-webgl.js:13`.
pub const DEMI_LARGE: f64 = 8.0;
/// Demi-largeur avec « Image complète » (m) : `REACH`, comme le long de l'axe.
pub const DEMI_LARGE_COMPLETE: f64 = 15.0;
/// Côté d'un pixel de l'image (m) : 2 048 px pour 30 m, environ 1,5 cm (`SIZE`, `docs/BIRDEYE.md` § 2).
pub const PIXEL: f64 = 30.0 / 2048.0;
/// Côté d'un pixel en « Haute résolution » (m) : 4 096 px pour 30 m, environ 0,7 cm (`docs/BIRDEYE.md` § 2).
pub const PIXEL_FIN: f64 = 30.0 / 4096.0;
/// Distance minimale (m) entre la photo précédente et la suivante pour en tirer l'axe : `roadAxis`.
const DISTANCE_MIN_AXE: f64 = 1.0;
/// Écart (degrés) entre le déplacement et le cap à partir duquel la caméra regarde vers l'arrière du véhicule.
const ECART_VERS_L_ARRIERE: f64 = 135.0;

/// Emprise de l'image sur le sol.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cadre {
    /// Cap de l'axe de la route (degrés), haut de l'image.
    pub axe: f64,
    pub demi_long: f64,
    pub demi_large: f64,
    /// Taille de l'image en pixels.
    pub largeur_px: u32,
    pub hauteur_px: u32,
    /// Coins en longitude et latitude, dans l'ordre : haut-gauche, haut-droite, bas-droite, bas-gauche de l'image.
    pub coins: [LonLat; 4],
}

/// Cap de l'axe de la route : direction de la photo précédente vers la suivante si leurs positions sont connues et
/// distantes d'au moins 1 m, sinon le cap de la photo (`roadAxis`). Degrés, dans [0, 360[.
pub fn axe_de_la_route(
    position: LonLat,
    precedente: Option<LonLat>,
    suivante: Option<LonLat>,
    cap: f64,
) -> f64 {
    if let (Some(avant), Some(apres)) = (precedente, suivante) {
        let a = vers_local(avant, position);
        let b = vers_local(apres, position);
        let (est, nord) = (b.est - a.est, b.nord - a.nord);
        if est.hypot(nord) >= DISTANCE_MIN_AXE {
            return est.atan2(nord).to_degrees().rem_euclid(360.0);
        }
    }
    cap.rem_euclid(360.0)
}

/// Photos voisines [derrière, devant] la vue, de cap `cap` (degrés) : la précédente et la suivante, échangées quand la
/// caméra regarde vers l'arrière du véhicule (Marseille, 2025). Sans cela, gauche et droite seraient inversées.
pub fn voisines_de_la_vue(
    position: LonLat,
    precedente: Option<LonLat>,
    suivante: Option<LonLat>,
    cap: f64,
) -> [Option<LonLat>; 2] {
    let debut = precedente.unwrap_or(position);
    let fin = suivante.unwrap_or(position);
    let deplacement = axe_de_la_route(position, Some(debut), Some(fin), cap);
    let ecart = (deplacement - cap + 180.0).rem_euclid(360.0) - 180.0;
    if ecart.abs() > ECART_VERS_L_ARRIERE {
        [suivante, precedente]
    } else {
        [precedente, suivante]
    }
}

/// Nombre de pixels couvrant `longueur` mètres, arrondi.
fn pixels(longueur: f64, pixel: f64) -> u32 {
    (longueur / pixel).round() as u32
}

/// Cadre centré sur la photo, orienté selon l'axe de la route (`axe`, degrés). `image_complete` : ±15 m dans les deux
/// sens (sans la découpe à ±8 m). `haute_resolution` : pixels de 0,75 cm au lieu de 1,5 cm.
pub fn cadre(position: LonLat, axe: f64, image_complete: bool, haute_resolution: bool) -> Cadre {
    let demi_large = if image_complete {
        DEMI_LARGE_COMPLETE
    } else {
        DEMI_LARGE
    };
    let pixel = if haute_resolution { PIXEL_FIN } else { PIXEL };
    let (sin, cos) = axe.to_radians().sin_cos();
    // le long : (sin, cos) ; à droite : (cos, −sin)
    let coin = |le_long: f64, en_travers: f64| {
        let local = PointLocal {
            est: le_long * sin + en_travers * cos,
            nord: le_long * cos - en_travers * sin,
        };
        vers_geographique(local, position)
    };
    Cadre {
        axe,
        demi_long: DEMI_LONG,
        demi_large,
        largeur_px: pixels(2.0 * demi_large, pixel),
        hauteur_px: pixels(2.0 * DEMI_LONG, pixel),
        coins: [
            coin(DEMI_LONG, -demi_large),
            coin(DEMI_LONG, demi_large),
            coin(-DEMI_LONG, demi_large),
            coin(-DEMI_LONG, -demi_large),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repere::decaler;

    const POSITION: LonLat = LonLat {
        lon: 5.0415,
        lat: 47.3220,
    };

    #[test]
    fn l_axe_va_de_la_precedente_a_la_suivante() {
        let avant = decaler(POSITION, 200.0, 5.0);
        let apres = decaler(POSITION, 20.0, 5.0);
        let axe = axe_de_la_route(POSITION, Some(avant), Some(apres), 123.0);
        assert!((axe - 20.0).abs() < 0.01, "{axe}");
    }

    #[test]
    fn l_axe_retombe_sur_le_cap() {
        // Une seule voisine, aucune, ou voisines à moins de 1 m
        let proche = decaler(POSITION, 10.0, 0.4);
        let autre = decaler(POSITION, 190.0, 0.4);
        let voisine = decaler(POSITION, 90.0, 5.0);
        assert_eq!(axe_de_la_route(POSITION, Some(voisine), None, 370.0), 10.0);
        assert_eq!(axe_de_la_route(POSITION, None, None, 123.0), 123.0);
        assert_eq!(
            axe_de_la_route(POSITION, Some(autre), Some(proche), 77.0),
            77.0
        );
    }

    #[test]
    fn une_camera_tournee_vers_l_arriere_echange_les_voisines() {
        // Marseille, photo 2c080593 : le véhicule va vers 262°, la photo regarde vers 80°
        let avant = decaler(POSITION, 82.0, 5.1);
        let apres = decaler(POSITION, 262.0, 5.1);
        let voisines = |avant, apres, cap| voisines_de_la_vue(POSITION, avant, apres, cap);
        let (a, b) = (Some(avant), Some(apres));
        assert_eq!(voisines(a, b, 80.0), [b, a]);
        assert_eq!(voisines(a, b, 262.0), [a, b]);
        // Caméra de côté : le déplacement reste le repère
        assert_eq!(voisines(a, b, 352.0), [a, b]);
        // Au bout de la séquence, une seule voisine suffit
        assert_eq!(voisines(a, None, 80.0), [None, a]);
        assert_eq!(voisines(None, b, 80.0), [b, None]);
        assert_eq!(voisines(None, None, 80.0), [None, None]);
    }

    #[test]
    fn les_tailles_en_pixels() {
        let normal = cadre(POSITION, 0.0, false, false);
        assert_eq!((normal.largeur_px, normal.hauteur_px), (1092, 2048));
        let complet = cadre(POSITION, 0.0, true, false);
        assert_eq!((complet.largeur_px, complet.hauteur_px), (2048, 2048));
        let fin = cadre(POSITION, 0.0, false, true);
        assert_eq!((fin.largeur_px, fin.hauteur_px), (2185, 4096));
    }

    #[test]
    fn les_coins_suivent_l_axe() {
        // Axe vers le nord : haut-gauche au nord-ouest, haut-droite au nord-est
        let c = cadre(POSITION, 0.0, false, false);
        let local: Vec<PointLocal> = c.coins.iter().map(|p| vers_local(*p, POSITION)).collect();
        let attendu = [(-8.0, 15.0), (8.0, 15.0), (8.0, -15.0), (-8.0, -15.0)];
        for (l, (est, nord)) in local.iter().zip(attendu) {
            assert!(
                (l.est - est).abs() < 1e-6 && (l.nord - nord).abs() < 1e-6,
                "{l:?}"
            );
        }
        // Axe vers l'est : le haut est à l'est, la droite au sud
        let c = cadre(POSITION, 90.0, false, false);
        let haut_droite = vers_local(c.coins[1], POSITION);
        assert!((haut_droite.est - 15.0).abs() < 1e-6 && (haut_droite.nord + 8.0).abs() < 1e-6);
    }
}
