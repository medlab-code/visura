// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Altimétrie du sol par le service de la Géoplateforme de l'IGN (MNT LiDAR HD 50 cm par défaut,
//! avec repli sur RGE ALTI 1 m hors couverture). Les points sont demandés par groupes (un profil en travers,
//! le profil en long) ; un groupe n'a qu'une source : il passe en entier sur RGE ALTI si le LiDAR HD
//! lui manque un point et que RGE ALTI est plus complet, sans toucher aux autres groupes.

use std::fmt::Write as _;
use std::time::Duration;

use geo::geodesie::LonLat;
use serde::{Deserialize, Serialize};

use crate::reponse;
use crate::{ClientWeb, attente_apres_429};

const URL_ALTIMETRIE: &str = "https://data.geopf.fr/altimetrie/1.0/calcul/alti/rest/elevation.json";
/// MNT LiDAR HD (grille 50 cm, publié département par département).
const RESSOURCE_LIDAR_HD: &str = "ign_lidar_hd_mnt_mono_wld";
/// RGE ALTI 1 m (tout le territoire) en secours du LiDAR HD.
const RESSOURCE_RGE_ALTI: &str = "ign_rge_alti_wld";
/// Le service IGN renvoie `-99999` hors de sa couverture.
const SEUIL_NODATA: f64 = -9999.0;
const TAILLE_LOT_GET: usize = 150;
/// Quota IGN : 5 req/s par IP ; 220 ms entre requêtes reste sous ~4,5 req/s.
const ECART_REQUETES: Duration = Duration::from_millis(220);
const NB_TENTATIVES_429: usize = 4;

/// Source altimétrique effectivement utilisée pour la série de points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceAltimetrie {
    LidarHd,
    RgeAlti,
}

/// Altitudes du sol (m, IGN69) sous les points demandés et source retenue.
#[derive(Clone, Debug, PartialEq)]
pub struct ResultatAltimetrie {
    pub altitudes_m: Vec<Option<f64>>,
    pub source: Option<SourceAltimetrie>,
}

#[derive(Deserialize)]
struct ReponseAltimetrie {
    elevations: Vec<f64>,
}

/// Parse une réponse JSON du service d'altimétrie (`{ "elevations": [ ... ] }`).
fn parser_reponse_altimetrie(json: &str) -> Result<Vec<Option<f64>>, String> {
    let rep: ReponseAltimetrie = serde_json::from_str(json)
        .map_err(|erreur| format!("réponse altimétrique illisible : {erreur}"))?;
    Ok(rep
        .elevations
        .into_iter()
        .map(|z| (z.is_finite() && z > SEUIL_NODATA).then_some(z))
        .collect())
}

#[derive(Serialize)]
struct RequeteAltimetriePost<'a> {
    lon: String,
    lat: String,
    resource: &'a str,
    zonly: &'static str,
}

fn formater_lon_lat(points: &[LonLat]) -> (String, String) {
    let mut lons = String::with_capacity(points.len() * 12);
    let mut lats = String::with_capacity(points.len() * 12);
    for (i, p) in points.iter().enumerate() {
        if i > 0 {
            lons.push('|');
            lats.push('|');
        }
        let _ = write!(lons, "{:.7}", p.lon);
        let _ = write!(lats, "{:.7}", p.lat);
    }
    (lons, lats)
}

fn construire_requete_post(points: &[LonLat], ressource: &str) -> Result<String, String> {
    let (lon, lat) = formater_lon_lat(points);
    let corps = RequeteAltimetriePost {
        lon,
        lat,
        resource: ressource,
        // Chaîne obligatoire : l'API IGN renvoie HTTP 400 sur un booléen JSON.
        zonly: "true",
    };
    serde_json::to_string(&corps)
        .map_err(|err| format!("sérialisation requête altimétrique : {err}"))
}

fn url_altimetrie(points: &[LonLat], ressource: &str) -> String {
    let (lons, lats) = formater_lon_lat(points);
    format!("{URL_ALTIMETRIE}?lon={lons}&lat={lats}&resource={ressource}&zonly=true")
}

/// Échec d'une interrogation du service.
#[derive(Debug)]
enum Echec {
    /// Service injoignable ou saturé : le redemander autrement ne ferait qu'allonger l'attente.
    Indisponible(String),
    /// Demande refusée, trop longue à traiter ou réponse illisible : des lots plus petits peuvent aboutir.
    Demande(String),
}

impl Echec {
    fn texte(self) -> String {
        let (Self::Indisponible(texte) | Self::Demande(texte)) = self;
        texte
    }
}

fn envoyer_requete_altimetrie(
    client: &ClientWeb,
    mut construire: impl FnMut() -> reqwest::blocking::RequestBuilder,
) -> Result<String, Echec> {
    for essai in 1..=NB_TENTATIVES_429 {
        client.cadencer_altimetrie(ECART_REQUETES);
        let reponse = construire().send().map_err(|err| {
            let texte = format!("requête altimétrique impossible : {err}");
            if err.is_connect() {
                Echec::Indisponible(texte)
            } else {
                Echec::Demande(texte)
            }
        })?;
        let statut = reponse.status();
        if statut == reqwest::StatusCode::TOO_MANY_REQUESTS {
            if essai < NB_TENTATIVES_429 {
                client.repousser_altimetrie(attente_apres_429(&reponse));
                continue;
            }
            return Err(Echec::Indisponible(format!("altimétrie HTTP {statut}")));
        }
        if !statut.is_success() {
            return Err(Echec::Demande(format!("altimétrie HTTP {statut}")));
        }
        return reponse::texte(reponse)
            .map_err(|err| Echec::Demande(format!("lecture de la réponse altimétrique : {err}")));
    }
    unreachable!("la boucle retourne à la dernière tentative")
}

fn interroger_par_post(
    client: &ClientWeb,
    points: &[LonLat],
    ressource: &str,
) -> Result<Vec<Option<f64>>, Echec> {
    let corps_json = construire_requete_post(points, ressource).map_err(Echec::Demande)?;
    let texte = envoyer_requete_altimetrie(client, || {
        client
            .http()
            .post(URL_ALTIMETRIE)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(corps_json.clone())
    })?;
    altitudes_completes(&texte, points.len()).map_err(Echec::Demande)
}

/// Altitudes d'une réponse, une par point demandé.
fn altitudes_completes(json: &str, demandees: usize) -> Result<Vec<Option<f64>>, String> {
    let zs = parser_reponse_altimetrie(json)?;
    if zs.len() != demandees {
        return Err(format!(
            "nombre d'altitudes incohérent ({} reçues pour {demandees} demandées)",
            zs.len()
        ));
    }
    Ok(zs)
}

fn interroger_par_get(
    client: &ClientWeb,
    points: &[LonLat],
    ressource: &str,
) -> Result<Vec<Option<f64>>, String> {
    let mut toutes = Vec::with_capacity(points.len());
    for lot in points.chunks(TAILLE_LOT_GET) {
        let url = url_altimetrie(lot, ressource);
        let texte =
            envoyer_requete_altimetrie(client, || client.http().get(&url)).map_err(Echec::texte)?;
        toutes.extend(altitudes_completes(&texte, lot.len())?);
    }
    Ok(toutes)
}

fn interroger_ressource(
    client: &ClientWeb,
    points: &[LonLat],
    ressource: &str,
) -> Result<Vec<Option<f64>>, String> {
    avec_repli(interroger_par_post(client, points, ressource), || {
        interroger_par_get(client, points, ressource)
    })
}

/// Résultat de la demande groupée, ou celui de `par_lots` si des lots plus petits peuvent aboutir.
fn avec_repli<T>(
    groupee: Result<T, Echec>,
    par_lots: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    match groupee {
        Ok(resultat) => Ok(resultat),
        Err(Echec::Indisponible(texte)) => Err(texte),
        Err(Echec::Demande(_)) => par_lots(),
    }
}

/// Altitudes du sol sous des points, lues dans un seul modèle de terrain, sans repli sur l'autre : à l'appelant de choisir.
pub fn altitudes_du_modele(
    client: &ClientWeb,
    points: &[LonLat],
    modele: SourceAltimetrie,
) -> Result<Vec<Option<f64>>, String> {
    let ressource = match modele {
        SourceAltimetrie::LidarHd => RESSOURCE_LIDAR_HD,
        SourceAltimetrie::RgeAlti => RESSOURCE_RGE_ALTI,
    };
    interroger_ressource(client, points, ressource)
}

/// Altitudes du sol sous chaque groupe de points : MNT LiDAR HD d'abord (une seule interrogation pour
/// tous les groupes), puis RGE ALTI pour les seuls groupes incomplets en LiDAR HD. Chaque groupe n'a
/// qu'une source, jamais un mélange des deux.
pub fn altitudes_sol(
    client: &ClientWeb,
    groupes: &[Vec<LonLat>],
) -> Result<Vec<ResultatAltimetrie>, String> {
    choisir_sources(groupes, |points, ressource| {
        interroger_ressource(client, points, ressource)
    })
}

/// Logique de choix de la source par groupe, indépendante du réseau : `interroger` renvoie les altitudes
/// des points pour une ressource.
fn choisir_sources(
    groupes: &[Vec<LonLat>],
    mut interroger: impl FnMut(&[LonLat], &str) -> Result<Vec<Option<f64>>, String>,
) -> Result<Vec<ResultatAltimetrie>, String> {
    let tous: Vec<LonLat> = groupes.iter().flatten().copied().collect();
    if tous.is_empty() {
        return Ok(groupes
            .iter()
            .map(|_| resultat_lidar_hd(Vec::new()))
            .collect());
    }
    let lidar_tous = interroger(&tous, RESSOURCE_LIDAR_HD)?;
    let mut resultats = decouper_par_groupe(groupes, lidar_tous);

    // Seuls les groupes incomplets en LiDAR HD sont interrogés sur RGE ALTI, en une requête groupée.
    let incomplets: Vec<usize> = (0..groupes.len())
        .filter(|&i| resultats[i].altitudes_m.iter().any(Option::is_none))
        .collect();
    if incomplets.is_empty() {
        return Ok(resultats);
    }
    let points_incomplets: Vec<LonLat> = incomplets
        .iter()
        .flat_map(|&i| groupes[i].iter().copied())
        .collect();
    let Ok(rge_tous) = interroger(&points_incomplets, RESSOURCE_RGE_ALTI) else {
        return Ok(resultats); // secours indisponible : on garde le LiDAR HD incomplet
    };
    let groupes_incomplets: Vec<Vec<LonLat>> =
        incomplets.iter().map(|&i| groupes[i].clone()).collect();
    let rge = decouper_par_groupe(&groupes_incomplets, rge_tous);
    for (&i, resultat_rge) in incomplets.iter().zip(rge) {
        if nb_connus(&resultat_rge.altitudes_m) > nb_connus(&resultats[i].altitudes_m) {
            resultats[i] = ResultatAltimetrie {
                source: Some(SourceAltimetrie::RgeAlti),
                ..resultat_rge
            };
        }
    }
    Ok(resultats)
}

fn nb_connus(altitudes: &[Option<f64>]) -> usize {
    altitudes.iter().flatten().count()
}

fn resultat_lidar_hd(altitudes_m: Vec<Option<f64>>) -> ResultatAltimetrie {
    let source = (nb_connus(&altitudes_m) > 0).then_some(SourceAltimetrie::LidarHd);
    ResultatAltimetrie {
        altitudes_m,
        source,
    }
}

/// Découpe les altitudes mises bout à bout selon la taille de chaque groupe (résultats en LiDAR HD).
fn decouper_par_groupe(
    groupes: &[Vec<LonLat>],
    altitudes: Vec<Option<f64>>,
) -> Vec<ResultatAltimetrie> {
    let mut restantes = altitudes.into_iter();
    groupes
        .iter()
        .map(|groupe| resultat_lidar_hd(restantes.by_ref().take(groupe.len()).collect()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_altitudes_et_nodata() {
        let json = r#"{"elevations": [245.12, -99999.0, 246.05]}"#;
        let zs = parser_reponse_altimetrie(json).expect("JSON valide");
        assert_eq!(zs, vec![Some(245.12), None, Some(246.05)]);
    }

    #[test]
    fn rejette_json_invalide() {
        assert!(parser_reponse_altimetrie("not json").is_err());
    }

    #[test]
    fn requete_post_serialise_zonly_en_chaine() {
        let points = [
            LonLat {
                lon: 4.55,
                lat: 47.26,
            },
            LonLat {
                lon: 4.56,
                lat: 47.27,
            },
        ];
        let json = construire_requete_post(&points, RESSOURCE_LIDAR_HD).expect("JSON valide");
        assert!(json.contains(r#""zonly":"true""#));
        assert!(json.contains(r#""lon":"4.5500000|4.5600000""#));
        assert!(json.contains(r#""lat":"47.2600000|47.2700000""#));
    }

    #[test]
    fn un_service_sature_n_est_pas_redemande_par_lots() {
        let sature = avec_repli(Err::<(), _>(Echec::Indisponible("429".to_owned())), || {
            panic!("aucune autre demande")
        });
        assert_eq!(sature, Err("429".to_owned()));
        let refusee = avec_repli(Err(Echec::Demande("413".to_owned())), || Ok("par lots"));
        assert_eq!(refusee, Ok("par lots"));
    }

    fn point(i: usize) -> LonLat {
        LonLat {
            lon: 4.0 + i as f64 * 0.001,
            lat: 47.0,
        }
    }

    fn groupes_de_test(nb_groupes: usize, taille: usize) -> Vec<Vec<LonLat>> {
        (0..nb_groupes)
            .map(|g| (0..taille).map(|k| point(g * taille + k)).collect())
            .collect()
    }

    /// Altitude fictive : 100 + rang du point en LiDAR HD, 500 + rang en RGE ALTI.
    fn altitude_fictive(p: &LonLat, ressource: &str) -> f64 {
        let rang = ((p.lon - 4.0) / 0.001).round();
        if ressource == RESSOURCE_LIDAR_HD {
            100.0 + rang
        } else {
            500.0 + rang
        }
    }

    #[test]
    fn un_groupe_incomplet_passe_seul_en_rge_alti() {
        let groupes = groupes_de_test(10, 5);
        let manquant = groupes[3][2];
        let mut demandes_rge = Vec::new();
        let resultats = choisir_sources(&groupes, |points, ressource| {
            if ressource == RESSOURCE_RGE_ALTI {
                demandes_rge.extend_from_slice(points);
            }
            Ok(points
                .iter()
                .map(|p| {
                    let absent = ressource == RESSOURCE_LIDAR_HD && *p == manquant;
                    (!absent).then(|| altitude_fictive(p, ressource))
                })
                .collect())
        })
        .expect("résultats");
        assert_eq!(demandes_rge, groupes[3]);
        for (i, resultat) in resultats.iter().enumerate() {
            let (source, ressource) = if i == 3 {
                (SourceAltimetrie::RgeAlti, RESSOURCE_RGE_ALTI)
            } else {
                (SourceAltimetrie::LidarHd, RESSOURCE_LIDAR_HD)
            };
            assert_eq!(resultat.source, Some(source));
            let attendu: Vec<Option<f64>> = groupes[i]
                .iter()
                .map(|p| Some(altitude_fictive(p, ressource)))
                .collect();
            assert_eq!(resultat.altitudes_m, attendu);
        }
    }

    #[test]
    fn echec_du_rge_alti_garde_le_lidar_hd_incomplet() {
        let groupes = groupes_de_test(2, 3);
        let manquant = groupes[1][0];
        let resultats = choisir_sources(&groupes, |points, ressource| {
            if ressource == RESSOURCE_RGE_ALTI {
                return Err("panne".to_owned());
            }
            Ok(points
                .iter()
                .map(|p| (*p != manquant).then(|| altitude_fictive(p, ressource)))
                .collect())
        })
        .expect("résultats");
        assert_eq!(resultats[1].source, Some(SourceAltimetrie::LidarHd));
        assert_eq!(resultats[1].altitudes_m[0], None);
        assert_eq!(
            resultats[1].altitudes_m[1],
            Some(altitude_fictive(&groupes[1][1], RESSOURCE_LIDAR_HD))
        );
    }

    #[test]
    fn rge_alti_pas_plus_complet_garde_le_lidar_hd() {
        let groupes = groupes_de_test(1, 3);
        let resultats = choisir_sources(&groupes, |points, ressource| {
            Ok(points
                .iter()
                .enumerate()
                .map(|(k, p)| {
                    let connu = k != 0 && (ressource == RESSOURCE_LIDAR_HD || k == 1);
                    connu.then(|| altitude_fictive(p, ressource))
                })
                .collect())
        })
        .expect("résultats");
        assert_eq!(resultats[0].source, Some(SourceAltimetrie::LidarHd));
        assert_eq!(resultats[0].altitudes_m.iter().flatten().count(), 2);
    }

    #[test]
    fn profil_en_long_incomplet_a_une_seule_source() {
        // Dernier groupe = profil en long, incomplet en LiDAR HD : tout en RGE ALTI.
        let groupes = groupes_de_test(3, 4);
        let manquant = groupes[2][3];
        let resultats = choisir_sources(&groupes, |points, ressource| {
            Ok(points
                .iter()
                .map(|p| {
                    let absent = ressource == RESSOURCE_LIDAR_HD && *p == manquant;
                    (!absent).then(|| altitude_fictive(p, ressource))
                })
                .collect())
        })
        .expect("résultats");
        assert_eq!(resultats[2].source, Some(SourceAltimetrie::RgeAlti));
        assert!(
            resultats[2]
                .altitudes_m
                .iter()
                .flatten()
                .all(|&z| z >= 500.0)
        );
        assert_eq!(resultats[0].source, Some(SourceAltimetrie::LidarHd));
    }

    #[test]
    fn aucun_point_demande_ne_fait_aucune_requete() {
        let resultats = choisir_sources(&[Vec::new()], |_, _| panic!("aucune requête attendue"))
            .expect("résultats");
        assert_eq!(resultats.len(), 1);
        assert_eq!(resultats[0].source, None);
    }
}
