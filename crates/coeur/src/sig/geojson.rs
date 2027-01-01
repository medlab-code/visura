// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Lecture et écriture GeoJSON (WGS 84 ou Lambert 93 à l'import, WGS 84 à l'export).

use std::collections::BTreeMap;
use std::f64::consts::TAU;

use serde_json::{Map, Value, json};

use super::{
    CoucheSig, Crs, Geometrie, ObjetSig, PointGeo, Recalage, Valeur, convertir_point, detecter_crs,
    est_uuid,
};

/// Lit un texte GeoJSON (`FeatureCollection` ou `Feature`) et le convertit en WGS 84.
pub fn lire_geojson(texte: &str) -> Result<CoucheSig, String> {
    let racine: Value =
        serde_json::from_str(texte).map_err(|e| format!("GeoJSON illisible : {e}"))?;
    let nom_crs = racine
        .get("crs")
        .and_then(|c| c.get("properties"))
        .and_then(|p| p.get("name"))
        .and_then(Value::as_str);

    let entites: Vec<&Value> = match racine.get("type").and_then(Value::as_str) {
        Some("FeatureCollection") => racine
            .get("features")
            .and_then(Value::as_array)
            .map(|a| a.iter().collect())
            .unwrap_or_default(),
        Some("Feature") => vec![&racine],
        _ => {
            return Err(
                "le fichier GeoJSON doit contenir une FeatureCollection ou un Feature".to_owned(),
            );
        }
    };

    let mut valides = Vec::new();
    let mut entites_gardees = Vec::new();
    let mut premier_sommet: Option<(f64, f64)> = None;
    for f in entites {
        if let Some(premier) = premier_sommet_entite(f) {
            premier_sommet.get_or_insert(premier);
            valides.push(f);
        } else {
            entites_gardees.push(f.clone());
        }
    }

    let Some(premier) = premier_sommet else {
        return Err("aucun objet avec une géométrie".to_owned());
    };
    let crs = detecter_crs(nom_crs, premier)?;
    if crs == Crs::Lambert93 {
        entites_gardees
            .iter_mut()
            .for_each(convertir_entite_lambert93);
    }

    let mut colonnes = Vec::new();
    let mut objets = Vec::with_capacity(valides.len());
    for (index, f) in valides.into_iter().enumerate() {
        objets.push(objet_depuis_entite(f, index, crs, &mut colonnes)?);
    }

    Ok(CoucheSig {
        objets,
        colonnes,
        crs_origine: crs,
        nb_ignores: entites_gardees.len(),
        entites_gardees,
    })
}

/// Premier sommet d'un Feature affichable ; `None` pour une géométrie nulle, vide ou `GeometryCollection`.
pub fn premier_sommet_entite(entite: &Value) -> Option<(f64, f64)> {
    let geom = entite.get("geometry")?;
    if geom.get("type")?.as_str()? == "GeometryCollection" {
        return None;
    }
    premier_point_json(geom.get("coordinates")?)
}

/// Construit l'objet d'un Feature affichable et complète la liste des colonnes.
fn objet_depuis_entite(
    entite: &Value,
    index: usize,
    crs: Crs,
    colonnes: &mut Vec<String>,
) -> Result<ObjetSig, String> {
    let geom = entite.get("geometry").ok_or("géométrie absente")?;
    let geometrie = parser_geometrie(geom, crs)?;

    let mut attributs = BTreeMap::new();
    let mut recalages_wm_prop = None;
    if let Some(props) = entite.get("properties").and_then(Value::as_object) {
        for (cle, val) in props {
            if cle == "wm_recalages" {
                recalages_wm_prop = Some(val);
                continue;
            }
            if !colonnes.iter().any(|c| c == cle) {
                colonnes.push(cle.clone());
            }
            attributs.insert(cle.clone(), valeur_depuis_json(val));
        }
    }

    let recalages = entite
        .get("recalages")
        .and_then(parser_recalages_json)
        .or_else(|| recalages_wm_prop.and_then(parser_recalages_valeur_ou_texte))
        .unwrap_or_default();

    Ok(ObjetSig {
        id: index,
        id_origine: entite.get("id").cloned(),
        geometrie,
        attributs,
        recalages,
    })
}

/// Passe en WGS 84 la géométrie d'un Feature gardé tel quel.
fn convertir_entite_lambert93(entite: &mut Value) {
    let Some(membres) = entite.as_object_mut() else {
        return;
    };
    membres.remove("bbox");
    if let Some(geom) = membres.get_mut("geometry") {
        convertir_geometrie_lambert93(geom);
    }
}

fn convertir_geometrie_lambert93(geom: &mut Value) {
    let Some(membres) = geom.as_object_mut() else {
        return;
    };
    membres.remove("bbox");
    if let Some(coords) = membres.get_mut("coordinates") {
        convertir_coordonnees_lambert93(coords);
    }
    if let Some(Value::Array(geometries)) = membres.get_mut("geometries") {
        geometries
            .iter_mut()
            .for_each(convertir_geometrie_lambert93);
    }
}

/// Convertit une position `[x, y, …]`, ou récursivement des listes de positions.
fn convertir_coordonnees_lambert93(coords: &mut Value) {
    let Value::Array(elements) = coords else {
        return;
    };
    if let [x, y, ..] = elements.as_mut_slice()
        && let (Some(est), Some(nord)) = (x.as_f64(), y.as_f64())
    {
        let p = convertir_point(est, nord, None, Crs::Lambert93);
        *x = json!(p.lon);
        *y = json!(p.lat);
        return;
    }
    elements
        .iter_mut()
        .for_each(convertir_coordonnees_lambert93);
}

/// Sérialise la couche en GeoJSON WGS 84 (avec les recalages éventuels et les Features gardés).
pub fn ecrire_geojson(couche: &CoucheSig) -> Result<String, String> {
    let features: Vec<Value> = couche
        .objets
        .iter()
        .map(|objet| objet_vers_entite(objet, &couche.colonnes))
        .chain(couche.entites_gardees.iter().cloned())
        .collect();

    let collection = json!({
        "type": "FeatureCollection",
        "features": features,
    });
    serde_json::to_string_pretty(&collection)
        .map_err(|e| format!("sérialisation GeoJSON impossible : {e}"))
}

fn objet_vers_entite(objet: &ObjetSig, colonnes: &[String]) -> Value {
    let mut props = Map::new();
    for col in colonnes {
        let val = objet.attributs.get(col).unwrap_or(&Valeur::Nulle);
        props.insert(col.clone(), valeur_vers_json(val));
    }
    for (cle, val) in &objet.attributs {
        if !props.contains_key(cle) {
            props.insert(cle.clone(), valeur_vers_json(val));
        }
    }
    let mut feat = Map::new();
    feat.insert("type".to_owned(), Value::String("Feature".to_owned()));
    if let Some(id) = &objet.id_origine {
        feat.insert("id".to_owned(), id.clone());
    }
    feat.insert("geometry".to_owned(), geometrie_vers_json(&objet.geometrie));
    feat.insert("properties".to_owned(), Value::Object(props));
    if !objet.recalages.is_empty() {
        feat.insert(
            "recalages".to_owned(),
            recalages_vers_json(&objet.recalages),
        );
    }
    Value::Object(feat)
}

fn premier_point_json(coords: &Value) -> Option<(f64, f64)> {
    let arr = coords.as_array()?;
    if arr.is_empty() {
        return None;
    }
    if arr.first().and_then(Value::as_f64).is_some() {
        let x = arr.first()?.as_f64()?;
        let y = arr.get(1)?.as_f64()?;
        if x.is_finite() && y.is_finite() {
            return Some((x, y));
        }
        return None;
    }
    arr.iter().find_map(premier_point_json)
}

fn parser_point(val: &Value, crs: Crs) -> Result<PointGeo, String> {
    let arr = val
        .as_array()
        .ok_or_else(|| "coordonnées de point invalides".to_owned())?;
    let x = arr
        .first()
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .ok_or_else(|| "abscisse invalide".to_owned())?;
    let y = arr
        .get(1)
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .ok_or_else(|| "ordonnée invalide".to_owned())?;
    let z = arr.get(2).and_then(Value::as_f64).filter(|v| v.is_finite());
    Ok(convertir_point(x, y, z, crs))
}

fn parser_liste_points(val: &Value, crs: Crs) -> Result<Vec<PointGeo>, String> {
    let arr = val
        .as_array()
        .ok_or_else(|| "liste de points invalide".to_owned())?;
    arr.iter().map(|p| parser_point(p, crs)).collect()
}

fn parser_liste_lignes(val: &Value, crs: Crs) -> Result<Vec<Vec<PointGeo>>, String> {
    let arr = val
        .as_array()
        .ok_or_else(|| "liste de lignes invalide".to_owned())?;
    arr.iter().map(|l| parser_liste_points(l, crs)).collect()
}

fn parser_geometrie(geom: &Value, crs: Crs) -> Result<Geometrie, String> {
    let type_geom = geom
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| "type de géométrie absent".to_owned())?;
    let coords = geom
        .get("coordinates")
        .ok_or_else(|| "coordonnées absentes".to_owned())?;
    match type_geom {
        "Point" => Ok(Geometrie::Point(parser_point(coords, crs)?)),
        "MultiPoint" => Ok(Geometrie::MultiPoint(parser_liste_points(coords, crs)?)),
        "LineString" => Ok(Geometrie::Ligne(parser_liste_points(coords, crs)?)),
        "MultiLineString" => Ok(Geometrie::MultiLigne(parser_liste_lignes(coords, crs)?)),
        "Polygon" => Ok(Geometrie::Polygone(parser_liste_lignes(coords, crs)?)),
        "MultiPolygon" => {
            let arr = coords
                .as_array()
                .ok_or_else(|| "liste de polygones invalide".to_owned())?;
            let polys = arr
                .iter()
                .map(|p| parser_liste_lignes(p, crs))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Geometrie::MultiPolygone(polys))
        }
        autre => Err(format!("géométrie non prise en charge : {autre}")),
    }
}

fn valeur_depuis_json(v: &Value) -> Valeur {
    match v {
        Value::Null => Valeur::Nulle,
        Value::Bool(b) => Valeur::Bool(*b),
        Value::Number(n) => n.as_f64().map_or(Valeur::Nulle, Valeur::Nombre),
        Value::String(s) => Valeur::Texte(s.clone()),
        Value::Array(_) | Value::Object(_) => Valeur::Texte(v.to_string()),
    }
}

fn valeur_vers_json(v: &Valeur) -> Value {
    match v {
        Valeur::Nulle => Value::Null,
        Valeur::Bool(b) => Value::Bool(*b),
        Valeur::Nombre(x) => nombre_vers_json(*x),
        Valeur::Texte(s) => Value::String(s.clone()),
    }
}

/// Un nombre entier exactement représentable s'écrit sans décimale (`12` et non `12.0`).
fn nombre_vers_json(x: f64) -> Value {
    const LIMITE_ENTIERS_EXACTS: f64 = (1_u64 << 53) as f64;
    if x.fract() == 0.0 && x.abs() < LIMITE_ENTIERS_EXACTS {
        json!(x as i64)
    } else {
        serde_json::Number::from_f64(x).map_or(Value::Null, Value::Number)
    }
}

fn point_vers_json(p: &PointGeo) -> Value {
    match p.z {
        Some(z) if z.is_finite() => json!([p.lon, p.lat, z]),
        _ => json!([p.lon, p.lat]),
    }
}

fn geometrie_vers_json(g: &Geometrie) -> Value {
    let liste = |pts: &[PointGeo]| Value::Array(pts.iter().map(point_vers_json).collect());
    let lignes = |ls: &[Vec<PointGeo>]| Value::Array(ls.iter().map(|l| liste(l)).collect());
    match g {
        Geometrie::Point(p) => json!({ "type": "Point", "coordinates": point_vers_json(p) }),
        Geometrie::MultiPoint(pts) => {
            json!({ "type": "MultiPoint", "coordinates": liste(pts) })
        }
        Geometrie::Ligne(pts) => {
            json!({ "type": "LineString", "coordinates": liste(pts) })
        }
        Geometrie::MultiLigne(ls) => {
            json!({ "type": "MultiLineString", "coordinates": lignes(ls) })
        }
        Geometrie::Polygone(ls) => {
            json!({ "type": "Polygon", "coordinates": lignes(ls) })
        }
        Geometrie::MultiPolygone(ps) => json!({
            "type": "MultiPolygon",
            "coordinates": Value::Array(ps.iter().map(|p| lignes(p)).collect()),
        }),
    }
}

fn parser_paire(val: Option<&Value>, max: f64) -> Option<[f64; 2]> {
    let arr = val?.as_array()?;
    if arr.len() != 2 {
        return None;
    }
    let a = arr[0].as_f64()?;
    let b = arr[1].as_f64()?;
    (a.is_finite() && b.is_finite() && a.abs() <= max && b.abs() <= max).then_some([a, b])
}

fn parser_recalages_valeur_ou_texte(val: &Value) -> Option<BTreeMap<String, Recalage>> {
    if let Some(s) = val.as_str() {
        let parsed: Value = serde_json::from_str(s).ok()?;
        parser_recalages_json(&parsed)
    } else {
        parser_recalages_json(val)
    }
}

fn parser_recalages_json(val: &Value) -> Option<BTreeMap<String, Recalage>> {
    let obj = val.as_object()?;
    let mut map = BTreeMap::new();
    for (id, item) in obj {
        if !est_uuid(id) {
            continue;
        }
        let Some(decalage) = parser_paire(item.get("decalage"), TAU) else {
            continue;
        };
        let position = parser_paire(item.get("position"), 180.0);
        let sequence = item
            .get("sequence")
            .and_then(Value::as_str)
            .filter(|s| est_uuid(s))
            .map(str::to_owned);
        map.insert(
            id.clone(),
            Recalage {
                decalage,
                position,
                sequence,
                automatique: item.get("automatique").and_then(Value::as_bool) == Some(true),
            },
        );
    }
    (!map.is_empty()).then_some(map)
}

fn recalages_vers_json(recalages: &BTreeMap<String, Recalage>) -> Value {
    let mut obj = Map::new();
    for (id, r) in recalages {
        let mut entree = Map::new();
        entree.insert("decalage".to_owned(), json!(r.decalage));
        if let Some(pos) = r.position {
            entree.insert("position".to_owned(), json!(pos));
        }
        if let Some(seq) = &r.sequence {
            entree.insert("sequence".to_owned(), Value::String(seq.clone()));
        }
        if r.automatique {
            entree.insert("automatique".to_owned(), json!(true));
        }
        obj.insert(id.clone(), Value::Object(entree));
    }
    Value::Object(obj)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aller_retour_geojson_wgs84_z_et_recalages() {
        let uuid = "12345678-1234-1234-1234-1234567890ab";
        let releve = "12345678-1234-1234-1234-1234567890ac";
        let texte = format!(
            r#"{{
              "type": "FeatureCollection",
              "features": [
                {{
                  "type": "Feature",
                  "geometry": {{ "type": "Point", "coordinates": [5.0415, 47.322, 245.5] }},
                  "properties": {{ "nom": "Borne A", "hauteur": 1.2 }},
                  "recalages": {{
                    "{uuid}": {{ "decalage": [0.01, -0.02], "position": [5.0414, 47.3219] }},
                    "{releve}": {{ "decalage": [0.01, -0.02], "automatique": true }}
                  }}
                }},
                {{
                  "type": "Feature",
                  "geometry": {{ "type": "GeometryCollection", "geometries": [] }},
                  "properties": {{}}
                }}
              ]
            }}"#
        );
        let couche = lire_geojson(&texte).unwrap();
        assert_eq!(couche.crs_origine, Crs::Wgs84);
        assert_eq!(couche.objets.len(), 1);
        assert_eq!(couche.colonnes, vec!["hauteur", "nom"]);
        assert!(!couche.objets[0].recalages[uuid].automatique);
        assert!(couche.objets[0].recalages[releve].automatique);
        match couche.objets[0].geometrie {
            Geometrie::Point(p) => assert_eq!(p.z, Some(245.5)),
            _ => panic!("Point attendu"),
        }

        let ecrit = ecrire_geojson(&couche).unwrap();
        let relu = lire_geojson(&ecrit).unwrap();
        assert_eq!(relu.objets.len(), 1);
        assert_eq!(relu.objets[0].recalages, couche.objets[0].recalages);
    }

    #[test]
    fn import_geojson_lambert93_auto() {
        let texte = r#"{
            "type": "FeatureCollection",
            "features": [{
                "type": "Feature",
                "geometry": { "type": "Point", "coordinates": [700000.0, 6600000.0] },
                "properties": { "id": 1 }
            }]
        }"#;
        let couche = lire_geojson(texte).unwrap();
        assert_eq!(couche.crs_origine, Crs::Lambert93);
        let Geometrie::Point(p) = couche.objets[0].geometrie else {
            panic!("Point attendu");
        };
        assert!((p.lon - 3.0).abs() < 1e-4);
        assert!((p.lat - 46.5).abs() < 1e-4);
    }

    #[test]
    fn erreur_crs_inconnu() {
        let texte = r#"{
            "type": "FeatureCollection",
            "crs": { "properties": { "name": "EPSG:3857" } },
            "features": [{
                "type": "Feature",
                "geometry": { "type": "Point", "coordinates": [560000.0, 5990000.0] },
                "properties": {}
            }]
        }"#;
        assert!(lire_geojson(texte).is_err());
    }

    fn aller_retour(texte: &str) -> (CoucheSig, Value) {
        let couche = lire_geojson(texte).unwrap();
        let ecrit = serde_json::from_str(&ecrire_geojson(&couche).unwrap()).unwrap();
        (couche, ecrit)
    }

    #[test]
    fn aller_retour_identifiants_et_entiers() {
        let (_, ecrit) = aller_retour(
            r#"{"type": "FeatureCollection", "features": [
              {"type": "Feature", "id": "borne-7",
               "geometry": {"type": "Point", "coordinates": [5.0, 47.0]},
               "properties": {"n": 12, "h": 1.5}},
              {"type": "Feature", "id": 42,
               "geometry": {"type": "Point", "coordinates": [5.1, 47.1]}, "properties": {}},
              {"type": "Feature",
               "geometry": {"type": "Point", "coordinates": [5.2, 47.2]}, "properties": {}}
            ]}"#,
        );
        let entites = &ecrit["features"];
        assert_eq!(entites[0]["id"], json!("borne-7"));
        assert_eq!(entites[1]["id"], json!(42));
        assert!(entites[2].get("id").is_none());
        assert_eq!(entites[0]["properties"]["n"].to_string(), "12");
        assert_eq!(entites[0]["properties"]["h"].to_string(), "1.5");
    }

    #[test]
    fn aller_retour_entites_non_affichables_en_lambert93() {
        let (couche, ecrit) = aller_retour(
            r#"{"type": "FeatureCollection", "features": [
              {"type": "Feature", "geometry": null, "properties": {"nom": "sans lieu"}},
              {"type": "Feature",
               "geometry": {"type": "Point", "coordinates": [700000.0, 6600000.0]}, "properties": {}},
              {"type": "Feature", "properties": {},
               "geometry": {"type": "GeometryCollection", "geometries": [
                 {"type": "LineString", "coordinates": [[700000.0, 6600000.0, 250.0], [700010.0, 6600000.0]]}
               ]}}
            ]}"#,
        );
        assert_eq!(couche.objets.len(), 1);
        assert_eq!(couche.nb_ignores, 2);
        let entites = &ecrit["features"];
        assert_eq!(entites.as_array().unwrap().len(), 3);
        assert!(entites[1]["geometry"].is_null());
        assert_eq!(entites[1]["properties"]["nom"], json!("sans lieu"));
        let sommet = &entites[2]["geometry"]["geometries"][0]["coordinates"][0];
        assert!((sommet[0].as_f64().unwrap() - 3.0).abs() < 1e-4);
        assert!((sommet[1].as_f64().unwrap() - 46.5).abs() < 1e-4);
        assert_eq!(sommet[2].as_f64(), Some(250.0));
    }
}
