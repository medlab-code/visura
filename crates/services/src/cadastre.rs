// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Cadastre de l'IGN (Parcellaire Express) : tuiles vectorielles pour la carte, parcelles autour d'un point et sections
//! d'une emprise.
//! Porté de `web-measures` (`src/carte-styles.js`, `src/carte.js::loadParcels`).

use geo::geodesie::{EmpriseWgs84, LonLat};

use crate::admin::telecharger_wfs_avec_cache;
use crate::lieu::{anneaux_geojson, features, texte_propriete};
use crate::mvt::{CoucheMvt, tuile_geoplateforme};
use crate::requeteur::requete_wfs_geojson;
use crate::{ClientWeb, URL_WFS};

/// Couches des tuiles : parcelles dès le zoom 15 ; bâtiments, bornes et points d'étiquette dès le zoom 17.
pub const PARCELLES: &str = "parcelle";
pub const BATIMENTS: &str = "batiment";
pub const BORNES: &str = "borne_limite_propriete";
pub const POINTS_D_ETIQUETTE: &str = "localisant";
/// Zoom le plus fort des tuiles.
pub const ZOOM_TUILES_MAX: u8 = 19;

const COUCHE_WFS: &str = "CADASTRALPARCELS.PARCELLAIRE_EXPRESS:parcelle";
const COUCHE_FEUILLES: &str = "CADASTRALPARCELS.PARCELLAIRE_EXPRESS:feuille";
/// Feuilles lues au plus dans une emprise.
const FEUILLES_MAX: usize = 5000;
/// Parcelles lues au plus autour d'un point : bien au-delà de ce qu'on trouve à une centaine de mètres.
const NOMBRE_MAX: usize = 1000;

/// Parcelle cadastrale.
#[derive(Clone, Debug, PartialEq)]
pub struct Parcelle {
    /// Section, sans zéro de tête (« 0C » : « C »), comme sur le plan.
    pub section: String,
    pub numero: String,
    /// Contours et trous de tous ses polygones.
    pub anneaux: Vec<Vec<LonLat>>,
}

/// Feuille cadastrale : une section, ou une partie d'une section.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    /// Sans zéro de tête, comme sur le plan.
    pub nom: String,
    /// Contours et trous de tous ses polygones.
    pub anneaux: Vec<Vec<LonLat>>,
}

/// Section sans ses zéros de tête ; « 0 » reste « 0 ».
pub fn section_courte(section: &str) -> &str {
    let courte = section.trim_start_matches('0');
    if courte.is_empty() {
        &section[section.len().saturating_sub(1)..]
    } else {
        courte
    }
}

/// Tuile du cadastre ; vide s'il n'y en a pas à cet endroit.
pub fn tuile(client: &ClientWeb, z: u8, x: u32, y: u32) -> Result<Vec<CoucheMvt>, String> {
    let couches = [PARCELLES, BATIMENTS, BORNES, POINTS_D_ETIQUETTE];
    tuile_geoplateforme(client, "PCI", (z, x, y), &couches)
}

/// Parcelles dont une partie est à moins de `rayon_m` mètres de `centre`.
pub fn autour(client: &ClientWeb, centre: LonLat, rayon_m: f64) -> Result<Vec<Parcelle>, String> {
    let filtre = format!(
        "DWITHIN(geom,POINT({} {}),{rayon_m},meters)",
        centre.lat, centre.lon
    );
    let proprietes = Some("section,numero,geom");
    let json = requete_wfs_geojson(client, COUCHE_WFS, &filtre, proprietes, NOMBRE_MAX, None)?;
    lire_parcelles(&json)
}

/// Sections dont une partie est dans `emprise`, avec leur géométrie entière.
pub fn sections(client: &ClientWeb, emprise: EmpriseWgs84) -> Result<Vec<Section>, String> {
    let EmpriseWgs84 {
        lon_min,
        lat_min,
        lon_max,
        lat_max,
    } = emprise;
    let cle = format!("sections_{lat_min:.5}_{lon_min:.5}_{lat_max:.5}_{lon_max:.5}");
    let url = format!(
        "{URL_WFS}?SERVICE=WFS&VERSION=2.0.0&REQUEST=GetFeature\
         &TYPENAMES={COUCHE_FEUILLES}&OUTPUTFORMAT=application/json\
         &SRSNAME=EPSG:4326&COUNT={FEUILLES_MAX}&PROPERTYNAME=section,geom\
         &BBOX={lat_min:.5},{lon_min:.5},{lat_max:.5},{lon_max:.5},urn:ogc:def:crs:EPSG::4326"
    );
    let json = telecharger_wfs_avec_cache(client, "sections", &cle, &url)?;
    lire_sections(&json)
}

fn lire_sections(json: &str) -> Result<Vec<Section>, String> {
    let sections = features(json)?
        .iter()
        .map(|feature| Section {
            nom: section_courte(&texte_propriete(&feature["properties"], "section")).to_owned(),
            anneaux: anneaux_geojson(&feature["geometry"]),
        })
        .filter(|section| !section.anneaux.is_empty())
        .collect();
    Ok(sections)
}

fn lire_parcelles(json: &str) -> Result<Vec<Parcelle>, String> {
    let parcelles = features(json)?
        .iter()
        .map(|feature| {
            let proprietes = &feature["properties"];
            Parcelle {
                section: section_courte(&texte_propriete(proprietes, "section")).to_owned(),
                numero: texte_propriete(proprietes, "numero"),
                anneaux: anneaux_geojson(&feature["geometry"]),
            }
        })
        .filter(|parcelle| !parcelle.anneaux.is_empty())
        .collect();
    Ok(parcelles)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Application;
    use crate::mvt::GeometrieMvt;

    const DIJON: LonLat = LonLat {
        lon: 5.0415,
        lat: 47.3220,
    };

    fn client() -> ClientWeb {
        let application = Application {
            dossier_cache: "visura-essais",
            agent: "visura-essais",
        };
        ClientWeb::new(application, None)
    }

    #[test]
    fn la_section_perd_ses_zeros_de_tete() {
        assert_eq!(section_courte("0C"), "C");
        assert_eq!(section_courte("BP"), "BP");
        assert_eq!(section_courte("00"), "0");
        assert_eq!(section_courte(""), "");
    }

    #[test]
    fn lit_les_parcelles_et_ecarte_celles_sans_contour() {
        let json = r#"{"features":[
            {"properties":{"section":"0C","numero":"0024"},"geometry":{"type":"MultiPolygon",
             "coordinates":[[[[5.0,47.0],[5.1,47.0],[5.1,47.1],[5.0,47.0]]]]}},
            {"properties":{"section":"AB","numero":"0001"},"geometry":null}]}"#;
        let parcelles = lire_parcelles(json).expect("lisible");
        assert_eq!(parcelles.len(), 1);
        assert_eq!(parcelles[0].section, "C");
        assert_eq!(parcelles[0].numero, "0024");
        assert_eq!(parcelles[0].anneaux[0].len(), 4);
    }

    #[test]
    fn lit_les_sections_et_ecarte_celles_sans_contour() {
        let json = r#"{"features":[
            {"properties":{"section":"0C"},"geometry":{"type":"Polygon",
             "coordinates":[[[5.0,47.0],[5.1,47.0],[5.1,47.1],[5.0,47.0]]]}},
            {"properties":{"section":"AB"},"geometry":null}]}"#;
        let sections = lire_sections(json).expect("lisible");
        assert_eq!(sections.len(), 1);
        assert_eq!(sections[0].nom, "C");
        assert_eq!(sections[0].anneaux[0].len(), 4);
    }

    #[test]
    fn une_reponse_illisible_est_une_erreur() {
        assert!(lire_parcelles("<html>").is_err());
    }

    #[test]
    #[ignore = "réseau : lit les parcelles autour d'un point de Dijon"]
    fn parcelles_reelles_a_dijon() {
        let parcelles = autour(&client(), DIJON, 60.0).expect("parcelles");
        assert!(parcelles.len() > 5, "{}", parcelles.len());
        assert!(parcelles.iter().all(|p| p.numero.len() == 4));
    }

    #[test]
    #[ignore = "réseau : lit les sections autour de Dijon"]
    fn sections_reelles_a_dijon() {
        let emprise = EmpriseWgs84 {
            lon_min: 5.0,
            lat_min: 47.30,
            lon_max: 5.08,
            lat_max: 47.36,
        };
        let sections = sections(&client(), emprise).expect("sections");
        assert!(sections.len() > 50, "{}", sections.len());
        assert!(sections.iter().all(|s| !s.nom.is_empty()));
    }

    #[test]
    #[ignore = "réseau : télécharge une tuile du cadastre"]
    fn tuile_reelle_du_cadastre() {
        let couches = tuile(&client(), 17, 67371, 45929).expect("tuile");
        for nom in [PARCELLES, BATIMENTS, POINTS_D_ETIQUETTE] {
            assert!(couches.iter().any(|c| c.nom == nom), "couche {nom}");
        }
        let parcelles = couches.iter().find(|c| c.nom == PARCELLES).expect("vue");
        assert!(matches!(
            parcelles.entites[0].geometrie,
            GeometrieMvt::Anneaux(_)
        ));
    }
}
