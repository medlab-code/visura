// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Eau de la BD TOPO autour d'un point : cours d'eau (lignes) et plans d'eau ou surfaces d'eau (polygones).
//!
//! Porté de `web-measures` (`py/web_chutes.py::_water_across`, lecture par `roads._cell`) : les objets sont renvoyés
//! bruts, le tri (souterrains et tronçons fictifs écartés) se fait dans `coeur::profil::eau`.

use geo::geodesie::LonLat;

use crate::ClientWeb;
use crate::lieu::{anneaux_geojson, features, lignes_geojson, texte_propriete};
use crate::requeteur::requete_wfs_geojson;
use crate::voirie::{autour_de, niveau};

const TRONCONS: &str = "BDTOPO_V3:troncon_hydrographique";
const SURFACES: &str = "BDTOPO_V3:surface_hydrographique";
/// `fictif` n'existe pas sur `surface_hydrographique` : le GeoServer rejette la requête entière si on le demande.
const PROPRIETES_TRONCONS: &str =
    "nature,cpx_toponyme_de_cours_d_eau,position_par_rapport_au_sol,fictif,geometrie";
const PROPRIETES_SURFACES: &str =
    "nature,cpx_toponyme_de_cours_d_eau,position_par_rapport_au_sol,geometrie";
/// Objets lus au plus : bien au-delà de ce que contient une zone dense dans un rayon de quelques centaines de mètres.
const NOMBRE_MAX: usize = 2000;

/// Cours d'eau de la BD TOPO.
#[derive(Clone, Debug, PartialEq)]
pub struct TronconEau {
    pub ligne: Vec<LonLat>,
    /// Toponyme du cours d'eau (« l'Armançon »), sinon rien.
    pub nom: Option<String>,
    pub nature: String,
    /// Position par rapport au sol : négatif en souterrain.
    pub niveau: i32,
    /// Tronçon fictif (à travers un lac) : écarté du profil.
    pub fictif: bool,
}

/// Plan d'eau ou surface d'eau de la BD TOPO, décrit par ses anneaux (le premier contourne la surface, les suivants
/// sont des trous).
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceEau {
    pub anneaux: Vec<Vec<LonLat>>,
    /// Toponyme de la surface (« Canal de Bourgogne »), sinon rien.
    pub nom: Option<String>,
    pub nature: String,
    /// Position par rapport au sol : négatif en souterrain.
    pub niveau: i32,
    pub fictif: bool,
}

/// Eau dont une partie est à moins de `rayon_m` mètres de `centre`.
pub fn autour(
    client: &ClientWeb,
    centre: LonLat,
    rayon_m: f64,
) -> Result<(Vec<TronconEau>, Vec<SurfaceEau>), String> {
    let troncons = cours_d_eau_autour(client, centre, rayon_m)?;
    let filtre = autour_de(centre, rayon_m);
    let surfaces = lire_surfaces(&requete_wfs_geojson(
        client,
        SURFACES,
        &filtre,
        Some(PROPRIETES_SURFACES),
        NOMBRE_MAX,
        None,
    )?)?;
    Ok((troncons, surfaces))
}

/// Cours d'eau seuls, dont une partie est à moins de `rayon_m` mètres de `centre`.
pub fn cours_d_eau_autour(
    client: &ClientWeb,
    centre: LonLat,
    rayon_m: f64,
) -> Result<Vec<TronconEau>, String> {
    lire_troncons(&requete_wfs_geojson(
        client,
        TRONCONS,
        &autour_de(centre, rayon_m),
        Some(PROPRIETES_TRONCONS),
        NOMBRE_MAX,
        None,
    )?)
}

fn lire_troncons(json: &str) -> Result<Vec<TronconEau>, String> {
    let mut troncons = Vec::new();
    for feature in features(json)? {
        let proprietes = &feature["properties"];
        let nom = texte_propriete(proprietes, "cpx_toponyme_de_cours_d_eau");
        for ligne in lignes_geojson(&feature["geometry"]) {
            troncons.push(TronconEau {
                ligne,
                nom: (!nom.is_empty()).then(|| nom.clone()),
                nature: texte_propriete(proprietes, "nature"),
                niveau: niveau(&proprietes["position_par_rapport_au_sol"]),
                fictif: proprietes["fictif"].as_bool().unwrap_or(false),
            });
        }
    }
    Ok(troncons)
}

fn lire_surfaces(json: &str) -> Result<Vec<SurfaceEau>, String> {
    let mut surfaces = Vec::new();
    for feature in features(json)? {
        let proprietes = &feature["properties"];
        let anneaux = anneaux_geojson(&feature["geometry"]);
        if anneaux.is_empty() {
            continue;
        }
        let nom = texte_propriete(proprietes, "cpx_toponyme_de_cours_d_eau");
        surfaces.push(SurfaceEau {
            anneaux,
            nom: (!nom.is_empty()).then(|| nom.clone()),
            nature: texte_propriete(proprietes, "nature"),
            niveau: niveau(&proprietes["position_par_rapport_au_sol"]),
            fictif: proprietes["fictif"].as_bool().unwrap_or(false),
        });
    }
    Ok(surfaces)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collection(proprietes: &str, geometrie: &str) -> String {
        format!(r#"{{"features":[{{"properties":{{{proprietes}}},"geometry":{geometrie}}}]}}"#)
    }

    const LIGNE: &str = r#"{"type":"LineString","coordinates":[[5.0,47.0],[5.001,47.0]]}"#;

    #[test]
    fn lit_un_cours_d_eau() {
        let json = collection(
            r#""nature":"Ruisseau","cpx_toponyme_de_cours_d_eau":"la Vouge","position_par_rapport_au_sol":"0","fictif":false"#,
            LIGNE,
        );
        assert_eq!(
            lire_troncons(&json),
            Ok(vec![TronconEau {
                ligne: vec![
                    LonLat {
                        lon: 5.0,
                        lat: 47.0
                    },
                    LonLat {
                        lon: 5.001,
                        lat: 47.0
                    },
                ],
                nom: Some("la Vouge".to_owned()),
                nature: "Ruisseau".to_owned(),
                niveau: 0,
                fictif: false,
            }])
        );
    }

    #[test]
    fn lit_une_surface_avec_plusieurs_polygones_et_sans_nom() {
        let json = collection(
            r#""nature":"Plan d'eau","position_par_rapport_au_sol":-1,"cpx_toponyme_de_cours_d_eau":null"#,
            r#"{"type":"MultiPolygon","coordinates":[[[[5.0,47.0],[5.001,47.0],[5.001,47.001],[5.0,47.0]]],[[[5.1,47.0],[5.101,47.0],[5.1,47.001],[5.1,47.0]]]]}"#,
        );
        let surfaces = lire_surfaces(&json).unwrap();
        assert_eq!(surfaces.len(), 1);
        assert_eq!(surfaces[0].anneaux.len(), 2);
        assert_eq!(surfaces[0].nature, "Plan d'eau");
        assert_eq!(surfaces[0].niveau, -1);
        assert!(!surfaces[0].fictif);
        assert!(
            lire_surfaces(&collection(
                r#""nature":"Plan d'eau""#,
                r#"{"type":"Point","coordinates":[5.0,47.0]}"#
            ))
            .unwrap()
            .is_empty()
        );
    }

    #[test]
    fn lit_le_toponyme_d_une_surface() {
        let json = collection(
            r#""nature":"Canal","cpx_toponyme_de_cours_d_eau":"Canal de Bourgogne","position_par_rapport_au_sol":"0""#,
            r#"{"type":"Polygon","coordinates":[[[5.0,47.0],[5.001,47.0],[5.001,47.001],[5.0,47.0]]]}"#,
        );
        assert_eq!(
            lire_surfaces(&json).unwrap()[0].nom.as_deref(),
            Some("Canal de Bourgogne")
        );
    }

    #[test]
    fn reponse_illisible_en_erreur() {
        assert!(lire_troncons("<xml/>").is_err());
        assert!(lire_surfaces("<xml/>").is_err());
    }

    #[test]
    #[ignore = "réseau : BD TOPO de la Géoplateforme"]
    fn eau_de_la_vouge() {
        let client = ClientWeb::new(
            crate::Application {
                dossier_cache: "visura-essais",
                agent: "visura-essais",
            },
            None,
        );
        // La Vouge franchit la D16 à Saint-Jean-de-Bœuf, sous la photo 7af95369-e007-4f15-b189-a908a82a78c7
        let centre = LonLat {
            lon: 4.1684796,
            lat: 47.4073411,
        };
        let (troncons, _surfaces) = autour(&client, centre, 300.0).expect("BD TOPO");
        assert!(
            troncons
                .iter()
                .any(|t| t.nom.as_deref() == Some("la Vouge") && t.niveau == 0)
        );
    }
}
