// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Mesure en largeur : une droite au sol devant le véhicule, perpendiculaire à la route, vue d'une photo posée.
//!
//! Les décalages sont en mètres le long de la droite, positifs à droite (vue du véhicule qui avance). La droite est
//! suivie dans le plan du sol ; sa direction brute dans une photo (cap absolu et élévation avant correction de
//! l'inclinaison) se calcule avec la pose et le relief de cette photo, et l'inverse retrouve le décalage du point de la
//! droite le plus proche d'une direction brute.
//!
//! Porté de `web-measures` : `py/web_largeur.py` (`_nose_axis_at`, `_nose_range`, `nose_line`) et
//! `docs/calculs/04-largeur-visionneuse.md` (§ 8.8). Conception : `docs/LARGEUR.md`.

use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;

use geo::geodesie::LonLat;

use crate::dessus::incertitude::{ECARTS_TYPES_AFFICHES, erreur_sur_une_photo};
use crate::dessus::pose::PoseDessus;
use crate::dessus::projection::Projection;
use crate::dessus::raccords::camera::Sol;
use crate::dessus::terrain::Grille;
use crate::hauteur::Direction;
use crate::inclinaison::{produit_scalaire, produit_vectoriel, redresser};
use crate::points::{Vecteur, direction};
use crate::repere::{PointLocal, vers_geographique, vers_local};

/// Distance (m) de la droite devant la caméra à son affichage, ramenée dans les butées si besoin : `NOSE_START`,
/// `py/web_largeur.py:17`.
pub const DISTANCE_DE_DEPART: f64 = 5.0;
/// Butée proche (m) de la droite, la même pour tous les véhicules (au-delà des capots visibles) : `NOSE_DISTANCE`,
/// `py/web_largeur.py:16`.
pub const BUTEE_PROCHE: f64 = 4.5;
/// Recouvrement (m) au-delà de la photo suivante, dans la butée lointaine : `NOSE_OVERLAP`, `py/web_largeur.py:18`.
pub const RECOUVREMENT: f64 = 1.0;
/// Portée (m) de la butée lointaine au-delà du nez quand la photo suivante manque (écart de 5 m et recouvrement de
/// 1 m) : `NOSE_FAR_DEFAULT`, `py/web_largeur.py:19`.
pub const PORTEE_SANS_SUIVANTE: f64 = 6.0;
/// La butée lointaine n'est jamais plus près (m) de la caméra : `NOSE_FAR_MIN`, `py/web_largeur.py:20`.
pub const BUTEE_LOINTAINE_MIN: f64 = 11.0;
/// Demi-longueur (m) de la droite, de part et d'autre du droit de la caméra : `NOSE_REACH`, `py/web_largeur.py:15`.
pub const DEMI_LONGUEUR: f64 = 12.0;
/// Rotation maximale (degrés) de la droite de part et d'autre de la perpendiculaire à la route : `NOSE_ROTATION_MAX`,
/// `py/web_largeur.py:23`.
pub const ROTATION_MAX: f64 = 45.0;
/// Écart valable (m) entre une photo et la suivante : de 1 à 20 m, comme pour l'axe de la route (`_nose_axis_at`,
/// `_nose_gap`, `py/web_largeur.py:156` et `:253`).
pub const ECART_A_LA_SUIVANTE_VALABLE: RangeInclusive<f64> = 1.0..=20.0;
/// Écart minimal (m) entre les deux bords d'une largeur : `docs/calculs/04-largeur-visionneuse.md` § 8.8 (« écart
/// minimal de 0,10 m » : les poignées ne se croisent pas). Appliqué par l'appelant.
pub const ECART_MIN_ENTRE_BORDS: f64 = 0.10;
/// Écart de cap maximal (degrés) entre l'axe à la photo et l'axe à la suivante : `_nose_axis_at`, `py/web_largeur.py:179`.
const TOUR_MAX: f64 = 45.0;
/// Pas (m) de l'échantillonnage qui cherche le point de la droite le plus proche d'une direction : choix de Visura
/// (la droite fait 24 m, le minimum de l'angle y est unique à ce pas près).
const PAS_DE_RECHERCHE: f64 = 0.25;
/// Demi-longueur (m) sur laquelle se mesure l'angle d'un pixel de l'image HD : choix de Visura (le pixel fait quelques
/// millimètres, la mesure est faite sur 10 cm).
const PAS_DU_PIXEL: f64 = 0.05;
/// Largeur (m) de l'intervalle au-dessous de laquelle l'affinage s'arrête : le dixième de millimètre, choix de Visura.
const PRECISION_DE_RECHERCHE: f64 = 1e-4;
/// Distance horizontale maximale (m) où un bord est relu au sol : choix de Visura (bout de la droite, 12 m, à la butée
/// lointaine la plus grande, 25,5 m, arrondi au-dessus).
const PORTEE_AU_SOL: f64 = 30.0;

/// Écart (m) à la photo suivante, ou `None` s'il manque ou s'il est hors de 1 à 20 m (position `suivante` en mètres
/// depuis la photo).
pub fn ecart_a_la_suivante(suivante: Option<PointLocal>) -> Option<f64> {
    let suivante = suivante?;
    let ecart = suivante.est.hypot(suivante.nord);
    ECART_A_LA_SUIVANTE_VALABLE
        .contains(&ecart)
        .then_some(ecart)
}

/// Distances (m) permises entre la caméra et le centre de la droite : du nez à la photo suivante plus un recouvrement,
/// jamais moins de [`BUTEE_LOINTAINE_MIN`] (`_nose_range`, `py/web_largeur.py:267`). `ecart_a_la_suivante` vient de
/// [`ecart_a_la_suivante`].
pub fn bornes_de_la_distance(ecart_a_la_suivante: Option<f64>) -> RangeInclusive<f64> {
    let portee = ecart_a_la_suivante.map_or(PORTEE_SANS_SUIVANTE, |ecart| ecart + RECOUVREMENT);
    BUTEE_PROCHE..=BUTEE_LOINTAINE_MIN.max(BUTEE_PROCHE + portee)
}

/// `avance` (m) le long de `cap_droite` (degrés), ramenée pour que la distance à la caméra le long de `axe`
/// (degrés) reste dans `bornes`.
pub fn avance_permise(
    distance: f64,
    cap_droite: f64,
    axe: f64,
    bornes: RangeInclusive<f64>,
    avance: f64,
) -> f64 {
    let (sin, cos) = axe.to_radians().sin_cos();
    let (cap_sin, cap_cos) = cap_droite.to_radians().sin_cos();
    let projection = cap_sin * sin + cap_cos * cos;
    if projection.abs() < 1e-6 {
        return 0.0;
    }
    let cible = (distance + avance * projection).clamp(*bornes.start(), *bornes.end());
    (cible - distance) / projection
}

/// Écart d'angle (degrés) ramené à ]−180, 180].
fn ecart_d_angle(degres: f64) -> f64 {
    180.0 - (180.0 - degres).rem_euclid(360.0)
}

/// Cap de la route (degrés, [0, 360[) à `distance` m devant la photo (`_nose_axis_at`, `py/web_largeur.py:156`).
///
/// Interpolation angulaire entre l'axe à la photo (`axe`) et l'axe à la photo suivante, `axe + t × tour`, avec
/// `t = distance / écart` borné à [0, 1]. Sur un arc de cercle, l'axe à la suivante est le symétrique de l'axe à la photo
/// par rapport à la corde photo → suivante : `tour = 2 × (cap de la corde − axe)`, borné à 45°. Sans suivante valable (voir
/// [`ecart_a_la_suivante`]), le cap de la route est l'axe de la photo.
pub fn cap_de_la_route(axe: f64, suivante: Option<PointLocal>, distance: f64) -> f64 {
    let (Some(suivante), Some(ecart)) = (suivante, ecart_a_la_suivante(suivante)) else {
        return axe.rem_euclid(360.0);
    };
    let corde = suivante.est.atan2(suivante.nord).to_degrees();
    let tour = (2.0 * ecart_d_angle(corde - axe)).clamp(-TOUR_MAX, TOUR_MAX);
    let t = (distance / ecart).clamp(0.0, 1.0);
    (axe + t * tour).rem_euclid(360.0)
}

/// Droite au sol : son centre (décalage 0) et le cap de la route à cet endroit. Elle est perpendiculaire à ce cap, son
/// côté droit (décalages positifs) est à `cap + 90°`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Droite {
    pub centre: LonLat,
    /// Cap (degrés) de la route à la droite : la droite lui est perpendiculaire.
    pub cap: f64,
}

impl Droite {
    /// Droite à `distance` m devant la photo, sur son axe `axe` (degrés) ; son cap est celui de la route à cette
    /// distance ([`cap_de_la_route`]). La distance est ramenée dans [`bornes_de_la_distance`]. `suivante` : position de la
    /// photo suivante en mètres depuis `position`.
    pub fn devant_la_photo(
        position: LonLat,
        axe: f64,
        suivante: Option<PointLocal>,
        distance: f64,
    ) -> Self {
        let bornes = bornes_de_la_distance(ecart_a_la_suivante(suivante));
        let distance = distance.clamp(*bornes.start(), *bornes.end());
        let (sin, cos) = axe.to_radians().sin_cos();
        let devant = PointLocal {
            est: distance * sin,
            nord: distance * cos,
        };
        Self {
            centre: vers_geographique(devant, position),
            cap: cap_de_la_route(axe, suivante, distance),
        }
    }

    /// Point de la droite à `decalage` m du centre, positif à droite : `(x cos cap, −x sin cap)` en (est, nord).
    pub fn point(&self, decalage: f64) -> LonLat {
        let (sin, cos) = self.cap.to_radians().sin_cos();
        let local = PointLocal {
            est: decalage * cos,
            nord: -decalage * sin,
        };
        vers_geographique(local, self.centre)
    }

    /// Droite tournée de `angle` degrés autour de son point à `decalage` m, qui garde sa place et son décalage. L'angle,
    /// borné à ±[`ROTATION_MAX`], est positif dans le sens trigonométrique vu du dessus : le côté droit avance
    /// (`rotation` de `nose_line`, `py/web_largeur.py:285`).
    pub fn tournee(&self, angle: f64, decalage: f64) -> Self {
        let angle = angle.clamp(-ROTATION_MAX, ROTATION_MAX);
        let cap = self.cap - angle;
        // Droite de même cap dont le centre est le pivot : son point à −décalage est le centre de la droite tournée.
        let au_pivot = Self {
            centre: self.point(decalage),
            cap,
        };
        Self {
            centre: au_pivot.point(-decalage),
            cap: cap.rem_euclid(360.0),
        }
    }

    /// Rotation (degrés, ]−180, 180]) de la droite par rapport à la perpendiculaire à la route de cap `cap_de_la_route` :
    /// positive dans le sens de [`Droite::tournee`].
    pub fn rotation(&self, cap_de_la_route: f64) -> f64 {
        ecart_d_angle(cap_de_la_route - self.cap)
    }

    /// Droite tournée autour de son point à `decalage` m pour que sa rotation par rapport à la route de cap
    /// `cap_de_la_route` soit `voulue` degrés, bornée à ±[`ROTATION_MAX`] : [`Droite::tournee`] ne borne que l'angle d'un
    /// appel, pas le cumul des rotations.
    pub fn tournee_a(&self, voulue: f64, cap_de_la_route: f64, decalage: f64) -> Self {
        let voulue = voulue.clamp(-ROTATION_MAX, ROTATION_MAX);
        // Le chemin à parcourir peut atteindre 2 × ROTATION_MAX : deux appels, de moins de ROTATION_MAX chacun.
        let moitie = (voulue - self.rotation(cap_de_la_route)) / 2.0;
        self.tournee(moitie, decalage).tournee(moitie, decalage)
    }

    /// Droite avancée de `x` m le long de son cap (arrière si négatif), sans la tourner.
    pub fn avancee(&self, x: f64) -> Self {
        let (sin, cos) = self.cap.to_radians().sin_cos();
        let local = PointLocal {
            est: x * sin,
            nord: x * cos,
        };
        Self {
            centre: vers_geographique(local, self.centre),
            cap: self.cap,
        }
    }
}

/// Une photo posée, avec le relief autour d'elle.
pub struct PhotoPosee<'a> {
    pose: &'a PoseDessus,
    /// Relief centré sur la photo ; `None` : sol plat sous la caméra.
    relief: Option<&'a Grille>,
    projection: Projection,
}

impl<'a> PhotoPosee<'a> {
    pub fn nouvelle(pose: &'a PoseDessus, relief: Option<&'a Grille>) -> Self {
        Self {
            pose,
            relief,
            projection: Projection::nouvelle(pose.verticale_vraie, pose.cap),
        }
    }

    /// Point de la droite à `decalage` m, en mètres (est, nord) depuis la caméra.
    fn point_local(&self, droite: &Droite, decalage: f64) -> PointLocal {
        vers_local(droite.point(decalage), self.pose.position)
    }

    /// Vecteur (est, nord, haut) de la caméra au sol en `p` : le dénivelé est l'altitude du relief au point moins celle du
    /// sol sous la caméra (`niveau_sol`) ; sans relief ou sans niveau, le sol est plat.
    fn vers_le_sol(&self, p: PointLocal) -> Vecteur {
        let denivele = match (self.relief, self.pose.niveau_sol) {
            (Some(grille), Some(niveau)) => grille.altitude(p.est, p.nord) - niveau,
            _ => 0.0,
        };
        [p.est, p.nord, denivele - self.pose.hauteur]
    }

    /// Direction brute (cap absolu dans [0, 360[, élévation, en degrés ; avant correction de l'inclinaison) du point de la
    /// droite à `decalage` m, vu de la caméra.
    pub fn direction_du_decalage(&self, droite: &Droite, decalage: f64) -> Direction {
        let v = self.vers_le_sol(self.point_local(droite, decalage));
        let vue = self.projection.direction_photo(v);
        let plan = vue[0].hypot(vue[2]);
        Direction {
            cap: (self.pose.cap + vue[0].atan2(vue[2]).to_degrees()).rem_euclid(360.0),
            elevation: vue[1].atan2(plan).to_degrees(),
        }
    }

    /// Angle (radians) entre le rayon `visee` (unitaire) et le point de la droite à `decalage` m. Le sinus et le cosinus
    /// de l'angle viennent des produits vectoriel et scalaire : exact près de 0° comme près de 180°, sans sauter à ±180° des
    /// caps.
    fn angle_au_rayon(&self, droite: &Droite, decalage: f64, visee: Vecteur) -> f64 {
        let v = self.vers_le_sol(self.point_local(droite, decalage));
        let sinus = produit_vectoriel(v, visee);
        produit_scalaire(sinus, sinus)
            .sqrt()
            .atan2(produit_scalaire(v, visee))
    }

    /// Décalage (m, dans ±[`DEMI_LONGUEUR`]) du point de la droite le plus proche, en angle, de la direction brute
    /// `brute` : l'inverse de [`PhotoPosee::direction_du_decalage`] quand la direction touche la droite. Échantillonnage
    /// de la droite, puis affinage autour du meilleur échantillon jusqu'à [`PRECISION_DE_RECHERCHE`].
    pub fn decalage_de_la_direction(&self, droite: &Droite, brute: Direction) -> f64 {
        let (cap, elevation) = redresser(self.pose.verticale_vraie, brute.cap, brute.elevation);
        let visee = direction(cap, elevation);
        let angle = |decalage: f64| self.angle_au_rayon(droite, decalage, visee);
        let pas = (2.0 * DEMI_LONGUEUR / PAS_DE_RECHERCHE).round() as i32;
        let echantillon = |k: i32| -DEMI_LONGUEUR + f64::from(k) * PAS_DE_RECHERCHE;
        let meilleur = (0..=pas)
            .min_by(|&a, &b| angle(echantillon(a)).total_cmp(&angle(echantillon(b))))
            .map_or(0.0, echantillon);
        let (mut bas, mut haut) = (
            (meilleur - PAS_DE_RECHERCHE).max(-DEMI_LONGUEUR),
            (meilleur + PAS_DE_RECHERCHE).min(DEMI_LONGUEUR),
        );
        while haut - bas > PRECISION_DE_RECHERCHE {
            let (a, b) = (bas + (haut - bas) / 3.0, haut - (haut - bas) / 3.0);
            if angle(a) < angle(b) {
                haut = b;
            } else {
                bas = a;
            }
        }
        (bas + haut) / 2.0
    }

    /// Point du sol (m, est et nord depuis la caméra) où le rayon de direction brute `brute` le touche, à
    /// [`PORTEE_AU_SOL`] au plus ; `None` si le rayon ne rejoint pas le sol.
    fn point_au_sol(&self, brute: Direction) -> Option<PointLocal> {
        let (cap, elevation) = redresser(self.pose.verticale_vraie, brute.cap, brute.elevation);
        // Même condition que `vers_le_sol` : relief et niveau connus, sinon sol plat à l'altitude 0
        let (relief, niveau) = match (self.relief, self.pose.niveau_sol) {
            (Some(grille), Some(niveau)) => (Some(grille), niveau),
            _ => (None, 0.0),
        };
        let camera = [0.0, 0.0, niveau + self.pose.hauteur];
        let [est, nord, _] =
            Sol::nouveau(relief).croiser(camera, direction(cap, elevation), PORTEE_AU_SOL)?;
        Some(PointLocal { est, nord })
    }

    /// Décalage (m) sur la droite du bord de route vu dans la direction brute `brute` : le rayon est suivi jusqu'au sol, puis
    /// ramené sur la droite le long de la route, à laquelle le bord est parallèle. Sert à relire un bord gardé par sa place
    /// dans l'image quand la pose change : le point du sol n'est alors plus sur la droite, et le point le plus proche à
    /// l'écran ([`PhotoPosee::decalage_de_la_direction`], lecture du site) ne serait plus sur le même bord. `None` si le
    /// rayon ne rejoint pas le sol à [`PORTEE_AU_SOL`] ou si le bord tombe hors de la droite.
    pub fn decalage_du_bord(&self, droite: &Droite, brute: Direction) -> Option<f64> {
        let sol = self.point_au_sol(brute)?;
        let centre = self.point_local(droite, 0.0);
        let (sin, cos) = droite.cap.to_radians().sin_cos();
        let decalage = (sol.est - centre.est) * cos - (sol.nord - centre.nord) * sin;
        (decalage.abs() <= DEMI_LONGUEUR).then_some(decalage)
    }

    /// Distance (m) dont il faut avancer la droite le long de son cap (arrière si négatif) pour que son point à `decalage`
    /// m soit sur le rayon de direction brute `brute` : le glissement de la droite en profondeur. `None` si le rayon ne
    /// rejoint pas le sol à [`PORTEE_AU_SOL`].
    pub fn avance_vers_la_direction(
        &self,
        droite: &Droite,
        decalage: f64,
        brute: Direction,
    ) -> Option<f64> {
        let sol = self.point_au_sol(brute)?;
        let point = self.point_local(droite, decalage);
        let (sin, cos) = droite.cap.to_radians().sin_cos();
        Some((sol.est - point.est) * sin + (sol.nord - point.nord) * cos)
    }

    /// Longueur (m) qu'un pixel de l'image HD (`largeur_hd` pixels pour 360°) représente le long de la droite au décalage
    /// `decalage` m : le pas d'un cran de molette sur une poignée. Mesurée sur [`PAS_DU_PIXEL`] m de part et d'autre du
    /// décalage, ramené dans la droite.
    pub fn metres_par_pixel_hd(&self, droite: &Droite, decalage: f64, largeur_hd: f64) -> f64 {
        let (a, b) = (
            (decalage - PAS_DU_PIXEL).max(-DEMI_LONGUEUR),
            (decalage + PAS_DU_PIXEL).min(DEMI_LONGUEUR),
        );
        let vecteur = |x: f64| {
            let brute = self.direction_du_decalage(droite, x);
            direction(brute.cap, brute.elevation)
        };
        let (u, v) = (vecteur(a), vecteur(b));
        let sinus = produit_vectoriel(u, v);
        let angle = produit_scalaire(sinus, sinus)
            .sqrt()
            .atan2(produit_scalaire(u, v));
        if !angle.is_finite() || angle <= 1e-12 || largeur_hd <= 0.0 {
            return 0.0;
        }
        (b - a) / angle * std::f64::consts::TAU / largeur_hd
    }

    /// Incertitude affichée (m, deux écarts-types) de la largeur entre les décalages `a` et `b` de la droite, lus dans cette
    /// photo : la formule d'une seule photo de la vue du dessus ([`erreur_sur_une_photo`]), sans sa condition « dans la
    /// vue » puisque la droite va à ±[`DEMI_LONGUEUR`]. `acceleration_laterale` (m/s²) : voir
    /// [`crate::dessus::incertitude::erreur_de_mesure`].
    pub fn incertitude_de_la_largeur(
        &self,
        droite: &Droite,
        a: f64,
        b: f64,
        acceleration_laterale: f64,
    ) -> f64 {
        let (pa, pb) = (self.point_local(droite, a), self.point_local(droite, b));
        ECARTS_TYPES_AFFICHES * erreur_sur_une_photo(pa, pb, self.pose, acceleration_laterale)
    }
}

/// Directions du segment droit entre les points vus en `debut` et en `fin`, de l'un à l'autre en `intervalles` pas : vu de
/// la caméra, un segment suit le grand cercle qui passe par ses deux bouts, où qu'il soit dans l'espace.
pub fn directions_du_segment(
    debut: Direction,
    fin: Direction,
    intervalles: usize,
) -> Vec<Direction> {
    let [a, b] = [debut, fin].map(|d| direction(d.cap, d.elevation));
    (0..=intervalles)
        .map(|i| {
            let t = i as f64 / intervalles.max(1) as f64;
            let v: Vecteur = std::array::from_fn(|k| a[k] + t * (b[k] - a[k]));
            Direction {
                cap: v[0].atan2(v[1]).to_degrees().rem_euclid(360.0),
                elevation: v[2].atan2(v[0].hypot(v[1])).to_degrees(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dessus::cadre::PIXEL;
    use crate::dessus::pose::{
        OrigineHauteur, OrigineInclinaison, OrigineSigmaSol, SigmaInclinaison,
    };
    use crate::inclinaison::verticale_depuis_composantes;

    const HAUTEUR: f64 = 1.93;
    const NIVEAU: f64 = 300.0;

    fn position() -> LonLat {
        LonLat {
            lon: 5.0,
            lat: 47.0,
        }
    }

    /// Pose de cap `cap`, penchée de `avant` (tangage) et `droite` degrés (composantes de la verticale vraie), sans incertitude.
    fn pose(cap: f64, avant: f64, droite: f64) -> PoseDessus {
        PoseDessus {
            position: position(),
            cap,
            hauteur: HAUTEUR,
            origine_hauteur: OrigineHauteur::Profil,
            hauteur_sigma: 0.0,
            verticale_vraie: verticale_depuis_composantes(avant, droite, cap),
            sigma_inclinaison: SigmaInclinaison::egale(0.0),
            origine_inclinaison: OrigineInclinaison::Route,
            sol_plat: None,
            niveau_sol: Some(NIVEAU),
            sigma_sol: 0.0,
            origine_sigma_sol: OrigineSigmaSol::LidarHd,
        }
    }

    /// Relief plan de pente `vers_l_est` et `vers_le_nord` (m/m) passant par `NIVEAU` sous la caméra.
    fn relief_en_pente(vers_l_est: f64, vers_le_nord: f64) -> Grille {
        let cote = 51;
        let altitudes = (0..cote * cote)
            .map(|k| {
                let est = (k % cote) as f64 - 25.0;
                let nord = (k / cote) as f64 - 25.0;
                NIVEAU + vers_l_est * est + vers_le_nord * nord
            })
            .collect();
        Grille::nouvelle(cote, altitudes).unwrap()
    }

    fn droite_devant(axe: f64, distance: f64) -> Droite {
        Droite::devant_la_photo(position(), axe, None, distance)
    }

    fn proche(a: f64, b: f64, tolerance: f64, message: &str) {
        assert!((a - b).abs() <= tolerance, "{message} : {a} contre {b}");
    }

    /// Sur un sol plat, chaque direction du segment est celle d'un point de la droite entre les deux bords, à la précision
    /// de la recherche du décalage près : 0,1 mm, soit 0,002° au plus à cette distance.
    #[test]
    fn le_segment_entre_deux_directions_suit_la_droite_au_sol() {
        let pose = pose(350.0, 2.0, -1.5);
        let photo = PhotoPosee::nouvelle(&pose, None);
        let droite = droite_devant(350.0, 7.0);
        let bouts = [-3.0, 4.0].map(|m| photo.direction_du_decalage(&droite, m));
        let directions = directions_du_segment(bouts[0], bouts[1], 12);
        assert_eq!(directions.len(), 13);
        for d in &directions {
            let decalage = photo.decalage_de_la_direction(&droite, *d);
            assert!(
                (-3.0 - PRECISION_DE_RECHERCHE..=4.0 + PRECISION_DE_RECHERCHE).contains(&decalage),
                "{decalage}"
            );
            let attendue = photo.direction_du_decalage(&droite, decalage);
            proche(d.elevation, attendue.elevation, 2e-3, "élévation");
            let ecart = (d.cap - attendue.cap + 180.0).rem_euclid(360.0) - 180.0;
            proche(ecart, 0.0, 2e-3, "cap");
        }
    }

    #[test]
    fn les_butees_suivent_l_ecart_a_la_suivante() {
        assert_eq!(bornes_de_la_distance(None), 4.5..=11.0);
        // 4,5 + 10 + 1 = 15,5 m
        assert_eq!(bornes_de_la_distance(Some(10.0)), 4.5..=15.5);
        // 4,5 + 3 + 1 = 8,5 m : jamais sous 11 m
        assert_eq!(bornes_de_la_distance(Some(3.0)), 4.5..=11.0);
    }

    #[test]
    fn un_ecart_hors_de_1_a_20_m_n_est_pas_une_suivante() {
        let a = |nord: f64| Some(PointLocal { est: 0.0, nord });
        assert_eq!(ecart_a_la_suivante(a(0.9)), None);
        assert_eq!(ecart_a_la_suivante(a(20.1)), None);
        assert_eq!(ecart_a_la_suivante(a(1.0)), Some(1.0));
        assert_eq!(ecart_a_la_suivante(a(20.0)), Some(20.0));
        assert_eq!(ecart_a_la_suivante(None), None);
        // Hors de 1 à 20 m : l'axe de la photo, sans tour
        let suivante = Some(PointLocal {
            est: 10.0,
            nord: 40.0,
        });
        assert_eq!(cap_de_la_route(20.0, suivante, 5.0), 20.0);
    }

    #[test]
    fn la_distance_est_ramenee_dans_les_butees() {
        let distance = |demandee, suivante| {
            let droite = Droite::devant_la_photo(position(), 0.0, suivante, demandee);
            vers_local(droite.centre, position()).nord
        };
        proche(distance(2.0, None), 4.5, 1e-6, "trop près");
        proche(distance(100.0, None), 11.0, 1e-6, "trop loin");
        proche(distance(DISTANCE_DE_DEPART, None), 5.0, 1e-6, "départ");
        let suivante = Some(PointLocal {
            est: 0.0,
            nord: 10.0,
        });
        proche(distance(100.0, suivante), 15.5, 1e-6, "suivante à 10 m");
    }

    #[test]
    fn en_ligne_droite_et_sol_plat_la_direction_est_la_formule_fermee() {
        let photo_pose = pose(30.0, 0.0, 0.0);
        let photo = PhotoPosee::nouvelle(&photo_pose, None);
        let d = 5.0;
        let droite = droite_devant(30.0, d);
        for x in [-12.0, -5.25, -0.1, 0.0, 1.75, 7.0, 12.0] {
            let brute = photo.direction_du_decalage(&droite, x);
            let cap = 30.0 + x.atan2(d).to_degrees();
            let elevation = -(HAUTEUR.atan2(x.hypot(d))).to_degrees();
            // Le repère local est un plan tangent : écart de l'ordre de 1e-6 m sur 15 m
            proche(
                ecart_d_angle(brute.cap - cap),
                0.0,
                1e-4,
                &format!("cap à {x} m"),
            );
            proche(
                brute.elevation,
                elevation,
                1e-5,
                &format!("élévation à {x} m"),
            );
        }
    }

    #[test]
    fn un_sol_plus_haut_que_la_camera_releve_l_elevation_comme_la_formule_fermee() {
        // Pente de 10 % vers le nord : le point à 5 m devant est 0,5 m au-dessus du sol sous la caméra, vu sous
        // −atan2(H − 0,5, 5) ; le point à 3 m à droite et 5 m devant est aussi 0,5 m plus haut (pente vers le nord seule).
        let relief = relief_en_pente(0.0, 0.1);
        let photo_pose = pose(0.0, 0.0, 0.0);
        let photo = PhotoPosee::nouvelle(&photo_pose, Some(&relief));
        let droite = droite_devant(0.0, 5.0);
        for x in [0.0, 3.0] {
            let brute = photo.direction_du_decalage(&droite, x);
            let attendu = -((HAUTEUR - 0.5).atan2(x.hypot(5.0))).to_degrees();
            proche(
                brute.elevation,
                attendu,
                1e-4,
                &format!("élévation à {x} m"),
            );
        }
    }

    #[test]
    fn la_direction_est_a_droite_pour_un_decalage_positif() {
        let photo_pose = pose(0.0, 0.0, 0.0);
        let photo = PhotoPosee::nouvelle(&photo_pose, None);
        let droite = droite_devant(0.0, 5.0);
        assert!(photo.direction_du_decalage(&droite, 3.0).cap > 0.0);
        assert!(photo.direction_du_decalage(&droite, -3.0).cap > 300.0);
    }

    /// Aller-retour décalage → direction brute → décalage : écart de moins d'un millimètre.
    fn aller_retour(photo: &PhotoPosee, droite: &Droite, decalages: &[f64]) {
        for &x in decalages {
            let brute = photo.direction_du_decalage(droite, x);
            let retour = photo.decalage_de_la_direction(droite, brute);
            proche(retour, x, 1e-3, &format!("décalage {x}"));
        }
    }

    const DECALAGES: [f64; 9] = [-12.0, -7.3, -2.5, -0.01, 0.0, 0.4, 3.9, 8.8, 12.0];

    #[test]
    fn aller_retour_avec_inclinaison_et_caps_autour_de_zero_et_360() {
        for cap in [0.0, 0.5, 359.5, 180.0, 90.0] {
            let photo_pose = pose(cap, 1.2, -2.5);
            let photo = PhotoPosee::nouvelle(&photo_pose, None);
            aller_retour(&photo, &droite_devant(cap, 4.4), &DECALAGES);
        }
    }

    #[test]
    fn aller_retour_sur_un_relief_en_pente() {
        let relief = relief_en_pente(0.05, -0.08);
        for cap in [10.0, 200.0, 355.0] {
            let photo_pose = pose(cap, -0.7, 3.0);
            let photo = PhotoPosee::nouvelle(&photo_pose, Some(&relief));
            aller_retour(&photo, &droite_devant(cap, 6.0), &DECALAGES);
        }
    }

    #[test]
    fn aller_retour_sur_une_droite_tournee() {
        let relief = relief_en_pente(-0.03, 0.06);
        let photo_pose = pose(358.0, 0.8, 1.5);
        let photo = PhotoPosee::nouvelle(&photo_pose, Some(&relief));
        for angle in [-45.0, -20.0, 7.0, 45.0] {
            let droite = droite_devant(358.0, 5.0).tournee(angle, 2.0);
            aller_retour(&photo, &droite, &DECALAGES);
        }
    }

    #[test]
    fn aller_retour_quand_la_droite_passe_derriere_ou_sous_la_camera() {
        let photo_pose = pose(40.0, 1.0, -1.0);
        let photo = PhotoPosee::nouvelle(&photo_pose, None);
        let devant = droite_devant(40.0, 4.5);
        // 10 m en arrière : à 5,5 m derrière la caméra
        aller_retour(&photo, &devant.avancee(-10.0), &DECALAGES);
        // Sous la caméra (sauf le point nadir, dont le cap est indéterminé)
        aller_retour(&photo, &devant.avancee(-4.5), &[-9.0, -2.0, 0.5, 6.0]);
    }

    #[test]
    fn une_direction_loin_de_la_droite_donne_le_point_le_plus_proche_en_angle() {
        let photo_pose = pose(0.0, 0.0, 0.0);
        let photo = PhotoPosee::nouvelle(&photo_pose, None);
        let droite = droite_devant(0.0, 5.0);
        // Cap 40° et horizon : la visée ne touche pas le sol. Le cosinus de l'angle avec le point (x, 5, −H) est
        // (x sin 40° + 5 cos 40°) / √(x² + 25 + H²), maximal en x = sin 40° (25 + H²) / (5 cos 40°).
        let (sin, cos) = 40.0_f64.to_radians().sin_cos();
        let x = photo.decalage_de_la_direction(
            &droite,
            Direction {
                cap: 40.0,
                elevation: 0.0,
            },
        );
        proche(
            x,
            sin * (25.0 + HAUTEUR * HAUTEUR) / (5.0 * cos),
            2e-3,
            "plus proche",
        );
        // Visée hors de la droite, à droite : butée à +12 m
        let x = photo.decalage_de_la_direction(
            &droite,
            Direction {
                cap: 85.0,
                elevation: -10.0,
            },
        );
        proche(x, DEMI_LONGUEUR, 1e-3, "butée");
    }

    #[test]
    fn giratoire_de_20_m_de_rayon_la_route_a_tourne_d_environ_13_degres() {
        let rayon: f64 = 20.0;
        // Photo au nord, sur un anneau qui tourne à droite ; suivante à 6 m d'arc
        let angle = 6.0 / rayon;
        let suivante = PointLocal {
            est: rayon * (1.0 - angle.cos()),
            nord: rayon * angle.sin(),
        };
        let corde = 2.0 * rayon * (angle / 2.0).sin();
        let cap = cap_de_la_route(0.0, Some(suivante), 4.4);
        // Formule : t = 4,4 / corde ; tour = 2 × (angle de la corde = angle / 2) = angle
        let attendu = 4.4 / corde * angle.to_degrees();
        proche(cap, attendu, 1e-9, "interpolation");
        proche(cap, 12.65, 0.01, "valeur recalculée");
        // Cap réel de la route à 4,4 m d'arc : 4,4 / 20 rad = 12,60°
        proche(cap, (4.4 / rayon).to_degrees(), 0.1, "route réelle");
        // Un anneau qui tourne à gauche donne le cap symétrique
        let a_gauche = PointLocal {
            est: -suivante.est,
            ..suivante
        };
        proche(
            cap_de_la_route(0.0, Some(a_gauche), 4.4),
            360.0 - cap,
            1e-9,
            "gauche",
        );
    }

    #[test]
    fn le_tour_est_borne_a_45_degres_et_t_a_1() {
        // Corde à 80° de l'axe : 2 × 80 = 160, borné à 45 ; t = 1 au-delà de l'écart
        let suivante = PointLocal {
            est: 5.0 * 80.0_f64.to_radians().sin(),
            nord: 5.0 * 80.0_f64.to_radians().cos(),
        };
        proche(
            cap_de_la_route(0.0, Some(suivante), 4.5),
            45.0 * 0.9,
            1e-9,
            "t = 0,9",
        );
        proche(
            cap_de_la_route(0.0, Some(suivante), 11.0),
            45.0,
            1e-9,
            "t borné à 1",
        );
    }

    #[test]
    fn la_corde_de_l_autre_cote_de_360_donne_le_plus_court_tour() {
        // Axe 359°, corde à 3° : écart de +4°, tour de 8°
        let suivante = PointLocal {
            est: 5.0 * 3.0_f64.to_radians().sin(),
            nord: 5.0 * 3.0_f64.to_radians().cos(),
        };
        proche(
            cap_de_la_route(359.0, Some(suivante), 5.0),
            359.0 + 8.0 - 360.0,
            1e-9,
            "tour",
        );
    }

    #[test]
    fn la_rotation_positive_avance_le_cote_droit() {
        let droite = droite_devant(0.0, 5.0);
        let tournee = droite.tournee(10.0, 0.0);
        proche(tournee.cap, 350.0, 1e-9, "cap");
        let nord_de = |d: &Droite, x: f64| vers_local(d.point(x), position()).nord;
        let est_de = |d: &Droite, x: f64| vers_local(d.point(x), position()).est;
        // Le côté droit est plus au nord, le côté gauche plus au sud, le centre n'a pas bougé
        assert!(nord_de(&tournee, 5.0) > nord_de(&droite, 0.0) + 0.8);
        assert!(nord_de(&tournee, -5.0) < nord_de(&droite, 0.0) - 0.8);
        proche(
            nord_de(&tournee, 0.0),
            nord_de(&droite, 0.0),
            1e-6,
            "centre",
        );
        // Le côté droit reste à droite (est)
        assert!(est_de(&tournee, 5.0) > est_de(&droite, 0.0) + 4.9);
    }

    #[test]
    fn la_rotation_garde_le_pivot_et_son_decalage_et_est_bornee() {
        let droite = droite_devant(75.0, 5.0);
        let tournee = droite.tournee(25.0, 3.0);
        let (avant, apres) = (
            vers_local(droite.point(3.0), position()),
            vers_local(tournee.point(3.0), position()),
        );
        proche(avant.est, apres.est, 1e-6, "pivot est");
        proche(avant.nord, apres.nord, 1e-6, "pivot nord");
        proche(tournee.cap, 50.0, 1e-9, "cap");
        // Bornée à 45°
        proche(droite.tournee(80.0, 0.0).cap, 30.0, 1e-9, "borne");
        proche(
            droite.tournee(-80.0, 0.0).cap,
            120.0,
            1e-9,
            "borne négative",
        );
    }

    #[test]
    fn la_droite_avance_le_long_de_son_cap() {
        let droite = droite_devant(90.0, 5.0);
        let avancee = droite.avancee(3.0);
        let (avant, apres) = (
            vers_local(droite.centre, position()),
            vers_local(avancee.centre, position()),
        );
        proche(apres.est - avant.est, 3.0, 1e-6, "vers l'est");
        proche(apres.nord - avant.nord, 0.0, 1e-6, "pas vers le nord");
        assert_eq!(avancee.cap, 90.0);
    }

    #[test]
    fn la_droite_tournee_est_vue_dans_la_photo_avec_le_cap_decale() {
        // Droite tournée de +10° sur sol plat : le point à droite est plus loin, donc plus haut dans l'image qu'avant
        let photo_pose = pose(0.0, 0.0, 0.0);
        let photo = PhotoPosee::nouvelle(&photo_pose, None);
        let droite = droite_devant(0.0, 5.0);
        let tournee = droite.tournee(10.0, 0.0);
        let (a, b) = (
            photo.direction_du_decalage(&droite, 6.0),
            photo.direction_du_decalage(&tournee, 6.0),
        );
        assert!(b.elevation > a.elevation && b.cap < a.cap);
    }

    /// Droite à 4,4 m devant une caméra de cap 0 (la butée proche de 4,5 m interdit cette distance : la droite est avancée
    /// en arrière de 0,1 m), distance de l'exemple du document 04 du site.
    fn droite_a_4_4_m() -> Droite {
        droite_devant(0.0, 4.5).avancee(-0.1)
    }

    /// Caméra réellement penchée de `avant` et `droite` degrés (composantes de la verticale vraie), et la même caméra de
    /// niveau, qui lit les directions de la première comme si sa verticale était vraie.
    fn lire_a_la_verticale(avant: f64, droite: f64, decalage: f64) -> (Direction, f64, f64) {
        let (vraie, niveau) = (pose(0.0, avant, droite), pose(0.0, 0.0, 0.0));
        let ligne = droite_a_4_4_m();
        let brute = PhotoPosee::nouvelle(&vraie, None).direction_du_decalage(&ligne, decalage);
        // Lecture sur la droite : point le plus proche en angle (celui du site, `offsetOfDirection`)
        let sur_la_droite =
            PhotoPosee::nouvelle(&niveau, None).decalage_de_la_direction(&ligne, brute);
        // Lecture latérale : où le rayon coupe le sol, à `HAUTEUR` sous la caméra (celle du document 04)
        let v = direction(brute.cap, brute.elevation);
        (brute, sur_la_droite, v[0] * HAUTEUR / -v[2])
    }

    /// Exemple du document 04 du site (§ 8.8) : giratoire, roulis de 3,5° et tangage de +0,5°, d = 4,4 m, H = 1,93 m, bandes
    /// à −2,50 et +5,50 m, lues à la verticale prise de niveau. Le document donne −2,16 et +6,68 m (8,85 m).
    ///
    /// Le signe du roulis qui s'en approche est une composante `droite` de −3,5° de la verticale vraie (roulis de +3,5° au
    /// sens de `PoseDessus::tangage_et_roulis`, penché à droite).
    #[test]
    fn exemple_du_document_04_lecture_laterale_a_la_verticale() {
        let lateral = |droite: f64, x: f64| lire_a_la_verticale(0.5, droite, x).2;
        let (gauche, droit) = (lateral(-3.5, -2.5), lateral(-3.5, 5.5));
        // Valeurs de ce calcul, au millimètre près
        proche(gauche, -2.166, 1e-3, "bord gauche");
        proche(droit, 6.646, 1e-3, "bord droit");
        // Document : −2,16 (écart de 6 mm) ; +6,68 (écart de 3,5 cm, cause non trouvée : un arrondi du roulis à 0,1° n'en
        // explique qu'une partie, 0,4 m par degré au bord droit, il faudrait 3,58°)
        proche(gauche, -2.16, 0.01, "bord gauche du document");
        proche(droit, 6.68, 0.04, "bord droit du document");
        // Le signe contraire est loin du document
        assert!((lateral(3.5, 5.5) - 6.68).abs() > 1.0);
    }

    /// La lecture sur la droite (point le plus proche en angle, comme `offsetOfDirection` du site) diffère de la lecture
    /// latérale : le rayon coupe le sol à 1 m devant ou derrière la droite. Valeurs de ce calcul, contrôlées contre un
    /// balayage de la droite au millimètre.
    #[test]
    fn exemple_du_document_04_lecture_sur_la_droite() {
        let (vraie, niveau) = (pose(0.0, 0.5, -3.5), pose(0.0, 0.0, 0.0));
        let ligne = droite_a_4_4_m();
        let niveau = PhotoPosee::nouvelle(&niveau, None);
        let vraie = PhotoPosee::nouvelle(&vraie, None);
        let lectures = [-2.5, 5.5].map(|x| {
            let brute = vraie.direction_du_decalage(&ligne, x);
            let visee = direction(brute.cap, brute.elevation);
            let balayage = (-12_000..=12_000)
                .map(|k| f64::from(k) / 1000.0)
                .min_by(|&a, &b| {
                    niveau
                        .angle_au_rayon(&ligne, a, visee)
                        .total_cmp(&niveau.angle_au_rayon(&ligne, b, visee))
                })
                .unwrap();
            let lue = niveau.decalage_de_la_direction(&ligne, brute);
            proche(lue, balayage, 1e-3, "balayage");
            lue
        });
        proche(lectures[0], -2.3475, 1e-3, "bord gauche");
        proche(lectures[1], 5.7711, 1e-3, "bord droit");
    }

    /// Photo, pose réduite aux incertitudes de roulis `roulis` (degrés) et droite à 4,5 m.
    fn incertitude_avec_le_roulis(roulis: f64, a: f64, b: f64) -> f64 {
        let mut p = pose(0.0, 0.0, 0.0);
        p.sigma_inclinaison = SigmaInclinaison {
            tangage: 0.0,
            roulis,
        };
        let photo = PhotoPosee::nouvelle(&p, None);
        photo.incertitude_de_la_largeur(&droite_devant(0.0, 4.5), a, b, 0.0)
    }

    #[test]
    fn deux_clics_sans_autre_erreur_donnent_la_precision_des_clics() {
        // Deux écarts-types de deux clics d'un pixel chacun
        let attendu = 2.0 * PIXEL * 2.0_f64.sqrt();
        proche(
            incertitude_avec_le_roulis(0.0, -3.0, 3.0),
            attendu,
            1e-6,
            "clics",
        );
        proche(
            incertitude_avec_le_roulis(0.0, 0.0, 0.0),
            attendu,
            1e-6,
            "largeur nulle",
        );
    }

    #[test]
    fn la_largeur_symetrique_ne_craint_pas_le_roulis_la_largeur_decalee_si() {
        let clics = incertitude_avec_le_roulis(0.0, 0.0, 0.0);
        let en_plus = |roulis, a, b| incertitude_avec_le_roulis(roulis, a, b) - clics;
        // Symétrique : l'effet du roulis (δ (H + s²/H)) est le même aux deux bords, il se compense au premier ordre
        let symetrique = en_plus(2.0, -3.0, 3.0);
        // Reste le second ordre (2,5 cm de largeur pour 2° à ±3 m).
        // Décalée : s² / H diffère (0,76 m pour 2° entre 0,5 et 6,5 m, 2 écarts-types : 1,5 m)
        let decalee = en_plus(2.0, 0.5, 6.5);
        assert!(symetrique < decalee / 10.0, "symétrique : {symetrique}");
        assert!(decalee > 1.0, "décalée : {decalee}");
        assert!(en_plus(1.0, 0.5, 6.5) < decalee && en_plus(1.0, 0.5, 6.5) > 0.5);
    }

    #[test]
    fn l_acceleration_laterale_agrandit_l_incertitude_en_virage() {
        let p = pose(0.0, 0.0, 0.0);
        let photo = PhotoPosee::nouvelle(&p, None);
        let droite = droite_devant(0.0, 4.5);
        let sans = photo.incertitude_de_la_largeur(&droite, 0.5, 6.5, 0.0);
        let avec = photo.incertitude_de_la_largeur(&droite, 0.5, 6.5, 3.0);
        assert!(avec > sans + 0.3, "{sans} contre {avec}");
    }

    /// Un bord pointé avec une pose fausse (de niveau) puis relu avec la pose vraie retrouve sa vraie place, parce qu'il est
    /// parallèle à la route, même si le point pointé n'est plus sur la droite.
    #[test]
    fn un_bord_est_relu_a_sa_vraie_place_quand_la_pose_change() {
        let relief = relief_en_pente(0.02, -0.03);
        let vraie_pose = pose(40.0, 0.5, -3.5);
        let vraie = PhotoPosee::nouvelle(&vraie_pose, Some(&relief));
        let droite = droite_devant(40.0, 5.0).tournee(10.0, 0.0);
        for bord in [-5.25, 1.75] {
            for le_long in [-0.8, 0.0, 1.0] {
                let pointee = vraie.direction_du_decalage(&droite.avancee(le_long), bord);
                let relu = vraie.decalage_du_bord(&droite, pointee).expect("au sol");
                proche(
                    relu,
                    bord,
                    2e-3,
                    &format!("bord à {bord} m, {le_long} m plus loin"),
                );
            }
        }
        let pointee = vraie.direction_du_decalage(&droite.avancee(1.0), -5.25);
        let le_plus_proche = vraie.decalage_de_la_direction(&droite, pointee);
        assert!((le_plus_proche + 5.25).abs() > 0.3, "{le_plus_proche}");
    }

    #[test]
    fn un_rayon_au_dessus_de_l_horizon_ou_hors_de_la_droite_ne_donne_pas_de_bord() {
        let photo_pose = pose(0.0, 0.0, 0.0);
        let photo = PhotoPosee::nouvelle(&photo_pose, None);
        let droite = droite_devant(0.0, 5.0);
        let bord = |cap, elevation| photo.decalage_du_bord(&droite, Direction { cap, elevation });
        assert_eq!(bord(10.0, 5.0), None);
        // Sol à 15 m environ, plein est : au-delà des 12 m de la droite
        assert_eq!(bord(90.0, -7.3), None);
        // 1,93 m de côté sous 45°
        proche(bord(90.0, -45.0).unwrap(), HAUTEUR, 1e-5, "à droite");
    }

    #[test]
    fn la_droite_est_avancee_pour_passer_sous_le_pointeur() {
        let photo_pose = pose(30.0, 0.5, -1.0);
        let relief = relief_en_pente(0.02, -0.03);
        for relief in [None, Some(&relief)] {
            let photo = PhotoPosee::nouvelle(&photo_pose, relief);
            let droite = droite_devant(30.0, 6.0);
            for avance in [-1.5, 0.0, 2.0] {
                let pointee = photo.direction_du_decalage(&droite.avancee(avance), 2.0);
                let trouvee = photo
                    .avance_vers_la_direction(&droite, 2.0, pointee)
                    .expect("au sol");
                proche(trouvee, avance, 2e-3, &format!("avance de {avance} m"));
            }
        }
        // Au-dessus de l'horizon : pas de sol
        let photo = PhotoPosee::nouvelle(&photo_pose, None);
        let ciel = Direction {
            cap: 30.0,
            elevation: 5.0,
        };
        assert_eq!(
            photo.avance_vers_la_direction(&droite_devant(30.0, 6.0), 0.0, ciel),
            None
        );
    }

    #[test]
    fn la_rotation_voulue_est_atteinte_et_son_cumul_est_borne() {
        let droite = droite_devant(75.0, 5.0);
        // Route de cap 75° : la droite perpendiculaire à elle n'est pas tournée.
        proche(droite.rotation(75.0), 0.0, 1e-9, "départ");
        let a = droite.tournee_a(20.0, 75.0, 0.0);
        proche(a.rotation(75.0), 20.0, 1e-9, "20°");
        // Un second appel ne cumule pas : il vise la rotation, pas un angle de plus.
        let b = a.tournee_a(20.0, 75.0, 0.0);
        proche(b.rotation(75.0), 20.0, 1e-9, "toujours 20°");
        // Borne à ±45° d'un côté comme de l'autre, même en passant d'une borne à l'autre (90° de chemin).
        let haute = a.tournee_a(300.0, 75.0, 0.0);
        proche(haute.rotation(75.0), 45.0, 1e-9, "borne haute");
        let basse = haute.tournee_a(-300.0, 75.0, 0.0);
        proche(basse.rotation(75.0), -45.0, 1e-9, "borne basse");
        let retour = basse.tournee_a(0.0, 75.0, 0.0);
        proche(retour.rotation(75.0), 0.0, 1e-9, "retour");
        // Le pivot garde son décalage.
        let pivot = |d: &Droite| vers_local(d.point(2.0), position());
        let tournee = droite.tournee_a(-30.0, 75.0, 2.0);
        proche(pivot(&tournee).est, pivot(&droite).est, 1e-6, "pivot est");
        proche(
            pivot(&tournee).nord,
            pivot(&droite).nord,
            1e-6,
            "pivot nord",
        );
    }

    #[test]
    fn un_pixel_hd_vaut_quelques_millimetres_le_long_de_la_droite() {
        // Sol plat, caméra à H, droite à d : d(angle)/dx = hypot(d, H) / (x² + d² + H²) au décalage x.
        let photo_pose = pose(40.0, 0.0, 0.0);
        let photo = PhotoPosee::nouvelle(&photo_pose, None);
        let droite = droite_devant(40.0, 5.0);
        for x in [-6.0, 0.0, 3.0, 12.0] {
            let attendu_rad_par_m = 5.0_f64.hypot(HAUTEUR) / (x * x + 25.0 + HAUTEUR * HAUTEUR);
            let attendu = std::f64::consts::TAU / 5760.0 / attendu_rad_par_m;
            let trouve = photo.metres_par_pixel_hd(&droite, x, 5760.0);
            proche(trouve, attendu, 5e-3 * attendu, &format!("décalage {x}"));
        }
        // Au bout de la droite, la mesure reste dans la droite.
        assert!(photo.metres_par_pixel_hd(&droite, DEMI_LONGUEUR, 5760.0) > 0.0);
        // Largeur HD nulle ou négative : pas de division par zéro ni de valeur infinie.
        assert_eq!(photo.metres_par_pixel_hd(&droite, 0.0, 0.0), 0.0);
    }

    #[test]
    fn avance_permise_reste_dans_les_bornes_et_ignore_le_cap_perpendiculaire() {
        assert_eq!(avance_permise(5.0, 90.0, 0.0, 4.5..=11.0, 3.0), 0.0);
        proche(
            avance_permise(5.0, 0.0, 0.0, 4.5..=11.0, 10.0),
            6.0,
            1e-12,
            "butée haute",
        );
        proche(
            avance_permise(5.0, 0.0, 0.0, 4.5..=11.0, -3.0),
            -0.5,
            1e-12,
            "butée basse",
        );
        proche(
            avance_permise(5.0, 60.0, 0.0, 4.5..=11.0, 20.0),
            12.0,
            1e-9,
            "projection oblique",
        );
    }
}
