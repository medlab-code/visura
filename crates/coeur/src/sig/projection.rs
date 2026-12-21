// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Projection des objets SIG dans une photo Panoramax (porté de `web_app.py::overlay_marks`).

use std::collections::{HashMap, HashSet};

use geo::geodesie::LonLat;

use crate::calage::Calage;
use crate::repere::vers_local;
use crate::vue::normaliser_angle;

use super::style::StyleCalcule;
use super::{CoucheSig, Geometrie, PointGeo};

/// Distance maximale (m) à la caméra pour afficher un objet dans la photo.
pub const PORTEE_PHOTO_M: f64 = 100.0;
/// Distance maximale (m) à la caméra pour précharger le sol LiDAR HD des sommets sans `z`.
pub const PORTEE_SOL_M: f64 = 150.0;
/// Distance horizontale minimale (m) sous la caméra pour éviter une élévation verticale instable.
pub const DISTANCE_MIN_M: f64 = 0.5;
/// Nombre maximal de points d'altimétrie demandés par photo.
pub const MAX_POINTS_SOL_PAR_PHOTO: usize = 150;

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

/// Distance maximale (m) à la caméra pour chercher une altitude sol de repli en cache.
const RAYON_REPLI_SOL_M: f64 = 30.0;

/// Clé discrète d'une position géographique (arrondie à 1e-7°) pour indexer le cache d'altitudes sol.
pub fn cle_sol(lon: f64, lat: f64) -> (i64, i64) {
    ((lon * 1e7).round() as i64, (lat * 1e7).round() as i64)
}

/// Liste dédupliquée des positions sans `z` à interroger en altimétrie (caméras en tête, puis sommets < 150 m).
pub fn points_proches_sans_z(couche: &CoucheSig, cameras: &[LonLat]) -> Vec<LonLat> {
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
    for objet in &couche.objets {
        objet.geometrie.pour_chaque_point(&mut |p| {
            if p.z.is_none() {
                let d = vers_local(p.lon_lat(), camera);
                if d.est.hypot(d.nord) <= PORTEE_SOL_M {
                    ajouter(p.lon_lat());
                }
            }
        });
    }
    points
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
            let d = vers_local(p, camera);
            let dist = d.est.hypot(d.nord);
            (dist <= RAYON_REPLI_SOL_M).then_some((dist, z))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, z)| z)
}

/// Projette les objets visibles à moins de [`PORTEE_PHOTO_M`] dans le repère `(lacet, tangage)` de la photo.
#[allow(clippy::too_many_arguments)]
pub fn projeter_dans_photo(
    couche: &CoucheSig,
    style: &StyleCalcule,
    id_photo: &str,
    camera: LonLat,
    cap_photo_deg: f64,
    hauteur_camera_m: f64,
    calage: &Calage,
    altitudes_sol: &HashMap<(i64, i64), Option<f64>>,
) -> Vec<MarquePhoto> {
    let z_camera_opt = altitude_sol_camera(camera, altitudes_sol);

    let mut marques = Vec::new();
    for (index, objet) in couche.objets.iter().enumerate() {
        if !style.objets.get(index).is_some_and(|s| s.visible) {
            continue;
        }
        let mut proche = false;
        objet.geometrie.pour_chaque_point(&mut |p| {
            let local = vers_local(p.lon_lat(), camera);
            if local.est.hypot(local.nord) <= PORTEE_PHOTO_M {
                proche = true;
            }
        });
        if !proche {
            continue;
        }

        let decalage = objet
            .recalages
            .get(id_photo)
            .map(|r| r.decalage)
            .unwrap_or([0.0, 0.0]);
        let (type_geom, parties_brutes) = parties_geometrie(&objet.geometrie);
        let mut parties = Vec::with_capacity(parties_brutes.len());
        let mut dist_min = f64::INFINITY;

        for partie in parties_brutes {
            let mut angles = Vec::with_capacity(partie.len());
            for p in partie {
                let z =
                    p.z.or_else(|| altitudes_sol.get(&cle_sol(p.lon, p.lat)).copied().flatten());
                let local = vers_local(p.lon_lat(), camera);
                let dist = local.est.hypot(local.nord);
                dist_min = dist_min.min(dist);
                let chute = match (z_camera_opt, z) {
                    (Some(base), Some(zs)) => hauteur_camera_m + base - zs,
                    _ => hauteur_camera_m,
                };
                let (lacet, tangage) = direction_dans_photo(
                    local.est,
                    local.nord,
                    chute,
                    dist,
                    cap_photo_deg,
                    id_photo,
                    calage,
                );
                angles.push((
                    normaliser_angle(lacet + decalage[0]),
                    (tangage + decalage[1])
                        .clamp(-std::f64::consts::FRAC_PI_2, std::f64::consts::FRAC_PI_2),
                ));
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

/// Direction théorique `(lacet, tangage)` en radians dans le repère de la photo (sans recalage manuel).
pub fn direction_theorique(
    p: PointGeo,
    camera: LonLat,
    cap_photo_deg: f64,
    hauteur_camera_m: f64,
    calage: &Calage,
    id_photo: &str,
    altitudes_sol: &HashMap<(i64, i64), Option<f64>>,
) -> (f64, f64) {
    let local = vers_local(p.lon_lat(), camera);
    let dist = local.est.hypot(local.nord);
    let base = altitudes_sol
        .get(&cle_sol(camera.lon, camera.lat))
        .copied()
        .flatten();
    let z =
        p.z.or_else(|| altitudes_sol.get(&cle_sol(p.lon, p.lat)).copied().flatten());
    let chute = match (base, z) {
        (Some(b), Some(zs)) => hauteur_camera_m + b - zs,
        _ => hauteur_camera_m,
    };
    direction_dans_photo(
        local.est,
        local.nord,
        chute,
        dist,
        cap_photo_deg,
        id_photo,
        calage,
    )
}

fn direction_dans_photo(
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

fn parties_geometrie(geom: &Geometrie) -> (TypeMarque, Vec<&[PointGeo]>) {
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
    use crate::sig::{Crs, ObjetSig, Recalage};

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
            },
        );

        let couche = CoucheSig {
            objets: vec![
                ObjetSig {
                    id: 0,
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
        };
        let style = calculer_style(&couche, &StyleCouche::default(), &FiltreAttribut::default());
        let mut altitudes = HashMap::new();
        altitudes.insert(cle_sol(cam.lon, cam.lat), Some(250.0));
        let calage = Calage::default();

        let marques =
            projeter_dans_photo(&couche, &style, uuid, cam, 0.0, 2.0, &calage, &altitudes);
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
        };
        let style = calculer_style(&couche, &StyleCouche::default(), &FiltreAttribut::default());
        let calage = Calage::default();
        let uuid = "12345678-1234-1234-1234-1234567890ab";

        // 1. Cache vide : projeté à plat sans attendre la réponse réseau
        let marques_vide = projeter_dans_photo(
            &couche,
            &style,
            uuid,
            cam,
            0.0,
            2.0,
            &calage,
            &HashMap::new(),
        );
        assert_eq!(marques_vide.len(), 1);

        // 2. Repli sur une altitude en cache à 10 m + sommet à 200 m absent du cache
        let mut alts = HashMap::new();
        alts.insert(cle_sol(voisin_sol.lon, voisin_sol.lat), Some(250.0));
        alts.insert(cle_sol(proche.lon, proche.lat), Some(251.0));
        let marques_repli =
            projeter_dans_photo(&couche, &style, uuid, cam, 0.0, 2.0, &calage, &alts);
        assert_eq!(marques_repli.len(), 1);
        let (_, tangage_proche) = marques_repli[0].parties[0][0];
        let tangage_attendu = -(1.0_f64).atan2(20.0);
        assert!((tangage_proche - tangage_attendu).abs() < 1e-6);
    }
}
