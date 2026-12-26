// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Incertitude d'une distance mesurée sur la vue du dessus (une photo, ou deux quand le véhicule masqué est comblé par une
//! voisine), et accélération latérale du véhicule.
//!
//! Porté de `web-measures` : `uncertainty`, `measureError`, `shownError` (`src/dessus-terrain.js`), `lateralOf` et `LEAN`
//! (`src/dessus.js`), révisé d'après les mesures de référence (`docs/VUE-DU-DESSUS.md` § 3ter). Deux photos : [`erreur_de_mesure_composee`]
//! (D3a) ; photos recalées sur leurs raccords (écart mesuré aux raccords, `seam` du site) : [`erreur_de_mesure_recalee`] (D4a). Les
//! points sont en mètres (est, nord) depuis la caméra.

use crate::dessus::cadre::{Cadre, DEMI_LONG, PIXEL};
use crate::dessus::pose::{OrigineInclinaison, PoseDessus, RaisonSolPlat, SigmaInclinaison};
use crate::dessus::source::{PhotoDessus, Photos};
use crate::repere::PointLocal;

/// Degrés d'inclinaison du véhicule par m/s² d'accélération latérale (5° par g) : `LEAN`, `src/dessus.js:80`.
pub const PENCHEMENT_PAR_ACCELERATION: f64 = 0.5;
/// Précision d'un clic sur la vue (écart-type, m) : un pixel de l'image. Valeur de départ, à vérifier en mesurant
/// plusieurs fois la même bande (choix de Visura, absent du site).
pub const PRECISION_CLIC: f64 = PIXEL;
/// Écarts-types dans l'incertitude affichée : environ 95 % des cas pour des erreurs gaussiennes (choix de Visura ; le
/// site affiche un écart-type, au moins 5 % de la longueur).
pub const ECARTS_TYPES_AFFICHES: f64 = 2.0;
/// Écart-type d'une loi normale par médiane des écarts absolus : la médiane de |x| vaut 0,6745 σ, donc σ = 1,4826 × médiane
/// (la constante de l'écart robuste de `alignJoin`, `src/dessus-cv.js`, et de l'ajustement des raccords).
pub const ECART_TYPE_PAR_MEDIANE: f64 = 1.4826;
/// Écart-type (m) de la position d'une photo par rapport à sa voisine quand les positions sont vérifiées :
/// `relative_sigma`, `py/web_pose.py:367`.
pub const POSITION_RELATIVE_VERIFIEE: f64 = 0.05;
/// Écart-type (m) de la position relative de deux photos sinon : `relative_sigma`, `py/web_pose.py:367`.
pub const POSITION_RELATIVE_SUPPOSEE: f64 = 0.3;
/// Portée (m) de la corrélation de l'écart du sol entre deux points (gaussienne : terrain lissé sur 2 m) :
/// `GROUND_CORRELATION`, `src/dessus-terrain.js:59`.
pub const PORTEE_CORRELATION_SOL: f64 = 2.0;
/// Distance minimale (m) entre deux positions successives pour lire une courbure : `lateralOf`, `src/dessus.js:93`.
const PAS_MIN: f64 = 1.0;
/// Distance maximale (m) entre deux positions successives : `lateralOf`, `src/dessus.js:93`.
const PAS_MAX: f64 = 15.0;
/// Accélération latérale maximale retenue (m/s²), qui écarte les pointes sur horodatages très proches : `lateralOf`,
/// `src/dessus.js:99`.
pub const ACCELERATION_MAX: f64 = 15.0;

fn distance(p: PointLocal, q: PointLocal) -> f64 {
    (p.est - q.est).hypot(p.nord - q.nord)
}

/// Écart-type (m) de la distance au sol entre `a` et `b` pour une caméra de `pose` : inclinaison autour des deux
/// axes du véhicule, hauteur, écart du sol au terrain utilisé. Les écarts du sol aux deux bouts sont
/// corrélés à courte distance (`uncertainty`, `src/dessus-terrain.js:89`).
pub fn incertitude(
    a: PointLocal,
    b: PointLocal,
    pose: &PoseDessus,
    sigma: SigmaInclinaison,
) -> f64 {
    let hauteur = pose.hauteur;
    let longueur = distance(a, b);
    // Point au sol vu après une petite rotation (degrés) d'axe horizontal (nx, ny)
    let deplace = |p: PointLocal, (nx, ny): (f64, f64), degres: f64| {
        let angle = degres.to_radians();
        let vx = p.est + angle * ny * -hauteur;
        let vy = p.nord - angle * nx * -hauteur;
        let vz = -hauteur + angle * (nx * p.nord - ny * p.est);
        let denominateur = (-vz).max(1e-6);
        PointLocal {
            est: vx * hauteur / denominateur,
            nord: vy * hauteur / denominateur,
        }
    };
    let ecart = |axe, degres| distance(deplace(a, axe, degres), deplace(b, axe, degres)) - longueur;
    let (sin, cos) = pose.cap.to_radians().sin_cos();
    let (vers_la_droite, vers_l_avant) = ((cos, -sin), (sin, cos));
    let echelle = longueur * pose.hauteur_sigma / hauteur;
    // Sol : un point vu en p s'écarte de p Δz / H ; la distance change de L Δz / H quand les deux écarts se suivent
    let (ua, ub) = if longueur > 0.0 {
        let (u_est, u_nord) = ((b.est - a.est) / longueur, (b.nord - a.nord) / longueur);
        (
            u_est * a.est + u_nord * a.nord,
            u_est * b.est + u_nord * b.nord,
        )
    } else {
        (0.0, 0.0)
    };
    let rho = (-0.5 * (longueur / PORTEE_CORRELATION_SOL).powi(2)).exp();
    let sol = (ua * ua + ub * ub - 2.0 * rho * ua * ub).max(0.0).sqrt() * pose.sigma_sol / hauteur;
    ecart(vers_la_droite, sigma.tangage)
        .hypot(ecart(vers_l_avant, sigma.roulis))
        .hypot(echelle)
        .hypot(sol)
}

/// Le véhicule penche-t-il en virage sans que l'inclinaison de la pose le sache ? Oui quand elle vient de la route ou
/// d'un tablier supposé plan, non quand elle vient des verticales de la photo (`layerOf`, `src/dessus.js:985`) ni des
/// raccords : le penchement y est vu (corrélation de 0,92 du roulis lu avec celui de la fenêtre, étude D4 du 18/12/2026).
fn inclinaison_sans_le_virage(pose: &PoseDessus) -> bool {
    match pose.origine_inclinaison {
        OrigineInclinaison::Route => true,
        OrigineInclinaison::Profil | OrigineInclinaison::Niveau => matches!(
            pose.sol_plat,
            Some(RaisonSolPlat::Case | RaisonSolPlat::SurUnPont)
        ),
        OrigineInclinaison::Verticales
        | OrigineInclinaison::VerticalesElargies
        | OrigineInclinaison::Raccords => false,
    }
}

/// Le point (est, nord depuis la caméra) est-il dans la vue : à 15 m au plus de la caméra et dans le cadre affiché ?
/// (Le véhicule masqué par D3 n'est pas encore pris en compte.)
fn dans_la_vue(p: PointLocal, cadre: &Cadre) -> bool {
    let (sin, cos) = cadre.axe.to_radians().sin_cos();
    let le_long = p.est * sin + p.nord * cos;
    let en_travers = p.est * cos - p.nord * sin;
    p.est.hypot(p.nord) <= DEMI_LONG
        && le_long.abs() <= cadre.demi_long
        && en_travers.abs() <= cadre.demi_large
}

/// Incertitude (m) d'une distance mesurée entre `a` et `b` sur la vue d'une seule photo, ou `None` si un bout est hors de
/// la vue (`measureError`, `src/dessus-terrain.js:170`). `acceleration_laterale` (m/s², 0 si inconnue) fait pencher le
/// véhicule de [`PENCHEMENT_PAR_ACCELERATION`] degrés par m/s², ajoutés en quadrature à l'incertitude du roulis quand
/// l'inclinaison vient de la route. La précision des deux clics s'y ajoute. L'incertitude de la hauteur est celle de la pose, déjà au moins [`RTK_SIGMA`] pour une hauteur
/// RTK.
///
/// [`RTK_SIGMA`]: crate::dessus::pose::RTK_SIGMA
pub fn erreur_de_mesure(
    a: PointLocal,
    b: PointLocal,
    pose: &PoseDessus,
    cadre: &Cadre,
    acceleration_laterale: f64,
) -> Option<f64> {
    if !dans_la_vue(a, cadre) || !dans_la_vue(b, cadre) {
        return None;
    }
    Some(erreur_sur_une_photo(a, b, pose, acceleration_laterale))
}

/// Inclinaison de la pose avec le penchement en virage ajouté au roulis (en quadrature) quand l'inclinaison vient de la
/// route ou d'un tablier plan : il ne s'ajoute qu'au roulis.
fn sigma_avec_le_virage(pose: &PoseDessus, acceleration_laterale: f64) -> SigmaInclinaison {
    let virage = if inclinaison_sans_le_virage(pose) {
        PENCHEMENT_PAR_ACCELERATION * acceleration_laterale
    } else {
        0.0
    };
    SigmaInclinaison {
        roulis: pose.sigma_inclinaison.roulis.hypot(virage),
        ..pose.sigma_inclinaison
    }
}

/// Précision de deux clics (m) : un pixel chacun.
fn precision_des_deux_clics() -> f64 {
    PRECISION_CLIC * 2.0_f64.sqrt()
}

/// Incertitude de la distance entre `a` et `b`, deux points vus par la même photo (mètres depuis sa caméra), clics compris.
pub(crate) fn erreur_sur_une_photo(
    a: PointLocal,
    b: PointLocal,
    pose: &PoseDessus,
    acceleration_laterale: f64,
) -> f64 {
    let sigma = sigma_avec_le_virage(pose, acceleration_laterale);
    incertitude(a, b, pose, sigma).hypot(precision_des_deux_clics())
}

/// Erreur (m) de la position d'un point vu par une photo, seul (le point en mètres depuis sa caméra) : inclinaison,
/// hauteur, écart du sol, en quadrature (`single`, `src/dessus-terrain.js:174`). Le site compte l'inclinaison
/// `(H² + d²) / H × σ` avec un seul écart-type. Visura en a deux : celui du tangage pèse pour un point devant ou derrière
/// le véhicule, celui du roulis pour un point sur le côté, `σ² = (σ_tangage² x² + σ_roulis² y²) / d²` pour un point à `x` m
/// devant et `y` m à droite ; à écarts-types égaux, c'est exactement le site (choix de Visura).
fn erreur_d_un_bout(p: PointLocal, pose: &PoseDessus, sigma: SigmaInclinaison) -> f64 {
    let hauteur = pose.hauteur;
    let (sin, cos) = pose.cap.to_radians().sin_cos();
    let (devant, a_droite) = (p.est * sin + p.nord * cos, p.est * cos - p.nord * sin);
    let distance = p.est.hypot(p.nord);
    let sigma_utile = if distance > 0.0 {
        ((sigma.tangage * devant).powi(2) + (sigma.roulis * a_droite).powi(2)).sqrt() / distance
    } else {
        sigma.tangage.hypot(sigma.roulis) / 2.0_f64.sqrt()
    };
    let inclinaison =
        (hauteur * hauteur + distance * distance) / hauteur * sigma_utile.to_radians();
    inclinaison
        .hypot(distance * pose.hauteur_sigma / hauteur)
        .hypot(distance * pose.sigma_sol / hauteur)
}

/// Incertitude (m) d'une distance entre `a` et `b` (mètres depuis la caméra de la photo affichée) quand la vue peut
/// mêler la photo affichée et ses voisines (véhicule masqué), ou `None` si un bout est hors de la vue
/// (`measureError`, `src/dessus-terrain.js:170`). Source de chaque bout : [`Photos::source`].
///
/// - Deux bouts sur la même photo : la formule de [`erreur_de_mesure`] avec la pose de cette photo et les points vus de sa
///   caméra (les erreurs d'inclinaison se compensent en partie).
/// - Sur deux photos : quadrature de l'erreur de chaque bout dans sa photo, de la position relative des deux photos
///   ([`POSITION_RELATIVE_VERIFIEE`] si `positions_verifiees`, sinon [`POSITION_RELATIVE_SUPPOSEE`]) et de la précision des
///   deux clics. Pas de recalage avant D4 : le site y ajoute l'écart mesuré aux raccords.
///
/// Le penchement en virage ne s'ajoute qu'au roulis, comme dans [`erreur_de_mesure`].
pub fn erreur_de_mesure_composee(
    a: PointLocal,
    b: PointLocal,
    photos: &Photos,
    positions_verifiees: bool,
    cadre: &Cadre,
    acceleration_laterale: f64,
) -> Option<f64> {
    if !dans_la_vue(a, cadre) || !dans_la_vue(b, cadre) {
        return None;
    }
    let (source_a, source_b) = (photos.source(a), photos.source(b));
    let (photo_a, photo_b) = (photos.photo(source_a), photos.photo(source_b));
    let depuis = |p: PointLocal, photo: &PhotoDessus| PointLocal {
        est: p.est - photo.position.est,
        nord: p.nord - photo.position.nord,
    };
    if source_a == source_b {
        let (local_a, local_b) = (depuis(a, photo_a), depuis(b, photo_a));
        return Some(erreur_sur_une_photo(
            local_a,
            local_b,
            photo_a.pose,
            acceleration_laterale,
        ));
    }
    let bout = |p: PointLocal, photo: &PhotoDessus| {
        let sigma = sigma_avec_le_virage(photo.pose, acceleration_laterale);
        erreur_d_un_bout(depuis(p, photo), photo.pose, sigma)
    };
    let position_relative = if positions_verifiees {
        POSITION_RELATIVE_VERIFIEE
    } else {
        POSITION_RELATIVE_SUPPOSEE
    };
    Some(
        bout(a, photo_a)
            .hypot(bout(b, photo_b))
            .hypot(position_relative)
            .hypot(precision_des_deux_clics()),
    )
}

/// Incertitude (m) d'une distance entre `a` et `b` (mètres depuis la caméra de la photo affichée) quand les photos sont
/// recalées sur leurs raccords ([`crate::dessus::raccords`]) : `ecart_restant` est l'écart médian (m, valeur absolue) qui
/// reste aux raccords après le recalage.
///
/// - Deux bouts sur deux photos qui sont toutes deux recalées (inclinaison [`OrigineInclinaison::Raccords`]) : les deux points
///   sont dans le repère de la photo affichée, qui est le leur. L'erreur est celle d'une seule photo, la photo affichée, avec
///   sa pose (inclinaison, hauteur, sol, clics compris) ; la position relative des photos n'y compte plus, mesurée par les
///   raccords. S'y ajoute en quadrature ce que les raccords n'ont pas supprimé : `ecart_restant` converti en écart-type,
///   [`ECART_TYPE_PAR_MEDIANE`] fois la médiane (loi normale, une seule fois : un bout de chaque photo, décalés l'un de l'autre
///   de cet écart).
/// - Tous les autres cas, dont une photo non recalée ou sol plat : [`erreur_de_mesure_composee`], inchangée.
///
/// Le penchement en virage ne s'ajoute pas au roulis d'une pose recalée : il est vu dans les raccords.
pub fn erreur_de_mesure_recalee(
    a: PointLocal,
    b: PointLocal,
    photos: &Photos,
    positions_verifiees: bool,
    ecart_restant: f64,
    cadre: &Cadre,
    acceleration_laterale: f64,
) -> Option<f64> {
    if !dans_la_vue(a, cadre) || !dans_la_vue(b, cadre) {
        return None;
    }
    let (source_a, source_b) = (photos.source(a), photos.source(b));
    let (photo_a, photo_b) = (photos.photo(source_a), photos.photo(source_b));
    let recalee =
        |photo: &PhotoDessus| photo.pose.origine_inclinaison == OrigineInclinaison::Raccords;
    if source_a == source_b || !recalee(photo_a) || !recalee(photo_b) {
        return erreur_de_mesure_composee(
            a,
            b,
            photos,
            positions_verifiees,
            cadre,
            acceleration_laterale,
        );
    }
    let affichee = &photos.affichee;
    let depuis = |p: PointLocal| PointLocal {
        est: p.est - affichee.position.est,
        nord: p.nord - affichee.position.nord,
    };
    let sur_la_photo_affichee =
        erreur_sur_une_photo(depuis(a), depuis(b), affichee.pose, acceleration_laterale);
    Some(sur_la_photo_affichee.hypot(ECART_TYPE_PAR_MEDIANE * ecart_restant))
}

/// [`erreur_de_mesure_recalee`] affichée : [`ECARTS_TYPES_AFFICHES`] fois l'erreur.
pub fn erreur_affichee_recalee(
    a: PointLocal,
    b: PointLocal,
    photos: &Photos,
    positions_verifiees: bool,
    ecart_restant: f64,
    cadre: &Cadre,
    acceleration_laterale: f64,
) -> Option<f64> {
    erreur_de_mesure_recalee(
        a,
        b,
        photos,
        positions_verifiees,
        ecart_restant,
        cadre,
        acceleration_laterale,
    )
    .map(|erreur| ECARTS_TYPES_AFFICHES * erreur)
}

/// [`erreur_de_mesure_composee`] affichée : [`ECARTS_TYPES_AFFICHES`] fois l'erreur.
pub fn erreur_affichee_composee(
    a: PointLocal,
    b: PointLocal,
    photos: &Photos,
    positions_verifiees: bool,
    cadre: &Cadre,
    acceleration_laterale: f64,
) -> Option<f64> {
    erreur_de_mesure_composee(
        a,
        b,
        photos,
        positions_verifiees,
        cadre,
        acceleration_laterale,
    )
    .map(|erreur| ECARTS_TYPES_AFFICHES * erreur)
}

/// Incertitude affichée : [`ECARTS_TYPES_AFFICHES`] fois [`erreur_de_mesure`]. `None` hors de la vue.
pub fn erreur_affichee(
    a: PointLocal,
    b: PointLocal,
    pose: &PoseDessus,
    cadre: &Cadre,
    acceleration_laterale: f64,
) -> Option<f64> {
    erreur_de_mesure(a, b, pose, cadre, acceleration_laterale)
        .map(|erreur| ECARTS_TYPES_AFFICHES * erreur)
}

/// Accélération latérale (m/s², valeur absolue) du véhicule au passage de la photo, d'après trois positions locales et
/// leurs instants (s) : la photo et ses voisines, dans n'importe quel ordre. `(v)² × courbure`, où `v` est la vitesse
/// moyenne des deux pas et la courbure celle du cercle passant par les trois points. 0 si un pas est hors de
/// 1 à 15 m, si les instants sont confondus ou si le résultat n'est pas fini ; plafonnée à [`ACCELERATION_MAX`]
/// (`lateralOf`, `src/dessus.js:82`).
pub fn acceleration_laterale(trois_points: [(PointLocal, f64); 3]) -> f64 {
    let mut points = trois_points;
    points.sort_by(|p, q| p.1.total_cmp(&q.1));
    let [(a, ta), (b, _), (c, tc)] = points;
    let (ab, bc, ac, duree) = (distance(a, b), distance(b, c), distance(a, c), tc - ta);
    let hors_bornes = |pas: f64| !(PAS_MIN..=PAS_MAX).contains(&pas);
    if hors_bornes(ab) || hors_bornes(bc) || ac <= 0.0 || duree <= 0.0 {
        return 0.0;
    }
    let produit_vectoriel =
        (b.est - a.est) * (c.nord - b.nord) - (b.nord - a.nord) * (c.est - b.est);
    let courbure = 2.0 * produit_vectoriel.abs() / (ab * bc * ac);
    let acceleration = ((ab + bc) / duree).powi(2) * courbure;
    if acceleration.is_finite() {
        acceleration.min(ACCELERATION_MAX)
    } else {
        0.0
    }
}

/// Jours écoulés entre le 1er janvier 1970 et le jour `an`-`mois`-`jour` du calendrier grégorien (algorithme de Howard
/// Hinnant, `days_from_civil`).
fn jours_depuis_1970(an: i64, mois: i64, jour: i64) -> i64 {
    let an = if mois <= 2 { an - 1 } else { an };
    let ere = an.div_euclid(400);
    let annee_de_l_ere = an - ere * 400;
    let mois_depuis_mars = (mois + 9) % 12;
    let jour_de_l_annee = (153 * mois_depuis_mars + 2) / 5 + jour - 1;
    let jour_de_l_ere =
        annee_de_l_ere * 365 + annee_de_l_ere / 4 - annee_de_l_ere / 100 + jour_de_l_annee;
    ere * 146_097 + jour_de_l_ere - 719_468
}

/// Instant (secondes depuis le 1er janvier 1970, UTC) d'une date ISO 8601 `AAAA-MM-JJThh:mm:ss[,fff]` suivie de `Z` ou
/// de `±hh:mm` (`Date.parse` du site dans `lateralOf`) ; sans fuseau, la date est comptée en UTC. `None` si elle est
/// illisible ou hors des bornes d'un calendrier.
pub fn instant_iso(date: &str) -> Option<f64> {
    let (jour, heure) = date.split_once('T')?;
    let mut parties = jour.split('-');
    let (an, mois, quantieme) = (
        parties.next()?.parse::<i64>().ok()?,
        parties.next()?.parse::<i64>().ok()?,
        parties.next()?.parse::<i64>().ok()?,
    );
    let debut_du_fuseau = heure.find(['Z', '+', '-']).unwrap_or(heure.len());
    let (horloge, fuseau) = heure.split_at(debut_du_fuseau);
    let mut parties = horloge.split(':');
    let (h, min, s) = (
        parties.next()?.parse::<f64>().ok()?,
        parties.next()?.parse::<f64>().ok()?,
        parties.next()?.parse::<f64>().ok()?,
    );
    let valide = (1..=12).contains(&mois)
        && (1..=31).contains(&quantieme)
        && (0.0..24.0).contains(&h)
        && (0.0..60.0).contains(&min)
        && (0.0..61.0).contains(&s)
        && parties.next().is_none();
    if !valide {
        return None;
    }
    let decalage = match fuseau {
        "" | "Z" => 0.0,
        _ => {
            let signe = if fuseau.starts_with('-') { -1.0 } else { 1.0 };
            let (dh, dmin) = fuseau[1..].split_once(':')?;
            let (dh, dmin) = (dh.parse::<u8>().ok()?, dmin.parse::<u8>().ok()?);
            if dh >= 24 || dmin >= 60 {
                return None;
            }
            signe * (f64::from(dh) * 3600.0 + f64::from(dmin) * 60.0)
        }
    };
    let jours = jours_depuis_1970(an, mois, quantieme) as f64;
    Some(jours * 86_400.0 + h * 3600.0 + min * 60.0 + s - decalage)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dessus::cadre::cadre;
    use crate::dessus::pose::{Connu, poser};
    use crate::dessus::terrain::PlanRoute;
    use crate::verticales::Verticales;
    use geo::geodesie::LonLat;

    const POSITION: LonLat = LonLat {
        lon: 5.0,
        lat: 47.0,
    };

    fn point(est: f64, nord: f64) -> PointLocal {
        PointLocal { est, nord }
    }

    /// Pose sur LiDAR HD : hauteur 2 m (±0,05 m), inclinaison de la route ±1°, sol à ±0,02 m.
    fn pose() -> PoseDessus {
        let route = PlanRoute {
            pente: 0.0,
            devers: 0.0,
            niveau: 300.0,
        };
        let pose = poser(&Connu {
            position: POSITION,
            cap: 0.0,
            verticales: None,
            verticales_elargies: None,
            profil: None,
            hauteurs_sequence: &[],
            hauteur_photo: None,
            route: Some(&route),
            case_sol_plat: false,
            sur_un_pont: false,
        });
        PoseDessus {
            hauteur: 2.0,
            hauteur_sigma: 0.05,
            ..pose
        }
    }

    /// Cadre vers le nord : ±15 m le long, ±8 m en travers.
    fn vue() -> Cadre {
        cadre(POSITION, 0.0, false, false)
    }

    // Valeurs de référence : formules de `uncertainty` du site (`src/dessus-terrain.js:89`) recalculées à part, pour
    // H = 2 m, 1° d'inclinaison, 0,05 m de hauteur et 0,02 m de sol.

    #[test]
    fn segment_en_face_de_la_camera() {
        let e = incertitude(
            point(-0.5, 5.0),
            point(0.5, 5.0),
            &pose(),
            SigmaInclinaison::egale(1.0),
        );
        assert!((e - 0.052_936_708_480_738_56).abs() < 1e-9, "{e}");
    }

    #[test]
    fn segment_loin_de_la_camera() {
        let e = incertitude(
            point(-1.0, 12.0),
            point(1.0, 12.0),
            &pose(),
            SigmaInclinaison::egale(1.0),
        );
        assert!((e - 0.240_176_570_446_593_96).abs() < 1e-9, "{e}");
    }

    #[test]
    fn segment_court_ou_la_correlation_du_sol_joue() {
        let (a, b) = (point(0.0, 5.0), point(0.0, 5.5));
        let e = incertitude(a, b, &pose(), SigmaInclinaison::egale(1.0));
        assert!((e - 0.052_769_880_976_436_66).abs() < 1e-9, "{e}");
        // Sol seul : 0,0139 m avec la corrélation, contre 0,0743 m si les deux bouts étaient indépendants
        let sol_seul = PoseDessus {
            hauteur_sigma: 0.0,
            ..pose()
        };
        let e = incertitude(a, b, &sol_seul, SigmaInclinaison::egale(0.0));
        assert!((e - 0.013_936_183_494_059_88).abs() < 1e-9, "{e}");
    }

    #[test]
    fn une_distance_nulle_n_a_pas_d_incertitude_de_sol_ni_d_echelle() {
        let e = incertitude(
            point(1.0, 4.0),
            point(1.0, 4.0),
            &pose(),
            SigmaInclinaison::egale(1.0),
        );
        assert!(e.abs() < 1e-12, "{e}");
    }

    #[test]
    fn la_precision_du_clic_s_ajoute_et_l_affichage_donne_deux_ecarts_types() {
        let (a, b) = (point(-0.5, 2.0), point(0.5, 2.0));
        let mesure = erreur_de_mesure(a, b, &pose(), &vue(), 0.0).unwrap();
        assert!((mesure - 0.038_262_780_280_354_8).abs() < 1e-9, "{mesure}");
        let affichee = erreur_affichee(a, b, &pose(), &vue(), 0.0).unwrap();
        assert!((affichee - 2.0 * mesure).abs() < 1e-12, "{affichee}");
    }

    #[test]
    fn le_tangage_et_le_roulis_suivent_les_axes_du_vehicule() {
        // Flèche de 6 m le long de la route, à 2 m à droite : le tangage y pèse plus que le roulis
        let sigma = |tangage, roulis| SigmaInclinaison { tangage, roulis };
        let (a, b) = (point(2.0, 2.0), point(2.0, 8.0));
        let e = incertitude(a, b, &pose(), sigma(0.5, 1.0));
        assert!((e - 0.337_777_259_006_904_5).abs() < 1e-9, "{e}");
        let e = incertitude(a, b, &pose(), sigma(1.0, 0.5));
        assert!((e - 0.595_368_789_405_143_4).abs() < 1e-9, "{e}");
        // La même flèche sur une route vers l'est : même incertitude
        let vers_l_est = PoseDessus {
            cap: 90.0,
            ..pose()
        };
        let (a, b) = (point(2.0, -2.0), point(8.0, -2.0));
        let e = incertitude(a, b, &vers_l_est, sigma(0.5, 1.0));
        assert!((e - 0.337_777_259_006_904_5).abs() < 1e-9, "{e}");
    }

    #[test]
    fn un_bout_hors_de_la_vue_n_a_pas_d_incertitude() {
        let dedans = point(0.0, 5.0);
        // Plus de 15 m de la caméra
        assert_eq!(
            erreur_affichee(dedans, point(0.0, 15.5), &pose(), &vue(), 0.0),
            None
        );
        // À 9 m en travers : à moins de 15 m, mais hors du cadre de ±8 m
        assert_eq!(
            erreur_affichee(dedans, point(9.0, 0.0), &pose(), &vue(), 0.0),
            None
        );
        // Pile sur la limite de 15 m le long de l'axe : dans la vue
        assert!(erreur_affichee(dedans, point(0.0, 15.0), &pose(), &vue(), 0.0).is_some());
        // « Image complète » : ±15 m en travers aussi
        let complete = cadre(POSITION, 0.0, true, false);
        assert!(erreur_affichee(dedans, point(9.0, 0.0), &pose(), &complete, 0.0).is_some());
    }

    #[test]
    fn le_cadre_tourne_avec_l_axe_de_la_route() {
        // Axe vers l'est : 9 m vers l'est est dans le cadre (le long), 9 m vers le nord n'y est pas (en travers)
        let est = cadre(POSITION, 90.0, false, false);
        let p = pose();
        assert!(erreur_affichee(point(0.0, 1.0), point(9.0, 0.0), &p, &est, 0.0).is_some());
        assert_eq!(
            erreur_affichee(point(0.0, 1.0), point(0.0, 9.0), &p, &est, 0.0),
            None
        );
    }

    #[test]
    fn le_virage_ajoute_son_penchement_au_roulis_de_la_route() {
        // 5 m/s² : 2,5° de penchement, en quadrature avec le 1° de roulis (valeurs de référence recalculées à part)
        let (a, b) = (point(3.0, 0.0), point(4.0, 0.0));
        let e = erreur_de_mesure(a, b, &pose(), &vue(), 5.0).unwrap();
        assert!((e - 0.149_116_417_330_255_55).abs() < 1e-9, "{e}");
        // Sans accélération connue : l'incertitude de la route seule
        let sans = erreur_de_mesure(a, b, &pose(), &vue(), 0.0).unwrap();
        assert!((sans - 0.069_361_831_980_671_6).abs() < 1e-9, "{sans}");
    }

    #[test]
    fn les_verticales_de_la_photo_voient_le_virage() {
        let verticales = Verticales {
            verticale_vraie: [0.0, 0.0, 1.0],
            inclinaison: 0.0,
            vers_cap: 0.0,
            dispersion: 0.1,
            nombre_segments: 80,
            sigma: 0.2,
            aretes: 12,
            plus_grand_vide: 90.0,
            sigma_tangage: 0.1,
            sigma_roulis: 0.1,
            raison_fragile: None,
        };
        let pose = PoseDessus {
            origine_inclinaison: OrigineInclinaison::Verticales,
            sigma_inclinaison: SigmaInclinaison::egale(verticales.sigma),
            ..pose()
        };
        let (a, b) = (point(-0.5, 5.0), point(0.5, 5.0));
        let virage = erreur_de_mesure(a, b, &pose, &vue(), 5.0).unwrap();
        let droit = erreur_de_mesure(a, b, &pose, &vue(), 0.0).unwrap();
        assert_eq!(virage, droit);
    }

    /// Trois positions d'un véhicule à `vitesse` m/s sur un cercle de `rayon` m, espacées de `arc` m d'arc.
    fn sur_un_cercle(rayon: f64, arc: f64, vitesse: f64) -> [(PointLocal, f64); 3] {
        let position = |k: f64| {
            let angle = k * arc / rayon;
            (
                point(rayon * angle.sin(), rayon * (1.0 - angle.cos())),
                k * arc / vitesse,
            )
        };
        [position(0.0), position(1.0), position(2.0)]
    }

    #[test]
    fn l_acceleration_laterale_d_un_virage_connu() {
        // Rayon 20 m, pas de 5 m d'arc à 10 m/s : deux cordes de 40 sin(0,125) m en 1 s, courbure 1/20 ;
        // (somme des cordes / durée)² × courbure, soit un peu moins que v² / R = 5 m/s²
        let corde = 40.0 * 0.125_f64.sin();
        let attendue = (2.0 * corde).powi(2) / 20.0;
        let a = acceleration_laterale(sur_un_cercle(20.0, 5.0, 10.0));
        assert!((a - attendue).abs() < 1e-9, "{a} {attendue}");
        assert!((a - 4.974).abs() < 1e-3);
        // L'ordre des trois points ne compte pas (triés par instant)
        let [p, q, r] = sur_un_cercle(20.0, 5.0, 10.0);
        assert_eq!(acceleration_laterale([r, p, q]), a);
        // Ligne droite : nulle
        let droite = [
            (point(0.0, 0.0), 0.0),
            (point(0.0, 5.0), 0.5),
            (point(0.0, 10.0), 1.0),
        ];
        assert_eq!(acceleration_laterale(droite), 0.0);
    }

    #[test]
    fn l_acceleration_laterale_est_bornee_ou_nulle_si_inconnue() {
        // Pas de moins de 1 m ou de plus de 15 m : 0
        assert_eq!(acceleration_laterale(sur_un_cercle(20.0, 0.9, 10.0)), 0.0);
        assert_eq!(acceleration_laterale(sur_un_cercle(40.0, 16.0, 10.0)), 0.0);
        // Instants confondus : 0
        let [p, q, r] = sur_un_cercle(20.0, 5.0, 10.0);
        let confondus = [(p.0, 3.0), (q.0, 3.0), (r.0, 3.0)];
        assert_eq!(acceleration_laterale(confondus), 0.0);
        // Rayon de 5 m à 20 m/s : 80 m/s² en théorie, plafonnée à 15
        assert_eq!(
            acceleration_laterale(sur_un_cercle(5.0, 5.0, 20.0)),
            ACCELERATION_MAX
        );
    }

    #[test]
    fn l_instant_iso_suit_le_calendrier_et_le_fuseau() {
        assert_eq!(instant_iso("1970-01-01T00:00:00Z"), Some(0.0));
        // 2023-11-03 16:52:10 à Paris (UTC+1) : 15:52:10 UTC, soit 1 699 026 730 s
        assert_eq!(
            instant_iso("2023-11-03T16:52:10+01:00"),
            Some(1_699_026_730.0)
        );
        assert_eq!(
            instant_iso("2023-11-03T15:52:10+00:00"),
            Some(1_699_026_730.0)
        );
        assert_eq!(
            instant_iso("2023-11-03T15:52:10.250Z"),
            Some(1_699_026_730.25)
        );
        assert_eq!(
            instant_iso("2023-11-03T10:52:10-05:00"),
            Some(1_699_026_730.0)
        );
        // Sans fuseau : UTC. Année bissextile : le 29 février existe.
        assert_eq!(instant_iso("2024-03-01T00:00:00"), Some(1_709_251_200.0));
        assert_eq!(instant_iso("2024-02-29T00:00:00Z"), Some(1_709_164_800.0));
    }

    #[test]
    fn un_instant_iso_illisible_est_refuse() {
        for date in [
            "",
            "2023-11-03",
            "2023-13-03T00:00:00Z",
            "n'importe quoi",
            "2023-11-03T25:00:00Z",
            "2023-11-03T10:00Z",
            "2023-11-03T10:00:00+NaN:00",
            "2023-11-03T10:00:00+25:00",
            "2023-11-03T10:00:00+01:75",
        ] {
            assert_eq!(instant_iso(date), None, "{date}");
        }
    }

    /// Photo affichée au (0, 0), contour relevé de la Clio, et une voisine à 5 m derrière.
    fn deux_photos<'a>(
        affichee: &'a PoseDessus,
        contour: &'a crate::dessus::contour::Contour,
        voisines: &'a [crate::dessus::source::PhotoDessus<'a>],
    ) -> Photos<'a> {
        Photos {
            affichee: crate::dessus::source::PhotoDessus::nouvelle(
                point(0.0, 0.0),
                affichee,
                contour,
            ),
            voisines,
            sol: None,
        }
    }

    #[test]
    fn sur_la_meme_photo_la_formule_composee_est_la_formule_actuelle() {
        use crate::dessus::contour::{CLIO_5_BLANCHE, Contour};
        let pose = pose();
        let contour = Contour::Releve(&CLIO_5_BLANCHE);
        let photos = deux_photos(&pose, &contour, &[]);
        // Sans voisine, tout vient de la photo affichée
        let (a, b) = (point(-0.5, 6.0), point(0.5, 7.0));
        let composee = erreur_de_mesure_composee(a, b, &photos, true, &vue(), 3.0).unwrap();
        assert_eq!(
            composee,
            erreur_de_mesure(a, b, &pose, &vue(), 3.0).unwrap()
        );
        let affichee = erreur_affichee_composee(a, b, &photos, true, &vue(), 3.0).unwrap();
        assert!((affichee - 2.0 * composee).abs() < 1e-12);
        // Hors de la vue : rien
        assert_eq!(
            erreur_de_mesure_composee(a, point(0.0, 15.5), &photos, true, &vue(), 0.0),
            None
        );
    }

    #[test]
    fn deux_bouts_sur_la_meme_voisine_utilisent_sa_pose_et_sa_camera() {
        use crate::dessus::contour::{CLIO_5_BLANCHE, Contour};
        use crate::dessus::source::PhotoDessus;
        let pose_affichee = pose();
        let pose_voisine = PoseDessus {
            hauteur: 2.3,
            ..pose()
        };
        let contour = Contour::Releve(&CLIO_5_BLANCHE);
        let voisines = [PhotoDessus::nouvelle(
            point(0.0, -5.0),
            &pose_voisine,
            &contour,
        )];
        let photos = deux_photos(&pose_affichee, &contour, &voisines);
        // Les deux points sont sous le véhicule de la photo affichée, vus de la voisine
        let (a, b) = (point(-0.4, 1.0), point(0.4, 2.0));
        assert_eq!(photos.source(a), crate::dessus::source::Source::Voisine(0));
        assert_eq!(photos.source(b), crate::dessus::source::Source::Voisine(0));
        let composee = erreur_de_mesure_composee(a, b, &photos, true, &vue(), 0.0).unwrap();
        let attendue = erreur_de_mesure(
            point(-0.4, 6.0),
            point(0.4, 7.0),
            &pose_voisine,
            &vue(),
            0.0,
        )
        .unwrap();
        assert_eq!(composee, attendue);
    }

    #[test]
    fn sur_deux_photos_l_erreur_est_plus_grande_que_sur_une_seule() {
        use crate::dessus::contour::{CLIO_5_BLANCHE, Contour};
        use crate::dessus::source::{PhotoDessus, Source};
        let pose = pose();
        let contour = Contour::Releve(&CLIO_5_BLANCHE);
        let voisines = [PhotoDessus::nouvelle(point(0.0, -5.0), &pose, &contour)];
        let photos = deux_photos(&pose, &contour, &voisines);
        // a est hors du contour (photo affichée), b dessous (voisine)
        let (a, b) = (point(0.0, 9.0), point(0.0, 2.0));
        assert_eq!(photos.source(a), Source::Affichee);
        assert_eq!(photos.source(b), Source::Voisine(0));
        let deux = erreur_de_mesure_composee(a, b, &photos, true, &vue(), 0.0).unwrap();
        let une = erreur_de_mesure(a, b, &pose, &vue(), 0.0).unwrap();
        assert!(deux > une, "{deux} {une}");
        // La position relative non vérifiée (0,3 m) pèse plus que la vérifiée (0,05 m)
        let supposee = erreur_de_mesure_composee(a, b, &photos, false, &vue(), 0.0).unwrap();
        assert!(supposee > deux);
        assert!(
            ((supposee.powi(2) - deux.powi(2)) - (0.3_f64.powi(2) - 0.05_f64.powi(2))).abs()
                < 1e-12
        );
    }

    /// Pose recalée sur les raccords : tangage à 0,2°, roulis à 1°, origine « raccords ».
    fn pose_recalee_pour_l_essai() -> PoseDessus {
        let mut pose = pose();
        pose.origine_inclinaison = OrigineInclinaison::Raccords;
        pose.sigma_inclinaison = SigmaInclinaison {
            tangage: 0.2,
            roulis: 1.0,
        };
        pose
    }

    #[test]
    fn le_penchement_en_virage_ne_compte_plus_quand_l_inclinaison_vient_des_raccords() {
        let (a, b) = (point(-1.0, 6.0), point(3.0, 7.0));
        let route = pose();
        let recalee = pose_recalee_pour_l_essai();
        let avec = |pose: &PoseDessus, acceleration| {
            erreur_de_mesure(a, b, pose, &vue(), acceleration).unwrap()
        };
        // Route : le virage élargit l'incertitude ; raccords : non
        assert!(avec(&route, 4.0) > avec(&route, 0.0));
        assert_eq!(avec(&recalee, 4.0), avec(&recalee, 0.0));
        // Le roulis garde son écart-type de pose : même formule que la route en ligne droite
        let sigma_route = PoseDessus {
            sigma_inclinaison: recalee.sigma_inclinaison,
            ..route
        };
        assert_eq!(avec(&recalee, 0.0), avec(&sigma_route, 0.0));
    }

    #[test]
    fn deux_photos_recalees_se_mesurent_comme_la_photo_affichee_plus_l_ecart_restant() {
        use crate::dessus::contour::{CLIO_5_BLANCHE, Contour};
        use crate::dessus::source::{PhotoDessus, Source};
        let recalee = pose_recalee_pour_l_essai();
        let contour = Contour::Releve(&CLIO_5_BLANCHE);
        let voisines = [PhotoDessus::nouvelle(point(0.0, -5.0), &recalee, &contour)];
        let photos = deux_photos(&recalee, &contour, &voisines);
        let (a, b) = (point(0.0, 9.0), point(0.0, 2.0));
        assert_eq!(
            (photos.source(a), photos.source(b)),
            (Source::Affichee, Source::Voisine(0))
        );
        let restant = 0.02;
        let obtenue = erreur_de_mesure_recalee(a, b, &photos, false, restant, &vue(), 3.0).unwrap();
        // La photo affichée seule, clics compris, et 1,4826 × 2 cm en quadrature ; ni position relative ni virage
        let seule = erreur_de_mesure(a, b, &recalee, &vue(), 3.0).unwrap();
        let attendue = seule.hypot(ECART_TYPE_PAR_MEDIANE * restant);
        assert!((obtenue - attendue).abs() < 1e-12, "{obtenue} {attendue}");
        let sans_restant =
            erreur_de_mesure_recalee(a, b, &photos, false, 0.0, &vue(), 3.0).unwrap();
        assert!((sans_restant - seule).abs() < 1e-12);
        // Mieux que sans recalage quand les positions ne sont pas vérifiées (0,3 m)
        let route = pose();
        let non_recalee = [PhotoDessus::nouvelle(point(0.0, -5.0), &route, &contour)];
        let avant = deux_photos(&route, &contour, &non_recalee);
        let sans = erreur_de_mesure_composee(a, b, &avant, false, &vue(), 3.0).unwrap();
        assert!(obtenue < sans, "{obtenue} {sans}");
        let affichee = erreur_affichee_recalee(a, b, &photos, false, restant, &vue(), 3.0).unwrap();
        assert!((affichee - 2.0 * obtenue).abs() < 1e-12);
        // Hors de la vue : rien
        assert_eq!(
            erreur_de_mesure_recalee(a, point(0.0, 15.5), &photos, false, restant, &vue(), 0.0),
            None
        );
    }

    #[test]
    fn des_photos_non_recalees_gardent_la_formule_d_avant() {
        use crate::dessus::contour::{CLIO_5_BLANCHE, Contour};
        use crate::dessus::source::PhotoDessus;
        let (a, b) = (point(0.0, 9.0), point(0.0, 2.0));
        let contour = Contour::Releve(&CLIO_5_BLANCHE);
        let route = pose();
        let recalee = pose_recalee_pour_l_essai();
        // Aucune des deux, ou une seule des deux recalée : inchangé, quel que soit l'écart restant
        for (affichee, voisine) in [(&route, &route), (&recalee, &route), (&route, &recalee)] {
            let voisines = [PhotoDessus::nouvelle(point(0.0, -5.0), voisine, &contour)];
            let photos = deux_photos(affichee, &contour, &voisines);
            let attendue = erreur_de_mesure_composee(a, b, &photos, true, &vue(), 2.0).unwrap();
            let obtenue = erreur_de_mesure_recalee(a, b, &photos, true, 0.05, &vue(), 2.0).unwrap();
            assert_eq!(obtenue, attendue);
        }
        // Deux bouts sur la même photo, même recalée : inchangé aussi
        let voisines = [PhotoDessus::nouvelle(point(0.0, -5.0), &recalee, &contour)];
        let photos = deux_photos(&recalee, &contour, &voisines);
        let (c, d) = (point(-0.5, 8.0), point(0.5, 9.0));
        assert_eq!(
            erreur_de_mesure_recalee(c, d, &photos, true, 0.05, &vue(), 2.0),
            erreur_de_mesure_composee(c, d, &photos, true, &vue(), 2.0)
        );
    }

    #[test]
    fn l_erreur_d_un_bout_sur_l_axe_est_celle_du_site() {
        // H = 2 m, 1° sur les deux axes, hauteur ±0,05 m, sol ±0,02 m, point à 6 m devant :
        // hypot((H² + d²) / H × σ, d σh / H, d σsol / H)
        let pose = pose();
        let p = point(0.0, 6.0);
        let site = ((4.0 + 36.0) / 2.0 * 1.0_f64.to_radians())
            .hypot(6.0 * 0.05 / 2.0)
            .hypot(6.0 * 0.02 / 2.0);
        let obtenue = erreur_d_un_bout(p, &pose, SigmaInclinaison::egale(1.0));
        assert!((obtenue - site).abs() < 1e-12, "{obtenue} {site}");
        // Tangage et roulis distincts : en travers de l'axe, c'est le roulis qui pèse
        let a_droite = point(6.0, 0.0);
        let roulis = erreur_d_un_bout(
            a_droite,
            &pose,
            SigmaInclinaison {
                tangage: 0.0,
                roulis: 1.0,
            },
        );
        let tangage = erreur_d_un_bout(
            a_droite,
            &pose,
            SigmaInclinaison {
                tangage: 1.0,
                roulis: 0.0,
            },
        );
        // Le tangage seul ne laisse que la hauteur et le sol ; le roulis seul y ajoute (H² + d²) / H × 1°
        let sans_inclinaison = 0.15_f64.hypot(0.06);
        assert!((tangage - sans_inclinaison).abs() < 1e-12, "{tangage}");
        let attendu = (20.0 * 1.0_f64.to_radians()).hypot(sans_inclinaison);
        assert!((roulis - attendu).abs() < 1e-12, "{roulis}");
    }
}
