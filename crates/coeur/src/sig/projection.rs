// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Projection des objets SIG dans une photo Panoramax (porté de `web_app.py::overlay_marks`).

use std::collections::{HashMap, HashSet};
use std::f64::consts::FRAC_PI_2;

use geo::geodesie::{EmpriseWgs84, LonLat};

use crate::calage::Calage;
use crate::repere::vers_local;
use crate::vue::{CHAMP_MIN, Vue, normaliser_angle};

use super::style::StyleCalcule;
use super::{CoucheSig, Geometrie, ObjetSig, PointGeo};

/// Distance maximale (m) à la caméra pour afficher un objet dans la photo.
pub const PORTEE_PHOTO_M: f64 = 100.0;
/// Distance maximale (m) à la caméra pour précharger le sol LiDAR HD des sommets sans `z`.
pub const PORTEE_SOL_M: f64 = 150.0;
/// Distance horizontale minimale (m) sous la caméra pour éviter une élévation verticale instable.
pub const DISTANCE_MIN_M: f64 = 0.5;
/// Nombre maximal de points d'altimétrie demandés par photo.
pub const MAX_POINTS_SOL_PAR_PHOTO: usize = 150;
/// Proportions de la photo dans la fiche PDF A4 paysage (modèle D1, 64 %).
pub const LARGEUR_PHOTO_FICHE: f64 = 494.0;
pub const HAUTEUR_PHOTO_FICHE: f64 = 248.0;
/// Proportions de la mini-carte dans la fiche PDF A4 paysage (modèle D1, 36 %).
pub const LARGEUR_CARTE_FICHE: f64 = 278.0;
pub const HAUTEUR_CARTE_FICHE: f64 = 248.0;
/// Champ vertical (degrés) retenu pour cadrer un point seul.
pub const CHAMP_POINT_SEUL_DEG: f64 = 35.0;
/// Champ vertical maximal (degrés) retenu lors d'un cadrage automatique.
pub const CHAMP_CADRAGE_MAX_DEG: f64 = 90.0;

/// Type géométrique d'une marque projetée dans la photo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypeMarque {
    Point,
    Ligne,
    Polygone,
}

/// Objet SIG projeté dans le repère de la photo (angles `(lacet, tangage)` en radians).
#[derive(Clone, Debug, PartialEq)]
pub struct MarquePhoto {
    pub index_objet: usize,
    pub type_geom: TypeMarque,
    /// Parties de la géométrie : un sommet pour un point, plusieurs pour une ligne ou un anneau de polygone.
    pub parties: Vec<Vec<(f64, f64)>>,
    /// Distance horizontale (m) du sommet le plus proche à la caméra.
    pub distance_m: f64,
}

/// Photo dans laquelle projeter des objets SIG, et ce qui la situe.
pub struct PhotoDeProjection<'a> {
    pub id: &'a str,
    pub position: LonLat,
    /// Cap du centre de l'image (degrés).
    pub cap: f64,
    /// Hauteur de la caméra au-dessus du sol (m).
    pub hauteur_camera: f64,
    pub calage: &'a Calage,
    /// Altitudes du sol lues, par position (voir [`cle_sol`]).
    pub altitudes_sol: &'a HashMap<(i64, i64), Option<f64>>,
}

/// Distance maximale (m) à la caméra pour chercher une altitude sol de repli en cache.
const RAYON_REPLI_SOL_M: f64 = 30.0;

/// Clé discrète d'une position géographique (arrondie à 1e-7°) pour indexer le cache d'altitudes sol.
pub fn cle_sol(lon: f64, lat: f64) -> (i64, i64) {
    ((lon * 1e7).round() as i64, (lat * 1e7).round() as i64)
}

/// Liste dédupliquée des positions sans `z` à interroger en altimétrie (caméras en tête, puis sommets
/// à moins de [`PORTEE_SOL_M`] de la première, celle de la photo affichée).
/// `emprises` : celles des objets de la couche, pour écarter d'emblée ceux qui sont loin.
pub fn points_proches_sans_z(
    couche: &CoucheSig,
    emprises: &[Option<EmpriseWgs84>],
    cameras: &[LonLat],
) -> Vec<LonLat> {
    let mut vus = HashSet::new();
    let mut points = Vec::new();
    let mut ajouter = |p: LonLat| {
        if vus.insert(cle_sol(p.lon, p.lat)) {
            points.push(p);
        }
    };
    for &cam in cameras {
        ajouter(cam);
    }
    let Some(&camera) = cameras.first() else {
        return points;
    };
    for (index, objet) in couche.objets.iter().enumerate() {
        if est_loin(emprises, index, camera, PORTEE_SOL_M) {
            continue;
        }
        objet.geometrie.pour_chaque_point(&mut |p| {
            if p.z.is_none() && distance_horizontale(p.lon_lat(), camera) <= PORTEE_SOL_M {
                ajouter(p.lon_lat());
            }
        });
    }
    points
}

fn distance_horizontale(p: LonLat, camera: LonLat) -> f64 {
    let local = vers_local(p, camera);
    local.est.hypot(local.nord)
}

/// Vrai si toute l'emprise de l'objet `index` est à plus de `portee` mètres de la caméra ; faux si elle est inconnue.
fn est_loin(emprises: &[Option<EmpriseWgs84>], index: usize, camera: LonLat, portee: f64) -> bool {
    emprises.get(index).copied().flatten().is_some_and(|e| {
        let plus_proche = LonLat {
            lon: camera.lon.max(e.lon_min).min(e.lon_max),
            lat: camera.lat.max(e.lat_min).min(e.lat_max),
        };
        // Un mètre de marge : le point le plus proche est cherché en degrés, pas en mètres.
        distance_horizontale(plus_proche, camera) > portee + 1.0
    })
}

/// Altitude d'un sommet : son `z`, sinon celle du sol lue pour sa position.
fn altitude_sommet(p: PointGeo, altitudes_sol: &HashMap<(i64, i64), Option<f64>>) -> Option<f64> {
    p.z.or_else(|| altitudes_sol.get(&cle_sol(p.lon, p.lat)).copied().flatten())
}

/// Vrai si la table a été interrogée pour la caméra et pour tous les sommets sans `z` à moins de
/// [`PORTEE_SOL_M`] (une clé à `None` compte : lecture faite, sans donnée).
pub fn altitudes_lues(
    objet: &ObjetSig,
    camera: LonLat,
    altitudes_sol: &HashMap<(i64, i64), Option<f64>>,
) -> bool {
    let mut lues = altitudes_sol.contains_key(&cle_sol(camera.lon, camera.lat));
    objet.geometrie.pour_chaque_point(&mut |p| {
        if p.z.is_none() && distance_horizontale(p.lon_lat(), camera) <= PORTEE_SOL_M {
            lues &= altitudes_sol.contains_key(&cle_sol(p.lon, p.lat));
        }
    });
    lues
}

/// Provenance des altitudes employées pour projeter un objet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrigineAltitude {
    /// Tous les sommets portent un `z` dans la couche.
    Couche,
    /// Au moins un sommet prend l'altitude du sol.
    Sol,
    /// Une altitude manque : la projection suppose le sol plat.
    SolPlat,
}

/// Indique d'où viennent les altitudes de la projection de `objet` depuis `camera`, d'après ses sommets à moins de
/// [`PORTEE_SOL_M`] : le sol n'est pas demandé au-delà.
pub fn origine_altitude(
    objet: &ObjetSig,
    camera: LonLat,
    altitudes_sol: &HashMap<(i64, i64), Option<f64>>,
) -> OrigineAltitude {
    let mut connues = altitude_sol_camera(camera, altitudes_sol).is_some();
    let mut toutes_de_la_couche = true;
    objet.geometrie.pour_chaque_point(&mut |p| {
        if distance_horizontale(p.lon_lat(), camera) <= PORTEE_SOL_M {
            connues &= altitude_sommet(p, altitudes_sol).is_some();
            toutes_de_la_couche &= p.z.is_some();
        }
    });
    if !connues {
        OrigineAltitude::SolPlat
    } else if toutes_de_la_couche {
        OrigineAltitude::Couche
    } else {
        OrigineAltitude::Sol
    }
}

fn altitude_sol_camera(
    camera: LonLat,
    altitudes_sol: &HashMap<(i64, i64), Option<f64>>,
) -> Option<f64> {
    if let Some(&z) = altitudes_sol.get(&cle_sol(camera.lon, camera.lat)) {
        return z;
    }
    altitudes_sol
        .iter()
        .filter_map(|(&(kx, ky), &z_opt)| {
            let z = z_opt?;
            let p = LonLat {
                lon: kx as f64 / 1e7,
                lat: ky as f64 / 1e7,
            };
            let dist = distance_horizontale(p, camera);
            (dist <= RAYON_REPLI_SOL_M).then_some((dist, z))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, z)| z)
}

/// Projette les objets visibles à moins de [`PORTEE_PHOTO_M`] dans le repère `(lacet, tangage)` de la photo.
/// `emprises` : celles des objets de la couche, pour écarter d'emblée ceux qui sont loin.
pub fn projeter_dans_photo(
    couche: &CoucheSig,
    emprises: &[Option<EmpriseWgs84>],
    style: &StyleCalcule,
    photo: &PhotoDeProjection,
) -> Vec<MarquePhoto> {
    let z_camera_opt = altitude_sol_camera(photo.position, photo.altitudes_sol);

    let mut marques = Vec::new();
    for (index, objet) in couche.objets.iter().enumerate() {
        if !style.objets.get(index).is_some_and(|s| s.visible)
            || est_loin(emprises, index, photo.position, PORTEE_PHOTO_M)
        {
            continue;
        }
        let mut proche = false;
        objet.geometrie.pour_chaque_point(&mut |p| {
            if distance_horizontale(p.lon_lat(), photo.position) <= PORTEE_PHOTO_M {
                proche = true;
            }
        });
        if !proche {
            continue;
        }

        let decalage = objet
            .recalages
            .get(photo.id)
            .map(|r| r.decalage)
            .unwrap_or([0.0, 0.0]);
        let (type_geom, parties_brutes) = parties_geometrie(&objet.geometrie);
        let mut parties = Vec::with_capacity(parties_brutes.len());
        let mut dist_min = f64::INFINITY;

        for partie in parties_brutes {
            let mut angles = Vec::with_capacity(partie.len());
            for &p in partie {
                dist_min = dist_min.min(distance_horizontale(p.lon_lat(), photo.position));
                angles.push(direction_point(p, photo, z_camera_opt, decalage));
            }
            if !angles.is_empty() {
                parties.push(angles);
            }
        }

        if !parties.is_empty() {
            marques.push(MarquePhoto {
                index_objet: index,
                type_geom,
                parties,
                distance_m: (dist_min * 10.0).round() / 10.0,
            });
        }
    }

    marques.sort_by(|a, b| a.distance_m.total_cmp(&b.distance_m));
    marques
}

/// Projette les sommets d'un objet dans le repère `(lacet, tangage)` de la photo (recalage inclus si présent).
pub fn directions_objet(objet: &ObjetSig, photo: &PhotoDeProjection) -> Vec<(f64, f64)> {
    let z_camera_opt = altitude_sol_camera(photo.position, photo.altitudes_sol);
    let decalage = objet
        .recalages
        .get(photo.id)
        .map(|r| r.decalage)
        .unwrap_or([0.0, 0.0]);
    let mut dirs = Vec::new();
    objet.geometrie.pour_chaque_point(&mut |p| {
        dirs.push(direction_point(p, photo, z_camera_opt, decalage));
    });
    dirs
}

/// Direction du premier sommet de l'objet sans son recalage : référence à partir de laquelle en saisir un.
pub fn premiere_direction_sans_recalage(
    objet: &ObjetSig,
    photo: &PhotoDeProjection,
) -> Option<(f64, f64)> {
    let p = objet.premier_sommet()?;
    let z_camera_opt = altitude_sol_camera(photo.position, photo.altitudes_sol);
    Some(direction_point(p, photo, z_camera_opt, [0.0, 0.0]))
}

/// Moyenne circulaire des lacets `(lacet, tangage)` en radians (`meanYaw` de `web-measures/src/fiche.js`).
pub fn lacet_moyen(points: &[(f64, f64)]) -> Option<f64> {
    if points.is_empty() {
        return None;
    }
    let (s, c) = points.iter().fold((0.0_f64, 0.0_f64), |(s, c), &(l, _)| {
        (s + l.sin(), c + l.cos())
    });
    Some(s.atan2(c))
}

/// Vue cadrée sur des directions `(lacet, tangage)` en radians (`frameView` de `web-measures/src/mesure.js`).
pub fn cadrer_directions(points: &[(f64, f64)], rapport: f64) -> Option<Vue> {
    let lacet = lacet_moyen(points)?;
    let (mut min_t, mut max_t) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut demi_ecart_lacet = 0.0_f64;
    for &(l, t) in points {
        min_t = min_t.min(t);
        max_t = max_t.max(t);
        demi_ecart_lacet = demi_ecart_lacet.max(normaliser_angle(l - lacet).abs());
    }
    let tangage = ((min_t + max_t) * 0.5).clamp(-FRAC_PI_2, FRAC_PI_2);
    let spread_yaw = 2.0 * demi_ecart_lacet;
    let spread_pitch = max_t - min_t;
    let vfov_deg = if points.len() <= 1 {
        CHAMP_POINT_SEUL_DEG
    } else {
        20.0_f64
            .max(spread_pitch.to_degrees() * 1.3)
            .max(spread_yaw.to_degrees() * 1.3 / rapport.max(0.2))
    };
    let champ_vertical = vfov_deg
        .to_radians()
        .clamp(CHAMP_MIN, CHAMP_CADRAGE_MAX_DEG.to_radians());
    Some(Vue {
        lacet: normaliser_angle(lacet),
        tangage,
        champ_vertical,
        roulis: 0.0,
    })
}

/// Rectangle de découpe `(gauche, haut, largeur, hauteur)` dans une image de `largeur_src × hauteur_src` au rapport
/// `rapport` (`largeur / hauteur`), limité à `largeur_max` et centré sur `centre` (`cropBox` de `fiche.js`).
pub fn boite_recadrage(
    largeur_src: u32,
    hauteur_src: u32,
    rapport: f64,
    largeur_max: Option<f64>,
    centre: Option<(f64, f64)>,
) -> Option<(u32, u32, u32, u32)> {
    if largeur_src == 0 || hauteur_src == 0 || !rapport.is_finite() || rapport <= 0.0 {
        return None;
    }
    let src_w = f64::from(largeur_src);
    let src_h = f64::from(hauteur_src);
    let mut w = largeur_max.map_or(src_w, |m| src_w.min(m)).max(1.0);
    let mut h = src_h;
    if w / h > rapport {
        w = (h * rapport).round().max(1.0).min(src_w);
    } else {
        h = (w / rapport).round().max(1.0).min(src_h);
    }
    let (cx, cy) = centre.unwrap_or((src_w * 0.5, src_h * 0.5));
    let gauche = (cx - w * 0.5).clamp(0.0, (src_w - w).max(0.0)).round() as u32;
    let haut = (cy - h * 0.5).clamp(0.0, (src_h - h).max(0.0)).round() as u32;
    let larg = (w.round() as u32).clamp(1, largeur_src - gauche);
    let haut_px = (h.round() as u32).clamp(1, hauteur_src - haut);
    Some((gauche, haut, larg, haut_px))
}

fn direction_point(
    p: PointGeo,
    photo: &PhotoDeProjection,
    z_camera_opt: Option<f64>,
    decalage: [f64; 2],
) -> (f64, f64) {
    let local = vers_local(p.lon_lat(), photo.position);
    let dist = local.est.hypot(local.nord);
    let chute = match (z_camera_opt, altitude_sommet(p, photo.altitudes_sol)) {
        (Some(base), Some(zs)) => photo.hauteur_camera + base - zs,
        _ => photo.hauteur_camera,
    };
    let (lacet, tangage) = direction_dans_photo(
        local.est,
        local.nord,
        chute,
        dist,
        photo.cap,
        photo.id,
        photo.calage,
    );
    (
        normaliser_angle(lacet + decalage[0]),
        (tangage + decalage[1]).clamp(-FRAC_PI_2, FRAC_PI_2),
    )
}

/// Direction `(lacet, tangage)`, en radians dans la photo, d'un point à `est`, `nord` mètres de la caméra (`dist` à
/// l'horizontale) et `chute` mètres plus bas qu'elle, calage compris.
pub(crate) fn direction_dans_photo(
    est: f64,
    nord: f64,
    chute: f64,
    dist: f64,
    cap_photo_deg: f64,
    id_photo: &str,
    calage: &Calage,
) -> (f64, f64) {
    let cap_abs = est.atan2(nord).to_degrees().rem_euclid(360.0);
    let elev_abs = -chute.atan2(dist.max(DISTANCE_MIN_M)).to_degrees();
    let (cap_incline, elev_inclinee) = calage.incliner(id_photo, cap_abs, elev_abs);
    let lacet = normaliser_angle((cap_incline - cap_photo_deg).to_radians());
    let tangage = elev_inclinee.to_radians();
    (lacet, tangage)
}

/// Type de marque et suites de sommets d'une géométrie (un anneau par partie pour un polygone).
pub fn parties_geometrie(geom: &Geometrie) -> (TypeMarque, Vec<&[PointGeo]>) {
    match geom {
        Geometrie::Point(p) => (TypeMarque::Point, vec![std::slice::from_ref(p)]),
        Geometrie::MultiPoint(pts) => (
            TypeMarque::Point,
            pts.iter().map(std::slice::from_ref).collect(),
        ),
        Geometrie::Ligne(pts) => (TypeMarque::Ligne, vec![pts.as_slice()]),
        Geometrie::MultiLigne(ls) => (TypeMarque::Ligne, ls.iter().map(Vec::as_slice).collect()),
        Geometrie::Polygone(ls) => (TypeMarque::Polygone, ls.iter().map(Vec::as_slice).collect()),
        Geometrie::MultiPolygone(ps) => (
            TypeMarque::Polygone,
            ps.iter()
                .flat_map(|p| p.iter().map(Vec::as_slice))
                .collect(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use crate::repere::{PointLocal, vers_geographique};
    use crate::sig::style::{FiltreAttribut, StyleCouche, calculer_style};
    use crate::sig::{Crs, ObjetSig, Recalage, Valeur, attributs_fiche};

    use super::*;

    #[test]
    fn projection_point_devant_camera_et_recalage() {
        let cam = LonLat {
            lon: 5.0415,
            lat: 47.3220,
        };
        let cible_geo = vers_geographique(
            PointLocal {
                est: 0.0,
                nord: 20.0,
            },
            cam,
        );
        let loin_geo = vers_geographique(
            PointLocal {
                est: 0.0,
                nord: 150.0,
            },
            cam,
        );

        let uuid = "12345678-1234-1234-1234-1234567890ab";
        let mut recalages = BTreeMap::new();
        recalages.insert(
            uuid.to_owned(),
            Recalage {
                decalage: [0.05, -0.02],
                position: None,
                sequence: None,
                automatique: false,
            },
        );

        let couche = CoucheSig {
            objets: vec![
                ObjetSig {
                    id: 0,
                    id_origine: None,
                    geometrie: Geometrie::Point(PointGeo {
                        lon: cible_geo.lon,
                        lat: cible_geo.lat,
                        z: Some(250.0),
                    }),
                    attributs: BTreeMap::new(),
                    recalages,
                },
                ObjetSig {
                    id: 1,
                    id_origine: None,
                    geometrie: Geometrie::Point(PointGeo {
                        lon: loin_geo.lon,
                        lat: loin_geo.lat,
                        z: Some(250.0),
                    }),
                    attributs: BTreeMap::new(),
                    recalages: BTreeMap::new(),
                },
            ],
            colonnes: vec![],
            crs_origine: Crs::Wgs84,
            entites_gardees: vec![],
            nb_ignores: 0,
        };
        let style = calculer_style(&couche, &StyleCouche::default(), &FiltreAttribut::default());
        let mut altitudes = HashMap::new();
        altitudes.insert(cle_sol(cam.lon, cam.lat), Some(250.0));
        let calage = Calage::default();

        let marques = projeter_dans_photo(
            &couche,
            &couche.emprises(),
            &style,
            &PhotoDeProjection {
                id: uuid,
                position: cam,
                cap: 0.0,
                hauteur_camera: 2.0,
                calage: &calage,
                altitudes_sol: &altitudes,
            },
        );
        assert_eq!(marques.len(), 1);
        assert_eq!(marques[0].index_objet, 0);
        let (lacet, tangage) = marques[0].parties[0][0];
        assert!((lacet - 0.05).abs() < 1e-6);
        let tangage_attendu = -(2.0_f64).atan2(20.0) - 0.02;
        assert!((tangage - tangage_attendu).abs() < 1e-6);
    }

    #[test]
    fn projection_sans_bloquer_sur_altitude_camera_ou_sommet_lointain() {
        let cam = LonLat {
            lon: 5.0415,
            lat: 47.3220,
        };
        let proche = vers_geographique(
            PointLocal {
                est: 0.0,
                nord: 20.0,
            },
            cam,
        );
        let lointain = vers_geographique(
            PointLocal {
                est: 0.0,
                nord: 200.0,
            },
            cam,
        );
        let voisin_sol = vers_geographique(
            PointLocal {
                est: 0.0,
                nord: 10.0,
            },
            cam,
        );
        let couche = CoucheSig {
            objets: vec![ObjetSig {
                id: 0,
                id_origine: None,
                geometrie: Geometrie::Ligne(vec![
                    PointGeo {
                        lon: proche.lon,
                        lat: proche.lat,
                        z: None,
                    },
                    PointGeo {
                        lon: lointain.lon,
                        lat: lointain.lat,
                        z: None,
                    },
                ]),
                attributs: BTreeMap::new(),
                recalages: BTreeMap::new(),
            }],
            colonnes: vec![],
            crs_origine: Crs::Wgs84,
            entites_gardees: vec![],
            nb_ignores: 0,
        };
        let style = calculer_style(&couche, &StyleCouche::default(), &FiltreAttribut::default());
        let calage = Calage::default();
        let uuid = "12345678-1234-1234-1234-1234567890ab";

        // 1. Cache vide : projeté à plat sans attendre la réponse réseau
        let marques_vide = projeter_dans_photo(
            &couche,
            &couche.emprises(),
            &style,
            &PhotoDeProjection {
                id: uuid,
                position: cam,
                cap: 0.0,
                hauteur_camera: 2.0,
                calage: &calage,
                altitudes_sol: &HashMap::new(),
            },
        );
        assert_eq!(marques_vide.len(), 1);

        // 2. Repli sur une altitude en cache à 10 m + sommet à 200 m absent du cache
        let mut alts = HashMap::new();
        alts.insert(cle_sol(voisin_sol.lon, voisin_sol.lat), Some(250.0));
        alts.insert(cle_sol(proche.lon, proche.lat), Some(251.0));
        let marques_repli = projeter_dans_photo(
            &couche,
            &couche.emprises(),
            &style,
            &PhotoDeProjection {
                id: uuid,
                position: cam,
                cap: 0.0,
                hauteur_camera: 2.0,
                calage: &calage,
                altitudes_sol: &alts,
            },
        );
        assert_eq!(marques_repli.len(), 1);
        let (_, tangage_proche) = marques_repli[0].parties[0][0];
        let tangage_attendu = -(1.0_f64).atan2(20.0);
        assert!((tangage_proche - tangage_attendu).abs() < 1e-6);
    }

    #[test]
    fn cadrage_et_lacet_moyen_sur_point_seul_et_ligne() {
        use std::f64::consts::PI;

        // Moyenne circulaire autour de ±π
        let autour_pi = [(PI - 0.1, 0.0), (-PI + 0.1, 0.0)];
        let moy = lacet_moyen(&autour_pi).expect("non vide");
        assert!(moy.abs() > 3.0, "moyenne autour de ±π : {moy}");

        // Point seul : champ vertical 35°
        let vue_pt = cadrer_directions(&[(0.2, -0.1)], 1.5).expect("vue point");
        assert!((vue_pt.lacet - 0.2).abs() < 1e-9);
        assert!((vue_pt.tangage + 0.1).abs() < 1e-9);
        assert!((vue_pt.champ_vertical.to_degrees() - CHAMP_POINT_SEUL_DEG).abs() < 1e-9);

        // Plusieurs points : marge 1,3× et plafond 90°
        let vue_ligne = cadrer_directions(&[(-0.3, -0.1), (0.3, 0.1)], 1.5).expect("vue ligne");
        let attendu_deg = (0.6_f64.to_degrees() * 1.3 / 1.5).max(20.0);
        assert!((vue_ligne.champ_vertical.to_degrees() - attendu_deg).abs() < 1e-6);

        let tres_large = cadrer_directions(&[(-1.4, -0.5), (1.4, 0.5)], 1.0).expect("plafond");
        assert!((tres_large.champ_vertical.to_degrees() - CHAMP_CADRAGE_MAX_DEG).abs() < 1e-6);
    }

    #[test]
    fn boite_recadrage_centre_et_bords() {
        let rapport = LARGEUR_PHOTO_FICHE / HAUTEUR_PHOTO_FICHE;
        // Source 1200×900, centrée
        let b = boite_recadrage(1200, 900, rapport, None, None).unwrap();
        assert_eq!(b.2, 1200);
        assert_eq!(b.0, 0);
        assert!((f64::from(b.3) - 1200.0 / rapport).abs() <= 1.0);

        // Décentrée tout en haut à gauche -> collée à (0, 0)
        let bord = boite_recadrage(1200, 900, rapport, None, Some((10.0, 10.0))).unwrap();
        assert_eq!((bord.0, bord.1), (0, 0));

        // Largeur max correspondant à la mini-carte de la fiche sur 1000×800
        let carte = boite_recadrage(
            1000,
            800,
            LARGEUR_CARTE_FICHE / HAUTEUR_CARTE_FICHE,
            Some(LARGEUR_CARTE_FICHE),
            None,
        )
        .unwrap();
        assert_eq!(carte.2, LARGEUR_CARTE_FICHE as u32);
        assert_eq!(carte.3, HAUTEUR_CARTE_FICHE as u32);
    }

    #[test]
    fn nom_et_attributs_fiche_avec_suffixes() {
        use crate::sig::style::{ReglageEtiquette, StyleCouche};

        let mut attrs = BTreeMap::new();
        attrs.insert("ID".to_owned(), Valeur::Texte("P-42".to_owned()));
        attrs.insert("hauteur".to_owned(), Valeur::Nombre(4.5));
        let obj = ObjetSig {
            id: 7,
            id_origine: None,
            geometrie: Geometrie::Point(PointGeo {
                lon: 5.0,
                lat: 47.0,
                z: None,
            }),
            attributs: attrs,
            recalages: BTreeMap::new(),
        };
        assert_eq!(obj.nom_affichage(7), "P-42");

        let style = StyleCouche {
            etiquette1: ReglageEtiquette {
                colonne: "hauteur".to_owned(),
                avec_intitule: false,
                suffixe: " m ".to_owned(),
            },
            ..StyleCouche::default()
        };
        let res = attributs_fiche(&obj, &["ID".to_owned(), "hauteur".to_owned()], &style);
        assert_eq!(
            res,
            vec![
                ("ID".to_owned(), "P-42".to_owned()),
                ("hauteur".to_owned(), "4,5 m".to_owned()),
            ]
        );
    }

    const CAMERA: LonLat = LonLat {
        lon: 5.0415,
        lat: 47.3220,
    };

    fn sommet_au_nord(nord: f64, z: Option<f64>) -> PointGeo {
        let p = vers_geographique(PointLocal { est: 0.0, nord }, CAMERA);
        PointGeo {
            lon: p.lon,
            lat: p.lat,
            z,
        }
    }

    fn ligne(sommets: Vec<PointGeo>) -> ObjetSig {
        ObjetSig {
            id: 0,
            id_origine: None,
            geometrie: Geometrie::Ligne(sommets),
            attributs: BTreeMap::new(),
            recalages: BTreeMap::new(),
        }
    }

    fn table(entrees: &[(PointGeo, Option<f64>)]) -> HashMap<(i64, i64), Option<f64>> {
        entrees
            .iter()
            .map(|&(p, z)| (cle_sol(p.lon, p.lat), z))
            .collect()
    }

    #[test]
    fn direction_sans_recalage_egale_a_la_projection_avec_repli_du_sol() {
        let couche = CoucheSig {
            objets: vec![ligne(vec![sommet_au_nord(20.0, Some(251.0))])],
            colonnes: vec![],
            crs_origine: Crs::Wgs84,
            entites_gardees: vec![],
            nb_ignores: 0,
        };
        let style = calculer_style(&couche, &StyleCouche::default(), &FiltreAttribut::default());
        let altitudes = table(&[(sommet_au_nord(10.0, None), Some(250.0))]);
        let calage = Calage::default();
        let uuid = "12345678-1234-1234-1234-1234567890ab";

        let marques = projeter_dans_photo(
            &couche,
            &couche.emprises(),
            &style,
            &PhotoDeProjection {
                id: uuid,
                position: CAMERA,
                cap: 0.0,
                hauteur_camera: 2.0,
                calage: &calage,
                altitudes_sol: &altitudes,
            },
        );
        let (lacet, tangage) = premiere_direction_sans_recalage(
            &couche.objets[0],
            &PhotoDeProjection {
                id: uuid,
                position: CAMERA,
                cap: 0.0,
                hauteur_camera: 2.0,
                calage: &calage,
                altitudes_sol: &altitudes,
            },
        )
        .unwrap();

        let (lacet_projete, tangage_projete) = marques[0].parties[0][0];
        assert!((lacet - lacet_projete).abs() < 1e-9);
        assert!((tangage - tangage_projete).abs() < 1e-9);
    }

    #[test]
    fn altitudes_lues_pour_la_camera_et_les_sommets_proches() {
        let camera = sommet_au_nord(0.0, None);
        let proche = sommet_au_nord(20.0, None);
        let objet = ligne(vec![proche, sommet_au_nord(200.0, None)]);

        assert!(altitudes_lues(
            &objet,
            CAMERA,
            &table(&[(camera, None), (proche, None)])
        ));
        assert!(!altitudes_lues(&objet, CAMERA, &table(&[(camera, None)])));
        assert!(!altitudes_lues(&objet, CAMERA, &table(&[(proche, None)])));
    }

    #[test]
    fn origine_des_altitudes() {
        let camera = sommet_au_nord(0.0, None);
        let proche = sommet_au_nord(100.0, None);
        let leve = sommet_au_nord(20.0, Some(251.0));
        let sol = table(&[(camera, Some(250.0)), (proche, Some(249.0))]);
        let origine = |sommets, altitudes: &HashMap<_, _>| {
            origine_altitude(&ligne(sommets), CAMERA, altitudes)
        };
        let vide = HashMap::new();

        assert_eq!(origine(vec![leve], &sol), OrigineAltitude::Couche);
        assert_eq!(origine(vec![leve, proche], &sol), OrigineAltitude::Sol);
        assert_eq!(origine(vec![leve], &vide), OrigineAltitude::SolPlat);
        let inconnu = sommet_au_nord(50.0, None);
        assert_eq!(origine(vec![leve, inconnu], &sol), OrigineAltitude::SolPlat);
    }

    #[test]
    fn un_objet_est_loin_si_toute_son_emprise_l_est() {
        let camera = LonLat {
            lon: 5.0,
            lat: 47.0,
        };
        // Une ligne qui passe près de la caméra, ses deux bouts étant à des kilomètres.
        let autour = EmpriseWgs84 {
            lon_min: 4.9,
            lat_min: 46.9,
            lon_max: 5.1,
            lat_max: 47.1,
        };
        // Bord ouest à 0,001° de longitude, soit environ 76 m.
        let a_l_est = EmpriseWgs84 {
            lon_min: 5.001,
            ..autour
        };
        let emprises = [Some(autour), Some(a_l_est), None];
        assert!(!est_loin(&emprises, 0, camera, 50.0));
        assert!(est_loin(&emprises, 1, camera, 50.0));
        assert!(!est_loin(&emprises, 1, camera, 100.0));
        assert!(!est_loin(&emprises, 2, camera, 50.0));
    }
}
