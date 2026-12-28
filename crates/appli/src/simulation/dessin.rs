// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Tracés de la simulation dans la photo : ligne de référence, tracé de contrôle, traits en travers et points cliqués.

use coeur::hauteur::Direction;
use eframe::egui::{Align2, Color32, FontId, Painter, Pos2, Stroke, vec2};
use interface::theme::{COULEUR_ACCENT, COULEUR_VIGILANCE, nombre};

use crate::mesures::dessin_hauteur::{Cadre, VERT};
use crate::simulation::calcul::{Sommet, Traces};
use crate::simulation::gestes::Prise;
use crate::simulation::{Pointage, Simulation};

/// Liseré sombre sous les traits clairs, lisibles sur l'enrobé comme sur la peinture.
const LISERE: Color32 = Color32::from_black_alpha(170);
const EPAISSEUR: f32 = 2.0;
/// Tracé de contrôle survolé ou tenu.
const EPAISSEUR_SAISI: f32 = 4.0;
const EPAISSEUR_TRANSVERSAL: f32 = 1.5;
/// Opacité de ce qui est au-delà de la distance fiable.
const ATTENUATION: f32 = 0.3;
/// Écart (points) sous lequel une étiquette de distance est sautée.
const ECART_DES_ETIQUETTES: f32 = 28.0;
const RAYON_PASTILLE: f32 = 4.0;
const DEMI_CROIX: f32 = 6.0;
const TAILLE_TEXTE: f32 = 13.0;

/// Dessine la simulation de la photo `photo`.
pub fn dessiner(peintre: &Painter, cadre: &Cadre, simulation: &Simulation, photo: &str) {
    if let Some(calcul) = simulation
        .calcul()
        .filter(|calcul| calcul.entrees.photo == photo)
    {
        traces(peintre, cadre, &calcul.traces, simulation.prise);
    }
    if let Some(saisie) = simulation.saisie_de(photo) {
        pastilles(peintre, cadre, &saisie.bord);
        // Calage fait, on pointe le bord : les croix cacheraient l'enrobé
        if simulation.pointage() == Pointage::Traits {
            croix(peintre, cadre, &saisie.traits);
        }
    }
}

fn traces(peintre: &Painter, cadre: &Cadre, traces: &Traces, prise: Prise) {
    let blanc = Color32::WHITE;
    for transversal in &traces.transversaux {
        polyligne(
            peintre,
            cadre,
            &transversal.sommets,
            blanc,
            EPAISSEUR_TRANSVERSAL,
        );
    }
    polyligne(peintre, cadre, &traces.ligne, VERT, EPAISSEUR);
    let epaisseur = match prise {
        Prise::Aucune => EPAISSEUR,
        Prise::Survol | Prise::Tenue { .. } => EPAISSEUR_SAISI,
    };
    polyligne(peintre, cadre, &traces.controle, COULEUR_ACCENT, epaisseur);
    etiquettes(peintre, cadre, traces);
    let pointeur = peintre.ctx().input(|i| i.pointer.latest_pos());
    if let (Prise::Tenue { .. }, Some(pointeur)) = (prise, pointeur) {
        let largeur = format!("{} m", nombre(traces.decalage.abs(), 2));
        texte(
            peintre,
            pointeur + vec2(14.0, -10.0),
            &largeur,
            Color32::WHITE,
        );
    }
}

fn a_l_ecran(cadre: &Cadre, sommet: &Sommet) -> Option<Pos2> {
    cadre.vers_ecran(sommet.direction?)
}

/// Les segments visibles, leur liseré d'abord ; atténués au-delà de la distance fiable.
fn polyligne(
    peintre: &Painter,
    cadre: &Cadre,
    sommets: &[Sommet],
    couleur: Color32,
    epaisseur: f32,
) {
    let segments: Vec<([Pos2; 2], bool)> = sommets
        .windows(2)
        .filter_map(|paire| {
            let points = [a_l_ecran(cadre, &paire[0])?, a_l_ecran(cadre, &paire[1])?];
            Some((points, paire[0].fiable && paire[1].fiable))
        })
        .collect();
    for (couleur, epaisseur) in [(LISERE, epaisseur + 2.0), (couleur, epaisseur)] {
        for &(points, fiable) in &segments {
            let opacite = if fiable { 1.0 } else { ATTENUATION };
            let trait_ = Stroke::new(epaisseur, couleur.gamma_multiply(opacite));
            peintre.line_segment(points, trait_);
        }
    }
}

/// « 10 m », « 20 m »… au bout des traits en travers, sans chevauchement.
fn etiquettes(peintre: &Painter, cadre: &Cadre, traces: &Traces) {
    let mut precedente: Option<Pos2> = None;
    for transversal in &traces.transversaux {
        let Some(bout) = transversal.sommets.first() else {
            continue;
        };
        let Some(point) = a_l_ecran(cadre, bout).filter(|p| cadre.zone.contains(*p)) else {
            continue;
        };
        if precedente.is_some_and(|p| p.distance(point) < ECART_DES_ETIQUETTES) {
            continue;
        }
        precedente = Some(point);
        let opacite = if bout.fiable { 1.0 } else { ATTENUATION };
        texte(
            peintre,
            point + vec2(6.0, -2.0),
            &format!("{} m", transversal.distance),
            Color32::WHITE.gamma_multiply(opacite),
        );
    }
}

fn texte(peintre: &Painter, position: Pos2, contenu: &str, couleur: Color32) {
    for (decalage, teinte) in [(vec2(1.0, 1.0), LISERE), (vec2(0.0, 0.0), couleur)] {
        peintre.text(
            position + decalage,
            Align2::LEFT_BOTTOM,
            contenu,
            FontId::proportional(TAILLE_TEXTE),
            teinte,
        );
    }
}

/// Points cliqués au bord de la chaussée.
fn pastilles(peintre: &Painter, cadre: &Cadre, points: &[Direction]) {
    for point in points.iter().filter_map(|&d| cadre.vers_ecran(d)) {
        peintre.circle(point, RAYON_PASTILLE, VERT, Stroke::new(1.5, LISERE));
    }
}

/// Traits cliqués, numérotés du plus proche (le plus bas sous l'horizon) au plus lointain.
fn croix(peintre: &Painter, cadre: &Cadre, traits: &[Direction]) {
    let mut tries = traits.to_vec();
    tries.sort_by(|a, b| a.elevation.total_cmp(&b.elevation));
    for (rang, direction) in tries.into_iter().enumerate() {
        let Some(point) = cadre.vers_ecran(direction) else {
            continue;
        };
        for (couleur, epaisseur) in [(LISERE, 3.5), (COULEUR_VIGILANCE, 1.5)] {
            for bras in [vec2(DEMI_CROIX, 0.0), vec2(0.0, DEMI_CROIX)] {
                peintre.line_segment(
                    [point - bras, point + bras],
                    Stroke::new(epaisseur, couleur),
                );
            }
        }
        texte(
            peintre,
            point + vec2(5.0, -3.0),
            &(rang + 1).to_string(),
            COULEUR_VIGILANCE,
        );
    }
}
