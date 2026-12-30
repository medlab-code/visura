// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

use eframe::egui::epaint::ClippedShape;
use eframe::egui::{
    Context, Event, Modifiers, MouseWheelSource, MouseWheelUnit, Pos2, RawInput, Rect, TouchPhase,
    vec2,
};

use super::*;
use crate::boite::boite_infos::essais::{centre_du_texte, clic};
use crate::simulation::essais::{scene, scene_a_hauteur_supposee};
use crate::simulation::panneau_composants::{apres_crans, id_du_defilement};

/// Hauteur (points) du milieu de la glissière, sous son libellé.
const SUR_LA_GLISSIERE: f32 = 33.0;

#[test]
fn un_cran_de_molette_vaut_un_pas() {
    assert!((apres_crans(-3.0, 1, PAS_AU_CENTIMETRE) + 2.99).abs() < 1e-9);
    assert!((apres_crans(-3.0, -5, PAS_AU_CENTIMETRE) + 3.05).abs() < 1e-9);
    assert!((apres_crans(25.0, 2, 1.0) - 27.0).abs() < 1e-9);
}

/// Une image du tracé de contrôle, avec ces événements.
fn image(contexte: &Context, simulation: &mut Simulation, events: Vec<Event>) {
    let entree = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))),
        events,
        ..RawInput::default()
    };
    contexte
        .run_ui(entree, |ui| controle(ui, simulation))
        .textures_delta
        .clear();
}

/// Un cran de molette vers le haut.
fn cran() -> Event {
    Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: vec2(0.0, 1.0),
        modifiers: Modifiers::NONE,
        phase: TouchPhase::Move,
        source: MouseWheelSource::Wheel,
    }
}

#[test]
fn la_molette_sur_la_glissiere_regle_le_trace_ailleurs_non() {
    let (mut simulation, _) = scene();
    let depart = simulation.saisie().decalage;
    let contexte = Context::default();
    for (y, attendu) in [(250.0, depart), (SUR_LA_GLISSIERE, depart + 0.01)] {
        let place = Pos2::new(100.0, y);
        image(&contexte, &mut simulation, vec![Event::PointerMoved(place)]);
        image(&contexte, &mut simulation, Vec::new());
        image(&contexte, &mut simulation, vec![cran()]);
        assert!((simulation.saisie().decalage - attendu).abs() < 1e-9);
    }
}

#[test]
fn une_glissiere_amenee_sous_le_pointeur_par_le_defilement_ne_bouge_pas() {
    let (mut simulation, _) = scene();
    let depart = simulation.saisie().decalage;
    let contexte = Context::default();
    let place = Pos2::new(100.0, SUR_LA_GLISSIERE);
    image(&contexte, &mut simulation, vec![Event::PointerMoved(place)]);
    image(&contexte, &mut simulation, Vec::new());
    contexte.data_mut(|d| d.insert_temp(id_du_defilement(), place));
    image(&contexte, &mut simulation, vec![cran()]);
    assert_eq!(simulation.saisie().decalage, depart);
    // La souris bouge sur la glissière : la molette la règle de nouveau.
    let place = place + vec2(10.0, 0.0);
    image(&contexte, &mut simulation, vec![Event::PointerMoved(place)]);
    image(&contexte, &mut simulation, vec![cran()]);
    assert!((simulation.saisie().decalage - depart - 0.01).abs() < 1e-9);
}

/// Une image de la carte « Le sol ».
fn image_du_sol(
    contexte: &Context,
    simulation: &mut Simulation,
    events: Vec<Event>,
) -> Vec<ClippedShape> {
    let entree = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 500.0))),
        events,
        ..RawInput::default()
    };
    let mut sortie = contexte.run_ui(entree, |ui| le_sol(ui, simulation));
    sortie.textures_delta.clear();
    sortie.shapes
}

fn periode(simulation: &Simulation) -> Result<f64, RefusCalage> {
    let calcul = simulation.calcul().expect("calcul");
    let calage = calcul.calage.clone().expect("des traits sont cliqués");
    calage.map(|calage| calage.periode)
}

#[test]
fn l_espacement_est_reconnu_sans_rien_demander() {
    let (simulation, _) = scene();
    assert_eq!(periode(&simulation), Ok(6.5));
    assert_eq!(simulation.saisie().allure, None);
}

/// Hauteur de caméra seulement supposée : les traits seuls ne disent pas leur espacement.
#[test]
fn l_allure_de_la_ligne_tranche_quand_les_traits_ne_suffisent_pas() {
    let mut simulation = scene_a_hauteur_supposee();
    assert_eq!(periode(&simulation), Err(RefusCalage::PeriodeIndecise));
    let contexte = Context::default();
    image_du_sol(&contexte, &mut simulation, Vec::new());
    let formes = image_du_sol(&contexte, &mut simulation, Vec::new());
    let place = centre_du_texte(&formes, "Vides à peu près comme les traits");
    image_du_sol(&contexte, &mut simulation, vec![Event::PointerMoved(place)]);
    image_du_sol(&contexte, &mut simulation, vec![clic(place, true)]);
    image_du_sol(&contexte, &mut simulation, vec![clic(place, false)]);
    assert_eq!(simulation.saisie().allure, Some(Allure::VideEgal));

    simulation.effacer_la_liste();
    assert_eq!(simulation.saisie().allure, None, "oubliée avec les traits");
}
