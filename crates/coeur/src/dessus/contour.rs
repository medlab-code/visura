// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Contour du véhicule dans le panorama : sous quelle élévation le véhicule cache le sol.
//!
//! Un contour relevé donne [`COLONNES`] élévations (degrés), une tous les 2,8° depuis l'arrière du véhicule, qui est le
//! bord gauche du panorama ; l'avant est au milieu de l'image. La marge de 1,5° est comprise dans le relevé. Entre deux
//! colonnes l'élévation est interpolée linéairement, et la dernière se raccorde à la première.
//!
//! La recherche se fait dans le repère de la **photo** : la direction du point du sol est celle de [`Projection`], donc
//! avec la caméra penchée et le cap, comme le shader du site (`u` et élévation de `v = turn * ray`).
//!
//! Porté de `web-measures` (`src/dessus-terrain.js` : `OUTLINES`, `VEHICLE_OUTLINES`, `EITHER`, `CAR`, `outlineAt`,
//! `hidden`, `inCar` ; `src/dessus-webgl.js` : `FRAGMENT`).

use crate::dessus::pose::PoseDessus;
use crate::dessus::profils::Profil;
use crate::dessus::projection::Projection;
use crate::points::Vecteur;
use crate::repere::PointLocal;

/// Nombre de colonnes d'un contour relevé : `outline[128]`, `src/dessus-webgl.js:34`.
pub const COLONNES: usize = 128;
/// Compte du CD21 parmi les fournisseurs d'une photo : `FLEET_PRODUCER`, `py/web_profils.py:26` (la photo est « de la
/// flotte » quand ce compte est parmi ses fournisseurs : `fleet`, `py/web_pose.py:368`). Seules ses photos ont un contour
/// relevé.
pub const PRODUCTEUR_CD21: &str = "8f943f10-a781-4e03-a18c-de035be6f6f8";
/// Demi-longueur de l'ellipse au sol, hors CD21 (m) : `CAR.long`, `src/dessus-terrain.js:49`. Elle est centrée sur la
/// caméra (`CAR.ahead` = 0).
pub const ELLIPSE_DEMI_LONG: f64 = 5.8;
/// Demi-largeur de l'ellipse au sol (m) : `CAR.wide`, `src/dessus-terrain.js:49`.
pub const ELLIPSE_DEMI_LARGE: f64 = 2.9;
/// Écart (degrés) compté à une fois la taille de l'ellipse au-delà d'elle ([`Contour::marge`]) : choix de Visura.
pub const DEGRES_PAR_ELLIPSE: f64 = 20.0;
/// Marge supplémentaire (degrés) sur les contours relevés pour couvrir les variations de montage de la caméra entre
/// séquences (jusqu'à ±1,5° à 2° en roulis, tangage ou lacet ; vérifié sur 7a0cd04b-65be-46a3-8f64-20fddeb7d149,
/// Captur bleu). Visura ne relisant pas le contour par séquence, cette marge évite que la carrosserie ne dépasse.
pub const MARGE_MONTAGE: f32 = 2.5;
/// Marge (degrés) que les relevés [`CLIO_5_BLANCHE`] et [`CAPTUR`] portent au-dessus du véhicule vu sur leurs photos.
pub const MARGE_DU_RELEVE: f32 = 1.5;
/// Plancher latéral (degrés) d'un contour relevé après [`MARGE_MONTAGE`] : couvre la languette de la chaussure du
/// 16/06/2025 sous la sangle de la Clio 5 blanche (`9bd70855-a04d-4c3a-99aa-b82db5126f15`, jusqu'à −40,5°).
pub const PLANCHER_LATERAL: f32 = -39.5;

fn elevation_limite(e: f32) -> f32 {
    (e + MARGE_MONTAGE).max(PLANCHER_LATERAL)
}

// Contour du véhicule par colonne : élévation (degrés) sous laquelle le véhicule cache le sol. Copie exacte de `OUTLINES`
// du site, `src/dessus-terrain.js:19` à `:37` (web-measures, commit b068569 du 15/12/2026), relevée le 09/11/2026 sur la
// médiane de 16 photos d'une séquence : Renault Clio 5 blanche (67e2ef09, 10/06/2025), Renault Captur bleu (5bab4dc2,
// 03/07/2025). Le Captur bicolore a les mêmes valeurs que le bleu (relevé du 04/12/2026, `VEHICLE_OUTLINES`).
/// Contour de la Renault Clio 5 blanche (hauteur de caméra 1,90 m).
pub const CLIO_5_BLANCHE: [f32; COLONNES] = [
    -26.7, -26.8, -26.8, -26.8, -26.9, -27.1, -27.2, -27.5, -27.8, -28.3, -28.8, -29.7, -30.6,
    -31.5, -32.3, -33.1, -33.9, -34.7, -35.5, -36.4, -37.3, -38.1, -38.8, -39.5, -40.2, -41.0,
    -41.8, -42.5, -43.2, -43.9, -44.6, -45.1, -45.5, -45.7, -45.9, -45.8, -45.7, -45.5, -45.3,
    -45.0, -44.6, -44.1, -43.6, -42.8, -42.0, -41.3, -40.6, -36.2, -33.7, -33.0, -33.0, -33.0,
    -32.3, -31.5, -30.6, -28.3, -26.0, -25.7, -25.3, -25.2, -25.1, -25.1, -25.1, -25.1, -25.1,
    -25.3, -25.5, -25.7, -25.8, -26.2, -26.5, -27.2, -27.8, -28.7, -29.7, -30.8, -32.0, -32.5,
    -32.9, -33.0, -33.6, -35.0, -37.3, -38.3, -39.4, -40.2, -41.1, -41.9, -42.7, -43.2, -43.8,
    -44.2, -44.6, -45.0, -45.3, -45.5, -45.7, -45.7, -45.7, -45.5, -45.3, -44.9, -44.5, -44.0,
    -43.6, -43.0, -42.4, -41.6, -40.8, -39.9, -39.0, -38.1, -37.1, -36.0, -35.0, -33.8, -32.7,
    -31.4, -30.1, -29.0, -27.9, -27.4, -26.9, -26.8, -26.7, -26.7, -26.7, -26.7,
];

/// Contour de la Renault Captur, bleu et bicolore (hauteur de caméra 2,04 m).
pub const CAPTUR: [f32; COLONNES] = [
    -24.3, -24.3, -24.3, -24.4, -24.4, -24.5, -24.5, -25.2, -25.8, -26.9, -27.9, -29.5, -31.1,
    -32.4, -33.7, -34.8, -35.9, -36.7, -37.6, -38.5, -39.4, -40.2, -41.1, -41.9, -42.7, -43.2,
    -43.8, -44.5, -45.2, -45.4, -45.7, -45.8, -45.9, -45.8, -45.7, -45.4, -45.2, -44.8, -44.5,
    -43.9, -43.4, -42.7, -42.0, -41.3, -40.6, -35.3, -34.6, -33.2, -33.2, -33.2, -33.4, -32.8,
    -32.3, -31.3, -30.2, -27.9, -25.7, -25.4, -25.1, -25.0, -25.0, -24.9, -24.8, -24.8, -24.8,
    -24.8, -24.8, -24.9, -25.0, -25.1, -25.3, -26.4, -27.6, -29.3, -31.1, -32.0, -32.9, -33.2,
    -33.6, -33.7, -34.1, -36.2, -40.2, -40.9, -41.5, -42.1, -42.7, -43.2, -43.8, -44.2, -44.6,
    -45.0, -45.3, -45.5, -45.7, -45.8, -45.9, -45.8, -45.7, -45.5, -45.3, -44.9, -44.5, -43.9,
    -43.4, -42.7, -42.0, -41.4, -40.8, -40.0, -39.2, -38.2, -37.3, -36.3, -35.3, -34.1, -32.9,
    -30.7, -28.5, -26.7, -25.0, -24.6, -24.3, -24.3, -24.3, -24.3, -24.3, -24.3,
];

/// Contour des deux relevés réunis (CD21 sans profil de véhicule) : le maximum des deux par colonne, `EITHER`,
/// `src/dessus-terrain.js:44`.
static LES_DEUX: [f32; COLONNES] = maximum_par_colonne(&CLIO_5_BLANCHE, &CAPTUR);

const fn maximum_par_colonne(a: &[f32; COLONNES], b: &[f32; COLONNES]) -> [f32; COLONNES] {
    let mut maximum = [0.0; COLONNES];
    let mut k = 0;
    while k < COLONNES {
        maximum[k] = if a[k] > b[k] { a[k] } else { b[k] };
        k += 1;
    }
    maximum
}

/// Ce qui cache le sol autour d'un véhicule dans le panorama.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Contour {
    /// Contour relevé : [`COLONNES`] élévations (degrés).
    Releve(&'static [f32; COLONNES]),
    /// Véhicule inconnu : ellipse au sol de [`ELLIPSE_DEMI_LONG`] sur [`ELLIPSE_DEMI_LARGE`], centrée sur la caméra.
    Ellipse,
}

impl Contour {
    /// Contour d'une photo d'après ses fournisseurs et son profil de campagne (`py/web_pose.py:368`, `src/dessus.js:1003`) :
    /// hors CD21, l'ellipse ; CD21 : le relevé du champ `outline` du profil (`clio5-blanche`, `captur-bleu`,
    /// `captur-bicolore`), sinon (pas de profil, ou contour inconnu) les deux relevés réunis. Écart au site : le site
    /// choisit alors d'après la hauteur de la monture, qui n'est pas connue ici ; les 44 profils du site ont tous un contour.
    pub fn choisir(fournisseurs: &[String], profil: Option<&Profil>) -> Self {
        if !fournisseurs.iter().any(|f| f == PRODUCTEUR_CD21) {
            return Self::Ellipse;
        }
        match profil.map(|p| p.contour.as_str()) {
            Some("clio5-blanche") => Self::Releve(&CLIO_5_BLANCHE),
            Some("captur-bleu" | "captur-bicolore") => Self::Releve(&CAPTUR),
            _ => Self::Releve(&LES_DEUX),
        }
    }

    /// Le point du sol est-il caché par le véhicule ? `point` : mètres (est, nord) depuis la caméra ; `denivele_sol` :
    /// altitude du sol au point moins celle du sol sous la caméra (m, 0 sur un sol plat) ; la caméra est à
    /// `pose.hauteur` au-dessus de ce dernier. `hidden`, `src/dessus-terrain.js:134`.
    pub fn cache(&self, point: PointLocal, denivele_sol: f64, pose: &PoseDessus) -> bool {
        let projection = Projection::nouvelle(pose.verticale_vraie, pose.cap);
        self.cache_avec(point, denivele_sol, pose, &projection)
    }

    /// Comme [`Contour::cache`], avec la projection de la pose déjà construite (pour les boucles sur de nombreux points).
    pub fn cache_avec(
        &self,
        point: PointLocal,
        denivele_sol: f64,
        pose: &PoseDessus,
        projection: &Projection,
    ) -> bool {
        match self {
            Self::Ellipse => dans_ellipse(point, pose.cap),
            Self::Releve(_) => {
                let vers_le_sol = [point.est, point.nord, denivele_sol - pose.hauteur];
                self.marge(vers_le_sol, pose.cap, projection) < 0.0
            }
        }
    }

    /// Écart (degrés) entre la direction `vers_le_sol` (est, nord, haut, depuis la caméra) et le bord du véhicule : négatif
    /// si le véhicule la cache. Pour l'ellipse, un équivalent : [`DEGRES_PAR_ELLIPSE`] à une fois sa taille au-delà d'elle.
    pub fn marge(&self, vers_le_sol: Vecteur, cap: f64, projection: &Projection) -> f64 {
        match self {
            Self::Ellipse => {
                let [est, nord, _] = vers_le_sol;
                DEGRES_PAR_ELLIPSE
                    * (place_dans_l_ellipse(PointLocal { est, nord }, cap).sqrt() - 1.0)
            }
            Self::Releve(releve) => {
                let (u, y) = projection.pixel(vers_le_sol);
                (0.5 - y) * 180.0 - limite_avec_plancher(releve, u)
            }
        }
    }

    /// Élévation (degrés) du bord du véhicule à la place `u` de la largeur du panorama ; `None` pour l'ellipse.
    pub fn elevation(&self, u: f64) -> Option<f64> {
        match self {
            Self::Releve(releve) => Some(limite_avec_plancher(releve, u)),
            Self::Ellipse => None,
        }
    }

    /// Élévations (degrés) du bord du véhicule tel qu'on le voit, sans marge ni plancher : ce qui coupe la peinture de la
    /// simulation. `None` pour l'ellipse.
    pub fn elevations_du_vehicule(&self) -> Option<[f32; COLONNES]> {
        match self {
            Self::Releve(releve) => Some(releve.map(|e| e - MARGE_DU_RELEVE)),
            Self::Ellipse => None,
        }
    }

    /// Les [`COLONNES`] élévations pour le shader (marge de montage et plancher compris), `None` pour l'ellipse
    /// (`hasOutline`, `src/dessus-webgl.js:35`).
    pub fn pour_le_shader(&self) -> Option<[f32; COLONNES]> {
        match self {
            Self::Releve(releve) => Some(releve.map(elevation_limite)),
            Self::Ellipse => None,
        }
    }
}

/// Élévation du contour (degrés) à la place `u` dans la largeur du panorama (0 au bord gauche, 1 au bord droit),
/// interpolée entre deux colonnes après application de la marge et du plancher, comme l'échantillonneur GPU.
fn limite_avec_plancher(releve: &[f32; COLONNES], u: f64) -> f64 {
    interpoler(releve, u, |e| f64::from(elevation_limite(e)))
}

#[cfg(test)]
fn limite(releve: &[f32; COLONNES], u: f64) -> f64 {
    interpoler(releve, u, f64::from)
}

fn interpoler(releve: &[f32; COLONNES], u: f64, transformer: impl Fn(f32) -> f64) -> f64 {
    let x = u.rem_euclid(1.0) * COLONNES as f64;
    let colonne = x.floor();
    let k = colonne as usize % COLONNES;
    let (bas, haut) = (
        transformer(releve[k]),
        transformer(releve[(k + 1) % COLONNES]),
    );
    bas + (haut - bas) * (x - colonne)
}

/// Le point (est, nord depuis la caméra) est-il dans l'ellipse au sol d'un véhicule de cap `cap` (degrés) ? `inCar` < 1,
/// `src/dessus-terrain.js:126`.
pub fn dans_ellipse(point: PointLocal, cap: f64) -> bool {
    place_dans_l_ellipse(point, cap) < 1.0
}

/// Carré de la distance du point au centre de l'ellipse, 1 sur son bord.
fn place_dans_l_ellipse(point: PointLocal, cap: f64) -> f64 {
    let (sin, cos) = cap.to_radians().sin_cos();
    let le_long = point.est * sin + point.nord * cos;
    let en_travers = point.est * cos - point.nord * sin;
    (le_long / ELLIPSE_DEMI_LONG).powi(2) + (en_travers / ELLIPSE_DEMI_LARGE).powi(2)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dessus::scenes::une_pose;

    fn point(est: f64, nord: f64) -> PointLocal {
        PointLocal { est, nord }
    }

    #[test]
    fn les_deux_releves_ont_128_valeurs_et_des_temoins() {
        assert_eq!(CLIO_5_BLANCHE.len(), 128);
        assert_eq!(CAPTUR.len(), 128);
        // Valeurs lues dans `OUTLINES` du site : première, deuxième et dernière colonnes
        assert_eq!((CLIO_5_BLANCHE[0], CAPTUR[0]), (-26.7, -24.3));
        assert_eq!((CLIO_5_BLANCHE[1], CAPTUR[1]), (-26.8, -24.3));
        assert_eq!((CLIO_5_BLANCHE[127], CAPTUR[127]), (-26.7, -24.3));
    }

    #[test]
    fn le_maximum_des_deux_est_pris_colonne_par_colonne() {
        for k in 0..COLONNES {
            assert_eq!(LES_DEUX[k], CLIO_5_BLANCHE[k].max(CAPTUR[k]));
        }
    }

    #[test]
    fn l_interpolation_est_lineaire_et_boucle() {
        let mut releve = [-30.0_f32; COLONNES];
        releve[0] = -20.0;
        releve[127] = -10.0;
        // Colonne exacte, milieu de deux colonnes
        assert!((limite(&releve, 0.0) + 20.0).abs() < 1e-9);
        assert!((limite(&releve, 0.5 / 128.0) + 25.0).abs() < 1e-9);
        // Après la dernière colonne : retour vers la première (de −10 à −20)
        assert!((limite(&releve, 127.5 / 128.0) + 15.0).abs() < 1e-9);
        // u = 1 et u = 0 sont la même colonne
        assert!((limite(&releve, 1.0) - limite(&releve, 0.0)).abs() < 1e-9);
        assert!((limite(&releve, -0.25) - limite(&releve, 0.75)).abs() < 1e-9);
    }

    #[test]
    fn un_point_devant_le_capot_est_cache_en_dessous_de_la_distance_attendue() {
        // Cap nord, caméra de niveau, sol plat : le contour devant (u = 0,5, colonne 64) est à CLIO_5_BLANCHE[64]
        let hauteur = 1.9;
        let pose = une_pose(hauteur, 0.0, 0.0, 0.0);
        let contour = Contour::Releve(&CLIO_5_BLANCHE);
        let limite_devant = f64::from(CLIO_5_BLANCHE[64] + MARGE_MONTAGE);
        let distance = hauteur / (-limite_devant).to_radians().tan();
        assert!(contour.cache(point(0.0, distance - 0.05), 0.0, &pose));
        assert!(!contour.cache(point(0.0, distance + 0.05), 0.0, &pose));
    }

    #[test]
    fn derriere_le_vehicule_la_colonne_zero_est_au_bord_gauche() {
        let hauteur = 1.9;
        let pose = une_pose(hauteur, 0.0, 0.0, 0.0);
        let contour = Contour::Releve(&CLIO_5_BLANCHE);
        // Derrière (cap 180°, u = 0 ou 1) : élévation limite de la colonne 0
        let distance = hauteur
            / (-f64::from(CLIO_5_BLANCHE[0] + MARGE_MONTAGE))
                .to_radians()
                .tan();
        assert!(contour.cache(point(0.0, -(distance - 0.05)), 0.0, &pose));
        assert!(!contour.cache(point(0.0, -(distance + 0.05)), 0.0, &pose));
    }

    #[test]
    fn le_cap_de_la_pose_tourne_le_contour() {
        let hauteur = 2.04;
        let contour = Contour::Releve(&CAPTUR);
        let distance = hauteur / (-f64::from(CAPTUR[64] + MARGE_MONTAGE)).to_radians().tan();
        // Cap est : l'avant est à l'est
        let pose = une_pose(hauteur, 90.0, 0.0, 0.0);
        assert!(contour.cache(point(distance - 0.05, 0.0), 0.0, &pose));
        assert!(!contour.cache(point(distance + 0.05, 0.0), 0.0, &pose));
    }

    #[test]
    fn une_camera_penchee_deplace_la_limite_dans_le_repere_de_la_photo() {
        // Caméra penchée de 3° vers l'avant (la verticale penche vers l'avant) : le sol devant paraît plus bas ou plus
        // haut de 3° dans la photo ; la limite se déplace d'autant dans le repère de la photo.
        let hauteur = 1.9;
        let contour = Contour::Releve(&CLIO_5_BLANCHE);
        let droite = une_pose(hauteur, 0.0, 0.0, 0.0);
        let penchee = une_pose(hauteur, 0.0, 3.0, 0.0);
        let distance = hauteur
            / (-f64::from(CLIO_5_BLANCHE[64] + MARGE_MONTAGE))
                .to_radians()
                .tan();
        let devant = point(0.0, distance + 0.3);
        assert!(!contour.cache(devant, 0.0, &droite));
        assert!(contour.cache(devant, 0.0, &penchee));
        // La distance de la limite change de H / tan(e) à H / tan(e ± 3°)
        let elevation = f64::from(CLIO_5_BLANCHE[64] + MARGE_MONTAGE);
        let attendue = hauteur / (-(elevation + 3.0)).to_radians().tan();
        assert!(contour.cache(point(0.0, attendue - 0.02), 0.0, &penchee));
        assert!(!contour.cache(point(0.0, attendue + 0.02), 0.0, &penchee));
    }

    #[test]
    fn un_sol_plus_haut_est_plus_pres_de_l_horizon() {
        // Sol surélevé de 0,5 m à la distance où le sol plat est tout juste caché : il ne l'est plus
        let hauteur = 1.9;
        let pose = une_pose(hauteur, 0.0, 0.0, 0.0);
        let contour = Contour::Releve(&CLIO_5_BLANCHE);
        let distance = hauteur
            / (-f64::from(CLIO_5_BLANCHE[64] + MARGE_MONTAGE))
                .to_radians()
                .tan();
        let p = point(0.0, distance - 0.05);
        assert!(contour.cache(p, 0.0, &pose));
        assert!(!contour.cache(p, 0.5, &pose));
    }

    #[test]
    fn l_ellipse_est_centree_sur_la_camera_et_suit_le_cap() {
        let pose = une_pose(2.0, 0.0, 0.0, 0.0);
        let contour = Contour::Ellipse;
        assert!(contour.cache(point(0.0, 5.7), 0.0, &pose));
        assert!(!contour.cache(point(0.0, 5.9), 0.0, &pose));
        assert!(contour.cache(point(0.0, -5.7), 0.0, &pose));
        assert!(contour.cache(point(2.8, 0.0), 0.0, &pose));
        assert!(!contour.cache(point(3.0, 0.0), 0.0, &pose));
        // Cap est : l'ellipse est longue vers l'est
        let est = une_pose(2.0, 90.0, 0.0, 0.0);
        assert!(contour.cache(point(5.7, 0.0), 0.0, &est));
        assert!(!contour.cache(point(0.0, 5.7), 0.0, &est));
    }

    #[test]
    fn le_choix_suit_le_producteur_et_le_champ_outline() {
        let profil = |contour: &str| Profil {
            id: "p".to_owned(),
            libelle: "p".to_owned(),
            producteur: PRODUCTEUR_CD21.to_owned(),
            sequences: Vec::new(),
            premier_jour: String::new(),
            fin: String::new(),
            hauteur: 2.0,
            hauteur_sigma: 0.04,
            roulis_droite: 0.0,
            roulis_sigma: 1.0,
            tangage: 0.0,
            tangage_sigma: 0.0,
            contour: contour.to_owned(),
        };
        let cd21 = [PRODUCTEUR_CD21.to_owned()];
        let autre = ["autre".to_owned()];
        assert_eq!(
            Contour::choisir(&autre, Some(&profil("clio5-blanche"))),
            Contour::Ellipse
        );
        assert_eq!(Contour::choisir(&[], None), Contour::Ellipse);
        assert_eq!(
            Contour::choisir(&cd21, Some(&profil("clio5-blanche"))),
            Contour::Releve(&CLIO_5_BLANCHE)
        );
        let captur = Contour::Releve(&CAPTUR);
        assert_eq!(
            Contour::choisir(&cd21, Some(&profil("captur-bleu"))),
            captur
        );
        assert_eq!(
            Contour::choisir(&cd21, Some(&profil("captur-bicolore"))),
            captur
        );
        assert_eq!(Contour::choisir(&cd21, None), Contour::Releve(&LES_DEUX));
        assert_eq!(
            Contour::choisir(&cd21, Some(&profil("inconnu"))),
            Contour::Releve(&LES_DEUX)
        );
    }

    #[test]
    fn la_marge_de_montage_couvre_un_point_au_dessus_du_releve_brut() {
        let hauteur = 2.04;
        let pose = une_pose(hauteur, 0.0, 0.0, 0.0);
        let contour = Contour::Releve(&CAPTUR);
        let elevation = f64::from(CAPTUR[64]) + 1.5;
        let distance = hauteur / (-elevation).to_radians().tan();
        assert!(contour.cache(point(0.0, distance), 0.0, &pose));
    }

    #[test]
    fn le_plancher_lateral_couvre_la_chaussure_du_16_juin_sur_clio() {
        // Colonne 96 (côté droit, u = 0,75) : la chaussure atteint −40,5° ; couverte par PLANCHER_LATERAL (−39,5°).
        let hauteur = 1.9;
        let pose = une_pose(hauteur, 0.0, 0.0, 0.0);
        let contour = Contour::Releve(&CLIO_5_BLANCHE);
        let distance = hauteur / (40.5_f64).to_radians().tan();
        assert!(contour.cache(point(distance, 0.0), 0.0, &pose));
    }

    #[test]
    fn le_vehicule_vu_est_sous_le_releve_d_une_marge() {
        let vu = Contour::Releve(&CAPTUR).elevations_du_vehicule().unwrap();
        assert_eq!(vu[64], CAPTUR[64] - 1.5);
        assert_eq!(Contour::Ellipse.elevations_du_vehicule(), None);
    }

    #[test]
    fn le_tableau_du_shader_est_le_releve() {
        let tableau = Contour::Releve(&CAPTUR).pour_le_shader().unwrap();
        assert_eq!(tableau, CAPTUR.map(elevation_limite));
        assert_eq!(Contour::Ellipse.pour_le_shader(), None);
    }

    #[test]
    fn le_cpu_suit_le_shader_autour_du_plancher_lateral() {
        // Entre deux colonnes (-38,0° et -46,0°) : -38 + 2,5 = -35,5° (au-dessus du plancher -39,5°),
        // -46 + 2,5 = -43,5° (plafonné à -39,5°). Le GPU interpole entre -35,5° et -39,5° -> -37,5° au milieu ;
        // interpoler avant le plancher donnait (-38 - 46)/2 + 2,5 = -39,5°.
        let mut releve = [-30.0_f32; COLONNES];
        releve[0] = -38.0;
        releve[1] = -46.0;
        assert!((limite_avec_plancher(&releve, 0.0) - (-35.5)).abs() < 1e-6);
        assert!((limite_avec_plancher(&releve, 1.0 / COLONNES as f64) - (-39.5)).abs() < 1e-6);
        assert!((limite_avec_plancher(&releve, 0.5 / COLONNES as f64) - (-37.5)).abs() < 1e-6);
    }
}
