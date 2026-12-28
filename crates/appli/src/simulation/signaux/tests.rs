// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

use coeur::simulation::alertes::Lieu;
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
    let (abscisse, decalage) = place_du_pied(calcul, pied, depart.pied).expect("sol");
    assert!((abscisse - depart.abscisse).abs() < 0.01, "{abscisse}");
    assert!((decalage - depart.decalage).abs() < 0.01, "{decalage}");
    // Au-delà du bout de la ligne, le pied y reste
    let (premier, dernier) = calcul.etendue().expect("étendue");
    let loin = Direction {
        elevation: -1.5,
        ..pied
    };
    let (abscisse, _) = place_du_pied(calcul, loin, 0.0).expect("sol");
    assert!((premier..=dernier).contains(&abscisse));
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
    silhouettes(calcul, &milieu, &[], &panneau(simulation))
}

#[test]
fn les_alertes_suivent_le_lieu_et_le_recul() {
    let (mut simulation, _) = avec_un_panneau();
    assert!(simulation.alertes_de(&panneau(&simulation)).is_empty());
    let pres = Panneau {
        decalage: 0.5,
        ..panneau(&simulation)
    };
    assert_eq!(simulation.alertes_de(&pres).len(), 2);
    simulation.regler_l_affichage(Affichage {
        lieu: Lieu::Agglomeration,
        ..simulation.affichage()
    });
    assert_eq!(simulation.alertes_de(&pres).len(), 1);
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
