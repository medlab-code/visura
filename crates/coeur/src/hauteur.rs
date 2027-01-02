// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Hauteur d'un objet dont le pied est un point triangulé.
//!
//! Le pied est posé sur la visée du pied, à la profondeur du point triangulé ; le sommet est dans le plan vertical
//! du pied, face à la photo. Avec des directions redressées (inclinaison corrigée), la hauteur vaut
//! `d · (tan(e_sommet) / cos(cap_sommet − cap_pied) − tan(e_pied))`, où `d` est la distance de la photo au pied.
//!
//! La droite de mesure est verticale (axe 0) ou inclinée de `axe` degrés autour du pied, vers la droite vue de la
//! photo (positif) ou vers la gauche, pour suivre un objet penché. L'objet est supposé dans le plan vertical du pied
//! face à la photo : une inclinaison vers la photo ou en arrière ne se voit pas. La valeur est alors la longueur entre
//! le pied et le sommet, projetée sur la droite.
//!
//! Porté de `web-measures` : `py/core/measures.py` (classe `Measure`, genre « height », calée par `anchor`),
//! `Session._foot_anchor` et `Session._vertical_line` (`py/core/session.py`), sans la partie calage de cette dernière.

use serde::{Deserialize, Serialize};
use std::fmt;

use geo::geodesie::LonLat;

use crate::dessus::incertitude::ECARTS_TYPES_AFFICHES;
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
/// Bornes de la hauteur d'un sommet (m).
pub const SOMMET_MIN: f64 = 0.05;
pub const SOMMET_MAX: f64 = 12.0;
/// Le pied se règle de −2 à +2 m.
pub const PIED_MAX: f64 = 2.0;
/// Écart minimal (m) entre deux curseurs voisins : le pied et le plus bas sommet, ou deux sommets.
pub const ECART_CURSEURS: f64 = 0.05;
/// Profondeur minimale (m) du point triangulé le long de la visée du pied ; en dessous, le point lui-même sert de
/// pied (`Session._foot_anchor`).
const PROFONDEUR_MIN: f64 = 0.5;
/// Élévation maximale et écart de cap maximal (valeur absolue, degrés) de la droite du pied (`Session._vertical_line`
/// pour l'élévation).
const ANGLE_VERTICAL_MAX: f64 = 89.0;

/// Direction redressée (inclinaison corrigée), en degrés.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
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
    /// Incertitude (m, un écart-type), `None` si elle n'est pas calculable. À l'écran et à l'export :
    /// [`Hauteur::incertitude_affichee`].
    pub incertitude: Option<f64>,
    /// Distance horizontale de la photo au pied (m).
    pub distance: f64,
}

impl Hauteur {
    /// Incertitude à montrer (m) : [`ECARTS_TYPES_AFFICHES`] écarts-types, comme les largeurs et les longueurs.
    pub fn incertitude_affichee(&self) -> Option<f64> {
        self.incertitude
            .map(|incertitude| ECARTS_TYPES_AFFICHES * incertitude)
    }
}

/// Mesure refusée.
#[derive(Clone, Debug, PartialEq)]
pub enum ErreurHauteur {
    SommetSousLePied,
    SommetTropHaut,
    TropImprecise {
        /// Un écart-type (m) ; le message en montre [`ECARTS_TYPES_AFFICHES`].
        incertitude: f64,
        valeur: f64,
    },
    /// Le sommet ne se place pas dans le plan vertical du pied.
    Plan(ErreurPoints),
}

/// Hauteur (m) permise à un curseur de sommet visé à `h`, parmi les sommets posés de hauteurs `poses` (dans l'ordre de
/// la saisie). `indice < poses.len()` : un sommet posé, qui reste entre ses voisins, à [`ECART_CURSEURS`] d'eux ;
/// `indice == poses.len()` : le curseur en attente, qui peut passer par-dessus les autres mais pas se poser à moins de
/// [`ECART_CURSEURS`] d'un sommet posé. Toujours entre [`SOMMET_MIN`] et [`SOMMET_MAX`].
pub fn hauteur_permise(h: f64, indice: usize, poses: &[f64]) -> f64 {
    let h = h.clamp(SOMMET_MIN, SOMMET_MAX);
    match poses.get(indice) {
        Some(&actuelle) => entre_les_voisins(h, actuelle, indice, poses),
        None => loin_des_poses(h, poses),
    }
}

/// `h` ramenée entre le voisin du dessous et celui du dessus du sommet posé d'indice `indice` (à la hauteur
/// `actuelle`), chacun à [`ECART_CURSEURS`] ; l'intervalle vide laisse le sommet où il est.
fn entre_les_voisins(h: f64, actuelle: f64, indice: usize, poses: &[f64]) -> f64 {
    let autres = || {
        poses
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != indice)
            .map(|(_, p)| *p)
    };
    let bas = autres()
        .filter(|p| *p <= actuelle)
        .max_by(f64::total_cmp)
        .map_or(SOMMET_MIN, |p| (p + ECART_CURSEURS).max(SOMMET_MIN));
    let haut = autres()
        .filter(|p| *p > actuelle)
        .min_by(f64::total_cmp)
        .map_or(SOMMET_MAX, |p| (p - ECART_CURSEURS).min(SOMMET_MAX));
    if bas > haut {
        return actuelle;
    }
    h.clamp(bas, haut)
}

/// `h` si elle est à [`ECART_CURSEURS`] de tous les sommets posés, sinon la place permise la plus proche : chaque sommet
/// posé à ± [`ECART_CURSEURS`], dans les bornes, et libre de tous les autres.
fn loin_des_poses(h: f64, poses: &[f64]) -> f64 {
    // La tolérance évite de refuser une place à exactement 5 cm à cause de l'arrondi.
    let est_libre = |c: f64| {
        (SOMMET_MIN..=SOMMET_MAX).contains(&c)
            && poses.iter().all(|p| (c - p).abs() >= ECART_CURSEURS - 1e-9)
    };
    if est_libre(h) {
        return h;
    }
    poses
        .iter()
        .flat_map(|p| [p - ECART_CURSEURS, p + ECART_CURSEURS])
        .filter(|c| est_libre(*c))
        .min_by(|a, b| (a - h).abs().total_cmp(&(b - h).abs()))
        .unwrap_or(h)
}

/// `h` bornée de −[`PIED_MAX`] à +[`PIED_MAX`] et au moins [`ECART_CURSEURS`] sous le plus bas des `sommets` (m).
pub fn hauteur_du_pied_permise(h: f64, sommets: &[f64]) -> f64 {
    let plus_bas = sommets.iter().copied().min_by(f64::total_cmp);
    let haut = plus_bas.map_or(PIED_MAX, |s| PIED_MAX.min(s - ECART_CURSEURS));
    h.clamp(-PIED_MAX, haut.max(-PIED_MAX))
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
                francais(ECARTS_TYPES_AFFICHES * incertitude),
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
    /// Inclinaison de la droite de mesure (degrés).
    axe: f64,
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
    /// Longueur du pied au sommet le long de la droite, avec les positions du pied et du sommet de la scène. Le
    /// sommet doit aussi se placer sur le plan du pied (c'est ce qui échoue quand la visée devient trop rasante ou
    /// lointaine).
    fn hauteur(&self) -> Result<f64, ErreurHauteur> {
        sommet_sur_le_plan(self.photo, self.position_pied, self.sommet)
            .map_err(ErreurHauteur::Plan)?;
        let denivele = altitude_relative(self.sommet, self.position_sommet)
            - altitude_relative(self.pied, self.position_pied);
        let axe = self.axe.to_radians();
        let valeur = denivele * axe.cos() + self.ecart_lateral() * axe.sin();
        if valeur <= 0.0 {
            return Err(ErreurHauteur::SommetSousLePied);
        }
        Ok(valeur)
    }

    /// Écart horizontal (m) du sommet au pied, positif vers la droite vue de la photo.
    fn ecart_lateral(&self) -> f64 {
        let (est, nord) = (self.position_pied.est, self.position_pied.nord);
        let norme = est.hypot(nord).max(1e-9);
        let (droite_est, droite_nord) = (nord / norme, -est / norme);
        (self.position_sommet.est - est) * droite_est
            + (self.position_sommet.nord - nord) * droite_nord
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
/// - `point` : point triangulé au pied de l'objet, d'incertitude `incertitude_point` (m) si elle est connue. Ici la photo
///   est fixe : c'est l'incertitude par rapport aux photos qu'il faut (`Triangulation::incertitude_relative`) ;
/// - `sigma_inclinaison` : incertitude (degrés) de l'inclinaison de la photo (2° sans calage) ;
/// - `axe` : inclinaison de la droite de mesure (degrés, 0 = verticale, positif vers la droite vue de la photo).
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
    axe: f64,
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
        axe,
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
        .clamp(-ANGLE_VERTICAL_MAX, ANGLE_VERTICAL_MAX);
    distance * elevation.to_radians().tan()
}

/// Écart de cap (degrés, dans ]−180, 180]) de `direction` au pied.
fn ecart_de_cap(pied: Direction, direction: Direction) -> f64 {
    let ecart = (direction.cap - pied.cap).rem_euclid(360.0);
    if ecart > 180.0 { ecart - 360.0 } else { ecart }
}

/// Point du plan vertical du pied vu dans `direction` : écart latéral (m, positif vers la droite) et altitude (m)
/// au-dessus de la caméra, pour un pied à la distance `distance`.
fn point_du_plan(pied: Direction, distance: f64, ecart_cap: f64, elevation: f64) -> (f64, f64) {
    let lateral = distance * ecart_cap.to_radians().tan();
    let elevation = elevation.clamp(-ANGLE_VERTICAL_MAX, ANGLE_VERTICAL_MAX);
    let altitude = distance.hypot(lateral) * elevation.to_radians().tan();
    (lateral, altitude - altitude_du_pied(pied, distance))
}

/// Direction, vue de la photo, du point de la droite situé `h` mètres du pied, le long d'une droite inclinée de
/// `axe` degrés (`Session._vertical_line`, `at`, pour `axe` = 0). `distance` : distance horizontale de la photo au pied.
pub fn direction_a_la_hauteur(pied: Direction, distance: f64, axe: f64, h: f64) -> Direction {
    let axe = axe.to_radians();
    let lateral = h * axe.sin();
    let altitude = altitude_du_pied(pied, distance) + h * axe.cos();
    let mut cap = pied.cap + lateral.atan2(distance).to_degrees();
    if !(0.0..360.0).contains(&cap) {
        cap = cap.rem_euclid(360.0);
    }
    Direction {
        cap,
        elevation: altitude.atan2(distance.hypot(lateral)).to_degrees(),
    }
}

/// Longueur (m) depuis le pied, le long de la droite inclinée de `axe` degrés, du point du plan du pied vu dans
/// `direction` : inverse de [`direction_a_la_hauteur`] (`Session._vertical_line`, `height_of`, pour `axe` = 0). Un
/// écart de cap de 89° ou plus est borné à ±89°.
pub fn hauteur_de_la_direction(
    pied: Direction,
    distance: f64,
    axe: f64,
    direction: Direction,
) -> f64 {
    let ecart = ecart_de_cap(pied, direction).clamp(-ANGLE_VERTICAL_MAX, ANGLE_VERTICAL_MAX);
    let (lateral, altitude) = point_du_plan(pied, distance, ecart, direction.elevation);
    let axe = axe.to_radians();
    lateral * axe.sin() + altitude * axe.cos()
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
        let h = mesurer(
            PHOTO,
            pied,
            sommet,
            point_a(70.0, 12.0),
            Some(0.05),
            0.3,
            0.0,
        )
        .unwrap();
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
        let h = mesurer(
            PHOTO,
            pied,
            sommet,
            point_a(0.0, 10.0),
            Some(0.05),
            0.3,
            0.0,
        )
        .unwrap();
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
            mesurer(PHOTO, pied, dessous, point, None, 0.3, 0.0),
            Err(ErreurHauteur::SommetSousLePied)
        );
        let zenith = Direction {
            elevation: 80.5,
            ..sommet
        };
        assert_eq!(
            mesurer(PHOTO, pied, zenith, point, None, 0.3, 0.0),
            Err(ErreurHauteur::SommetTropHaut)
        );
        // Sommet visé derrière la photo : derrière le plan
        let derriere = Direction {
            cap: 180.0,
            ..sommet
        };
        assert_eq!(
            mesurer(PHOTO, pied, derriere, point, None, 0.3, 0.0),
            Err(ErreurHauteur::Plan(ErreurPoints::DerriereLePlan))
        );
    }

    #[test]
    fn incertitude_inconnue_sans_celle_du_point() {
        let (pied, sommet) = pied_et_sommet(0.0, 10.0, 2.0, 4.0);
        let h = mesurer(PHOTO, pied, sommet, point_a(0.0, 10.0), None, 0.3, 0.0).unwrap();
        assert_eq!(h.incertitude, None);
        assert_eq!(h.incertitude_affichee(), None);
    }

    #[test]
    fn l_incertitude_affichee_vaut_deux_ecarts_types() {
        let (pied, sommet) = pied_et_sommet(0.0, 10.0, 2.0, 4.0);
        let point = point_a(0.0, 10.0);
        let h = mesurer(PHOTO, pied, sommet, point, Some(0.1), 0.3, 0.0).unwrap();
        assert_eq!(h.incertitude_affichee(), h.incertitude.map(|u| 2.0 * u));
    }

    #[test]
    fn verticale_et_son_inverse() {
        let (pied, _) = pied_et_sommet(30.0, 15.0, 2.0, 4.0);
        let d = direction_a_la_hauteur(pied, 15.0, 0.0, 4.0);
        assert_eq!(d.cap, 30.0);
        let (_, sommet) = pied_et_sommet(30.0, 15.0, 2.0, 4.0);
        assert!((d.elevation - sommet.elevation).abs() < 1e-9);
        assert!((hauteur_de_la_direction(pied, 15.0, 0.0, d) - 4.0).abs() < 1e-9);
        // Le pied lui-même : hauteur nulle
        assert!(hauteur_de_la_direction(pied, 15.0, 0.0, pied).abs() < 1e-9);
        // Élévations bornées à ±89°
        let zenith = direction_a_la_hauteur(pied, 1.0, 0.0, 1e6);
        assert!(zenith.elevation <= 90.0);
        let vers = |elevation| Direction { elevation, ..pied };
        assert_eq!(
            hauteur_de_la_direction(pied, 15.0, 0.0, vers(90.0)),
            hauteur_de_la_direction(pied, 15.0, 0.0, vers(89.0))
        );
    }

    /// Aller-retour direction, longueur et inclinaison, pour divers axes, caps et pieds.
    #[test]
    fn aller_retour_direction_longueur_a_divers_axes() {
        for cap in [0.0, 30.0, 350.0] {
            let (pied, _) = pied_et_sommet(cap, 15.0, 2.0, 4.0);
            for axe in [-45.0, -10.0, 0.0, 3.2, 25.0, 45.0] {
                for h in [-2.0, 0.5, 4.0, 12.0] {
                    let d = direction_a_la_hauteur(pied, 15.0, axe, h);
                    assert!((0.0..360.0).contains(&d.cap), "{d:?}");
                    let retour = hauteur_de_la_direction(pied, 15.0, axe, d);
                    assert!((retour - h).abs() < 1e-9, "axe {axe} h {h} : {retour}");
                }
            }
        }
    }

    #[test]
    fn un_axe_positif_penche_vers_la_droite_vue_de_la_photo() {
        // Cap 359° : la droite passe de l'autre côté du nord.
        let (pied, _) = pied_et_sommet(359.0, 10.0, 2.0, 4.0);
        let droite = direction_a_la_hauteur(pied, 10.0, 20.0, 4.0);
        let gauche = direction_a_la_hauteur(pied, 10.0, -20.0, 4.0);
        assert!(ecart_de_cap(pied, droite) > 1.0, "{droite:?}");
        assert!(ecart_de_cap(pied, gauche) < -1.0, "{gauche:?}");
    }

    #[test]
    fn l_ecart_de_cap_est_borne_pour_la_longueur() {
        let (pied, _) = pied_et_sommet(0.0, 10.0, 2.0, 4.0);
        let presque = Direction { cap: 95.0, ..pied };
        let borne = Direction { cap: 89.0, ..pied };
        assert_eq!(
            hauteur_de_la_direction(pied, 10.0, 20.0, presque),
            hauteur_de_la_direction(pied, 10.0, 20.0, borne)
        );
    }

    /// Objet de longueur `longueur` penché de `axe`° vers la droite vue de la photo, placé par géométrie directe :
    /// pied à `distance` m sur le cap `cap`, sommet décalé de `longueur · sin(axe)` vers la droite et de
    /// `longueur · cos(axe)` vers le haut ; la caméra est à 2 m.
    fn objet_penche(cap: f64, distance: f64, longueur: f64, axe: f64) -> (Direction, Direction) {
        let (c, a) = (cap.to_radians(), axe.to_radians());
        let (droite_est, droite_nord) = (c.cos(), -c.sin());
        let lateral = longueur * a.sin();
        let est = distance * c.sin() + lateral * droite_est;
        let nord = distance * c.cos() + lateral * droite_nord;
        let pied = Direction {
            cap,
            elevation: (-2.0_f64).atan2(distance).to_degrees(),
        };
        let sommet = Direction {
            cap: est.atan2(nord).to_degrees().rem_euclid(360.0),
            elevation: (longueur * a.cos() - 2.0)
                .atan2(est.hypot(nord))
                .to_degrees(),
        };
        (pied, sommet)
    }

    /// Un objet penché de ±10° ou 20° retrouve sa longueur, à 1 cm, quand la droite suit son inclinaison.
    #[test]
    fn un_objet_penche_retrouve_sa_longueur() {
        for cap in [0.0, 70.0, 250.0] {
            for axe in [-20.0, -10.0, 10.0, 20.0] {
                let (pied, sommet) = objet_penche(cap, 12.0, 4.0, axe);
                let point = point_a(cap, 12.0);
                let h = mesurer(PHOTO, pied, sommet, point, Some(0.05), 0.3, axe).unwrap();
                assert!((h.valeur - 4.0).abs() < 0.01, "cap {cap} axe {axe} : {h:?}");
                // Une droite restée verticale mesurerait la hauteur du sommet, plus courte.
                let verticale = mesurer(PHOTO, pied, sommet, point, Some(0.05), 0.3, 0.0).unwrap();
                assert!((verticale.valeur - 4.0 * axe.to_radians().cos()).abs() < 0.01);
            }
        }
    }

    #[test]
    fn un_objet_vertical_est_inchange_par_l_axe_zero() {
        let (pied, sommet) = pied_et_sommet(70.0, 12.0, 2.0, 4.0);
        let (p, s) = objet_penche(70.0, 12.0, 4.0, 0.0);
        assert!((p.elevation - pied.elevation).abs() < 1e-9);
        assert!((s.elevation - sommet.elevation).abs() < 1e-9);
        assert!((s.cap - sommet.cap).abs() < 1e-9);
    }

    #[test]
    fn plan_trop_proche_de_la_camera() {
        let (pied, sommet) = pied_et_sommet(0.0, 0.05, 2.0, 2.1);
        let point = point_a(0.0, 0.05);
        assert_eq!(
            mesurer(PHOTO, pied, sommet, point, None, 0.3, 0.0),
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
            "Mesure trop imprécise (±2,47 m pour 0,50 m) : visez depuis une photo plus proche ou mieux placée."
        );
    }

    #[test]
    fn la_hauteur_permise_garde_les_sommets_poses_entre_leurs_voisins() {
        let poses = [1.0, 3.0, 2.0];
        // Sommet du milieu (2 m, indice 2) : entre 1,05 et 2,95.
        assert!((hauteur_permise(9.0, 2, &poses) - 2.95).abs() < 1e-12);
        assert!((hauteur_permise(0.0, 2, &poses) - 1.05).abs() < 1e-12);
        assert_eq!(hauteur_permise(2.4, 2, &poses), 2.4);
        // Le plus bas : entre le minimum et le voisin du dessus ; le plus haut : jusqu'au maximum.
        assert_eq!(hauteur_permise(-5.0, 0, &poses), SOMMET_MIN);
        assert!((hauteur_permise(9.0, 0, &poses) - 1.95).abs() < 1e-12);
        assert_eq!(hauteur_permise(99.0, 1, &poses), SOMMET_MAX);
        // Un seul sommet : seules les bornes comptent.
        assert_eq!(hauteur_permise(50.0, 0, &[4.0]), SOMMET_MAX);
        assert_eq!(hauteur_permise(-3.0, 0, &[4.0]), SOMMET_MIN);
    }

    #[test]
    fn un_intervalle_vide_laisse_le_sommet_en_place_sans_panique() {
        // Ses voisins sont à 9 cm l'un de l'autre : il n'y a plus de place entre eux pour lui.
        let poses = [1.0, 1.06, 1.09];
        assert_eq!(hauteur_permise(1.5, 1, &poses), 1.06);
        assert_eq!(hauteur_permise(0.2, 1, &poses), 1.06);
    }

    #[test]
    fn le_curseur_en_attente_passe_par_dessus_mais_pas_a_moins_de_5_cm_d_un_sommet_pose() {
        let poses = [1.0, 3.0];
        // Libre : où l'on veut, au-dessus comme au-dessous.
        assert_eq!(hauteur_permise(5.0, 2, &poses), 5.0);
        assert_eq!(hauteur_permise(0.5, 2, &poses), 0.5);
        // Trop près d'un sommet : la place permise la plus proche, de son côté.
        assert!((hauteur_permise(1.02, 2, &poses) - 1.05).abs() < 1e-12);
        assert!((hauteur_permise(0.98, 2, &poses) - 0.95).abs() < 1e-12);
        assert!((hauteur_permise(3.01, 2, &poses) - 3.05).abs() < 1e-12);
        // Entre deux sommets serrés : la place libre la plus proche, hors de l'intervalle.
        let serres = [1.0, 1.08];
        assert!((hauteur_permise(1.05, 2, &serres) - 1.13).abs() < 1e-12);
        assert!((hauteur_permise(1.03, 2, &serres) - 0.95).abs() < 1e-12);
        // Bornes : en bas, la seule place libre est au-dessus du sommet.
        assert!((hauteur_permise(0.0, 2, &[0.05]) - 0.1).abs() < 1e-12);
        assert_eq!(hauteur_permise(99.0, 2, &poses), SOMMET_MAX);
    }

    #[test]
    fn la_hauteur_du_pied_reste_bornee_et_sous_les_sommets() {
        assert_eq!(hauteur_du_pied_permise(-5.0, &[]), -PIED_MAX);
        assert_eq!(hauteur_du_pied_permise(5.0, &[]), PIED_MAX);
        assert!((hauteur_du_pied_permise(2.0, &[1.0, 3.0]) - 0.95).abs() < 1e-12);
        assert_eq!(hauteur_du_pied_permise(0.0, &[-2.5]), -PIED_MAX);
    }
}
