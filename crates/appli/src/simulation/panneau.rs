// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Réglages et résultats de la simulation : fiche de l'onglet « Mesures », et panneau flottant en plein écran.

use std::ops::RangeInclusive;

use coeur::simulation::traits::{CalageTraits, Modulation};
use eframe::egui::{Button, Event, Id, Pos2, RichText, Slider, Ui};
use interface::theme::{self, COULEUR_VIGILANCE, nombre, nombre_signe};

use crate::boite::fiche::{Ligne, gras, lignes};
use crate::boite::onglet_dessus::prendre_la_molette;
use crate::dessus::vue_dessus::{EtatCalage, texte_raison};
use crate::icones::Icone;
use crate::simulation::calcul::{Calcul, DISTANCES_DES_LARGEURS, Largeur};
use crate::simulation::{DECALAGE_MAX, Pointage, Simulation};
use crate::simulation::{panneau_amenagement, panneau_export, panneau_saisies};

/// Distance fiable (m) sous laquelle on conseille de caler sur des traits.
const DISTANCE_FIABLE_COURTE: f64 = 30.0;
/// Raison de la glissière grisée.
const BORD_OPPOSE_CLIQUE: &str =
    "Le bord opposé est cliqué : effacez-le pour revenir à un tracé parallèle";
/// Pas (m) des décalages et des largeurs : un cran de molette.
pub const PAS_AU_CENTIMETRE: f64 = 0.01;
/// Place (points) de la valeur à droite de la glissière, qui prend le reste de la largeur.
const PLACE_DE_LA_VALEUR: f32 = 110.0;
/// Écart (points) sous lequel le pointeur n'a pas bougé : choix de Visura, un tremblement de la main.
const POINTEUR_IMMOBILE: f32 = 4.0;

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
    // Une étape à la fois : le panneau entier demanderait trop de défilement.
    match simulation.pointage() {
        Pointage::Traits => {
            sol(ui, simulation);
            boutons(ui, simulation);
        }
        Pointage::Bord => {
            bord(ui, simulation);
            boutons(ui, simulation);
            ui.separator();
            controle(ui, simulation);
        }
        Pointage::BordOppose => {
            bord_oppose(ui, simulation);
            boutons(ui, simulation);
            ui.separator();
            largeurs(ui, simulation);
        }
        Pointage::Objets => panneau_amenagement::afficher(ui, simulation),
        Pointage::Effacements => panneau_saisies::effacements(ui, simulation),
        Pointage::Masques => panneau_saisies::masques(ui, simulation),
    }
    if matches!(
        simulation.pointage(),
        Pointage::Effacements | Pointage::Objets | Pointage::Masques
    ) {
        panneau_export::afficher(ui, simulation);
    }
    noter_le_defilement(ui);
}

fn choix_du_pointage(ui: &mut Ui, simulation: &mut Simulation) {
    let actuel = simulation.pointage();
    let mut pointage = actuel;
    let reference = simulation.reference_connue();
    ui.horizontal_wrapped(|ui| {
        ui.label("Les clics désignent");
        ui.selectable_value(&mut pointage, Pointage::Traits, "les traits");
        ui.selectable_value(&mut pointage, Pointage::Bord, "le bord de chaussée");
        for (choix, libelle, demande_un_bord) in [
            (Pointage::BordOppose, "le bord opposé", true),
            (Pointage::Effacements, "les lignes à effacer", true),
            (Pointage::Objets, "l'aménagement", true),
            (Pointage::Masques, "les masques", false),
        ] {
            let bouton = Button::selectable(actuel == choix, libelle);
            if ui
                .add_enabled(reference || !demande_un_bord, bouton)
                .on_disabled_hover_text(panneau_amenagement::SANS_REFERENCE)
                .clicked()
            {
                pointage = choix;
            }
        }
    });
    if pointage != actuel {
        simulation.choisir_le_pointage(pointage);
    }
}

pub fn vigilance(ui: &mut Ui, texte: &str) {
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
    let hors = simulation.calcul().map_or(0, |calcul| calcul.hors_du_sol);
    points_cliques(ui, simulation.saisie().bord.len(), hors);
}

fn bord_oppose(ui: &mut Ui, simulation: &Simulation) {
    ui.label(gras("Bord opposé"));
    let calcul = simulation.calcul();
    let hors = calcul.map_or(0, |calcul| calcul.hors_du_sol_oppose);
    points_cliques(ui, simulation.saisie().bord_oppose.len(), hors);
}

pub fn points_cliques(ui: &mut Ui, points: usize, hors_du_sol: usize) {
    ui.label(format!("Points : {points}"));
    if hors_du_sol > 0 {
        vigilance(ui, &format!("Points hors du sol, ignorés : {hors_du_sol}"));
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
        Pointage::BordOppose => (
            "Effacer le bord opposé",
            saisie.bord_oppose.len(),
            "Aucun point au bord opposé",
        ),
        // Les objets, effacements et masques se règlent dans leur liste.
        Pointage::Objets | Pointage::Effacements | Pointage::Masques => return,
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
    let clique = simulation.bord_oppose_clique();
    ui.add_enabled_ui(!clique, |ui| reglage_du_trace(ui, simulation));
    if clique {
        ui.label(RichText::new(BORD_OPPOSE_CLIQUE).small().weak());
    }
    largeurs(ui, simulation);
}

fn reglage_du_trace(ui: &mut Ui, simulation: &mut Simulation) {
    let mut decalage = simulation.saisie().decalage;
    let change = glissiere_en_metres(
        ui,
        &mut decalage,
        -DECALAGE_MAX..=DECALAGE_MAX,
        PAS_AU_CENTIMETRE,
        "Décalage depuis le bord cliqué ; négatif : à gauche du véhicule. Molette : 1 cm par cran",
    );
    if change {
        simulation.regler_le_decalage(decalage);
    }
}

/// Glissière d'une valeur en mètres, réglée aussi à la molette, `pas` m par cran. Vrai si la valeur change.
pub fn glissiere_en_metres(
    ui: &mut Ui,
    valeur: &mut f64,
    etendue: RangeInclusive<f64>,
    pas: f64,
    aide: &str,
) -> bool {
    ui.spacing_mut().slider_width = (ui.available_width() - PLACE_DE_LA_VALEUR).max(100.0);
    let glissiere = Slider::new(valeur, etendue.clone())
        .step_by(pas)
        .suffix(" m")
        .custom_formatter(|valeur, _| nombre(valeur, 2))
        .custom_parser(|texte| {
            let texte = texte.trim().replace(',', ".").replace('−', "-");
            texte.parse().ok()
        });
    let reponse = ui.add(glissiere).on_hover_text(aide);
    // Une glissière grisée se dit survolée aussi.
    let survolee = reponse.enabled() && reponse.hovered();
    let crans = if survolee && !amenee_par_le_defilement(ui) {
        prendre_la_molette(ui)
    } else {
        0
    };
    if crans != 0 {
        *valeur = apres_crans(*valeur, crans, pas).clamp(*etendue.start(), *etendue.end());
    }
    reponse.changed() || crans != 0
}

/// Place du pointeur au dernier cran de molette qu'aucune glissière n'a pris.
fn id_du_defilement() -> Id {
    Id::unique("simulation : défilement du panneau")
}

/// À la fin du panneau : les crans qui restent le font défiler.
fn noter_le_defilement(ui: &Ui) {
    let place = ui.input(|i| {
        let defile = |e: &Event| matches!(e, Event::MouseWheel { .. });
        i.pointer
            .latest_pos()
            .filter(|_| i.events.iter().any(defile))
    });
    if let Some(place) = place {
        ui.data_mut(|d| d.insert_temp(id_du_defilement(), place));
    }
}

/// Le pointeur n'a pas bougé depuis que le panneau défile : c'est la glissière qui est venue sous lui, et elle ne doit pas
/// changer de valeur à l'insu de l'utilisateur.
fn amenee_par_le_defilement(ui: &Ui) -> bool {
    let place = ui.data(|d| d.get_temp::<Pos2>(id_du_defilement()));
    let pointeur = ui.input(|i| i.pointer.latest_pos());
    place
        .zip(pointeur)
        .is_some_and(|(place, pointeur)| place.distance(pointeur) < POINTEUR_IMMOBILE)
}

/// Valeur (m) après `crans` de molette, ramenée sur la grille des pas : vers le haut, elle croît.
fn apres_crans(valeur: f64, crans: i32, pas: f64) -> f64 {
    ((valeur / pas).round() + f64::from(crans)) * pas
}

/// La largeur entre le bord et le tracé, avec son incertitude aux distances fiables.
fn largeurs(ui: &mut Ui, simulation: &Simulation) {
    let largeurs = simulation
        .calcul()
        .map_or([None; 4], |calcul| calcul.traces.largeurs);
    tableau_des_distances(ui, largeurs.map(|l| l.map(texte_de_la_largeur)));
    ui.label(
        RichText::new(
            "« — » : au-delà de la distance fiable, hors des bords cliqués, ou sans ligne",
        )
        .small()
        .weak(),
    );
}

/// « 5,36 m ± 0,19 m ».
fn texte_de_la_largeur(largeur: Largeur) -> String {
    format!(
        "{} m ± {} m",
        nombre(largeur.metres, 2),
        nombre(largeur.incertitude, 2)
    )
}

/// Une ligne « à … m » par distance des largeurs ; « — » sans valeur.
pub fn tableau_des_distances(ui: &mut Ui, valeurs: [Option<String>; 4]) {
    let libelles = DISTANCES_DES_LARGEURS.map(|d| format!("à {d} m"));
    let lignes_des_distances: Vec<Ligne> = libelles
        .iter()
        .zip(valeurs)
        .map(|(libelle, valeur)| Ligne::new(libelle, valeur.unwrap_or_else(|| "—".to_owned())))
        .collect();
    ui.scope(|ui| lignes(ui, &lignes_des_distances));
}

#[cfg(test)]
mod tests {
    use eframe::egui::{
        Modifiers, MouseWheelSource, MouseWheelUnit, RawInput, Rect, TouchPhase, vec2,
    };

    use coeur::simulation::objets::{BandeCyclable, Objet};

    use super::*;
    use crate::simulation::essais::scene;
    use crate::simulation::export::Situation;

    #[test]
    fn un_cran_de_molette_vaut_un_pas() {
        assert!((apres_crans(-3.0, 1, PAS_AU_CENTIMETRE) + 2.99).abs() < 1e-9);
        assert!((apres_crans(-3.0, -5, PAS_AU_CENTIMETRE) + 3.05).abs() < 1e-9);
        assert!((apres_crans(25.0, 2, 1.0) - 27.0).abs() < 1e-9);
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
        let contexte = eframe::egui::Context::default();
        for (y, attendu) in [(250.0, depart), (26.0, depart + 0.01)] {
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
        let contexte = eframe::egui::Context::default();
        let place = Pos2::new(100.0, 26.0);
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

    /// Le panneau flottant ne s'élargit pas avec la section « Export » et son message.
    #[test]
    fn la_section_d_export_tient_dans_le_panneau() {
        let (mut simulation, _) = scene();
        simulation.ajouter(Objet::Bande(BandeCyclable::default()));
        simulation.export.situation = Some(Situation {
            chargement: false,
            taille_max: 8192,
            vehicule_a_masquer: true,
        });
        simulation
            .export
            .echouer(&"/un/dossier/très/long".repeat(8));
        let contexte = eframe::egui::Context::default();
        let entree = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 2000.0))),
            ..RawInput::default()
        };
        let mut largeur = 0.0;
        contexte
            .run_ui(entree, |ui| {
                ui.set_max_width(340.0);
                afficher(ui, &mut simulation);
                largeur = ui.min_rect().width();
            })
            .textures_delta
            .clear();
        assert!(largeur <= 340.5, "{largeur}");
    }
}
