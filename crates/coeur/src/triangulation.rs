// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Position d'un objet par intersection de visées (triangulation).
//!
//! Chaque visée part de la position d'une photo dans une direction (cap absolu, 0 = nord, sens horaire). Le point
//! retenu est celui qui minimise la somme pondérée des carrés des distances aux demi-droites de visée (moindres
//! carrés) : deux visées suffisent, chaque visée supplémentaire améliore et contrôle le résultat. Le poids d'une
//! visée est l'inverse du carré de son écart latéral probable, qui cumule l'erreur de visée (croissante avec la
//! distance) et la précision de la position GPS de la photo : une visée lointaine ou une photo mal positionnée compte
//! moins.
//!
//! Visées en 3D, seulement quand elles se croisent sous [`ANGLE_FORT`] (au-delà, les caps fixent bien le point, et
//! une inclinaison un peu fausse ne ferait que le tirer de côté) : quand toutes les photos ont une altitude de
//! caméra vérifiée (RTK), chaque visée garde aussi son inclinaison (élévation corrigée du calage) et devient une
//! demi-droite dans l'espace. Des photos prises les unes derrière les autres voient l'objet sous des inclinaisons
//! différentes : la profondeur, mal fixée par les seuls caps quand les visées sont presque parallèles, l'est alors
//! par les inclinaisons. Pour un point au sol (`au_sol` : bord de chaussée, pied d'un objet), l'altitude du sol,
//! tirée de celle des caméras moins leur hauteur au-dessus du sol LiDAR, fixe encore la profondeur. Chaque visée pèse
//! selon ses erreurs latérale (cap, GPS) et verticale (inclinaison, altitude).
//!
//! Calcul dans un plan tangent local (quelques centaines de mètres au plus) : l'erreur due à la projection est
//! négligeable devant la précision du GPS. Porté de `web-measures` (`py/core/triangulation.py`) : même ordre des
//! opérations, mêmes seuils ; `plus_grand` et `plus_petit` reproduisent `max` et `min` de Python (la première valeur
//! gagne à égalité).

use serde::{Deserialize, Serialize};
use std::fmt;

use geo::geodesie::LonLat;

use crate::repere::{PointLocal, vers_geographique, vers_local};
use crate::somme::somme;

/// Erreur de visée supposée (degrés) pour l'incertitude affichée.
pub const ERREUR_CAP: f64 = 1.0;
/// Matériel de relevé (GPS corrigé à [`PRECISION_RELEVE`] m ou mieux, cap EXIF au centième) : sur les photos imajbox
/// à position RTK, le cap suit la trajectoire à 0,33° près (écart-type).
pub const ERREUR_CAP_RELEVE: f64 = 0.5;
pub const PRECISION_RELEVE: f64 = 2.0;
/// En dessous, les visées sont jugées parallèles (degrés).
pub const ANGLE_MIN: f64 = 3.0;
/// Au-delà, le résultat n'a plus de sens avec des photos de rue (m).
pub const DISTANCE_MAX: f64 = 500.0;
/// Précision GPS supposée (m) quand la photo ne l'indique pas.
pub const PRECISION_GPS_SUPPOSEE: f64 = 3.0;
/// Au-delà, la position des photos limite nettement la précision du point (m).
pub const PRECISION_GPS_ALERTE: f64 = 5.0;
/// Erreur de position propre à chaque photo d'une séquence (m), une fois retiré le décalage commun à la séquence : GPS
/// ordinaire, puis matériel de relevé. Valeurs prudentes tirées de l'étude du 17/12/2026 (`docs/FEUILLE-DE-ROUTE.md`) :
/// par photo, 0,2 m à 10 m d'écart et 0,3 m à 20 m pour des GoPro Max, 2 cm pour des imajbox.
pub const ERREUR_PROPRE: f64 = 0.50;
pub const ERREUR_PROPRE_RELEVE: f64 = 0.05;
/// Les poids dépendent des distances, donc du point : quelques passes suffisent.
pub const ITERATIONS: usize = 4;
// Visées en 3D (voir `trianguler_3d`)
/// Erreur d'inclinaison d'une photo dont l'inclinaison n'est pas calée (degrés).
pub const ERREUR_INCLINAISON_NON_CALEE: f64 = 2.0;
/// Erreur de pointé d'un clic dans la photo (degrés).
pub const ERREUR_POINTE: f64 = 0.1;
/// Erreur relative de l'altitude des caméras d'une position vérifiée (m).
pub const ERREUR_ALTITUDE: f64 = 0.05;
/// Écart du sol au point visé à celui tiré des photos : dévers, bordure (m).
pub const ERREUR_SOL: f64 = 0.10;
/// Erreur de pente du sol prolongé au-delà des photos (m par m).
pub const ERREUR_PENTE_SOL: f64 = 0.02;
/// Altitude du MNT LiDAR HD lue au point : précision, lissage de la grille de 50 cm (m).
pub const ERREUR_LIDAR: f64 = 0.08;
/// Altitude du RGE ALTI (1 m), en secours du LiDAR HD : moins précis par endroits (m).
pub const ERREUR_RGE_ALTI: f64 = 0.30;
/// Part commune de l'erreur d'inclinaison des photos d'une séquence (degrés), qui ne se compense pas entre visées :
/// systématique du calage (photo calée), tangage de la fixation sinon.
pub const INCLINAISON_COMMUNE: f64 = 0.1;
/// Le calcul 3D ne sert que pour des visées qui se croisent sous cet angle (degrés) : au-delà, les caps suffisent, et
/// une inclinaison un peu fausse ne ferait que déplacer le point.
pub const ANGLE_FORT: f64 = 20.0;
/// Croisement en dessous duquel, en plan, la profondeur devient imprécise (degrés).
pub const ANGLE_FAIBLE: f64 = 15.0;
/// Visée écartée du point de plus de 3 fois son erreur attendue : autre objet visé ?
pub const ECART_ALERTE: f64 = 3.0;

/// Visées inexploitables (le message est destiné à l'utilisateur).
#[derive(Clone, Debug, PartialEq)]
pub enum ErreurTriangulation {
    MoinsDeDeuxVisees,
    /// Visées presque parallèles ; l'angle de croisement est en degrés.
    PresqueParalleles(f64),
    Paralleles,
    PasDevantLesPhotos,
    TropLoin,
}

impl fmt::Display for ErreurTriangulation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MoinsDeDeuxVisees => write!(f, "Il faut au moins deux visées."),
            Self::PresqueParalleles(angle) => write!(
                f,
                "Visées presque parallèles ({angle:.0}°) : visez l'objet depuis une photo plus décalée sur le côté."
            ),
            Self::Paralleles => write!(f, "Visées parallèles : impossible de les croiser."),
            Self::PasDevantLesPhotos => write!(
                f,
                "Les visées ne se croisent pas devant les photos : vérifiez que vous visez bien le même objet."
            ),
            Self::TropLoin => write!(
                f,
                "Point trouvé à plus de {DISTANCE_MAX:.0} m : visées trop peu sécantes ou objets différents."
            ),
        }
    }
}

impl std::error::Error for ErreurTriangulation {}

/// Une visée : position d'une photo et direction visée, avec ce qu'on sait de sa précision.
#[derive(Clone, Debug, PartialEq)]
pub struct Visee {
    pub position: LonLat,
    /// Cap absolu (degrés, 0 = nord, sens horaire).
    pub cap: f64,
    /// Précision de la position GPS (m), `None` si inconnue.
    pub precision_gps: Option<f64>,
    /// GPS corrigé d'un matériel de relevé (imajbox) : erreur propre à chaque photo de [`ERREUR_PROPRE_RELEVE`].
    pub gps_de_releve: bool,
    /// Cap au centième de degré (matériel de relevé).
    pub cap_precis: bool,
    /// Erreur de visée issue du recalage du cap (degrés), s'il y en a un.
    pub erreur_cap: Option<f64>,
    /// Séquence de la photo (erreurs communes aux photos d'une même séquence) ; `None` : inconnue.
    pub sequence: Option<String>,
    /// Inclinaison corrigée (degrés), pour le calcul 3D.
    pub inclinaison: Option<f64>,
    /// Altitude de la caméra (m), pour le calcul 3D.
    pub altitude: Option<f64>,
    /// Incertitude de l'inclinaison calée (degrés), `None` si non calée.
    pub erreur_inclinaison: Option<f64>,
    /// Altitude du sol sous la photo (m), pour un point au sol sans altitude lue au point.
    pub altitude_sol: Option<f64>,
    /// Dispersion de la hauteur de caméra de la séquence (m).
    pub dispersion_sol: Option<f64>,
}

impl Visee {
    /// Visée sans autre information que sa position et son cap.
    pub fn new(position: LonLat, cap: f64) -> Self {
        Self {
            position,
            cap,
            precision_gps: None,
            gps_de_releve: false,
            cap_precis: false,
            erreur_cap: None,
            sequence: None,
            inclinaison: None,
            altitude: None,
            erreur_inclinaison: None,
            altitude_sol: None,
            dispersion_sol: None,
        }
    }
}

/// Altitude du sol lue au point visé, avec son incertitude (m).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct AltitudeSol {
    pub altitude: f64,
    pub incertitude: f64,
}

impl AltitudeSol {
    /// Altitude du MNT LiDAR HD, d'incertitude [`ERREUR_LIDAR`].
    pub fn lidar(altitude: f64) -> Self {
        Self {
            altitude,
            incertitude: ERREUR_LIDAR,
        }
    }
}

/// Origine de l'altitude du sol qui fixe un point au sol.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrigineSol {
    /// Altitude lue au point visé : MNT LiDAR HD ou RGE ALTI (le Python note « lidar » dans les deux cas).
    LueAuPoint,
    /// Sol sous les photos, prolongé.
    Photos,
}

/// Méthode de calcul d'un résultat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Methode {
    /// Intersection des caps seulement (« plan »).
    Plan,
    /// Intersection des visées dans l'espace (« 3d »).
    Espace,
}

/// Résultat de [`trianguler`].
#[derive(Clone, Debug, PartialEq)]
pub struct Triangulation {
    pub position: LonLat,
    /// Plus grand écart d'une visée au point, rapporté à son erreur attendue (cap, GPS).
    pub ecart: f64,
    /// Altitude du point (m), en 3D seulement.
    pub altitude: Option<f64>,
    pub methode: Methode,
    pub origine_sol: Option<OrigineSol>,
    /// Distance horizontale du point à chaque photo, le long de la visée (m).
    pub distances: Vec<f64>,
    /// Angle de croisement le plus favorable (degrés).
    pub angle: f64,
    /// Écart moyen des visées au point (m).
    pub rms: f64,
    /// Rayon d'incertitude (m) de la position sur la carte, ou `None` si elle n'est pas calculable (infinie en Python).
    pub incertitude: Option<f64>,
    /// Rayon d'incertitude (m) de la position par rapport aux photos, celle qui compte pour une distance ou une hauteur :
    /// le décalage GPS commun à une séquence n'y entre pas (voir [`incertitude_relative`]). Propre à Visura.
    pub incertitude_relative: Option<f64>,
    /// Covariance horizontale `[c11, c12, c22]` ; `None` en plan quand elle n'est pas définie.
    pub covariance: Option<[f64; 3]>,
    /// Précision GPS la moins bonne (m).
    pub gps: f64,
    /// Vrai si au moins une photo n'indique pas sa précision ([`PRECISION_GPS_SUPPOSEE`] est alors supposée).
    pub gps_suppose: bool,
    /// En 3D : part de l'incertitude due à l'inclinaison commune aux photos d'une séquence (m) ; `None` en plan, ou
    /// en 3D quand elle n'est pas calculable (infinie en Python).
    pub inclinaison_commune: Option<f64>,
}

/// Résultat de [`trianguler_3d`].
#[derive(Clone, Debug, PartialEq)]
pub struct Solution3d {
    /// Position dans le repère local d'origine `origine`.
    pub x: f64,
    pub y: f64,
    pub z: f64,
    /// Covariance 3 × 3 (inverse de la matrice des équations normales).
    pub covariance: [[f64; 3]; 3],
    /// Distance horizontale du point à chaque photo, le long de la visée (m).
    pub distances: Vec<f64>,
    pub origine: LonLat,
}

/// `max(a, b)` de Python : `a` sauf si `b` est strictement plus grand.
fn plus_grand(a: f64, b: f64) -> f64 {
    if b > a { b } else { a }
}

/// `min(a, b)` de Python : `a` sauf si `b` est strictement plus petit.
fn plus_petit(a: f64, b: f64) -> f64 {
    if b < a { b } else { a }
}

/// `max(valeurs)` de Python (liste non vide).
fn maximum(valeurs: &[f64]) -> f64 {
    valeurs[1..]
        .iter()
        .fold(valeurs[0], |m, &v| plus_grand(m, v))
}

/// `min(valeurs)` de Python (liste non vide).
fn minimum(valeurs: &[f64]) -> f64 {
    valeurs[1..]
        .iter()
        .fold(valeurs[0], |m, &v| plus_petit(m, v))
}

fn moyenne(valeurs: &[f64]) -> f64 {
    somme(valeurs.iter().copied()) / valeurs.len() as f64
}

/// Origine du repère local : moyenne des positions des photos.
fn origine_des_photos(visees: &[Visee]) -> LonLat {
    let lons: Vec<f64> = visees.iter().map(|v| v.position.lon).collect();
    let lats: Vec<f64> = visees.iter().map(|v| v.position.lat).collect();
    LonLat {
        lon: moyenne(&lons),
        lat: moyenne(&lats),
    }
}

/// Angle entre deux droites de visée, ramené entre 0 et 90°.
pub fn angle_de_croisement(cap1: f64, cap2: f64) -> f64 {
    let a = (cap1 - cap2).abs().rem_euclid(180.0);
    plus_petit(a, 180.0 - a)
}

/// Erreur de visée supposée (degrés) : celle du recalage du cap s'il y en a un, plus faible pour le matériel de
/// relevé.
pub fn erreur_de_cap(visee: &Visee) -> f64 {
    if let Some(erreur) = visee.erreur_cap {
        return erreur;
    }
    match visee.precision_gps {
        Some(precision) if visee.cap_precis && precision <= PRECISION_RELEVE => ERREUR_CAP_RELEVE,
        _ => ERREUR_CAP,
    }
}

/// Erreur de position (m) propre à la photo dans sa séquence, jamais plus que la précision GPS elle-même.
fn erreur_propre(visee: &Visee) -> f64 {
    let propre = if visee.gps_de_releve {
        ERREUR_PROPRE_RELEVE
    } else {
        ERREUR_PROPRE
    };
    propre.min(precision_gps(visee))
}

/// Précision GPS d'une visée, supposée si la photo ne l'indique pas.
pub(crate) fn precision_gps(visee: &Visee) -> f64 {
    visee.precision_gps.unwrap_or(PRECISION_GPS_SUPPOSEE)
}

/// Écart latéral probable d'une visée (m) : erreur de visée et position GPS.
fn ecart_lateral(distance: f64, precision: f64, erreur_cap: f64) -> f64 {
    let lateral = plus_grand(distance, 0.0) * erreur_cap.to_radians().tan();
    plus_grand(lateral.hypot(precision), 0.05)
}

/// Visée en plan : point de départ et direction unitaire dans le repère local.
struct Rayon {
    x: f64,
    y: f64,
    dx: f64,
    dy: f64,
}

/// Normales pondérées Σ w (I - d dᵀ) : `(a11, a12, a22, b1, b2)`.
fn normales(rayons: &[Rayon], poids: &[f64]) -> (f64, f64, f64, f64, f64) {
    let (mut a11, mut a12, mut a22, mut b1, mut b2) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for (r, w) in rayons.iter().zip(poids) {
        let m11 = w * (1.0 - r.dx * r.dx);
        let m12 = w * (-r.dx * r.dy);
        let m22 = w * (1.0 - r.dy * r.dy);
        a11 += m11;
        a12 += m12;
        a22 += m22;
        b1 += m11 * r.x + m12 * r.y;
        b2 += m12 * r.x + m22 * r.y;
    }
    (a11, a12, a22, b1, b2)
}

/// Position du point le long de chaque visée (m).
fn distances_le_long(rayons: &[Rayon], x: f64, y: f64) -> Vec<f64> {
    rayons
        .iter()
        .map(|r| (x - r.x) * r.dx + (y - r.y) * r.dy)
        .collect()
}

/// Inverse d'une matrice 3 × 3, ou `None` si elle est singulière.
fn inverse_3x3(m: &[[f64; 3]; 3]) -> Option<[[f64; 3]; 3]> {
    let [[a, b, c], [d, e, f], [g, h, i]] = *m;
    let co = [
        [e * i - f * h, c * h - b * i, b * f - c * e],
        [f * g - d * i, a * i - c * g, c * d - a * f],
        [d * h - e * g, b * g - a * h, a * e - b * d],
    ];
    let det = a * co[0][0] + b * co[1][0] + c * co[2][0];
    if !det.is_finite() || det.abs() < 1e-12 {
        return None;
    }
    Some(co.map(|ligne| ligne.map(|v| v / det)))
}

/// L'incertitude, ou `None` quand elle n'est pas calculable (infinie : visées sans croisement mesurable) : aucun
/// « inf » dans les textes ni les exports.
fn finie(incertitude: f64) -> Option<f64> {
    incertitude.is_finite().then_some(incertitude)
}

/// Demi grand axe (racine de la plus grande valeur propre) d'une covariance 2 × 2.
fn demi_grand_axe(c11: f64, c12: f64, c22: f64) -> f64 {
    let moitie = (c11 + c22) / 2.0;
    let racine = plus_grand(moitie * moitie - (c11 * c22 - c12 * c12), 0.0).sqrt();
    plus_grand(moitie + racine, 0.0).sqrt()
}

/// Les photos sont-elles toutes de la même séquence, connue ? Leurs erreurs de position et de cap sont alors
/// presque les mêmes : elles déplacent le point d'un bloc et ne se compensent pas entre visées.
fn meme_sequence(visees: &[Visee]) -> bool {
    let premiere = visees[0].sequence.as_deref();
    premiere.is_some() && visees.iter().all(|v| v.sequence.as_deref() == premiere)
}

/// Rayon d'incertitude (m) du point par rapport aux photos d'une même séquence, sans l'inclinaison.
///
/// Le point est `X = C · Σ wᵢ lᵢ (lᵢ · Pᵢ)` (`C` : covariance, `lᵢ` : direction en travers de la visée, `wᵢ` : poids tiré de
/// la précision GPS annoncée). Deux erreurs indépendantes le déplacent :
/// - celles de chaque photo, en travers de sa visée : cap et position propre ([`erreur_propre`]) au lieu de la précision
///   annoncée, ce qui réduit `C` de `C · R · C`, où `R` cumule la variance retirée à chaque visée ;
/// - l'erreur de cap commune à la séquence (fixation de la caméra) : toutes les visées glissent en travers du même côté.
///
/// `distances` : du point à chaque photo (m) ; `covariance` : `[c11, c12, c22]` du point, poids annoncés.
fn incertitude_relative(visees: &[Visee], distances: &[f64], covariance: [f64; 3]) -> f64 {
    let [c11, c12, c22] = covariance;
    let (mut r11, mut r12, mut r22) = (0.0, 0.0, 0.0);
    let (mut g1, mut g2) = (0.0, 0.0);
    for (v, &distance) in visees.iter().zip(distances) {
        let (est, nord) = (v.cap.to_radians().cos(), -v.cap.to_radians().sin());
        let erreur_cap = erreur_de_cap(v);
        let poids = 1.0 / ecart_lateral(distance, precision_gps(v), erreur_cap).powi(2);
        let propre = ecart_lateral(distance, erreur_propre(v), erreur_cap).powi(2);
        let retrait = poids * (1.0 - poids * propre);
        r11 += retrait * est * est;
        r12 += retrait * est * nord;
        r22 += retrait * nord * nord;
        let glissement = poids * distance * erreur_cap.to_radians().tan();
        g1 += glissement * est;
        g2 += glissement * nord;
    }
    // C · R · C
    let (m11, m12) = (c11 * r11 + c12 * r12, c11 * r12 + c12 * r22);
    let (m21, m22) = (c12 * r11 + c22 * r12, c12 * r12 + c22 * r22);
    let propre = demi_grand_axe(
        c11 - (m11 * c11 + m12 * c12),
        c12 - (m11 * c12 + m12 * c22),
        c22 - (m21 * c12 + m22 * c22),
    );
    let cap_commun = (c11 * g1 + c12 * g2).hypot(c12 * g1 + c22 * g2);
    propre.hypot(cap_commun)
}

/// Altitude du sol au point (x, y) tirée des photos, et son erreur (m) : sol sous les photos prolongé le long de leur
/// alignement (pente de la route), ou leur moyenne si elles sont trop proches. L'erreur cumule le dévers
/// ([`ERREUR_SOL`]), la dispersion de la hauteur de caméra de la séquence (`dispersion_sol`) et le prolongement
/// au-delà des photos. `None` si une photo n'a pas d'altitude de sol.
fn sol_tire_des_photos(visees: &[Visee], x: f64, y: f64, origine: LonLat) -> Option<(f64, f64)> {
    let mut points = Vec::with_capacity(visees.len());
    for v in visees {
        let local = vers_local(v.position, origine);
        points.push((local.est, local.nord, v.altitude_sol?));
    }
    let dispersion = visees
        .iter()
        .fold(0.0, |m, v| plus_grand(m, v.dispersion_sol.unwrap_or(0.0)));
    let erreur = |au_dela: f64| {
        ERREUR_SOL
            .hypot(dispersion)
            .hypot(ERREUR_PENTE_SOL * au_dela)
    };
    // Couple de photos les plus éloignées ; à égalité, le premier couple rencontré
    let mut meilleur = (points[0], points[0]);
    let mut longueur_max = 0.0; // longueur du couple (premier, premier)
    for &p in &points {
        for &q in &points {
            let longueur = (q.0 - p.0).hypot(q.1 - p.1);
            if longueur > longueur_max {
                (meilleur, longueur_max) = ((p, q), longueur);
            }
        }
    }
    let ((x1, y1, z1), (x2, y2, z2)) = meilleur;
    let longueur = (x2 - x1).hypot(y2 - y1);
    if longueur < 1.0 {
        let ecarts: Vec<f64> = points.iter().map(|p| (x - p.0).hypot(y - p.1)).collect();
        let altitudes: Vec<f64> = points.iter().map(|p| p.2).collect();
        return Some((moyenne(&altitudes), erreur(minimum(&ecarts))));
    }
    let t = ((x - x1) * (x2 - x1) + (y - y1) * (y2 - y1)) / (longueur * longueur);
    let au_dela = plus_grand(plus_grand(0.0, -t), t - 1.0) * longueur;
    Some((z1 + t * (z2 - z1), erreur(au_dela)))
}

/// Visée dans l'espace : point de départ (altitude de la caméra comprise), direction, écart latéral (horizontal) et
/// écart vertical unitaires, avec les erreurs qui pondèrent chacun.
struct Rayon3d {
    p: [f64; 3],
    d: [f64; 3],
    lateral: [f64; 3],
    haut: [f64; 3],
    erreur_cap: f64,
    precision: f64,
    erreur_inclinaison: f64,
}

impl Rayon3d {
    /// `None` si la visée n'a pas d'inclinaison ou d'altitude de caméra.
    fn nouveau(v: &Visee, origine: LonLat) -> Option<Self> {
        let local = vers_local(v.position, origine);
        let (h, e) = (v.cap.to_radians(), v.inclinaison?.to_radians());
        let d = [h.sin() * e.cos(), h.cos() * e.cos(), e.sin()];
        let lateral = [h.cos(), -h.sin(), 0.0];
        let haut = [
            d[1] * lateral[2] - d[2] * lateral[1],
            d[2] * lateral[0] - d[0] * lateral[2],
            d[0] * lateral[1] - d[1] * lateral[0],
        ];
        Some(Self {
            p: [local.est, local.nord, v.altitude?],
            d,
            lateral,
            haut,
            erreur_cap: erreur_de_cap(v),
            precision: precision_gps(v),
            erreur_inclinaison: v
                .erreur_inclinaison
                .unwrap_or(ERREUR_INCLINAISON_NON_CALEE)
                .hypot(ERREUR_POINTE),
        })
    }

    /// Écart vertical probable (m) d'une visée à la distance `t`.
    fn ecart_vertical(&self, t: f64) -> f64 {
        let ecart = (t * self.erreur_inclinaison.to_radians().tan()).hypot(ERREUR_ALTITUDE);
        plus_grand(ecart, 0.01)
    }
}

fn produit_scalaire(a: [f64; 3], b: [f64; 3]) -> f64 {
    somme([a[0] * b[0], a[1] * b[1], a[2] * b[2]])
}

/// Intersection des visées dans l'espace (voir l'en-tête du module).
///
/// Chaque visée doit avoir son inclinaison et l'altitude de sa caméra (voir [`visees_utilisables_en_3d`]). Pour un
/// point `au_sol` sans `altitude_sol` lue au point, chaque visée doit aussi avoir l'altitude du sol sous sa photo.
/// `altitude_sol` : altitude du sol lue au point, plus sûre que le sol tiré des photos (MNT LiDAR HD, ±
/// [`ERREUR_LIDAR`], ou une autre source avec son incertitude). Retourne `None` si les visées ne fixent pas le point
/// (matrice singulière) ou si une donnée manque.
pub fn trianguler_3d(
    visees: &[Visee],
    au_sol: bool,
    altitude_sol: Option<AltitudeSol>,
) -> Option<Solution3d> {
    if visees.is_empty() {
        return None;
    }
    let origine = origine_des_photos(visees);
    let rayons = visees
        .iter()
        .map(|v| Rayon3d::nouveau(v, origine))
        .collect::<Option<Vec<_>>>()?;
    let mut point: Option<[f64; 3]> = None;
    let mut inverse = [[0.0; 3]; 3];
    for _ in 0..ITERATIONS {
        let mut a = [[0.0; 3]; 3];
        let mut b = [0.0; 3];
        for r in &rayons {
            let t = match point {
                None => 10.0,
                Some(q) => plus_grand(
                    produit_scalaire([q[0] - r.p[0], q[1] - r.p[1], q[2] - r.p[2]], r.d),
                    0.5,
                ),
            };
            let poids_lateral = 1.0 / ecart_lateral(t, r.precision, r.erreur_cap).powi(2);
            let poids_vertical = 1.0 / r.ecart_vertical(t).powi(2);
            for i in 0..3 {
                for j in 0..3 {
                    let m = poids_lateral * r.lateral[i] * r.lateral[j]
                        + poids_vertical * r.haut[i] * r.haut[j];
                    a[i][j] += m;
                    b[i] += m * r.p[j];
                }
            }
        }
        if au_sol {
            // Altitude du point : celle du sol, au point (LiDAR) ou tirée des photos
            let (z, sigma) = match altitude_sol {
                Some(lue) => (lue.altitude, lue.incertitude),
                None => {
                    let (x, y) = point.map_or((0.0, 0.0), |q| (q[0], q[1]));
                    sol_tire_des_photos(visees, x, y, origine)?
                }
            };
            if !sigma.is_finite() {
                return None;
            }
            let sigma = sigma.max(1e-6);
            a[2][2] += 1.0 / (sigma * sigma);
            b[2] += z / (sigma * sigma);
        }
        inverse = inverse_3x3(&a)?;
        point = Some(std::array::from_fn(|i| {
            somme([
                inverse[i][0] * b[0],
                inverse[i][1] * b[1],
                inverse[i][2] * b[2],
            ])
        }));
    }
    let point = point?;
    // Distance horizontale du point à chaque photo, le long de la visée
    let distances = rayons
        .iter()
        .map(|r| {
            ((point[0] - r.p[0]) * r.d[0] + (point[1] - r.p[1]) * r.d[1])
                / plus_grand(r.d[0].hypot(r.d[1]), 1e-9)
        })
        .collect();
    Some(Solution3d {
        x: point[0],
        y: point[1],
        z: point[2],
        covariance: inverse,
        distances,
        origine,
    })
}

/// Les visées se prêtent-elles au calcul 3D : inclinaison et altitude de caméra connues pour toutes (et, pour un
/// point au sol sans altitude lue au point, sol sous la photo) ?
pub fn visees_utilisables_en_3d(
    visees: &[Visee],
    au_sol: bool,
    altitude_sol: Option<AltitudeSol>,
) -> bool {
    let sol_requis = au_sol && altitude_sol.is_none();
    visees.iter().all(|v| {
        v.inclinaison.is_some() && v.altitude.is_some() && (!sol_requis || v.altitude_sol.is_some())
    })
}

/// Intersection des visées.
///
/// `au_sol` : point au sol (sa profondeur se fixe aussi par l'altitude du sol). `altitude_sol` : altitude du sol lue
/// au point (MNT LiDAR HD ou RGE ALTI), sinon le sol est tiré de celui des photos. Le calcul est en 3D si les visées
/// se croisent sous [`ANGLE_FORT`] et s'y prêtent ([`visees_utilisables_en_3d`]), en plan sinon.
/// Erreur si les visées ne permettent pas de conclure.
pub fn trianguler(
    visees: &[Visee],
    au_sol: bool,
    altitude_sol: Option<AltitudeSol>,
) -> Result<Triangulation, ErreurTriangulation> {
    if visees.len() < 2 {
        return Err(ErreurTriangulation::MoinsDeDeuxVisees);
    }
    let origine = origine_des_photos(visees);
    let angle = angle_maximal(visees);
    if angle < ANGLE_FORT
        && visees_utilisables_en_3d(visees, au_sol, altitude_sol)
        && let Some(solution) = trianguler_3d(visees, au_sol, altitude_sol)
    {
        return resultat_3d(visees, &solution, angle, au_sol, altitude_sol);
    }
    if angle < ANGLE_MIN {
        return Err(ErreurTriangulation::PresqueParalleles(angle));
    }
    resultat_en_plan(visees, origine, angle)
}

/// Distance (m) sous laquelle une altitude du sol déjà lue vaut encore pour un point (`GROUND_REUSE` du Python).
pub const REUTILISATION_SOL: f64 = 1.0;
/// Lectures successives du sol au plus pour un même jeu de visées (`GROUND_ASKS` du Python).
pub const LECTURES_SOL_MAX: usize = 3;

/// Altitude du sol lue en un point (MNT LiDAR HD ou RGE ALTI).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SolAuPoint {
    pub position: LonLat,
    pub sol: AltitudeSol,
}

impl SolAuPoint {
    /// Distance (m) entre le lieu de la lecture et `point`.
    fn distance_a(&self, point: LonLat) -> f64 {
        let local = vers_local(point, self.position);
        local.est.hypot(local.nord)
    }
}

/// [`trianguler`] d'un point au sol, avec l'altitude du sol lue en `sol_lu` si elle l'a été à moins de
/// [`REUTILISATION_SOL`] du point trouvé avec le sol tiré des photos, ou de celui qu'elle donne : une altitude lue
/// ailleurs, avant un changement des visées, ne sert pas. Le second cas fait converger les relectures : sans lui, un
/// sol qui déplace le point de plus d'un mètre, relu à sa nouvelle position, resservait une fois sur deux (le point
/// allait et venait). Porté de `solve_on_ground` (`py/core/tools.py`).
pub fn trianguler_avec_sol_lu(
    visees: &[Visee],
    au_sol: bool,
    sol_lu: Option<&SolAuPoint>,
) -> Result<Triangulation, ErreurTriangulation> {
    let avec_sol_des_photos = trianguler(visees, au_sol, None)?;
    let Some(lu) = sol_lu.filter(|_| au_sol && avec_sol_des_photos.methode == Methode::Espace)
    else {
        return Ok(avec_sol_des_photos);
    };
    let proche = |t: &Triangulation| lu.distance_a(t.position) < REUTILISATION_SOL;
    let avec_sol_lu = match trianguler(visees, au_sol, Some(lu.sol)) {
        Ok(t) => t,
        Err(erreur) => {
            return if proche(&avec_sol_des_photos) {
                Err(erreur)
            } else {
                Ok(avec_sol_des_photos)
            };
        }
    };
    if proche(&avec_sol_des_photos) || proche(&avec_sol_lu) {
        Ok(avec_sol_lu)
    } else {
        Ok(avec_sol_des_photos)
    }
}

/// Où lire l'altitude du sol pour affiner `triangulation` (point au sol), sinon `None` : le point doit être calculé
/// en 3D, et aucun sol lu à moins de [`REUTILISATION_SOL`] de lui (`Triangulator._ask_ground`). L'appelant limite à
/// [`LECTURES_SOL_MAX`] lectures de suite et écarte les photos prises sur un pont.
pub fn sol_a_lire(triangulation: &Triangulation, sol_lu: Option<&SolAuPoint>) -> Option<LonLat> {
    if triangulation.methode != Methode::Espace {
        return None;
    }
    let deja_lu =
        sol_lu.is_some_and(|lu| lu.distance_a(triangulation.position) < REUTILISATION_SOL);
    (!deja_lu).then_some(triangulation.position)
}

/// Plus grand angle de croisement entre deux visées.
fn angle_maximal(visees: &[Visee]) -> f64 {
    let mut angles = Vec::new();
    for (i, a) in visees.iter().enumerate() {
        for b in &visees[i + 1..] {
            angles.push(angle_de_croisement(a.cap, b.cap));
        }
    }
    maximum(&angles)
}

/// Contrôles communs aux deux méthodes : le point est devant toutes les photos, et pas trop loin.
fn controler_distances(distances: &[f64]) -> Result<(), ErreurTriangulation> {
    if minimum(distances) < 0.5 {
        return Err(ErreurTriangulation::PasDevantLesPhotos);
    }
    if maximum(distances) > DISTANCE_MAX {
        return Err(ErreurTriangulation::TropLoin);
    }
    Ok(())
}

/// Résultat de [`trianguler`] pour l'intersection en plan.
fn resultat_en_plan(
    visees: &[Visee],
    origine: LonLat,
    angle: f64,
) -> Result<Triangulation, ErreurTriangulation> {
    let rayons: Vec<Rayon> = visees
        .iter()
        .map(|v| {
            let local = vers_local(v.position, origine);
            let h = v.cap.to_radians();
            Rayon {
                x: local.est,
                y: local.nord,
                dx: h.sin(),
                dy: h.cos(),
            }
        })
        .collect();
    let precisions: Vec<f64> = visees.iter().map(precision_gps).collect();
    let erreurs: Vec<f64> = visees.iter().map(erreur_de_cap).collect();
    let gps_suppose = visees.iter().any(|v| v.precision_gps.is_none());

    // Normales Σ w (I - d dᵀ) X = Σ w (I - d dᵀ) P ; première passe sans pondération, puis poids recalculés à partir
    // des distances au point trouvé.
    let poids_selon = |distances: &[f64]| -> Vec<f64> {
        (0..distances.len())
            .map(|i| 1.0 / ecart_lateral(distances[i], precisions[i], erreurs[i]).powi(2))
            .collect()
    };
    let mut poids = vec![1.0; rayons.len()];
    let (mut x, mut y) = (0.0, 0.0);
    for _ in 0..ITERATIONS {
        let (a11, a12, a22, b1, b2) = normales(&rayons, &poids);
        let det = a11 * a22 - a12 * a12;
        if !det.is_finite() || det.abs() < 1e-9 * plus_grand(a11 + a22, 1e-12).powi(2) {
            return Err(ErreurTriangulation::Paralleles);
        }
        x = (a22 * b1 - a12 * b2) / det;
        y = (a11 * b2 - a12 * b1) / det;
        poids = poids_selon(&distances_le_long(&rayons, x, y));
    }

    let distances = distances_le_long(&rayons, x, y);
    // Écart perpendiculaire de chaque visée au point
    let residus: Vec<f64> = rayons
        .iter()
        .map(|r| ((x - r.x) * r.dy - (y - r.y) * r.dx).abs())
        .collect();
    let ecarts: Vec<f64> = (0..rayons.len())
        .map(|i| residus[i] / ecart_lateral(distances[i], precisions[i], erreurs[i]))
        .collect();
    controler_distances(&distances)?;

    // Incertitude : chaque visée est décalée latéralement d'environ l'écart latéral (erreur de cap et position GPS).
    // Covariance du point = (Σ w (I - d dᵀ))⁻¹, w = 1 / décalage² ; on garde le grand axe.
    let (c11, c12, c22, _, _) = normales(&rayons, &poids_selon(&distances));
    let det_c = c11 * c22 - c12 * c12;
    let (covariance, mut incertitude) = if det_c > 0.0 {
        // Valeurs propres de l'inverse = inverses des valeurs propres : on prend la plus petite
        let moitie = (c11 + c22) / 2.0;
        let plus_petite = moitie - plus_grand(moitie * moitie - det_c, 0.0).sqrt();
        let incertitude = if plus_petite > 0.0 {
            1.0 / plus_petite.sqrt()
        } else {
            f64::INFINITY
        };
        (Some([c22 / det_c, -c12 / det_c, c11 / det_c]), incertitude)
    } else {
        (None, f64::INFINITY)
    };

    // Photos d'une même séquence : leur décalage de position GPS et leur erreur de cap (fixation de la caméra) sont
    // presque les mêmes ; ils déplacent le point d'un bloc et ne se compensent pas entre visées. L'incertitude ne
    // descend pas sous cette part commune.
    let mut relative = finie(incertitude);
    if meme_sequence(visees) {
        let commune =
            moyenne(&precisions).hypot(moyenne(&distances) * moyenne(&erreurs).to_radians().tan());
        incertitude = plus_grand(incertitude, commune);
        relative = covariance.and_then(|c| finie(incertitude_relative(visees, &distances, c)));
    }

    let carres: Vec<f64> = residus.iter().map(|r| r * r).collect();
    Ok(Triangulation {
        position: vers_geographique(PointLocal { est: x, nord: y }, origine),
        ecart: maximum(&ecarts),
        altitude: None,
        methode: Methode::Plan,
        origine_sol: None,
        distances,
        angle,
        rms: (somme(carres.iter().copied()) / carres.len() as f64).sqrt(),
        incertitude: finie(incertitude),
        incertitude_relative: relative,
        covariance,
        gps: maximum(&precisions),
        gps_suppose,
        inclinaison_commune: None,
    })
}

/// Déplacement horizontal du point (m) quand l'inclinaison de toutes les visées d'une même séquence varie ensemble
/// de ±[`INCLINAISON_COMMUNE`] (photo calée) ou ±[`ERREUR_INCLINAISON_NON_CALEE`] (non calée) : part commune de
/// l'erreur d'inclinaison, que la pondération des visées, qui les suppose indépendantes, ne compte pas. Séquences
/// différentes : parts indépendantes, cumulées. Les photos sans séquence forment un groupe. `None` : calcul
/// impossible (infini en Python).
fn inclinaison_commune(
    visees: &[Visee],
    solution: &Solution3d,
    au_sol: bool,
    altitude_sol: Option<AltitudeSol>,
) -> Option<f64> {
    let mut sequences: Vec<&Option<String>> = Vec::new();
    for v in visees {
        if !sequences.contains(&&v.sequence) {
            sequences.push(&v.sequence);
        }
    }
    let mut total = 0.0;
    for sequence in sequences {
        let mut pire = 0.0_f64;
        for signe in [-1.0, 1.0] {
            let decalees: Vec<Visee> = visees
                .iter()
                .map(|v| {
                    let mut decalee = v.clone();
                    if &v.sequence == sequence {
                        let amplitude = if v.erreur_inclinaison.is_some() {
                            INCLINAISON_COMMUNE
                        } else {
                            ERREUR_INCLINAISON_NON_CALEE
                        };
                        decalee.inclinaison = v.inclinaison.map(|e| e + signe * amplitude);
                    }
                    decalee
                })
                .collect();
            let deplacee = trianguler_3d(&decalees, au_sol, altitude_sol)?;
            pire = plus_grand(
                pire,
                (deplacee.x - solution.x).hypot(deplacee.y - solution.y),
            );
        }
        total += pire * pire;
    }
    Some(total.sqrt())
}

/// Résultat de [`trianguler`] pour l'intersection dans l'espace (voir [`trianguler_3d`]).
fn resultat_3d(
    visees: &[Visee],
    solution: &Solution3d,
    angle: f64,
    au_sol: bool,
    altitude_sol: Option<AltitudeSol>,
) -> Result<Triangulation, ErreurTriangulation> {
    let Solution3d {
        x,
        y,
        z,
        covariance,
        distances,
        origine,
    } = solution;
    controler_distances(distances)?;
    let precisions: Vec<f64> = visees.iter().map(precision_gps).collect();
    let horizontale = [covariance[0][0], covariance[0][1], covariance[1][1]];
    let mut incertitude = demi_grand_axe(horizontale[0], horizontale[1], horizontale[2]);
    let mut relative = incertitude;
    if meme_sequence(visees) {
        // Part commune aux photos d'une séquence (voir `resultat_en_plan`).
        // `web-measures` n'y compte pas l'erreur de cap commune : la position sur la carte passait alors pour plus sûre
        // que la position par rapport aux photos.
        relative = incertitude_relative(visees, distances, horizontale);
        incertitude = plus_grand(plus_grand(incertitude, moyenne(&precisions)), relative);
    }
    let mut residus = Vec::new();
    let mut ecarts = Vec::new();
    for (v, &t) in visees.iter().zip(distances) {
        let Some(r) = Rayon3d::nouveau(v, *origine) else {
            continue;
        };
        let ecart = [x - r.p[0], y - r.p[1], z - r.p[2]];
        let r_lateral = produit_scalaire(ecart, r.lateral).abs();
        let r_haut = produit_scalaire(ecart, r.haut).abs();
        residus.push(r_lateral.hypot(r_haut));
        let sigma_lateral = ecart_lateral(t, r.precision, r.erreur_cap);
        ecarts.push((r_lateral / sigma_lateral).hypot(r_haut / r.ecart_vertical(t)));
    }
    let carres: Vec<f64> = residus.iter().map(|r| r * r).collect();
    let commune = inclinaison_commune(visees, solution, au_sol, altitude_sol);
    Ok(Triangulation {
        position: vers_geographique(PointLocal { est: *x, nord: *y }, *origine),
        ecart: maximum(&ecarts),
        altitude: Some(*z),
        methode: Methode::Espace,
        origine_sol: au_sol.then_some(if altitude_sol.is_some() {
            OrigineSol::LueAuPoint
        } else {
            OrigineSol::Photos
        }),
        distances: distances.clone(),
        angle,
        rms: (somme(carres.iter().copied()) / carres.len() as f64).sqrt(),
        incertitude: commune.and_then(|c| finie(incertitude.hypot(c))),
        incertitude_relative: commune.and_then(|c| finie(relative.hypot(c))),
        covariance: Some(horizontale),
        gps: maximum(&precisions),
        gps_suppose: visees.iter().any(|v| v.precision_gps.is_none()),
        inclinaison_commune: commune,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIJON: LonLat = LonLat {
        lon: 5.0415,
        lat: 47.3220,
    };

    /// Point situé à (est, nord) mètres de Dijon.
    fn point(est: f64, nord: f64) -> LonLat {
        vers_geographique(PointLocal { est, nord }, DIJON)
    }

    fn cap_vers(depuis: LonLat, vers: LonLat) -> f64 {
        let p = vers_local(vers, depuis);
        p.est.atan2(p.nord).to_degrees().rem_euclid(360.0)
    }

    fn distance(a: LonLat, b: LonLat) -> f64 {
        let p = vers_local(b, a);
        p.est.hypot(p.nord)
    }

    fn visee_vers(photo: LonLat, cible: LonLat) -> Visee {
        Visee::new(photo, cap_vers(photo, cible))
    }

    fn erreur_de(resultat: Result<Triangulation, ErreurTriangulation>) -> ErreurTriangulation {
        resultat.unwrap_err()
    }

    #[test]
    fn deux_visees_exactes() {
        let cible = point(15.0, 30.0);
        let photos = [point(0.0, 0.0), point(20.0, 0.0)];
        let visees: Vec<Visee> = photos
            .iter()
            .map(|&p| Visee {
                precision_gps: Some(2.0),
                ..visee_vers(p, cible)
            })
            .collect();
        let r = trianguler(&visees, false, None).unwrap();
        assert!(distance(r.position, cible) < 0.001);
        for (d, photo) in r.distances.iter().zip(photos) {
            assert!((d - distance(photo, cible)).abs() < 0.01);
        }
        assert!(r.rms < 0.001);
        assert!(!r.gps_suppose);
        assert_eq!(r.methode, Methode::Plan);
    }

    #[test]
    fn precision_gps_supposee_et_la_pire_retenue() {
        let cible = point(15.0, 30.0);
        let precisions = [Some(2.0), None, Some(4.0)];
        let visees: Vec<Visee> = [point(0.0, 0.0), point(20.0, 0.0), point(40.0, 5.0)]
            .iter()
            .zip(precisions)
            .map(|(&p, precision_gps)| Visee {
                precision_gps,
                ..visee_vers(p, cible)
            })
            .collect();
        let r = trianguler(&visees, false, None).unwrap();
        assert!(r.gps_suppose);
        assert_eq!(r.gps, 4.0);
    }

    /// Visées d'une même séquence vers `cible`, avec une précision GPS annoncée.
    fn visees_d_une_sequence(cible: LonLat, photos: &[LonLat], precision: f64) -> Vec<Visee> {
        photos
            .iter()
            .map(|&p| Visee {
                precision_gps: Some(precision),
                sequence: Some("s".to_owned()),
                ..visee_vers(p, cible)
            })
            .collect()
    }

    /// Incertitude par rapport aux photos obtenue en déplaçant une à une les photos et les caps : somme des covariances
    /// des erreurs propres, puis glissement de tous les caps ensemble.
    fn relative_par_deplacements(visees: &[Visee]) -> f64 {
        let reference = trianguler(visees, false, None).unwrap().position;
        let deplacement = |v: &[Visee]| {
            let p = vers_local(trianguler(v, false, None).unwrap().position, reference);
            (p.est, p.nord)
        };
        let (mut c11, mut c12, mut c22) = (0.0, 0.0, 0.0);
        for i in 0..visees.len() {
            let propre = erreur_propre(&visees[i]);
            for (est, nord, cap) in [
                (propre, 0.0, 0.0),
                (0.0, propre, 0.0),
                (0.0, 0.0, erreur_de_cap(&visees[i])),
            ] {
                let mut v = visees.to_vec();
                v[i].position = vers_geographique(PointLocal { est, nord }, v[i].position);
                v[i].cap += cap;
                let (x, y) = deplacement(&v);
                c11 += x * x;
                c12 += x * y;
                c22 += y * y;
            }
        }
        let mut tournees = visees.to_vec();
        for v in &mut tournees {
            v.cap += erreur_de_cap(v);
        }
        let (x, y) = deplacement(&tournees);
        demi_grand_axe(c11, c12, c22).hypot(x.hypot(y))
    }

    #[test]
    fn l_incertitude_relative_est_celle_des_erreurs_propres_et_du_cap_commun() {
        let cible = point(5.0, 0.0);
        for (nords, precision) in [
            (vec![-14.0, 6.0], 4.0),
            (vec![-14.0, -6.0], 4.0),
            (vec![-14.0, -6.0, 2.0], 4.0),
            (vec![-14.0, 6.0], 0.02),
        ] {
            let photos: Vec<LonLat> = nords.iter().map(|&n| point(0.0, n)).collect();
            let visees = visees_d_une_sequence(cible, &photos, precision);
            let calculee = trianguler(&visees, false, None)
                .unwrap()
                .incertitude_relative
                .unwrap();
            let attendue = relative_par_deplacements(&visees);
            assert!(
                (calculee / attendue - 1.0).abs() < 0.06,
                "{nords:?}, {precision} m : {calculee} au lieu de {attendue}"
            );
        }
    }

    #[test]
    fn le_decalage_commun_d_une_sequence_ne_compte_que_sur_la_carte() {
        let cible = point(5.0, 0.0);
        let photos = [point(0.0, -14.0), point(0.0, 6.0)];
        let visees = visees_d_une_sequence(cible, &photos, 4.0);
        let ordinaire = trianguler(&visees, false, None).unwrap();
        assert!(ordinaire.incertitude.unwrap() >= 4.0);
        assert!(ordinaire.incertitude_relative.unwrap() < 1.0);
        // Un GPS de relevé fait mieux, sans toucher à la position ni à son incertitude sur la carte.
        let releve: Vec<Visee> = visees
            .into_iter()
            .map(|v| Visee {
                gps_de_releve: true,
                ..v
            })
            .collect();
        let releve = trianguler(&releve, false, None).unwrap();
        assert_eq!(releve.position, ordinaire.position);
        assert_eq!(releve.incertitude, ordinaire.incertitude);
        assert!(releve.incertitude_relative < ordinaire.incertitude_relative);
    }

    #[test]
    fn des_sequences_differentes_gardent_toute_la_precision_gps() {
        let photos = [point(0.0, -14.0), point(0.0, 6.0)];
        let mut visees = visees_d_une_sequence(point(5.0, 0.0), &photos, 4.0);
        visees[1].sequence = Some("autre".to_owned());
        let r = trianguler(&visees, false, None).unwrap();
        assert!(r.incertitude_relative.unwrap() > 4.0);
        assert_eq!(r.incertitude_relative, r.incertitude);
    }

    #[test]
    fn incertitude_croit_avec_l_erreur_gps() {
        let cible = point(15.0, 30.0);
        let avec = |precision: f64| {
            let visees: Vec<Visee> = [point(0.0, 0.0), point(20.0, 0.0)]
                .iter()
                .map(|&p| Visee {
                    precision_gps: Some(precision),
                    ..visee_vers(p, cible)
                })
                .collect();
            trianguler(&visees, false, None)
                .unwrap()
                .incertitude
                .unwrap()
        };
        assert!(avec(5.0) > avec(1.0));
    }

    #[test]
    fn erreurs_de_visees() {
        let cible = point(15.0, 30.0);
        let (a, b) = (point(0.0, 0.0), point(20.0, 0.0));
        assert_eq!(
            erreur_de(trianguler(&[visee_vers(a, cible)], false, None)),
            ErreurTriangulation::MoinsDeDeuxVisees
        );
        let paralleles = [Visee::new(a, 0.0), Visee::new(b, 0.0)];
        assert_eq!(
            erreur_de(trianguler(&paralleles, false, None)),
            ErreurTriangulation::PresqueParalleles(0.0)
        );
        let derriere: Vec<Visee> = [a, b]
            .iter()
            .map(|&p| Visee::new(p, (cap_vers(p, cible) + 180.0) % 360.0))
            .collect();
        assert_eq!(
            erreur_de(trianguler(&derriere, false, None)),
            ErreurTriangulation::PasDevantLesPhotos
        );
        let loin = point(10.0, 800.0);
        let visees = [
            visee_vers(point(0.0, 0.0), loin),
            visee_vers(point(100.0, 0.0), loin),
        ];
        assert_eq!(
            erreur_de(trianguler(&visees, false, None)),
            ErreurTriangulation::TropLoin
        );
    }

    #[test]
    fn messages_comme_en_python() {
        assert_eq!(
            ErreurTriangulation::PresqueParalleles(2.4).to_string(),
            "Visées presque parallèles (2°) : visez l'objet depuis une photo plus décalée sur le côté."
        );
        assert_eq!(
            ErreurTriangulation::TropLoin.to_string(),
            "Point trouvé à plus de 500 m : visées trop peu sécantes ou objets différents."
        );
    }

    #[test]
    fn angles_de_croisement() {
        assert!((angle_de_croisement(10.0, 100.0) - 90.0).abs() < 1e-12);
        assert!((angle_de_croisement(0.0, 179.0) - 1.0).abs() < 1e-12);
        assert!((angle_de_croisement(350.0, 10.0) - 20.0).abs() < 1e-12);
        assert!(angle_de_croisement(30.0, 210.0).abs() < 1e-12);
    }

    #[test]
    fn erreur_de_cap_selon_le_materiel() {
        let visee = |precision_gps, cap_precis, erreur_cap| Visee {
            precision_gps,
            cap_precis,
            erreur_cap,
            ..Visee::new(DIJON, 0.0)
        };
        assert_eq!(erreur_de_cap(&visee(None, false, None)), ERREUR_CAP);
        assert_eq!(
            erreur_de_cap(&visee(Some(1.5), true, None)),
            ERREUR_CAP_RELEVE
        );
        assert_eq!(erreur_de_cap(&visee(Some(5.0), true, None)), ERREUR_CAP);
        assert_eq!(erreur_de_cap(&visee(Some(1.0), true, Some(0.2))), 0.2);
    }

    #[test]
    fn meme_sequence_plus_incertaine_que_des_sequences_differentes() {
        let cible = point(0.0, 30.0);
        let avec = |sequences: &dyn Fn(usize) -> String| {
            let visees: Vec<Visee> = (-4..=4)
                .map(|k| point(5.0 * k as f64, 0.0))
                .enumerate()
                .map(|(i, p)| Visee {
                    precision_gps: Some(2.0),
                    sequence: Some(sequences(i)),
                    ..visee_vers(p, cible)
                })
                .collect();
            trianguler(&visees, false, None)
                .unwrap()
                .incertitude
                .unwrap()
        };
        let independantes = avec(&|i| format!("s{i}"));
        let commune = avec(&|_| "a".to_string());
        assert!(commune > independantes);
        assert!(commune >= 2.0); // au moins le décalage GPS commun
    }

    /// Rue nord-sud, photos RTK sur l'axe (caméra à 2,2 m au-dessus d'un sol à 300 m, montant de 2 %) ; bord de
    /// trottoir visé vers l'avant : visées presque alignées.
    mod en_3d {
        use super::*;

        fn sol(nord: f64) -> f64 {
            300.0 + 0.02 * nord
        }

        /// Visées vers `cible` (est, nord, altitude) depuis des photos de la rue aux abscisses `nords`.
        fn visees(cible: [f64; 3], nords: &[f64]) -> Vec<Visee> {
            nords
                .iter()
                .map(|&nord| {
                    let photo = point(0.0, nord);
                    let z_camera = sol(nord) + 2.2;
                    let (est, devant) = (cible[0], cible[1] - nord);
                    let elevation = (cible[2] - z_camera).atan2(est.hypot(devant)).to_degrees();
                    Visee {
                        precision_gps: Some(0.1),
                        cap_precis: true,
                        sequence: Some("s".to_string()),
                        inclinaison: Some(elevation),
                        altitude: Some(z_camera),
                        erreur_inclinaison: Some(0.2),
                        altitude_sol: Some(sol(nord)),
                        ..visee_vers(photo, point(cible[0], cible[1]))
                    }
                })
                .collect()
        }

        fn cible_au_sol() -> [f64; 3] {
            [3.0, 13.0, sol(13.0)] // au sol, 3 m sur le côté
        }

        #[test]
        fn point_exact() {
            let cible = cible_au_sol();
            for au_sol in [false, true] {
                let r = trianguler(&visees(cible, &[0.0, 5.0]), au_sol, None).unwrap();
                assert_eq!(r.methode, Methode::Espace);
                assert!(distance(r.position, point(3.0, 13.0)) < 0.01);
                assert!((r.altitude.unwrap() - cible[2]).abs() < 0.01);
                assert!((r.distances[0] - 3.0_f64.hypot(13.0)).abs() < 0.1);
                assert!(r.rms < 0.01);
            }
        }

        #[test]
        fn l_incertitude_relative_garde_l_inclinaison_commune_sans_le_decalage_gps() {
            let mut v = visees(cible_au_sol(), &[0.0, 5.0]);
            for visee in &mut v {
                visee.precision_gps = Some(4.0);
            }
            let r = trianguler(&v, true, None).unwrap();
            assert_eq!(r.methode, Methode::Espace);
            let relative = r.incertitude_relative.unwrap();
            assert!(
                r.incertitude.unwrap() >= 4.0 && relative < 2.0,
                "{relative}"
            );
            assert!(relative > r.inclinaison_commune.unwrap());
        }

        #[test]
        fn sol_lu_garde_seulement_pres_du_point() {
            let cible = cible_au_sol();
            let bosse = [cible[0], cible[1], cible[2] + 0.3];
            let v = visees(bosse, &[0.0, 5.0]);
            let sol_de_la_bosse = AltitudeSol::lidar(bosse[2]);
            let lu_a = |est: f64, nord: f64| SolAuPoint {
                position: point(est, nord),
                sol: sol_de_la_bosse,
            };
            let des_photos = trianguler(&v, true, None).unwrap();
            // Lu au point visé : servi, le point se rapproche de la cible
            let r = trianguler_avec_sol_lu(&v, true, Some(&lu_a(3.0, 13.0))).unwrap();
            assert_eq!(r.origine_sol, Some(OrigineSol::LueAuPoint));
            assert!(distance(r.position, point(3.0, 13.0)) < 0.02);
            // Lu à 50 m de là : ignoré, même résultat que sans lecture
            let loin = trianguler_avec_sol_lu(&v, true, Some(&lu_a(3.0, 63.0))).unwrap();
            assert_eq!(loin, des_photos);
            // Point non visé au sol : lecture ignorée
            let pas_au_sol = trianguler_avec_sol_lu(&v, false, Some(&lu_a(3.0, 13.0))).unwrap();
            assert_eq!(pas_au_sol, trianguler(&v, false, None).unwrap());
            // Lu au point trouvé avec le sol des photos : servi aussi
            let a = des_photos.position;
            let lecture_proche_des_photos = SolAuPoint {
                position: a,
                sol: sol_de_la_bosse,
            };
            let r = trianguler_avec_sol_lu(&v, true, Some(&lecture_proche_des_photos)).unwrap();
            assert_eq!(r.origine_sol, Some(OrigineSol::LueAuPoint));
        }

        #[test]
        fn lecture_du_sol_demandee_selon_le_point() {
            let v = visees(cible_au_sol(), &[0.0, 5.0]);
            let r = trianguler(&v, true, None).unwrap();
            let lu = |position| SolAuPoint {
                position,
                sol: AltitudeSol::lidar(300.0),
            };
            assert_eq!(sol_a_lire(&r, None), Some(r.position));
            assert_eq!(
                sol_a_lire(&r, Some(&lu(point(3.0, 63.0)))),
                Some(r.position)
            );
            assert_eq!(sol_a_lire(&r, Some(&lu(point(3.0, 13.5)))), None);
            // Point en plan : rien à lire
            let en_plan = trianguler(&visees(cible_au_sol(), &[0.0, 5.0]), true, None)
                .map(|t| Triangulation {
                    methode: Methode::Plan,
                    ..t
                })
                .unwrap();
            assert_eq!(sol_a_lire(&en_plan, None), None);
        }

        #[test]
        fn visees_paralleles_resolues_en_3d_pas_en_plan() {
            // Point droit devant, caps identiques : en plan, impossible ; en 3D, les inclinaisons les fixent
            let cible = [0.0, 15.0, sol(15.0)];
            let r = trianguler(&visees(cible, &[0.0, 5.0]), true, None).unwrap();
            assert!(distance(r.position, point(0.0, 15.0)) < 0.05);
            let sans_altitude: Vec<Visee> = visees(cible, &[0.0, 5.0])
                .into_iter()
                .map(|v| Visee {
                    altitude: None,
                    ..v
                })
                .collect();
            assert!(trianguler(&sans_altitude, true, None).is_err());
        }

        #[test]
        fn altitude_lidar_lue_au_point() {
            // Route qui se relève de 30 cm au point visé (dévers, bombement) : le sol prolongé depuis les photos se
            // trompe, l'altitude LiDAR lue au point non
            let cible = cible_au_sol();
            let bosse = [cible[0], cible[1], cible[2] + 0.3];
            let v = visees(bosse, &[0.0, 5.0]);
            let photos = trianguler(&v, true, None).unwrap();
            let lidar = trianguler(&v, true, Some(AltitudeSol::lidar(bosse[2]))).unwrap();
            assert_eq!(photos.origine_sol, Some(OrigineSol::Photos));
            assert_eq!(lidar.origine_sol, Some(OrigineSol::LueAuPoint));
            let (e_photos, e_lidar) = (
                distance(photos.position, point(3.0, 13.0)),
                distance(lidar.position, point(3.0, 13.0)),
            );
            assert!(e_lidar < 0.02);
            assert!(e_photos > 5.0 * e_lidar);
            // Sans sol sous les photos, l'altitude lue au point suffit au calcul 3D
            let sans_sol: Vec<Visee> = v
                .into_iter()
                .map(|v| Visee {
                    altitude_sol: None,
                    ..v
                })
                .collect();
            let r = trianguler(&sans_sol, true, Some(AltitudeSol::lidar(bosse[2]))).unwrap();
            assert_eq!(r.methode, Methode::Espace);
        }

        #[test]
        fn erreur_du_sol_croit_avec_la_dispersion() {
            let cible = cible_au_sol();
            let serre = trianguler(&visees(cible, &[0.0, 5.0]), true, None).unwrap();
            let large: Vec<Visee> = visees(cible, &[0.0, 5.0])
                .into_iter()
                .map(|v| Visee {
                    dispersion_sol: Some(0.2),
                    ..v
                })
                .collect();
            let large = trianguler(&large, true, None).unwrap();
            assert!(large.incertitude.unwrap() > serre.incertitude.unwrap());
            let v = visees(cible, &[0.0, 5.0]);
            let (_, pres) = sol_tire_des_photos(&v, 0.0, 2.5, DIJON).unwrap();
            let (_, loin) = sol_tire_des_photos(&v, 0.0, 30.0, DIJON).unwrap();
            assert!((pres - ERREUR_SOL).abs() < 1e-12);
            assert!(loin > pres);
        }

        #[test]
        fn inclinaison_commune_plus_forte_quand_non_calee() {
            let cible = cible_au_sol();
            let calee = trianguler(&visees(cible, &[0.0, 5.0]), true, None).unwrap();
            let non_calee: Vec<Visee> = visees(cible, &[0.0, 5.0])
                .into_iter()
                .map(|v| Visee {
                    erreur_inclinaison: None,
                    ..v
                })
                .collect();
            let non_calee = trianguler(&non_calee, true, None).unwrap();
            let (c, n) = (
                calee.inclinaison_commune.unwrap(),
                non_calee.inclinaison_commune.unwrap(),
            );
            assert!(n > 10.0 * c);
            assert!(non_calee.incertitude.unwrap() >= n);
        }

        #[test]
        fn croisement_fort_reste_en_plan() {
            // Visées bien croisées : les caps suffisent, calcul en plan
            let r = trianguler(&visees([8.0, 9.0, sol(9.0)], &[0.0, 5.0]), true, None).unwrap();
            assert!(r.angle > ANGLE_FORT);
            assert_eq!(r.methode, Methode::Plan);
        }

        #[test]
        fn repli_en_plan_si_une_donnee_manque() {
            let cible = cible_au_sol();
            let mut v = visees(cible, &[-10.0, 0.0]);
            v[1].altitude = None; // une photo sans altitude vérifiée
            assert_eq!(trianguler(&v, true, None).unwrap().methode, Methode::Plan);
            let sans_sol: Vec<Visee> = visees(cible, &[-10.0, 0.0])
                .into_iter()
                .map(|v| Visee {
                    altitude_sol: None,
                    ..v
                })
                .collect();
            assert_eq!(
                trianguler(&sans_sol, true, None).unwrap().methode,
                Methode::Plan
            );
            assert_eq!(
                trianguler(&sans_sol, false, None).unwrap().methode,
                Methode::Espace
            ); // point hors sol
        }

        #[test]
        fn ecart_vertical_normalise_par_l_erreur_verticale() {
            // Résidu purement vertical, puis purement latéral, sur une solution donnée
            let base = |position: LonLat, cap: f64| Visee {
                precision_gps: Some(2.0),
                erreur_cap: Some(5.0),
                inclinaison: Some(0.0),
                altitude: Some(302.2),
                erreur_inclinaison: Some(0.1),
                ..Visee::new(position, cap)
            };
            let origine = DIJON;
            let visees = [base(origine, 0.0), base(point(10.0, 10.0), 270.0)];
            let covariance = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
            let solution = |x: f64, z: f64| Solution3d {
                x,
                y: 10.0,
                z,
                covariance,
                distances: vec![10.0, 10.0],
                origine,
            };
            let vertical = resultat_3d(&visees, &solution(0.0, 303.2), 90.0, false, None).unwrap();
            let sigma_haut =
                (10.0 * ERREUR_POINTE.hypot(0.1).to_radians().tan()).hypot(ERREUR_ALTITUDE);
            assert!((vertical.ecart - 1.0 / sigma_haut).abs() < 1e-5);
            let lateral = resultat_3d(&visees, &solution(1.0, 302.2), 90.0, false, None).unwrap();
            assert!((lateral.ecart - 1.0 / ecart_lateral(10.0, 2.0, 5.0)).abs() < 1e-5);
        }

        #[test]
        fn matrice_singuliere_sans_solution() {
            let v = Visee {
                precision_gps: Some(1e4),
                erreur_inclinaison: Some(10.0),
                inclinaison: Some(-3.0),
                altitude: Some(302.0),
                ..Visee::new(DIJON, 20.0)
            };
            assert_eq!(trianguler_3d(&[v.clone(), v], false, None), None);
        }

        #[test]
        fn sol_lu_eloigne_qui_echoue_n_empeche_pas_la_triangulation() {
            let cible = point(0.0, 15.0);
            let p1 = point(-2.0, 0.0);
            let p2 = point(2.0, 0.0);
            let v = |p: LonLat| Visee {
                precision_gps: Some(0.5),
                inclinaison: Some((-2.0_f64).atan2(15.0).to_degrees()),
                altitude: Some(302.0),
                altitude_sol: Some(300.0),
                ..visee_vers(p, cible)
            };
            let visees = [v(p1), v(p2)];
            let sol_loin = SolAuPoint {
                position: point(0.0, 45.0),
                // Sol absurde : forcerait le point derrière les photos s'il était utilisé.
                sol: AltitudeSol::lidar(350.0),
            };
            let sans = trianguler_avec_sol_lu(&visees, true, None).expect("sans sol lu");
            let avec =
                trianguler_avec_sol_lu(&visees, true, Some(&sol_loin)).expect("sol éloigné ignoré");
            assert_eq!(avec.position, sans.position);
        }

        #[test]
        fn l_incertitude_en_3d_compte_l_erreur_de_cap_commune() {
            let mut depassements = 0;
            for (demi_ecart, distance) in [(1.0, 10.0), (2.0, 20.0), (3.0, 30.0), (4.0, 30.0)] {
                let cible = point(0.0, distance);
                let visees = [-demi_ecart, demi_ecart].map(|est| Visee {
                    precision_gps: Some(0.05),
                    gps_de_releve: true,
                    sequence: Some("seq-rtk".to_owned()),
                    erreur_cap: Some(5.0),
                    inclinaison: Some((-2.0_f64).atan2(distance).to_degrees()),
                    altitude: Some(302.0),
                    erreur_inclinaison: Some(0.1),
                    ..visee_vers(point(est, 0.0), cible)
                });
                let r = trianguler(&visees, false, None).expect("triangulation 3D");
                assert_eq!(r.methode, Methode::Espace);
                let covariance = r.covariance.expect("covariance");
                let [c11, c12, c22] = covariance;
                let inclinaison = r.inclinaison_commune.expect("inclinaison commune");
                let avec_cap_commun = incertitude_relative(&visees, &r.distances, covariance);
                if avec_cap_commun > demi_grand_axe(c11, c12, c22).max(0.05) {
                    depassements += 1;
                    let attendue = avec_cap_commun.hypot(inclinaison);
                    assert!((r.incertitude.unwrap() - attendue).abs() < 1e-9);
                    assert!((r.incertitude_relative.unwrap() - attendue).abs() < 1e-9);
                }
                assert!(r.incertitude_relative <= r.incertitude);
            }
            assert!(depassements > 0, "l'essai doit couvrir le cas");
        }
    }

    #[test]
    fn inverse_3x3_et_altitude_nulle_sans_nan() {
        let nan = [[f64::NAN, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        assert!(inverse_3x3(&nan).is_none());
        let visees = [
            visee_vers(point(-2.0, 0.0), point(0.0, 10.0)),
            visee_vers(point(2.0, 0.0), point(0.0, 10.0)),
        ];
        let sol = AltitudeSol {
            altitude: 300.0,
            incertitude: 0.0,
        };
        if let Ok(r) = trianguler(&visees, true, Some(sol)) {
            assert!(r.position.lon.is_finite() && r.position.lat.is_finite());
        }
    }
}
