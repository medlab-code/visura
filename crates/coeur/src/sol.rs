// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Mesures sur une photo par lancer de rayon sur le terrain.
//!
//! La caméra est à une hauteur connue au-dessus du sol. Un clic donne une direction (cap, élévation) ; on suit ce
//! rayon jusqu'à ce qu'il passe sous le terrain, décrit par un profil d'altitudes le long de la visée (MNT ou
//! service d'altimétrie). Sans profil, le sol est supposé plat et horizontal. On en déduit la position des points
//! au sol (utilisée par `points` pour toutes les mesures).
//!
//! La précision chute vite avec la distance (une erreur d'inclinaison de 0,5° déplace un point situé à 15 m de plus
//! d'un mètre) : réservé aux objets proches. Porté de `web-measures` (`py/core/ground.py`).

use std::fmt;

use geo::geodesie::LonLat;

/// Longueur du profil de terrain et portée maximale d'une mesure, en mètres.
pub const DISTANCE_MAX: f64 = 60.0;
/// Profil de terrain : `(distance horizontale en m, altitude du terrain)`, trié, depuis 0 (sous la caméra).
pub type Profil = [(f64, f64)];

/// Clic inexploitable (le message est destiné à l'utilisateur).
#[derive(Clone, Debug, PartialEq)]
pub enum ErreurSol {
    /// Le rayon ne rencontre pas le terrain dans la portée maximale.
    PointHorsSol,
}

impl fmt::Display for ErreurSol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PointHorsSol => write!(
                f,
                "Le point visé ne touche pas le sol dans les {DISTANCE_MAX:.0} m : cliquez sur le sol, plus près de la photo."
            ),
        }
    }
}

impl std::error::Error for ErreurSol {}

/// Clic sur une photo : position de la photo, direction visée (degrés) et profil de terrain dans cette direction.
#[derive(Clone, Debug, PartialEq)]
pub struct Clic {
    pub position: LonLat,
    /// Cap de la visée, en degrés (0 = nord, sens horaire).
    pub cap: f64,
    /// Élévation de la visée, en degrés au-dessus de l'horizontale.
    pub elevation: f64,
    /// Profil de terrain ; `None` (ou vide) : sol plat.
    pub profil: Option<Vec<(f64, f64)>>,
}

impl Clic {
    /// Profil du clic, ou sol plat s'il n'en a pas.
    pub fn profil_ou_plat(&self) -> Vec<(f64, f64)> {
        match &self.profil {
            Some(profil) if !profil.is_empty() => profil.clone(),
            _ => profil_plat(),
        }
    }
}

/// Profil d'un sol plat et horizontal (altitude relative 0).
pub fn profil_plat() -> Vec<(f64, f64)> {
    vec![(0.0, 0.0), (DISTANCE_MAX, 0.0)]
}

/// Premier point où le rayon passe sous le terrain : `(distance, altitude du sol)`.
///
/// Le terrain est linéaire entre deux échantillons : l'intersection y est exacte. Un profil vide ne touche jamais
/// le sol.
pub fn intersecter(
    profil: &Profil,
    hauteur_camera: f64,
    elevation: f64,
) -> Result<(f64, f64), ErreurSol> {
    let Some(&(s0, z0)) = profil.first() else {
        return Err(ErreurSol::PointHorsSol);
    };
    let z_camera = z0 + hauteur_camera;
    let pente = elevation.to_radians().tan();
    let (mut s_prec, mut f_prec) = (s0, hauteur_camera);
    for &(s, z) in &profil[1..] {
        let f = z_camera + s * pente - z; // hauteur du rayon au-dessus du terrain
        if f <= 0.0 {
            let z_prec = z_camera + s_prec * pente - f_prec;
            if (f_prec - f).abs() <= 1e-12 {
                return Ok((s_prec, z_prec));
            }
            let s_touche = s_prec + (s - s_prec) * f_prec / (f_prec - f);
            let k = if s > s_prec {
                (s_touche - s_prec) / (s - s_prec)
            } else {
                0.0
            };
            return Ok((s_touche, z_prec + k * (z - z_prec)));
        }
        (s_prec, f_prec) = (s, f);
    }
    Err(ErreurSol::PointHorsSol)
}

/// Profil décalé verticalement pour que le sol sous la caméra soit à `altitude_sol`.
///
/// Le profil d'un clic est la droite de pente du terrain dans la direction visée : son altitude sous la caméra
/// varie d'une direction à l'autre (quelques décimètres). Tous les clics d'une même photo doivent partir de la même
/// caméra : sinon chaque point est calculé depuis une hauteur différente, ce qui fausse les dénivelés et décale son
/// repère dans la visionneuse. `altitude_sol` à `None` : profil inchangé.
pub fn ancrer(profil: &Profil, altitude_sol: Option<f64>) -> Vec<(f64, f64)> {
    let Some(altitude) = altitude_sol else {
        return profil.to_vec();
    };
    let dz = altitude - profil.first().map_or(0.0, |&(_, z)| z);
    profil.iter().map(|&(s, z)| (s, z + dz)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Élévation (degrés) d'un point situé `haut` m plus haut que la caméra, à `distance` m.
    fn elevation_vers(haut: f64, distance: f64) -> f64 {
        haut.atan2(distance).to_degrees()
    }

    #[test]
    fn sol_plat() {
        for distance in [2.0, 10.0, 35.0] {
            let (s, z) = intersecter(&profil_plat(), 2.0, elevation_vers(-2.0, distance)).unwrap();
            assert!((s - distance).abs() < 1e-6);
            assert!(z.abs() < 1e-6);
        }
    }

    #[test]
    fn pente_de_10_pour_cent() {
        let profil = [(0.0, 100.0), (60.0, 106.0)];
        let (s, z) = intersecter(&profil, 2.0, 0.0).unwrap(); // visée horizontale à 102 m
        assert!((s - 20.0).abs() < 1e-6);
        assert!((z - 102.0).abs() < 1e-6);
    }

    #[test]
    fn profil_brise_talus_de_3_m() {
        let profil = [(0.0, 0.0), (10.0, 0.0), (20.0, 3.0), (60.0, 3.0)];
        let (s, z) = intersecter(&profil, 2.0, 0.0).unwrap();
        assert!((s - (10.0 + 10.0 * 2.0 / 3.0)).abs() < 1e-6);
        assert!((z - 2.0).abs() < 1e-6);
    }

    #[test]
    fn profil_ancre() {
        let profil = [(0.0, 100.4), (60.0, 106.4)];
        let attendu = [(0.0, 100.0), (60.0, 106.0)];
        for (a, b) in ancrer(&profil, Some(100.0)).iter().zip(attendu) {
            assert!((a.1 - b.1).abs() < 1e-9 && a.0 == b.0);
        }
        assert_eq!(ancrer(&profil, None), profil.to_vec());
    }

    #[test]
    fn pas_de_sol() {
        let erreur = Err(ErreurSol::PointHorsSol);
        assert_eq!(intersecter(&profil_plat(), 2.0, 5.0), erreur);
        let trop_loin = elevation_vers(-2.0, DISTANCE_MAX + 10.0);
        assert_eq!(intersecter(&profil_plat(), 2.0, trop_loin), erreur);
        assert_eq!(intersecter(&[], 2.0, -10.0), erreur);
    }

    #[test]
    fn camera_a_hauteur_nulle_sans_nan() {
        let (s, z) = intersecter(&profil_plat(), 0.0, 0.0).expect("contact immédiat");
        assert!(s.is_finite() && z.is_finite());
        assert_eq!((s, z), (0.0, 0.0));
    }

    #[test]
    fn messages_comme_en_python() {
        assert_eq!(
            ErreurSol::PointHorsSol.to_string(),
            "Le point visé ne touche pas le sol dans les 60 m : cliquez sur le sol, plus près de la photo."
        );
    }
}
