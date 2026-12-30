// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

use std::time::{Duration, Instant};

use coeur::simulation::objets::{Ligne, Objet, Panneau};
use eframe::egui::{Context, Event, Key, Modifiers, RawInput};

use super::*;
use crate::simulation::essais::scene;

fn avec_un_panneau() -> Simulation {
    let (mut simulation, _) = scene();
    simulation.ajouter(Objet::Panneau(Panneau::default()));
    simulation.partir_de_l_etat_present();
    simulation
}

fn panneau(simulation: &Simulation, rang: usize) -> Panneau {
    let Objet::Panneau(panneau) = simulation.objets()[rang].objet else {
        panic!("un panneau");
    };
    panneau
}

/// Une image où `touche` vient d'être enfoncée ; vrai si elle est restée aux autres.
fn frapper(simulation: &mut Simulation, touche: Key, modifiers: Modifiers) -> bool {
    let evenement = Event::Key {
        key: touche,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    let entree = RawInput {
        events: vec![Event::ModifiersChanged(modifiers), evenement],
        ..RawInput::default()
    };
    let mut restee = false;
    Context::default()
        .run_ui(entree, |ui| {
            simulation.prendre_les_fleches(ui, false);
            restee = ui.input(|i| i.key_pressed(touche) || i.key_down(touche));
        })
        .textures_delta
        .clear();
    restee
}

#[test]
fn la_copie_est_choisie_et_s_annule_d_un_geste() {
    let mut simulation = avec_un_panneau();
    let depart = panneau(&simulation, 0);
    simulation.dupliquer(0);
    assert_eq!(simulation.choisi(), Some(1));
    let copie = panneau(&simulation, 1);
    assert_eq!(copie.abscisse, depart.abscisse + 10.0);
    assert_eq!(copie.decalage, depart.decalage);
    simulation.noter_le_geste(false, false, Instant::now());
    simulation.annuler();
    assert_eq!(simulation.objets().len(), 1);
}

#[test]
fn une_ligne_sans_fin_ne_se_duplique_pas() {
    let (mut simulation, _) = scene();
    simulation.ajouter(Objet::Ligne(Ligne::default()));
    assert!(simulation.copie_de(0).is_err());
    simulation.dupliquer(0);
    assert_eq!(simulation.objets().len(), 1);
}

#[test]
fn les_fleches_deplacent_l_objet_de_la_page_et_lui_seul() {
    let mut simulation = avec_un_panneau();
    let depart = panneau(&simulation, 0);
    assert!(!frapper(&mut simulation, Key::ArrowRight, Modifiers::NONE));
    assert!(!frapper(&mut simulation, Key::ArrowUp, Modifiers::SHIFT));
    let pousse = panneau(&simulation, 0);
    assert!((pousse.decalage - depart.decalage - 0.01).abs() < 1e-9);
    assert!((pousse.abscisse - depart.abscisse - 1.0).abs() < 1e-9);
    // Sans objet choisi, les flèches restent à la vue et aux photos
    simulation.deselectionner();
    assert!(frapper(&mut simulation, Key::ArrowUp, Modifiers::NONE));
    assert_eq!(panneau(&simulation, 0), pousse);
}

#[test]
fn des_appuis_rapproches_font_un_seul_geste() {
    let mut simulation = avec_un_panneau();
    let depart = panneau(&simulation, 0);
    let debut = Instant::now();
    for rang in 0..3 {
        frapper(&mut simulation, Key::ArrowLeft, Modifiers::NONE);
        let instant = debut + Duration::from_millis(100 * rang);
        simulation.noter_le_geste(false, false, instant);
    }
    simulation.annuler();
    assert_eq!(panneau(&simulation, 0), depart);
}
