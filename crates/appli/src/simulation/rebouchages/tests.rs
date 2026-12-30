// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

use std::sync::Arc;
use std::time::{Duration, Instant};

use coeur::hauteur::Direction;

use super::*;
use crate::photo::rendu_photo::Image;
use crate::simulation::essais::scene;
use crate::simulation::format::SimulationGardee;

fn sources() -> Sources {
    sources_de_largeur(1440)
}

fn sources_de_largeur(largeur: u32) -> Sources {
    let octets = 4 * (largeur * largeur / 2) as usize;
    Sources {
        sd: Arc::new(Image {
            largeur,
            hauteur: largeur / 2,
            rgba: vec![128; octets],
        }),
        grille: None,
        lire: Arc::new(|_| Err("pas de réseau".to_owned())),
    }
}

fn direction(cap: f64, elevation: f64) -> Direction {
    Direction { cap, elevation }
}

fn finir(simulation: &mut Simulation, photo: &str, sources: &Sources) {
    let limite = Instant::now() + Duration::from_secs(30);
    loop {
        simulation.avancer_les_rebouchages(&Context::default(), photo, Some(sources), true);
        if !simulation.calcul_en_attente() {
            return;
        }
        assert!(Instant::now() < limite, "calcul sans fin");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn un_objet_ne_se_calcule_qu_une_fois_termine_et_remplace_l_ancienne_methode() {
    let (mut simulation, photo) = scene();
    let sources = sources();
    simulation.choisir_le_pointage(Pointage::Tampons);
    for (cap, elevation) in [(-8.0, -4.0), (-5.0, -4.0), (-5.0, -7.0), (-8.0, -7.0)] {
        simulation.pointer(&photo.id, direction(cap, elevation));
    }
    simulation.avancer_les_rebouchages(&Context::default(), &photo.id, Some(&sources), true);
    assert_eq!(simulation.avancement(Genre::Objet, 0), None, "en tracé");
    simulation.terminer();
    finir(&mut simulation, &photo.id, &sources);
    let pose = simulation
        .simulation_a_poser(&photo.id, Some(&sources.sd))
        .expect("pièce");
    assert_eq!(pose.pieces.len(), 1);
    assert!(pose.tampons.is_none(), "l'ancienne méthode ne sert pas");
    // Sans image, elle sert encore
    let sans = simulation
        .simulation_complete(&photo.id, None)
        .expect("tampon");
    assert!(sans.tampons.is_some());
    // Une source imposée : c'est le tampon
    let source = SourceDuTampon::Decalage {
        cap: 5.0,
        elevation: 0.0,
    };
    simulation.regler_la_source(0, source);
    finir(&mut simulation, &photo.id, &sources);
    let pose = simulation
        .simulation_a_poser(&photo.id, Some(&sources.sd))
        .expect("tampon");
    assert!(pose.pieces.is_empty() && pose.tampons.is_some());
}

#[test]
fn une_ligne_effacee_d_apres_les_alentours_garde_la_gomme_sous_le_vehicule() {
    let (mut simulation, photo) = scene();
    // Assez large pour que la bande, jusqu'à son bout, dépasse 8 pixels : plus étroite, elle serait prise entière
    let sources = sources_de_largeur(5760);
    simulation.choisir_le_pointage(Pointage::Effacements);
    simulation.pointer(&photo.id, direction(8.0, -14.0));
    simulation.pointer(&photo.id, direction(3.0, -5.0));
    simulation.terminer();
    finir(&mut simulation, &photo.id, &sources);
    let effacement = |s: &Simulation| s.saisie().effacements[0].clone();
    assert_eq!(
        simulation.avancement(Genre::Ligne, 0),
        Some(&Avancement::Pret(0)),
        "gris uni : aucune peinture"
    );
    simulation.reprendre(Pointage::Effacements, 0);
    let une = effacement(&simulation);
    simulation.regler_l_effacement(0, une.largeur, une.copie, true);
    finir(&mut simulation, &photo.id, &sources);
    assert!(matches!(
        simulation.avancement(Genre::Ligne, 0),
        Some(Avancement::Pret(n)) if *n > 0
    ));
    let pose = simulation
        .simulation_a_poser(&photo.id, Some(&sources.sd))
        .expect("pièce");
    assert_eq!(pose.pieces.len(), 1);
    assert!(pose.effacements.is_none() && pose.effacements_sous_le_vehicule.is_some());
}

#[test]
fn toute_la_bande_se_garde_et_manque_aux_anciens_fichiers() {
    let effacement = Effacement::default();
    let texte = serde_json::to_string(&effacement).expect("écriture");
    assert!(!texte.contains("toute_la_bande"));
    let relu: Effacement = serde_json::from_str(&texte).expect("lecture");
    assert!(!relu.toute_la_bande);
    let choisi = Effacement {
        toute_la_bande: true,
        ..effacement
    };
    let texte = serde_json::to_string(&choisi).expect("écriture");
    let relu: Effacement = serde_json::from_str(&texte).expect("lecture");
    assert!(relu.toute_la_bande);
    let ancien = include_str!("../simulation-v1.json");
    SimulationGardee::lire(ancien).expect("le témoin se relit");
}
