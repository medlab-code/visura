// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Réglages et résultats de la simulation : fiche de l'onglet « Mesures », et panneau flottant en plein écran.

use coeur::simulation::traits::{CalageTraits, Modulation};
use eframe::egui::{Button, RichText, Slider, Ui};
use interface::theme::{self, COULEUR_VIGILANCE, nombre, nombre_signe};

use crate::boite::fiche::{Ligne, gras, lignes};
use crate::boite::onglet_dessus::prendre_la_molette;
use crate::dessus::vue_dessus::{EtatCalage, texte_raison};
use crate::icones::Icone;
use crate::simulation::calcul::{Calcul, DISTANCES_DES_LARGEURS};
use crate::simulation::{DECALAGE_MAX, Pointage, Simulation};

/// Distance fiable (m) sous laquelle on conseille de caler sur des traits.
const DISTANCE_FIABLE_COURTE: f64 = 30.0;
/// Pas (m) du décalage : un cran de molette.
const PAS_DU_DECALAGE: f64 = 0.01;
/// Place (points) de la valeur à droite de la glissière, qui prend le reste de la largeur.
const PLACE_DE_LA_VALEUR: f32 = 110.0;

pub fn afficher(ui: &mut Ui, simulation: &mut Simulation) {
    ui.spacing_mut().item_spacing.y = 6.0;
    ui.horizontal(|ui| {
        Icone::Crayon.afficher(ui, theme::bleu_texte(ui));
        ui.label(gras("Simulation"));
    });
    if !simulation.photo_possible() {
        ui.label("La simulation demande une photo à 360° qui a son cap");
        return;
    }
    choix_du_pointage(ui, simulation);
    ui.separator();
    sol(ui, simulation);
    ui.separator();
    bord(ui, simulation);
    boutons(ui, simulation);
    ui.separator();
    controle(ui, simulation);
}

fn choix_du_pointage(ui: &mut Ui, simulation: &mut Simulation) {
    let mut pointage = simulation.pointage();
    ui.horizontal_wrapped(|ui| {
        ui.label("Les clics désignent");
        ui.selectable_value(&mut pointage, Pointage::Traits, "les traits");
        ui.selectable_value(&mut pointage, Pointage::Bord, "le bord de chaussée");
    });
    if pointage != simulation.pointage() {
        simulation.choisir_le_pointage(pointage);
    }
}

fn vigilance(ui: &mut Ui, texte: &str) {
    let couleur = theme::texte_colore(ui, COULEUR_VIGILANCE);
    theme::alerte(ui, couleur, texte);
}

/// État du relief et de la pose.
fn etat_du_sol(ui: &mut Ui, simulation: &mut Simulation) {
    let Some(posee) = simulation.posee() else {
        ui.label("Calage de la photo en cours…");
        return;
    };
    let (etat, raison) = (posee.etat, posee.pose.sol_plat);
    if etat == EtatCalage::NonCalee {
        vigilance(
            ui,
            "Photo non calée par Visura : calez le sol sur des traits avant de vous y fier.",
        );
    }
    if let Some(raison) = raison {
        ui.label(format!("Sol plat : {}", texte_raison(raison)));
        return;
    }
    let mut reessayer = false;
    match simulation.relief() {
        None => {
            ui.label("Lecture du relief en cours…");
        }
        Some(Ok(())) => {
            ui.label("Relief LiDAR HD lu");
        }
        Some(Err(raison)) => {
            ui.label(raison.texte());
            reessayer = raison.peut_reessayer() && ui.button("Réessayer").clicked();
        }
    }
    if reessayer {
        simulation.reessayer_la_lecture();
    }
}

fn choix_de_la_modulation(ui: &mut Ui, simulation: &mut Simulation) {
    let actuelle = simulation.saisie().modulation;
    let mut choisie = actuelle;
    ui.horizontal_wrapped(|ui| {
        ui.label("Type de ligne");
        for modulation in [
            Modulation::T1,
            Modulation::T1Court,
            Modulation::T2,
            Modulation::T3,
        ] {
            let trait_m = modulation.trait_m();
            let aide = format!(
                "Trait de {} m, vide de {} m",
                nombre(trait_m, 2),
                nombre(modulation.periode() - trait_m, 2)
            );
            ui.selectable_value(&mut choisie, modulation, modulation.nom())
                .on_hover_text(aide);
        }
    });
    if choisie != actuelle {
        simulation.choisir_la_modulation(choisie);
    }
}

/// « Calé sur 6 traits : tangage +0,83°, hauteur −0,02 m, écart moyen 0,04 m ».
fn texte_du_calage(calage: &CalageTraits) -> String {
    let ecart = calage.ecarts.iter().map(|e| e.abs()).sum::<f64>() / calage.ecarts.len() as f64;
    format!(
        "Calé sur {} traits : tangage {}°, hauteur {} m, écart moyen {} m",
        calage.traits,
        nombre_signe(calage.correction.tangage, 2),
        nombre_signe(calage.correction.hauteur, 2),
        nombre(ecart, 2)
    )
}

fn distance_fiable(ui: &mut Ui, calcul: &Calcul) {
    let texte = format!("Distance fiable : {} m", nombre(calcul.distance_fiable, 0));
    if calcul.distance_fiable >= DISTANCE_FIABLE_COURTE {
        ui.label(texte);
    } else if calcul.sol.cale() {
        vigilance(ui, &texte);
    } else {
        vigilance(ui, &format!("{texte}. Calez le sol sur des traits."));
    }
}

fn sol(ui: &mut Ui, simulation: &mut Simulation) {
    ui.label(gras("Sol"));
    etat_du_sol(ui, simulation);
    choix_de_la_modulation(ui, simulation);
    let traits = simulation.saisie().traits.len();
    ui.label(format!("Traits cliqués : {traits}"));
    let Some(calcul) = simulation.calcul() else {
        return;
    };
    match &calcul.calage {
        Some(Ok(calage)) => {
            ui.label(texte_du_calage(calage));
        }
        Some(Err(refus)) => vigilance(ui, &refus.to_string()),
        None => {}
    }
    distance_fiable(ui, calcul);
}

fn bord(ui: &mut Ui, simulation: &Simulation) {
    ui.label(gras("Bord de chaussée"));
    ui.label(format!("Points : {}", simulation.saisie().bord.len()));
    let hors = simulation.calcul().map_or(0, |calcul| calcul.hors_du_sol);
    if hors > 0 {
        vigilance(ui, &format!("Points hors du sol, ignorés : {hors}"));
    }
}

/// « Retirer le dernier point » et « Effacer », pour la liste en cours de pointage.
fn boutons(ui: &mut Ui, simulation: &mut Simulation) {
    let saisie = simulation.saisie();
    let (effacer, nombre, vide) = match simulation.pointage() {
        Pointage::Traits => (
            "Effacer les traits",
            saisie.traits.len(),
            "Aucun trait cliqué",
        ),
        Pointage::Bord => (
            "Effacer le bord",
            saisie.bord.len(),
            "Aucun point au bord de chaussée",
        ),
    };
    ui.horizontal_wrapped(|ui| {
        let bouton = |ui: &mut Ui, texte: &str| {
            ui.add_enabled(nombre > 0, Button::new(texte))
                .on_disabled_hover_text(vide)
                .clicked()
        };
        if bouton(ui, "Retirer le dernier point") {
            simulation.retirer_le_dernier_point();
        }
        if bouton(ui, effacer) {
            simulation.effacer_la_liste();
        }
    });
}

fn controle(ui: &mut Ui, simulation: &mut Simulation) {
    ui.label(gras("Tracé de contrôle"));
    let mut decalage = simulation.saisie().decalage;
    ui.spacing_mut().slider_width = (ui.available_width() - PLACE_DE_LA_VALEUR).max(100.0);
    let glissiere = Slider::new(&mut decalage, -DECALAGE_MAX..=DECALAGE_MAX)
        .step_by(PAS_DU_DECALAGE)
        .suffix(" m")
        .custom_formatter(|valeur, _| nombre(valeur, 2))
        .custom_parser(|texte| {
            let texte = texte.trim().replace(',', ".").replace('−', "-");
            texte.parse().ok()
        });
    let reponse = ui.add(glissiere).on_hover_text(
        "Décalage depuis le bord cliqué ; négatif : à gauche du véhicule. Molette : 1 cm par cran",
    );
    let crans = if reponse.hovered() {
        prendre_la_molette(ui)
    } else {
        0
    };
    if reponse.changed() || crans != 0 {
        simulation.regler_le_decalage(decalage_apres(decalage, crans));
    }
    largeurs(ui, simulation, decalage.abs());
}

/// Décalage (m) après `crans` de molette, ramené sur la grille des pas : vers le haut, le tracé va à droite.
fn decalage_apres(decalage: f64, crans: i32) -> f64 {
    ((decalage / PAS_DU_DECALAGE).round() + f64::from(crans)) * PAS_DU_DECALAGE
}

/// La largeur entre le bord et le tracé, avec son incertitude aux distances fiables.
fn largeurs(ui: &mut Ui, simulation: &Simulation, largeur: f64) {
    let incertitudes = simulation
        .calcul()
        .filter(|calcul| calcul.reference.is_some())
        .map_or([None; 4], |calcul| calcul.traces.incertitudes);
    let libelles = DISTANCES_DES_LARGEURS.map(|d| format!("à {d} m"));
    let lignes_des_largeurs: Vec<Ligne> = libelles
        .iter()
        .zip(incertitudes)
        .map(|(libelle, incertitude)| {
            let valeur = incertitude.map_or_else(
                || "—".to_owned(),
                |u| format!("{} m ± {} m", nombre(largeur, 2), nombre(u, 2)),
            );
            Ligne::new(libelle, valeur)
        })
        .collect();
    ui.scope(|ui| lignes(ui, &lignes_des_largeurs));
    ui.label(
        RichText::new("« — » : au-delà de la distance fiable, ou sans ligne")
            .small()
            .weak(),
    );
}

#[cfg(test)]
mod tests {
    use eframe::egui::{
        Event, Modifiers, MouseWheelSource, MouseWheelUnit, Pos2, RawInput, Rect, TouchPhase, vec2,
    };

    use super::*;
    use crate::simulation::essais::scene;

    #[test]
    fn un_cran_de_molette_vaut_un_centimetre() {
        assert!((decalage_apres(-3.0, 1) + 2.99).abs() < 1e-9);
        assert!((decalage_apres(-3.0, -5) + 3.05).abs() < 1e-9);
    }

    /// Une image du tracé de contrôle, avec ces événements.
    fn image(contexte: &eframe::egui::Context, simulation: &mut Simulation, events: Vec<Event>) {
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

    #[test]
    fn la_molette_sur_la_glissiere_regle_le_trace_ailleurs_non() {
        let (mut simulation, _) = scene();
        let depart = simulation.saisie().decalage;
        let contexte = eframe::egui::Context::default();
        let cran = || Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0.0, 1.0),
            modifiers: Modifiers::NONE,
            phase: TouchPhase::Move,
            source: MouseWheelSource::Wheel,
        };
        for (y, attendu) in [(250.0, depart), (26.0, depart + 0.01)] {
            let place = Pos2::new(100.0, y);
            image(&contexte, &mut simulation, vec![Event::PointerMoved(place)]);
            image(&contexte, &mut simulation, Vec::new());
            image(&contexte, &mut simulation, vec![cran()]);
            assert!((simulation.saisie().decalage - attendu).abs() < 1e-9);
        }
    }
}
