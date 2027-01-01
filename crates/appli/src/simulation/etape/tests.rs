// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

use eframe::egui::{Context, Event, RawInput};

use coeur::hauteur::Direction;
use coeur::simulation::alertes::Regle;
use coeur::simulation::objets::{BandeCyclable, Ligne, Panneau};

use super::*;
use crate::mesures::mesure_largeur::essais::fiche;
use crate::simulation::Affichage;
use crate::simulation::essais::{deux_vues, montrer, scene};

fn direction(cap: f64) -> Direction {
    Direction {
        cap,
        elevation: -10.0,
    }
}

/// Un panneau à moins de 2 m du bord, seul objet de la scène.
fn scene_au_panneau() -> Simulation {
    let (mut simulation, _) = scene();
    simulation.ajouter(Objet::Panneau(Panneau::default()));
    let Objet::Panneau(mut panneau) = simulation.objets()[0].objet else {
        panic!("un panneau");
    };
    panneau.decalage = 1.2;
    simulation.changer(0, Objet::Panneau(panneau));
    simulation
}

#[test]
fn changer_d_etape_prend_l_outil_qui_va_avec() {
    let (mut simulation, photo) = scene();
    assert_eq!(simulation.etape(), Etape::Caler);
    simulation.aller_a(Etape::Amenager);
    assert_eq!(simulation.pointage(), Pointage::Objets);
    // Traits et bord sont là : plus rien à faire au calage
    simulation.aller_a(Etape::Caler);
    assert_eq!(simulation.pointage(), Pointage::Objets);
    simulation.choisir_le_pointage(Pointage::Bord);
    simulation.effacer_la_liste();
    simulation.aller_a(Etape::Retoucher);
    assert_eq!(simulation.pointage(), Pointage::Objets);
    simulation.aller_a(Etape::Caler);
    assert_eq!(simulation.pointage(), Pointage::Bord);
    // Une photo neuve commence au calage, par les traits
    let autre = fiche("neuve", 5.0);
    montrer(&mut simulation, &autre);
    assert_eq!(simulation.etape(), Etape::Caler);
    simulation.aller_a(Etape::Caler);
    assert_eq!(simulation.pointage(), Pointage::Traits);
    montrer(&mut simulation, &photo);
    assert_eq!(simulation.etape(), Etape::Caler);
}

#[test]
fn le_sol_passe_n_est_pas_redemande_apres_le_bord() {
    let (mut simulation, photo) = scene();
    simulation.choisir_le_pointage(Pointage::Bord);
    simulation.effacer_la_liste();
    simulation.choisir_le_pointage(Pointage::Traits);
    simulation.effacer_la_liste();
    simulation.terminer();
    assert_eq!(simulation.pointage(), Pointage::Bord);
    simulation.pointer(&photo.id, direction(1.0));
    simulation.pointer(&photo.id, direction(2.0));
    simulation.terminer();
    assert_eq!(simulation.pointage(), Pointage::Objets);
}

#[test]
fn les_coches_disent_ce_qui_est_pret() {
    let (mut simulation, photo) = scene();
    assert!(simulation.etape_faite(Etape::Caler));
    assert!(!simulation.etape_faite(Etape::Retoucher));
    assert!(!simulation.etape_faite(Etape::Amenager));
    simulation.choisir_le_pointage(Pointage::Masques);
    simulation.pointer(&photo.id, direction(1.0));
    assert!(simulation.etape_faite(Etape::Retoucher));
    simulation.ajouter(Objet::Bande(BandeCyclable::default()));
    assert!(simulation.etape_faite(Etape::Amenager));
    assert!(!simulation.etape_faite(Etape::Presenter));
}

#[test]
fn une_simulation_reprise_s_ouvre_a_l_amenagement_si_le_bord_existe() {
    let (mut simulation, photo) = scene();
    simulation.ajouter(Objet::Bande(BandeCyclable::default()));
    let gardee = simulation.contenu().expect("contenu");
    let mut reprise = Simulation::default();
    reprise.definir_active(true);
    reprise.integrer(crate::simulation::format::SimulationGardee {
        contenu: gardee,
        dessins: Vec::new(),
    });
    montrer(&mut reprise, &photo);
    assert_eq!(reprise.etape(), Etape::Amenager);
    assert_eq!(reprise.pointage(), Pointage::Objets);
}

#[test]
fn entree_termine_et_echap_abandonne() {
    let (mut simulation, photo) = scene();
    simulation.choisir_le_pointage(Pointage::Bord);
    simulation.pointer(&photo.id, direction(1.0));
    assert_eq!(simulation.saisie().bord.len(), 5);
    simulation.abandonner();
    assert_eq!(simulation.saisie().bord.len(), 4);
    assert_eq!(simulation.pointage(), Pointage::Objets);
    // Un effacement commencé puis abandonné disparaît
    simulation.choisir_le_pointage(Pointage::Effacements);
    simulation.pointer(&photo.id, direction(1.0));
    simulation.pointer(&photo.id, direction(2.0));
    simulation.abandonner();
    assert!(simulation.saisie().effacements.is_empty());
    // Repris puis abandonné, il revient à ce qu'il était
    simulation.choisir_le_pointage(Pointage::Masques);
    simulation.pointer(&photo.id, direction(1.0));
    simulation.terminer();
    simulation.reprendre(Pointage::Masques, 0);
    simulation.pointer(&photo.id, direction(2.0));
    simulation.abandonner();
    assert_eq!(simulation.saisie().masques[0].points.len(), 1);
}

/// Une image où `touche` est enfoncée ; vrai si la simulation l'a laissée.
fn appuyer(contexte: &Context, simulation: &mut Simulation, touche: Key) -> bool {
    let entree = RawInput {
        events: vec![Event::Key {
            key: touche,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
        ..RawInput::default()
    };
    let mut laissee = false;
    contexte
        .run_ui(entree, |ui| {
            simulation.clavier(ui, false);
            laissee = ui.input(|i| i.key_pressed(touche));
        })
        .textures_delta
        .clear();
    laissee
}

#[test]
fn les_touches_ne_sont_prises_que_quand_elles_servent() {
    let mut simulation = scene_au_panneau();
    let contexte = Context::default();
    // Sur la page du panneau : Échap revient à la liste, puis sert à autre chose
    assert!(appuyer(&contexte, &mut simulation, Key::Enter));
    assert!(!appuyer(&contexte, &mut simulation, Key::Escape));
    assert_eq!(simulation.choisi(), None);
    assert!(appuyer(&contexte, &mut simulation, Key::Escape));
    assert!(appuyer(&contexte, &mut simulation, Key::Delete));
    simulation.choisir(0);
    assert!(!appuyer(&contexte, &mut simulation, Key::Delete));
    assert!(simulation.objets().is_empty());
    // Une tâche de tracé : Échap l'abandonne avant de servir ailleurs
    simulation.aller_a(Etape::Caler);
    simulation.choisir_le_pointage(Pointage::Bord);
    assert!(!appuyer(&contexte, &mut simulation, Key::Escape));
    assert!(appuyer(&contexte, &mut simulation, Key::Escape));
}

#[test]
fn les_points_a_verifier_se_comptent_et_se_gardent() {
    let mut simulation = scene_au_panneau();
    assert_eq!(simulation.points_a_verifier(), 1);
    simulation.basculer_la_visibilite(0);
    assert_eq!(simulation.points_a_verifier(), 0);
    simulation.basculer_la_visibilite(0);
    simulation.garder(0, Regle::SupportTropPres);
    assert_eq!(simulation.points_a_verifier(), 0);
    assert!(simulation.alertes_a_voir(0).is_empty());
    assert_eq!(simulation.alertes_de_l_objet(0).len(), 1);
    // Une règle enfreinte ensuite se voit
    let Objet::Panneau(mut panneau) = simulation.objets()[0].objet else {
        panic!("un panneau");
    };
    panneau.hauteur = 0.5;
    simulation.changer(0, Objet::Panneau(panneau));
    assert_eq!(simulation.points_a_verifier(), 1);
    assert_eq!(simulation.alertes_a_voir(0)[0].regle, Regle::TropBas);
    simulation.revoir(0);
    assert_eq!(simulation.points_a_verifier(), 2);
}

#[test]
fn garder_ici_survit_a_l_enregistrement_et_a_la_relecture() {
    let mut simulation = scene_au_panneau();
    let photo = fiche("a", 0.0);
    simulation.garder(0, Regle::SupportTropPres);
    let gardees = simulation.objets()[0].gardees;
    let texte = serde_json::to_string(&simulation.contenu().expect("contenu")).expect("écriture");
    let mut relue = Simulation::default();
    relue.definir_active(true);
    relue.integrer(crate::simulation::format::SimulationGardee {
        contenu: serde_json::from_str(&texte).expect("lecture"),
        dessins: Vec::new(),
    });
    montrer(&mut relue, &photo);
    assert_eq!(relue.objets()[0].gardees, gardees);
    assert!(!gardees.est_vide());
}

#[test]
fn presenter_masque_les_reperes_sans_changer_le_reglage() {
    let (mut simulation, _) = scene();
    simulation.aller_a(Etape::Presenter);
    assert!(!simulation.reperes_de_la_route());
    assert!(!simulation.outils_montres());
    simulation.basculer_les_reperes();
    assert!(simulation.affichage().reperes);
    let mut avant = simulation.affichage();
    avant.projet_visible = false;
    simulation.regler_l_affichage(avant);
    // Sorti de la présentation, le projet se revoit
    simulation.aller_a(Etape::Amenager);
    assert!(simulation.affichage().projet_visible);
    assert!(simulation.outils_montres());
    simulation.aller_a(Etape::Caler);
    assert!(simulation.reperes_de_la_route());
}

#[test]
fn en_travail_les_reperes_sont_caches_jusqu_a_la_bascule() {
    let (mut simulation, _) = scene();
    let enregistre = simulation.affichage();
    simulation.aller_a(Etape::Amenager);
    assert!(!simulation.reperes_de_la_route());
    simulation.basculer_les_reperes();
    assert!(simulation.reperes_de_la_route());
    simulation.aller_a(Etape::Retoucher);
    assert!(simulation.reperes_de_la_route());
    assert_eq!(simulation.affichage(), enregistre);
    // « Caler » a son propre réglage, enregistré
    simulation.aller_a(Etape::Caler);
    simulation.basculer_les_reperes();
    assert!(!simulation.affichage().reperes);
    simulation.aller_a(Etape::Amenager);
    assert!(simulation.reperes_de_la_route());
}

#[test]
fn choisir_un_objet_ou_changer_de_vue_rend_le_projet_cache() {
    let (mut simulation, une, autre) = deux_vues();
    montrer(&mut simulation, &autre);
    simulation.aller_a(Etape::Amenager);
    montrer(&mut simulation, &une);
    simulation.ajouter(Objet::Ligne(Ligne::default()));
    let cacher = |simulation: &mut Simulation| {
        simulation.aller_a(Etape::Presenter);
        simulation.regler_l_affichage(Affichage {
            projet_visible: false,
            ..simulation.affichage()
        });
    };
    cacher(&mut simulation);
    simulation.choisir(0);
    assert!(
        simulation.affichage().projet_visible,
        "« Voir » d'une alerte"
    );
    cacher(&mut simulation);
    montrer(&mut simulation, &autre);
    assert_eq!(simulation.etape(), Etape::Amenager);
    assert!(simulation.affichage().projet_visible, "l'autre vue");
}
