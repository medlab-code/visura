// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Contours administratifs (ADMIN EXPRESS de l'IGN, par le service WFS de la Géoplateforme).

use std::collections::HashMap;
use std::time::Duration;

use geo::departements::Departement;
use geo::geodesie::LonLat;
use serde::Deserialize;

use crate::cache::{AGE_MAXIMAL_CACHE, ecrire_si_place, lire_si_frais};
use crate::reponse;
use crate::requeteur::extraire_anneau;
use crate::{ClientWeb, URL_WFS};

const COUCHE_DEPARTEMENT: &str = "ADMINEXPRESS-COG-CARTO-PE.LATEST:departement";
const COUCHE_EPCI: &str = "ADMINEXPRESS-COG-CARTO-PE.LATEST:epci";
const COUCHE_COMMUNE: &str = "ADMINEXPRESS-COG-CARTO-PE.LATEST:commune";
const COUCHE_CANTON: &str = "ADMINEXPRESS-COG-CARTO-PE.LATEST:canton";
const COUCHE_PR: &str = "BDTOPO_V3:point_de_repere";
const PAUSES_ESSAIS: [Duration; 2] = [Duration::from_millis(500), Duration::from_secs(2)];

/// Contours d'un département et de ses métropoles.
#[derive(Clone, Debug)]
pub struct LimitesTerritoire {
    pub departement: Vec<Vec<LonLat>>,
    /// Morceaux d'un autre département enfermés dans celui-ci (anneaux intérieurs).
    pub enclaves: Vec<Vec<LonLat>>,
    pub metropoles: Vec<Vec<LonLat>>,
}

#[derive(Default)]
struct Anneaux {
    exterieurs: Vec<Vec<LonLat>>,
    interieurs: Vec<Vec<LonLat>>,
}

impl Anneaux {
    /// Un polygone GeoJSON : le contour extérieur, puis ses trous.
    fn ajouter_polygone(&mut self, polygone: &serde_json::Value) {
        let Some(anneaux) = polygone.as_array() else {
            return;
        };
        let mut anneaux = anneaux.iter().map(extraire_anneau);
        let Some(exterieur) = anneaux.next().flatten() else {
            return;
        };
        self.exterieurs.push(exterieur);
        self.interieurs.extend(anneaux.flatten());
    }
}

/// Point de repère (PR) issu de `BDTOPO_V3:point_de_repere`.
#[derive(Clone, Debug, PartialEq)]
pub struct PointRepere {
    pub position: LonLat,
    pub numero: String,
    pub route: String,
}

/// Statut administratif et population d'une commune (ADMIN EXPRESS).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InfoCommune {
    pub population: u32,
    pub prefecture: bool,
    pub sous_prefecture: bool,
    pub chef_lieu_canton: bool,
}

#[derive(Deserialize)]
struct CollectionGeoJson {
    features: Vec<FeatureGeoJson>,
}

#[derive(Deserialize)]
struct FeatureGeoJson {
    geometry: Option<GeometrieGeoJson>,
    properties: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct GeometrieGeoJson {
    #[serde(rename = "type")]
    type_geom: String,
    coordinates: serde_json::Value,
}

/// Parse les anneaux des polygones d'une réponse GeoJSON WFS.
fn parser_anneaux_geojson(json: &str) -> Result<Anneaux, String> {
    let collection: CollectionGeoJson = serde_json::from_str(json)
        .map_err(|erreur| format!("réponse ADMIN EXPRESS illisible : {erreur}"))?;

    let mut anneaux = Anneaux::default();
    for feature in collection.features {
        let Some(geom) = feature.geometry else {
            continue;
        };
        match geom.type_geom.as_str() {
            "Polygon" => anneaux.ajouter_polygone(&geom.coordinates),
            "MultiPolygon" => {
                for polygone in geom.coordinates.as_array().into_iter().flatten() {
                    anneaux.ajouter_polygone(polygone);
                }
            }
            _ => {}
        }
    }
    Ok(anneaux)
}

/// Vrai pour une collection GeoJSON : la Géoplateforme renvoie parfois autre chose avec un statut 200.
fn est_collection_geojson(texte: &str) -> bool {
    #[derive(Deserialize)]
    struct Collection {
        #[serde(rename = "features")]
        _features: Vec<serde::de::IgnoredAny>,
    }
    serde_json::from_str::<Collection>(texte).is_ok()
}

pub(crate) fn telecharger_wfs_avec_cache(
    client: &ClientWeb,
    dossier_cache: &str,
    cle_cache: &str,
    url: &str,
) -> Result<String, String> {
    if let Some(racine) = client.cache()
        && let Some(json) = lire_si_frais(racine, dossier_cache, cle_cache, AGE_MAXIMAL_CACHE)
        && est_collection_geojson(&json)
    {
        return Ok(json);
    }

    let mut derniere_erreur = String::new();
    for essai in 0..=PAUSES_ESSAIS.len() {
        if let Some(pause) = essai.checked_sub(1).map(|i| PAUSES_ESSAIS[i]) {
            std::thread::sleep(pause);
        }
        match client.http().get(url).send() {
            Ok(reponse) if reponse.status().is_success() => match reponse::texte(reponse) {
                Ok(texte) if !est_collection_geojson(&texte) => {
                    derniere_erreur = "la réponse n'est pas du GeoJSON".to_owned();
                }
                Ok(texte) => {
                    if let Some(racine) = client.cache() {
                        ecrire_si_place(racine, dossier_cache, cle_cache, &texte);
                    }
                    return Ok(texte);
                }
                Err(err) => derniere_erreur = format!("lecture de la réponse WFS : {err}"),
            },
            Ok(reponse)
                if reponse.status().is_client_error()
                    && !matches!(
                        reponse.status(),
                        reqwest::StatusCode::TOO_MANY_REQUESTS
                            | reqwest::StatusCode::REQUEST_TIMEOUT
                    ) =>
            {
                return Err(format!("statut HTTP {}", reponse.status()));
            }
            Ok(reponse) => derniere_erreur = format!("statut HTTP {}", reponse.status()),
            Err(err) => derniere_erreur = format!("requête WFS impossible : {err}"),
        }
    }

    Err(format!(
        "WFS IGN injoignable après {} essais : {derniere_erreur}",
        PAUSES_ESSAIS.len() + 1
    ))
}

fn charger_couche(
    client: &ClientWeb,
    cle_cache: &str,
    couche: &str,
    cql: &str,
) -> Result<Anneaux, String> {
    let url = format!(
        "{URL_WFS}?SERVICE=WFS&VERSION=2.0.0&REQUEST=GetFeature\
         &TYPENAMES={couche}&OUTPUTFORMAT=application/json\
         &SRSNAME=EPSG:4326&CQL_FILTER={cql}"
    );
    let texte = telecharger_wfs_avec_cache(client, "admin", cle_cache, &url)?;
    parser_anneaux_geojson(&texte)
}

/// Charge les contours d'un département et de ses métropoles.
pub fn charger_limites(
    client: &ClientWeb,
    departement: &Departement,
) -> Result<LimitesTerritoire, String> {
    let code = departement.code;
    let contour = charger_couche(
        client,
        &format!("dep_{code}"),
        COUCHE_DEPARTEMENT,
        &format!("code_insee%3D%27{code}%27"),
    )?;
    if contour.exterieurs.is_empty() {
        return Err(format!("contour du département {code} introuvable"));
    }
    let mut metropoles = Vec::new();
    for metropole in departement.metropoles() {
        let siren = metropole.siren;
        let anneaux = charger_couche(
            client,
            &format!("epci_{siren}"),
            COUCHE_EPCI,
            &format!("code_siren%3D%27{siren}%27"),
        )?;
        metropoles.extend(anneaux.exterieurs);
    }
    Ok(LimitesTerritoire {
        departement: contour.exterieurs,
        enclaves: contour.interieurs,
        metropoles,
    })
}

/// Charge les contours des communes d'un département.
pub fn charger_communes(
    client: &ClientWeb,
    code_departement: &str,
) -> Result<Vec<Vec<LonLat>>, String> {
    let anneaux = charger_couche(
        client,
        &format!("communes_{code_departement}"),
        COUCHE_COMMUNE,
        &format!("code_insee_du_departement%3D%27{code_departement}%27"),
    )?;
    Ok(anneaux.exterieurs)
}

/// Parse une table `code_insee -> nom` issue d'ADMIN EXPRESS.
fn parser_noms_communes_geojson(json: &str) -> Result<HashMap<String, String>, String> {
    let collection: CollectionGeoJson = serde_json::from_str(json)
        .map_err(|erreur| format!("réponse communes illisible : {erreur}"))?;
    let mut table = HashMap::new();
    for feature in collection.features {
        let Some(props) = feature.properties else {
            continue;
        };
        let Some(code) = props.get("code_insee").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let nom = props
            .get("nom_officiel")
            .or_else(|| props.get("nom"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .trim();
        if !code.trim().is_empty() && !nom.is_empty() {
            table.insert(code.trim().to_owned(), nom.to_owned());
        }
    }
    Ok(table)
}

/// Normalise un nom de commune ou de canton pour la correspondance (casse, accents, tirets et apostrophes).
pub fn normaliser_nom_commune(nom: &str) -> String {
    let mut out = String::with_capacity(nom.len());
    for c in nom.trim().chars() {
        let mapped = match c {
            'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => 'e',
            'à' | 'â' | 'ä' | 'À' | 'Â' | 'Ä' => 'a',
            'î' | 'ï' | 'Î' | 'Ï' => 'i',
            'ô' | 'ö' | 'Ô' | 'Ö' => 'o',
            'ù' | 'û' | 'ü' | 'Ù' | 'Û' | 'Ü' => 'u',
            'ç' | 'Ç' => 'c',
            'ÿ' | 'Ÿ' => 'y',
            'œ' | 'Œ' => {
                out.push_str("oe");
                continue;
            }
            'æ' | 'Æ' => {
                out.push_str("ae");
                continue;
            }
            '-' | '’' | '\'' | ' ' => ' ',
            _ => c.to_ascii_lowercase(),
        };
        if mapped != ' ' || !out.ends_with(' ') {
            out.push(mapped);
        }
    }
    out.trim().to_owned()
}

/// Retire un éventuel suffixe numérique final d'un nom de canton (« Dijon-1 » → « Dijon »).
fn nom_bureau_canton(nom: &str) -> &str {
    let nom = nom.trim();
    if let Some((gauche, droite)) = nom.rsplit_once('-')
        && !droite.is_empty()
        && droite.chars().all(|c| c.is_ascii_digit())
    {
        return gauche;
    }
    nom
}

fn parser_infos_communes_geojson(
    json_communes: &str,
    json_cantons: &str,
) -> Result<HashMap<String, InfoCommune>, String> {
    let communes: CollectionGeoJson = serde_json::from_str(json_communes)
        .map_err(|erreur| format!("réponse communes illisible : {erreur}"))?;
    let cantons: CollectionGeoJson = serde_json::from_str(json_cantons)
        .map_err(|erreur| format!("réponse cantons illisible : {erreur}"))?;

    let mut table: HashMap<String, InfoCommune> = HashMap::new();
    for feature in communes.features {
        let Some(props) = feature.properties else {
            continue;
        };
        let nom = props
            .get("nom_officiel")
            .or_else(|| props.get("nom"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .trim();
        let cle = normaliser_nom_commune(nom);
        if cle.is_empty() {
            continue;
        }
        let statut = props
            .get("statut")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        let population = props
            .get("population")
            .and_then(serde_json::Value::as_u64)
            .and_then(|p| u32::try_from(p).ok())
            .unwrap_or(0);
        let statut_bas = statut.to_ascii_lowercase();
        let prefecture =
            statut_bas.contains("préfecture") && !statut_bas.contains("sous-préfecture");
        let sous_prefecture = statut_bas.contains("sous-préfecture");
        table
            .entry(cle)
            .and_modify(|info| {
                info.population = info.population.max(population);
                info.prefecture |= prefecture;
                info.sous_prefecture |= sous_prefecture;
            })
            .or_insert(InfoCommune {
                population,
                prefecture,
                sous_prefecture,
                chef_lieu_canton: false,
            });
    }

    for feature in cantons.features {
        let Some(props) = feature.properties else {
            continue;
        };
        let nom = props
            .get("nom_officiel")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        let cle = normaliser_nom_commune(nom_bureau_canton(nom));
        if let Some(info) = table.get_mut(&cle) {
            info.chef_lieu_canton = true;
        }
    }
    Ok(table)
}

/// Charge les statuts (préfecture, sous-préfecture, chef-lieu de canton) et populations des communes d'un département,
/// mis en cache sur disque.
pub fn charger_infos_communes(
    client: &ClientWeb,
    code_departement: &str,
) -> Result<HashMap<String, InfoCommune>, String> {
    let url_communes = format!(
        "{URL_WFS}?SERVICE=WFS&VERSION=2.0.0&REQUEST=GetFeature\
         &TYPENAMES={COUCHE_COMMUNE}&OUTPUTFORMAT=application/json\
         &PROPERTYNAME=nom_officiel,statut,population\
         &CQL_FILTER=code_insee_du_departement%3D%27{code_departement}%27"
    );
    let url_cantons = format!(
        "{URL_WFS}?SERVICE=WFS&VERSION=2.0.0&REQUEST=GetFeature\
         &TYPENAMES={COUCHE_CANTON}&OUTPUTFORMAT=application/json\
         &PROPERTYNAME=nom_officiel\
         &CQL_FILTER=code_insee_du_departement%3D%27{code_departement}%27"
    );
    let json_communes = telecharger_wfs_avec_cache(
        client,
        "admin",
        &format!("infos_communes_{code_departement}"),
        &url_communes,
    )?;
    let json_cantons = telecharger_wfs_avec_cache(
        client,
        "admin",
        &format!("cantons_{code_departement}"),
        &url_cantons,
    )?;
    parser_infos_communes_geojson(&json_communes, &json_cantons)
}

/// Charge la correspondance `code_insee -> nom` des communes d'un département, mise en cache sur disque.
pub fn charger_noms_communes(
    client: &ClientWeb,
    code_departement: &str,
) -> Result<HashMap<String, String>, String> {
    let url = format!(
        "{URL_WFS}?SERVICE=WFS&VERSION=2.0.0&REQUEST=GetFeature\
         &TYPENAMES={COUCHE_COMMUNE}&OUTPUTFORMAT=application/json\
         &PROPERTYNAME=code_insee,nom_officiel\
         &CQL_FILTER=code_insee_du_departement%3D%27{code_departement}%27"
    );
    let texte = telecharger_wfs_avec_cache(
        client,
        "admin",
        &format!("noms_communes_{code_departement}"),
        &url,
    )?;
    parser_noms_communes_geojson(&texte)
}

/// Parse les points de repère (`BDTOPO_V3:point_de_repere`) d'une réponse GeoJSON WFS.
fn parser_pr_geojson(json: &str) -> Result<Vec<PointRepere>, String> {
    let collection: CollectionGeoJson =
        serde_json::from_str(json).map_err(|erreur| format!("réponse PR illisible : {erreur}"))?;

    let mut resultat = Vec::new();
    for feature in collection.features {
        let Some(geom) = feature.geometry else {
            continue;
        };
        if geom.type_geom != "Point" {
            continue;
        }
        let Some(coords) = geom.coordinates.as_array() else {
            continue;
        };
        let (Some(lon), Some(lat)) = (
            coords.first().and_then(serde_json::Value::as_f64),
            coords.get(1).and_then(serde_json::Value::as_f64),
        ) else {
            continue;
        };
        if !lon.is_finite() || !lat.is_finite() {
            continue;
        }
        let props = feature.properties.unwrap_or_default();
        let numero = props
            .get("numero")
            .and_then(|v| match v {
                serde_json::Value::String(s) => Some(s.trim().to_owned()),
                serde_json::Value::Number(n) => Some(n.to_string()),
                _ => None,
            })
            .unwrap_or_default();
        let route = props
            .get("route")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .trim()
            .to_owned();
        if !numero.is_empty() {
            resultat.push(PointRepere {
                position: LonLat { lon, lat },
                numero,
                route,
            });
        }
    }
    Ok(resultat)
}

/// Charge les points de repère (PR) de la BD TOPO dans une emprise WGS 84.
pub fn charger_pr_emprise(
    client: &ClientWeb,
    lat_min: f64,
    lon_min: f64,
    lat_max: f64,
    lon_max: f64,
) -> Result<Vec<PointRepere>, String> {
    if ![lat_min, lon_min, lat_max, lon_max]
        .iter()
        .all(|v| v.is_finite())
    {
        return Err("emprise invalide".to_owned());
    }
    let cle = format!("pr_{lat_min:.2}_{lon_min:.2}_{lat_max:.2}_{lon_max:.2}");
    let url = format!(
        "{URL_WFS}?SERVICE=WFS&VERSION=2.0.0&REQUEST=GetFeature\
         &TYPENAMES={COUCHE_PR}&OUTPUTFORMAT=application/json\
         &SRSNAME=EPSG:4326&COUNT=1000\
         &BBOX={lat_min:.4},{lon_min:.4},{lat_max:.4},{lon_max:.4},urn:ogc:def:crs:EPSG::4326"
    );
    let texte = telecharger_wfs_avec_cache(client, "pr", &cle, &url)?;
    parser_pr_geojson(&texte)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seule_une_collection_geojson_est_gardee() {
        assert!(est_collection_geojson(
            r#"{"type":"FeatureCollection","features":[{"type":"Feature"}]}"#
        ));
        for autre in [
            "# HELP jmx_config_reload",
            r#"{"error":"panne"}"#,
            r#"{"features":[{"#,
        ] {
            assert!(!est_collection_geojson(autre), "{autre}");
        }
    }

    #[test]
    fn charger_pr_emprise_refuse_les_coordonnees_non_finies() {
        let client = ClientWeb::new(
            crate::Application {
                dossier_cache: "visura-essais",
                agent: "visura-essais",
            },
            None,
        );
        assert!(charger_pr_emprise(&client, f64::NAN, 4.0, 47.0, 5.0).is_err());
        assert!(charger_pr_emprise(&client, 47.0, f64::INFINITY, 47.5, 5.0).is_err());
    }

    #[test]
    fn parse_polygones_admin_synthetiques() {
        let json = r#"{
            "type": "FeatureCollection",
            "features": [
                {
                    "type": "Feature",
                    "geometry": {
                        "type": "MultiPolygon",
                        "coordinates": [
                            [[[4.5, 47.0], [5.0, 47.0], [5.0, 47.5], [4.5, 47.5], [4.5, 47.0]]],
                            [[[4.1, 47.1], [4.2, 47.1], [4.2, 47.2], [4.1, 47.1]]]
                        ]
                    }
                }
            ]
        }"#;
        let anneaux = parser_anneaux_geojson(json).expect("GeoJSON valide");
        assert_eq!(anneaux.exterieurs.len(), 2);
        assert_eq!(anneaux.exterieurs[0].len(), 4);
        assert_eq!(anneaux.exterieurs[1].len(), 3);
        assert!(anneaux.interieurs.is_empty());
    }

    #[test]
    fn les_anneaux_interieurs_sont_les_enclaves() {
        let json = r#"{
            "type": "FeatureCollection",
            "features": [{
                "type": "Feature",
                "geometry": {
                    "type": "Polygon",
                    "coordinates": [
                        [[4.0, 44.0], [5.0, 44.0], [5.0, 45.0], [4.0, 45.0], [4.0, 44.0]],
                        [[4.4, 44.4], [4.4, 44.5], [4.5, 44.5], [4.4, 44.4]]
                    ]
                }
            }]
        }"#;
        let anneaux = parser_anneaux_geojson(json).expect("GeoJSON valide");
        assert_eq!(anneaux.exterieurs.len(), 1);
        assert_eq!(anneaux.interieurs.len(), 1);
        assert_eq!(anneaux.interieurs[0].len(), 3);
    }

    #[test]
    fn parse_pr_synthetiques() {
        let json = r#"{
            "type": "FeatureCollection",
            "features": [
                {
                    "type": "Feature",
                    "geometry": { "type": "Point", "coordinates": [5.04, 47.32] },
                    "properties": { "route": "D974", "numero": "12" }
                }
            ]
        }"#;
        let prs = parser_pr_geojson(json).expect("GeoJSON valide");
        assert_eq!(prs.len(), 1);
        assert_eq!(prs[0].numero, "12");
        assert_eq!(prs[0].route, "D974");
    }

    #[test]
    fn parse_noms_communes_synthetiques() {
        let json = r#"{
            "type": "FeatureCollection",
            "features": [
                {
                    "type": "Feature",
                    "geometry": null,
                    "properties": { "code_insee": "21231", "nom_officiel": "Dijon" }
                },
                {
                    "type": "Feature",
                    "geometry": null,
                    "properties": { "code_insee": "21054", "nom_officiel": "Beaune" }
                }
            ]
        }"#;
        let table = parser_noms_communes_geojson(json).expect("GeoJSON valide");
        assert_eq!(table.get("21231").map(String::as_str), Some("Dijon"));
        assert_eq!(table.get("21054").map(String::as_str), Some("Beaune"));
    }

    #[test]
    fn parse_infos_communes_et_cantons_synthetiques() {
        let json_communes = r#"{
            "type": "FeatureCollection",
            "features": [
                {
                    "type": "Feature",
                    "geometry": null,
                    "properties": { "nom_officiel": "Dijon", "statut": "Préfecture de région", "population": 161830 }
                },
                {
                    "type": "Feature",
                    "geometry": null,
                    "properties": { "nom_officiel": "Châtillon-sur-Seine", "statut": "Commune simple", "population": 5443 }
                },
                {
                    "type": "Feature",
                    "geometry": null,
                    "properties": { "nom_officiel": "Pont", "statut": "Commune simple", "population": 157 }
                }
            ]
        }"#;
        let json_cantons = r#"{
            "type": "FeatureCollection",
            "features": [
                { "type": "Feature", "geometry": null, "properties": { "nom_officiel": "Dijon-1" } },
                { "type": "Feature", "geometry": null, "properties": { "nom_officiel": "Châtillon-sur-Seine" } }
            ]
        }"#;
        let table =
            parser_infos_communes_geojson(json_communes, json_cantons).expect("GeoJSON valide");
        let dijon = table.get(&normaliser_nom_commune("DIJON")).expect("Dijon");
        assert!(dijon.prefecture);
        assert!(dijon.chef_lieu_canton);
        assert_eq!(dijon.population, 161830);
        let chatillon = table
            .get(&normaliser_nom_commune("CHATILLON-SUR-SEINE"))
            .expect("Châtillon");
        assert!(!chatillon.prefecture);
        assert!(chatillon.chef_lieu_canton);
        let pont = table.get(&normaliser_nom_commune("Pont")).expect("Pont");
        assert!(!pont.chef_lieu_canton);
    }
}
