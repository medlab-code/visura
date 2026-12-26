// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Tronçons de route de la BD TOPO autour d'un point : géométrie, nom, catégorie et position par rapport au sol.
//!
//! Mêmes règles de lecture que `roads.parse_sections` de `web-measures`.

use geo::geodesie::LonLat;
use serde_json::Value;

use crate::ClientWeb;
use crate::lieu::{features, lignes_geojson, texte_propriete};
use crate::requeteur::requete_wfs_geojson;

const COUCHE: &str = "BDTOPO_V3:troncon_de_route";
const PROPRIETES: &str = "nature,importance,cpx_numero,nom_collaboratif_gauche,position_par_rapport_au_sol,prive,acces_vehicule_leger,geometrie";
/// Tronçons lus au plus : bien au-delà de ce que contient une ville dense dans un rayon de quelques centaines de mètres.
const NOMBRE_MAX: usize = 2000;
/// Natures des voies revêtues ouvertes aux véhicules.
const NATURES_CARROSSABLES: [&str; 5] = [
    "Route à 1 chaussée",
    "Route à 2 chaussées",
    "Rond-point",
    "Bretelle",
    "Type autoroutier",
];
const ACCES_FERMES: [&str; 2] = ["Restreint aux ayants droit", "Physiquement impossible"];
/// Chemins que la BD TOPO classe en « Route à 1 chaussée » : seul le début de leur nom les distingue.
const NOMS_DE_CHEMINS: [&str; 3] = ["CHE", "CHEM", "CHEMIN"];

/// Tronçon de route de la BD TOPO.
#[derive(Clone, Debug, PartialEq)]
pub struct TronconRoute {
    pub ligne: Vec<LonLat>,
    /// Numéro de la route, sinon nom de la voie.
    pub nom: Option<String>,
    /// Nom de la voie, même quand elle a un numéro.
    pub rue: Option<String>,
    pub nature: String,
    /// De « 1 », la plus forte, à « 6 » ; vide si inconnue.
    pub importance: String,
    /// Position par rapport au sol : 1 ou plus sur un pont, négative en tunnel.
    pub niveau: i32,
    /// Voie revêtue ouverte aux véhicules, ni chemin ni voie privée.
    pub carrossable: bool,
}

/// Tronçons de route dont une partie est à moins de `rayon_m` mètres de `centre`.
pub fn troncons_autour(
    client: &ClientWeb,
    centre: LonLat,
    rayon_m: f64,
) -> Result<Vec<TronconRoute>, String> {
    let filtre = autour_de(centre, rayon_m);
    let json = requete_wfs_geojson(client, COUCHE, &filtre, Some(PROPRIETES), NOMBRE_MAX, None)?;
    lire_troncons(&json)
}

const COUCHE_TOPONYMIE: &str = "BDTOPO_V3:toponymie";
const PROPRIETES_TOPONYMIE: &str = "nature_de_l_objet,graphie_du_toponyme,geometrie";
/// Toponymes de ponts lus au plus : quelques dizaines dans un rayon de quelques centaines de mètres.
const NOMBRE_PONTS: usize = 500;

/// Pont nommé de la BD TOPO : le toponyme de nature « Pont » est un point posé sur la route qui porte le pont,
/// au milieu de celui-ci. Il n'y en a pas sur tous les ponts.
#[derive(Clone, Debug, PartialEq)]
pub struct PontNomme {
    pub nom: String,
    pub position: LonLat,
}

/// Ponts nommés dont le toponyme est à moins de `rayon_m` mètres de `centre`.
pub fn noms_de_ponts(
    client: &ClientWeb,
    centre: LonLat,
    rayon_m: f64,
) -> Result<Vec<PontNomme>, String> {
    let filtre = format!(
        "nature_de_l_objet='Pont' AND {}",
        autour_de(centre, rayon_m)
    );
    let json = requete_wfs_geojson(
        client,
        COUCHE_TOPONYMIE,
        &filtre,
        Some(PROPRIETES_TOPONYMIE),
        NOMBRE_PONTS,
        None,
    )?;
    lire_noms_de_ponts(&json)
}

fn lire_noms_de_ponts(json: &str) -> Result<Vec<PontNomme>, String> {
    let mut ponts = Vec::new();
    for feature in features(json)? {
        let proprietes = &feature["properties"];
        if texte_propriete(proprietes, "nature_de_l_objet") != "Pont" {
            continue;
        }
        let nom = texte_propriete(proprietes, "graphie_du_toponyme");
        let coordonnees = &feature["geometry"]["coordinates"];
        let (Some(lon), Some(lat)) = (coordonnees[0].as_f64(), coordonnees[1].as_f64()) else {
            continue;
        };
        if nom.is_empty() {
            continue;
        }
        ponts.push(PontNomme {
            nom,
            position: LonLat { lon, lat },
        });
    }
    Ok(ponts)
}

fn lire_troncons(json: &str) -> Result<Vec<TronconRoute>, String> {
    let mut troncons = Vec::new();
    for feature in features(json)? {
        let proprietes = &feature["properties"];
        let nature = texte_propriete(proprietes, "nature");
        let [numero, rue] = ["cpx_numero", "nom_collaboratif_gauche"]
            .map(|propriete| texte_facultatif(proprietes, propriete));
        let nom = numero.or_else(|| rue.clone());
        let carrossable = est_carrossable(proprietes, &nature, nom.as_deref());
        for ligne in lignes_geojson(&feature["geometry"]) {
            troncons.push(TronconRoute {
                ligne,
                nom: nom.clone(),
                rue: rue.clone(),
                nature: nature.clone(),
                importance: texte_propriete(proprietes, "importance"),
                niveau: niveau(&proprietes["position_par_rapport_au_sol"]),
                carrossable,
            });
        }
    }
    Ok(troncons)
}

/// Ligne de la BD TOPO : ouvrage nommé, ou voie ferrée dont `nom` est la nature.
#[derive(Clone, Debug, PartialEq)]
pub struct LigneNommee {
    pub ligne: Vec<LonLat>,
    pub nom: Option<String>,
    /// Position par rapport au sol.
    pub niveau: i32,
}

/// Lignes des ponts nommés dont une partie est à moins de `rayon_m` mètres de `centre`.
pub fn ouvrages_nommes(
    client: &ClientWeb,
    centre: LonLat,
    rayon_m: f64,
) -> Result<Vec<LigneNommee>, String> {
    let filtre = format!(
        "nature='Pont' AND toponyme IS NOT NULL AND {}",
        autour_de(centre, rayon_m)
    );
    let json = requete_wfs_geojson(
        client,
        "BDTOPO_V3:construction_lineaire",
        &filtre,
        Some("nature,toponyme,geometrie"),
        NOMBRE_PONTS,
        None,
    )?;
    lire_lignes_nommees(&json, "toponyme")
}

/// Voies ferrées, sauf celles en projet, dont une partie est à moins de `rayon_m` mètres de `centre`.
pub fn voies_ferrees(
    client: &ClientWeb,
    centre: LonLat,
    rayon_m: f64,
) -> Result<Vec<LigneNommee>, String> {
    let filtre = format!(
        "etat_de_l_objet<>'En projet' AND {}",
        autour_de(centre, rayon_m)
    );
    let json = requete_wfs_geojson(
        client,
        "BDTOPO_V3:troncon_de_voie_ferree",
        &filtre,
        Some("nature,position_par_rapport_au_sol,geometrie"),
        NOMBRE_MAX,
        None,
    )?;
    lire_lignes_nommees(&json, "nature")
}

fn lire_lignes_nommees(json: &str, propriete_du_nom: &str) -> Result<Vec<LigneNommee>, String> {
    let mut lignes = Vec::new();
    for feature in features(json)? {
        let proprietes = &feature["properties"];
        for ligne in lignes_geojson(&feature["geometry"]) {
            lignes.push(LigneNommee {
                ligne,
                nom: texte_facultatif(proprietes, propriete_du_nom),
                niveau: niveau(&proprietes["position_par_rapport_au_sol"]),
            });
        }
    }
    Ok(lignes)
}

/// Filtre WFS : objets dont une partie est à moins de `rayon_m` mètres de `centre`.
pub(crate) fn autour_de(centre: LonLat, rayon_m: f64) -> String {
    format!(
        "DWITHIN(geometrie,POINT({} {}),{rayon_m},meters)",
        centre.lat, centre.lon
    )
}

fn texte_facultatif(proprietes: &Value, nom: &str) -> Option<String> {
    Some(texte_propriete(proprietes, nom)).filter(|texte| !texte.is_empty())
}

fn est_carrossable(proprietes: &Value, nature: &str, nom: Option<&str>) -> bool {
    let acces = texte_propriete(proprietes, "acces_vehicule_leger");
    let chemin = nom
        .and_then(|nom| nom.split(' ').next())
        .is_some_and(|mot| NOMS_DE_CHEMINS.iter().any(|c| c.eq_ignore_ascii_case(mot)));
    NATURES_CARROSSABLES.contains(&nature)
        && !proprietes["prive"].as_bool().unwrap_or(false)
        && !ACCES_FERMES.contains(&acces.as_str())
        && !chemin
}

/// Position par rapport au sol, donnée en texte ou en nombre ; au sol si elle est illisible (« Gué ou radier »).
pub(crate) fn niveau(valeur: &Value) -> i32 {
    match valeur {
        Value::String(texte) => texte.trim().parse().unwrap_or(0),
        _ => valeur
            .as_i64()
            .and_then(|n| i32::try_from(n).ok())
            .unwrap_or(0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collection(proprietes: &str, geometrie: &str) -> String {
        format!(r#"{{"features":[{{"properties":{{{proprietes}}},"geometry":{geometrie}}}]}}"#)
    }

    const LIGNE: &str = r#"{"type":"LineString","coordinates":[[5.0,47.0],[5.001,47.0]]}"#;

    #[test]
    fn lit_un_troncon() {
        let json = collection(
            r#""nature":"Route à 1 chaussée","importance":"4","cpx_numero":"D70","nom_collaboratif_gauche":"RTE DE DIJON","position_par_rapport_au_sol":"1","prive":false,"acces_vehicule_leger":"Libre""#,
            LIGNE,
        );
        let attendu = TronconRoute {
            ligne: vec![
                LonLat {
                    lon: 5.0,
                    lat: 47.0,
                },
                LonLat {
                    lon: 5.001,
                    lat: 47.0,
                },
            ],
            nom: Some("D70".to_owned()),
            rue: Some("RTE DE DIJON".to_owned()),
            nature: "Route à 1 chaussée".to_owned(),
            importance: "4".to_owned(),
            niveau: 1,
            carrossable: true,
        };
        assert_eq!(lire_troncons(&json), Ok(vec![attendu]));
    }

    #[test]
    fn voies_non_carrossables() {
        for proprietes in [
            r#""nature":"Chemin""#,
            r#""nature":"Route à 1 chaussée","prive":true"#,
            r#""nature":"Route à 1 chaussée","acces_vehicule_leger":"Physiquement impossible""#,
            r#""nature":"Route à 1 chaussée","nom_collaboratif_gauche":"CHE DE L ARGENTALET""#,
            r#""nature":"Route à 1 chaussée","nom_collaboratif_gauche":"Chemin rural n°37""#,
        ] {
            let troncons = lire_troncons(&collection(proprietes, LIGNE)).unwrap();
            assert!(!troncons[0].carrossable, "{proprietes}");
        }
    }

    #[test]
    fn nom_absent_niveau_illisible_et_plusieurs_lignes() {
        let json = collection(
            r#""nature":"Bretelle","cpx_numero":null,"nom_collaboratif_gauche":"","position_par_rapport_au_sol":"Gué ou radier""#,
            r#"{"type":"MultiLineString","coordinates":[[[5.0,47.0],[5.001,47.0]],[[5.1,47.0],[5.2,47.0]]]}"#,
        );
        let troncons = lire_troncons(&json).unwrap();
        assert_eq!(troncons.len(), 2);
        assert_eq!((troncons[0].nom.as_deref(), troncons[0].niveau), (None, 0));
        assert!(troncons[0].carrossable);
        assert!(lire_troncons("<xml/>").is_err());
    }

    #[test]
    #[ignore = "réseau : BD TOPO de la Géoplateforme"]
    fn troncons_de_la_d70() {
        let client = ClientWeb::new(
            crate::Application {
                dossier_cache: "visura-essais",
                agent: "visura-essais",
            },
            None,
        );
        // Photo 7af95369-e007-4f15-b189-a908a82a78c7
        let centre = LonLat {
            lon: 4.1684796,
            lat: 47.4073411,
        };
        let troncons = troncons_autour(&client, centre, 120.0).expect("BD TOPO");
        assert!(
            troncons
                .iter()
                .any(|t| t.nom.as_deref() == Some("D70") && t.carrossable && t.niveau == 0)
        );
    }

    #[test]
    fn les_ouvrages_et_les_voies_ferrees_gardent_leur_nom_s_ils_en_ont_un() {
        let json = collection(r#""nature":"Pont","toponyme":"Pont de la Planche""#, LIGNE);
        let ouvrages = lire_lignes_nommees(&json, "toponyme").unwrap();
        assert_eq!(ouvrages.len(), 1);
        assert_eq!(ouvrages[0].nom.as_deref(), Some("Pont de la Planche"));
        assert_eq!(ouvrages[0].ligne.len(), 2);
        let json = collection(r#""nature":null,"position_par_rapport_au_sol":"-1""#, LIGNE);
        let voies = lire_lignes_nommees(&json, "nature").unwrap();
        assert_eq!((voies[0].nom.clone(), voies[0].niveau), (None, -1));
    }

    #[test]
    fn ponts_nommes_lus_dans_le_geojson() {
        let json = r#"{"features":[
            {"properties":{"nature_de_l_objet":"Pont","graphie_du_toponyme":"pont de la Vouge"},
             "geometry":{"type":"Point","coordinates":[5.2540,47.0940]}},
            {"properties":{"nature_de_l_objet":"Lieu-dit habité","graphie_du_toponyme":"losne"},
             "geometry":{"type":"Point","coordinates":[5.2541,47.0941]}},
            {"properties":{"nature_de_l_objet":"Pont","graphie_du_toponyme":""},
             "geometry":{"type":"Point","coordinates":[5.2542,47.0942]}}
        ]}"#;
        let ponts = lire_noms_de_ponts(json).unwrap();
        assert_eq!(ponts.len(), 1);
        assert_eq!(ponts[0].nom, "pont de la Vouge");
        assert_eq!(
            ponts[0].position,
            LonLat {
                lon: 5.2540,
                lat: 47.0940
            }
        );
        assert!(lire_noms_de_ponts("<xml/>").is_err());
    }

    #[test]
    #[ignore = "réseau : BD TOPO de la Géoplateforme"]
    fn ponts_nommes_de_chalon() {
        let client = ClientWeb::new(
            crate::Application {
                dossier_cache: "visura-essais",
                agent: "visura-essais",
            },
            None,
        );
        let centre = LonLat {
            lon: 4.8500,
            lat: 46.7800,
        };
        let ponts = noms_de_ponts(&client, centre, 1500.0).expect("BD TOPO");
        assert!(
            ponts.iter().any(|p| p.nom == "pont saint-laurent"),
            "trouvé : {:?}",
            ponts.iter().map(|p| p.nom.clone()).collect::<Vec<_>>()
        );
    }
}
