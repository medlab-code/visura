// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

use std::path::Path;

use coeur::simulation::objets::{Objet, Panneau};

use super::*;
use crate::dossier::format::essais::PHOTO;
use crate::simulation::essais::{montrer, scene_de};
use crate::simulation::format::tests::{TEMOIN, complete, svg, texte};

/// Fichier d'un dossier d'essai neuf.
fn chemin(nom: &str) -> PathBuf {
    let dossier = std::env::temp_dir().join(format!(
        "visura-essai-simulation-{nom}-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dossier);
    fs::create_dir_all(&dossier).unwrap();
    dossier.join("simulation.json")
}

fn nettoyer(chemin: &Path) {
    fs::remove_dir_all(chemin.parent().unwrap()).unwrap();
}

fn gardee() -> SimulationGardee {
    SimulationGardee::lire(TEMOIN).unwrap()
}

#[test]
fn une_reprise_remplace_les_photos_deja_simulees_et_s_annule() {
    let (mut simulation, photo) = scene_de(PHOTO);
    simulation.ajouter(Objet::Panneau(Panneau::default()));
    simulation.ajouter_un_dessin_importe(svg("#00ff00"));
    simulation.noter_le_geste(false, true, std::time::Instant::now());
    let avant = texte(&simulation);
    assert_eq!(simulation.deja_simulees(&gardee()), (0, 1));

    simulation.ajouter_du_dossier(gardee());
    // La photo affichée se met à jour
    assert_eq!(simulation.objets().len(), 10);
    assert_eq!(simulation.saisie().bord.len(), 4);
    assert!(simulation.retouche_la_photo());
    assert_eq!(simulation.importes().len(), 6);
    assert_eq!(simulation.deja_simulees(&gardee()), (2, 0));
    // Le même dossier rouvert ne double aucun dessin
    simulation.ajouter_du_dossier(gardee());
    assert_eq!(simulation.importes().len(), 6);

    simulation.annuler();
    simulation.annuler();
    montrer(&mut simulation, &photo);
    // Le cadrage n'est pas une saisie : annuler ne le rend pas
    simulation.photos.get_mut(PHOTO).unwrap().cadrage = None;
    assert_eq!(texte(&simulation), avant);
}

#[test]
fn la_seance_revient_sans_rien_a_annuler_et_sans_activer_l_outil() {
    let chemin = chemin("seance");
    let mut avant = complete();
    avant.reprendre_la_seance(Some(chemin.clone()));
    avant.enregistrer_la_seance();
    assert_eq!(avant.avertissement_de_seance(), None);
    let ecrit = fs::read_to_string(&chemin).unwrap();
    assert_eq!(ecrit, texte(&avant));

    let mut apres = Simulation::default();
    apres.reprendre_la_seance(Some(chemin.clone()));
    assert!(!apres.active());
    assert_eq!(apres.dernier_geste(), None);
    assert_eq!(texte(&apres), ecrit);

    // Rien de changé : rien n'est réécrit ; un cadrage suffit à réécrire
    fs::remove_file(&chemin).unwrap();
    apres.enregistrer_la_seance();
    assert!(!chemin.exists());
    let cadrage = &mut apres.photos.get_mut(PHOTO).unwrap().cadrage;
    cadrage.as_mut().expect("cadrage gardé").lacet += 0.5;
    apres.enregistrer_la_seance();
    assert!(chemin.exists());

    // Plus rien à garder : le fichier est retiré
    apres.photos.clear();
    apres.enregistrer_la_seance();
    assert!(!chemin.exists());
    nettoyer(&chemin);
}

#[test]
fn un_fichier_illisible_est_mis_de_cote() {
    let chemin = chemin("illisible");
    let dossier = chemin.parent().unwrap().to_owned();
    for (rang, texte) in ["{\"format\":", "{\"format\":\"autre\"}"]
        .into_iter()
        .enumerate()
    {
        fs::write(&chemin, texte).unwrap();
        let mut simulation = Simulation::default();
        simulation.reprendre_la_seance(Some(chemin.clone()));
        let avertissement = simulation.avertissement_de_seance().expect("signalé");
        assert!(avertissement.contains("n'a pas pu être reprise"));
        simulation.enregistrer_la_seance();
        let garde = dossier.join(format!("simulation-non-reprise-{}.json", rang + 1));
        assert_eq!(fs::read_to_string(garde).unwrap(), texte);
        assert!(!chemin.exists());
        assert!(simulation.avertissement_de_seance().is_some());
    }
    nettoyer(&chemin);
}

#[test]
fn un_enregistrement_impossible_est_signale_puis_oublie_quand_il_reussit() {
    let chemin = chemin("impossible");
    let (mut simulation, _) = scene_de(PHOTO);
    simulation.reprendre_la_seance(Some(chemin.clone()));
    // Un dossier occupe la place du fichier.
    fs::create_dir_all(chemin.join("occupe")).unwrap();
    simulation.enregistrer_la_seance();
    assert!(simulation.avertissement_de_seance().is_some());
    fs::remove_dir_all(&chemin).unwrap();
    simulation.enregistrer_la_seance();
    assert_eq!(simulation.avertissement_de_seance(), None);
    assert!(chemin.is_file());
    nettoyer(&chemin);
}

#[test]
fn un_geste_annule_ou_refait_est_enregistre() {
    let chemin = chemin("annulation");
    let (mut simulation, _) = scene_de(PHOTO);
    simulation.reprendre_la_seance(Some(chemin.clone()));
    simulation.noter_le_geste(false, true, std::time::Instant::now());
    simulation.enregistrer_la_seance();
    let sans_panneau = texte(&simulation);
    simulation.ajouter(Objet::Panneau(Panneau::default()));
    simulation.noter_le_geste(false, true, std::time::Instant::now());
    simulation.enregistrer_la_seance();
    let avec_panneau = texte(&simulation);
    assert_ne!(avec_panneau, sans_panneau);

    simulation.annuler();
    simulation.enregistrer_la_seance();
    assert_eq!(fs::read_to_string(&chemin).unwrap(), sans_panneau);
    simulation.refaire();
    simulation.enregistrer_la_seance();
    assert_eq!(fs::read_to_string(&chemin).unwrap(), avec_panneau);
    nettoyer(&chemin);
}
