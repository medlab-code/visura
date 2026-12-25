// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Lectures bloquantes qui préparent la mesure d'une photo : inclinaison de l'image HD, sol sous le véhicule et devant
//! lui, vérification de la position GPS, altitude du sol en un point. Chacune s'exécute dans une tâche de fond
//! (voir `preparation.rs`) ; ici, ni interface ni état : le réseau, puis les calculs de `coeur`.

use coeur::dessus::terrain::{self, Grille};
use coeur::geoide::altitude_ngf;
use coeur::precision::{
    self, Depart, IssuePortion, NOMBRE_RECHERCHE_AUTRES, NOMBRE_VOISINES, PhotoVoisine,
    RAYON_AUTRES, RAYON_VOISINES, Resultat, SolLu, SuiteSequence,
};
use coeur::relief::{self, Diagnostic};
use coeur::sol_vehicule::{self, SolVehicule, SourceSol};
use coeur::triangulation::{AltitudeSol, ERREUR_LIDAR, ERREUR_RGE_ALTI, SolAuPoint};
use coeur::verticales::{self, Estimation};
use geo::geodesie::LonLat;
use services::ClientWeb;
use services::altimetrie::{self, ResultatAltimetrie, SourceAltimetrie};
use services::panoramax::{self, Photo, Projection};

/// Photo à 360° : la seule dont on estime l'inclinaison.
pub fn est_a_360(photo: &Photo) -> bool {
    photo.projection == Projection::Equirectangulaire
}

/// Modèle de terrain du service d'altimétrie, tel que `coeur` le nomme.
pub fn source_sol(source: SourceAltimetrie) -> SourceSol {
    match source {
        SourceAltimetrie::LidarHd => SourceSol::LidarHd,
        SourceAltimetrie::RgeAlti => SourceSol::RgeAlti,
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Inclinaison de l'image
// ---------------------------------------------------------------------------------------------------------------

/// Fiche reprise d'une séance enregistrée : elle n'a pas d'adresses, à redemander à Panoramax.
pub fn est_reprise(photo: &Photo) -> bool {
    photo.url_sd.is_empty()
}

/// Adresse de l'image HD de la photo.
fn adresse_hd(client: &ClientWeb, photo: &Photo) -> Result<String, String> {
    let url = if est_reprise(photo) {
        panoramax::photo_par_id(client, &photo.id)?.url_hd
    } else {
        photo.url_hd.clone()
    };
    url.ok_or_else(|| "photo sans image HD".to_owned())
}

/// Verticales de l'image HD d'une photo à 360° : télécharge l'image, puis les estime. Une erreur dit pourquoi la
/// lecture est impossible (réseau, photo sans cap ou sans image HD) ; une image sans assez d'arêtes est une
/// [`Estimation::Echec`], pas une erreur.
pub fn lire_inclinaison_image(client: &ClientWeb, photo: &Photo) -> Result<Estimation, String> {
    if !est_a_360(photo) {
        return Err("photo non panoramique".to_owned());
    }
    let cap = photo.cap_de_mesure().ok_or("photo sans cap")?;
    let octets = panoramax::octets(client, &adresse_hd(client, photo)?)?;
    Ok(verticales::estimer(&octets, cap))
}

// ---------------------------------------------------------------------------------------------------------------
// Sol sous le véhicule et devant lui
// ---------------------------------------------------------------------------------------------------------------

/// Pente et dévers du sol sous le véhicule, et diagnostic du relief devant lui, d'une seule requête d'altimétrie
/// (deux groupes de points). Comme `TiltChecker` de `web-measures` : une grille sous le véhicule incomplète ne donne pas
/// de pente (`None`) ; le relief ne se diagnostique qu'en LiDAR HD (RGE ALTI : trop grossier), sinon il est diagnostiqué
/// sans aucune altitude, donc douteux.
pub fn lire_sol(
    client: &ClientWeb,
    photo: &Photo,
) -> Result<(Option<SolVehicule>, Diagnostic), String> {
    let cap = photo.cap_de_mesure().ok_or("photo sans cap")?;
    let groupes = [
        sol_vehicule::points_de_lecture(photo.position, cap),
        relief::points_de_lecture(photo.position, cap),
    ];
    let lus = altimetrie::altitudes_sol(client, &groupes)?;
    sol_et_relief(cap, &lus)
}

/// [`lire_sol`] d'après les altitudes lues (un résultat par groupe).
fn sol_et_relief(
    cap: f64,
    lus: &[ResultatAltimetrie],
) -> Result<(Option<SolVehicule>, Diagnostic), String> {
    let [sous_le_vehicule, devant] = lus else {
        return Err(format!(
            "{} groupe(s) d'altitudes lu(s), 2 attendus",
            lus.len()
        ));
    };
    let relief_lu = devant.source == Some(SourceAltimetrie::LidarHd);
    let altitudes_du_relief: &[Option<f64>] = if relief_lu { &devant.altitudes_m } else { &[] };
    Ok((
        sol_du_vehicule(sous_le_vehicule),
        relief::diagnostiquer(cap, altitudes_du_relief),
    ))
}

/// Pente et dévers sous le véhicule : la grille doit être lue en entier.
fn sol_du_vehicule(lu: &ResultatAltimetrie) -> Option<SolVehicule> {
    let source = source_sol(lu.source?);
    if lu.altitudes_m.len() != sol_vehicule::NOMBRE_POINTS || lu.altitudes_m.contains(&None) {
        return None;
    }
    let (pente, devers) = sol_vehicule::pentes(&lu.altitudes_m)?;
    Some(SolVehicule {
        pente,
        devers,
        source,
    })
}

// ---------------------------------------------------------------------------------------------------------------
// Altitude du sol en un point
// ---------------------------------------------------------------------------------------------------------------

/// Sol sous des points : altitudes lues (une source pour tous) ou erreur du service.
fn lire_sol_sous_points(client: &ClientWeb, points: &[LonLat]) -> Result<SolLu, String> {
    let lu = altimetrie::altitudes_sol(client, &[points.to_vec()])?
        .into_iter()
        .next()
        .ok_or("aucune altitude lue")?;
    Ok(SolLu {
        altitudes: lu.altitudes_m,
        source: lu.source.map(source_sol),
    })
}

/// Altitude du sol au point (LiDAR HD, sinon RGE ALTI), avec son incertitude ; `None` hors couverture.
pub fn lire_sol_au_point(client: &ClientWeb, point: LonLat) -> Result<Option<SolAuPoint>, String> {
    let lu = lire_sol_sous_points(client, &[point])?;
    let (Some(Some(altitude)), Some(source)) = (lu.altitudes.first(), lu.source) else {
        return Ok(None);
    };
    let incertitude = match source {
        SourceSol::LidarHd => ERREUR_LIDAR,
        SourceSol::RgeAlti => ERREUR_RGE_ALTI,
    };
    Ok(Some(SolAuPoint {
        position: point,
        sol: AltitudeSol {
            altitude: *altitude,
            incertitude,
        },
    }))
}

// ---------------------------------------------------------------------------------------------------------------
// Terrain de la vue du dessus
// ---------------------------------------------------------------------------------------------------------------

/// Grille de 51 × 51 points du LiDAR HD autour de la photo, en une seule requête d'altimétrie (un seul groupe : une seule
/// source). `None` si le terrain n'est pas entièrement du LiDAR HD (RGE ALTI, point manquant) : la vue suppose alors le sol
/// plat. Une erreur dit pourquoi le service n'a pas répondu.
pub fn lire_terrain_dessus(client: &ClientWeb, centre: LonLat) -> Result<Option<Grille>, String> {
    let groupes = [terrain::points_de_lecture(centre)];
    let lus = altimetrie::altitudes_sol(client, &groupes)?;
    Ok(grille_du_lidar_hd(&lus))
}

/// [`lire_terrain_dessus`] d'après les altitudes lues (un résultat par groupe).
fn grille_du_lidar_hd(lus: &[ResultatAltimetrie]) -> Option<Grille> {
    let [lu] = lus else { return None };
    if lu.source != Some(SourceAltimetrie::LidarHd) {
        return None;
    }
    Grille::depuis_lecture(&lu.altitudes_m)
}

// ---------------------------------------------------------------------------------------------------------------
// Position GPS
// ---------------------------------------------------------------------------------------------------------------

/// Vérifie la position de la photo (`PrecisionChecker.check` de `web-measures`) : précision déclarée, sinon hauteur de
/// caméra constante sur la séquence. Les décisions sont celles de `coeur::precision` ; ici, les lectures.
pub fn verifier_position(client: &ClientWeb, photo: &Photo) -> Resultat {
    verifier_position_avec(
        photo,
        |centre, rayon, sequence, limite| {
            panoramax::photos_autour(client, centre, rayon, Some(sequence), limite)
        },
        |points| lire_sol_sous_points(client, points),
    )
}

/// [`verifier_position`] avec ses deux lectures : `lire_photos(centre, rayon, séquence, limite)` et `lire_sol(points)`.
fn verifier_position_avec(
    photo: &Photo,
    mut lire_photos: impl FnMut(LonLat, f64, &str, usize) -> Result<Vec<Photo>, String>,
    mut lire_sol: impl FnMut(&[LonLat]) -> Result<SolLu, String>,
) -> Resultat {
    let altitude_camera = altitude_ngf_de(photo);
    let sequence = photo.sequence.as_deref();
    let depart = precision::demarrer(
        photo.precision_declaree,
        photo.correction_differentielle,
        sequence.is_some(),
        altitude_camera,
    );
    match (depart, sequence) {
        (Depart::PortionDeSequence, Some(sequence)) => {
            verifier_sequence(photo, sequence, &mut lire_photos, &mut lire_sol)
        }
        (Depart::PhotoSeule(seule), _) => seule.conclure(lire_sol(&[photo.position])),
        // `demarrer` ne demande une portion que pour une photo de séquence
        (Depart::PortionDeSequence, None) => precision::position_inconnue(),
    }
}

/// Portion autour de la photo, puis, si elle est refusée, d'autres portions de la séquence.
fn verifier_sequence(
    photo: &Photo,
    sequence: &str,
    lire_photos: &mut impl FnMut(LonLat, f64, &str, usize) -> Result<Vec<Photo>, String>,
    lire_sol: &mut impl FnMut(&[LonLat]) -> Result<SolLu, String>,
) -> Resultat {
    let issue = verifier_portion(photo.position, sequence, lire_photos, lire_sol);
    match precision::apres_premiere_portion(issue) {
        SuiteSequence::Termine(resultat) => resultat,
        SuiteSequence::SolSousLaPhoto(seule) => seule.conclure(lire_sol(&[photo.position])),
        SuiteSequence::AutresPortions(refusee) => {
            essayer_autres_portions(photo, sequence, refusee, lire_photos, lire_sol)
        }
    }
}

/// Autres portions de la séquence, à moins de [`RAYON_AUTRES`] : la première vérifiée vaut pour toute la séquence.
fn essayer_autres_portions(
    photo: &Photo,
    sequence: &str,
    refusee: Resultat,
    lire_photos: &mut impl FnMut(LonLat, f64, &str, usize) -> Result<Vec<Photo>, String>,
    lire_sol: &mut impl FnMut(&[LonLat]) -> Result<SolLu, String>,
) -> Resultat {
    let voisines = match lire_photos(
        photo.position,
        RAYON_AUTRES,
        sequence,
        NOMBRE_RECHERCHE_AUTRES,
    ) {
        Ok(photos) => voisines_de(&photos, sequence),
        Err(_) => return refusee.en_provisoire(), // à refaire plus tard
    };
    let centres = precision::centres_autres_portions(photo.position, &voisines);
    for &centre in &centres {
        let issue = verifier_portion(centre, sequence, lire_photos, lire_sol);
        if let Some(resultat) =
            precision::apres_autre_portion(issue, &refusee, centre, photo.position)
        {
            return resultat;
        }
    }
    precision::sans_autre_portion(refusee, centres.len())
}

/// Vérifie la portion de séquence de centre `centre` : photos voisines, puis sol sous elles.
fn verifier_portion(
    centre: LonLat,
    sequence: &str,
    lire_photos: &mut impl FnMut(LonLat, f64, &str, usize) -> Result<Vec<Photo>, String>,
    lire_sol: &mut impl FnMut(&[LonLat]) -> Result<SolLu, String>,
) -> IssuePortion {
    let voisines = lire_photos(centre, RAYON_VOISINES, sequence, NOMBRE_VOISINES)
        .map(|photos| voisines_de(&photos, sequence));
    let photos = match precision::choisir_photos_de_portion(
        voisines.as_deref().map_err(|erreur| erreur.clone()),
    ) {
        Ok(photos) => photos,
        Err(issue) => return issue,
    };
    let points: Vec<LonLat> = photos.iter().map(|p| p.position).collect();
    precision::verifier_portion(&photos, lire_sol(&points))
}

/// Altitude NGF de la caméra de la photo.
pub fn altitude_ngf_de(photo: &Photo) -> Option<f64> {
    altitude_ngf(
        photo.position.lon,
        photo.position.lat,
        photo.altitude_ellipsoidale?,
    )
}

/// Photos trouvées, vues comme voisines de la séquence `sequence`.
fn voisines_de(photos: &[Photo], sequence: &str) -> Vec<PhotoVoisine> {
    photos
        .iter()
        .map(|p| PhotoVoisine {
            position: p.position,
            altitude_ngf: altitude_ngf_de(p),
            // Une fiche sans séquence compte comme celle cherchée (`feat.get("collection", sequence)` du Python)
            meme_sequence: p.sequence.as_deref().is_none_or(|s| s == sequence),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use coeur::geoide::ondulation;
    use coeur::precision::Terrain;
    use coeur::repere::{decaler, vers_local};

    use super::*;
    use crate::photo::essais::fiche_a_360;

    const DEPART: LonLat = LonLat {
        lon: 4.9,
        lat: 47.3,
    };
    const SEQUENCE: &str = "seq-imajbox";
    /// Hauteur de la caméra au-dessus du sol dans les essais (m).
    const HAUTEUR: f64 = 2.0;

    /// Photo de la séquence à `nord` mètres du départ, caméra à `hauteur` m au-dessus d'un sol à 300 m.
    fn photo_a(nord: f64, hauteur: f64) -> Photo {
        let position = decaler(DEPART, 0.0, nord);
        let ellipsoidale = 300.0 + hauteur + ondulation(position.lon, position.lat).unwrap();
        Photo {
            id: format!("photo-{nord}"),
            sequence: Some(SEQUENCE.to_owned()),
            position,
            correction_differentielle: true,
            altitude_ellipsoidale: Some(ellipsoidale),
            ..fiche_a_360(Some(90.0))
        }
    }

    /// Vingt photos tous les 3 m à partir de `nord`.
    fn portion(nord: f64) -> Vec<Photo> {
        (0..20)
            .map(|i| photo_a(nord + 3.0 * f64::from(i), HAUTEUR))
            .collect()
    }

    fn nord_de(p: LonLat) -> f64 {
        vers_local(p, DEPART).nord
    }

    /// Lecture des photos qui rend celles du carré demandé, et compte les appels.
    fn photos_de<'a>(
        toutes: &'a [Photo],
        appels: &'a mut usize,
    ) -> impl FnMut(LonLat, f64, &str, usize) -> Result<Vec<Photo>, String> + 'a {
        move |centre, rayon, _, limite| {
            *appels += 1;
            Ok(toutes
                .iter()
                .filter(|p| (nord_de(p.position) - nord_de(centre)).abs() <= rayon)
                .take(limite)
                .cloned()
                .collect())
        }
    }

    /// Sol à 300 m, sauf près du départ (moins de 100 m) où il ondule de 60 cm : la hauteur de caméra y varie trop.
    fn sol_ondule(points: &[LonLat]) -> Result<SolLu, String> {
        Ok(SolLu {
            altitudes: points
                .iter()
                .map(|&p| {
                    let nord = nord_de(p);
                    Some(
                        300.0
                            + if nord < 100.0 {
                                0.6 * (nord * 7.0).sin()
                            } else {
                                0.0
                            },
                    )
                })
                .collect(),
            source: Some(SourceSol::LidarHd),
        })
    }

    fn sol_plat(points: &[LonLat]) -> Result<SolLu, String> {
        Ok(SolLu {
            altitudes: vec![Some(300.0); points.len()],
            source: Some(SourceSol::LidarHd),
        })
    }

    #[test]
    fn photo_a_precision_declaree() {
        let photo = Photo {
            precision_declaree: Some(0.05),
            ..photo_a(10.0, HAUTEUR)
        };
        let mut appels = 0;
        let resultat = verifier_position_avec(&photo, photos_de(&[], &mut appels), sol_plat);
        assert_eq!(appels, 0, "aucune photo voisine à lire");
        assert_eq!(resultat.precision, Some(0.05));
        assert_eq!(resultat.terrain, Terrain::Connu(SourceSol::LidarHd));
        assert!((resultat.hauteur_camera.unwrap() - HAUTEUR).abs() < 1e-6);
        assert!(!resultat.provisoire);
    }

    #[test]
    fn sans_correction_differentielle() {
        let photo = Photo {
            correction_differentielle: false,
            ..photo_a(10.0, HAUTEUR)
        };
        let mut appels = 0;
        let resultat = verifier_position_avec(&photo, photos_de(&[], &mut appels), sol_plat);
        assert_eq!(appels, 0);
        assert_eq!(resultat.precision, None);
        assert_eq!(resultat.terrain, Terrain::Connu(SourceSol::LidarHd));
        assert!(resultat.motif.contains("pas de correction différentielle"));
    }

    #[test]
    fn sequence_verifiee() {
        let toutes = portion(0.0);
        let mut appels = 0;
        let resultat =
            verifier_position_avec(&toutes[5], photos_de(&toutes, &mut appels), sol_plat);
        assert_eq!(appels, 1);
        assert!(resultat.precise(), "{}", resultat.motif);
        assert_eq!(resultat.precision, Some(precision::PRECISION_VERIFIEE));
        assert_eq!(resultat.nombre_photos, 20);
        assert!((resultat.hauteur_camera.unwrap() - HAUTEUR).abs() < 1e-6);
        assert!(!resultat.provisoire);
    }

    #[test]
    fn premiere_portion_refusee_puis_autre_verifiee() {
        let mut toutes = portion(0.0);
        toutes.extend(portion(500.0));
        let mut appels = 0;
        let resultat =
            verifier_position_avec(&toutes[5], photos_de(&toutes, &mut appels), sol_ondule);
        assert!(resultat.precise(), "{}", resultat.motif);
        assert!(
            resultat.motif.contains(" m de la photo (même séquence)"),
            "{}",
            resultat.motif
        );
        assert_eq!(appels, 3, "portion de la photo, recherche, autre portion");
    }

    #[test]
    fn portion_refusee_sans_autre_portion() {
        let toutes = portion(0.0);
        let mut appels = 0;
        let resultat =
            verifier_position_avec(&toutes[5], photos_de(&toutes, &mut appels), sol_ondule);
        assert!(!resultat.precise());
        assert_eq!(resultat.terrain, Terrain::Connu(SourceSol::LidarHd));
        assert!(!resultat.provisoire);
    }

    #[test]
    fn trop_peu_de_photos_voisines() {
        let toutes = portion(0.0);
        let peu = &toutes[..3];
        let mut appels = 0;
        let resultat = verifier_position_avec(&toutes[1], photos_de(peu, &mut appels), sol_plat);
        assert_eq!(resultat.precision, None);
        assert!(
            resultat.motif.contains("3 photos voisines"),
            "{}",
            resultat.motif
        );
        // Le sol sous la photo seule a été lu
        assert_eq!(resultat.terrain, Terrain::Connu(SourceSol::LidarHd));
        assert!(!resultat.provisoire);
    }

    #[test]
    fn panne_du_reseau_donne_un_resultat_provisoire() {
        let toutes = portion(0.0);
        // Photos voisines illisibles : sol de la photo seule, provisoire
        let resultat = verifier_position_avec(
            &toutes[5],
            |_, _, _, _| Err("hors ligne".to_owned()),
            sol_plat,
        );
        assert!(resultat.provisoire);
        assert_eq!(resultat.precision, None);
        assert!(resultat.motif.contains("hors ligne"));
        // Altimétrie injoignable
        let mut appels = 0;
        let resultat = verifier_position_avec(&toutes[5], photos_de(&toutes, &mut appels), |_| {
            Err("délai dépassé".to_owned())
        });
        assert!(resultat.provisoire);
        assert_eq!(resultat.terrain, Terrain::Inconnu);
        // Recherche des autres portions injoignable : la portion refusée, à refaire
        let mut recherches = 0;
        let resultat = verifier_position_avec(
            &toutes[5],
            |_, _, _, limite| {
                recherches += 1;
                if recherches == 1 {
                    Ok(toutes.iter().take(limite).cloned().collect())
                } else {
                    Err("hors ligne".to_owned())
                }
            },
            sol_ondule,
        );
        assert!(resultat.provisoire);
        assert!(!resultat.precise());
        assert_eq!(resultat.terrain, Terrain::Connu(SourceSol::LidarHd));
    }

    fn lu(altitudes: Vec<Option<f64>>, source: Option<SourceAltimetrie>) -> ResultatAltimetrie {
        ResultatAltimetrie {
            altitudes_m: altitudes,
            source,
        }
    }

    #[test]
    fn le_terrain_de_la_vue_n_est_garde_qu_en_lidar_hd_complet() {
        let complete = vec![Some(300.0); terrain::COTE_LECTURE * terrain::COTE_LECTURE];
        let grille = grille_du_lidar_hd(&[lu(complete.clone(), Some(SourceAltimetrie::LidarHd))]);
        assert_eq!(grille.map(|g| g.cote()), Some(terrain::COTE_LECTURE));
        // RGE ALTI : le sol est supposé plat
        let rge = lu(complete.clone(), Some(SourceAltimetrie::RgeAlti));
        assert_eq!(grille_du_lidar_hd(&[rge]), None);
        // Un point manque
        let mut troue = complete;
        troue[10] = None;
        assert_eq!(
            grille_du_lidar_hd(&[lu(troue, Some(SourceAltimetrie::LidarHd))]),
            None
        );
        // Pas exactement un groupe
        assert_eq!(grille_du_lidar_hd(&[]), None);
    }

    #[test]
    fn sol_et_relief_d_un_plan_incline() {
        let cap = 90.0;
        // Plan montant de 2 % vers l'est (cap 90°), lu en entier en LiDAR HD
        let altitude = |p: LonLat| Some(300.0 + 0.02 * vers_local(p, DEPART).est);
        let sous: Vec<_> = sol_vehicule::points_de_lecture(DEPART, cap)
            .into_iter()
            .map(altitude)
            .collect();
        let devant: Vec<_> = relief::points_de_lecture(DEPART, cap)
            .into_iter()
            .map(altitude)
            .collect();
        let lus = [
            lu(sous, Some(SourceAltimetrie::LidarHd)),
            lu(devant, Some(SourceAltimetrie::LidarHd)),
        ];
        let (sol, diagnostic) = sol_et_relief(cap, &lus).unwrap();
        let sol = sol.unwrap();
        assert_eq!(sol.source, SourceSol::LidarHd);
        assert!(
            (sol.pente - 0.02_f64.atan().to_degrees()).abs() < 0.01,
            "{}",
            sol.pente
        );
        assert!(sol.devers.abs() < 0.01);
        assert!(diagnostic.raisons.is_empty(), "{:?}", diagnostic.raisons);
    }

    #[test]
    fn grille_incomplete_ou_relief_en_rge_alti() {
        let cap = 0.0;
        let complete = vec![Some(300.0); sol_vehicule::NOMBRE_POINTS];
        let nombre = relief::noeuds(cap).len();
        let relief_complet = vec![Some(300.0); nombre];
        // Une altitude manque sous le véhicule : pas de pente, même si le reste est lu
        let mut troue = complete.clone();
        troue[4] = None;
        let lus = [
            lu(troue, Some(SourceAltimetrie::LidarHd)),
            lu(relief_complet.clone(), Some(SourceAltimetrie::LidarHd)),
        ];
        let (sol, diagnostic) = sol_et_relief(cap, &lus).unwrap();
        assert_eq!(sol, None);
        assert!(diagnostic.raisons.is_empty());
        // Relief lu en RGE ALTI : diagnostiqué sans altitude, donc douteux ; le sol, lui, garde sa source
        let lus = [
            lu(complete, Some(SourceAltimetrie::RgeAlti)),
            lu(relief_complet, Some(SourceAltimetrie::RgeAlti)),
        ];
        let (sol, diagnostic) = sol_et_relief(cap, &lus).unwrap();
        assert_eq!(sol.unwrap().source, SourceSol::RgeAlti);
        assert!(!diagnostic.raisons.is_empty());
        assert_eq!(
            sol_et_relief(cap, &lus[..1]).unwrap_err(),
            "1 groupe(s) d'altitudes lu(s), 2 attendus"
        );
    }

    #[test]
    fn conversion_des_sources() {
        assert_eq!(source_sol(SourceAltimetrie::LidarHd), SourceSol::LidarHd);
        assert_eq!(source_sol(SourceAltimetrie::RgeAlti), SourceSol::RgeAlti);
    }
}
