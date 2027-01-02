// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Requêteur géographique : recherche de lieux (Géoplateforme), contour de commune
//! et localisation par route + point de repère (PR) + distance dans un département.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::time::Duration;

use geo::Point2;
use geo::geodesie::{LonLat, lambert93_vers_wgs84, wgs84_vers_lambert93};
use serde::Deserialize;

use crate::cache::{AGE_MAXIMAL_CACHE, ecrire_si_place, lire_si_frais};
use crate::reponse;
use crate::{ClientWeb, URL_WFS, encoder_pour_adresse};

const URL_COMPLETION: &str = "https://data.geopf.fr/geocodage/completion";
const COUCHE_COMMUNE: &str = "ADMINEXPRESS-COG-CARTO.LATEST:commune";
const COUCHE_SECTIONS_PR: &str = "BDTOPO_V3:section_de_points_de_repere";
const COUCHE_PR: &str = "BDTOPO_V3:point_de_repere";
const SECTIONS_PAR_PAGE: usize = 5000;
/// Bien plus que les sections d'un département : au-delà, le service ignore le rang demandé.
const PAGES_DE_SECTIONS_MAX: usize = 20;

/// Suggestion retournée par l'autocomplétion de la Géoplateforme.
#[derive(Clone, Debug, PartialEq)]
pub struct SuggestionLieu {
    pub libelle: String,
    pub nature: Option<String>,
    pub position: LonLat,
    pub est_commune: bool,
    pub zoom_conseille: f64,
}

#[derive(Deserialize)]
struct ReponseCompletion {
    #[serde(default)]
    results: Vec<EntreeCompletion>,
}

#[derive(Deserialize)]
struct EntreeCompletion {
    fulltext: Option<String>,
    kind: Option<String>,
    country: Option<String>,
    #[serde(rename = "poiType", default)]
    poi_type: Vec<String>,
    x: Option<f64>,
    y: Option<f64>,
}

/// Parse la réponse JSON de `data.geopf.fr/geocodage/completion`.
fn parser_suggestions_lieux(json: &str) -> Result<Vec<SuggestionLieu>, String> {
    let rep: ReponseCompletion =
        serde_json::from_str(json).map_err(|e| format!("réponse géocodage illisible : {e}"))?;
    let mut sorties = Vec::new();
    for r in rep.results {
        let (Some(lon), Some(lat), Some(libelle)) = (r.x, r.y, r.fulltext) else {
            continue;
        };
        if !lon.is_finite() || !lat.is_finite() || libelle.trim().is_empty() {
            continue;
        }
        let kind = r.kind.as_deref().unwrap_or("");
        let country = r.country.as_deref().unwrap_or("");
        let est_commune = kind == "municipality" || r.poi_type.iter().any(|p| p == "commune");
        let zoom_conseille = match kind {
            "municipality" => 13.0,
            "street" => 16.0,
            "housenumber" => 18.0,
            _ if country == "PositionOfInterest" => 15.0,
            _ => 16.0,
        };
        let nature = if country == "PositionOfInterest" && !kind.is_empty() {
            Some(kind.to_owned())
        } else {
            None
        };
        sorties.push(SuggestionLieu {
            libelle,
            nature,
            position: LonLat { lon, lat },
            est_commune,
            zoom_conseille,
        });
    }
    Ok(sorties)
}

fn construire_url_requete(base: &str, params: &[(&str, &str)]) -> String {
    let mut url = String::from(base);
    for (i, (k, v)) in params.iter().enumerate() {
        url.push(if i == 0 { '?' } else { '&' });
        url.push_str(&encoder_pour_adresse(k));
        url.push('=');
        url.push_str(&encoder_pour_adresse(v));
    }
    url
}

/// Interroge le service d'autocomplétion de la Géoplateforme sur un département.
pub fn rechercher_lieux(
    client: &ClientWeb,
    texte: &str,
    code_departement: &str,
) -> Result<Vec<SuggestionLieu>, String> {
    let url = construire_url_requete(
        URL_COMPLETION,
        &[
            ("text", texte),
            ("type", "StreetAddress,PositionOfInterest"),
            ("terr", code_departement),
            ("maximumResponses", "8"),
        ],
    );
    let rep = client
        .http()
        .get(&url)
        .send()
        .map_err(|e| format!("recherche de lieu impossible : {e}"))?;
    if !rep.status().is_success() {
        return Err(format!("service géocodage : HTTP {}", rep.status()));
    }
    let json = reponse::texte(rep).map_err(|e| format!("réponse géocodage illisible : {e}"))?;
    parser_suggestions_lieux(&json)
}

#[derive(Deserialize)]
struct CollectionGeoJson {
    #[serde(default)]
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

/// Anneau d'au moins trois sommets, sans répéter le premier à la fin.
pub(crate) fn extraire_anneau(valeur: &serde_json::Value) -> Option<Vec<LonLat>> {
    let mut points = extraire_ligne(valeur)?;
    if points.first() == points.last() {
        points.pop();
    }
    (points.len() >= 3).then_some(points)
}

fn extraire_anneaux_exterieurs(geom: &GeometrieGeoJson) -> Vec<Vec<LonLat>> {
    let mut anneaux = Vec::new();
    match geom.type_geom.as_str() {
        "Polygon" => {
            if let Some(exterieur) = geom
                .coordinates
                .as_array()
                .and_then(|poly| poly.first())
                .and_then(extraire_anneau)
            {
                anneaux.push(exterieur);
            }
        }
        "MultiPolygon" => {
            if let Some(polys) = geom.coordinates.as_array() {
                for poly in polys {
                    if let Some(exterieur) = poly
                        .as_array()
                        .and_then(|p| p.first())
                        .and_then(extraire_anneau)
                    {
                        anneaux.push(exterieur);
                    }
                }
            }
        }
        _ => {}
    }
    anneaux
}

/// Ligne d'au moins deux sommets, sans sommet répété à la suite : la direction d'un côté se lit entre deux sommets.
pub(crate) fn extraire_ligne(valeur: &serde_json::Value) -> Option<Vec<LonLat>> {
    let tableau = valeur.as_array()?;
    let mut points = Vec::with_capacity(tableau.len());
    for coord in tableau {
        let c = coord.as_array()?;
        if c.len() < 2 {
            return None;
        }
        let lon = c[0].as_f64()?;
        let lat = c[1].as_f64()?;
        if !lon.is_finite() || !lat.is_finite() {
            return None;
        }
        points.push(LonLat { lon, lat });
    }
    points.dedup();
    (points.len() >= 2).then_some(points)
}

fn extraire_polyligne(geom: &GeometrieGeoJson) -> Option<Vec<LonLat>> {
    match geom.type_geom.as_str() {
        "LineString" => extraire_ligne(&geom.coordinates),
        "MultiLineString" => {
            let parties = geom.coordinates.as_array()?;
            let mut fusion = Vec::new();
            for partie in parties {
                if let Some(pts) = extraire_ligne(partie) {
                    fusion.extend(pts);
                }
            }
            (fusion.len() >= 2).then_some(fusion)
        }
        _ => None,
    }
}

pub(crate) fn requete_wfs_geojson(
    client: &ClientWeb,
    couche: &str,
    filtre: &str,
    proprietes: Option<&str>,
    count: usize,
    start_index: Option<usize>,
) -> Result<String, String> {
    let count_s = count.to_string();
    let mut params = vec![
        ("SERVICE", "WFS".to_owned()),
        ("VERSION", "2.0.0".to_owned()),
        ("REQUEST", "GetFeature".to_owned()),
        ("TYPENAMES", couche.to_owned()),
        ("OUTPUTFORMAT", "application/json".to_owned()),
        ("SRSNAME", "EPSG:4326".to_owned()),
        ("COUNT", count_s),
        ("CQL_FILTER", filtre.to_owned()),
    ];
    if let Some(props) = proprietes {
        params.push(("PROPERTYNAME", props.to_owned()));
    }
    if let Some(start) = start_index {
        params.push(("STARTINDEX", start.to_string()));
    }
    let paires: Vec<(&str, &str)> = params.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let url = construire_url_requete(URL_WFS, &paires);
    const ESSAIS_MAX: usize = 3;
    const ECART_WFS: Duration = Duration::from_millis(120);
    let mut derniere_erreur = String::new();
    for essai in 1..=ESSAIS_MAX {
        client.cadencer_wfs(ECART_WFS);
        match client.http().get(&url).send() {
            Ok(rep) if rep.status().is_success() => {
                return reponse::texte(rep).map_err(|e| format!("réponse WFS illisible : {e}"));
            }
            Ok(rep) if rep.status().as_u16() == 429 => {
                let delai = crate::attente_apres_429(&rep);
                client.repousser_wfs(delai);
                derniere_erreur = "service WFS saturé (HTTP 429)".to_owned();
                if essai < ESSAIS_MAX {
                    std::thread::sleep(delai);
                }
            }
            Ok(rep) if rep.status().is_server_error() => {
                derniere_erreur = format!("service WFS : HTTP {}", rep.status());
                if essai < ESSAIS_MAX {
                    std::thread::sleep(Duration::from_millis(300 * essai as u64));
                }
            }
            Ok(rep) => {
                return Err(format!("service WFS : HTTP {}", rep.status()));
            }
            Err(e) => {
                derniere_erreur = format!("requête WFS impossible : {e}");
                if essai < ESSAIS_MAX {
                    std::thread::sleep(Duration::from_millis(300 * essai as u64));
                }
            }
        }
    }
    Err(derniere_erreur)
}

/// Récupère le contour simplifié de la commune contenant `position`.
pub fn contour_commune(
    client: &ClientWeb,
    position: LonLat,
) -> Result<Option<Vec<Vec<LonLat>>>, String> {
    let filtre = format!(
        "INTERSECTS(geometrie,POINT({} {}))",
        position.lat, position.lon
    );
    let json = requete_wfs_geojson(
        client,
        COUCHE_COMMUNE,
        &filtre,
        Some("nom_officiel,code_insee,geometrie"),
        1,
        None,
    )?;
    let collection: CollectionGeoJson =
        serde_json::from_str(&json).map_err(|e| format!("contour commune illisible : {e}"))?;
    let Some(feat) = collection.features.into_iter().next() else {
        return Ok(None);
    };
    let Some(geom) = feat.geometry else {
        return Ok(None);
    };
    let anneaux = extraire_anneaux_exterieurs(&geom);
    Ok((!anneaux.is_empty()).then_some(anneaux))
}

pub(crate) fn echapper_cql(texte: &str) -> String {
    texte.replace('\'', "''")
}

/// Normalise un numéro de route (`"974"` -> `"D974"`, `"rd 905"` -> `"D905"`, `"a38"` -> `"A38"`).
pub fn normaliser_route(saisie: &str) -> String {
    let mut t: String = saisie
        .trim()
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if let Some(reste) = t.strip_prefix("RD") {
        t = format!("D{reste}");
    }
    if t.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        format!("D{t}")
    } else {
        t
    }
}

/// Vrai si `normaliser_route(saisie) == normalisee`, sans allouer de `String`.
pub fn correspond_a_route_normalisee(saisie: &str, normalisee: &str) -> bool {
    let mut chars = saisie
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| c.to_ascii_uppercase());
    let c0 = chars.next();
    let c1 = chars.next();
    let mut cible = normalisee.chars();
    match (c0, c1) {
        (Some('R'), Some('D')) => cible.next() == Some('D') && chars.eq(cible),
        (Some(a), b) if a.is_ascii_digit() => {
            cible.next() == Some('D')
                && cible.next() == Some(a)
                && b.into_iter().chain(chars).eq(cible)
        }
        (a, b) => a.into_iter().chain(b).chain(chars).eq(cible),
    }
}

fn cle_tri_route(numero: &str) -> (&str, u64, &str) {
    let octets = numero.as_bytes();
    let i = octets
        .iter()
        .position(|b| !b.is_ascii_alphabetic())
        .unwrap_or(octets.len());
    let j = i + octets[i..]
        .iter()
        .position(|b| !b.is_ascii_digit())
        .unwrap_or(octets.len() - i);
    let prefixe = &numero[..i];
    let nombre = numero[i..j].parse::<u64>().unwrap_or(0);
    let suffixe = &numero[j..];
    (prefixe, nombre, suffixe)
}

/// Compare deux numéros de route en ordre naturel (`D9 < D9A < D90 < D111L < D974`).
fn comparer_routes(a: &str, b: &str) -> Ordering {
    let (pa, na, sa) = cle_tri_route(a);
    let (pb, nb, sb) = cle_tri_route(b);
    pa.cmp(pb)
        .then_with(|| na.cmp(&nb))
        .then_with(|| sa.cmp(sb))
}

/// Numéros de route des sections de PR, lues page par page ; `lire_page` reçoit le rang de la première section.
fn numeros_par_pages(
    mut lire_page: impl FnMut(usize) -> Result<String, String>,
) -> Result<HashSet<String>, String> {
    let mut trouvees = HashSet::new();
    for page in 0..PAGES_DE_SECTIONS_MAX {
        let json = lire_page(page * SECTIONS_PAR_PAGE)?;
        let collection: CollectionGeoJson =
            serde_json::from_str(&json).map_err(|e| format!("sections PR illisibles : {e}"))?;
        let nombre = collection.features.len();
        let numeros = collection.features.iter().filter_map(|section| {
            let numero = section.properties.as_ref()?.get("numero_de_route")?;
            Some(numero.as_str()?.trim()).filter(|numero| !numero.is_empty())
        });
        trouvees.extend(numeros.map(str::to_owned));
        if nombre < SECTIONS_PAR_PAGE {
            return Ok(trouvees);
        }
    }
    Err("sections PR : le service de l'IGN renvoie des pages sans fin".to_owned())
}

/// Liste triée des numéros de routes repérées par PR dans un département.
pub fn routes_du_departement(
    client: &ClientWeb,
    code_departement: &str,
) -> Result<Vec<String>, String> {
    let cle = format!("routes_{code_departement}");
    if let Some(racine) = client.cache()
        && let Some(json) = lire_si_frais(racine, "requeteur", &cle, AGE_MAXIMAL_CACHE)
        && let Ok(liste) = serde_json::from_str::<Vec<String>>(&json)
        && !liste.is_empty()
    {
        return Ok(liste);
    }

    let filtre = format!("code_insee_du_departement='{code_departement}'");
    let trouvees = numeros_par_pages(|debut| {
        requete_wfs_geojson(
            client,
            COUCHE_SECTIONS_PR,
            &filtre,
            Some("numero_de_route"),
            SECTIONS_PAR_PAGE,
            (debut > 0).then_some(debut),
        )
    })?;

    let mut liste: Vec<String> = trouvees.into_iter().collect();
    liste.sort_by(|a, b| comparer_routes(a, b));
    if let Some(racine) = client.cache()
        && let Ok(serialise) = serde_json::to_string(&liste)
    {
        ecrire_si_place(racine, "requeteur", &cle, &serialise);
    }
    Ok(liste)
}

/// Point de repère (PR) d'une route.
#[derive(Clone, Debug, PartialEq)]
pub struct PrRoute {
    pub numero: u32,
    pub abscisse: Option<f64>,
    pub section: Option<String>,
    pub position: LonLat,
}

fn priorite_cote(cote: Option<&str>) -> u8 {
    match cote.map(str::trim) {
        Some("D") => 0,
        Some("U") => 1,
        Some("G") => 2,
        _ => 3,
    }
}

fn numero_pr(valeur: &serde_json::Value) -> Option<u32> {
    match valeur {
        serde_json::Value::Number(n) => n.as_u64().and_then(|v| u32::try_from(v).ok()),
        serde_json::Value::String(s) => s.trim().parse::<u32>().ok(),
        _ => None,
    }
}

/// Parse une collection GeoJSON de `BDTOPO_V3:point_de_repere` en privilégiant le côté droit (`D`).
pub(crate) fn parser_prs_route(json: &str) -> Result<Vec<PrRoute>, String> {
    let collection: CollectionGeoJson =
        serde_json::from_str(json).map_err(|e| format!("PR BD TOPO illisibles : {e}"))?;
    let mut meilleurs: HashMap<u32, (u8, PrRoute)> = HashMap::new();
    for feat in collection.features {
        let Some(geom) = feat.geometry else {
            continue;
        };
        if geom.type_geom != "Point" {
            continue;
        }
        let Some(coords) = geom.coordinates.as_array() else {
            continue;
        };
        let (Some(lon), Some(lat)) = (
            coords.first().and_then(|v| v.as_f64()),
            coords.get(1).and_then(|v| v.as_f64()),
        ) else {
            continue;
        };
        if !lon.is_finite() || !lat.is_finite() {
            continue;
        }
        let Some(props) = feat.properties else {
            continue;
        };
        let Some(numero) = props.get("numero").and_then(numero_pr) else {
            continue;
        };
        let abscisse = props.get("abscisse").and_then(|v| v.as_f64());
        let section = props
            .get("identifiant_de_section")
            .and_then(|v| v.as_str())
            .map(str::to_owned);
        let cote = priorite_cote(props.get("cote").and_then(|v| v.as_str()));
        let pr = PrRoute {
            numero,
            abscisse,
            section,
            position: LonLat { lon, lat },
        };
        let remplacer = meilleurs
            .get(&numero)
            .is_none_or(|(ancien_cote, _)| cote < *ancien_cote);
        if remplacer {
            meilleurs.insert(numero, (cote, pr));
        }
    }
    let mut prs: Vec<PrRoute> = meilleurs.into_values().map(|(_, pr)| pr).collect();
    prs.sort_by_key(|pr| pr.numero);
    Ok(prs)
}

/// Clé de cache des PR d'une route. La route est saisie par l'utilisateur : encodée, elle ne sort pas du dossier du cache.
fn cle_des_prs(code_departement: &str, route: &str) -> String {
    format!("prs_{code_departement}_{}", encoder_pour_adresse(route))
}

/// Liste des PR numérotés d'une route dans un département, triés par numéro.
pub fn prs_de_route(
    client: &ClientWeb,
    code_departement: &str,
    route: &str,
) -> Result<Vec<PrRoute>, String> {
    let cle = cle_des_prs(code_departement, route);
    if let Some(racine) = client.cache()
        && let Some(json) = lire_si_frais(racine, "requeteur", &cle, AGE_MAXIMAL_CACHE)
        && let Ok(prs) = parser_prs_route(&json)
    {
        return Ok(prs);
    }

    let filtre = format!(
        "route='{}' AND code_insee_du_departement='{code_departement}'",
        echapper_cql(route)
    );
    let json = requete_wfs_geojson(client, COUCHE_PR, &filtre, None, 5000, None)?;
    let prs = parser_prs_route(&json)?;
    if let Some(racine) = client.cache() {
        ecrire_si_place(racine, "requeteur", &cle, &json);
    }
    Ok(prs)
}

pub(crate) fn distance_l93(a: Point2, b: Point2) -> f64 {
    (b.x - a.x).hypot(b.y - a.y)
}

pub(crate) fn abscisse_projetee_l93(ligne: &[Point2], cible: Point2) -> (f64, f64) {
    let mut cumulee = 0.0;
    let mut meilleure_dist2 = f64::INFINITY;
    let mut meilleure_s = 0.0;
    for seg in ligne.windows(2) {
        let a = seg[0];
        let b = seg[1];
        let dx = b.x - a.x;
        let dy = b.y - a.y;
        let len2 = dx * dx + dy * dy;
        let len = len2.sqrt();
        let t = if len2 > 1e-12 {
            (((cible.x - a.x) * dx + (cible.y - a.y) * dy) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let px = a.x + t * dx;
        let py = a.y + t * dy;
        let d2 = (cible.x - px) * (cible.x - px) + (cible.y - py) * (cible.y - py);
        if d2 < meilleure_dist2 {
            meilleure_dist2 = d2;
            meilleure_s = cumulee + t * len;
        }
        cumulee += len;
    }
    (meilleure_s, cumulee)
}

pub(crate) fn point_a_abscisse_l93(ligne: &[Point2], s_cible: f64) -> Point2 {
    let mut cumulee = 0.0;
    for seg in ligne.windows(2) {
        let len = distance_l93(seg[0], seg[1]);
        if len > 1e-9 && cumulee + len >= s_cible {
            let t = ((s_cible - cumulee) / len).clamp(0.0, 1.0);
            return Point2 {
                x: seg[0].x + t * (seg[1].x - seg[0].x),
                y: seg[0].y + t * (seg[1].y - seg[0].y),
            };
        }
        cumulee += len;
    }
    *ligne.last().expect("ligne non vide")
}

/// Cap (degrés depuis le nord, dans [0 ; 360[) de la tangente de `ligne` à l'abscisse curviligne `s`,
/// pris dans le sens du tracé, ou dans le sens inverse si `inverse`. `None` si la ligne est dégénérée.
pub(crate) fn cap_a_abscisse_l93(ligne: &[Point2], s: f64, inverse: bool) -> Option<f64> {
    let mut cumulee = 0.0;
    let mut segment_retenu = None;
    for seg in ligne.windows(2) {
        let len = distance_l93(seg[0], seg[1]);
        if len > 1e-9 {
            segment_retenu = Some((seg[0], seg[1]));
            if cumulee + len >= s {
                break;
            }
        }
        cumulee += len;
    }
    let (a, b) = segment_retenu?;
    let (dx, dy) = if inverse {
        (a.x - b.x, a.y - b.y)
    } else {
        (b.x - a.x, b.y - a.y)
    };
    Some(dx.atan2(dy).to_degrees().rem_euclid(360.0))
}

/// Point à `decalage_m` mètres du PR le long de `ligne` (dans le sens des PR croissants), avec le cap
/// de la route en ce point orienté vers les PR croissants.
fn point_et_cap_sur_ligne(
    ligne: &[LonLat],
    pr_pos: LonLat,
    sens_pr_croissants_inverse: bool,
    decalage_m: f64,
) -> (LonLat, Option<f64>) {
    if ligne.len() < 2 {
        return (pr_pos, None);
    }
    let ligne_l93: Vec<Point2> = ligne.iter().copied().map(wgs84_vers_lambert93).collect();
    let pr_l93 = wgs84_vers_lambert93(pr_pos);
    let (s_pr, longueur) = abscisse_projetee_l93(&ligne_l93, pr_l93);
    let delta = if sens_pr_croissants_inverse {
        -decalage_m
    } else {
        decalage_m
    };
    let s_cible = (s_pr + delta).clamp(0.0, longueur);
    let position = lambert93_vers_wgs84(point_a_abscisse_l93(&ligne_l93, s_cible));
    let cap = cap_a_abscisse_l93(&ligne_l93, s_cible, sens_pr_croissants_inverse);
    (position, cap)
}

/// Calcule le point à `decalage_m` mètres du PR le long de `ligne` (dans le sens des PR croissants).
#[cfg(test)]
fn point_avec_decalage_sur_ligne(
    ligne: &[LonLat],
    pr_pos: LonLat,
    sens_pr_croissants_inverse: bool,
    decalage_m: f64,
) -> LonLat {
    point_et_cap_sur_ligne(ligne, pr_pos, sens_pr_croissants_inverse, decalage_m).0
}

/// Tracé de la section d'un PR, et `true` si ce tracé est orienté vers les PR décroissants.
///
/// Le tracé de la section n'a pas d'orientation garantie : on la déduit de l'ordre des PR de la
/// section projetés sur le tracé (abscisse du PR croissante = abscisse curviligne croissante ou non).
/// `None` si la section est inconnue ou sans tracé.
fn tracer_section(client: &ClientWeb, pr: &PrRoute) -> Result<Option<(Vec<LonLat>, bool)>, String> {
    let Some(section_id) = pr.section.as_deref() else {
        return Ok(None);
    };

    let filtre_sec = format!("identifiant_de_section='{}'", echapper_cql(section_id));
    let json_sec = requete_wfs_geojson(client, COUCHE_SECTIONS_PR, &filtre_sec, None, 1, None)?;
    let col_sec: CollectionGeoJson =
        serde_json::from_str(&json_sec).map_err(|e| format!("section PR illisible : {e}"))?;
    let Some(ligne) = col_sec
        .features
        .into_iter()
        .next()
        .and_then(|f| f.geometry)
        .and_then(|g| extraire_polyligne(&g))
    else {
        return Ok(None);
    };

    let json_prs = requete_wfs_geojson(client, COUCHE_PR, &filtre_sec, None, 500, None)?;
    let prs_sec = parser_prs_route(&json_prs).unwrap_or_default();
    let ligne_l93: Vec<Point2> = ligne.iter().copied().map(wgs84_vers_lambert93).collect();
    let mut avec_s: Vec<(f64, f64)> = prs_sec
        .into_iter()
        .filter_map(|p| {
            let abs = p.abscisse?;
            let (s, _) = abscisse_projetee_l93(&ligne_l93, wgs84_vers_lambert93(p.position));
            Some((abs, s))
        })
        .collect();
    avec_s.sort_by(|a, b| a.0.total_cmp(&b.0));
    let inverse = avec_s.len() >= 2 && avec_s.last().expect("len >= 2").1 < avec_s[0].1;
    Ok(Some((ligne, inverse)))
}

/// Localise le point à `decalage_m` mètres après (ou avant si négatif) le PR le long de sa section.
pub fn localiser_pr(client: &ClientWeb, pr: &PrRoute, decalage_m: f64) -> Result<LonLat, String> {
    if decalage_m.abs() < 0.5 {
        return Ok(pr.position);
    }
    Ok(match tracer_section(client, pr)? {
        Some((ligne, inverse)) => {
            point_et_cap_sur_ligne(&ligne, pr.position, inverse, decalage_m).0
        }
        None => pr.position,
    })
}

/// Point localisé par route, PR et distance, avec le sens de la route.
#[derive(Clone, Debug, PartialEq)]
pub struct PointPr {
    pub position: LonLat,
    /// Cap de la route au point (degrés depuis le nord), orienté vers les PR croissants ;
    /// `None` si on ne peut pas le déterminer.
    pub cap_pr_croissants_deg: Option<f64>,
}

/// Comme `localiser_pr` (même position), avec le cap de la route au point vers les PR croissants. À distance nulle, la
/// position du PR est déjà connue : une panne du WFS ne fait alors perdre que le cap.
pub fn localiser_pr_oriente(
    client: &ClientWeb,
    pr: &PrRoute,
    decalage_m: f64,
) -> Result<PointPr, String> {
    point_pr(pr, decalage_m, tracer_section(client, pr))
}

/// Point du PR à `decalage_m` mètres, d'après la section tracée (ou l'échec de son tracé).
fn point_pr(
    pr: &PrRoute,
    decalage_m: f64,
    section: Result<Option<(Vec<LonLat>, bool)>, String>,
) -> Result<PointPr, String> {
    let decalage = if decalage_m.abs() < 0.5 {
        0.0
    } else {
        decalage_m
    };
    let section = match section {
        Ok(section) => section,
        Err(_) if decalage == 0.0 => None,
        Err(erreur) => return Err(erreur),
    };
    Ok(match section {
        Some((ligne, inverse)) => {
            let (position, cap) = point_et_cap_sur_ligne(&ligne, pr.position, inverse, decalage);
            PointPr {
                position: if decalage == 0.0 {
                    pr.position
                } else {
                    position
                },
                cap_pr_croissants_deg: cap,
            }
        }
        None => PointPr {
            position: pr.position,
            cap_pr_croissants_deg: None,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn les_sections_se_lisent_page_par_page_sans_boucler() {
        let page = |numero: &str, nombre: usize| {
            let section = format!(r#"{{"properties":{{"numero_de_route":"{numero}"}}}}"#);
            format!(r#"{{"features":[{}]}}"#, vec![section; nombre].join(","))
        };
        let trouvees = numeros_par_pages(|debut| {
            Ok(match debut {
                0 => page("D1", SECTIONS_PAR_PAGE),
                _ => page("D2", 3),
            })
        });
        assert_eq!(
            trouvees,
            Ok(HashSet::from(["D1".to_owned(), "D2".to_owned()]))
        );
        assert!(numeros_par_pages(|_| Ok(page("D1", SECTIONS_PAR_PAGE))).is_err());
    }

    #[test]
    fn une_ligne_perd_ses_sommets_repetes_a_la_suite() {
        let lire = |json: &str| extraire_ligne(&serde_json::from_str(json).unwrap());
        let point = |lon, lat| LonLat { lon, lat };
        assert_eq!(
            lire("[[5, 47], [5, 47], [5, 48], [5, 47]]"),
            Some(vec![point(5.0, 47.0), point(5.0, 48.0), point(5.0, 47.0)])
        );
        assert_eq!(lire("[[5, 47], [5, 47]]"), None);
    }

    #[test]
    fn la_cle_des_prs_est_un_nom_de_fichier() {
        assert_eq!(cle_des_prs("21", "D974"), "prs_21_D974");
        let cle = cle_des_prs("21", r"/../D9\7:4*?");
        assert!(!cle.contains(['/', '\\', ':', '*', '?']), "{cle}");
    }

    fn pr_d_essai() -> PrRoute {
        PrRoute {
            numero: 12,
            abscisse: Some(0.0),
            section: Some("S1".to_owned()),
            position: LonLat {
                lon: 5.04,
                lat: 47.32,
            },
        }
    }

    #[test]
    fn une_panne_du_wfs_a_distance_nulle_garde_la_position_sans_le_cap() {
        let pr = pr_d_essai();
        let point = point_pr(&pr, 0.0, Err("panne".to_owned())).expect("la position est connue");
        assert_eq!(point.position, pr.position);
        assert_eq!(point.cap_pr_croissants_deg, None);
        // Un décalage de moins de 0,5 m vaut une distance nulle.
        assert!(point_pr(&pr, 0.3, Err("panne".to_owned())).is_ok());
    }

    #[test]
    fn une_panne_du_wfs_avec_distance_fait_echouer_la_localisation() {
        let pr = pr_d_essai();
        assert!(point_pr(&pr, 50.0, Err("panne".to_owned())).is_err());
    }

    #[test]
    fn normalisation_et_tri_routes() {
        assert_eq!(normaliser_route("974"), "D974");
        assert_eq!(normaliser_route(" rd 905 "), "D905");
        assert_eq!(normaliser_route("a38"), "A38");

        let mut routes = vec![
            "D974".to_owned(),
            "D90".to_owned(),
            "D9A".to_owned(),
            "D9".to_owned(),
            "D111L".to_owned(),
            "A38".to_owned(),
        ];
        routes.sort_by(|a, b| comparer_routes(a, b));
        assert_eq!(routes, vec!["A38", "D9", "D9A", "D90", "D111L", "D974"]);
    }

    #[test]
    fn correspond_a_route_normalisee_sans_allocation() {
        for saisie in [
            "974", "rd 905", "r d 905", "a38", "D974", "   ", "R", "rd", "r12", "N 6",
        ] {
            let norm = normaliser_route(saisie);
            assert!(
                correspond_a_route_normalisee(saisie, &norm),
                "{saisie:?} devrait correspondre à {norm:?}"
            );
            assert!(
                !correspond_a_route_normalisee(saisie, "D999"),
                "{saisie:?} ne devrait pas correspondre à D999"
            );
        }
    }

    #[test]
    fn parse_suggestions_completion() {
        let json = r#"{
            "results": [
                {
                    "fulltext": "Dijon, 21000",
                    "kind": "municipality",
                    "country": "StreetAddress",
                    "x": 5.041,
                    "y": 47.322
                },
                {
                    "fulltext": "Montbard",
                    "kind": "commune",
                    "country": "PositionOfInterest",
                    "poiType": ["commune"],
                    "x": 4.337,
                    "y": 47.623
                },
                {
                    "fulltext": "Rue de la Liberté, Dijon",
                    "kind": "street",
                    "country": "StreetAddress",
                    "x": 5.039,
                    "y": 47.321
                }
            ]
        }"#;
        let suggestions = parser_suggestions_lieux(json).expect("JSON valide");
        assert_eq!(suggestions.len(), 3);
        assert!(suggestions[0].est_commune);
        assert_eq!(suggestions[0].zoom_conseille, 13.0);
        assert!(suggestions[1].est_commune);
        assert_eq!(suggestions[1].zoom_conseille, 15.0);
        assert!(!suggestions[2].est_commune);
        assert_eq!(suggestions[2].zoom_conseille, 16.0);
    }

    #[test]
    fn parse_prs_priorite_cote_droit() {
        let json = r#"{
            "type": "FeatureCollection",
            "features": [
                {
                    "type": "Feature",
                    "geometry": { "type": "Point", "coordinates": [5.01, 47.31] },
                    "properties": { "numero": "12", "cote": "G", "abscisse": 12000.0, "identifiant_de_section": "S1" }
                },
                {
                    "type": "Feature",
                    "geometry": { "type": "Point", "coordinates": [5.02, 47.32] },
                    "properties": { "numero": "12", "cote": "D", "abscisse": 12000.0, "identifiant_de_section": "S1" }
                },
                {
                    "type": "Feature",
                    "geometry": { "type": "Point", "coordinates": [5.00, 47.30] },
                    "properties": { "numero": "5", "cote": "U", "abscisse": 5000.0, "identifiant_de_section": "S1" }
                }
            ]
        }"#;
        let prs = parser_prs_route(json).expect("JSON valide");
        assert_eq!(prs.len(), 2);
        assert_eq!(prs[0].numero, 5);
        assert_eq!(prs[1].numero, 12);
        assert_eq!(prs[1].position.lon, 5.02);
    }

    #[test]
    fn decalage_sur_polyligne_direct_et_inverse() {
        let p0 = lambert93_vers_wgs84(Point2 {
            x: 850_000.0,
            y: 6_690_000.0,
        });
        let p1 = lambert93_vers_wgs84(Point2 {
            x: 851_000.0,
            y: 6_690_000.0,
        });
        let pr = lambert93_vers_wgs84(Point2 {
            x: 850_400.0,
            y: 6_690_000.0,
        });

        let avant = point_avec_decalage_sur_ligne(&[p0, p1], pr, false, 200.0);
        let avant_l93 = wgs84_vers_lambert93(avant);
        assert!((avant_l93.x - 850_600.0).abs() < 1e-2);

        let inverse = point_avec_decalage_sur_ligne(&[p0, p1], pr, true, 200.0);
        let inverse_l93 = wgs84_vers_lambert93(inverse);
        assert!((inverse_l93.x - 850_200.0).abs() < 1e-2);
    }

    #[test]
    fn cap_au_point_et_orientation_inversee() {
        // Tracé orienté vers l'est puis vers le nord (coude à x = 850 500).
        let l93 = |x: f64, y: f64| lambert93_vers_wgs84(Point2 { x, y });
        let ligne = [
            l93(850_000.0, 6_690_000.0),
            l93(850_500.0, 6_690_000.0),
            l93(850_500.0, 6_690_500.0),
        ];
        let pr = ligne[0];
        let (_, cap) = point_et_cap_sur_ligne(&ligne, pr, false, 200.0);
        assert!((cap.unwrap() - 90.0).abs() < 1e-6);
        let (_, cap) = point_et_cap_sur_ligne(&ligne, pr, false, 700.0);
        assert!(cap.unwrap().abs() < 1e-6);
        // PR croissants dans le sens inverse du tracé : PR au bout, on remonte vers l'ouest.
        let pr_fin = ligne[1];
        let (_, cap) = point_et_cap_sur_ligne(&ligne, pr_fin, true, 200.0);
        assert!((cap.unwrap() - 270.0).abs() < 1e-6);
        // Tracé dégénéré : pas de cap.
        assert_eq!(point_et_cap_sur_ligne(&ligne[..1], pr, false, 10.0).1, None);
    }
}
