// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

use coeur::hauteur::Direction;
use coeur::repere::{PointLocal, vers_local};
use coeur::simulation::objets::{AuCarrefour, Objet, Panneau};
use coeur::simulation::panneau::Glissement;
use coeur::vue::Vue;
use eframe::egui::{
    Context, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, pos2, vec2,
};
use services::panoramax::Photo;

use super::*;
use crate::dessus::vue_dessus::EtatCalage;
use crate::mesures::dessin_hauteur::Cadre;
use crate::mesures::mesure_largeur::essais::posee;
use crate::simulation::essais::{sans_bord, scene};
use crate::simulation::etape::Etape;
use crate::simulation::format::SimulationGardee;
use crate::simulation::gestes::saisir;

/// Direction, dans la photo, du point du sol à `est` m à droite et `nord` m devant.
fn vers(simulation: &Simulation, est: f64, nord: f64) -> Direction {
    let calcul = simulation.calcul().expect("calcul");
    calcul
        .sol
        .direction_du_point(PointLocal { est, nord })
        .expect("visible")
}

fn panneau(simulation: &Simulation, rang: usize) -> Panneau {
    let Objet::Panneau(panneau) = simulation.objets()[rang].objet else {
        panic!("un panneau");
    };
    panneau
}

fn carrefour(simulation: &Simulation) -> AuCarrefour {
    panneau(simulation, 0).carrefour.expect("au carrefour")
}

/// Le pied du panneau, dans le repère du sol.
fn pied(simulation: &Simulation) -> PointLocal {
    let position = simulation.calcul().expect("calcul").sol.pose().position;
    vers_local(carrefour(simulation).pied, position)
}

/// Un panneau ajouté sans bord de route puis posé à 4 m à gauche, 12 m devant.
fn pose_au_sol() -> (Simulation, Photo) {
    let (mut simulation, photo) = sans_bord();
    simulation.ajouter(Objet::Panneau(Panneau::default()));
    let visee = vers(&simulation, -4.0, 12.0);
    simulation.pointer(&photo.id, visee);
    (simulation, photo)
}

#[test]
fn ajouter_sans_bord_de_route_puis_cliquer_au_sol_pose_au_point_clique() {
    let (mut simulation, photo) = sans_bord();
    simulation.ajouter(Objet::Panneau(Panneau::default()));
    assert_eq!(simulation.attend_le_pied(), Some(0));
    assert!(simulation.consigne(true).starts_with("Cliquez au sol"));
    let devant = pied(&simulation);
    assert!((devant.est.hypot(devant.nord) - 10.0).abs() < 1e-6);
    // Dans le ciel, rien ne bouge et l'attente reste
    simulation.pointer(
        &photo.id,
        Direction {
            cap: 0.0,
            elevation: 5.0,
        },
    );
    assert_eq!(simulation.attend_le_pied(), Some(0));
    let visee = vers(&simulation, -4.0, 12.0);
    simulation.pointer(&photo.id, visee);
    assert_eq!(simulation.attend_le_pied(), None);
    let pied = pied(&simulation);
    assert!((pied.est + 4.0).abs() < 0.01 && (pied.nord - 12.0).abs() < 0.01);
    let position = simulation.calcul().expect("calcul").sol.pose().position;
    assert!(carrefour(&simulation).tourne(position).abs() < 1e-6);
    assert!(simulation.pied_du_panneau(0).is_some());
    assert!(simulation.retouche_la_photo());
}

#[test]
fn les_autres_objets_demandent_le_bord_de_route() {
    let (mut simulation, _) = sans_bord();
    simulation.ajouter(Objet::Marque(Default::default()));
    assert!(simulation.objets().is_empty());
}

#[test]
fn echap_n_annule_que_l_attente() {
    let (mut simulation, _) = sans_bord();
    simulation.ajouter(Objet::Panneau(Panneau::default()));
    let avant = simulation.objets()[0];
    let echap = |simulation: &mut Simulation| {
        let entree = RawInput {
            events: vec![Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
            ..RawInput::default()
        };
        Context::default()
            .run_ui(entree, |ui| simulation.clavier(ui, false))
            .textures_delta
            .clear();
    };
    echap(&mut simulation);
    assert_eq!(simulation.attend_le_pied(), None);
    assert_eq!(simulation.objet_en_page(), Some(0));
    assert_eq!(simulation.objets()[0], avant);
    echap(&mut simulation);
    assert_eq!(simulation.objet_en_page(), None);
}

#[test]
fn passer_au_carrefour_garde_la_place_et_revenir_la_rend() {
    let (mut simulation, _) = scene();
    simulation.ajouter(Objet::Panneau(Panneau::default()));
    let depart = panneau(&simulation, 0);
    let vu = simulation.pied_du_panneau(0).expect("pied");
    simulation.placer_au_carrefour(0, true);
    assert_eq!(simulation.attend_le_pied(), Some(0));
    let ici = simulation.pied_du_panneau(0).expect("pied");
    assert!((ici.cap - vu.cap).abs() < 1e-6 && (ici.elevation - vu.elevation).abs() < 1e-6);
    simulation.placer_au_carrefour(0, false);
    assert_eq!(panneau(&simulation, 0), depart);
    assert_eq!(simulation.attend_le_pied(), None);
}

/// Un cadre centré sur `direction`.
fn cadre_sur(direction: Direction) -> Cadre {
    Cadre {
        cap_mesure: direction.cap,
        vue: Vue {
            lacet: 0.0,
            tangage: direction.elevation.to_radians(),
            champ_vertical: 0.9,
            roulis: 0.0,
        },
        zone: Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0)),
        rapport: 800.0 / 600.0,
    }
}

/// Prend le panneau par son mât avec `bouton` et le glisse de `trajet`.
fn glisser(simulation: &mut Simulation, bouton: PointerButton, trajet: eframe::egui::Vec2) {
    let vu = simulation.pied_du_panneau(0).expect("pied");
    let cadre = cadre_sur(vu);
    let prise = cadre.zone.center() - vec2(0.0, 12.0);
    let contexte = Context::default();
    let mut image = |point: Pos2, change: Option<bool>| {
        let mut events = vec![Event::PointerMoved(point)];
        events.extend(change.map(|pressed| Event::PointerButton {
            pos: point,
            button: bouton,
            pressed,
            modifiers: Modifiers::NONE,
        }));
        let entree = RawInput {
            events,
            screen_rect: Some(cadre.zone),
            ..RawInput::default()
        };
        contexte
            .run_ui(entree, |ui| {
                saisir(ui, Some(&cadre), true, simulation);
            })
            .textures_delta
            .clear();
    };
    image(prise, None);
    image(prise, Some(true));
    image(prise + trajet, None);
    image(prise + trajet, Some(false));
}

/// (distance, azimut) du pied.
fn polaire(simulation: &Simulation) -> (f64, f64) {
    let p = pied(simulation);
    (p.est.hypot(p.nord), p.est.atan2(p.nord).to_degrees())
}

#[test]
fn sans_reference_un_panneau_au_carrefour_se_saisit_et_glisse_aux_deux_boutons() {
    let (mut simulation, _) = pose_au_sol();
    let (distance, azimut) = polaire(&simulation);
    glisser(&mut simulation, PointerButton::Primary, vec2(0.0, -20.0));
    let (loin, meme) = polaire(&simulation);
    assert!(loin > distance + 0.5, "{distance} {loin}");
    assert!((meme - azimut).abs() < 1e-6);
    glisser(&mut simulation, PointerButton::Secondary, vec2(60.0, 0.0));
    let (meme, tourne) = polaire(&simulation);
    assert!(
        (meme - loin).abs() < 1e-6 && tourne > azimut + 1.0,
        "{tourne}"
    );
    // La même chose sans passer par la souris
    let visee = vers(&simulation, -4.0, 20.0);
    assert!(matches!(
        simulation.place_glissee(0, visee, Glissement::EnLong),
        Some(Objet::Panneau(p)) if p.carrefour.is_some()
    ));
}

#[test]
fn en_attente_du_pied_rien_ne_se_saisit() {
    let (mut simulation, _) = pose_au_sol();
    simulation.attendre_le_pied(0);
    let avant = panneau(&simulation, 0);
    glisser(&mut simulation, PointerButton::Primary, vec2(0.0, -20.0));
    assert_eq!(panneau(&simulation, 0), avant);
}

#[test]
fn la_page_s_affiche_sans_changer_le_panneau_dans_les_deux_modes() {
    let affiche = |simulation: &mut Simulation| {
        let avant = simulation.objets().to_vec();
        let contexte = Context::default();
        for _ in 0..2 {
            contexte
                .run_ui(Default::default(), |ui| {
                    crate::simulation::panneau::afficher(ui, simulation, None);
                })
                .textures_delta
                .clear();
        }
        assert_eq!(simulation.objets(), avant);
    };
    let (mut sans, _) = pose_au_sol();
    // Tourné d'un angle quelconque
    let mut tourne = panneau(&sans, 0);
    tourne.carrefour.as_mut().expect("là").cap = 37.3;
    sans.changer(0, Objet::Panneau(tourne));
    affiche(&mut sans);
    sans.attendre_le_pied(0);
    affiche(&mut sans);
    let (mut avec, _) = scene();
    avec.ajouter(Objet::Panneau(Panneau::default()));
    affiche(&mut avec);
    avec.placer_au_carrefour(0, true);
    affiche(&mut avec);
}

#[test]
fn la_copie_et_les_fleches_marchent_sans_bord_de_route() {
    let (mut simulation, _) = pose_au_sol();
    let depart = pied(&simulation);
    simulation.dupliquer(0);
    assert_eq!(simulation.objets().len(), 2);
    simulation.supprimer(1);
    simulation.choisir(0);
    let entree = RawInput {
        events: vec![Event::Key {
            key: Key::ArrowUp,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
        ..RawInput::default()
    };
    Context::default()
        .run_ui(entree, |ui| simulation.prendre_les_fleches(ui, false))
        .textures_delta
        .clear();
    let fin = pied(&simulation);
    let ecart = fin.est.hypot(fin.nord) - depart.est.hypot(depart.nord);
    assert!((ecart - 0.1).abs() < 1e-6, "{ecart}");
}

#[test]
fn un_panneau_au_carrefour_s_enregistre_et_se_relit() {
    let (simulation, photo) = pose_au_sol();
    let ecrit = simulation.a_garder().expect("écriture").expect("à garder");
    let mut relue = Simulation::default();
    relue.integrer(SimulationGardee::lire(&ecrit).expect("lecture"));
    assert_eq!(relue.a_garder().expect("écriture"), Some(ecrit.clone()));
    assert_eq!(relue.saisie_de(&photo.id), simulation.saisie_de(&photo.id));
    // Sans bord de route, la photo s'ouvre tout de même à « Aménager »
    relue.definir_active(true);
    relue.suivre(Some(&photo), Some(posee(&photo, 2.0, EtatCalage::Calee)));
    assert_eq!(relue.etape(), Etape::Amenager);
    let mut fichier: serde_json::Value = serde_json::from_str(&ecrit).expect("JSON");
    let lat = &mut fichier["amenagements"][0]["objets"][0]["objet"]["Panneau"]["carrefour"]["pied"]
        ["lat"];
    assert!(lat.is_f64());
    *lat = 95.0.into();
    let erreur = SimulationGardee::lire(&fichier.to_string()).err();
    assert_eq!(erreur.as_deref(), Some("une position est hors du globe"));
}
