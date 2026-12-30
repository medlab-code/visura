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

fn clic_sur(
    contexte: &Context,
    simulation: &mut Simulation,
    flottant: Option<eframe::egui::Order>,
    pos: Pos2,
) -> Vec<String> {
    use eframe::egui::{Area, Event, Frame, PointerButton, pos2};
    let mut textes = Vec::new();
    let mut exec = |events: Vec<Event>| {
        let entree = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 900.0))),
            events,
            ..RawInput::default()
        };
        let mut sortie = contexte.run_ui(entree, |ui| {
            if let Some(order) = flottant {
                Area::new(Id::unique("panneau_flottant_simulation"))
                    .order(order)
                    .fixed_pos(pos2(12.0, 48.0))
                    .sense(Sense::click_and_drag())
                    .show(ui.ctx(), |ui| {
                        Frame::popup(ui.style()).show(ui, |ui| {
                            ui.set_width(LARGEUR);
                            afficher(ui, simulation, Some(800.0));
                        });
                    });
            } else {
                ui.set_max_width(LARGEUR);
                afficher(ui, simulation, None);
            }
        });
        textes.clear();
        fn lire(shape: &Shape, textes: &mut Vec<String>) {
            match shape {
                Shape::Text(texte) => {
                    textes.push(texte.galley.text().to_owned());
                }
                Shape::Vec(liste) => {
                    for s in liste {
                        lire(s, textes);
                    }
                }
                _ => {}
            }
        }
        for forme in &sortie.shapes {
            lire(&forme.shape, &mut textes);
        }
        sortie.textures_delta.clear();
    };
    exec(vec![Event::PointerMoved(pos)]);
    exec(vec![
        Event::PointerMoved(pos),
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        },
    ]);
    exec(vec![
        Event::PointerMoved(pos),
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        },
    ]);
    exec(vec![Event::PointerMoved(pos)]);
    textes
}

fn centre_du_texte(
    contexte: &Context,
    simulation: &mut Simulation,
    flottant: Option<eframe::egui::Order>,
    attendu: &str,
) -> Option<Pos2> {
    use eframe::egui::{Area, Frame, pos2};
    let entree = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 900.0))),
        ..RawInput::default()
    };
    let mut trouve = None;
    let mut sortie = contexte.run_ui(entree, |ui| {
        if let Some(order) = flottant {
            Area::new(Id::unique("panneau_flottant_simulation"))
                .order(order)
                .fixed_pos(pos2(12.0, 48.0))
                .sense(Sense::click_and_drag())
                .show(ui.ctx(), |ui| {
                    Frame::popup(ui.style()).show(ui, |ui| {
                        ui.set_width(LARGEUR);
                        afficher(ui, simulation, Some(800.0));
                    });
                });
        } else {
            ui.set_max_width(LARGEUR);
            afficher(ui, simulation, None);
        }
    });
    fn lire(shape: &Shape, attendu: &str, trouve: &mut Option<Pos2>) {
        match shape {
            Shape::Text(texte) => {
                if texte.galley.text() == attendu && trouve.is_none() {
                    let r = texte.galley.rect.translate(texte.pos.to_vec2());
                    *trouve = Some(r.center());
                }
            }
            Shape::Vec(liste) => liste.iter().for_each(|s| lire(s, attendu, trouve)),
            _ => {}
        }
    }
    for forme in &sortie.shapes {
        lire(&forme.shape, attendu, &mut trouve);
    }
    sortie.textures_delta.clear();
    trouve
}

#[test]
fn le_menu_ligne_s_ouvre_et_ajoute_une_ligne() {
    use eframe::egui::Order;
    for flottant in [Some(Order::Middle), None] {
        let (mut simulation, _) = scene();
        simulation.aller_a(Etape::Amenager);
        let contexte = Context::default();
        // Stabiliser la hauteur du pied en mode flottant
        centre_du_texte(&contexte, &mut simulation, flottant, "Ligne");
        let pos_ligne = centre_du_texte(&contexte, &mut simulation, flottant, "Ligne")
            .expect("tuile Ligne introuvable");
        let textes = clic_sur(&contexte, &mut simulation, flottant, pos_ligne);
        assert!(
            textes.iter().any(|t| t == "Ligne de bord")
                && textes.iter().any(|t| t == "Axe au milieu"),
            "choix de ligne absent ({flottant:?}) : {textes:?}"
        );
        let pos_bord = centre_du_texte(&contexte, &mut simulation, flottant, "Ligne de bord")
            .expect("entrée Ligne de bord introuvable");
        clic_sur(&contexte, &mut simulation, flottant, pos_bord);
        assert!(
            simulation
                .objets()
                .iter()
                .any(|o| matches!(o.objet, Objet::Ligne(_))),
            "aucune ligne ajoutée ({flottant:?})"
        );
    }
}

#[test]
fn cliquer_dupliquer_dans_la_liste_du_projet_ajoute_une_copie() {
    let (mut simulation, _) = scene();
    simulation.ajouter(Objet::Panneau(Panneau::default()));
    simulation.deselectionner();
    assert_eq!(simulation.objets().len(), 1);
    let contexte = Context::default();
    let mut cote = None;
    let mut ligne_rect = None;
    let entree = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 900.0))),
        ..RawInput::default()
    };
    let mut sortie = contexte.run_ui(entree, |ui| {
        ui.set_max_width(LARGEUR);
        afficher(ui, &mut simulation, None);
        cote = Some(ui.spacing().interact_size.y);
    });
    fn chercher_ligne(shape: &Shape, trouve: &mut Option<Rect>) {
        match shape {
            Shape::Rect(rect)
                if (rect.rect.height()
                    - crate::simulation::panneau_composants::HAUTEUR_DE_LIGNE)
                    .abs()
                    < 0.5
                    && rect.rect.width() > 150.0 =>
            {
                *trouve = Some(rect.rect);
            }
            Shape::Vec(liste) => liste.iter().for_each(|s| chercher_ligne(s, trouve)),
            _ => {}
        }
    }
    for forme in &sortie.shapes {
        chercher_ligne(&forme.shape, &mut ligne_rect);
    }
    sortie.textures_delta.clear();
    let zone = ligne_rect.expect("rectangle de la ligne de liste");
    let cote = cote.expect("cote");
    let y_boutons = (zone.top() + 5.0 + zone.bottom() - 4.0) / 2.0;
    let x_dupliquer = zone.right() - 4.0 - cote - 2.0 - cote / 2.0;
    let cible = pos2(x_dupliquer, y_boutons);
    clic_sur(&contexte, &mut simulation, None, cible);
    assert_eq!(simulation.objets().len(), 2);
    assert_eq!(simulation.objet_en_page(), Some(1));
}
