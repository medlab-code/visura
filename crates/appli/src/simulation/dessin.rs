// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Tracés de la simulation dans la photo : ligne de référence, tracé de contrôle, traits en travers, points cliqués,
//! contour des objets saisis, et la mention « Simulation ».

use coeur::hauteur::Direction;
use coeur::repere::PointLocal;
use coeur::simulation::objets::Objet;
use eframe::egui::{
    Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, pos2,
    vec2,
};
use interface::theme::{COULEUR_ACCENT, COULEUR_VIGILANCE, nombre};

use crate::mesures::dessin_hauteur::{Cadre, VERT};
use crate::simulation::cadrage::cadrer;
use crate::simulation::calcul::{Calcul, Sommet, Traces};
use crate::simulation::formes::{Forme, forme};
use crate::simulation::gestes::{Prise, Saisi};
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
/// Longueurs (points) des tirets et des vides d'une ligne en pointillés.
const TIRET: f32 = 8.0;
const VIDE: f32 = 5.0;
const TAILLE_TEXTE: f32 = 13.0;
/// Contour de l'objet choisi, et de l'objet survolé ou tenu.
const EPAISSEUR_CHOISI: f32 = 1.0;
const EPAISSEUR_SAISI_D_UN_OBJET: f32 = 2.5;
/// Fond sombre de la mention « Simulation », lisible sur fond clair comme sombre, et ses marges.
const FOND_DE_LA_MENTION: Color32 = Color32::from_black_alpha(150);
const MARGE_DE_LA_MENTION: f32 = 8.0;
const REMBOURRAGE_DE_LA_MENTION: f32 = 5.0;
/// Voile sur la photo hors du cadre de l'export : choix de Visura.
const HORS_DU_CADRE: Color32 = Color32::from_black_alpha(140);

/// Dessine la simulation de la photo `photo`.
pub fn dessiner(peintre: &Painter, cadre: &Cadre, simulation: &Simulation, photo: &str) {
    let reperes = simulation.affichage().reperes;
    if let Some(calcul) = simulation
        .calcul()
        .filter(|calcul| calcul.entrees.photo == photo)
    {
        if reperes {
            traces(peintre, cadre, &calcul.traces, simulation.prise);
        }
        contours(peintre, cadre, simulation, calcul);
        if reperes && simulation.pointage() == Pointage::Effacements {
            effacement_choisi(peintre, cadre, simulation, calcul);
        }
        etiquette_de_la_prise(peintre, simulation, calcul);
    }
    if let Some(saisie) = simulation.saisie_de(photo).filter(|_| reperes) {
        pastilles(peintre, cadre, &saisie.bord, VERT);
        pastilles(peintre, cadre, &saisie.bord_oppose, COULEUR_ACCENT);
        match simulation.pointage() {
            Pointage::Effacements => {
                let points = simulation.points_en_cours();
                pastilles(peintre, cadre, &points, COULEUR_VIGILANCE);
            }
            Pointage::Masques => {
                let points = simulation.points_en_cours();
                pourtour(peintre, cadre, &points);
                pastilles(peintre, cadre, &points, Color32::WHITE);
            }
            _ => {}
        }
        // Calage fait, on pointe le bord : les croix cacheraient l'enrobé
        if simulation.pointage() == Pointage::Traits {
            croix(peintre, cadre, &saisie.traits);
        }
    }
}

/// Le cadre de l'export sur la photo, l'extérieur assombri.
pub fn cadre_de_l_export(peintre: &Painter, zone: Rect, champ_vertical: f64) {
    let rapport = f64::from(zone.width() / zone.height());
    let [x, y] = cadrer(champ_vertical, rapport).part;
    let taille = vec2(zone.width() * x as f32, zone.height() * y as f32);
    let cadre = Rect::from_center_size(zone.center(), taille);
    let dehors = [
        Rect::from_min_max(zone.min, pos2(zone.right(), cadre.top())),
        Rect::from_min_max(pos2(zone.left(), cadre.bottom()), zone.max),
        Rect::from_min_max(pos2(zone.left(), cadre.top()), cadre.left_bottom()),
        Rect::from_min_max(cadre.right_top(), pos2(zone.right(), cadre.bottom())),
    ];
    for bande in dehors {
        peintre.rect_filled(bande, 0.0, HORS_DU_CADRE);
    }
    let trait_ = Stroke::new(EPAISSEUR, Color32::WHITE);
    peintre.rect_stroke(cadre, 0.0, trait_, StrokeKind::Inside);
}

/// « Simulation » en bas à droite de la zone, à `retrait` points du bord droit (commandes de la photo).
pub fn mention(peintre: &Painter, zone: Rect, retrait: f32) {
    let texte = peintre.layout_no_wrap(
        "Simulation".to_owned(),
        FontId::proportional(TAILLE_TEXTE),
        Color32::WHITE,
    );
    let taille = texte.size() + 2.0 * vec2(REMBOURRAGE_DE_LA_MENTION, 2.0);
    let coin = zone.right_bottom() - vec2(retrait + MARGE_DE_LA_MENTION, MARGE_DE_LA_MENTION);
    let fond = Rect::from_min_size(coin - taille, taille);
    peintre.rect_filled(fond, CornerRadius::same(4), FOND_DE_LA_MENTION);
    peintre.galley(
        fond.min + vec2(REMBOURRAGE_DE_LA_MENTION, 2.0),
        texte,
        Color32::WHITE,
    );
}

/// Entoure l'objet choisi (repères montrés, en pointant l'aménagement) et, plus épais, celui que la souris saisit.
fn contours(peintre: &Painter, cadre: &Cadre, simulation: &Simulation, calcul: &Calcul) {
    let affichage = simulation.affichage();
    if !affichage.projet_visible {
        return;
    }
    let saisi = match simulation.prise.saisi() {
        Some(Saisi::Objet(rang)) => Some(rang),
        _ => None,
    };
    let choisi = simulation
        .choisi()
        .filter(|_| affichage.reperes && simulation.pointage() == Pointage::Objets);
    let Some(milieu) = calcul.milieu(simulation.objets(), affichage.u_cm) else {
        return;
    };
    for (rang, pose) in simulation.objets().iter().enumerate() {
        let epaisseur = if saisi == Some(rang) {
            EPAISSEUR_SAISI_D_UN_OBJET
        } else if choisi == Some(rang) {
            EPAISSEUR_CHOISI
        } else {
            continue;
        };
        let importees = simulation.dimensions_importees();
        let forme = forme(calcul, &pose.objet, &milieu, affichage.u_cm, &importees);
        if let Some(forme) = forme.filter(|_| pose.visible) {
            entourer(peintre, cadre, &forme, epaisseur);
        }
    }
}

fn entourer(peintre: &Painter, cadre: &Cadre, forme: &Forme, epaisseur: f32) {
    let trait_ = Stroke::new(epaisseur, COULEUR_ACCENT);
    let segment = |a: Option<Direction>, b: Option<Direction>| {
        let a_l_ecran = |d: Option<Direction>| cadre.vers_ecran(d?);
        if let (Some(a), Some(b)) = (a_l_ecran(a), a_l_ecran(b)) {
            peintre.line_segment([a, b], trait_);
        }
    };
    match forme {
        Forme::Ligne(stations) => {
            for paire in stations.windows(2) {
                segment(paire[0][1], paire[1][1]);
                segment(paire[0][2], paire[1][2]);
            }
        }
        Forme::Marque(pourtour) => {
            for (&a, &b) in pourtour.iter().zip(pourtour.iter().cycle().skip(1)) {
                segment(a, b);
            }
        }
        Forme::Panneau(silhouettes) => {
            for silhouette in silhouettes {
                for (&a, &b) in silhouette.iter().zip(silhouette.iter().cycle().skip(1)) {
                    segment(Some(a), Some(b));
                }
            }
        }
    }
}

/// L'effacement choisi : sa bande en pointillés, la zone copiée en trait fin.
fn effacement_choisi(peintre: &Painter, cadre: &Cadre, simulation: &Simulation, calcul: &Calcul) {
    let Some(compte) = simulation
        .effacement_choisi()
        .and_then(|r| calcul.compte(r))
    else {
        return;
    };
    let a_l_ecran = |points: &[PointLocal]| -> Vec<Option<Pos2>> {
        points
            .iter()
            .map(|&p| cadre.vers_ecran(calcul.sol.direction_du_point(p)?))
            .collect()
    };
    for bord in &compte.bords {
        for troncon in a_l_ecran(bord).split(Option::is_none) {
            let ligne: Vec<Pos2> = troncon.iter().flatten().copied().collect();
            let trait_ = Stroke::new(EPAISSEUR, COULEUR_VIGILANCE);
            peintre.extend(Shape::dashed_line(&ligne, trait_, TIRET, VIDE));
        }
    }
    let fin = Stroke::new(EPAISSEUR_CHOISI, Color32::WHITE);
    for copie in &compte.copie {
        for paire in a_l_ecran(copie).windows(2) {
            if let (Some(a), Some(b)) = (paire[0], paire[1]) {
                peintre.line_segment([a, b], fin);
            }
        }
    }
}

/// Le contour du masque choisi, refermé à partir de trois points.
fn pourtour(peintre: &Painter, cadre: &Cadre, points: &[Direction]) {
    let fermeture = points.first().filter(|_| points.len() > 2);
    let ligne: Vec<Pos2> = points
        .iter()
        .chain(fermeture)
        .filter_map(|&d| cadre.vers_ecran(d))
        .collect();
    for paire in ligne.windows(2) {
        peintre.line_segment([paire[0], paire[1]], Stroke::new(EPAISSEUR, Color32::WHITE));
    }
}

/// La valeur que règle le glissement, près du pointeur.
fn etiquette_de_la_prise(peintre: &Painter, simulation: &Simulation, calcul: &Calcul) {
    let pointeur = peintre.ctx().input(|i| i.pointer.latest_pos());
    let (Prise::Tenue { saisi, .. }, Some(pointeur)) = (simulation.prise, pointeur) else {
        return;
    };
    let valeur = match saisi {
        Saisi::Point(_) => return,
        Saisi::Controle => format!("{} m", nombre(calcul.traces.decalage.abs(), 2)),
        Saisi::Objet(rang) => match simulation.objets().get(rang).map(|pose| pose.objet) {
            Some(Objet::Bande(bande)) => format!("{} m", nombre(bande.largeur, 2)),
            Some(Objet::Ligne(ligne)) => format!("{} m", nombre(ligne.decalage, 2)),
            Some(Objet::Marque(marque)) => format!(
                "{} m, à {} m",
                nombre(marque.decalage, 2),
                nombre(marque.abscisse, 2)
            ),
            Some(Objet::Panneau(panneau)) => format!(
                "{} m, à {} m",
                nombre(panneau.decalage, 2),
                nombre(panneau.abscisse, 2)
            ),
            None => return,
        },
    };
    texte(
        peintre,
        pointeur + vec2(14.0, -10.0),
        &valeur,
        Color32::WHITE,
    );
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
    let epaisseur = if prise.saisi() == Some(Saisi::Controle) {
        EPAISSEUR_SAISI
    } else {
        EPAISSEUR
    };
    polyligne(peintre, cadre, &traces.controle, COULEUR_ACCENT, epaisseur);
    etiquettes(peintre, cadre, traces);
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

/// Points cliqués à un bord de la chaussée, de la couleur de son tracé.
fn pastilles(peintre: &Painter, cadre: &Cadre, points: &[Direction], couleur: Color32) {
    for point in points.iter().filter_map(|&d| cadre.vers_ecran(d)) {
        peintre.circle(point, RAYON_PASTILLE, couleur, Stroke::new(1.5, LISERE));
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
