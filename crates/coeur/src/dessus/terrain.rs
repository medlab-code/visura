// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Terrain de la vue du dessus : grille d'altitudes du LiDAR HD autour de la photo, lissage, plan de la route sous le
//! véhicule.
//!
//! La grille est carrée, alignée est-nord, centrée sur la photo, au pas de [`PAS`]. Ses points se rangent par ligne,
//! du sud au nord, et chaque ligne de l'ouest à l'est : le point `(i, j)` (i vers l'est, j vers le nord) est à
//! l'indice `j × côté + i`. Les altitudes sont **absolues** (IGN69), partout : écart voulu avec le site, qui les prend
//! relatives au centre de la grille (`docs/VUE-DU-DESSUS.md` § 3.3).
//!
//! Porté de `web-measures` (`src/dessus-terrain.js` : `terrainAt`, `groundSlopes`, `groundLevel`, `smoothTerrain`), sauf ce qui borde la route (falaise, mur, fossé), écarté du lissage et
//! du plan.

use geo::geodesie::LonLat;

use crate::dessus::raccords::outils::resoudre;
use crate::repere::{PointLocal, vers_geographique};

/// Pas de la grille (m) : `STEP`, `src/dessus-terrain.js`.
pub const PAS: f64 = 1.0;
/// Côté de la grille lue : ±25 m au pas de 1 m (`fetchGrid`, `docs/BIRDEYE.md` § 2).
pub const COTE_LECTURE: usize = 51;
/// Côté de la grille de la vue : ±15 m (`REACH`, `src/dessus.js:23`).
pub const COTE_VUE: usize = 31;
/// Lissage le long du cap (m, écart-type de la gaussienne) : `TERRAIN_SMOOTH`, `src/dessus-terrain.js`.
pub const LISSAGE_LONG: f64 = 2.0;
/// Lissage en travers pour le maillage (m) : `TERRAIN_SMOOTH_ACROSS`, `src/dessus-terrain.js` (bombement et caniveaux
/// gardés).
pub const LISSAGE_TRAVERS_MAILLAGE: f64 = 0.5;
/// Demi-longueur du plan sous le véhicule (m) : `groundSlopes`, `src/dessus-terrain.js`.
const DEMI_LONG_PLAN: f64 = 2.5;
/// Demi-largeur du plan sous le véhicule (m) : choix de Visura (1,5 m au site), étude du 23/12/2026 contre le nuage
/// LiDAR HD et sur les calages (`docs/VUE-DU-DESSUS.md` § 3.3).
const DEMI_LARGE_PLAN: f64 = 1.25;
/// Pas des points du plan sous le véhicule (m) : `groundSlopes`.
const PAS_PLAN: f64 = 0.5;
/// Écart d'altitude (m) à partir duquel un point voisin n'est plus de la route mais de ce qui la borde (falaise, mur,
/// fossé) : choix de Visura, essais du 23/12/2026 à Orches et sur la D30 (`docs/VUE-DU-DESSUS.md` § 3.3).
const MARCHE: f64 = 0.3;
/// Ce que le lissage tolère en plus par mètre de distance (m/m), pour suivre un changement de pente : même choix.
const MARCHE_PAR_METRE: f64 = 0.15;
/// Écart (m) au plan sous le véhicule au-delà duquel un point ne compte plus, à chaque passe de l'ajustement : large tant
/// que la pente n'est pas connue, puis serré (accotement, bordure, talus). Même étude que [`DEMI_LARGE_PLAN`].
const LIMITES_PLAN: [f64; 6] = [0.6, 0.3, 0.05, 0.05, 0.05, 0.05];
/// Poids de la gaussienne sous lequel un point du noyau est ignoré : `smoothTerrain`.
const POIDS_MIN: f64 = 1e-4;

/// Points à lire pour la grille de [`COTE_LECTURE`] points de côté, dans l'ordre de rangement de la grille (du sud au
/// nord, de l'ouest à l'est), centrée sur `centre`.
pub fn points_de_lecture(centre: LonLat) -> Vec<LonLat> {
    let demi = (COTE_LECTURE - 1) as f64 / 2.0;
    (0..COTE_LECTURE)
        .flat_map(|j| (0..COTE_LECTURE).map(move |i| (i, j)))
        .map(|(i, j)| {
            let local = PointLocal {
                est: (i as f64 - demi) * PAS,
                nord: (j as f64 - demi) * PAS,
            };
            vers_geographique(local, centre)
        })
        .collect()
}

/// Sommets du sol plat (m depuis la photo, altitude nulle) : les quatre coins de la vue, dans le même repère que
/// [`Grille::sommets`].
pub const SOMMETS_SOL_PLAT: [[f32; 3]; 4] = [
    [-15.0, -15.0, 0.0],
    [15.0, -15.0, 0.0],
    [-15.0, 15.0, 0.0],
    [15.0, 15.0, 0.0],
];

/// Plan de la route sous le véhicule, ajusté sur le terrain lu.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlanRoute {
    /// Montée devant le véhicule (m/m).
    pub pente: f64,
    /// Montée vers la droite du véhicule (m/m).
    pub devers: f64,
    /// Altitude du plan sous la caméra (m, absolue) : la caméra est à ce niveau plus sa hauteur.
    pub niveau: f64,
}

/// Grille carrée d'altitudes (m), de côté impair, centrée sur la photo.
#[derive(Clone, Debug, PartialEq)]
pub struct Grille {
    cote: usize,
    altitudes: Vec<f64>,
}

impl Grille {
    /// `None` si le côté est pair, plus petit que 3 (il faut une maille) ou ne correspond pas au nombre d'altitudes.
    pub fn nouvelle(cote: usize, altitudes: Vec<f64>) -> Option<Self> {
        (cote >= 3 && cote % 2 == 1 && altitudes.len() == cote * cote)
            .then_some(Self { cote, altitudes })
    }

    /// Grille lue au LiDAR HD, dans l'ordre de [`points_de_lecture`] : `None` s'il manque un point (ou si leur nombre
    /// est faux), car la vue alors suppose le sol plat.
    pub fn depuis_lecture(altitudes: &[Option<f64>]) -> Option<Self> {
        let toutes = altitudes.iter().copied().collect::<Option<Vec<f64>>>()?;
        Self::nouvelle(COTE_LECTURE, toutes)
    }

    pub fn cote(&self) -> usize {
        self.cote
    }

    pub fn altitudes(&self) -> &[f64] {
        &self.altitudes
    }

    /// Sous-grille centrale de `cote` points de côté (impair, au plus celui de la grille).
    pub fn centrale(&self, cote: usize) -> Self {
        let decalage = (self.cote - cote) / 2;
        let altitudes = (0..cote)
            .flat_map(|j| (0..cote).map(move |i| (i, j)))
            .map(|(i, j)| self.altitudes[(j + decalage) * self.cote + i + decalage])
            .collect();
        Self { cote, altitudes }
    }

    /// Sommets du maillage pour la carte graphique, dans l'ordre de rangement de la grille : (est, nord, altitude moins
    /// `reference`), en mètres depuis le centre. Soustraire une référence garde la précision des flottants à 32 bits.
    pub fn sommets(&self, reference: f64) -> Vec<[f32; 3]> {
        let demi = (self.cote - 1) as f64 / 2.0;
        self.altitudes
            .iter()
            .enumerate()
            .map(|(k, z)| {
                let est = ((k % self.cote) as f64 - demi) * PAS;
                let nord = ((k / self.cote) as f64 - demi) * PAS;
                [est as f32, nord as f32, (z - reference) as f32]
            })
            .collect()
    }

    /// Interpolation bilinéaire : les quatre sommets de la maille et les fractions (u, v).
    fn maille(&self, est: f64, nord: f64) -> (f64, f64, f64, f64, f64, f64) {
        let n = self.cote;
        let borne = (n - 1) as f64 - 0.001;
        let demi = (n - 1) as f64 * PAS / 2.0;
        let x = ((est + demi) / PAS).clamp(0.0, borne);
        let y = ((nord + demi) / PAS).clamp(0.0, borne);
        let (i, j) = (x.floor() as usize, y.floor() as usize);
        let (u, v) = (x - i as f64, y - j as f64);
        let z = |a: usize, b: usize| self.altitudes[b * n + a];
        (z(i, j), z(i + 1, j), z(i, j + 1), z(i + 1, j + 1), u, v)
    }

    /// Altitude (m) au point (`est`, `nord`) en mètres depuis le centre, par interpolation bilinéaire ; bornée au
    /// bord de la grille (`terrainAt`).
    pub fn altitude(&self, est: f64, nord: f64) -> f64 {
        let (z00, z10, z01, z11, u, v) = self.maille(est, nord);
        (z00 * (1.0 - u) + z10 * u) * (1.0 - v) + (z01 * (1.0 - u) + z11 * u) * v
    }

    /// Altitude (m) et pente (m/m vers l'est, m/m vers le nord) de la maille qui contient le point : la pente de
    /// l'interpolation bilinéaire, utile à la recherche d'un croisement avec un rayon.
    pub fn altitude_et_pente(&self, est: f64, nord: f64) -> (f64, f64, f64) {
        let (z00, z10, z01, z11, u, v) = self.maille(est, nord);
        let altitude = (z00 * (1.0 - u) + z10 * u) * (1.0 - v) + (z01 * (1.0 - u) + z11 * u) * v;
        let vers_l_est = ((z10 - z00) * (1.0 - v) + (z11 - z01) * v) / PAS;
        let vers_le_nord = ((z01 - z00) * (1.0 - u) + (z11 - z10) * u) / PAS;
        (altitude, vers_l_est, vers_le_nord)
    }

    /// Grille lissée : le plan de la route sous la caméra est gardé tel quel, seuls les écarts à ce plan sont lissés (pas
    /// de biais au bord de la grille), par une gaussienne allongée dans le sens du cap (`cap`, degrés) : `long` le long,
    /// `travers` en travers (m). `smoothTerrain`.
    ///
    /// Écarts voulus avec le site : son plan moyen de toute la grille penche avec une falaise, et sa gaussienne mélange la
    /// route et le mur qui la borde. Ici, un point voisin compte d'autant moins que son altitude s'écarte de celle du point
    /// lissé, et plus du tout au-delà de [`MARCHE`] plus [`MARCHE_PAR_METRE`] par mètre de distance.
    pub fn lisser(&self, cap: f64, long: f64, travers: f64) -> Self {
        let n = self.cote as isize;
        let demi = (self.cote - 1) as f64 / 2.0;
        let (sin, cos) = cap.to_radians().sin_cos();
        let route = self.plan_sous_le_vehicule(cap);
        let plan = |k: usize| {
            let est = ((k % self.cote) as f64 - demi) * PAS;
            let nord = ((k / self.cote) as f64 - demi) * PAS;
            route.altitude(est * sin + nord * cos, est * cos - nord * sin)
        };
        let ecarts: Vec<f64> = self
            .altitudes
            .iter()
            .enumerate()
            .map(|(k, z)| z - plan(k))
            .collect();
        let noyau = noyau_gaussien(cap, long, travers);
        let altitudes = (0..self.altitudes.len())
            .map(|k| {
                let (i, j) = ((k % self.cote) as isize, (k / self.cote) as isize);
                let (mut somme, mut poids) = (0.0, 0.0);
                for &(di, dj, w) in &noyau {
                    let (ii, jj) = (i + di, j + dj);
                    if ii >= 0 && jj >= 0 && ii < n && jj < n {
                        let ecart = ecarts[(jj * n + ii) as usize];
                        let distance = (di as f64).hypot(dj as f64) * PAS;
                        let limite = MARCHE + MARCHE_PAR_METRE * distance;
                        let w = w * poids_selon_l_ecart(ecart - ecarts[k], limite);
                        somme += ecart * w;
                        poids += w;
                    }
                }
                somme / poids + plan(k)
            })
            .collect();
        Self {
            cote: self.cote,
            altitudes,
        }
    }

    /// Plan de la route sous la caméra (au centre de la grille), orienté selon le cap (`cap`, degrés) : ajusté sur
    /// ±2,5 m en long et ±1,25 m en travers, au pas de 0,5 m, soit 11 × 6 points (`groundSlopes`, `groundLevel`). À appeler
    /// sur la grille lue, sans lissage : le lissage en travers mélange la chaussée et ce qui la borde.
    pub fn plan_sous_le_vehicule(&self, cap: f64) -> PlanRoute {
        self.plan_sous_le_vehicule_en(0.0, 0.0, cap)
    }

    /// Plan de la route sous un véhicule de cap `cap` (degrés) situé à (`est`, `nord`) mètres du centre de la grille :
    /// même ajustement que [`Grille::plan_sous_le_vehicule`]. Hors de la grille, l'altitude du bord est prise.
    ///
    /// Un point loin du plan (falaise, mur, fossé, accotement) n'est pas de la route : il ne compte pas. L'ajustement part
    /// du plan horizontal sous le véhicule et se resserre selon [`LIMITES_PLAN`].
    pub fn plan_sous_le_vehicule_en(&self, est: f64, nord: f64, cap: f64) -> PlanRoute {
        let (sin, cos) = cap.to_radians().sin_cos();
        // a vers l'avant (sin, cos), s vers la droite (cos, −sin)
        let points: Vec<[f64; 3]> = pas_du_plan(DEMI_LONG_PLAN)
            .flat_map(|a| pas_du_plan(DEMI_LARGE_PLAN).map(move |s| (a, s)))
            .map(|(a, s)| {
                let z = self.altitude(est + a * sin + s * cos, nord + a * cos - s * sin);
                [a, s, z]
            })
            .collect();
        let mut plan = PlanRoute {
            pente: 0.0,
            devers: 0.0,
            niveau: self.altitude(est, nord),
        };
        for limite in LIMITES_PLAN {
            let Some(ajuste) = plan.ajuster(&points, limite) else {
                break;
            };
            plan = ajuste;
        }
        plan
    }
}

impl PlanRoute {
    /// Altitude du plan (m) à `avant` mètres devant le véhicule et `droite` mètres à sa droite.
    fn altitude(&self, avant: f64, droite: f64) -> f64 {
        self.niveau + self.pente * avant + self.devers * droite
    }

    /// Plan des moindres carrés sur les `points` (avant, droite, altitude), chacun pesé selon son écart au plan présent
    /// (nul au-delà de `limite`). `None` si les points gardés ne définissent pas un plan.
    fn ajuster(&self, points: &[[f64; 3]], limite: f64) -> Option<Self> {
        let (mut a, mut b) = (vec![0.0; 9], vec![0.0; 3]);
        for &[avant, droite, z] in points {
            let poids = poids_selon_l_ecart(z - self.altitude(avant, droite), limite);
            let ligne = [1.0, avant, droite];
            for i in 0..3 {
                for j in 0..3 {
                    a[i * 3 + j] += poids * ligne[i] * ligne[j];
                }
                // Altitudes relatives : elles gardent leur précision
                b[i] += poids * ligne[i] * (z - self.niveau);
            }
        }
        let solution = resoudre(a, b)?;
        Some(Self {
            niveau: self.niveau + solution[0],
            pente: solution[1],
            devers: solution[2],
        })
    }
}

/// Poids d'un point selon son `ecart` (m) : entier jusqu'à la moitié de `limite` (la route, sa courbure et son bombement ne
/// sont pas déformés), puis décroissant jusqu'à 0 à `limite`.
fn poids_selon_l_ecart(ecart: f64, limite: f64) -> f64 {
    (2.0 - 2.0 * ecart.abs() / limite).clamp(0.0, 1.0)
}

/// Abscisses de −`demi` à +`demi` au pas de [`PAS_PLAN`].
fn pas_du_plan(demi: f64) -> impl Iterator<Item = f64> {
    let nombre = (2.0 * demi / PAS_PLAN).round() as i32;
    (0..=nombre).map(move |k| -demi + k as f64 * PAS_PLAN)
}

/// Noyau gaussien (décalage est, décalage nord, poids) d'écarts-types `long` le long du cap et `travers` en travers.
/// Rayon : 2,5 écarts-types du lissage le long du cap.
fn noyau_gaussien(cap: f64, long: f64, travers: f64) -> Vec<(isize, isize, f64)> {
    let (sin, cos) = cap.to_radians().sin_cos();
    let rayon = (2.5 * long / PAS).ceil() as isize;
    let mut noyau = Vec::new();
    for dj in -rayon..=rayon {
        for di in -rayon..=rayon {
            let le_long = (di as f64 * sin + dj as f64 * cos) * PAS;
            let en_travers = (di as f64 * cos - dj as f64 * sin) * PAS;
            let w = (-0.5 * ((le_long / long).powi(2) + (en_travers / travers).powi(2))).exp();
            if w > POIDS_MIN {
                noyau.push((di, dj, w));
            }
        }
    }
    noyau
}

/// Terrain prêt pour la vue : maillage et plan de la route, tous deux en altitudes absolues.
#[derive(Clone, Debug, PartialEq)]
pub struct TerrainDessus {
    /// Grille de la vue ([`COTE_VUE`] points), lissée à 2 m le long et 0,5 m en travers.
    pub maillage: Grille,
    /// Plan de la route sous le véhicule, sur la grille lue.
    pub route: PlanRoute,
    /// Grille lue en entier ([`COTE_LECTURE`] points, ±25 m), sans lissage : sert au plan de la route
    /// sous une photo voisine ([`TerrainDessus::route_en`]), jusqu'à 15 m de la photo affichée plus le demi-plan.
    lecture: Grille,
}

impl TerrainDessus {
    /// Terrain de la vue d'après la grille lue ([`COTE_LECTURE`] points) et le cap de la photo (degrés).
    pub fn calculer(lecture: &Grille, cap: f64) -> Self {
        let vue = lecture.centrale(COTE_VUE);
        Self {
            maillage: vue.lisser(cap, LISSAGE_LONG, LISSAGE_TRAVERS_MAILLAGE),
            route: vue.plan_sous_le_vehicule(cap),
            lecture: lecture.clone(),
        }
    }

    /// Plan de la route sous un véhicule de cap `cap` (degrés) situé à (`est`, `nord`) mètres de la photo affichée (une
    /// photo voisine).
    pub fn route_en(&self, est: f64, nord: f64, cap: f64) -> PlanRoute {
        self.lecture.plan_sous_le_vehicule_en(est, nord, cap)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Grille de `cote` points sur le plan z = base + a × est + b × nord.
    fn plan(cote: usize, base: f64, a: f64, b: f64) -> Grille {
        let demi = (cote - 1) as f64 / 2.0;
        let altitudes = (0..cote * cote)
            .map(|k| base + a * ((k % cote) as f64 - demi) + b * ((k / cote) as f64 - demi))
            .collect();
        Grille::nouvelle(cote, altitudes).unwrap()
    }

    #[test]
    fn les_points_de_lecture_vont_du_sud_ouest_au_nord_est() {
        let centre = LonLat {
            lon: 5.0,
            lat: 47.0,
        };
        let points = points_de_lecture(centre);
        assert_eq!(points.len(), COTE_LECTURE * COTE_LECTURE);
        let milieu = points[COTE_LECTURE * COTE_LECTURE / 2];
        assert!((milieu.lon - centre.lon).abs() < 1e-12 && (milieu.lat - centre.lat).abs() < 1e-12);
        assert!(points[0].lon < centre.lon && points[0].lat < centre.lat);
        assert!(points[1].lon > points[0].lon && points[1].lat == points[0].lat);
        assert!(points[COTE_LECTURE].lat > points[0].lat);
    }

    #[test]
    fn une_grille_sans_maille_est_refusee() {
        assert!(Grille::nouvelle(1, vec![0.0]).is_none());
        assert!(Grille::nouvelle(3, vec![0.0; 9]).is_some());
    }

    #[test]
    fn une_grille_incomplete_est_refusee() {
        let mut lecture = vec![Some(1.0); COTE_LECTURE * COTE_LECTURE];
        assert!(Grille::depuis_lecture(&lecture).is_some());
        lecture[40] = None;
        assert!(Grille::depuis_lecture(&lecture).is_none());
        assert!(Grille::depuis_lecture(&[Some(1.0); 9]).is_none());
    }

    #[test]
    fn la_grille_centrale_prend_le_milieu() {
        let grande = plan(51, 100.0, 0.5, 2.0);
        let petite = grande.centrale(31);
        assert_eq!(petite.cote(), 31);
        assert_eq!(petite, plan(31, 100.0, 0.5, 2.0));
    }

    #[test]
    fn les_sommets_rangent_est_nord_et_altitude_relative() {
        let grille = plan(31, 100.0, 0.5, 2.0);
        let sommets = grille.sommets(100.0);
        assert_eq!(sommets.len(), 31 * 31);
        assert_eq!(
            sommets[0],
            [-15.0, -15.0, (-15.0 * 0.5 - 15.0 * 2.0) as f32]
        );
        assert_eq!(sommets[1][0], -14.0);
        assert_eq!(sommets[31][1], -14.0);
        assert_eq!(sommets[15 * 31 + 15], [0.0, 0.0, 0.0]);
        // Les coins du sol plat sont ceux du maillage
        assert_eq!(SOMMETS_SOL_PLAT[3][..2], sommets[31 * 31 - 1][..2]);
    }

    #[test]
    fn l_altitude_est_bilineaire_et_bornee() {
        let grille = plan(31, 100.0, 0.03, -0.02);
        assert!((grille.altitude(0.0, 0.0) - 100.0).abs() < 1e-12);
        assert!((grille.altitude(3.3, -7.7) - (100.0 + 0.03 * 3.3 + 0.02 * 7.7)).abs() < 1e-9);
        // Au-delà du bord : valeur du bord (à 1 mm près : la borne est n − 1,001)
        assert!((grille.altitude(40.0, 0.0) - grille.altitude(15.0, 0.0)).abs() < 0.001);
    }

    #[test]
    fn le_lissage_garde_un_plan_exactement() {
        let grille = plan(31, 123.456, 0.04, -0.07);
        for (cap, long, travers) in [(0.0, 2.0, 0.5), (37.0, 2.0, 2.0), (200.0, 2.0, 0.5)] {
            let lisse = grille.lisser(cap, long, travers);
            for (a, b) in lisse.altitudes().iter().zip(grille.altitudes()) {
                assert!((a - b).abs() < 1e-9, "cap {cap} : {a} contre {b}");
            }
        }
    }

    #[test]
    fn le_lissage_adoucit_un_pic_sans_deplacer_la_moyenne_du_plan() {
        let mut grille = plan(31, 100.0, 0.0, 0.0);
        let milieu = 15 * 31 + 15;
        let mut altitudes = grille.altitudes().to_vec();
        altitudes[milieu] += 0.1;
        grille = Grille::nouvelle(31, altitudes).unwrap();
        let lisse = grille.lisser(0.0, 2.0, 2.0);
        assert!(lisse.altitudes()[milieu] < 100.03 && lisse.altitudes()[milieu] > 100.0);
    }

    #[test]
    fn le_plan_et_le_niveau_sous_le_vehicule_d_un_plan_connu() {
        // Cap est : l'avant monte de 3 % et la droite (le sud) de 2 %
        let grille = plan(31, 100.0, 0.03, -0.02);
        let route = grille.plan_sous_le_vehicule(90.0);
        assert!((route.pente - 0.03).abs() < 1e-12);
        assert!((route.devers - 0.02).abs() < 1e-12);
        assert!((route.niveau - 100.0).abs() < 1e-12);
        // Cap nord : l'avant descend de 2 %, la droite (l'est) monte de 3 %
        let route = grille.plan_sous_le_vehicule(0.0);
        assert!((route.pente + 0.02).abs() < 1e-12);
        assert!((route.devers - 0.03).abs() < 1e-12);
    }

    #[test]
    fn le_plan_sous_une_voisine_d_un_plan_est_le_meme_plan_decale() {
        let lecture = plan(51, 250.0, 0.05, 0.01);
        let terrain = TerrainDessus::calculer(&lecture, 45.0);
        // Voisine à 6 m à l'est et 4 m au nord, cap est : l'avant monte de 5 %, la droite (le sud) descend de 1 %
        let route = terrain.route_en(6.0, 4.0, 90.0);
        assert!((route.pente - 0.05).abs() < 1e-9);
        assert!((route.devers + 0.01).abs() < 1e-9);
        assert!((route.niveau - (250.0 + 0.3 + 0.04)).abs() < 1e-9);
    }

    #[test]
    fn le_plan_sous_une_voisine_suit_un_dos_d_ane() {
        // Altitude = 100 − 0,01 × nord² / 2 : la pente vers le nord diminue avec le nord
        let altitudes = (0..51 * 51)
            .map(|k| 100.0 - 0.005 * ((k / 51) as f64 - 25.0).powi(2))
            .collect();
        let lecture = Grille::nouvelle(51, altitudes).unwrap();
        let terrain = TerrainDessus::calculer(&lecture, 0.0);
        let au_centre = terrain.route_en(0.0, 0.0, 0.0);
        let devant = terrain.route_en(0.0, 8.0, 0.0);
        assert!(au_centre.pente.abs() < 1e-3);
        assert!((devant.pente + 0.01 * 8.0).abs() < 2e-3, "{}", devant.pente);
        assert!(devant.niveau < au_centre.niveau);
    }

    #[test]
    fn le_terrain_de_la_vue_d_un_plan_est_le_meme_plan() {
        let lecture = plan(51, 250.0, 0.05, 0.01);
        let terrain = TerrainDessus::calculer(&lecture, 45.0);
        assert_eq!(terrain.maillage.cote(), COTE_VUE);
        assert!((terrain.maillage.altitude(4.0, -6.0) - (250.0 + 0.2 - 0.06)).abs() < 1e-9);
        assert!((terrain.route.niveau - 250.0).abs() < 1e-9);
        // Cap nord-est : pente = (0,05 + 0,01) / √2
        assert!((terrain.route.pente - 0.06 / 2.0_f64.sqrt()).abs() < 1e-9);
    }

    /// Route de cap nord, de pente et de dévers connus, bordée à droite (est) par une falaise de 10 m dès `bord` mètres.
    fn route_au_pied_d_une_falaise(bord: f64) -> Grille {
        let mut grille = plan(COTE_LECTURE, 500.0, 0.03, -0.07);
        for (k, z) in grille.altitudes.iter_mut().enumerate() {
            if (k % COTE_LECTURE) as f64 - 25.0 >= bord {
                *z += 10.0;
            }
        }
        grille
    }

    #[test]
    fn une_falaise_au_bord_de_la_route_ne_penche_pas_le_plan_sous_le_vehicule() {
        // La falaise d'Orches (D17I) : 8 à 17 m de haut, à 2 à 5 m de la caméra ; le dévers lu valait 40 %
        for bord in [2.0, 3.0, 5.0] {
            let terrain = TerrainDessus::calculer(&route_au_pied_d_une_falaise(bord), 0.0);
            for route in [terrain.route, terrain.route_en(0.0, 5.0, 0.0)] {
                assert!((route.devers - 0.03).abs() < 1e-6, "{bord} m : {route:?}");
                assert!((route.pente + 0.07).abs() < 1e-6, "{bord} m : {route:?}");
            }
            assert!((terrain.route.niveau - 500.0).abs() < 1e-6);
        }
    }

    #[test]
    fn un_talus_et_un_fosse_pres_des_roues_ne_changent_ni_le_devers_ni_le_niveau() {
        // Route de cap nord en dévers de 2 % vers la droite ; à 2 m à droite un talus à 60 %, à 3 m à gauche un fossé à 60 %
        let altitudes = (0..COTE_LECTURE * COTE_LECTURE)
            .map(|k| {
                let est = (k % COTE_LECTURE) as f64 - 25.0;
                let bords = 0.6 * (est - 2.0).max(0.0) - 0.6 * (-3.0 - est).max(0.0);
                300.0 + 0.02 * est + bords.clamp(-1.0, 3.0)
            })
            .collect();
        let lecture = Grille::nouvelle(COTE_LECTURE, altitudes).unwrap();
        let terrain = TerrainDessus::calculer(&lecture, 0.0);
        for route in [terrain.route, terrain.route_en(0.0, 5.0, 0.0)] {
            assert!((route.devers - 0.02).abs() < 1e-6, "{route:?}");
            assert!((route.niveau - 300.0).abs() < 1e-6, "{route:?}");
        }
    }

    #[test]
    fn une_falaise_au_bord_de_la_route_ne_releve_pas_le_maillage() {
        let terrain = TerrainDessus::calculer(&route_au_pied_d_une_falaise(3.0), 0.0);
        for est in [-4.0, 0.0, 2.0] {
            let z = terrain.maillage.altitude(est, 6.0);
            assert!((z - (500.0 + 0.03 * est - 0.42)).abs() < 1e-6, "{est} m");
        }
        // La falaise reste à sa hauteur
        let haut = terrain.maillage.altitude(3.0, 6.0);
        assert!((haut - (510.0 + 0.09 - 0.42)).abs() < 1e-6);
    }

    #[test]
    fn altitude_egale_altitude_et_pente_zero() {
        let cote = 5;
        let altitudes = (0..cote * cote)
            .map(|k| (k % cote) as f64 * 1.5 + (k / cote) as f64 * 2.3)
            .collect();
        let grille = Grille::nouvelle(cote, altitudes).unwrap();
        for (est, nord) in [(0.0, 0.0), (0.37, -1.12), (-10.0, 10.0), (2.0, 1.999)] {
            assert_eq!(
                grille.altitude(est, nord),
                grille.altitude_et_pente(est, nord).0
            );
        }
    }
}
