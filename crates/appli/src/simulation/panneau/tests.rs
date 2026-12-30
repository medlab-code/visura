// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

use eframe::egui::epaint::Shape;
use eframe::egui::{Context, Pos2, RawInput, Rect, vec2};

use coeur::simulation::objets::{BandeCyclable, Objet, Panneau};

use super::*;
use crate::simulation::essais::scene;
use crate::simulation::export::Situation;

/// Une image du panneau flottant ; sa largeur et ses textes.
fn image(contexte: &Context, simulation: &mut Simulation, largeur: f32) -> (f32, Vec<String>) {
    let entree = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 2000.0))),
        ..RawInput::default()
    };
    let mut prise = 0.0;
    let sortie = contexte.run_ui(entree, |ui| {
        ui.set_max_width(largeur);
        afficher(ui, simulation, Some(1800.0));
        prise = ui.min_rect().width();
    });
    let mut textes = Vec::new();
    fn lire(shape: &Shape, textes: &mut Vec<String>) {
        match shape {
            Shape::Text(texte) => textes.push(texte.galley.text().to_owned()),
            Shape::Vec(liste) => liste.iter().for_each(|s| lire(s, textes)),
            _ => {}
        }
    }
    for forme in &sortie.shapes {
        lire(&forme.shape, &mut textes);
    }
    let mut sortie = sortie;
    sortie.textures_delta.clear();
    (prise, textes)
}

/// Deux images : la seconde connaît la hauteur du pied.
fn verifier(simulation: &mut Simulation, attendu: &str) {
    for largeur in [LARGEUR, LARGEUR_ETROITE] {
        let contexte = Context::default();
        image(&contexte, simulation, largeur);
        let (prise, textes) = image(&contexte, simulation, largeur);
        assert!(prise <= largeur + 0.5, "{attendu} : {prise} > {largeur}");
        assert!(
            textes.iter().any(|t| t == attendu),
            "{attendu} : {textes:?}"
        );
    }
}

#[test]
fn chaque_etape_s_affiche_sans_s_elargir() {
    let (mut simulation, _) = scene();
    simulation.export.situation = Some(Situation {
        chargement: false,
        calcul: false,
        taille_max: 8192,
        vehicule_a_masquer: true,
    });
    simulation
        .export
        .echouer(&"/un/dossier/très/long".repeat(8));
    simulation.export.dossier = Some(std::env::temp_dir());
    simulation.ajouter(Objet::Bande(BandeCyclable::default()));
    simulation.ajouter(Objet::Panneau(Panneau {
        decalage: 1.2,
        ..Panneau::default()
    }));
    simulation.deselectionner();
    for (etape, attendu) in [
        (Etape::Caler, "La route"),
        (Etape::Retoucher, "Déjà retouché"),
        (Etape::Amenager, "Dans le projet"),
        (Etape::Presenter, "Images à enregistrer"),
    ] {
        simulation.aller_a(etape);
        verifier(&mut simulation, attendu);
    }
    simulation.choisir(1);
    verifier(&mut simulation, "Emplacement");
    simulation.choisir(0);
    verifier(&mut simulation, "Intervalle entre les vélos");
}

#[test]
fn les_etapes_s_affichent_sans_rien_de_saisi() {
    let (mut simulation, _) = scene();
    simulation.aller_a(Etape::Caler);
    for tache in [
        crate::simulation::Pointage::Traits,
        crate::simulation::Pointage::Bord,
    ] {
        simulation.choisir_le_pointage(tache);
        simulation.effacer_la_liste();
    }
    for etape in Etape::TOUTES {
        simulation.aller_a(etape);
        verifier(&mut simulation, etape.nom());
    }
}

#[test]
fn replie_le_panneau_ne_garde_que_son_en_tete() {
    let (mut simulation, _) = scene();
    simulation.replie = true;
    let (_, textes) = image(&Context::default(), &mut simulation, LARGEUR);
    assert!(textes.iter().any(|t| t == "Simulation"));
    assert!(!textes.iter().any(|t| t == "Caler"));
}

/// Position `y` du texte exact `attendu` dans le rendu du panneau flottant.
fn position_du_texte(
    contexte: &Context,
    simulation: &mut Simulation,
    hauteur_max: Option<f32>,
    attendu: &str,
) -> (Option<f32>, Vec<String>) {
    let entree = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 2000.0))),
        ..RawInput::default()
    };
    let mut sortie = contexte.run_ui(entree, |ui| {
        ui.set_max_width(LARGEUR);
        afficher(ui, simulation, hauteur_max);
    });
    let mut textes = Vec::new();
    let mut trouve = None;
    fn lire(shape: &Shape, attendu: &str, textes: &mut Vec<String>, trouve: &mut Option<f32>) {
        match shape {
            Shape::Text(texte) => {
                let contenu = texte.galley.text();
                if contenu == attendu && trouve.is_none() {
                    *trouve = Some(texte.pos.y);
                }
                textes.push(contenu.to_owned());
            }
            Shape::Vec(liste) => liste.iter().for_each(|s| lire(s, attendu, textes, trouve)),
            _ => {}
        }
    }
    for forme in &sortie.shapes {
        lire(&forme.shape, attendu, &mut textes, &mut trouve);
    }
    sortie.textures_delta.clear();
    (trouve, textes)
}

#[test]
fn l_alerte_de_recul_ne_decale_pas_les_reglages() {
    for hauteur_max in [Some(1200.0), None] {
        let (mut simulation, _) = scene();
        let loin = Panneau {
            decalage: 2.5,
            ..Panneau::default()
        };
        simulation.ajouter(Objet::Panneau(loin));
        simulation.choisir(0);
        let contexte = Context::default();
        let (y_sans, textes_sans) =
            position_du_texte(&contexte, &mut simulation, hauteur_max, "Emplacement");
        let y_sans = y_sans.expect("Emplacement absent sans alerte");
        assert!(simulation.alertes_a_voir(0).is_empty());
        assert!(!textes_sans.iter().any(|t| t == "Un peu près de la route."));

        let pres = Panneau {
            decalage: 1.5,
            ..loin
        };
        simulation.changer(0, Objet::Panneau(pres));
        assert!(!simulation.alertes_a_voir(0).is_empty());
        // Deux images pour stabiliser la hauteur mémorisée du pied en mode flottant
        position_du_texte(&contexte, &mut simulation, hauteur_max, "Emplacement");
        let (y_avec, textes_avec) =
            position_du_texte(&contexte, &mut simulation, hauteur_max, "Emplacement");
        let y_avec = y_avec.expect("Emplacement absent avec alerte");
        assert!(
            textes_avec.iter().any(|t| t == "Un peu près de la route."),
            "alerte absente ({hauteur_max:?}) : {textes_avec:?}"
        );
        assert_eq!(
            y_sans, y_avec,
            "le haut des réglages a bougé ({hauteur_max:?})"
        );
    }
}
