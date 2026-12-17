// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Mesures sur une photo par lancer de rayon sur le terrain.
//!
//! La caméra est à une hauteur connue au-dessus du sol. Un clic donne une direction (cap, élévation) ; on suit ce
//! rayon jusqu'à ce qu'il passe sous le terrain, décrit par un profil d'altitudes le long de la visée (MNT ou
//! service d'altimétrie). Sans profil, le sol est supposé plat et horizontal. On en déduit la position des points
//! au sol (utilisée par `points` pour toutes les mesures) et la hauteur d'un objet, pied puis sommet.
//!
//! La précision chute vite avec la distance (une erreur d'inclinaison de 0,5° déplace un point situé à 15 m de plus
//! d'un mètre) : réservé aux objets proches. Porté de `web-measures` (`py/core/ground.py`).

use std::fmt;

use geo::geodesie::LonLat;

use crate::repere::decaler;

/// Erreur d'inclinaison supposée (degrés) pour l'incertitude affichée.
pub const ERREUR_INCLINAISON_AFFICHEE: f64 = 0.5;
/// Longueur du profil de terrain et portée maximale d'une mesure, en mètres.
pub const DISTANCE_MAX: f64 = 60.0;
/// Écart de cap maximal entre le pied et le sommet d'un objet, en degrés.
pub const ECART_CAP_SOMMET_MAX: f64 = 45.0;

/// Profil de terrain : `(distance horizontale en m, altitude du terrain)`, trié, depuis 0 (sous la caméra).
pub type Profil = [(f64, f64)];

/// Clic inexploitable (le message est destiné à l'utilisateur).
#[derive(Clone, Debug, PartialEq)]
pub enum ErreurSol {
    /// Le rayon ne rencontre pas le terrain dans la portée maximale.
    PointHorsSol,
    PiedSommetPhotosDifferentes,
    SommetTropAcote,
    SommetSousPied,
}

impl fmt::Display for ErreurSol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PointHorsSol => write!(
                f,
                "Le point visé ne touche pas le sol dans les {DISTANCE_MAX:.0} m : cliquez sur le sol, plus près de la photo."
            ),
            Self::PiedSommetPhotosDifferentes => {
                write!(
                    f,
                    "Le pied et le sommet doivent être cliqués sur la même photo."
                )
            }
            Self::SommetTropAcote => {
                write!(
                    f,
                    "Le sommet est trop à côté du pied : cliquez-le au-dessus du pied."
                )
            }
            Self::SommetSousPied => {
                write!(
                    f,
                    "Le sommet est sous le pied : cliquez d'abord au pied, puis au sommet."
                )
            }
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
    /// Identifiant de la photo cliquée (le pied et le sommet d'un objet doivent avoir le même).
    pub photo: Option<String>,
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

/// Résultat de [`mesurer_hauteur`].
#[derive(Clone, Debug, PartialEq)]
pub struct MesureHauteur {
    /// Pied de l'objet.
    pub point: LonLat,
    /// Distance horizontale du pied à la caméra, en mètres.
    pub distance: f64,
    /// Hauteur de l'objet, en mètres.
    pub hauteur: f64,
    /// Écart maximal de la hauteur quand chaque élévation varie de ± [`ERREUR_INCLINAISON_AFFICHEE`] ;
    /// `None` si l'un des rayons déplacés ne touche plus le sol (infinie en Python).
    pub incertitude: Option<f64>,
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
            let s_touche = s_prec + (s - s_prec) * f_prec / (f_prec - f);
            let k = if s > s_prec {
                (s_touche - s_prec) / (s - s_prec)
            } else {
                0.0
            };
            let z_prec = z_camera + s_prec * pente - f_prec;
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

/// Direction d'un clic, pour la mesure de hauteur.
#[derive(Clone, Copy)]
struct Pointe {
    cap: f64,
    elevation: f64,
}

/// Hauteur d'un objet dont on connaît le pied et le sommet : sommet pris dans le plan vertical face à la caméra
/// qui passe par le pied.
fn hauteur_objet(
    profil: &Profil,
    hauteur_camera: f64,
    pied: Pointe,
    sommet: Pointe,
) -> Result<f64, ErreurSol> {
    let (s, z_sol) = intersecter(profil, hauteur_camera, pied.elevation)?;
    let ecart_cap = (sommet.cap - pied.cap + 540.0).rem_euclid(360.0) - 180.0;
    if ecart_cap.abs() > ECART_CAP_SOMMET_MAX {
        return Err(ErreurSol::SommetTropAcote);
    }
    let portee = s / ecart_cap.to_radians().cos(); // distance horizontale jusqu'au plan
    let z_haut = profil[0].1 + hauteur_camera + portee * sommet.elevation.to_radians().tan();
    Ok(z_haut - z_sol)
}

/// Écart maximal de la hauteur quand chaque élévation varie de ±[`ERREUR_INCLINAISON_AFFICHEE`] ; `None` si un
/// rayon déplacé ne touche plus le sol.
fn ecart_hauteur(
    profil: &Profil,
    hauteur_camera: f64,
    pied: Pointe,
    sommet: Pointe,
    reference: f64,
) -> Option<f64> {
    let mut pire = 0.0_f64;
    for signe in [-1.0, 1.0] {
        let decale = Pointe {
            elevation: pied.elevation + signe * ERREUR_INCLINAISON_AFFICHEE,
            ..pied
        };
        let h = hauteur_objet(profil, hauteur_camera, decale, sommet).ok()?;
        pire = pire.max((h - reference).abs());
    }
    for signe in [-1.0, 1.0] {
        let decale = Pointe {
            elevation: sommet.elevation + signe * ERREUR_INCLINAISON_AFFICHEE,
            ..sommet
        };
        let h = hauteur_objet(profil, hauteur_camera, pied, decale).ok()?;
        pire = pire.max((h - reference).abs());
    }
    Some(pire)
}

/// Hauteur d'un objet : clic au pied (au sol) puis au sommet, sur la même photo.
///
/// Le sommet est pris dans le plan vertical face à la caméra qui passe par le pied : pour un objet fin (poteau),
/// c'est à la même distance que le pied ; pour un mur face à la caméra, le sommet peut être cliqué un peu de côté.
/// Même modèle que `points` (plan vertical face à la caméra). Le profil est celui du clic du pied.
pub fn mesurer_hauteur(
    hauteur_camera: f64,
    pied: &Clic,
    sommet: &Clic,
) -> Result<MesureHauteur, ErreurSol> {
    if pied.photo != sommet.photo {
        return Err(ErreurSol::PiedSommetPhotosDifferentes);
    }
    let profil = pied.profil_ou_plat();
    let pointe_pied = Pointe {
        cap: pied.cap,
        elevation: pied.elevation,
    };
    let pointe_sommet = Pointe {
        cap: sommet.cap,
        elevation: sommet.elevation,
    };
    let (distance, _) = intersecter(&profil, hauteur_camera, pied.elevation)?;
    let point = decaler(pied.position, pied.cap, distance);
    let hauteur = hauteur_objet(&profil, hauteur_camera, pointe_pied, pointe_sommet)?;
    if hauteur <= 0.0 {
        return Err(ErreurSol::SommetSousPied);
    }
    Ok(MesureHauteur {
        point,
        distance,
        hauteur,
        incertitude: ecart_hauteur(&profil, hauteur_camera, pointe_pied, pointe_sommet, hauteur),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIJON: LonLat = LonLat {
        lon: 5.0415,
        lat: 47.3220,
    };

    /// Élévation (degrés) d'un point situé `haut` m plus haut que la caméra, à `distance` m.
    fn elevation_vers(haut: f64, distance: f64) -> f64 {
        haut.atan2(distance).to_degrees()
    }

    fn clic(elevation: f64, cap: f64, photo: &str) -> Clic {
        Clic {
            position: DIJON,
            cap,
            elevation,
            photo: Some(photo.to_string()),
            profil: None,
        }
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
    fn poteau() {
        let pied = clic(elevation_vers(-2.0, 10.0), 45.0, "p1");
        let sommet = clic(elevation_vers(3.0, 10.0), 45.0, "p1");
        let mesure = mesurer_hauteur(2.0, &pied, &sommet).unwrap();
        assert!((mesure.hauteur - 5.0).abs() < 1e-6);
        assert!((mesure.distance - 10.0).abs() < 1e-6);
        assert!(mesure.incertitude.unwrap() > 0.0);
    }

    #[test]
    fn mur_clique_de_cote() {
        // Sommet à 20° de côté, sur le plan vertical face à la caméra passant par le pied
        let portee = 10.0 / 20.0_f64.to_radians().cos();
        let pied = clic(elevation_vers(-2.0, 10.0), 45.0, "p1");
        let sommet = clic(elevation_vers(3.0, portee), 65.0, "p1");
        let mesure = mesurer_hauteur(2.0, &pied, &sommet).unwrap();
        assert!((mesure.hauteur - 5.0).abs() < 1e-6);
    }

    #[test]
    fn erreurs_de_mesure() {
        let pied = clic(elevation_vers(-2.0, 10.0), 45.0, "p1");
        let erreur = |sommet: Clic| mesurer_hauteur(2.0, &pied, &sommet).unwrap_err();
        assert_eq!(
            erreur(clic(10.0, 45.0, "p2")),
            ErreurSol::PiedSommetPhotosDifferentes
        );
        assert_eq!(erreur(clic(-20.0, 45.0, "p1")), ErreurSol::SommetSousPied);
        assert_eq!(erreur(clic(10.0, 150.0, "p1")), ErreurSol::SommetTropAcote);
    }

    #[test]
    fn incertitude_absente_quand_un_rayon_perd_le_sol() {
        // Pied à 55 m : avec 0,5° de moins en inclinaison, le rayon dépasse la portée de 60 m
        let pied = clic(elevation_vers(-2.0, 55.0), 45.0, "p1");
        let sommet = clic(5.0, 45.0, "p1");
        assert_eq!(
            mesurer_hauteur(2.0, &pied, &sommet).unwrap().incertitude,
            None
        );
    }

    #[test]
    fn messages_comme_en_python() {
        assert_eq!(
            ErreurSol::PointHorsSol.to_string(),
            "Le point visé ne touche pas le sol dans les 60 m : cliquez sur le sol, plus près de la photo."
        );
    }
}
