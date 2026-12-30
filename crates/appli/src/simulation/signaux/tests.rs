// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

use coeur::simulation::alertes::{Lieu, Regle};
use coeur::simulation::objets::{Dessin, Objet, Panneau};

use super::*;
use crate::simulation::amenagement::Affichage;
use crate::simulation::essais::scene;
use crate::simulation::import::lire;

fn panneau(simulation: &Simulation) -> Panneau {
    match simulation.objets()[0].objet {
        Objet::Panneau(panneau) => panneau,
        _ => panic!("un panneau"),
    }
}

fn avec_un_panneau() -> (Simulation, Photo) {
    let (mut simulation, photo) = scene();
    simulation.ajouter(Objet::Panneau(Panneau::default()));
    (simulation, photo)
}

#[test]
fn un_panneau_se_pose_sur_l_accotement_et_seul_il_retouche_la_photo() {
    let (mut simulation, photo) = scene();
    assert!(!simulation.retouche_la_photo());
    simulation.ajouter(Objet::Panneau(Panneau::default()));
    // Le bord cliqué est à droite : l'accotement est à sa droite
    assert_eq!(panneau(&simulation).decalage, 2.0);
    assert_eq!(panneau(&simulation).abscisse, 15.0);
    assert!(simulation.peint(&photo.id) && simulation.retouche_la_photo());
    let pose = simulation
        .simulation_a_poser(&photo.id, None)
        .expect("panneau");
    assert!(pose.peinture.is_none() && pose.panneaux.is_some());
    let encore = simulation
        .simulation_a_poser(&photo.id, None)
        .expect("panneau");
    assert!(pose == encore, "maillage gardé");
    simulation.basculer_la_visibilite(0);
    assert!(simulation.simulation_a_poser(&photo.id, None).is_none());
}

#[test]
fn les_ombres_suivent_la_date_et_leur_case() {
    let (mut simulation, photo) = avec_un_panneau();
    let ombres = |s: &mut Simulation| {
        let pose = s.simulation_a_poser(&photo.id, None).expect("panneau");
        !pose.panneaux.expect("scène").ombres.is_empty()
    };
    assert_eq!(simulation.soleil(), None);
    assert!(!ombres(&mut simulation));
    let mut datee = photo.clone();
    datee.date = Some("2025-06-21T10:00:00Z".to_owned());
    let posee = simulation.posee().cloned();
    simulation.suivre(Some(&datee), posee);
    assert!(simulation.soleil().is_some_and(|s| s.hauteur > 30.0));
    assert!(ombres(&mut simulation));
    simulation.regler_l_affichage(Affichage {
        ombres: false,
        ..simulation.affichage()
    });
    assert!(!ombres(&mut simulation));
}

#[test]
fn le_pied_suit_la_souris_sans_saut() {
    let (mut simulation, _) = avec_un_panneau();
    let pied = simulation.pied_du_panneau(0).expect("pied");
    let calcul = simulation.calcul().expect("calcul");
    let depart = panneau(&simulation);
    // Le pied vu là où il est : la même place
    let glisse = |visee, glissement| {
        let objet = simulation.place_glissee(0, visee, glissement);
        let Some(Objet::Panneau(glisse)) = objet else {
            panic!("visible");
        };
        match glissement {
            Glissement::EnLong => glisse.abscisse,
            Glissement::EnTravers => glisse.decalage,
        }
    };
    let abscisse = glisse(pied, Glissement::EnLong);
    assert!((abscisse - depart.abscisse).abs() < 0.01, "{abscisse}");
    let decalage = glisse(pied, Glissement::EnTravers);
    assert!((decalage - depart.decalage).abs() < 0.01, "{decalage}");
    // Au-delà du bout de la ligne, et jusqu'au ciel, le pied reste sur elle
    let (premier, dernier) = calcul.etendue().expect("étendue");
    for elevation in [-1.5, 5.0] {
        let abscisse = glisse(Direction { elevation, ..pied }, Glissement::EnLong);
        assert!((premier..=dernier).contains(&abscisse), "{abscisse}");
    }
    let avant = silhouettes_du_premier(&simulation);
    simulation.changer(
        0,
        Objet::Panneau(Panneau {
            abscisse: 30.0,
            ..depart
        }),
    );
    assert_ne!(silhouettes_du_premier(&simulation), avant);
}

fn silhouettes_du_premier(simulation: &Simulation) -> Vec<Vec<Direction>> {
    let calcul = simulation.calcul().expect("calcul");
    let milieu = calcul.milieu(simulation.objets(), 5.0).expect("milieu");
    let importes = Importes {
        dimensions: &[],
        cartouches: &[],
        supports: &[],
    };
    silhouettes(calcul, Some(&milieu), importes, &panneau(simulation))
}

#[test]
fn les_alertes_suivent_le_lieu_et_le_recul() {
    let (mut simulation, _) = avec_un_panneau();
    assert!(simulation.alertes_de(&panneau(&simulation)).is_empty());
    let a = |decalage| Panneau {
        decalage,
        ..panneau(&simulation)
    };
    let (tres_pres, pres) = (a(0.5), a(1.5));
    // Le panneau trop près ne redit pas que son support l'est aussi
    assert_eq!(regles(&simulation, &tres_pres), [Regle::PanneauTropPres]);
    assert_eq!(regles(&simulation, &pres), [Regle::SupportTropPres]);
    simulation.regler_l_affichage(Affichage {
        lieu: Lieu::Agglomeration,
        ..simulation.affichage()
    });
    assert_eq!(regles(&simulation, &tres_pres), [Regle::PanneauTropPres]);
    assert_eq!(regles(&simulation, &pres), []);
}

fn regles(simulation: &Simulation, panneau: &Panneau) -> Vec<Regle> {
    let alertes = simulation.alertes_de(panneau);
    alertes.iter().map(|a| a.regle).collect()
}

#[test]
fn un_dessin_importe_se_pose_et_se_redimensionne() {
    let (mut simulation, photo) = scene();
    let chemin = std::env::temp_dir().join(format!("visura-pose-{}.svg", std::process::id()));
    let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"200mm\" height=\"100mm\" \
               viewBox=\"0 0 2 1\"><rect width=\"2\" height=\"1\"/></svg>";
    std::fs::write(&chemin, svg).expect("écriture");
    let lu = lire(&chemin);
    std::fs::remove_file(&chemin).expect("retrait");
    let dessin = simulation.import.noter(lu.map(Some)).expect("dessin");
    simulation.ajouter_un_dessin_importe(dessin);
    assert_eq!(panneau(&simulation).dessins[0], Some(Dessin::Importe(0)));
    let avant = simulation
        .simulation_a_poser(&photo.id, None)
        .expect("panneau");
    simulation.regler_la_largeur_importee(0, 9.0);
    assert_eq!(simulation.dimensions_importees(), [[6.0, 3.0]]);
    let apres = simulation
        .simulation_a_poser(&photo.id, None)
        .expect("panneau");
    assert!(avant != apres);
    assert!(simulation.import.noter(Err("refusé".to_owned())).is_none());
    assert_eq!(simulation.message_de_l_import(), Some("refusé"));
    assert_eq!(simulation.importes().len(), 1);
}

#[test]
fn la_section_de_mat_se_normalise_dans_le_modele() {
    use coeur::simulation::modeles::Modele;
    use coeur::simulation::objets::SectionDeMat;

    // 1. Changer un panneau SD2 (Rond90) en SP normalise aussitôt sa section en Auto
    let (mut simulation, _photo) = scene();
    let dessin = crate::simulation::format::tests::svg("#00aa00");
    simulation.ajouter_un_dessin_importe(dessin);
    let p_sd2 = Panneau {
        section_de_mat: SectionDeMat::Rond90,
        ..panneau(&simulation)
    };
    simulation.changer(0, Objet::Panneau(p_sd2));
    assert_eq!(panneau(&simulation).section_de_mat, SectionDeMat::Rond90);
    simulation.changer(
        0,
        Objet::Panneau(Panneau {
            dessins: [Some(Dessin::Modele(Modele::default())), None, None],
            ..panneau(&simulation)
        }),
    );
    assert_eq!(panneau(&simulation).section_de_mat, SectionDeMat::Auto);

    // 2. Élargir un dessin importé au-delà de 2,50 m (SD2 -> SD3) normalise Rond76 en Auto
    let mut p_sd2_76 = Panneau {
        dessins: [Some(Dessin::Importe(0)), None, None],
        section_de_mat: SectionDeMat::Rond76,
        ..panneau(&simulation)
    };
    simulation.changer(0, Objet::Panneau(p_sd2_76));
    assert_eq!(panneau(&simulation).section_de_mat, SectionDeMat::Rond76);
    simulation.regler_la_largeur_importee(0, 3.0);
    assert_eq!(panneau(&simulation).section_de_mat, SectionDeMat::Auto);

    // 3. Intégrer une simulation contenant une section incompatible la normalise dès l'ouverture
    let photo_uuid = crate::dossier::format::essais::PHOTO;
    let (_, photo_reprise) = crate::simulation::essais::scene_de(photo_uuid);
    let json = serde_json::json!({
        "format": "visura/simulation",
        "version": 1,
        "dessins": [],
        "amenagements": [{
            "objets": [{
                "objet": {
                    "Panneau": {
                        "dessins": [{"Modele": "C113"}, null, null],
                        "gamme": "Normale",
                        "decalage": 2.0,
                        "abscisse": 15.0,
                        "pied": 0.0,
                        "hauteur": 1.0,
                        "rotation": 3.0,
                        "retourne": false,
                        "repetition": null,
                        "section_de_mat": "Rond90"
                    }
                },
                "visible": true
            }],
            "u_cm": 5.0,
            "lieu": "RaseCampagne"
        }],
        "vues": [{
            "photo": photo_reprise.id,
            "amenagement": 0,
            "repere": {"origine": 0.0, "sens": 1.0},
            "origine_calculee": null,
            "saisie": {
                "modulation": "T2",
                "traits": [],
                "bord": [],
                "bord_oppose": [],
                "decalage": -7.0,
                "effacements": [],
                "masques": [],
                "tampons": []
            },
            "teintes": {
                "usure": 0.15,
                "eclaircissement": 0.25,
                "ombres": true,
                "force_des_ombres": 0.5,
                "luminosite_des_panneaux": 1.0,
                "image_redressee": true
            },
            "teintes_de_depart": {
                "usure": 0.15,
                "eclaircissement": 0.25,
                "ombres": true,
                "force_des_ombres": 0.5,
                "luminosite_des_panneaux": 1.0,
                "image_redressee": true
            },
            "cadrage": null,
            "position": {"lon": 5.04, "lat": 47.32},
            "cap": 0.0,
            "reference": []
        }]
    });
    // Garantir que l'objet du JSON garde bien l'attribut avant lecture
    assert_eq!(
        json["amenagements"][0]["objets"][0]["objet"]["Panneau"]["section_de_mat"],
        "Rond90"
    );
    let texte = serde_json::to_string(&json).expect("json");
    let gardee = crate::simulation::format::SimulationGardee::lire(&texte).expect("lecture");
    let mut reprise = Simulation::default();
    reprise.suivre(Some(&photo_reprise), None);
    reprise.integrer(gardee);
    p_sd2_76 = panneau(&reprise);
    assert_eq!(p_sd2_76.section_de_mat, SectionDeMat::Auto);
}

#[test]
fn l_heure_universelle_de_l_imajbox_n_est_pas_prise_pour_l_heure_locale() {
    let (_, mut photo) = scene();
    photo.date = Some("2025-05-22T13:59:08.692+02:00".to_owned());
    photo.appareil = Some("IMAJING imajbox 360 HD".to_owned());
    let universelle = instant_iso("2025-05-22T13:59:08.692Z");
    assert_eq!(instant_de(&photo), universelle);
    // Un fuseau universel écrit en clair ne change rien
    photo.date = Some("2025-05-22T13:59:08.692+00:00".to_owned());
    assert_eq!(instant_de(&photo), universelle);
    photo.date = Some("2025-05-22T15:59:08.692+02:00".to_owned());
    photo.appareil = Some("GoPro Max".to_owned());
    assert_eq!(instant_de(&photo), universelle);
}
