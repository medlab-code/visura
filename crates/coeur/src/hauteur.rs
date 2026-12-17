// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Hauteur d'un objet dont le pied est un point triangulé.
//!
//! Le pied est posé sur la visée du pied, à la profondeur du point triangulé ; le sommet est dans le plan vertical
//! du pied, face à la photo. Avec des directions redressées (inclinaison corrigée), la hauteur vaut
//! `d · (tan(e_sommet) / cos(cap_sommet − cap_pied) − tan(e_pied))`, où `d` est la distance de la photo au pied.
//!
//! Porté de `web-measures` : `py/core/measures.py` (classe `Measure`, genre « height », calée par `anchor`),
//! `Session._foot_anchor` et `Session._vertical_line` (`py/core/session.py`), sans la partie calage de cette dernière.

use std::fmt;

use geo::geodesie::LonLat;

use crate::inclinaison::{redresser, verticale_depuis_composantes};
use crate::points::{ErreurPoints, Vecteur, direction, plan_face_camera, sur_le_plan};
use crate::repere::{PointLocal, vers_geographique, vers_local};
use crate::sol::Clic;
use crate::triangulation::ERREUR_POINTE;

/// Au-delà, la mesure est refusée : incertitude maximale, en fraction de la valeur (`MAX_RELATIVE_UNCERTAINTY`,
/// `py/core/measures.py` : 1,5 et non 1, car un objet à 5 m sans calage a déjà une incertitude d'environ 0,8 fois sa
/// valeur).
pub const INCERTITUDE_RELATIVE_MAX: f64 = 1.5;
/// Élévation maximale du sommet, en degrés (`MAX_TOP_ELEVATION` : près du zénith, la tangente fait exploser la hauteur).
pub const ELEVATION_SOMMET_MAX: f64 = 80.0;
/// Profondeur minimale (m) du point triangulé le long de la visée du pied ; en dessous, le point lui-même sert de
/// pied (`Session._foot_anchor`).
const PROFONDEUR_MIN: f64 = 0.5;
/// Élévation maximale (valeur absolue, degrés) de la verticale du pied (`Session._vertical_line`).
const ELEVATION_VERTICALE_MAX: f64 = 89.0;

/// Direction redressée (inclinaison corrigée), en degrés.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Direction {
    /// Cap absolu (0 = nord, sens horaire).
    pub cap: f64,
    /// Élévation au-dessus de l'horizontale.
    pub elevation: f64,
}

/// Hauteur mesurée.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hauteur {
    /// Hauteur du sommet au-dessus du pied (m).
    pub valeur: f64,
    /// Incertitude (m), `None` si elle n'est pas calculable.
    pub incertitude: Option<f64>,
    /// Distance horizontale de la photo au pied (m).
    pub distance: f64,
}

/// Mesure refusée.
#[derive(Clone, Debug, PartialEq)]
pub enum ErreurHauteur {
    SommetSousLePied,
    SommetTropHaut,
    TropImprecise {
        incertitude: f64,
        valeur: f64,
    },
    /// Le sommet ne se place pas dans le plan vertical du pied.
    Plan(ErreurPoints),
}

/// Nombre à la française (virgule décimale), deux décimales.
fn francais(x: f64) -> String {
    format!("{x:.2}").replace('.', ",")
}

impl fmt::Display for ErreurHauteur {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SommetSousLePied => write!(
                f,
                "Le sommet est sous le pied : placez le curseur plus haut."
            ),
            Self::SommetTropHaut => write!(
                f,
                "Sommet trop près de la verticale : mesurez depuis une photo plus éloignée de l'objet."
            ),
            Self::TropImprecise {
                incertitude,
                valeur,
            } => write!(
                f,
                "Mesure trop imprécise (±{} m pour {} m) : visez depuis une photo plus proche ou mieux placée.",
                francais(*incertitude),
                francais(*valeur)
            ),
            Self::Plan(erreur) => erreur.fmt(f),
        }
    }
}

impl std::error::Error for ErreurHauteur {}

/// Position du pied dans le repère local de la photo : sur la visée du pied, à la profondeur du point triangulé ;
/// le point lui-même si cette profondeur est inférieure à 0,5 m (`Session._foot_anchor`).
fn pied_cale(photo: LonLat, cap_pied: f64, point: LonLat) -> PointLocal {
    let p = vers_local(point, photo);
    let a = cap_pied.to_radians();
    let profondeur = p.est * a.sin() + p.nord * a.cos();
    if profondeur < PROFONDEUR_MIN {
        return p;
    }
    PointLocal {
        est: profondeur * a.sin(),
        nord: profondeur * a.cos(),
    }
}

/// Distance horizontale (m) de la photo au pied calé sur le point triangulé : sa profondeur le long de la visée du
/// pied, ou sa distance directe s'il est à moins de 0,5 m de profondeur.
pub fn distance_du_pied(photo: LonLat, cap_pied: f64, point: LonLat) -> f64 {
    let p = pied_cale(photo, cap_pied, point);
    p.est.hypot(p.nord)
}

/// Pied et sommet vus de la photo : leurs directions, et leurs positions horizontales (repère local de la photo).
#[derive(Clone, Copy)]
struct Scene {
    photo: LonLat,
    pied: Direction,
    sommet: Direction,
    position_pied: PointLocal,
    position_sommet: PointLocal,
}

/// Sommet visé sur le plan vertical du pied, face à la photo : sa position horizontale.
fn sommet_sur_le_plan(
    photo: LonLat,
    position_pied: PointLocal,
    sommet: Direction,
) -> Result<PointLocal, ErreurPoints> {
    let origine: Vecteur = [0.0, 0.0, 0.0];
    let plan = plan_face_camera(origine, [position_pied.est, position_pied.nord, 0.0])?;
    let clic = Clic {
        position: photo,
        cap: sommet.cap,
        elevation: sommet.elevation,
        profil: None,
    };
    let (p, _) = sur_le_plan(&clic, 0.0, photo, &plan, Some(0.0))?;
    Ok(PointLocal {
        est: p[0],
        nord: p[1],
    })
}

/// Altitude (m) au-dessus de la caméra d'un point à la position horizontale `position`, vu dans la direction `d`.
fn altitude_relative(d: Direction, position: PointLocal) -> f64 {
    let u = direction(d.cap, d.elevation);
    position.est.hypot(position.nord) * u[2] / u[0].hypot(u[1]).max(1e-9)
}

impl Scene {
    /// Hauteur du sommet, avec les positions du pied et du sommet de la scène. Le sommet doit aussi se placer sur le
    /// plan du pied (c'est ce qui échoue quand la visée devient trop rasante ou lointaine).
    fn hauteur(&self) -> Result<f64, ErreurHauteur> {
        sommet_sur_le_plan(self.photo, self.position_pied, self.sommet)
            .map_err(ErreurHauteur::Plan)?;
        let valeur = altitude_relative(self.sommet, self.position_sommet)
            - altitude_relative(self.pied, self.position_pied);
        if valeur <= 0.0 {
            return Err(ErreurHauteur::SommetSousLePied);
        }
        Ok(valeur)
    }

    /// Même scène, avec les deux positions déplacées de `(est, nord)` mètres.
    fn deplacee(&self, est: f64, nord: f64) -> Self {
        let deplacer = |p: PointLocal| {
            // Chaque point est décalé dans son propre repère, comme `triangulation._geographic` du Python
            let geo = vers_geographique(p, self.photo);
            vers_local(vers_geographique(PointLocal { est, nord }, geo), self.photo)
        };
        Self {
            position_pied: deplacer(self.position_pied),
            position_sommet: deplacer(self.position_sommet),
            ..*self
        }
    }

    /// Même scène vue par une caméra penchée en plus de `avant`° vers l'avant (nord) et `droite`° vers la droite
    /// (est), commune au pied et au sommet (`Measure._tilted_clicks`).
    fn penchee(&self, avant: f64, droite: f64) -> Self {
        let verticale = verticale_depuis_composantes(avant, droite, 0.0);
        let redresse = |d: Direction| {
            let (cap, elevation) = redresser(verticale, d.cap, d.elevation);
            Direction { cap, elevation }
        };
        Self {
            pied: redresse(self.pied),
            sommet: redresse(self.sommet),
            ..*self
        }
    }
}

/// Plus grand écart à `valeur` des deux variantes d'une source d'erreur ; `None` si l'une échoue.
fn ecart_max(valeur: f64, variantes: [Scene; 2]) -> Option<f64> {
    let mut pire: f64 = 0.0;
    for variante in variantes {
        pire = pire.max((variante.hauteur().ok()? - valeur).abs());
    }
    Some(pire)
}

/// Incertitude de la hauteur (`Measure._spread` d'une mesure calée) : somme quadratique des écarts maximaux à ±1
/// écart-type de chaque source d'erreur indépendante. La hauteur de caméra est sans effet (elle s'annule entre le pied
/// et le sommet). `None` si la position du point est inconnue ou si l'une des variantes échoue.
fn incertitude(
    scene: &Scene,
    valeur: f64,
    incertitude_point: Option<f64>,
    sigma_inclinaison: f64,
) -> Option<f64> {
    let sigma_point = incertitude_point?;
    let signes = [-1.0, 1.0];
    let mut sources: Vec<[Scene; 2]> = Vec::new();
    // Inclinaison de la photo, commune au pied et au sommet : tangage (nord) puis roulis (est)
    sources.push(signes.map(|s| scene.penchee(s * sigma_inclinaison, 0.0)));
    sources.push(signes.map(|s| scene.penchee(0.0, s * sigma_inclinaison)));
    // Pointé du pied puis du sommet : élévation, puis cap (sans effet sur la valeur, mais il peut la rendre impossible)
    sources.push(signes.map(|s| {
        let mut v = *scene;
        v.pied.elevation += s * ERREUR_POINTE;
        v
    }));
    sources.push(signes.map(|s| {
        let mut v = *scene;
        v.pied.cap += s * ERREUR_POINTE;
        v
    }));
    sources.push(signes.map(|s| {
        let mut v = *scene;
        v.sommet.elevation += s * ERREUR_POINTE;
        v
    }));
    sources.push(signes.map(|s| {
        let mut v = *scene;
        v.sommet.cap += s * ERREUR_POINTE;
        v
    }));
    // Position du point triangulé : le pied et le sommet se déplacent ensemble (est, puis nord)
    sources.push(signes.map(|s| scene.deplacee(s * sigma_point, 0.0)));
    sources.push(signes.map(|s| scene.deplacee(0.0, s * sigma_point)));
    let mut somme_des_carres = 0.0;
    for variantes in sources {
        let ecart = ecart_max(valeur, variantes)?;
        somme_des_carres += ecart * ecart;
    }
    Some(somme_des_carres.sqrt())
}

/// Hauteur d'un objet vu de `photo`.
///
/// - `pied`, `sommet` : directions redressées du pied et du sommet, visées depuis la photo ;
/// - `point` : point triangulé au pied de l'objet, d'incertitude `incertitude_point` (m) si elle est connue ;
/// - `sigma_inclinaison` : incertitude (degrés) de l'inclinaison de la photo (2° sans calage).
///
/// Les refus sont ceux du Python, dans le même ordre : sommet trop haut, sommet impossible à placer, sommet sous le
/// pied, mesure trop imprécise.
pub fn mesurer(
    photo: LonLat,
    pied: Direction,
    sommet: Direction,
    point: LonLat,
    incertitude_point: Option<f64>,
    sigma_inclinaison: f64,
) -> Result<Hauteur, ErreurHauteur> {
    if sommet.elevation > ELEVATION_SOMMET_MAX {
        return Err(ErreurHauteur::SommetTropHaut);
    }
    let position_pied = pied_cale(photo, pied.cap, point);
    let position_sommet =
        sommet_sur_le_plan(photo, position_pied, sommet).map_err(ErreurHauteur::Plan)?;
    let scene = Scene {
        photo,
        pied,
        sommet,
        position_pied,
        position_sommet,
    };
    let valeur = scene.hauteur()?;
    let incertitude = incertitude(&scene, valeur, incertitude_point, sigma_inclinaison);
    if let Some(u) = incertitude
        && u > INCERTITUDE_RELATIVE_MAX * valeur
    {
        return Err(ErreurHauteur::TropImprecise {
            incertitude: u,
            valeur,
        });
    }
    Ok(Hauteur {
        valeur,
        incertitude,
        distance: position_pied.est.hypot(position_pied.nord),
    })
}

/// Altitude (m) du pied au-dessus de la caméra, sur la verticale du pied à la distance `distance`.
fn altitude_du_pied(pied: Direction, distance: f64) -> f64 {
    let elevation = pied
        .elevation
        .clamp(-ELEVATION_VERTICALE_MAX, ELEVATION_VERTICALE_MAX);
    distance * elevation.to_radians().tan()
}

/// Direction, vue de la photo, du point de la verticale du pied situé `h` mètres au-dessus de lui
/// (`Session._vertical_line`, `at`). `distance` : distance horizontale de la photo au pied.
pub fn direction_a_la_hauteur(pied: Direction, distance: f64, h: f64) -> Direction {
    Direction {
        cap: pied.cap,
        elevation: (altitude_du_pied(pied, distance) + h)
            .atan2(distance)
            .to_degrees(),
    }
}

/// Hauteur (m) au-dessus du pied d'une direction d'élévation `elevation` : inverse de [`direction_a_la_hauteur`]
/// (`Session._vertical_line`, `height_of`).
pub fn hauteur_de_la_direction(pied: Direction, distance: f64, elevation: f64) -> f64 {
    let elevation = elevation.clamp(-ELEVATION_VERTICALE_MAX, ELEVATION_VERTICALE_MAX);
    distance * elevation.to_radians().tan() - altitude_du_pied(pied, distance)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHOTO: LonLat = LonLat {
        lon: 5.0415,
        lat: 47.322,
    };

    fn pied_et_sommet(
        cap: f64,
        distance: f64,
        hauteur_camera: f64,
        h: f64,
    ) -> (Direction, Direction) {
        let elevation = |z: f64| z.atan2(distance).to_degrees();
        (
            Direction {
                cap,
                elevation: elevation(-hauteur_camera),
            },
            Direction {
                cap,
                elevation: elevation(h - hauteur_camera),
            },
        )
    }

    fn point_a(cap: f64, distance: f64) -> LonLat {
        crate::repere::decaler(PHOTO, cap, distance)
    }

    /// Un poteau de 4 m à 12 m, vu de face par une caméra à 2 m : la hauteur est exacte.
    #[test]
    fn poteau_vu_de_face() {
        let (pied, sommet) = pied_et_sommet(70.0, 12.0, 2.0, 4.0);
        let h = mesurer(PHOTO, pied, sommet, point_a(70.0, 12.0), Some(0.05), 0.3).unwrap();
        assert!((h.valeur - 4.0).abs() < 1e-6, "{h:?}");
        assert!((h.distance - 12.0).abs() < 1e-6);
        assert!(h.incertitude.unwrap() > 0.0);
    }

    /// Sommet visé un peu de côté : la hauteur se lit sur le plan vertical du pied (d / cos de l'écart de cap).
    #[test]
    fn sommet_de_cote() {
        let (pied, mut sommet) = pied_et_sommet(0.0, 10.0, 2.0, 5.0);
        let ecart: f64 = 3.0;
        sommet.cap = ecart;
        sommet.elevation = (3.0 / (10.0 / ecart.to_radians().cos()))
            .atan()
            .to_degrees();
        let h = mesurer(PHOTO, pied, sommet, point_a(0.0, 10.0), Some(0.05), 0.3).unwrap();
        assert!((h.valeur - 5.0).abs() < 1e-9, "{h:?}");
    }

    /// Un point triangulé à côté de la visée du pied : la distance est sa profondeur le long de cette visée.
    #[test]
    fn distance_le_long_de_la_visee() {
        let de_cote = vers_geographique(
            PointLocal {
                est: 3.0,
                nord: 10.0,
            },
            PHOTO,
        );
        assert!((distance_du_pied(PHOTO, 0.0, de_cote) - 10.0).abs() < 1e-6);
        // Moins de 0,5 m de profondeur : le point lui-même
        let derriere = vers_geographique(
            PointLocal {
                est: 3.0,
                nord: 0.2,
            },
            PHOTO,
        );
        assert!((distance_du_pied(PHOTO, 0.0, derriere) - 3.0f64.hypot(0.2)).abs() < 1e-6);
    }

    #[test]
    fn refus() {
        let (pied, sommet) = pied_et_sommet(0.0, 10.0, 2.0, 4.0);
        let point = point_a(0.0, 10.0);
        let dessous = Direction {
            elevation: pied.elevation - 1.0,
            ..sommet
        };
        assert_eq!(
            mesurer(PHOTO, pied, dessous, point, None, 0.3),
            Err(ErreurHauteur::SommetSousLePied)
        );
        let zenith = Direction {
            elevation: 80.5,
            ..sommet
        };
        assert_eq!(
            mesurer(PHOTO, pied, zenith, point, None, 0.3),
            Err(ErreurHauteur::SommetTropHaut)
        );
        // Sommet visé derrière la photo : derrière le plan
        let derriere = Direction {
            cap: 180.0,
            ..sommet
        };
        assert_eq!(
            mesurer(PHOTO, pied, derriere, point, None, 0.3),
            Err(ErreurHauteur::Plan(ErreurPoints::DerriereLePlan))
        );
    }

    #[test]
    fn incertitude_inconnue_sans_celle_du_point() {
        let (pied, sommet) = pied_et_sommet(0.0, 10.0, 2.0, 4.0);
        let h = mesurer(PHOTO, pied, sommet, point_a(0.0, 10.0), None, 0.3).unwrap();
        assert_eq!(h.incertitude, None);
    }

    #[test]
    fn verticale_et_son_inverse() {
        let (pied, _) = pied_et_sommet(30.0, 15.0, 2.0, 4.0);
        let d = direction_a_la_hauteur(pied, 15.0, 4.0);
        assert_eq!(d.cap, 30.0);
        let (_, sommet) = pied_et_sommet(30.0, 15.0, 2.0, 4.0);
        assert!((d.elevation - sommet.elevation).abs() < 1e-9);
        assert!((hauteur_de_la_direction(pied, 15.0, d.elevation) - 4.0).abs() < 1e-9);
        // Le pied lui-même : hauteur nulle
        assert!(hauteur_de_la_direction(pied, 15.0, pied.elevation).abs() < 1e-9);
        // Élévations bornées à ±89°
        let zenith = direction_a_la_hauteur(pied, 1.0, 1e6);
        assert!(zenith.elevation <= 90.0);
        assert_eq!(
            hauteur_de_la_direction(pied, 15.0, 90.0),
            hauteur_de_la_direction(pied, 15.0, 89.0)
        );
    }

    #[test]
    fn plan_trop_proche_de_la_camera() {
        let (pied, sommet) = pied_et_sommet(0.0, 0.05, 2.0, 2.1);
        let point = point_a(0.0, 0.05);
        assert_eq!(
            mesurer(PHOTO, pied, sommet, point, None, 0.3),
            Err(ErreurHauteur::Plan(ErreurPoints::TropProcheDeLaCamera))
        );
    }

    #[test]
    fn affichage_des_refus() {
        let e = ErreurHauteur::TropImprecise {
            incertitude: 1.234,
            valeur: 0.5,
        };
        assert_eq!(
            e.to_string(),
            "Mesure trop imprécise (±1,23 m pour 0,50 m) : visez depuis une photo plus proche ou mieux placée."
        );
    }
}
