// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

use coeur::calage::PhotoCalage;
use coeur::hauteur::{ECART_CURSEURS, SOMMET_MAX, SOMMET_MIN};
use coeur::inclinaison::verticale_depuis_composantes;
use coeur::precision::{Resultat, Terrain};
use coeur::sol_vehicule::{SolVehicule, SourceSol};
use coeur::triangulation::{AltitudeSol, Methode};
use coeur::verticales::Verticales;

use super::*;
use crate::mesures::mesure_carte::Resultat as ResultatCarte;
use crate::photo::essais::fiche_a_360;

const ORIGINE: LonLat = LonLat {
    lon: 5.0415,
    lat: 47.322,
};
const CAMERA: f64 = 2.0;
/// Objet de 4 m dont le pied est à (est, nord) = (6, 25) de l'origine.
const PIED: (f64, f64) = (6.0, 25.0);
const HAUTEUR: f64 = 4.0;
/// Écart de 1 mm toléré : les photos n'ont pas le même repère local.
const TOLERANCE: f64 = 1e-3;

fn lieu(est: f64, nord: f64) -> LonLat {
    vers_geographique(PointLocal { est, nord }, ORIGINE)
}

/// Photo à 360° à (est, nord), de cap 0 : une direction brute y vaut une direction vraie.
fn photo(id: &str, est: f64, nord: f64) -> Photo {
    Photo {
        id: id.to_owned(),
        position: lieu(est, nord),
        ..fiche_a_360(Some(0.0))
    }
}

/// Direction brute, depuis `depuis`, du point de l'objet (pied en `pied`) à `altitude` m (caméra à 2 m).
fn viser_point(depuis: &Photo, pied: (f64, f64), altitude: f64) -> Direction {
    let local = vers_local(lieu(pied.0, pied.1), depuis.position);
    Direction {
        cap: local.est.atan2(local.nord).to_degrees().rem_euclid(360.0),
        elevation: (altitude - CAMERA)
            .atan2(local.est.hypot(local.nord))
            .to_degrees(),
    }
}

fn viser_objet(depuis: &Photo, altitude: f64) -> Direction {
    viser_point(depuis, PIED, altitude)
}

fn photos() -> [Photo; 3] {
    [
        photo("a", 0.0, 0.0),
        photo("b", 14.0, 6.0),
        photo("c", -10.0, 12.0),
    ]
}

/// Deux photos visées, sommet posé depuis la première : la hauteur de l'objet.
fn mesures_avec_sommet() -> (Mesures, Preparations, [Photo; 3]) {
    let [a, b, c] = photos();
    let preparations = Preparations::default();
    let mut mesures = Mesures::default();
    mesures.poser_visee(&a, viser_objet(&a, 0.0));
    mesures.poser_visee(&b, viser_objet(&b, 0.0));
    mesures.actualiser(&preparations);
    mesures.poser_sommet(preparations.calage(), "a", 0, HAUTEUR);
    mesures.actualiser(&preparations);
    (mesures, preparations, [a, b, c])
}

fn valeur(mesures: &Mesures) -> f64 {
    mesures
        .courante()
        .and_then(|m| m.calcul.sommets.last())
        .expect("hauteur calculée")
        .hauteur
        .clone()
        .expect("hauteur acceptée")
        .valeur
}

/// Longueur (m) du seul sommet posé de la mesure courante.
fn longueur_du_sommet(mesures: &Mesures, calage: &Calage) -> f64 {
    let longueurs = mesures.courante().unwrap().longueurs_des_sommets(calage);
    assert_eq!(longueurs.len(), 1);
    longueurs[0]
}

fn point_et_distances(mesures: &Mesures) -> (LonLat, Vec<f64>, Vec<f64>) {
    let calcul = &mesures.courante().unwrap().calcul;
    let t = calcul.triangulation.as_ref().expect("triangulé");
    let distances = calcul.verticales.iter().map(|v| v.distance).collect();
    (t.position, t.distances.clone(), distances)
}

#[test]
fn deux_visees_et_un_sommet_donnent_la_hauteur_a_un_millimetre() {
    let (mesures, _, _) = mesures_avec_sommet();
    assert!(
        (valeur(&mesures) - HAUTEUR).abs() < TOLERANCE,
        "{}",
        valeur(&mesures)
    );
}

/// Objet de 4 m à 5 m de la rue, vu de deux photos GoPro de la même séquence (GPS à 4 m, comme Panoramax l'annonce)
/// placées à `nords` m de lui le long de la rue ; sommet posé depuis la seconde, la plus proche.
fn hauteur_avec_un_gps_ordinaire(nords: [f64; 2]) -> Result<Hauteur, ErreurHauteur> {
    let pied = (5.0, 0.0);
    let preparations = Preparations::default();
    let mut mesures = Mesures::default();
    for (id, nord) in ["a", "b"].into_iter().zip(nords) {
        let fiche = Photo {
            sequence: Some("gopro".to_owned()),
            precision_horizontale: Some(4.0),
            ..photo(id, 0.0, nord)
        };
        mesures.poser_visee(&fiche, viser_point(&fiche, pied, 0.0));
    }
    mesures.actualiser(&preparations);
    assert!(mesures.poser_sommet(preparations.calage(), "b", 0, 4.0));
    mesures.actualiser(&preparations);
    mesures.courante().unwrap().calcul.sommets[0]
        .hauteur
        .clone()
}

#[test]
fn le_decalage_gps_commun_a_la_sequence_ne_compte_pas_dans_une_hauteur() {
    for (nords, incertitude_max) in [([-14.0, -6.0], 1.5), ([-14.0, 6.0], 0.7)] {
        let hauteur = hauteur_avec_un_gps_ordinaire(nords).expect("hauteur acceptée");
        assert!((hauteur.valeur - 4.0).abs() < TOLERANCE);
        let u = hauteur.incertitude.unwrap();
        assert!(u < incertitude_max, "{nords:?} : ±{u} m");
    }
}

#[test]
fn trois_photos_donnent_la_meme_hauteur() {
    let (mut mesures, preparations, [_, _, c]) = mesures_avec_sommet();
    mesures.poser_visee(&c, viser_objet(&c, 0.0));
    mesures.actualiser(&preparations);
    assert_eq!(mesures.courante().unwrap().saisie.visees.len(), 3);
    assert!(
        (valeur(&mesures) - HAUTEUR).abs() < TOLERANCE,
        "{}",
        valeur(&mesures)
    );
}

#[test]
fn le_sommet_pose_depuis_une_autre_photo_donne_la_meme_hauteur() {
    let (mut mesures, preparations, _) = mesures_avec_sommet();
    mesures.poser_sommet(preparations.calage(), "b", 0, HAUTEUR);
    mesures.actualiser(&preparations);
    let courante = mesures.courante().unwrap();
    assert_eq!(courante.saisie.sommets.len(), 1);
    assert_eq!(courante.saisie.sommets[0].photo, "b");
    assert!(
        (valeur(&mesures) - HAUTEUR).abs() < 0.01,
        "{}",
        valeur(&mesures)
    );
}

#[test]
fn le_sommet_est_borne() {
    let (mut mesures, preparations, _) = mesures_avec_sommet();
    let calage = preparations.calage();
    mesures.poser_sommet(calage, "a", 0, 50.0);
    mesures.actualiser(&preparations);
    let haut = longueur_du_sommet(&mesures, calage);
    assert!((haut - SOMMET_MAX).abs() < 1e-6, "{haut}");
    mesures.poser_sommet(calage, "a", 0, -3.0);
    mesures.actualiser(&preparations);
    let bas = longueur_du_sommet(&mesures, calage);
    assert!((bas - SOMMET_MIN).abs() < 1e-6, "{bas}");
}

#[test]
fn regler_le_pied_ne_change_ni_la_visee_ni_le_point_ni_la_distance() {
    let (mut mesures, preparations, _) = mesures_avec_sommet();
    let avant = point_et_distances(&mesures);
    let saisie = mesures.courante().unwrap().saisie.clone();
    mesures.regler_pied(preparations.calage(), "a", 0.5);
    mesures.actualiser(&preparations);
    let apres = mesures.courante().unwrap();
    // Visées et sommet intacts ; seul le pied de mesure de « a » est posé.
    assert_eq!(apres.saisie.sommets, saisie.sommets);
    for (v, v0) in apres.saisie.visees.iter().zip(&saisie.visees) {
        assert_eq!(v.direction, v0.direction);
    }
    assert!(apres.visee("a").unwrap().pied.is_some());
    assert!(apres.visee("b").unwrap().pied.is_none());
    // Point triangulé et distances de triangulation identiques ; la distance de « a » ne varie que de la
    // dérive du cap du pied (aucune ici : même verticale).
    let apres = point_et_distances(&mesures);
    assert_eq!(apres.0, avant.0);
    assert_eq!(apres.1, avant.1);
    assert!((apres.2[0] - avant.2[0]).abs() < 1e-6);
    assert!((apres.2[1] - avant.2[1]).abs() < 1e-9);
}

/// Objet de 4 m à 12 m de la photo de visée, pied remonté de 10 cm : 3,90 m.
#[test]
fn un_pied_remonte_de_10_cm_donne_3_90_m_pour_un_objet_de_4_m_a_12_m() {
    let a = photo("a", 0.0, 0.0);
    let b = photo("b", 8.0, 0.0);
    let pied = (0.0, 12.0);
    let preparations = Preparations::default();
    let calage = preparations.calage();
    let mut mesures = Mesures::default();
    mesures.poser_visee(&a, viser_point(&a, pied, 0.0));
    mesures.poser_visee(&b, viser_point(&b, pied, 0.0));
    mesures.actualiser(&preparations);
    mesures.poser_sommet(calage, "a", 0, 4.0);
    mesures.actualiser(&preparations);
    assert!(
        (valeur(&mesures) - 4.0).abs() < TOLERANCE,
        "{}",
        valeur(&mesures)
    );
    mesures.regler_pied(calage, "a", 0.1);
    mesures.actualiser(&preparations);
    assert!(
        (valeur(&mesures) - 3.9).abs() < TOLERANCE,
        "{}",
        valeur(&mesures)
    );
}

/// Photos aux positions précises et visées presque alignées (croisement de 10°), donc triangulation en 3D.
#[test]
fn regler_le_pied_ne_change_pas_la_triangulation_en_3d() {
    let a = Photo {
        sequence: Some("seq".to_owned()),
        altitude_ellipsoidale: Some(250.0),
        precision_declaree: Some(0.05),
        ..photo("a", 0.0, 0.0)
    };
    let b = Photo {
        position: lieu(4.0, 10.0),
        id: "b".to_owned(),
        ..a.clone()
    };
    let pied = (3.0, 30.0);
    let mut preparations = Preparations::default();
    preparations.donner_position(
        "seq",
        Resultat {
            precision: Some(0.05),
            terrain: Terrain::Connu(SourceSol::LidarHd),
            motif: "essai".to_owned(),
            nombre_photos: 10,
            dispersion: Some(0.02),
            hauteur_camera: Some(CAMERA),
            provisoire: false,
        },
    );
    let calage = preparations.calage();
    let mut mesures = Mesures::default();
    mesures.poser_visee(&a, viser_point(&a, pied, 0.0));
    mesures.poser_visee(&b, viser_point(&b, pied, 0.0));
    mesures.actualiser(&preparations);
    let t = mesures
        .courante()
        .unwrap()
        .calcul
        .triangulation
        .as_ref()
        .expect("triangulé");
    assert_eq!(t.methode, Methode::Espace, "angle {}", t.angle);
    mesures.poser_sommet(calage, "a", 0, 4.0);
    mesures.actualiser(&preparations);
    let avant = point_et_distances(&mesures);
    mesures.regler_pied(calage, "a", 0.3);
    mesures.regler_pied(calage, "b", -0.2);
    mesures.actualiser(&preparations);
    let apres = point_et_distances(&mesures);
    assert_eq!(apres.0, avant.0);
    assert_eq!(apres.1, avant.1);
}

#[test]
fn le_sommet_reste_dans_l_image_quand_le_pied_bouge() {
    let (mut mesures, preparations, _) = mesures_avec_sommet();
    let avant = mesures.courante().unwrap().saisie.sommets.clone();
    mesures.regler_pied(preparations.calage(), "a", 0.5);
    mesures.actualiser(&preparations);
    assert_eq!(mesures.courante().unwrap().saisie.sommets, avant);
    let h = valeur(&mesures);
    assert!((h - (HAUTEUR - 0.5)).abs() < 0.02, "{h}");
}

#[test]
fn le_pied_reste_au_moins_5_cm_sous_le_sommet() {
    let (mut mesures, preparations, _) = mesures_avec_sommet();
    let calage = preparations.calage();
    mesures.poser_sommet(calage, "a", 0, 1.0);
    mesures.actualiser(&preparations);
    mesures.regler_pied(calage, "a", 1.8);
    mesures.actualiser(&preparations);
    // Le pied monte à 0,95 m : le sommet (à 1 m) reste 5 cm au-dessus de lui.
    let sommet = longueur_du_sommet(&mesures, calage);
    assert!((sommet - ECART_CURSEURS).abs() < 1e-3, "{sommet}");
    // Vers le bas, la borne est −2 m de la verticale actuelle : le pied passe de 0,95 à −1,05 m.
    mesures.regler_pied(calage, "a", -9.0);
    mesures.actualiser(&preparations);
    let sommet = longueur_du_sommet(&mesures, calage);
    assert!((sommet - 2.05).abs() < 0.01, "{sommet}");
}

#[test]
fn une_visee_par_photo_et_remplacement_avant_le_sommet() {
    let [a, b, _] = photos();
    let mut mesures = Mesures::default();
    assert!(mesures.poser_visee(&a, viser_objet(&a, 0.0)));
    let autre = Direction {
        cap: 10.0,
        elevation: -5.0,
    };
    assert!(mesures.poser_visee(&a, autre));
    let courante = mesures.courante().unwrap();
    assert_eq!(courante.saisie.visees.len(), 1);
    assert_eq!(courante.visee("a").unwrap().direction, autre);
    assert!(mesures.poser_visee(&b, viser_objet(&b, 0.0)));
    assert_eq!(mesures.courante().unwrap().saisie.visees.len(), 2);
}

#[test]
fn la_visee_de_droite_remplace_une_visee_refusee_en_un_seul_geste() {
    let [a, b, c] = photos();
    let preparations = Preparations::default();
    let mut mesures = Mesures::default();
    assert!(!mesures.poser_visee_de_droite(&b, viser_objet(&b, 0.0), 1));
    mesures.poser_visee(&a, viser_objet(&a, 0.0));
    assert!(!mesures.poser_visee_de_droite(&a, viser_objet(&a, 0.0), 1));
    // Une visée parallèle à la première : refusée par la triangulation.
    mesures.poser_visee_de_droite(&b, viser_objet(&a, 0.0), 1);
    mesures.actualiser(&preparations);
    assert!(mesures.courante().unwrap().calcul.triangulation.is_err());
    let avant = mesures.courante().unwrap().saisie.clone();
    let gestes = mesures.historique.nombre();
    assert!(mesures.poser_visee_de_droite(&c, viser_objet(&c, 0.0), 1));
    mesures.actualiser(&preparations);
    let courante = mesures.courante().unwrap();
    let photos: Vec<_> = courante
        .saisie
        .visees
        .iter()
        .map(|v| v.fiche.id.as_str())
        .collect();
    assert_eq!(photos, ["a", "c"]);
    assert!(courante.calcul.triangulation.is_ok());
    assert_eq!(mesures.historique.nombre(), gestes + 1);
    mesures.annuler();
    assert_eq!(mesures.courante().unwrap().saisie, avant);
}

#[test]
fn remplacer_la_visee_efface_le_pied_de_mesure() {
    let [a, b, _] = photos();
    let preparations = Preparations::default();
    let mut mesures = Mesures::default();
    mesures.poser_visee(&a, viser_objet(&a, 0.0));
    mesures.poser_visee(&b, viser_objet(&b, 0.0));
    mesures.actualiser(&preparations);
    mesures.regler_pied(preparations.calage(), "a", 0.4);
    assert!(
        mesures
            .courante()
            .unwrap()
            .visee("a")
            .unwrap()
            .pied
            .is_some()
    );
    mesures.poser_visee(&a, viser_objet(&a, 0.1));
    assert!(
        mesures
            .courante()
            .unwrap()
            .visee("a")
            .unwrap()
            .pied
            .is_none()
    );
}

#[test]
fn un_clic_sur_une_photo_visee_est_sans_effet_apres_le_sommet() {
    let (mut mesures, _, [a, _, _]) = mesures_avec_sommet();
    let avant = mesures.courante().unwrap().saisie.clone();
    let historique = mesures.historique.nombre();
    let ailleurs = Direction {
        cap: 1.0,
        elevation: -1.0,
    };
    assert!(!mesures.poser_visee(&a, ailleurs));
    assert_eq!(mesures.courante().unwrap().saisie, avant);
    assert_eq!(
        mesures.historique.nombre(),
        historique,
        "pas de geste à défaire"
    );
}

#[test]
fn une_nouvelle_visee_sur_une_autre_photo_s_ajoute_apres_le_sommet() {
    let (mut mesures, preparations, [_, _, c]) = mesures_avec_sommet();
    assert!(mesures.poser_visee(&c, viser_objet(&c, 0.0)));
    mesures.actualiser(&preparations);
    assert_eq!(mesures.courante().unwrap().saisie.visees.len(), 3);
    assert_eq!(mesures.courante().unwrap().saisie.sommets.len(), 1);
}

#[test]
fn annuler_defait_chaque_type_de_geste() {
    let [a, b, _] = photos();
    let preparations = Preparations::default();
    let calage = preparations.calage();
    let mut mesures = Mesures::default();
    assert!(!mesures.peut_annuler());
    // Visée posée, puis remplacée.
    let pose = viser_objet(&a, 0.0);
    mesures.poser_visee(&a, pose);
    mesures.poser_visee(
        &a,
        Direction {
            cap: 3.0,
            elevation: -3.0,
        },
    );
    mesures.annuler();
    assert_eq!(
        mesures.courante().unwrap().visee("a").unwrap().direction,
        pose
    );
    mesures.annuler();
    assert!(mesures.liste().is_empty());
    // Sommet et pied.
    mesures.poser_visee(&a, pose);
    mesures.poser_visee(&b, viser_objet(&b, 0.0));
    mesures.actualiser(&preparations);
    let deux_visees = mesures.courante().unwrap().saisie.clone();
    mesures.poser_sommet(calage, "a", 0, 3.0);
    mesures.annuler();
    assert_eq!(mesures.courante().unwrap().saisie, deux_visees);
    mesures.actualiser(&preparations);
    mesures.regler_pied(calage, "a", 0.4);
    assert_ne!(mesures.courante().unwrap().saisie, deux_visees);
    mesures.annuler();
    assert_eq!(mesures.courante().unwrap().saisie, deux_visees);
    // Nouvelle mesure, puis suppression.
    assert!(mesures.nouvelle_mesure());
    assert_eq!(mesures.liste().len(), 2);
    mesures.annuler();
    assert_eq!(mesures.liste().len(), 1);
    mesures.supprimer(0);
    assert!(mesures.liste().is_empty());
    mesures.annuler();
    assert_eq!(mesures.courante().unwrap().saisie, deux_visees);
}

#[test]
fn annuler_et_refaire_gardent_le_sol_lu_des_mesures() {
    let [a, _, _] = photos();
    let mut mesures = Mesures::default();
    mesures.poser_visee(&a, viser_objet(&a, 0.0));
    let sol = SolAuPoint {
        position: lieu(6.0, 25.0),
        sol: AltitudeSol::lidar(250.0),
    };
    mesures.mesures[0].sol_lu = Some(sol);
    mesures.nouvelle_mesure();
    mesures.annuler();
    assert_eq!(mesures.mesures[0].sol_lu, Some(sol));
    mesures.refaire();
    assert_eq!(mesures.mesures[0].sol_lu, Some(sol));
}

#[test]
fn les_mesures_se_nomment_hauteur_n_et_la_nouvelle_est_refusee_si_la_courante_est_vide() {
    let [a, _, _] = photos();
    let mut mesures = Mesures::default();
    assert!(!mesures.nouvelle_mesure());
    mesures.poser_visee(&a, viser_objet(&a, 0.0));
    assert_eq!(mesures.courante().unwrap().saisie.nom, "Hauteur 1");
    assert!(mesures.nouvelle_mesure());
    assert_eq!(mesures.courante().unwrap().saisie.nom, "Hauteur 2");
    assert!(!mesures.nouvelle_mesure(), "la nouvelle est encore vide");
    mesures.poser_visee(&a, viser_objet(&a, 0.0));
    assert!(mesures.nouvelle_mesure());
    assert_eq!(mesures.courante().unwrap().saisie.nom, "Hauteur 3");
}

#[test]
fn supprimer_ajuste_la_mesure_courante() {
    let [a, _, _] = photos();
    let mut mesures = Mesures::default();
    for _ in 0..3 {
        mesures.poser_visee(&a, viser_objet(&a, 0.0));
        mesures.nouvelle_mesure();
    }
    // « Hauteur 4 » est vide et courante (indice 3).
    mesures.supprimer(0);
    assert_eq!(mesures.indice_courante(), Some(2));
    mesures.supprimer(2);
    assert_eq!(mesures.indice_courante(), Some(1));
    mesures.choisir(0);
    assert_eq!(mesures.courante().unwrap().saisie.nom, "Hauteur 2");
}

#[test]
fn le_resultat_se_recalcule_quand_une_inclinaison_arrive() {
    let (mut mesures, mut preparations, _) = mesures_avec_sommet();
    let sans_calage = valeur(&mesures);
    let verticales = Verticales {
        verticale_vraie: verticale_depuis_composantes(3.0, 0.0, 0.0),
        inclinaison: 3.0,
        vers_cap: 0.0,
        dispersion: 0.1,
        nombre_segments: 80,
        sigma: 0.2,
        aretes: 12,
        plus_grand_vide: 90.0,
        sigma_tangage: 0.1,
        sigma_roulis: 0.1,
        raison_fragile: None,
    };
    preparations.donner_verticales("a", 0.0, verticales);
    mesures.marquer_a_recalculer();
    mesures.actualiser(&preparations);
    let avec_calage = valeur(&mesures);
    assert!(
        (avec_calage - sans_calage).abs() > 0.01,
        "{sans_calage} {avec_calage}"
    );
    // Le sommet est resté tel que pointé dans l'image.
    assert_eq!(mesures.courante().unwrap().saisie.sommets.len(), 1);
}

/// Photo de la séquence « seq » au cap 0, roulant sur un sol LiDAR HD de pente `pente` ; `avec_verticales` : calée par
/// ses verticales, qui montrent une caméra penchée de 1° de plus que le sol.
fn calage_de_la_sequence(pente: f64, avec_verticales: bool) -> PhotoCalage {
    PhotoCalage {
        sequence: Some("seq".to_owned()),
        cap: 0.0,
        verticales: avec_verticales.then(|| Verticales {
            verticale_vraie: verticale_depuis_composantes(pente + 1.0, 0.0, 0.0),
            inclinaison: pente + 1.0,
            vers_cap: 0.0,
            dispersion: 0.1,
            nombre_segments: 80,
            sigma: 0.12,
            aretes: 12,
            plus_grand_vide: 90.0,
            sigma_tangage: 0.1,
            sigma_roulis: 0.1,
            raison_fragile: None,
        }),
        verticales_elargies: None,
        sol: Some(SolVehicule {
            pente,
            devers: 0.0,
            source: SourceSol::LidarHd,
        }),
        relief: None,
    }
}

/// Hauteur mesurée hors d'un pont sur deux photos calées par le LiDAR : elle ne change pas quand on affiche ensuite
/// une photo posée sur un tablier, ni quand on coche « Sur un pont » pour une autre mesure.
#[test]
fn une_hauteur_ne_depend_pas_du_pont_de_la_photo_affichee() {
    let contexte = Context::default();
    let client = Arc::new(ClientWeb::new(crate::APPLICATION, None));
    let (mesures, mut preparations, [a, b, c]) = mesures_avec_sommet();
    for (id, pente) in [("p0", 2.0), ("p1", -1.0), ("p2", 4.0), ("p3", 0.0)] {
        preparations.donner_calage(id, calage_de_la_sequence(pente, true));
    }
    for id in ["a", "b"] {
        preparations.donner_calage(id, calage_de_la_sequence(3.0, false));
    }
    let mut session = SessionHauteur {
        mesures,
        preparations,
        ..SessionHauteur::default()
    };
    let valeur_apres = |session: &mut SessionHauteur| {
        session.mesures.marquer_a_recalculer();
        session.avancer(&contexte, &client, None);
        valeur(&session.mesures)
    };
    session
        .preparations
        .poser_sur_un_pont_automatique("a", Some(false));
    let hors_du_pont = valeur_apres(&mut session);

    session
        .preparations
        .poser_sur_un_pont_automatique("ailleurs", Some(true));
    assert!(session.preparations.sur_un_pont("ailleurs"));
    assert_eq!(valeur_apres(&mut session), hors_du_pont);

    session
        .preparations
        .poser_sur_un_pont_automatique("ailleurs", Some(false));
    session.mesures.nouvelle_mesure();
    session.preparations.definir_sur_un_pont(true, &[&c.id]);
    session.mesures.poser_visee(&c, viser_objet(&c, 0.0));
    session.mesures.choisir(0);
    assert_eq!(valeur_apres(&mut session), hors_du_pont);
    assert!(session.preparations.sur_un_pont(&c.id));

    // Le cas compte bien : cochée pour cette mesure, la case écarte le LiDAR et change la valeur.
    session
        .preparations
        .definir_sur_un_pont(true, &[&a.id, &b.id]);
    let sur_le_pont = valeur_apres(&mut session);
    assert!(
        (sur_le_pont - hors_du_pont).abs() > 0.01,
        "{hors_du_pont} {sur_le_pont}"
    );
}

#[test]
fn une_seule_visee_ne_donne_pas_de_hauteur() {
    let [a, _, _] = photos();
    let preparations = Preparations::default();
    let mut mesures = Mesures::default();
    mesures.poser_visee(&a, viser_objet(&a, 0.0));
    mesures.actualiser(&preparations);
    let mesure = mesures.courante().unwrap();
    assert!(mesure.calcul.verticales.is_empty());
    assert_eq!(mesure.resume(), "1 visée : il en manque une");
    assert!(!mesures.poser_sommet(preparations.calage(), "a", 0, 2.0));
}

#[test]
fn la_trace_d_une_visee_passe_par_l_objet_vu_d_une_autre_photo() {
    let [a, _, c] = photos();
    let preparations = Preparations::default();
    let mut mesures = Mesures::default();
    mesures.poser_visee(&a, viser_objet(&a, 0.0));
    let traces = mesures.traces_dans(&preparations, &c);
    assert_eq!(traces.len(), 1);
    let objet = viser_objet(&c, 0.0);
    // La trace (40 points) enjambe le cap de l'objet : deux points consécutifs l'encadrent.
    let encadre = traces[0]
        .windows(2)
        .any(|p| (p[0].cap - objet.cap) * (p[1].cap - objet.cap) <= 0.0);
    assert!(encadre, "{objet:?} {:?}", traces[0]);
    // Une photo qui porte déjà une visée n'a pas de trace.
    assert!(mesures.traces_dans(&preparations, &a).is_empty());
}

#[test]
fn la_trace_se_limite_a_la_zone_du_pied() {
    let [a, _, _] = photos();
    let preparations = Preparations::default();
    let bornes = |altitude| {
        let visee = VisePhoto {
            direction: viser_objet(&a, altitude),
            fiche: a.clone(),
            pied: None,
            axe: 0.0,
        };
        let distances = distances_de_la_trace(&visee, &preparations);
        (distances[0], distances[TRACE_POINTS - 1])
    };
    let pied = PIED.0.hypot(PIED.1);
    let (debut, fin) = bornes(0.0);
    assert!(debut > 0.8 * pied && debut < pied, "{debut}");
    assert!(fin > pied && fin < 1.15 * pied, "{fin}");
    // Visée au-dessus de l'horizon : le pied ne s'estime pas, la trace reste entière.
    let (debut, fin) = bornes(CAMERA + 1.0);
    assert!((debut - TRACE_DISTANCE_MIN).abs() < 1e-9);
    assert!((fin - TRACE_DISTANCE_MAX).abs() < 1e-9);
}

#[test]
fn un_cran_de_molette_vaut_un_pixel_de_la_photo_hd() {
    let (mesures, preparations, _) = mesures_avec_sommet();
    let calage = preparations.calage();
    let verticale = mesures.courante().unwrap().calcul.verticale("a").unwrap();
    let metres = metres_par_pixel_hd(calage, verticale, 5760.0);
    // Au pied, d(élévation)/dh = cos²(e) / d.
    let e = verticale.pied.elevation.to_radians();
    let attendu = std::f64::consts::TAU / 5760.0 * verticale.distance / e.cos().powi(2);
    assert!((metres / attendu - 1.0).abs() < 0.01, "{metres} {attendu}");
}

#[test]
fn le_resume_donne_la_hauteur_et_son_incertitude() {
    let (mesures, _, _) = mesures_avec_sommet();
    let texte = mesures.courante().unwrap().resume();
    assert!(texte.starts_with("4,00 m"), "{texte}");
}

#[test]
fn la_vue_se_tourne_vers_le_point_triangule_puis_vers_le_pied_suppose() {
    let (mut mesures, preparations, _) = mesures_avec_sommet();
    let arrivee = photo("d", 3.0, 4.0);
    let vers = mesures
        .regard_vers_objet(&preparations, &arrivee)
        .expect("point triangulé");
    let attendu = viser_objet(&arrivee, 0.0);
    assert!((vers.cap - attendu.cap).abs() < 0.1, "{vers:?} {attendu:?}");
    assert!(vers.elevation < 0.0);
    // Une seule visée : le pied est supposé au sol plat, sur la visée.
    mesures.supprimer(0);
    let [a, _, _] = photos();
    mesures.poser_visee(&a, viser_objet(&a, 0.0));
    mesures.actualiser(&preparations);
    let vers = mesures
        .regard_vers_objet(&preparations, &arrivee)
        .expect("pied supposé");
    assert!((vers.cap - attendu.cap).abs() < 3.0, "{vers:?} {attendu:?}");
    // Sans visée, rien à regarder.
    mesures.supprimer(0);
    assert!(mesures.regard_vers_objet(&preparations, &arrivee).is_none());
}

// -- Droite inclinée -------------------------------------------------------------------------------------------

fn axe_de(mesures: &Mesures, photo: &str) -> f64 {
    mesures.courante().unwrap().visee(photo).unwrap().axe
}

/// Direction brute, depuis `depuis`, du sommet d'un objet de `longueur` m penché de `axe`° vers la droite vue de
/// `depuis` (pied en `PIED`), par géométrie directe : indépendante des fonctions de la droite.
fn viser_objet_penche(depuis: &Photo, longueur: f64, axe: f64) -> Direction {
    let pied = vers_local(lieu(PIED.0, PIED.1), depuis.position);
    let norme = pied.est.hypot(pied.nord);
    let (droite_est, droite_nord) = (pied.nord / norme, -pied.est / norme);
    let lateral = longueur * axe.to_radians().sin();
    let (est, nord) = (
        pied.est + lateral * droite_est,
        pied.nord + lateral * droite_nord,
    );
    Direction {
        cap: est.atan2(nord).to_degrees().rem_euclid(360.0),
        elevation: (longueur * axe.to_radians().cos() - CAMERA)
            .atan2(est.hypot(nord))
            .to_degrees(),
    }
}

/// Deux photos visées, droite de « a » inclinée de `axe`°, sommet de « a » posé sur un objet de 4 m penché de même.
fn mesures_avec_objet_penche(axe: f64) -> (Mesures, Preparations) {
    let [a, b, _] = photos();
    let preparations = Preparations::default();
    let mut mesures = Mesures::default();
    mesures.poser_visee(&a, viser_objet(&a, 0.0));
    mesures.poser_visee(&b, viser_objet(&b, 0.0));
    mesures.actualiser(&preparations);
    mesures.incliner_droite(preparations.calage(), "a", axe, true);
    mesures.mesures[0].saisie.sommets = vec![Sommet {
        photo: "a".to_owned(),
        direction: viser_objet_penche(&a, HAUTEUR, axe),
    }];
    mesures.marquer_a_recalculer();
    mesures.actualiser(&preparations);
    (mesures, preparations)
}

#[test]
fn un_objet_penche_se_mesure_le_long_de_la_droite_inclinee() {
    for axe in [-10.0, 10.0] {
        let (mesures, preparations) = mesures_avec_objet_penche(axe);
        assert!(
            (valeur(&mesures) - HAUTEUR).abs() < 0.01,
            "axe {axe} : {}",
            valeur(&mesures)
        );
        let longueur = longueur_du_sommet(&mesures, preparations.calage());
        assert!((longueur - HAUTEUR).abs() < 0.01, "{longueur}");
    }
}

#[test]
fn pivoter_garde_la_longueur() {
    let (mut mesures, preparations, _) = mesures_avec_sommet();
    let calage = preparations.calage();
    for axe in [20.0, -30.0, 0.0] {
        assert!(mesures.incliner_droite(calage, "a", axe, true));
        mesures.actualiser(&preparations);
        assert!((valeur(&mesures) - HAUTEUR).abs() < 0.01, "axe {axe}");
        let longueur = longueur_du_sommet(&mesures, calage);
        assert!((longueur - HAUTEUR).abs() < 1e-6, "axe {axe} : {longueur}");
        assert_eq!(axe_de(&mesures, "a"), axe);
    }
}

#[test]
fn l_inclinaison_est_bornee_a_45_degres() {
    let (mut mesures, preparations, _) = mesures_avec_sommet();
    mesures.incliner_droite(preparations.calage(), "a", 80.0, true);
    assert_eq!(axe_de(&mesures, "a"), AXE_MAX);
    mesures.incliner_droite(preparations.calage(), "a", -80.0, true);
    assert_eq!(axe_de(&mesures, "a"), -AXE_MAX);
}

#[test]
fn un_seul_annuler_defait_tout_un_glisser() {
    let (mut mesures, preparations, _) = mesures_avec_sommet();
    let calage = preparations.calage();
    let avant = mesures.courante().unwrap().saisie.clone();
    let historique = mesures.historique.nombre();
    for (axe, nouveau) in [(4.0, true), (9.0, false), (15.0, false), (21.0, false)] {
        mesures.incliner_droite(calage, "a", axe, nouveau);
        mesures.actualiser(&preparations);
    }
    assert_eq!(mesures.historique.nombre(), historique + 1);
    mesures.annuler();
    mesures.actualiser(&preparations);
    assert_eq!(mesures.courante().unwrap().saisie, avant);
    assert_eq!(axe_de(&mesures, "a"), 0.0);
}

#[test]
fn pivoter_ne_change_ni_le_point_ni_les_distances_ni_les_autres_photos() {
    let (mut mesures, preparations, _) = mesures_avec_sommet();
    let avant = point_et_distances(&mesures);
    let visee_b = mesures.courante().unwrap().visee("b").unwrap().clone();
    mesures.incliner_droite(preparations.calage(), "a", 25.0, true);
    mesures.actualiser(&preparations);
    assert_eq!(point_et_distances(&mesures), avant);
    assert_eq!(mesures.courante().unwrap().visee("b").unwrap(), &visee_b);
    assert_eq!(
        mesures
            .courante()
            .unwrap()
            .calcul
            .verticale("b")
            .unwrap()
            .axe,
        0.0
    );
}

#[test]
fn pivoter_ne_touche_pas_une_autre_mesure_de_la_meme_photo() {
    let (mut mesures, preparations, [a, b, _]) = mesures_avec_sommet();
    let premiere = mesures.courante().unwrap().saisie.clone();
    assert!(mesures.nouvelle_mesure());
    let autre_pied = (-3.0, 20.0);
    mesures.poser_visee(&a, viser_point(&a, autre_pied, 0.0));
    mesures.poser_visee(&b, viser_point(&b, autre_pied, 0.0));
    mesures.actualiser(&preparations);
    assert!(mesures.incliner_droite(preparations.calage(), "a", 12.0, true));
    assert_eq!(mesures.liste()[0].saisie, premiere);
    assert_eq!(mesures.liste()[1].visee("a").unwrap().axe, 12.0);
}

#[test]
fn sans_droite_sur_la_photo_il_n_y_a_rien_a_incliner() {
    let (mut mesures, preparations, _) = mesures_avec_sommet();
    let avant = mesures.courante().unwrap().saisie.clone();
    let historique = mesures.historique.nombre();
    assert!(!mesures.incliner_droite(preparations.calage(), "c", 10.0, true));
    assert_eq!(mesures.courante().unwrap().saisie, avant);
    assert_eq!(mesures.historique.nombre(), historique);
    assert!(!Mesures::default().incliner_droite(preparations.calage(), "a", 10.0, true));
}

/// Un pied remonté de 50 cm sur la droite inclinée raccourcit la longueur de 50 cm, et non la hauteur.
#[test]
fn regler_le_pied_apres_avoir_incline_raccourcit_la_longueur_le_long_de_la_droite() {
    let (mut mesures, preparations) = mesures_avec_objet_penche(15.0);
    mesures.regler_pied(preparations.calage(), "a", 0.5);
    mesures.actualiser(&preparations);
    let h = valeur(&mesures);
    assert!((h - (HAUTEUR - 0.5)).abs() < 0.02, "{h}");
}

#[test]
fn une_visee_remplacee_remet_la_droite_a_la_verticale() {
    let [a, b, _] = photos();
    let preparations = Preparations::default();
    let mut mesures = Mesures::default();
    mesures.poser_visee(&a, viser_objet(&a, 0.0));
    mesures.poser_visee(&b, viser_objet(&b, 0.0));
    mesures.actualiser(&preparations);
    mesures.incliner_droite(preparations.calage(), "a", 20.0, true);
    mesures.incliner_droite(preparations.calage(), "b", -8.0, true);
    mesures.poser_visee(&a, viser_objet(&a, 0.1));
    assert_eq!(axe_de(&mesures, "a"), 0.0);
    assert_eq!(axe_de(&mesures, "b"), -8.0);
}

#[test]
fn l_axe_qui_compte_est_celui_de_la_photo_du_sommet_sinon_de_la_photo_affichee() {
    let [a, b, _] = photos();
    let preparations = Preparations::default();
    let mut mesures = Mesures::default();
    mesures.poser_visee(&a, viser_objet(&a, 0.0));
    mesures.poser_visee(&b, viser_objet(&b, 0.0));
    mesures.actualiser(&preparations);
    let calage = preparations.calage();
    mesures.incliner_droite(calage, "a", 7.0, true);
    mesures.incliner_droite(calage, "b", -3.0, true);
    // Sans sommet : celui de la photo affichée.
    let mesure = mesures.courante().unwrap();
    assert_eq!(mesure.axe_qui_compte("a"), 7.0);
    assert_eq!(mesure.axe_qui_compte("b"), -3.0);
    // Sommet posé depuis « a » : celui de « a », quelle que soit la photo affichée.
    mesures.poser_sommet(calage, "a", 0, HAUTEUR);
    assert_eq!(mesures.courante().unwrap().axe_qui_compte("b"), 7.0);
}

// -- Plusieurs sommets -----------------------------------------------------------------------------------------

const BAS: f64 = 1.5;

/// Mesure à deux photos dont « a » porte un sommet à 4 m, puis un second sommet à `BAS` m posé depuis `photo`.
fn mesures_avec_deux_sommets(photo: &str) -> (Mesures, Preparations) {
    let (mut mesures, preparations, _) = mesures_avec_sommet();
    assert!(mesures.ajouter_sommet());
    assert!(mesures.poser_sommet(preparations.calage(), photo, 1, BAS));
    mesures.actualiser(&preparations);
    (mesures, preparations)
}

type Ecarts = [Option<Result<Hauteur, ErreurHauteur>>];

fn resultats(mesures: &Mesures) -> (&[SommetCalcule], &Ecarts) {
    let calcul = &mesures.courante().unwrap().calcul;
    (&calcul.sommets, &calcul.ecarts)
}

fn ecart_accepte(mesures: &Mesures) -> Hauteur {
    let (_, ecarts) = resultats(mesures);
    ecarts[0]
        .clone()
        .expect("écart calculé")
        .expect("écart accepté")
}

fn hauteur_acceptee(sommet: &SommetCalcule) -> Hauteur {
    sommet.hauteur.clone().expect("hauteur acceptée")
}

#[test]
fn deux_sommets_de_la_meme_photo_donnent_les_hauteurs_et_l_ecart_a_un_millimetre() {
    let (mesures, _) = mesures_avec_deux_sommets("a");
    let (sommets, ecarts) = resultats(&mesures);
    assert_eq!(sommets.len(), 2);
    assert_eq!(ecarts.len(), 1);
    let (bas, haut) = (hauteur_acceptee(&sommets[0]), hauteur_acceptee(&sommets[1]));
    assert!((bas.valeur - BAS).abs() < TOLERANCE, "{}", bas.valeur);
    assert!((haut.valeur - HAUTEUR).abs() < TOLERANCE, "{}", haut.valeur);
    let ecart = ecart_accepte(&mesures);
    assert!(
        (ecart.valeur - (HAUTEUR - BAS)).abs() < TOLERANCE,
        "{}",
        ecart.valeur
    );
}

/// Les deux sommets partagent l'erreur de distance : l'écart est plus précis que la somme quadratique.
#[test]
fn l_incertitude_de_l_ecart_de_la_meme_photo_est_celle_d_un_mesurer_avec_le_bas_comme_pied() {
    let (mesures, preparations) = mesures_avec_deux_sommets("a");
    let (sommets, _) = resultats(&mesures);
    let ecart = ecart_accepte(&mesures);
    let (bas, haut) = (hauteur_acceptee(&sommets[0]), hauteur_acceptee(&sommets[1]));
    let incertitude = ecart.incertitude.expect("incertitude de l'écart");
    let quadratique = bas.incertitude.unwrap().hypot(haut.incertitude.unwrap());
    assert!(incertitude < quadratique, "{incertitude} {quadratique}");
    // Même calcul, fait directement.
    let mesure = mesures.courante().unwrap();
    let calage = preparations.calage();
    let t = mesure.calcul.triangulation.as_ref().unwrap();
    let direction = |i: usize| redresse(calage, "a", mesure.saisie.sommets[i].direction);
    let sigma = calage.inclinaison("a").map_or(NON_CALEE, |i| i.sigma);
    let direct = mesurer(
        mesure.visee("a").unwrap().fiche.position,
        direction(1),
        direction(0),
        t.position,
        t.incertitude_relative,
        sigma,
        0.0,
    )
    .expect("mesure directe");
    assert_eq!(Some(incertitude), direct.incertitude);
}

#[test]
fn sur_une_droite_inclinee_l_ecart_est_la_difference_des_longueurs() {
    let (mut mesures, preparations) = mesures_avec_objet_penche(10.0);
    let calage = preparations.calage();
    assert!(mesures.ajouter_sommet());
    assert!(mesures.poser_sommet(calage, "a", 1, BAS));
    mesures.actualiser(&preparations);
    let longueurs = mesures.courante().unwrap().longueurs_des_sommets(calage);
    let ecart = ecart_accepte(&mesures);
    assert!(
        (ecart.valeur - (longueurs[0] - longueurs[1])).abs() < 0.01,
        "{} {longueurs:?}",
        ecart.valeur
    );
    assert!((ecart.valeur - (HAUTEUR - BAS)).abs() < 0.01);
}

#[test]
fn deux_sommets_de_photos_differentes_composent_leurs_incertitudes_en_quadrature() {
    let (mesures, _) = mesures_avec_deux_sommets("b");
    let (sommets, _) = resultats(&mesures);
    let (bas, haut) = (hauteur_acceptee(&sommets[0]), hauteur_acceptee(&sommets[1]));
    let ecart = ecart_accepte(&mesures);
    assert!((ecart.valeur - (haut.valeur - bas.valeur)).abs() < 1e-12);
    let attendu = bas.incertitude.unwrap().hypot(haut.incertitude.unwrap());
    assert_eq!(ecart.incertitude, Some(attendu));
    assert!((ecart.valeur - (HAUTEUR - BAS)).abs() < 0.01);
}

#[test]
fn un_ecart_de_photos_differentes_trop_imprecis_est_refuse() {
    let bas = Hauteur {
        valeur: 1.0,
        incertitude: Some(0.5),
        distance: 10.0,
    };
    let haut = Hauteur {
        valeur: 1.2,
        incertitude: Some(0.5),
        distance: 10.0,
    };
    let valeur = 0.2;
    assert!(matches!(
        ecart_entre_photos(&bas, &haut, valeur),
        Err(ErreurHauteur::TropImprecise { .. })
    ));
    let sans = Hauteur {
        incertitude: None,
        ..haut
    };
    let accepte = ecart_entre_photos(&bas, &sans, valeur).expect("sans incertitude, pas de refus");
    assert_eq!(accepte.incertitude, None);
}

#[test]
fn les_sommets_se_numerotent_du_bas_vers_le_haut_quel_que_soit_l_ordre_de_pose() {
    // Le haut est posé d'abord, le bas ensuite.
    let (mesures, _) = mesures_avec_deux_sommets("a");
    let details = mesures.courante().unwrap().details();
    let sommets: Vec<_> = details.iter().map(|d| (d.nom.as_str(), d.sommet)).collect();
    assert_eq!(
        sommets,
        [
            ("Sommet 1", Some(1)),
            ("Sommet 2", Some(0)),
            ("Écart 1–2", None)
        ]
    );
    // Le bas est posé d'abord, puis le curseur en attente passe au-dessus.
    let (mut mesures, preparations, _) = mesures_avec_sommet();
    let calage = preparations.calage();
    assert!(mesures.poser_sommet(calage, "a", 0, BAS));
    assert!(mesures.ajouter_sommet());
    mesures.actualiser(&preparations);
    assert!(mesures.poser_sommet(calage, "a", 1, HAUTEUR));
    mesures.actualiser(&preparations);
    let (calcules, _) = resultats(&mesures);
    let indices: Vec<_> = calcules.iter().map(|s| s.indice).collect();
    assert_eq!(indices, [0, 1]);
    assert!(hauteur_acceptee(&calcules[0]).valeur < hauteur_acceptee(&calcules[1]).valeur);
}

#[test]
fn le_curseur_ajoute_attend_a_mi_hauteur_du_plus_bas_sommet() {
    let (mut mesures, preparations, _) = mesures_avec_sommet();
    let calage = preparations.calage();
    let mesure = |m: &Mesures| m.courante().unwrap().hauteur_du_curseur_en_attente(calage);
    // Le premier sommet est posé : plus de curseur en attente, jusqu'à l'ajout.
    assert_eq!(mesure(&mesures), None);
    assert!(mesures.ajouter_sommet());
    let attente = mesure(&mesures).expect("curseur en attente");
    assert!((attente - HAUTEUR / 2.0).abs() < 1e-6, "{attente}");
    // Sans sommet posé, il attend à 2 m.
    let mut vide = Mesures::default();
    let [a, b, _] = photos();
    vide.poser_visee(&a, viser_objet(&a, 0.0));
    vide.poser_visee(&b, viser_objet(&b, 0.0));
    assert_eq!(mesure(&vide), Some(SOMMET_ATTENTE));
}

#[test]
fn le_curseur_en_attente_au_dessous_d_un_sommet_bas_reste_permis() {
    let (mut mesures, preparations, _) = mesures_avec_sommet();
    let calage = preparations.calage();
    mesures.poser_sommet(calage, "a", 0, 0.06);
    mesures.ajouter_sommet();
    let attente = mesures
        .courante()
        .unwrap()
        .hauteur_du_curseur_en_attente(calage)
        .unwrap();
    // La moitié (0,03 m) est sous le minimum et trop près du sommet : la place libre est au-dessus.
    assert!((attente - 0.11).abs() < 1e-6, "{attente}");
}

#[test]
fn ajouter_un_sommet_demande_un_sommet_pose_et_un_seul_curseur_en_attente() {
    let [a, b, _] = photos();
    let preparations = Preparations::default();
    let mut mesures = Mesures::default();
    assert!(!mesures.ajouter_sommet(), "pas de mesure");
    mesures.poser_visee(&a, viser_objet(&a, 0.0));
    mesures.poser_visee(&b, viser_objet(&b, 0.0));
    mesures.actualiser(&preparations);
    assert!(!mesures.ajouter_sommet(), "aucun sommet posé");
    assert!(mesures.poser_sommet(preparations.calage(), "a", 0, HAUTEUR));
    let historique = mesures.historique.nombre();
    assert!(mesures.ajouter_sommet());
    assert!(mesures.courante().unwrap().saisie.ajout);
    assert_eq!(mesures.historique.nombre(), historique + 1);
    assert!(!mesures.ajouter_sommet(), "un curseur attend déjà");
    assert_eq!(
        mesures.historique.nombre(),
        historique + 1,
        "rien de mémorisé"
    );
}

#[test]
fn poser_un_sommet_remplace_ajoute_ou_refuse_selon_l_indice() {
    let (mut mesures, preparations, _) = mesures_avec_sommet();
    let calage = preparations.calage();
    let historique = mesures.historique.nombre();
    // Sans curseur en attente, l'indice du nombre de sommets ne désigne rien ; un indice au-delà non plus.
    assert!(!mesures.poser_sommet(calage, "a", 1, 2.0));
    assert!(!mesures.poser_sommet(calage, "a", 7, 2.0));
    assert!(!mesures.poser_sommet(calage, "c", 0, 2.0), "pas de droite");
    assert_eq!(mesures.historique.nombre(), historique);
    assert_eq!(mesures.courante().unwrap().saisie.sommets.len(), 1);
    // Remplacer le sommet posé.
    assert!(mesures.poser_sommet(calage, "a", 0, 3.0));
    assert_eq!(mesures.courante().unwrap().saisie.sommets.len(), 1);
    // Ajouter : le curseur en attente est consommé.
    mesures.ajouter_sommet();
    assert!(mesures.poser_sommet(calage, "a", 1, 1.0));
    let saisie = &mesures.courante().unwrap().saisie;
    assert_eq!(saisie.sommets.len(), 2);
    assert!(!saisie.ajout);
}

#[test]
fn un_sommet_pose_ne_croise_pas_ses_voisins() {
    let (mut mesures, preparations) = mesures_avec_deux_sommets("a");
    let calage = preparations.calage();
    // Le sommet bas (indice 1, à 1,5 m) monte au plus à 5 cm sous le haut (indice 0, à 4 m).
    assert!(mesures.poser_sommet(calage, "a", 1, 9.0));
    let longueurs = mesures.courante().unwrap().longueurs_des_sommets(calage);
    assert!((longueurs[0] - HAUTEUR).abs() < 1e-6);
    assert!(
        (longueurs[1] - (HAUTEUR - ECART_CURSEURS)).abs() < 1e-6,
        "{longueurs:?}"
    );
}

#[test]
fn supprimer_un_sommet_le_retire_et_s_annule() {
    let (mut mesures, preparations) = mesures_avec_deux_sommets("a");
    let avant = mesures.courante().unwrap().saisie.clone();
    let courante = mesures.indice_courante();
    assert!(mesures.supprimer_sommet(0, 1));
    mesures.actualiser(&preparations);
    let mesure = mesures.courante().unwrap();
    assert_eq!(mesure.saisie.sommets, avant.sommets[..1]);
    assert_eq!(mesure.calcul.sommets.len(), 1);
    assert!(mesure.calcul.ecarts.is_empty());
    assert!(
        mesure.details().is_empty(),
        "un seul sommet : pas de détail"
    );
    assert_eq!(mesures.indice_courante(), courante);
    mesures.annuler();
    assert_eq!(mesures.courante().unwrap().saisie, avant);
    // Un indice qui ne désigne rien, ou une mesure absente.
    let historique = mesures.historique.nombre();
    assert!(!mesures.supprimer_sommet(0, 2));
    assert!(!mesures.supprimer_sommet(5, 0));
    assert_eq!(mesures.historique.nombre(), historique);
}

#[test]
fn supprimer_le_curseur_en_attente_ou_le_dernier_sommet_efface_l_ajout() {
    let (mut mesures, _, _) = mesures_avec_sommet();
    mesures.ajouter_sommet();
    assert!(mesures.supprimer_sommet(0, 1), "le curseur en attente");
    let saisie = &mesures.courante().unwrap().saisie;
    assert_eq!((saisie.sommets.len(), saisie.ajout), (1, false));
    // Le dernier sommet, avec un curseur en attente : l'ajout redevient faux (le premier curseur attend).
    mesures.ajouter_sommet();
    assert!(mesures.supprimer_sommet(0, 0));
    let saisie = &mesures.courante().unwrap().saisie;
    assert_eq!((saisie.sommets.len(), saisie.ajout), (0, false));
    assert!(saisie.curseur_en_attente());
    assert!(!mesures.supprimer_sommet(0, 0), "rien à retirer");
}

#[test]
fn le_pied_est_commun_a_tous_les_sommets() {
    let (mut mesures, preparations) = mesures_avec_deux_sommets("a");
    let calage = preparations.calage();
    assert!(mesures.regler_pied(calage, "a", 0.5));
    mesures.actualiser(&preparations);
    let (sommets, _) = resultats(&mesures);
    assert!((hauteur_acceptee(&sommets[0]).valeur - (BAS - 0.5)).abs() < 0.02);
    assert!((hauteur_acceptee(&sommets[1]).valeur - (HAUTEUR - 0.5)).abs() < 0.02);
    // Le pied monte au plus à 5 cm sous le plus bas : 1,45 m, donc le bas est à 0,05 m.
    assert!(mesures.regler_pied(calage, "a", 1.9));
    mesures.actualiser(&preparations);
    let longueurs = mesures.courante().unwrap().longueurs_des_sommets(calage);
    let bas = longueurs.iter().copied().fold(f64::INFINITY, f64::min);
    assert!((bas - ECART_CURSEURS).abs() < 1e-3, "{longueurs:?}");
}

#[test]
fn pivoter_garde_les_longueurs_de_tous_les_sommets_de_la_photo_et_laisse_les_autres() {
    let (mut mesures, preparations) = mesures_avec_deux_sommets("a");
    let calage = preparations.calage();
    mesures.ajouter_sommet();
    assert!(mesures.poser_sommet(calage, "b", 2, 2.5));
    let avant = mesures.courante().unwrap().saisie.sommets.clone();
    let longueurs = mesures.courante().unwrap().longueurs_des_sommets(calage);
    for axe in [20.0, -30.0] {
        assert!(mesures.incliner_droite(calage, "a", axe, true));
        mesures.actualiser(&preparations);
        let apres = mesures.courante().unwrap().longueurs_des_sommets(calage);
        for (i, (avant, apres)) in longueurs.iter().zip(&apres).enumerate() {
            assert!((avant - apres).abs() < 1e-6, "axe {axe}, sommet {i}");
        }
        assert_eq!(
            mesures.courante().unwrap().saisie.sommets[2],
            avant[2],
            "le sommet de « b » ne bouge pas"
        );
    }
}

#[test]
fn les_details_disent_les_sommets_le_curseur_en_attente_et_les_ecarts() {
    let (mut mesures, preparations, _) = mesures_avec_sommet();
    // Un seul curseur : rien à détailler, et le résumé est la valeur du sommet.
    assert!(mesures.courante().unwrap().details().is_empty());
    assert!(mesures.courante().unwrap().resume().starts_with("4,00 m"));
    // Un sommet posé et un curseur en attente : pas d'écart, le résumé garde la valeur du sommet posé.
    mesures.ajouter_sommet();
    let mesure = mesures.courante().unwrap();
    let details = mesure.details();
    assert_eq!(details.len(), 2);
    assert_eq!(details[0].nom, "Sommet 1");
    assert!(
        details[0].texte.starts_with("4,00 m"),
        "{}",
        details[0].texte
    );
    assert_eq!(details[0].sommet, Some(0));
    assert_eq!(
        details[1],
        Detail {
            nom: "Nouveau sommet".to_owned(),
            texte: "à poser".to_owned(),
            sommet: Some(1),
        }
    );
    assert!(mesure.resume().starts_with("4,00 m"), "{}", mesure.resume());
    // Deux sommets posés : le résumé en donne le nombre, le détail l'écart.
    mesures.poser_sommet(preparations.calage(), "a", 1, BAS);
    mesures.actualiser(&preparations);
    let mesure = mesures.courante().unwrap();
    assert_eq!(mesure.resume(), "2 sommets");
    let details = mesure.details();
    assert_eq!(details.len(), 3);
    assert!(
        details[0].texte.starts_with("1,50 m"),
        "{}",
        details[0].texte
    );
    assert!(
        details[1].texte.starts_with("4,00 m"),
        "{}",
        details[1].texte
    );
    assert_eq!(details[2].nom, "Écart 1–2");
    assert!(
        details[2].texte.starts_with("2,50 m"),
        "{}",
        details[2].texte
    );
    assert_eq!(details[2].sommet, None);
}

#[test]
fn un_ecart_dont_un_sommet_est_refuse_n_a_pas_de_ligne() {
    let (mut mesures, _) = mesures_avec_deux_sommets("a");
    let mesure = &mut mesures.mesures[0];
    mesure.calcul.sommets[0].hauteur = Err(ErreurHauteur::SommetSousLePied);
    mesure.calcul.ecarts[0] = None;
    let details = mesure.details();
    let noms: Vec<_> = details.iter().map(|d| d.nom.as_str()).collect();
    assert_eq!(noms, ["Sommet 1", "Sommet 2"]);
    assert_eq!(
        details[0].texte,
        ErreurHauteur::SommetSousLePied.to_string()
    );
}

#[test]
fn annuler_defait_l_ajout_la_pose_et_la_suppression_d_un_sommet() {
    let (mut mesures, preparations, _) = mesures_avec_sommet();
    let calage = preparations.calage();
    let un_sommet = mesures.courante().unwrap().saisie.clone();
    mesures.ajouter_sommet();
    let en_attente = mesures.courante().unwrap().saisie.clone();
    mesures.poser_sommet(calage, "a", 1, BAS);
    let deux = mesures.courante().unwrap().saisie.clone();
    mesures.supprimer_sommet(0, 0);
    mesures.annuler();
    assert_eq!(mesures.courante().unwrap().saisie, deux);
    mesures.annuler();
    assert_eq!(mesures.courante().unwrap().saisie, en_attente);
    mesures.annuler();
    assert_eq!(mesures.courante().unwrap().saisie, un_sommet);
}

#[test]
fn l_axe_qui_compte_est_le_plus_incline_des_photos_des_sommets() {
    let (mut mesures, preparations) = mesures_avec_deux_sommets("b");
    let calage = preparations.calage();
    mesures.incliner_droite(calage, "a", 4.0, true);
    mesures.incliner_droite(calage, "b", -9.0, true);
    let mesure = mesures.courante().unwrap();
    assert_eq!(mesure.axe_qui_compte("a"), -9.0);
    // Sans sommet posé, c'est la photo affichée.
    mesures.supprimer_sommet(0, 1);
    mesures.supprimer_sommet(0, 0);
    assert_eq!(mesures.courante().unwrap().axe_qui_compte("a"), 4.0);
}

#[test]
fn la_photo_a_ouvrir_est_celle_du_premier_sommet_de_la_saisie() {
    let (mesures, _) = mesures_avec_deux_sommets("b");
    assert_eq!(mesures.courante().unwrap().photo_a_ouvrir(), Some("a"));
}

#[test]
fn la_carte_donne_la_hauteur_du_plus_haut_sommet() {
    let (mesures, preparations) = mesures_avec_deux_sommets("a");
    let dessins = mesures.dessins_carte(preparations.calage());
    let textes: Vec<_> = dessins
        .iter()
        .filter_map(|d| match d {
            DessinCarte::Point { texte, .. } => Some(texte.as_str()),
            DessinCarte::Trait { .. } => None,
        })
        .collect();
    assert_eq!(textes, ["4,00 m"]);
}

#[test]
fn un_geste_sur_le_profil_s_annule_d_un_coup() {
    let regle = |bord: f64| {
        let mut recalage = Recalage::default();
        recalage.bords.droit = Some(bord);
        recalage
    };
    let mut mesures = Mesures::default();
    mesures.recaler_le_profil("a", Recalage::default(), 1);
    assert!(!mesures.peut_annuler(), "rien n'a changé");
    mesures.recaler_le_profil("a", regle(3.1), 1);
    mesures.recaler_le_profil("a", regle(3.2), 1);
    mesures.recaler_le_profil("a", regle(4.0), 2);
    mesures.annuler();
    assert_eq!(mesures.recalages().de("a"), regle(3.2));
    mesures.annuler();
    assert!(mesures.recalages().de("a").est_automatique());
    assert!(!mesures.peut_annuler());
    mesures.refaire();
    assert_eq!(mesures.recalages().de("a"), regle(3.2));
}

#[test]
fn annuler_puis_refaire_rend_l_etat() {
    let [a, b, _] = photos();
    let mut mesures = Mesures::default();
    mesures.poser_visee(&a, viser_objet(&a, 0.0));
    mesures.poser_visee(&b, viser_objet(&b, 0.0));
    let complet = mesures.courante().unwrap().saisie.clone();
    assert!(!mesures.peut_refaire());
    mesures.annuler();
    assert!(mesures.peut_refaire());
    assert_eq!(mesures.courante().unwrap().saisie.visees.len(), 1);
    mesures.refaire();
    assert_eq!(mesures.courante().unwrap().saisie, complet);
    assert!(!mesures.peut_refaire());
    assert!(mesures.peut_annuler());
}

#[test]
fn une_modification_apres_annuler_vide_refaire() {
    let [a, b, _] = photos();
    let mut mesures = Mesures::default();
    mesures.poser_visee(&a, viser_objet(&a, 0.0));
    mesures.annuler();
    assert!(mesures.peut_refaire());
    mesures.poser_visee(&b, viser_objet(&b, 0.0));
    assert!(!mesures.peut_refaire());
}

#[test]
fn tout_effacer_s_annule() {
    let [a, _, _] = photos();
    let mut mesures = Mesures::default();
    assert!(!mesures.peut_tout_effacer());
    mesures.poser_visee(&a, viser_objet(&a, 0.0));
    let avant = mesures.courante().unwrap().saisie.clone();
    assert!(mesures.peut_tout_effacer());
    mesures.tout_effacer();
    assert!(mesures.liste().is_empty());
    assert!(!mesures.peut_tout_effacer());
    mesures.annuler();
    assert_eq!(mesures.courante().unwrap().saisie, avant);
    mesures.refaire();
    assert!(mesures.liste().is_empty());
}

fn longueur_de_la_carte() -> MesureCarte {
    MesureCarte {
        nom: String::new(),
        points: Vec::new(),
        resultat: ResultatCarte::Longueur {
            metres: 4.0,
            incertitude: None,
        },
        photo: None,
    }
}

fn surface_de_la_carte() -> MesureCarte {
    MesureCarte {
        resultat: ResultatCarte::Surface {
            aire: 6.0,
            perimetre: 12.0,
        },
        ..longueur_de_la_carte()
    }
}

#[test]
fn les_mesures_de_la_carte_sont_nommees_et_comptees_avec_les_hauteurs() {
    let mut mesures = Mesures::default();
    mesures.ajouter_carte(longueur_de_la_carte());
    mesures.ajouter_carte(surface_de_la_carte());
    mesures.ajouter_carte(longueur_de_la_carte());
    let noms: Vec<_> = mesures.cartes().iter().map(|m| m.nom.as_str()).collect();
    assert_eq!(noms, ["Longueur 1", "Surface 1", "Longueur 2"]);
    assert_eq!(mesures.nombre_total(), 3);
    mesures.supprimer_carte(0);
    mesures.ajouter_carte(longueur_de_la_carte());
    assert_eq!(mesures.cartes().last().unwrap().nom, "Longueur 3");
    assert_eq!(mesures.nombre_total(), 3);
}

#[test]
fn tout_effacer_efface_aussi_les_mesures_de_la_carte_et_reste_actif_pour_elles_seules() {
    let mut mesures = Mesures::default();
    assert!(!mesures.peut_tout_effacer());
    mesures.ajouter_carte(longueur_de_la_carte());
    assert!(mesures.liste().is_empty());
    assert!(mesures.peut_tout_effacer());
    mesures.tout_effacer();
    assert_eq!(mesures.nombre_total(), 0);
    assert!(!mesures.peut_tout_effacer());
}

#[test]
fn annuler_et_refaire_rendent_les_mesures_de_la_carte() {
    let [a, _, _] = photos();
    let mut mesures = Mesures::default();
    mesures.poser_visee(&a, viser_objet(&a, 0.0));
    mesures.ajouter_carte(surface_de_la_carte());
    mesures.tout_effacer();
    assert_eq!(mesures.nombre_total(), 0);
    // L'effacement s'annule : hauteur et mesure de la carte reviennent ensemble
    mesures.annuler();
    assert_eq!(mesures.liste().len(), 1);
    assert_eq!(mesures.cartes().len(), 1);
    // Annuler encore défait l'ajout de la mesure de la carte
    mesures.annuler();
    assert!(mesures.cartes().is_empty());
    assert_eq!(mesures.liste().len(), 1);
    mesures.refaire();
    assert_eq!(mesures.cartes().len(), 1);
    mesures.supprimer_carte(0);
    mesures.annuler();
    assert_eq!(mesures.cartes().len(), 1);
}

#[test]
fn hauteur_camera_privilegie_le_profil_puis_rtk_puis_deux_metres() {
    use coeur::precision::{Resultat, Terrain};
    use coeur::sol_vehicule::SourceSol;

    let mut a = Photo {
        sequence: Some("seq".to_owned()),
        ..photo("a", 0.0, 0.0)
    };
    let prep_sans = Preparations::default();
    assert_eq!(hauteur_camera(&prep_sans, &a), HAUTEUR_CAMERA_SUPPOSEE);

    let mut prep_rtk = Preparations::default();
    prep_rtk.donner_position(
        "seq",
        Resultat {
            precision: Some(0.05),
            terrain: Terrain::Connu(SourceSol::LidarHd),
            nombre_photos: 5,
            dispersion: Some(0.02),
            hauteur_camera: Some(2.3),
            motif: String::new(),
            provisoire: false,
        },
    );
    assert_eq!(hauteur_camera(&prep_rtk, &a), 2.3);

    // Position non vérifiée : l'altitude GPS peut être fausse de plusieurs mètres, la hauteur aussi
    let mut prep_non_verifiee = Preparations::default();
    prep_non_verifiee.donner_position(
        "seq",
        Resultat {
            precision: None,
            hauteur_camera: Some(5.4),
            ..prep_rtk.precision(&a).expect("position").clone()
        },
    );
    assert_eq!(
        hauteur_camera(&prep_non_verifiee, &a),
        HAUTEUR_CAMERA_SUPPOSEE
    );
    assert_eq!(hauteur_camera_connue(&prep_non_verifiee, &a), None);

    let profil = &coeur::dessus::profils::profils()[0];
    a.fournisseurs = vec![profil.producteur.clone()];
    a.date = Some(profil.premier_jour.clone());
    a.sequence = profil.sequences.first().cloned();
    assert_eq!(hauteur_camera(&prep_rtk, &a), profil.hauteur);
}

#[test]
fn renommer_hauteur_et_carte_s_annule_et_retablit_le_nom_auto_si_vide() {
    let mut mesures = Mesures::default();
    mesures.nouvelle_mesure();
    mesures.ajouter_mesure();
    assert_eq!(mesures.liste()[0].saisie.nom, "Hauteur 1");

    mesures.renommer(0, "  Panneau bourg  ");
    assert_eq!(mesures.liste()[0].saisie.nom, "Panneau bourg");
    mesures.annuler();
    assert_eq!(mesures.liste()[0].saisie.nom, "Hauteur 1");
    mesures.refaire();
    assert_eq!(mesures.liste()[0].saisie.nom, "Panneau bourg");

    mesures.renommer(0, "   ");
    assert_eq!(mesures.liste()[0].saisie.nom, "Hauteur 1");

    mesures.ajouter_carte(MesureCarte {
        nom: String::new(),
        points: Vec::new(),
        resultat: crate::mesures::mesure_carte::Resultat::Surface {
            aire: 4.0,
            perimetre: 8.0,
        },
        photo: None,
    });
    assert_eq!(mesures.cartes()[0].nom, "Surface 1");
    mesures.renommer_carte(0, "Îlot");
    assert_eq!(mesures.cartes()[0].nom, "Îlot");
    mesures.annuler();
    assert_eq!(mesures.cartes()[0].nom, "Surface 1");
}
