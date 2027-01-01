// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

use coeur::simulation::direction::{Fond, PanneauCompose};
use coeur::simulation::objets::{Dessin, Objet, Panneau};
use eframe::egui::epaint::ClippedShape;
use eframe::egui::{Event, Key, Modifiers, Pos2, RawInput, Rect, Shape, vec2};

use super::*;
use crate::boite::boite_infos::essais::clic;
use crate::dossier::format::essais::PHOTO;
use crate::simulation::essais::{scene, scene_de};
use crate::simulation::format::SimulationGardee;
use crate::simulation::textures_panneaux::{COTE, marge};

fn agglomeration(nom: &str) -> PanneauCompose {
    PanneauCompose::Agglomeration {
        sortie: false,
        nom: nom.into(),
        commune: None,
        route: None,
        hauteur: 100.0,
    }
}

fn avec(saisie: &PanneauCompose) -> Simulation {
    let (mut simulation, _) = scene();
    simulation.ajouter_un_panneau_a_texte(saisie);
    simulation
}

fn dessin_de(simulation: &Simulation, objet: usize) -> &import::DessinImporte {
    let Objet::Panneau(panneau) = simulation.objets()[objet].objet else {
        panic!("un panneau");
    };
    let Some(Dessin::Importe(rang)) = panneau.dessins[0] else {
        panic!("un dessin composé");
    };
    &simulation.importes()[rang as usize]
}

fn nom_de(simulation: &Simulation, objet: usize) -> &str {
    &dessin_de(simulation, objet).nom
}

/// Valide `nom` comme le fait le formulaire du panneau choisi.
fn saisir(simulation: &mut Simulation, objet: usize, nom: &str) -> Option<String> {
    let Some(Dessin::Importe(rang)) = (match simulation.objets()[objet].objet {
        Objet::Panneau(panneau) => panneau.dessins[0],
        _ => None,
    }) else {
        panic!("un dessin composé");
    };
    let mut brouillon = simulation
        .prendre_le_brouillon(objet, 0, rang)
        .expect("brouillon");
    brouillon.saisie = agglomeration(nom);
    simulation.prendre_en_compte(&mut brouillon);
    let refus = brouillon.refus.clone();
    simulation.brouillons.push(brouillon);
    refus
}

#[test]
fn un_panneau_compose_est_un_dessin_a_sa_taille_qui_ne_se_regle_pas() {
    let mut saisie = agglomeration("SAINT-SEINE-L’ABBAYE");
    *hauteur_de(&mut saisie) = 400.0;
    let mut dessin = import::composer(&saisie).expect("composé");
    assert_eq!(dessin.nom, "EB10 SAINT-SEINE-L’ABBAYE");
    let taille = saisie.composer().expect("composé").taille;
    assert_eq!(dessin.taille, taille);
    assert!(taille[0] > import::LARGEURS_IMPORTEES[1], "{taille:?}");
    dessin.regler_la_largeur(1.0);
    assert_eq!(dessin.taille, taille);
    let mut simulation = avec(&saisie);
    simulation.regler_la_largeur_importee(0, 1.0);
    assert_eq!(dessin_de(&simulation, 0).taille, taille);
    assert_eq!(simulation.dimensions_importees(), [taille]);
}

#[test]
fn modifier_donne_un_autre_dessin_qu_on_annule_et_refait_en_un_geste() {
    let mut simulation = avec(&agglomeration("BOURG"));
    assert_eq!(saisir(&mut simulation, 0, "BEAUNE"), None);
    assert_eq!(saisir(&mut simulation, 0, "NOLAY"), None);
    assert_eq!(nom_de(&simulation, 0), "EB10 NOLAY");
    simulation.annuler();
    assert_eq!(nom_de(&simulation, 0), "EB10 BEAUNE");
    // Le panneau reste choisi : son formulaire ne disparaît pas
    assert_eq!(simulation.choisi(), Some(0));
    simulation.annuler();
    assert_eq!(nom_de(&simulation, 0), "EB10 BOURG");
    simulation.refaire();
    assert_eq!(nom_de(&simulation, 0), "EB10 BEAUNE");
    // Une saisie déjà dessinée reprend son dessin
    assert_eq!(saisir(&mut simulation, 0, "BOURG"), None);
    assert_eq!(simulation.importes().len(), 3);
}

#[test]
fn un_seul_des_deux_panneaux_au_meme_dessin_change() {
    let mut simulation = avec(&agglomeration("BOURG"));
    simulation.ajouter_un_panneau_a_texte(&agglomeration("BOURG"));
    assert_eq!(simulation.importes().len(), 1);
    saisir(&mut simulation, 1, "BEAUNE");
    assert_eq!(nom_de(&simulation, 0), "EB10 BOURG");
    assert_eq!(nom_de(&simulation, 1), "EB10 BEAUNE");
}

#[test]
fn une_saisie_refusee_garde_le_dessin_et_dit_pourquoi() {
    let mut simulation = avec(&agglomeration("BOURG"));
    let geste = simulation.dernier_geste();
    let refus = saisir(&mut simulation, 0, "  ").expect("refus");
    assert!(refus.contains("vide"), "{refus}");
    assert_eq!(nom_de(&simulation, 0), "EB10 BOURG");
    assert_eq!(simulation.importes().len(), 1);
    assert_eq!(simulation.dernier_geste(), geste);
    assert_eq!(simulation.brouillons[0].saisie, agglomeration("  "));
}

#[test]
fn les_distances_prennent_la_virgule() {
    let mut saisie = PanneauCompose::fleches();
    if let PanneauCompose::Fleches { lames, .. } = &mut saisie {
        lames[0].mentions[0].distance = Some("4.5".into());
    }
    mettre_au_propre(&mut saisie);
    let PanneauCompose::Fleches { lames, .. } = saisie else {
        panic!("flèches");
    };
    assert_eq!(lames[0].mentions[0].distance.as_deref(), Some("4,5"));
}

#[test]
fn les_villes_d_une_lame_d21_se_rangent_par_distance_decroissante() {
    use coeur::simulation::direction::{Mention, Sens};

    let saisie = PanneauCompose::Fleches {
        sens: Sens::Droite,
        lames: vec![coeur::simulation::direction::Lame {
            fond: Fond::Blanc,
            mentions: vec![
                Mention {
                    texte: "AUXANT".into(),
                    italique: false,
                    distance: Some("5".into()),
                },
                Mention {
                    texte: "BEAUNE".into(),
                    italique: false,
                    distance: Some("18".into()),
                },
            ],
        }],
        route: None,
        hauteur: 100.0,
    };
    let mut simulation = avec(&PanneauCompose::fleches());
    let Some(Dessin::Importe(rang)) = (match simulation.objets()[0].objet {
        Objet::Panneau(panneau) => panneau.dessins[0],
        _ => None,
    }) else {
        panic!("un dessin composé");
    };
    let mut brouillon = simulation
        .prendre_le_brouillon(0, 0, rang)
        .expect("brouillon");
    brouillon.saisie = saisie;
    simulation.prendre_en_compte(&mut brouillon);
    assert_eq!(brouillon.refus, None);
    let PanneauCompose::Fleches { lames, .. } = &brouillon.saisie else {
        panic!("flèches");
    };
    let obtenu: Vec<_> = lames[0]
        .mentions
        .iter()
        .map(|m| (m.texte.as_str(), m.distance.as_deref()))
        .collect();
    assert_eq!(obtenu, [("BEAUNE", Some("18")), ("AUXANT", Some("5"))]);
    assert!(dessin_de(&simulation, 0).compose.is_some());
}

#[test]
fn les_saisies_naturelles_d29_et_eb10_sont_nettoyees() {
    use coeur::simulation::direction::{Hameau, MentionHameau, Sens};

    // D29 : suffixe « km » retiré et hauteur abaissée à 62,5 mm pour 2 mentions
    let mut hameau = PanneauCompose::Hameaux {
        panneaux: vec![Hameau {
            sens: Sens::Droite,
            mentions: vec![
                MentionHameau {
                    texte: "le Moulin".into(),
                    distance: Some("2.5 km".into()),
                },
                MentionHameau {
                    texte: "la Forge".into(),
                    distance: Some("4 KM".into()),
                },
            ],
        }],
        hauteur: 100.0,
    };
    mettre_au_propre(&mut hameau);
    let PanneauCompose::Hameaux { panneaux, hauteur } = &hameau else {
        panic!("hameaux");
    };
    assert_eq!(*hauteur, 62.5);
    assert_eq!(panneaux[0].mentions[0].distance.as_deref(), Some("2,5"));
    assert_eq!(panneaux[0].mentions[1].distance.as_deref(), Some("4"));
    assert!(hameau.composer().is_ok());

    // EB10 : préposition de commune passée en minuscules
    for (saisi, attendu) in [
        ("De SAINT-AUBIN", "de SAINT-AUBIN"),
        ("DE LA ROCHE", "de la ROCHE"),
        ("D'ARCEAU", "d'ARCEAU"),
    ] {
        let mut agglo = PanneauCompose::Agglomeration {
            sortie: false,
            nom: "BOURG".into(),
            commune: Some(saisi.into()),
            route: None,
            hauteur: 100.0,
        };
        mettre_au_propre(&mut agglo);
        let PanneauCompose::Agglomeration { commune, .. } = &agglo else {
            panic!("agglo");
        };
        assert_eq!(commune.as_deref(), Some(attendu));
        assert!(agglo.composer().is_ok());
    }
}

#[test]
fn seule_la_saisie_est_gardee_et_la_reprise_ne_double_pas_le_dessin() {
    let (mut simulation, _) = scene_de(PHOTO);
    for (.., saisie) in modeles_a_texte() {
        simulation.ajouter_un_panneau_a_texte(&saisie);
    }
    assert_eq!(simulation.importes().len(), 8);
    let texte = simulation.a_garder().expect("écriture").expect("à garder");
    assert!(texte.contains("\"compose\"") && !texte.contains("<svg"));
    let gardee = SimulationGardee::lire(&texte).expect("lecture");
    assert_eq!(simulation.deja_simulees(&gardee), (1, 0));
    simulation.ajouter_du_dossier(gardee);
    assert_eq!(simulation.importes().len(), 8);
    let mut relue = Simulation::default();
    relue.integrer(SimulationGardee::lire(&texte).expect("lecture"));
    assert_eq!(relue.a_garder().expect("écriture"), Some(texte));
    for (a, b) in relue.importes().iter().zip(simulation.importes()) {
        assert!(a.compose == b.compose && a.taille == b.taille);
        assert!(a.image.data() == b.image.data());
    }
}

/// Couleur de la texture à `[x, y]` mètres du coin haut gauche du panneau.
fn couleur(dessin: &import::DessinImporte, [x, y]: [f64; 2]) -> [u8; 3] {
    let dedans = f64::from(COTE - 2 * marge());
    let [px, py] = [x / dessin.taille[0], y / dessin.taille[1]]
        .map(|part| (f64::from(marge()) + part * dedans) as u32);
    let texel = dessin.image.pixel(px, py).expect("texel");
    [texel.red(), texel.green(), texel.blue()]
}

fn contient(dessin: &import::DessinImporte, voulue: [u8; 3]) -> bool {
    dessin
        .image
        .pixels()
        .iter()
        .any(|t| [t.red(), t.green(), t.blue()] == voulue && t.alpha() == 255)
}

#[test]
fn chaque_sorte_de_panneau_se_dessine_a_ses_couleurs() {
    const ROUGE: [u8; 3] = [0xc8, 0x1d, 0x25];
    const BLANC: [u8; 3] = [0xe8, 0xe8, 0xe6];
    const NOIR: [u8; 3] = [0x1b, 0x1d, 0x1f];
    const VERT: [u8; 3] = [0x0f, 0x7a, 0x43];
    let composer = |saisie: &PanneauCompose| import::composer(saisie).expect("composé");

    let entree = composer(&agglomeration("BOURG"));
    let milieu = entree.taille[1] / 2.0;
    assert_eq!(couleur(&entree, [0.028, milieu]), ROUGE);
    assert_eq!(couleur(&entree, [0.065, milieu]), BLANC);
    assert!(contient(&entree, NOIR));

    let sortie = composer(&modeles_a_texte()[1].2);
    assert_eq!(couleur(&sortie, [0.008, sortie.taille[1] / 2.0]), NOIR);
    assert!(contient(&sortie, ROUGE));

    let lieu = composer(&PanneauCompose::lieu_dit());
    assert_eq!(couleur(&lieu, [0.015, lieu.taille[1] / 2.0]), NOIR);
    assert!(contient(&lieu, BLANC));

    let mut saisie = PanneauCompose::fleches();
    if let PanneauCompose::Fleches { lames, .. } = &mut saisie {
        lames[0].fond = Fond::Vert;
    }
    let fleche = composer(&saisie);
    assert_eq!(couleur(&fleche, [0.04, fleche.taille[1] / 2.0]), VERT);
    assert!(contient(&fleche, BLANC));

    let hameau = composer(&PanneauCompose::hameaux());
    let [largeur, hauteur] = hameau.taille;
    // Flèche à droite : blanc jusqu'au sommet, noir dans les coins
    assert_eq!(couleur(&hameau, [largeur - 0.01, hauteur / 2.0]), BLANC);
    assert_eq!(couleur(&hameau, [largeur - 0.01, 0.01]), NOIR);
    assert_eq!(couleur(&hameau, [0.015, hauteur / 2.0]), BLANC);
}

#[test]
fn les_presignalisations_se_dessinent_a_leurs_couleurs() {
    const BLANC: [u8; 3] = [0xe8, 0xe8, 0xe6];
    const NOIR: [u8; 3] = [0x1b, 0x1d, 0x1f];
    const VERT: [u8; 3] = [0x0f, 0x7a, 0x43];
    let composer = |saisie: &PanneauCompose| import::composer(saisie).expect("composé");
    for mut saisie in [PanneauCompose::carrefour(), PanneauCompose::giratoire()] {
        if let PanneauCompose::Carrefour { branches, .. } = &mut saisie {
            branches[1].blocs[0].fond = Fond::Vert;
        }
        let dessin = composer(&saisie);
        // Listel noir, fond blanc, encart vert
        assert_eq!(couleur(&dessin, [0.01, dessin.taille[1] / 2.0]), NOIR);
        assert_eq!(couleur(&dessin, [0.04, dessin.taille[1] / 2.0]), BLANC);
        assert!(contient(&dessin, VERT), "{}", saisie.code());
    }
    let mut saisie = PanneauCompose::presignalisation();
    if let PanneauCompose::Presignalisation { registres, .. } = &mut saisie {
        registres[0].fond = Fond::Vert;
    }
    let dessin = composer(&saisie);
    let [largeur, hauteur] = dessin.taille;
    assert_eq!(couleur(&dessin, [largeur / 2.0, 0.02]), VERT);
    assert_eq!(couleur(&dessin, [largeur / 2.0, hauteur - 0.03]), BLANC);
    assert!(contient(&dessin, NOIR));
}

/// Une image de l'interface, puis ce que fait l'application après elle.
fn image(contexte: &Context, simulation: &mut Simulation, events: Vec<Event>) -> Vec<ClippedShape> {
    let entree = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 3000.0))),
        events,
        ..RawInput::default()
    };
    let mut sortie = contexte.run_ui(entree, |ui| {
        crate::simulation::panneau::afficher(ui, simulation, None);
        simulation.valider_les_saisies_quittees(ui.ctx());
    });
    sortie.textures_delta.clear();
    sortie.shapes
}

fn touche(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

/// Clique dans le champ du nom et remplace son texte par `nom`, sans le quitter.
fn taper(contexte: &Context, simulation: &mut Simulation, nom: &str) {
    image(contexte, simulation, Vec::new());
    let champ = Id::unique(("panneau_texte", (0_usize, 0_usize), "nom"));
    let centre = contexte.read_response(champ).expect("champ").rect.center();
    image(contexte, simulation, vec![Event::PointerMoved(centre)]);
    image(contexte, simulation, vec![clic(centre, true)]);
    image(contexte, simulation, vec![clic(centre, false)]);
    let tout = touche(Key::A, Modifiers::COMMAND);
    image(contexte, simulation, vec![tout]);
    image(contexte, simulation, vec![Event::Text(nom.into())]);
}

fn entree(contexte: &Context, simulation: &mut Simulation) {
    image(
        contexte,
        simulation,
        vec![touche(Key::Enter, Modifiers::NONE)],
    );
}

#[test]
fn le_formulaire_prend_la_saisie_a_entree_ou_quand_le_champ_perd_la_main() {
    let mut simulation = avec(&agglomeration("BOURG"));
    let contexte = Context::default();
    taper(&contexte, &mut simulation, "BEAUNE");
    assert_eq!(
        nom_de(&simulation, 0),
        "EB10 BOURG",
        "rien pendant la frappe"
    );
    assert_eq!(simulation.importes().len(), 1);
    entree(&contexte, &mut simulation);
    assert_eq!(nom_de(&simulation, 0), "EB10 BEAUNE");

    // Appui hors du panneau, sur la photo
    taper(&contexte, &mut simulation, "NOLAY");
    let ailleurs = Pos2::new(390.0, 2990.0);
    image(
        &contexte,
        &mut simulation,
        vec![Event::PointerMoved(ailleurs), clic(ailleurs, true)],
    );
    image(&contexte, &mut simulation, vec![clic(ailleurs, false)]);
    assert_eq!(nom_de(&simulation, 0), "EB10 NOLAY");

    simulation.annuler();
    // « Annuler » perd le choix de l'objet, pour tous les objets d'un aménagement
    simulation.choisir(0);
    image(&contexte, &mut simulation, Vec::new());
    assert_eq!(nom_de(&simulation, 0), "EB10 BEAUNE");
    assert_eq!(simulation.brouillons[0].saisie, agglomeration("BEAUNE"));
}

#[test]
fn la_frappe_n_est_pas_perdue_quand_le_formulaire_disparait() {
    let mut simulation = avec(&agglomeration("BOURG"));
    simulation.ajouter(Objet::Panneau(Panneau::default()));
    simulation.choisir(0);
    let contexte = Context::default();
    taper(&contexte, &mut simulation, "BEAUNE");
    // L'autre panneau est choisi sans que le champ ait été quitté
    simulation.choisir(1);
    image(&contexte, &mut simulation, Vec::new());
    image(&contexte, &mut simulation, Vec::new());
    assert_eq!(nom_de(&simulation, 0), "EB10 BEAUNE");
    assert_eq!(simulation.choisi(), Some(1));
}

fn premier_angle(simulation: &Simulation) -> f64 {
    match dessin_de(simulation, 0).compose.as_deref() {
        Some(PanneauCompose::Carrefour { branches, .. }) => branches[0].angle,
        _ => panic!("un carrefour"),
    }
}

#[test]
fn le_curseur_d_angle_compose_au_relachement_en_un_seul_geste() {
    let mut simulation = avec(&PanneauCompose::carrefour());
    let contexte = Context::default();
    image(&contexte, &mut simulation, Vec::new());
    image(&contexte, &mut simulation, Vec::new());
    // La première branche est choisie ; -90° est au sixième de la course de son curseur
    let curseur: Rect = contexte
        .data(|d| d.get_temp(presignalisation::id_du_curseur()))
        .expect("curseur");
    let depart = Pos2::new(curseur.left() + curseur.width() / 6.0, curseur.center().y);
    let geste = simulation.dernier_geste();
    image(
        &contexte,
        &mut simulation,
        vec![Event::PointerMoved(depart)],
    );
    image(&contexte, &mut simulation, vec![clic(depart, true)]);
    for part in [0.25, 0.3, 0.35] {
        let ici = Pos2::new(curseur.left() + part * curseur.width(), depart.y);
        image(&contexte, &mut simulation, vec![Event::PointerMoved(ici)]);
        assert_eq!(
            premier_angle(&simulation),
            -90.0,
            "rien pendant le glissement"
        );
    }
    assert_eq!(simulation.dernier_geste(), geste);
    let fin = Pos2::new(curseur.left() + 0.35 * curseur.width(), depart.y);
    image(&contexte, &mut simulation, vec![clic(fin, false)]);
    let angle = premier_angle(&simulation);
    assert!(
        angle > -60.0 && angle < -20.0 && angle % 5.0 == 0.0,
        "{angle}"
    );
    assert_eq!(simulation.importes().len(), 2);
    simulation.annuler();
    assert_eq!(premier_angle(&simulation), -90.0);
}

/// Milieu du bouton ou du texte `libelle`, le premier du panneau.
fn centre_de(contexte: &Context, simulation: &mut Simulation, libelle: &str) -> Pos2 {
    let sortie = image(contexte, simulation, Vec::new());
    sortie
        .iter()
        .find_map(|forme| match &forme.shape {
            Shape::Text(texte) if texte.galley.text() == libelle => {
                Some(texte.galley.rect.translate(texte.pos.to_vec2()).center())
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("{libelle}"))
}

#[test]
fn ajouter_une_ligne_ne_valide_rien_et_ne_refuse_rien() {
    for (saisie, bouton) in [
        (PanneauCompose::carrefour(), "+ Ville"),
        (PanneauCompose::carrefour(), "+ Autre couleur"),
        (PanneauCompose::carrefour(), " + "),
        (PanneauCompose::presignalisation(), " + "),
        (PanneauCompose::fleches(), "+ Ville"),
        (PanneauCompose::hameaux(), " + "),
    ] {
        let mut simulation = avec(&saisie);
        let contexte = Context::default();
        image(&contexte, &mut simulation, Vec::new());
        cliquer(&contexte, &mut simulation, bouton);
        let brouillon = &simulation.brouillons[0];
        assert_ne!(brouillon.saisie, saisie, "{bouton}");
        assert_eq!(brouillon.refus, None, "{bouton}");
        assert_eq!(simulation.importes().len(), 1);
    }
}

fn cliquer_en(contexte: &Context, simulation: &mut Simulation, ici: Pos2) {
    image(contexte, simulation, vec![Event::PointerMoved(ici)]);
    image(contexte, simulation, vec![clic(ici, true)]);
    image(contexte, simulation, vec![clic(ici, false)]);
    image(contexte, simulation, Vec::new());
}

fn cliquer(contexte: &Context, simulation: &mut Simulation, libelle: &str) {
    let ici = centre_de(contexte, simulation, libelle);
    cliquer_en(contexte, simulation, ici);
}

/// Le milieu du texte de la partie `partie` sur le dessin en grand.
fn sur_le_dessin(contexte: &Context, simulation: &mut Simulation, partie: usize) -> Pos2 {
    image(contexte, simulation, Vec::new());
    let dessin = contexte
        .read_response(apercu::id(0, 0))
        .expect("dessin")
        .rect;
    let zone = dessin_de(simulation, 0)
        .zones
        .iter()
        .find(|z| z.partie == partie)
        .expect("zone")
        .rect;
    let [x, y, w, h] = zone.map(|v| v as f32);
    dessin.min
        + vec2(
            (x + w / 2.0) * dessin.width(),
            (y + h / 2.0) * dessin.height(),
        )
}

fn partie_choisie(simulation: &Simulation) -> usize {
    simulation.choix_du_texte.expect("choix").partie
}

fn villes(simulation: &Simulation) -> Vec<String> {
    match dessin_de(simulation, 0).compose.as_deref() {
        Some(PanneauCompose::Carrefour { branches, .. }) => branches
            .iter()
            .map(|b| b.blocs[0].mentions[0].texte.clone())
            .collect(),
        _ => panic!("un carrefour"),
    }
}

#[test]
fn un_clic_sur_le_dessin_choisit_la_partie_et_son_premier_champ_prend_la_main() {
    let mut simulation = avec(&PanneauCompose::giratoire());
    let contexte = Context::default();
    image(&contexte, &mut simulation, Vec::new());
    let ici = sur_le_dessin(&contexte, &mut simulation, 2);
    cliquer_en(&contexte, &mut simulation, ici);
    assert_eq!(partie_choisie(&simulation), 2);
    let champ = Id::unique((
        "panneau_texte",
        (0_usize, 0_usize),
        ("nom", 20_usize, 0_usize),
    ));
    assert!(contexte.memory(|m| m.has_focus(champ)));
}

#[test]
fn la_frappe_est_prise_en_cliquant_une_autre_zone_ou_un_autre_onglet() {
    let mut simulation = avec(&PanneauCompose::giratoire());
    let contexte = Context::default();
    image(&contexte, &mut simulation, Vec::new());
    let ici = sur_le_dessin(&contexte, &mut simulation, 0);
    cliquer_en(&contexte, &mut simulation, ici);
    let remplacer = |contexte: &Context, simulation: &mut Simulation, nom: &str| {
        let tout = touche(Key::A, Modifiers::COMMAND);
        image(contexte, simulation, vec![tout]);
        image(contexte, simulation, vec![Event::Text(nom.into())]);
    };
    // Sur une autre zone du dessin
    remplacer(&contexte, &mut simulation, "AUXONNE");
    assert_eq!(villes(&simulation)[0], "OUEST");
    let ici = sur_le_dessin(&contexte, &mut simulation, 1);
    cliquer_en(&contexte, &mut simulation, ici);
    assert_eq!(villes(&simulation), ["AUXONNE", "BOURG", "EST"]);
    assert_eq!(partie_choisie(&simulation), 1);
    // Sur un autre onglet
    remplacer(&contexte, &mut simulation, "SEURRE");
    cliquer(&contexte, &mut simulation, "EST");
    assert_eq!(villes(&simulation), ["AUXONNE", "SEURRE", "EST"]);
    assert_eq!(partie_choisie(&simulation), 2);
    // Sur « + » : la frappe est prise, la branche neuve attend son nom
    remplacer(&contexte, &mut simulation, "PAGNY");
    cliquer(&contexte, &mut simulation, " + ");
    assert_eq!(villes(&simulation), ["AUXONNE", "SEURRE", "PAGNY"]);
    assert_eq!(partie_choisie(&simulation), 3);
    assert_eq!(simulation.brouillons[0].refus, None);
    let nom = Id::unique((
        "panneau_texte",
        (0_usize, 0_usize),
        ("nom", 30_usize, 0_usize),
    ));
    assert!(contexte.memory(|m| m.has_focus(nom)));
    // Un geste par saisie, et la partie choisie reste dans les bornes
    simulation.annuler();
    simulation.choisir(0);
    image(&contexte, &mut simulation, Vec::new());
    assert_eq!(villes(&simulation), ["AUXONNE", "SEURRE", "EST"]);
    assert!(partie_choisie(&simulation) < 3);
}

#[test]
fn oter_la_derniere_partie_garde_une_partie_choisie() {
    let mut simulation = avec(&PanneauCompose::presignalisation());
    let contexte = Context::default();
    image(&contexte, &mut simulation, Vec::new());
    cliquer(&contexte, &mut simulation, "NORD");
    assert_eq!(partie_choisie(&simulation), 1);
    let mut saisie = simulation.brouillons[0].saisie.clone();
    parties::oter(&mut saisie, 1);
    let mut brouillon = simulation.brouillons.pop().expect("brouillon");
    brouillon.saisie = saisie;
    simulation.prendre_en_compte(&mut brouillon);
    simulation.brouillons.push(brouillon);
    image(&contexte, &mut simulation, Vec::new());
    assert_eq!(partie_choisie(&simulation), 0);
}

#[test]
fn le_numero_de_route_pose_un_cartouche_au_dessus_des_lames() {
    let mut simulation = avec(&PanneauCompose::fleches());
    let hauteur = dessin_de(&simulation, 0).taille[1];
    let contexte = Context::default();
    image(&contexte, &mut simulation, Vec::new());
    let champ = Id::unique(("panneau_texte", (0_usize, 0_usize), "Cartouche de la route"));
    let ici = contexte.read_response(champ).expect("champ").rect.center();
    cliquer_en(&contexte, &mut simulation, ici);
    image(&contexte, &mut simulation, vec![Event::Text("d974".into())]);
    entree(&contexte, &mut simulation);
    let dessin = dessin_de(&simulation, 0);
    assert!(dessin.taille[1] > hauteur + 0.1, "{:?}", dessin.taille);
    let Some(PanneauCompose::Fleches { route, .. }) = dessin.compose.as_deref() else {
        panic!("des flèches");
    };
    assert_eq!(route.as_deref(), Some("D 974"));
}

#[test]
fn un_numero_de_route_se_met_en_forme() {
    for (saisi, attendu) in [
        (" d974 ", "D 974"),
        ("D 974", "D 974"),
        ("n7", "N 7"),
        ("974", "974"),
        ("", ""),
    ] {
        assert_eq!(numero_de_route(saisi), attendu);
    }
}

/// Laisse passer la pause après laquelle la frappe se voit sur le dessin.
fn faire_une_pause(contexte: &Context, simulation: &mut Simulation) {
    std::thread::sleep(DELAI_VALIDATION);
    image(contexte, simulation, Vec::new());
}

#[test]
fn une_pause_montre_la_frappe_sans_ranger_les_villes_sous_les_doigts() {
    use coeur::simulation::direction::Mention;

    let ville = |nom: &str, distance: &str| Mention {
        texte: nom.into(),
        italique: false,
        distance: Some(distance.into()),
    };
    let mut saisie = PanneauCompose::fleches();
    if let PanneauCompose::Fleches { lames, .. } = &mut saisie {
        lames[0].mentions = vec![ville("BEAUNE", "18"), ville("AUXANT", "5")];
    }
    let distances = |saisie: &PanneauCompose| -> Vec<String> {
        let PanneauCompose::Fleches { lames, .. } = saisie else {
            panic!("des flèches");
        };
        let mentions = lames[0].mentions.iter();
        mentions.filter_map(|m| m.distance.clone()).collect()
    };
    let mut simulation = avec(&saisie);
    let contexte = Context::default();
    image(&contexte, &mut simulation, Vec::new());
    let champ = Id::unique((
        "panneau_texte",
        (0_usize, 0_usize),
        ("distance", 0_usize, 1_usize),
    ));
    let ici = contexte.read_response(champ).expect("champ").rect.center();
    cliquer_en(&contexte, &mut simulation, ici);
    let tout = touche(Key::A, Modifiers::COMMAND);
    image(&contexte, &mut simulation, vec![tout]);
    image(&contexte, &mut simulation, vec![Event::Text("25".into())]);
    faire_une_pause(&contexte, &mut simulation);
    let dessinee = dessin_de(&simulation, 0).compose.clone().expect("saisie");
    assert_eq!(distances(&dessinee), ["25", "18"], "le dessin est à jour");
    assert_eq!(distances(&simulation.brouillons[0].saisie), ["18", "25"]);
    // La suite de la frappe va à la même ville, et se range en quittant le champ
    image(&contexte, &mut simulation, vec![Event::Text("0".into())]);
    entree(&contexte, &mut simulation);
    assert_eq!(distances(&simulation.brouillons[0].saisie), ["250", "18"]);
}

#[test]
fn les_pauses_d_une_frappe_ne_gardent_que_son_dernier_dessin() {
    let mut simulation = avec(&agglomeration("BOURG"));
    let contexte = Context::default();
    taper(&contexte, &mut simulation, "NO");
    faire_une_pause(&contexte, &mut simulation);
    assert_eq!(nom_de(&simulation, 0), "EB10 NO");
    for suite in ["LA", "Y"] {
        image(&contexte, &mut simulation, vec![Event::Text(suite.into())]);
        faire_une_pause(&contexte, &mut simulation);
    }
    entree(&contexte, &mut simulation);
    assert_eq!(nom_de(&simulation, 0), "EB10 NOLAY");
    let gardees = simulation.importes().iter();
    assert_eq!(gardees.filter(|d| d.image.width() == COTE).count(), 2);
    // Une frappe, un geste
    simulation.annuler();
    assert_eq!(nom_de(&simulation, 0), "EB10 BOURG");
    simulation.refaire();
    assert_eq!(nom_de(&simulation, 0), "EB10 NOLAY");
    // La frappe suivante fait un autre geste, et garde le dessin que le premier peut rendre
    simulation.choisir(0);
    taper(&contexte, &mut simulation, "BEAUNE");
    faire_une_pause(&contexte, &mut simulation);
    entree(&contexte, &mut simulation);
    simulation.annuler();
    assert_eq!(nom_de(&simulation, 0), "EB10 NOLAY");
    assert_eq!(dessin_de(&simulation, 0).image.width(), COTE);
}
