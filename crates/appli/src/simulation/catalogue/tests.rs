// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

use std::time::Instant;

use coeur::simulation::objets::{BandeCyclable, ObjetPose};
use eframe::egui::{Context, Event, Key, Modifiers, Pos2, RawInput, Rect, vec2};

use super::grille::tests::cartes;
use super::*;
use crate::boite::boite_infos::essais::clic;
use crate::simulation::essais::{deux_vues, montrer, scene};

const ECRANS: [[f32; 2]; 2] = [[1366.0, 768.0], [1920.0, 1080.0]];

fn modele(code: &str) -> Modele {
    Modele::par_code(code).expect("modèle")
}

/// Une image de la fenêtre ; son emplacement.
fn image_a(
    contexte: &Context,
    simulation: &mut Simulation,
    [largeur, hauteur]: [f32; 2],
    events: Vec<Event>,
) -> Option<Rect> {
    let entree = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(largeur, hauteur))),
        events,
        ..RawInput::default()
    };
    let mut prise = None;
    let mut sortie = contexte.run_ui(entree, |ui| prise = fenetre(ui.ctx(), simulation));
    sortie.textures_delta.clear();
    prise
}

fn image(contexte: &Context, simulation: &mut Simulation, events: Vec<Event>) -> Option<Rect> {
    image_a(contexte, simulation, ECRANS[0], events)
}

/// La fenêtre ouverte et posée.
fn ouverte(simulation: &mut Simulation, geste: Geste) -> Context {
    simulation.ouvrir_le_catalogue(geste);
    assert!(simulation.catalogue_ouvert());
    let contexte = Context::default();
    image(&contexte, simulation, Vec::new());
    image(&contexte, simulation, Vec::new());
    contexte
}

fn touche(key: Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

fn panneau(simulation: &Simulation, rang: usize) -> Panneau {
    simulation.panneau_de(rang).expect("panneau")
}

fn avec_un_panneau(code: &str) -> Simulation {
    let (mut simulation, _) = scene();
    simulation.ajouter(Objet::Panneau(Panneau {
        dessins: [Some(Dessin::Modele(modele(code))), None, None],
        ..Panneau::default()
    }));
    simulation
}

fn geste_fini(simulation: &mut Simulation) {
    simulation.noter_le_geste(false, true, Instant::now());
}

/// `choix` change les objets, et un seul « Annuler » les rend.
fn en_un_geste(simulation: &mut Simulation, geste: Geste, choix: Choix) -> Vec<ObjetPose> {
    geste_fini(simulation);
    let avant = simulation.objets().to_vec();
    let numero = simulation.dernier_geste();
    simulation.ouvrir_le_catalogue(geste);
    simulation.choisir_au_catalogue(choix);
    geste_fini(simulation);
    assert!(!simulation.catalogue_ouvert());
    let apres = simulation.objets().to_vec();
    assert_ne!(apres, avant, "{geste:?} {choix:?}");
    assert_ne!(simulation.dernier_geste(), numero);
    simulation.annuler();
    assert_eq!(simulation.objets(), avant, "{geste:?} {choix:?}");
    assert_eq!(simulation.dernier_geste(), numero);
    simulation.refaire();
    assert_eq!(simulation.objets(), apres);
    apres
}

#[test]
fn chaque_usage_fait_un_seul_geste_a_annuler() {
    let lieu_dit = 2;
    for choix in [Choix::Modele(modele("AB4")), Choix::Texte(lieu_dit)] {
        let mut simulation = avec_un_panneau("C113");
        en_un_geste(&mut simulation, Geste::Ajouter, choix);
        assert_eq!(simulation.objets().len(), 2);

        let mut simulation = avec_un_panneau("C113");
        simulation.choisir(0);
        en_un_geste(&mut simulation, Geste::Remplacer(0), choix);
        assert_eq!(simulation.objets().len(), 1);

        let mut simulation = avec_un_panneau("C113");
        simulation.choisir(0);
        en_un_geste(&mut simulation, Geste::Dessous, choix);
        simulation.choisir(0);
        assert_eq!(dessins_de(&panneau(&simulation, 0)).len(), 2);
    }
}

#[test]
fn un_dessin_sous_le_premier_se_change_et_une_balise_prend_tout_le_mat() {
    let mut simulation = avec_un_panneau("C113");
    simulation.choisir(0);
    simulation.ouvrir_le_catalogue(Geste::Dessous);
    simulation.choisir_au_catalogue(Choix::Modele(modele("M1 150 m")));
    simulation.ouvrir_le_catalogue(Geste::Remplacer(1));
    assert_eq!(simulation.titre_du_catalogue(), "Remplacer le M1 150 m");
    simulation.choisir_au_catalogue(Choix::Modele(modele("M9z RAPPEL")));
    assert_eq!(
        dessins_de(&panneau(&simulation, 0)),
        ["C113", "M9z RAPPEL"].map(|c| Dessin::Modele(modele(c)))
    );
    simulation.ouvrir_le_catalogue(Geste::Remplacer(0));
    simulation.choisir_au_catalogue(Choix::Modele(modele("J1")));
    assert_eq!(
        dessins_de(&panneau(&simulation, 0)),
        [Dessin::Modele(modele("J1"))]
    );
}

#[test]
fn sous_un_autre_panneau_la_balise_est_grisee_avec_la_raison() {
    let mut simulation = avec_un_panneau("C113");
    simulation.choisir(0);
    for (geste, raison) in [
        (Geste::Ajouter, None),
        (Geste::Remplacer(0), None),
        (Geste::Dessous, Some(BALISE_SOUS_UN_PANNEAU)),
    ] {
        simulation.ouvrir_le_catalogue(geste);
        let catalogue = simulation.catalogue.as_mut().expect("ouvert");
        catalogue.recherche = "j1".into();
        assert_eq!(simulation.sections()[0].cartes[0].code, "J1");
        assert_eq!(
            simulation.sections()[0].cartes[0].raison,
            raison,
            "{geste:?}"
        );
        simulation.catalogue = None;
    }
}

#[test]
fn les_titres_et_les_proposes_suivent_l_usage() {
    let mut simulation = avec_un_panneau("C113");
    simulation.ajouter(Objet::Bande(BandeCyclable::default()));
    simulation.ouvrir_le_catalogue(Geste::Ajouter);
    assert_eq!(simulation.titre_du_catalogue(), "Choisir un panneau");
    let titres: Vec<_> = simulation
        .sections()
        .iter()
        .filter_map(|s| s.titre)
        .collect();
    assert_eq!(
        titres,
        [
            "Pour votre bande cyclable",
            "Les plus utiles en rase campagne",
            TITRE_DES_TEXTES,
        ]
    );
    simulation.choisir(0);
    simulation.ouvrir_le_catalogue(Geste::Remplacer(0));
    assert_eq!(simulation.titre_du_catalogue(), "Remplacer le C113");
    simulation.ouvrir_le_catalogue(Geste::Dessous);
    assert_eq!(simulation.titre_du_catalogue(), "Ajouter dessous");
    assert_eq!(
        simulation.sections()[0].titre,
        Some("Les panonceaux courants")
    );
}

#[test]
fn mes_dessins_n_apparait_qu_avec_un_dessin_porte() {
    let mut simulation = avec_un_panneau("C113");
    assert!(!simulation.rubriques().contains(&Rubrique::MesDessins));
    simulation.ouvrir_le_catalogue(Geste::Ajouter);
    simulation.choisir_au_catalogue(Choix::Texte(0));
    assert!(simulation.rubriques().contains(&Rubrique::MesDessins));
    let rang = simulation.choisi().expect("posé");
    simulation.supprimer(rang);
    assert!(!simulation.rubriques().contains(&Rubrique::MesDessins));
}

#[test]
fn chaque_rubrique_tient_dans_les_deux_ecrans() {
    let mut simulation = avec_un_panneau("C113");
    simulation.ouvrir_le_catalogue(Geste::Ajouter);
    simulation.choisir_au_catalogue(Choix::Texte(7));
    for ecran in ECRANS {
        simulation.ouvrir_le_catalogue(Geste::Ajouter);
        let contexte = Context::default();
        let rubriques = simulation.rubriques();
        assert!(rubriques.len() > 10);
        for rubrique in rubriques {
            simulation.catalogue.as_mut().expect("ouvert").rubrique = rubrique;
            image_a(&contexte, &mut simulation, ecran, Vec::new());
            let zone = image_a(&contexte, &mut simulation, ecran, Vec::new()).expect("fenêtre");
            let dedans = Rect::from_min_size(Pos2::ZERO, vec2(ecran[0], ecran[1])).shrink(24.0);
            assert!(
                dedans.contains_rect(zone),
                "{rubrique:?} : {zone} {ecran:?}"
            );
            assert!(zone.width() <= 1242.0 && zone.height() <= 942.0, "{zone}");
            let posees = cartes(&contexte);
            assert!(!posees.is_empty(), "{rubrique:?}");
            for (carte, vue) in posees {
                assert!(zone.contains_rect(vue), "{rubrique:?} : {vue}");
                assert!(
                    carte.left() >= vue.left() && carte.right() <= vue.right(),
                    "{rubrique:?} : {carte} hors de {vue}"
                );
            }
        }
    }
}

#[test]
fn seules_les_vignettes_vues_se_font_peu_a_peu_sans_garder_de_dessin() {
    let (mut simulation, _) = scene();
    let contexte = ouverte(&mut simulation, Geste::Ajouter);
    let premieres = simulation.vignettes.nombre();
    assert!(premieres >= 1);
    for _ in 0..80 {
        image(&contexte, &mut simulation, Vec::new());
    }
    let vues = cartes(&contexte)
        .into_iter()
        .filter(|(carte, vue)| carte.intersects(*vue))
        .count();
    assert!(premieres < vues, "{premieres} {vues}");
    assert_eq!(simulation.vignettes.nombre(), vues);
    assert!(simulation.importes().is_empty());
}

#[test]
fn echap_vide_la_recherche_puis_ferme_sans_effet() {
    let mut simulation = avec_un_panneau("C113");
    let avant = simulation.objets().to_vec();
    let contexte = ouverte(&mut simulation, Geste::Ajouter);
    // Le champ a la main à l'ouverture
    image(&contexte, &mut simulation, vec![Event::Text("stop".into())]);
    assert_eq!(
        simulation.catalogue.as_ref().expect("ouvert").recherche,
        "stop"
    );
    image(&contexte, &mut simulation, vec![touche(Key::Escape)]);
    assert_eq!(simulation.catalogue.as_ref().expect("ouvert").recherche, "");
    image(&contexte, &mut simulation, Vec::new());
    image(&contexte, &mut simulation, vec![Event::Text("ab".into())]);
    assert_eq!(
        simulation.catalogue.as_ref().expect("ouvert").recherche,
        "ab"
    );
    image(&contexte, &mut simulation, vec![touche(Key::Escape)]);
    image(&contexte, &mut simulation, vec![touche(Key::Escape)]);
    assert!(!simulation.catalogue_ouvert());
    assert_eq!(simulation.objets(), avant);
}

#[test]
fn entree_prend_la_premiere_reponse() {
    let (mut simulation, _) = scene();
    let contexte = ouverte(&mut simulation, Geste::Ajouter);
    // Sans recherche, ou sans réponse, rien
    image(&contexte, &mut simulation, vec![touche(Key::Enter)]);
    image(&contexte, &mut simulation, Vec::new());
    image(&contexte, &mut simulation, vec![Event::Text("zzz".into())]);
    image(&contexte, &mut simulation, vec![touche(Key::Enter)]);
    assert!(simulation.catalogue_ouvert() && simulation.objets().is_empty());
    image(&contexte, &mut simulation, vec![touche(Key::Escape)]);
    image(&contexte, &mut simulation, Vec::new());
    image(
        &contexte,
        &mut simulation,
        vec![Event::Text("b1470".into())],
    );
    image(&contexte, &mut simulation, vec![touche(Key::Enter)]);
    assert!(!simulation.catalogue_ouvert());
    assert_eq!(
        panneau(&simulation, 0).dessins[0],
        Some(Dessin::Modele(modele("B14 70")))
    );
}

#[test]
fn un_clic_a_cote_ferme_et_un_clic_sur_une_carte_choisit() {
    let (mut simulation, _) = scene();
    let contexte = ouverte(&mut simulation, Geste::Ajouter);
    let cliquer = |simulation: &mut Simulation, contexte: &Context, place: Pos2| {
        image(contexte, simulation, vec![Event::PointerMoved(place)]);
        image(contexte, simulation, vec![clic(place, true)]);
        image(contexte, simulation, vec![clic(place, false)]);
    };
    cliquer(&mut simulation, &contexte, Pos2::new(5.0, 5.0));
    assert!(!simulation.catalogue_ouvert() && simulation.objets().is_empty());
    let contexte = ouverte(&mut simulation, Geste::Ajouter);
    let premiere = cartes(&contexte)[0].0.center();
    cliquer(&mut simulation, &contexte, premiere);
    assert!(!simulation.catalogue_ouvert());
    assert_eq!(simulation.objets().len(), 1);
}

#[test]
fn elle_se_ferme_sans_rien_faire_quand_son_point_de_depart_disparait() {
    let changements: [fn(&mut Simulation); 3] = [
        |s| s.supprimer(0),
        |s| s.aller_a(Etape::Caler),
        |s| s.definir_active(false),
    ];
    for changer in changements {
        let mut simulation = avec_un_panneau("C113");
        simulation.choisir(0);
        let contexte = ouverte(&mut simulation, Geste::Remplacer(0));
        changer(&mut simulation);
        let apres = simulation.objets().to_vec();
        image(&contexte, &mut simulation, Vec::new());
        assert!(!simulation.catalogue_ouvert());
        assert_eq!(simulation.objets(), apres);
    }
    let (mut simulation, _, autre) = deux_vues();
    let contexte = ouverte(&mut simulation, Geste::Ajouter);
    let premiere = crate::mesures::mesure_largeur::essais::fiche("a", 0.0);
    assert_ne!(premiere.id, autre.id);
    montrer(&mut simulation, &premiere);
    image(&contexte, &mut simulation, Vec::new());
    assert!(!simulation.catalogue_ouvert());
}
