// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Photos Panoramax (API STAC de l'instance « méta-catalogue ») : fiche d'une photo, photo la plus proche d'un point,
//! tuiles vectorielles du filaire et octets d'une image.
//!
//! Beaucoup de champs peuvent manquer d'une photo à l'autre : l'analyse lit le JSON champ par champ, sans jamais
//! échouer sur un champ absent ou d'un type inattendu. Seuls l'identifiant, la position et l'image SD sont requis.

use std::time::Duration;

use geo::geodesie::LonLat;
use serde_json::Value;

use crate::ClientWeb;
use crate::mvt::{CoucheMvt, decoder_tuile_mvt};

pub const URL_API: &str = "https://api.panoramax.xyz/api";
/// Nombre de photos demandées à la recherche par emprise.
const PHOTOS_PAR_RECHERCHE: usize = 50;
/// Reprises d'une requête après une panne passagère (erreur réseau ou réponse 5xx).
const REPRISES: usize = 2;
const PAUSE_ENTRE_REPRISES: Duration = Duration::from_millis(300);
const METRES_PAR_DEGRE: f64 = 111_320.0;
/// Champ de vision à partir duquel une photo est équirectangulaire (360°).
const CHAMP_PANORAMIQUE_DEG: f64 = 359.0;

/// Projection de l'image d'une photo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Projection {
    /// Photo à 360° : l'image couvre toute la sphère (largeur = 360°, hauteur = 180°).
    Equirectangulaire,
    /// Photo classique ; le champ horizontal, en degrés, peut être inconnu.
    Plane { champ_horizontal: Option<f64> },
}

/// Découpage de l'image HD d'une photo à 360° en tuiles.
#[derive(Clone, Debug, PartialEq)]
pub struct GrilleTuiles {
    /// Gabarit d'adresse, avec `{TileCol}` et `{TileRow}`.
    pub gabarit: String,
    pub largeur_tuile: u32,
    pub hauteur_tuile: u32,
    pub colonnes: u32,
    pub lignes: u32,
}

impl GrilleTuiles {
    pub fn url(&self, colonne: u32, ligne: u32) -> String {
        self.gabarit
            .replace("{TileCol}", &colonne.to_string())
            .replace("{TileRow}", &ligne.to_string())
    }
}

/// Photo voisine dans la séquence.
#[derive(Clone, Debug, PartialEq)]
pub struct Voisine {
    pub id: String,
    pub position: LonLat,
}

/// Fiche d'une photo.
#[derive(Clone, Debug, PartialEq)]
pub struct Photo {
    /// Identifiant entier (UUID).
    pub id: String,
    pub sequence: Option<String>,
    pub position: LonLat,
    /// Cap du centre de l'image, en degrés depuis le nord vers l'est.
    pub cap: Option<f64>,
    /// Date de prise de vue, au format ISO 8601 de l'API.
    pub date: Option<String>,
    pub producteur: Option<String>,
    pub appareil: Option<String>,
    /// Précision horizontale du GPS, en mètres.
    pub precision_horizontale: Option<f64>,
    pub licence: Option<String>,
    pub projection: Projection,
    /// Dimensions de l'image HD (largeur, hauteur), si l'API les donne.
    pub dimensions: Option<(u32, u32)>,
    pub url_sd: String,
    pub url_hd: Option<String>,
    pub grille: Option<GrilleTuiles>,
    pub precedente: Option<Voisine>,
    pub suivante: Option<Voisine>,
}

fn texte(valeur: &Value, chemin: &[&str]) -> Option<String> {
    let mut courant = valeur;
    for cle in chemin {
        courant = courant.get(cle)?;
    }
    courant
        .as_str()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
}

fn nombre(valeur: &Value, chemin: &[&str]) -> Option<f64> {
    let mut courant = valeur;
    for cle in chemin {
        courant = courant.get(cle)?;
    }
    courant.as_f64().filter(|n| n.is_finite())
}

/// Entier strictement positif, lu d'un nombre JSON (entier ou flottant : `720.0`).
fn entier_positif(valeur: &Value, chemin: &[&str]) -> Option<u32> {
    let n = nombre(valeur, chemin)?;
    (n >= 1.0 && n <= f64::from(u32::MAX) && n.fract() == 0.0).then_some(n as u32)
}

fn position(geometrie: &Value) -> Option<LonLat> {
    let coordonnees = geometrie.get("coordinates")?.as_array()?;
    let lon = coordonnees.first()?.as_f64()?;
    let lat = coordonnees.get(1)?.as_f64()?;
    (lon.is_finite() && lat.is_finite()).then_some(LonLat { lon, lat })
}

fn voisine(fiche: &Value, relation: &str) -> Option<Voisine> {
    let lien = fiche
        .get("links")?
        .as_array()?
        .iter()
        .find(|lien| lien.get("rel").and_then(Value::as_str) == Some(relation))?;
    Some(Voisine {
        id: texte(lien, &["id"])?,
        position: position(lien.get("geometry")?)?,
    })
}

fn grille(fiche: &Value) -> Option<GrilleTuiles> {
    let gabarit = texte(fiche, &["asset_templates", "tiles", "href"])?;
    let matrice = fiche
        .get("properties")?
        .get("tiles:tile_matrix_sets")?
        .get("geovisio")?
        .get("tileMatrix")?
        .get(0)?;
    Some(GrilleTuiles {
        gabarit,
        largeur_tuile: entier_positif(matrice, &["tileWidth"])?,
        hauteur_tuile: entier_positif(matrice, &["tileHeight"])?,
        colonnes: entier_positif(matrice, &["matrixWidth"])?,
        lignes: entier_positif(matrice, &["matrixHeight"])?,
    })
}

fn appareil(proprietes: &Value) -> Option<String> {
    let fabricant = texte(
        proprietes,
        &["pers:interior_orientation", "camera_manufacturer"],
    );
    let modele = texte(proprietes, &["pers:interior_orientation", "camera_model"]);
    match (fabricant, modele) {
        (Some(f), Some(m)) if m.to_lowercase().starts_with(&f.to_lowercase()) => Some(m),
        (Some(f), Some(m)) => Some(format!("{f} {m}")),
        (f, m) => f.or(m),
    }
}

fn producteur(fiche: &Value) -> Option<String> {
    texte(fiche, &["properties", "geovisio:producer"]).or_else(|| {
        fiche
            .get("providers")?
            .as_array()?
            .iter()
            .find_map(|fournisseur| texte(fournisseur, &["name"]))
    })
}

/// Dimensions de l'image : celles de la grille de tuiles, sinon celles du capteur.
fn dimensions(proprietes: &Value, grille: Option<&GrilleTuiles>) -> Option<(u32, u32)> {
    if let Some(g) = grille {
        return Some((g.colonnes * g.largeur_tuile, g.lignes * g.hauteur_tuile));
    }
    let capteur = proprietes
        .get("pers:interior_orientation")?
        .get("sensor_array_dimensions")?
        .as_array()?;
    let [largeur, hauteur] = [capteur.first()?, capteur.get(1)?].map(|v| v.as_f64().unwrap_or(0.0));
    (largeur >= 1.0 && hauteur >= 1.0).then_some((largeur as u32, hauteur as u32))
}

/// Analyse la fiche d'une photo (un élément `features` de l'API).
pub fn parser_photo(fiche: &Value) -> Result<Photo, String> {
    let id = texte(fiche, &["id"]).ok_or("photo sans identifiant")?;
    let position = fiche
        .get("geometry")
        .and_then(position)
        .ok_or_else(|| format!("photo {id} sans position"))?;
    let url_sd =
        texte(fiche, &["assets", "sd", "href"]).ok_or_else(|| format!("photo {id} sans image"))?;
    let proprietes = fiche.get("properties").unwrap_or(&Value::Null);
    let grille = grille(fiche);
    let champ = nombre(proprietes, &["pers:interior_orientation", "field_of_view"]);
    let projection = if grille.is_some() || champ.is_some_and(|c| c >= CHAMP_PANORAMIQUE_DEG) {
        Projection::Equirectangulaire
    } else {
        Projection::Plane {
            champ_horizontal: champ.filter(|&c| c > 0.0 && c < 180.0),
        }
    };
    Ok(Photo {
        sequence: texte(fiche, &["collection"]),
        position,
        cap: nombre(proprietes, &["view:azimuth"]),
        date: texte(proprietes, &["datetimetz"]).or_else(|| texte(proprietes, &["datetime"])),
        producteur: producteur(fiche),
        appareil: appareil(proprietes),
        precision_horizontale: nombre(proprietes, &["quality:horizontal_accuracy"]),
        licence: texte(proprietes, &["license"]),
        projection,
        dimensions: dimensions(proprietes, grille.as_ref()),
        url_sd,
        url_hd: texte(fiche, &["assets", "hd", "href"]),
        precedente: voisine(fiche, "prev"),
        suivante: voisine(fiche, "next"),
        grille,
        id,
    })
}

/// Photos d'une réponse `/search`, dans l'ordre ; une fiche inutilisable est ignorée.
pub fn parser_recherche(json: &str) -> Result<Vec<Photo>, String> {
    let valeur: Value =
        serde_json::from_str(json).map_err(|e| format!("réponse Panoramax illisible : {e}"))?;
    let fiches = valeur
        .get("features")
        .and_then(Value::as_array)
        .ok_or("réponse Panoramax sans photos")?;
    Ok(fiches.iter().filter_map(|f| parser_photo(f).ok()).collect())
}

/// Date lisible (`17/12/2026 à 13 h 24`) d'une date ISO 8601 ; la date reçue est rendue telle quelle si elle
/// n'a pas la forme attendue.
pub fn date_lisible(iso: &str) -> String {
    let chiffres = |debut: usize, fin: usize| {
        iso.get(debut..fin)
            .filter(|t| t.bytes().all(|c| c.is_ascii_digit()))
    };
    match (
        chiffres(0, 4),
        chiffres(5, 7),
        chiffres(8, 10),
        chiffres(11, 13),
        chiffres(14, 16),
    ) {
        (Some(annee), Some(mois), Some(jour), Some(heure), Some(minute)) => {
            format!("{jour}/{mois}/{annee} à {heure} h {minute}")
        }
        _ => iso.to_owned(),
    }
}

/// Distance approchée, en mètres, entre deux points proches.
fn distance_m(a: LonLat, b: LonLat) -> f64 {
    let dx = (b.lon - a.lon) * a.lat.to_radians().cos();
    let dy = b.lat - a.lat;
    dx.hypot(dy) * METRES_PAR_DEGRE
}

/// Réponse d'une adresse : `None` pour « pas de contenu » ou « introuvable » (tuile vide). Un serveur trop lent n'est pas
/// relancé : l'attente serait doublée pour rien.
fn obtenir(client: &ClientWeb, url: &str) -> Result<Option<Vec<u8>>, String> {
    let mut derniere_erreur = String::new();
    for essai in 0..=REPRISES {
        if essai > 0 {
            std::thread::sleep(PAUSE_ENTRE_REPRISES);
        }
        match client.http().get(url).send() {
            Ok(reponse) if reponse.status().is_success() && reponse.status().as_u16() != 204 => {
                match reponse.bytes() {
                    Ok(octets) => return Ok(Some(octets.to_vec())),
                    Err(erreur) => derniere_erreur = format!("lecture interrompue : {erreur}"),
                }
            }
            Ok(reponse) if matches!(reponse.status().as_u16(), 204 | 404) => return Ok(None),
            Ok(reponse) if reponse.status().is_server_error() => {
                derniere_erreur = format!("Panoramax a répondu HTTP {}", reponse.status());
            }
            Ok(reponse) => {
                return Err(format!("Panoramax a répondu HTTP {}", reponse.status()));
            }
            Err(erreur) if erreur.is_timeout() => {
                return Err(
                    "Le serveur Panoramax ne répond pas pour le moment : réessayez plus tard."
                        .to_owned(),
                );
            }
            Err(erreur) => derniere_erreur = format!("Panoramax est injoignable : {erreur}"),
        }
    }
    Err(derniere_erreur)
}

fn json(client: &ClientWeb, url: &str) -> Result<String, String> {
    let octets = obtenir(client, url)?.ok_or("Panoramax n'a rien répondu")?;
    String::from_utf8(octets).map_err(|_| "réponse Panoramax illisible".to_owned())
}

/// Photo la plus proche de `position` dans un carré de `rayon_m` mètres de demi-côté ; `None` s'il n'y en a pas.
pub fn photo_la_plus_proche(
    client: &ClientWeb,
    position: LonLat,
    rayon_m: f64,
) -> Result<Option<Photo>, String> {
    let dlat = rayon_m / METRES_PAR_DEGRE;
    let dlon = dlat / position.lat.to_radians().cos().max(0.01);
    let url = format!(
        "{URL_API}/search?bbox={:.7},{:.7},{:.7},{:.7}&limit={PHOTOS_PAR_RECHERCHE}",
        position.lon - dlon,
        position.lat - dlat,
        position.lon + dlon,
        position.lat + dlat,
    );
    let photos = parser_recherche(&json(client, &url)?)?;
    Ok(photos.into_iter().min_by(|a, b| {
        distance_m(position, a.position).total_cmp(&distance_m(position, b.position))
    }))
}

/// Photo d'identifiant `id` (UUID entier) ; erreur si elle n'existe pas.
pub fn photo_par_id(client: &ClientWeb, id: &str) -> Result<Photo, String> {
    if !id.bytes().all(|c| c.is_ascii_hexdigit() || c == b'-') {
        return Err(format!("identifiant de photo invalide : {id}"));
    }
    let url = format!("{URL_API}/search?ids={id}");
    parser_recherche(&json(client, &url)?)?
        .into_iter()
        .next()
        .ok_or_else(|| format!("photo {id} introuvable"))
}

/// Couches « sequences » (lignes) et « pictures » (points) de la tuile vectorielle du filaire ; vide si la tuile
/// n'a rien.
pub fn tuile_filaire(client: &ClientWeb, z: u8, x: u32, y: u32) -> Result<Vec<CoucheMvt>, String> {
    let url = format!("{URL_API}/map/{z}/{x}/{y}.mvt");
    Ok(obtenir(client, &url)?
        .map(|octets| decoder_tuile_mvt(&octets, z, x, y, &["sequences", "pictures"]))
        .unwrap_or_default())
}

/// Octets d'une adresse (image JPEG) ; rien n'est écrit sur disque.
pub fn octets(client: &ClientWeb, url: &str) -> Result<Vec<u8>, String> {
    obtenir(client, url)?.ok_or_else(|| "image introuvable".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Photo à 360° avec tuiles, réduite à ce que lit l'analyse (champs réels, nombres flottants des tuiles).
    const PHOTO_360: &str = r#"{
      "id": "db88d363-469a-4dcf-85f6-7090a1ac9215",
      "collection": "3b1c8eb3-bc89-41c2-a83a-a0f21adb7641",
      "geometry": {"type": "Point", "coordinates": [5.0400045, 47.3199593]},
      "links": [
        {"rel": "self", "href": "https://exemple.test/self"},
        {"rel": "prev", "id": "8da1452d-88e7-4ce1-b5c2-4b975d2a384b",
         "geometry": {"type": "Point", "coordinates": [5.0400467, 47.3199569]}},
        {"rel": "next", "id": "2e578804-9e7b-4798-bc52-38e11fbee105",
         "geometry": {"type": "Point", "coordinates": [5.0399316, 47.3199676]}}
      ],
      "assets": {
        "hd": {"href": "https://exemple.test/hd.jpg"},
        "sd": {"href": "https://exemple.test/sd.jpg"}
      },
      "asset_templates": {"tiles": {"href": "https://exemple.test/tiles/{TileCol}_{TileRow}.jpg"}},
      "providers": [{"name": "PierreNT", "roles": ["producer"]}],
      "properties": {
        "datetimetz": "2023-11-03T16:52:10+01:00",
        "datetime": "2023-11-03T15:52:10+00:00",
        "view:azimuth": 276,
        "license": "CC-BY-SA-4.0",
        "geovisio:producer": "PierreNT",
        "quality:horizontal_accuracy": 4.0,
        "pers:interior_orientation": {"camera_manufacturer": "GoPro", "camera_model": "Max",
          "field_of_view": 360, "sensor_array_dimensions": [5760, 2880]},
        "tiles:tile_matrix_sets": {"geovisio": {"tileMatrix": [
          {"tileWidth": 720.0, "tileHeight": 720.0, "matrixWidth": 8, "matrixHeight": 4}]}}
      }
    }"#;

    const PHOTO_CLASSIQUE: &str = r#"{
      "id": "6637b725-7437-4441-8aa8-7a4bc2b250a9",
      "geometry": {"coordinates": [4.9968699, 47.32703098]},
      "assets": {"sd": {"href": "https://exemple.test/sd.jpg"}, "hd": {"href": "https://exemple.test/hd.jpg"}},
      "properties": {
        "datetime": "2022-05-01T10:30:00+00:00",
        "view:azimuth": 347.5,
        "pers:interior_orientation": {"camera_manufacturer": "samsung", "camera_model": "SM-A202F",
          "field_of_view": 67, "sensor_array_dimensions": [1920, 1080]}
      }
    }"#;

    fn valeur(json: &str) -> Value {
        serde_json::from_str(json).expect("JSON de test valide")
    }

    #[test]
    fn photo_360_avec_tuiles() {
        let photo = parser_photo(&valeur(PHOTO_360)).expect("photo valide");
        assert_eq!(photo.id, "db88d363-469a-4dcf-85f6-7090a1ac9215");
        assert_eq!(photo.projection, Projection::Equirectangulaire);
        assert_eq!(photo.dimensions, Some((5760, 2880)));
        assert_eq!(photo.cap, Some(276.0));
        assert_eq!(photo.date.as_deref(), Some("2023-11-03T16:52:10+01:00"));
        assert_eq!(photo.producteur.as_deref(), Some("PierreNT"));
        assert_eq!(photo.appareil.as_deref(), Some("GoPro Max"));
        assert_eq!(photo.precision_horizontale, Some(4.0));
        assert_eq!(photo.licence.as_deref(), Some("CC-BY-SA-4.0"));
        assert_eq!(photo.url_hd.as_deref(), Some("https://exemple.test/hd.jpg"));
        let grille = photo.grille.expect("grille de tuiles");
        assert_eq!((grille.colonnes, grille.lignes), (8, 4));
        assert_eq!((grille.largeur_tuile, grille.hauteur_tuile), (720, 720));
        assert_eq!(grille.url(3, 2), "https://exemple.test/tiles/3_2.jpg");
        assert_eq!(
            photo.precedente.expect("précédente").id,
            "8da1452d-88e7-4ce1-b5c2-4b975d2a384b"
        );
        let suivante = photo.suivante.expect("suivante");
        assert!((suivante.position.lon - 5.0399316).abs() < 1e-9);
    }

    #[test]
    fn photo_classique_sans_tuiles() {
        let photo = parser_photo(&valeur(PHOTO_CLASSIQUE)).expect("photo valide");
        assert_eq!(
            photo.projection,
            Projection::Plane {
                champ_horizontal: Some(67.0)
            }
        );
        assert!(photo.grille.is_none());
        assert_eq!(photo.dimensions, Some((1920, 1080)));
        assert_eq!(photo.appareil.as_deref(), Some("samsung SM-A202F"));
        assert_eq!(photo.date.as_deref(), Some("2022-05-01T10:30:00+00:00"));
        assert!(photo.precedente.is_none() && photo.suivante.is_none());
        assert!(photo.licence.is_none() && photo.producteur.is_none() && photo.sequence.is_none());
    }

    #[test]
    fn champs_absents_ou_inattendus_ne_font_pas_echouer() {
        let minimale = valeur(
            r#"{"id": "a", "geometry": {"coordinates": [5, 47]}, "assets": {"sd": {"href": "u"}},
                "properties": {"view:azimuth": "nord", "pers:interior_orientation": {"field_of_view": "large",
                "sensor_array_dimensions": [0, "x"]}, "tiles:tile_matrix_sets": {"geovisio": {"tileMatrix": []}}},
                "links": [{"rel": "next"}, {"rel": "prev", "id": "b"}]}"#,
        );
        let photo = parser_photo(&minimale).expect("photo valide");
        assert_eq!(
            photo.projection,
            Projection::Plane {
                champ_horizontal: None
            }
        );
        assert!(photo.cap.is_none() && photo.dimensions.is_none() && photo.grille.is_none());
        assert!(photo.precedente.is_none() && photo.suivante.is_none());
        // Un fabricant seul suffit à nommer l'appareil.
        let fabricant = valeur(
            r#"{"id": "a", "geometry": {"coordinates": [5, 47]}, "assets": {"sd": {"href": "u"}},
                "properties": {"pers:interior_orientation": {"camera_manufacturer": "Insta360"}}}"#,
        );
        assert_eq!(
            parser_photo(&fabricant).unwrap().appareil.as_deref(),
            Some("Insta360")
        );
    }

    #[test]
    fn fiche_inutilisable_refusee_sans_panique() {
        for json in [
            r#"{}"#,
            r#"{"id": "a"}"#,
            r#"{"id": "a", "geometry": {"coordinates": [5]}, "assets": {"sd": {"href": "u"}}}"#,
            r#"{"id": "a", "geometry": {"coordinates": [5, 47]}}"#,
            r#"[1, 2]"#,
            r#""texte""#,
        ] {
            assert!(parser_photo(&valeur(json)).is_err(), "{json}");
        }
    }

    #[test]
    fn recherche_ignore_les_fiches_inutilisables() {
        let json = format!(r#"{{"features": [{PHOTO_360}, {{"id": "x"}}, {PHOTO_CLASSIQUE}]}}"#);
        let photos = parser_recherche(&json).expect("recherche valide");
        assert_eq!(photos.len(), 2);
        assert!(parser_recherche("pas du json").is_err());
        assert!(parser_recherche(r#"{"autre": 1}"#).is_err());
        assert!(parser_recherche(r#"{"features": []}"#).unwrap().is_empty());
    }

    #[test]
    fn grille_a_zero_colonne_ignoree() {
        let fiche = PHOTO_360.replace("\"matrixWidth\": 8", "\"matrixWidth\": 0");
        let photo = parser_photo(&valeur(&fiche)).expect("photo valide");
        assert!(photo.grille.is_none());
        // 360° d'après le champ de vision, même sans grille ; dimensions du capteur.
        assert_eq!(photo.projection, Projection::Equirectangulaire);
        assert_eq!(photo.dimensions, Some((5760, 2880)));
    }

    #[test]
    fn dates_lisibles() {
        assert_eq!(
            date_lisible("2023-11-03T16:52:10+01:00"),
            "03/11/2023 à 16 h 52"
        );
        assert_eq!(date_lisible("hier"), "hier");
        assert_eq!(date_lisible("2023-1x-03T16:52:10"), "2023-1x-03T16:52:10");
        assert_eq!(date_lisible("é"), "é");
    }

    #[test]
    fn distance_a_quelques_metres() {
        let a = LonLat {
            lon: 5.0,
            lat: 47.0,
        };
        let b = LonLat {
            lon: 5.0,
            lat: 47.0001,
        };
        assert!((distance_m(a, b) - 11.132).abs() < 0.01);
    }

    #[test]
    fn identifiant_invalide_refuse_sans_requete() {
        let client = ClientWeb::new(
            crate::Application {
                dossier_cache: "test",
                agent: "test",
            },
            None,
        );
        assert!(photo_par_id(&client, "a&b=c").is_err());
    }

    #[test]
    #[ignore = "réseau : télécharge une tuile du filaire Panoramax"]
    fn tuile_reelle_du_filaire() {
        let client = ClientWeb::new(
            crate::Application {
                dossier_cache: "essai",
                agent: "Visura-essai",
            },
            None,
        );
        // Centre de Dijon, au zoom 15.
        let couches = tuile_filaire(&client, 15, 16816, 11526).expect("tuile");
        let nom = |n: &str| couches.iter().find(|c| c.nom == n);
        let sequences = nom("sequences").expect("couche des séquences");
        assert!(!sequences.entites.is_empty());
        assert!(matches!(
            sequences.entites[0].geometrie,
            crate::mvt::GeometrieMvt::Lignes(_)
        ));
        let photos = nom("pictures").expect("couche des photos");
        assert!(
            photos
                .entites
                .iter()
                .any(|e| e.attributs.contains_key("id"))
        );
    }
}
