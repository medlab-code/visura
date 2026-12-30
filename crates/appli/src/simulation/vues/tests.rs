// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

use std::time::{Duration, Instant};

use coeur::repere::PointLocal;
use coeur::simulation::alertes::Lieu;
use coeur::simulation::objets::{Objet, Panneau};
use services::panoramax::Photo;

use crate::simulation::amenagement::Affichage;
use crate::simulation::essais::{ENTRE_LES_VUES, deux_vues, montrer, verite};
use crate::simulation::{Pointage, Simulation};

fn panneau(abscisse: f64) -> Panneau {
    Panneau {
        abscisse,
        ..Panneau::default()
    }
}

fn panneau_pose(simulation: &Simulation) -> Panneau {
    match simulation.objets()[0].objet {
        Objet::Panneau(panneau) => panneau,
        _ => panic!("un panneau"),
    }
}

/// (est, nord), depuis la photo « a », du pied du premier panneau vu dans `photo`, à `nord` m d'elle.
fn pied_au_sol(simulation: &Simulation, nord: f64) -> (f64, f64) {
    let direction = simulation.pied_du_panneau(0).expect("pied");
    let sol = verite(simulation.posee().expect("posée").pose);
    let p = sol.point_de_la_direction(direction).expect("au sol");
    (p.est, p.nord + nord)
}

/// Un panneau posé sur « a » à 45 m, repris par « b », qui reste affichée.
fn partage() -> (Simulation, Photo, Photo) {
    let (mut simulation, une, autre) = deux_vues();
    montrer(&mut simulation, &une);
    simulation.ajouter(Objet::Panneau(Panneau::default()));
    simulation.changer(0, Objet::Panneau(panneau(45.0)));
    montrer(&mut simulation, &autre);
    let proposee = simulation.proposition().expect("proposition");
    assert_eq!(proposee.photo, "a");
    assert!((proposee.distance - ENTRE_LES_VUES).abs() < 0.5);
    simulation.reprendre_l_amenagement(&proposee.photo);
    (simulation, une, autre)
}

#[test]
fn un_panneau_est_a_la_meme_place_au_sol_dans_les_deux_vues() {
    let (mut simulation, une, autre) = partage();
    assert!(simulation.proposition().is_none());
    assert!((panneau_pose(&simulation).abscisse - (45.0 - ENTRE_LES_VUES)).abs() < 0.3);
    let dans_b = pied_au_sol(&simulation, ENTRE_LES_VUES);
    montrer(&mut simulation, &une);
    let dans_a = pied_au_sol(&simulation, 0.0);
    let ecart = (dans_a.0 - dans_b.0).hypot(dans_a.1 - dans_b.1);
    assert!(ecart < 0.4, "{dans_a:?} {dans_b:?}");

    let vues = simulation.vues_de_l_amenagement();
    assert_eq!(vues.len(), 2);
    assert_eq!((vues[0].photo.as_str(), vues[0].distance), ("a", 0.0));
    assert!((vues[1].distance - ENTRE_LES_VUES).abs() < 0.3);
    assert_eq!(simulation.recalage(), None, "la première vue");
    assert_eq!(simulation.autre_bord_probable(), None);
    montrer(&mut simulation, &autre);
    assert_eq!(simulation.recalage(), Some(0.0));
    assert!(simulation.vues_de_l_amenagement()[0].distance < 0.0);
}

#[test]
fn une_vue_reprise_recoit_la_largeur_mesuree_au_bord_oppose() {
    let (mut simulation, une, autre) = deux_vues();
    montrer(&mut simulation, &une);
    let sol = verite(simulation.posee().expect("posée").pose);
    simulation.choisir_le_pointage(Pointage::BordOppose);
    for nord in [6.0, 30.0] {
        let point = PointLocal { est: -1.8, nord };
        let direction = sol.direction_du_point(point).expect("direction");
        simulation.pointer(&une.id, direction);
    }
    simulation.ajouter(Objet::Panneau(Panneau::default()));
    let largeur = |s: &Simulation| s.calcul().expect("calcul").traces.largeurs[0];
    let mesuree = largeur(&simulation).expect("largeur").metres;
    assert!((mesuree - 5.3).abs() < 0.3, "{mesuree}");
    montrer(&mut simulation, &autre);
    simulation.reprendre_l_amenagement(&une.id);
    let reprise = largeur(&simulation).expect("largeur").metres;
    assert!((reprise - mesuree).abs() < 0.05, "{reprise} {mesuree}");
    assert!(simulation.saisie().decalage < 0.0);
}

#[test]
fn un_changement_dans_une_vue_revient_dans_l_autre_jusqu_au_detachement() {
    let (mut simulation, une, autre) = partage();
    simulation.changer(0, Objet::Panneau(panneau(30.0)));
    let reglages = Affichage {
        u_cm: 6.0,
        lieu: Lieu::Agglomeration,
        usure: 0.6,
        ..simulation.affichage()
    };
    simulation.regler_l_affichage(reglages);
    montrer(&mut simulation, &une);
    assert!((panneau_pose(&simulation).abscisse - (30.0 + ENTRE_LES_VUES)).abs() < 0.3);
    // u et le lieu sont à l'aménagement, les teintes à la photo
    assert_eq!(simulation.affichage().u_cm, 6.0);
    assert_eq!(simulation.affichage().lieu, Lieu::Agglomeration);
    assert_eq!(simulation.affichage().usure, Affichage::default().usure);
    montrer(&mut simulation, &autre);
    assert_eq!(simulation.affichage().usure, 0.6);

    simulation.detacher();
    assert_eq!(simulation.vues_de_l_amenagement().len(), 1);
    let avant = panneau_pose(&simulation);
    simulation.changer(0, Objet::Panneau(panneau(10.0)));
    montrer(&mut simulation, &une);
    assert!((panneau_pose(&simulation).abscisse - (30.0 + ENTRE_LES_VUES)).abs() < 0.3);
    assert!((avant.abscisse - 30.0).abs() < 1e-3);
}

#[test]
fn recaler_avance_les_objets_de_la_vue_et_eux_seuls() {
    let (mut simulation, une, autre) = partage();
    let depart = panneau_pose(&simulation).abscisse;
    simulation.recaler(1.5);
    assert_eq!(simulation.recalage(), Some(1.5));
    assert!((panneau_pose(&simulation).abscisse - depart - 1.5).abs() < 1e-3);
    simulation.recaler(50.0);
    assert_eq!(simulation.recalage(), Some(10.0));
    montrer(&mut simulation, &une);
    assert!((panneau_pose(&simulation).abscisse - 45.0).abs() < 1e-3);
    montrer(&mut simulation, &autre);
    assert_eq!(simulation.recalage(), Some(10.0));
}

#[test]
fn un_objet_hors_de_la_ligne_est_signale_et_reste_en_place() {
    let (mut simulation, une, autre) = partage();
    montrer(&mut simulation, &une);
    simulation.changer(0, Objet::Panneau(panneau(8.0)));
    montrer(&mut simulation, &autre);
    let objet = simulation.objets()[0].objet;
    assert!(simulation.hors_de_cette_vue(&objet));
    assert!(simulation.pied_du_panneau(0).is_none());
    // Afficher ses réglages ne le ramène pas dans les bornes
    simulation.choisir(0);
    eframe::egui::Context::default()
        .run_ui(Default::default(), |ui| {
            crate::simulation::panneau::afficher(ui, &mut simulation, None);
        })
        .textures_delta
        .clear();
    assert_eq!(simulation.objets()[0].objet, objet);
}

#[test]
fn le_cadrage_d_une_vue_revient_quand_on_la_rouvre_depuis_la_section() {
    let (mut simulation, une, autre) = partage();
    let mut vue = coeur::vue::Vue {
        lacet: 0.4,
        tangage: -0.2,
        champ_vertical: 1.0,
        roulis: 0.0,
    };
    simulation.suivre_le_cadrage(&autre.id, &mut vue);
    simulation.demander_la_vue(&autre.id);
    assert_eq!(simulation.prendre_la_vue_demandee(), Some(autre.id.clone()));
    montrer(&mut simulation, &une);
    let mut nouvelle = coeur::vue::Vue { lacet: 0.0, ..vue };
    simulation.suivre_le_cadrage(&autre.id, &mut nouvelle);
    assert_eq!(nouvelle, vue);
}

/// Instants espacés de plus que le temps d'un geste.
fn plus_tard(rang: u64) -> Instant {
    Instant::now() + Duration::from_secs(10 * rang)
}

fn gestes(simulation: &mut Simulation) -> usize {
    let mut nombre = 0;
    while simulation.dernier_geste().is_some() {
        simulation.annuler();
        nombre += 1;
    }
    for _ in 0..nombre {
        simulation.refaire();
    }
    nombre
}

#[test]
fn un_glissement_tenu_et_des_crans_rapproches_font_un_seul_geste() {
    let (mut simulation, ..) = partage();
    simulation.noter_le_geste(false, true, plus_tard(0));
    let avant = gestes(&mut simulation);
    for (rang, abscisse) in [20.0, 25.0, 30.0].into_iter().enumerate() {
        simulation.changer(0, Objet::Panneau(panneau(abscisse)));
        simulation.noter_le_geste(true, rang == 0, plus_tard(1 + rang as u64));
    }
    simulation.noter_le_geste(false, true, plus_tard(4));
    assert_eq!(gestes(&mut simulation), avant + 1);
    let cran = plus_tard(5);
    for (rang, abscisse) in [31.0, 32.0].into_iter().enumerate() {
        simulation.changer(0, Objet::Panneau(panneau(abscisse)));
        let instant = cran + Duration::from_millis(100 * rang as u64);
        simulation.noter_le_geste(false, false, instant);
    }
    assert_eq!(gestes(&mut simulation), avant + 2);
    // Sans changement, rien n'est retenu
    simulation.choisir(0);
    simulation.noter_le_geste(false, true, plus_tard(6));
    assert_eq!(gestes(&mut simulation), avant + 2);
}

#[test]
fn annuler_et_refaire_rendent_l_etat_exact_dans_toutes_les_vues() {
    let (mut simulation, une, autre) = deux_vues();
    let mut rang = 0;
    let mut noter = |s: &mut Simulation| {
        rang += 1;
        s.noter_le_geste(false, true, plus_tard(rang));
    };
    noter(&mut simulation);
    montrer(&mut simulation, &une);
    simulation.ajouter(Objet::Panneau(panneau(45.0)));
    noter(&mut simulation);
    montrer(&mut simulation, &autre);
    simulation.reprendre_l_amenagement(&une.id);
    noter(&mut simulation);
    let avant = (simulation.saisie(), simulation.affichage());
    simulation.changer(0, Objet::Panneau(panneau(12.0)));
    noter(&mut simulation);
    let apres = simulation.saisie();

    simulation.annuler();
    assert_eq!((simulation.saisie(), simulation.affichage()), avant);
    simulation.refaire();
    assert_eq!(simulation.saisie(), apres);
    simulation.annuler();
    // La reprise : « b » n'a plus d'objet, « a » garde son panneau
    simulation.annuler();
    assert!(simulation.objets().is_empty());
    assert!(simulation.vues_de_l_amenagement().is_empty());
    assert_eq!(simulation.choisi(), None);
    simulation.annuler();
    montrer(&mut simulation, &une);
    assert!(simulation.objets().is_empty());
    // La pose du panneau, puis la reprise
    for _ in 0..2 {
        simulation.refaire();
    }
    montrer(&mut simulation, &autre);
    assert_eq!((simulation.saisie(), simulation.affichage()), avant);
    simulation.refaire();
    assert_eq!(simulation.saisie(), apres);
}

#[test]
fn les_teintes_d_une_photo_s_annulent() {
    let (mut simulation, ..) = deux_vues();
    simulation.noter_le_geste(false, true, plus_tard(1));
    let avant = simulation.affichage();
    simulation.regler_l_affichage(Affichage {
        usure: 0.9,
        ..avant
    });
    simulation.noter_le_geste(false, true, plus_tard(2));
    simulation.annuler();
    assert_eq!(simulation.affichage(), avant);
}
