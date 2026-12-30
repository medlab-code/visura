// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Tracés de la simulation dans la photo : ligne de référence, tracé de contrôle, traits en travers, points cliqués,
//! contour des objets saisis, et la mention « Simulation ».

use coeur::hauteur::Direction;
use coeur::repere::PointLocal;
use coeur::simulation::effacement::Copie;
use coeur::simulation::objets::{Marque, Objet, Panneau};
use coeur::simulation::tampon::decaler;
use eframe::egui::{
    Align2, Color32, CornerRadius, CursorIcon, FontId, Painter, Pos2, Rect, Shape, Stroke,
    StrokeKind, pos2, vec2,
};
use interface::theme::{COULEUR_ACCENT, COULEUR_VIGILANCE, nombre};

use crate::mesures::dessin_hauteur::{Cadre, VERT};
use crate::simulation::cadrage::cadrer;
use crate::simulation::calcul::{Calcul, Sommet, Traces};
use crate::simulation::carrefour::pied_vise;
use crate::simulation::formes::{Forme, forme};
use crate::simulation::gestes::{Prise, Saisi};
use crate::simulation::retrait::{Avancement, Genre};
use crate::simulation::signaux::Importes;
use crate::simulation::{Pointage, Simulation};

/// Liseré sombre sous les traits clairs, lisibles sur l'enrobé comme sur la peinture.
const LISERE: Color32 = Color32::from_black_alpha(170);
const EPAISSEUR: f32 = 2.0;
/// Tracé de contrôle survolé ou tenu.
const EPAISSEUR_SAISI: f32 = 4.0;
/// Bords et grille discrets, pour laisser voir la photo : choix de Visura.
const DISCRET: Style = Style {
    epaisseur: 1.0,
    opacite: 0.5,
    debord: 1.0,
};
/// Longueur (points d'écran) d'une graduation de la grille au plus, et sa part de la largeur vue : choix de Visura.
const GRADUATION: f32 = 14.0;
const PART_DE_LA_GRADUATION: f32 = 0.15;
/// Opacité des étiquettes de distance : choix de Visura.
const OPACITE_DES_ETIQUETTES: f32 = 0.8;
/// Opacité de ce qui est au-delà de la distance fiable.
const ATTENUATION: f32 = 0.3;
/// Écart (points) sous lequel une étiquette de distance est sautée.
const ECART_DES_ETIQUETTES: f32 = 28.0;
/// Rayon et opacité d'un point cliqué, près du pointeur puis loin de lui : choix de Visura.
const POINT_PRES: (f32, f32) = (4.0, 1.0);
const POINT_LOIN: (f32, f32) = (2.5, 0.5);
/// Distance (points d'écran) au pointeur sous laquelle un point se montre en plein : choix de Visura.
const PORTEE_DU_POINTEUR: f32 = 40.0;
const DEMI_CROIX: f32 = 6.0;
/// Anneau au sol qui attend le pied d'un panneau au carrefour : rayon (m) et points.
const RAYON_DE_L_ANNEAU: f64 = 0.4;
const POINTS_DE_L_ANNEAU: u32 = 24;
/// Longueurs (points) des tirets et des vides d'une ligne en pointillés.
const TIRET: f32 = 8.0;
const VIDE: f32 = 5.0;
const TAILLE_TEXTE: f32 = 13.0;
/// Contour de l'objet survolé ou tenu : choix de Visura.
const EPAISSEUR_DU_CONTOUR: f32 = 1.5;
/// Trait de la zone copiée par un effacement.
const EPAISSEUR_DE_LA_COPIE: f32 = 1.0;
/// Fond sombre de la mention « Simulation », lisible sur fond clair comme sombre, et ses marges.
const FOND_DE_LA_MENTION: Color32 = Color32::from_black_alpha(150);
const MARGE_DE_LA_MENTION: f32 = 8.0;
const REMBOURRAGE_DE_LA_MENTION: f32 = 5.0;
/// Voile sur la photo hors du cadre de l'export : choix de Visura.
const HORS_DU_CADRE: Color32 = Color32::from_black_alpha(140);

/// Dessine la simulation de la photo `photo`.
pub fn dessiner(peintre: &Painter, cadre: &Cadre, simulation: &Simulation, photo: &str) {
    // « Voir l'avant » : la photo seule
    if simulation.avant_tenu() {
        return;
    }
    let outils = simulation.outils_montres();
    if let Some(calcul) = simulation
        .calcul()
        .filter(|calcul| calcul.entrees.photo == photo)
    {
        if outils {
            traces(peintre, cadre, &calcul.traces, simulation);
        }
        contour(peintre, cadre, simulation, calcul);
        if outils && simulation.pointage() == Pointage::Effacements {
            effacement_choisi(peintre, cadre, simulation, calcul);
        }
        if outils && simulation.pointage() == Pointage::Tampons {
            source_du_tampon(peintre, cadre, simulation, calcul);
        }
        etiquette_de_la_prise(peintre, simulation, calcul);
        if simulation.attend_le_pied().is_some() {
            anneau_du_pied(peintre, cadre, calcul);
        }
    }
    if outils {
        calculs_en_cours(peintre, cadre, simulation, photo);
        points_de_la_tache(peintre, cadre, simulation, photo);
    }
}

/// Les points de la liste en cours, son pourtour, ou les croix des traits.
fn points_de_la_tache(peintre: &Painter, cadre: &Cadre, simulation: &Simulation, photo: &str) {
    let Some(saisie) = simulation.saisie_de(photo) else {
        return;
    };
    let (couleur, ferme) = match simulation.pointage() {
        Pointage::Bord => (VERT, false),
        Pointage::BordOppose => (COULEUR_ACCENT, false),
        Pointage::Effacements => (COULEUR_VIGILANCE, false),
        Pointage::Tampons => (COULEUR_ACCENT, true),
        Pointage::Masques => (Color32::WHITE, true),
        // Calage fait, on pointe le bord : les croix cacheraient l'enrobé
        Pointage::Traits => return croix(peintre, cadre, &saisie.traits),
        Pointage::Objets => return,
    };
    let points = simulation.points_en_cours();
    if ferme {
        pourtour(peintre, cadre, &points);
    }
    pastilles(peintre, cadre, &points, couleur, simulation.prise);
}

/// « Calcul en cours… » sur le contour de ce qui se rebouche.
fn calculs_en_cours(peintre: &Painter, cadre: &Cadre, simulation: &Simulation, photo: &str) {
    let Some(saisie) = simulation.saisie_de(photo) else {
        return;
    };
    let tampons = saisie.tampons.iter().enumerate();
    let effacements = saisie.effacements.iter().enumerate();
    let listes = tampons
        .map(|(rang, t)| (Genre::Objet, rang, &t.points))
        .chain(effacements.map(|(rang, e)| (Genre::Ligne, rang, &e.points)));
    for (genre, rang, points) in listes {
        if simulation.avancement(genre, rang) != Some(&Avancement::Calcul) {
            continue;
        }
        if genre == Genre::Objet {
            pourtour(peintre, cadre, points);
        }
        let ecran: Vec<Pos2> = points.iter().filter_map(|&d| cadre.vers_ecran(d)).collect();
        if let Some(&premier) = ecran.first() {
            let somme = ecran
                .iter()
                .skip(1)
                .fold(premier.to_vec2(), |s, p| s + p.to_vec2());
            let milieu = (somme / ecran.len() as f32).to_pos2();
            texte(peintre, milieu, "Calcul en cours…", Color32::WHITE);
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

/// L'objet à entourer : celui que la souris survole ou tient, et lui seul.
pub fn objet_entoure(simulation: &Simulation) -> Option<usize> {
    let montre = simulation.outils_montres() && simulation.affichage().projet_visible;
    match simulation.prise.saisi() {
        Some(Saisi::Objet(rang)) if montre => Some(rang),
        _ => None,
    }
}

fn contour(peintre: &Painter, cadre: &Cadre, simulation: &Simulation, calcul: &Calcul) {
    let Some(rang) = objet_entoure(simulation) else {
        return;
    };
    let affichage = simulation.affichage();
    let milieu = calcul.milieu(simulation.objets(), affichage.u_cm);
    let Some(pose) = simulation.objets().get(rang) else {
        return;
    };
    let dimensions = simulation.dimensions_importees();
    let cartouches = simulation.cartouches_importes();
    let supports = simulation.supports_importes();
    let importes = Importes {
        dimensions: &dimensions,
        cartouches: &cartouches,
        supports: &supports,
    };
    let forme = forme(
        calcul,
        &pose.objet,
        milieu.as_ref(),
        affichage.u_cm,
        importes,
    );
    if let Some(forme) = forme.filter(|_| pose.visible) {
        entourer(peintre, cadre, &forme);
    }
}

fn entourer(peintre: &Painter, cadre: &Cadre, forme: &Forme) {
    let trait_ = Stroke::new(EPAISSEUR_DU_CONTOUR, COULEUR_ACCENT);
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
    for bord in &compte.bords_vus {
        let bord: Vec<Option<Pos2>> = bord.iter().map(|d| cadre.vers_ecran((*d)?)).collect();
        for troncon in bord.split(Option::is_none) {
            let ligne: Vec<Pos2> = troncon.iter().flatten().copied().collect();
            let trait_ = Stroke::new(EPAISSEUR, COULEUR_VIGILANCE);
            peintre.extend(Shape::dashed_line(&ligne, trait_, TIRET, VIDE));
        }
    }
    // La zone copiée ne se montre que pour l'ancienne méthode
    let rang = simulation.effacement_choisi().unwrap_or(0);
    let copie_choisie = simulation.saisie().effacements[rang].copie != Copie::Auto
        || matches!(
            simulation.avancement(Genre::Ligne, rang),
            Some(Avancement::Echec(_))
        );
    let fin = Stroke::new(EPAISSEUR_DE_LA_COPIE, Color32::WHITE);
    for copie in compte.copie.iter().filter(|_| copie_choisie) {
        for paire in a_l_ecran(copie).windows(2) {
            if let (Some(a), Some(b)) = (paire[0], paire[1]) {
                peintre.line_segment([a, b], fin);
            }
        }
    }
}

/// En tirets, le contour de ce que copie le tampon choisi ; plus épais quand la souris le saisit.
fn source_du_tampon(peintre: &Painter, cadre: &Cadre, simulation: &Simulation, calcul: &Calcul) {
    let Some(contour) = contour_de_la_source(simulation, calcul) else {
        return;
    };
    let mut ligne: Vec<Pos2> = contour
        .iter()
        .filter_map(|&d| cadre.vers_ecran(d))
        .collect();
    ligne.extend(ligne.first().copied());
    let epaisseur = if simulation.prise.saisi() == Some(Saisi::Source) {
        EPAISSEUR_SAISI
    } else {
        EPAISSEUR
    };
    let trait_ = Stroke::new(epaisseur, COULEUR_VIGILANCE);
    peintre.extend(Shape::dashed_line(&ligne, trait_, TIRET, VIDE));
}

/// Le contour du tampon choisi, déplacé sur sa source ; `None` sans source.
pub fn contour_de_la_source(simulation: &Simulation, calcul: &Calcul) -> Option<Vec<Direction>> {
    let rang = simulation.tampon_choisi()?;
    let decalage = calcul.tamponne(rang)?.decalage?;
    let points = simulation.points_en_cours();
    Some(points.iter().map(|&d| decaler(d, decalage)).collect())
}

/// Le contour du masque ou du tampon choisi, refermé à partir de trois points.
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

/// Sous le pointeur, en attente du pied : un anneau au sol et sa distance ; rien si le sol n'est pas vu.
fn anneau_du_pied(peintre: &Painter, cadre: &Cadre, calcul: &Calcul) {
    let contexte = peintre.ctx();
    // Le panneau de réglages, par-dessus la photo, garde son curseur
    let Some(pointeur) = contexte.input(|i| i.pointer.latest_pos()).filter(|&p| {
        cadre.zone.contains(p)
            && contexte
                .layer_id_at(p)
                .is_none_or(|l| l == peintre.layer_id())
    }) else {
        return;
    };
    let Some((pied, distance)) = pied_vise(calcul, cadre.depuis_ecran(pointeur)) else {
        return;
    };
    contexte.set_cursor_icon(CursorIcon::Crosshair);
    let tour: Vec<Pos2> = (0..=POINTS_DE_L_ANNEAU)
        .filter_map(|k| {
            let angle = std::f64::consts::TAU * f64::from(k) / f64::from(POINTS_DE_L_ANNEAU);
            let point = PointLocal {
                est: pied.est + RAYON_DE_L_ANNEAU * angle.cos(),
                nord: pied.nord + RAYON_DE_L_ANNEAU * angle.sin(),
            };
            cadre.vers_ecran(calcul.sol.direction_du_point(point)?)
        })
        .collect();
    for (couleur, epaisseur) in [(LISERE, 4.5), (Color32::WHITE, EPAISSEUR)] {
        peintre.add(Shape::line(tour.clone(), Stroke::new(epaisseur, couleur)));
    }
    texte(
        peintre,
        pointeur + vec2(14.0, 30.0),
        &a_tant_de_vous(distance),
        Color32::WHITE,
    );
}

/// « à 11,0 m de vous ».
pub fn a_tant_de_vous(distance: f64) -> String {
    format!("à {} m de vous", nombre(distance, 1))
}

/// La valeur que règle le glissement, près du pointeur.
fn etiquette_de_la_prise(peintre: &Painter, simulation: &Simulation, calcul: &Calcul) {
    let pointeur = peintre.ctx().input(|i| i.pointer.latest_pos());
    let (Prise::Tenue { saisi, droit, .. }, Some(pointeur)) = (simulation.prise, pointeur) else {
        return;
    };
    let valeur = match saisi {
        Saisi::Point(_) | Saisi::Source => return,
        Saisi::Controle => format!("{} m", nombre(calcul.traces.decalage.abs(), 2)),
        Saisi::Objet(rang) => match simulation.objets().get(rang).map(|pose| pose.objet) {
            Some(Objet::Panneau(Panneau {
                carrefour: Some(carrefour),
                ..
            })) => a_tant_de_vous(carrefour.distance(calcul.sol.pose().position)),
            Some(Objet::Bande(bande)) => format!("{} m", nombre(bande.largeur, 2)),
            Some(Objet::Ligne(ligne)) => format!("{} m", nombre(ligne.decalage, 2)),
            Some(Objet::Aplat(aplat)) => format!("{} m", nombre(aplat.decalage, 2)),
            // En travers, la cote au bord donne sa distance
            Some(Objet::Panneau(_) | Objet::Marque(_)) if droit => return,
            Some(
                Objet::Panneau(Panneau { abscisse, .. }) | Objet::Marque(Marque { abscisse, .. }),
            ) => format!(
                "{} m {}",
                nombre(abscisse.abs(), 2),
                if abscisse < 0.0 {
                    "derrière"
                } else {
                    "devant"
                }
            ),
            None => return,
        },
    };
    // Sous le pointeur pour un objet posé : au-dessus, elle couvrirait le panneau ou la cote au bord d'une marque
    let pose = matches!(saisi, Saisi::Objet(rang)
        if matches!(simulation.objets().get(rang).map(|pose| pose.objet), Some(Objet::Panneau(_) | Objet::Marque(_))));
    let ecart = if pose {
        vec2(14.0, 40.0)
    } else {
        vec2(14.0, -10.0)
    };
    texte(peintre, pointeur + ecart, &valeur, Color32::WHITE);
}

/// Épaisseur, opacité et débord du liseré d'un trait.
#[derive(Clone, Copy)]
struct Style {
    epaisseur: f32,
    opacite: f32,
    debord: f32,
}

impl Style {
    fn franc(epaisseur: f32) -> Self {
        Self {
            epaisseur,
            opacite: 1.0,
            debord: 2.0,
        }
    }
}

/// La grille et les deux bords, discrets ; le bord de la tâche en cours et le tracé survolé ou tenu, francs.
fn traces(peintre: &Painter, cadre: &Cadre, traces: &Traces, simulation: &Simulation) {
    let reperes = simulation.reperes_de_la_route();
    if reperes {
        grille(peintre, cadre, traces);
    }
    let pointage = simulation.pointage();
    let saisi = simulation.prise.saisi() == Some(Saisi::Controle);
    let bords = [
        (&traces.ligne, VERT, Pointage::Bord, false),
        (
            &traces.controle,
            COULEUR_ACCENT,
            Pointage::BordOppose,
            saisi,
        ),
    ];
    for (sommets, couleur, tache, saisi) in bords {
        let style = if saisi {
            Style::franc(EPAISSEUR_SAISI)
        } else if pointage == tache {
            Style::franc(EPAISSEUR)
        } else if reperes {
            DISCRET
        } else {
            continue;
        };
        polyligne(peintre, cadre, sommets, couleur, style);
    }
    if reperes {
        etiquettes(peintre, cadre, traces);
    }
}

/// À chaque transversal, une graduation depuis chacun des deux bords vers l'intérieur.
fn grille(peintre: &Painter, cadre: &Cadre, traces: &Traces) {
    let mut segments_vus: Vec<([Pos2; 2], bool)> = Vec::new();
    for transversal in &traces.transversaux {
        let vus: Vec<(Pos2, bool)> = transversal
            .sommets
            .iter()
            .filter_map(|s| Some((a_l_ecran(cadre, s)?, s.fiable)))
            .collect();
        let points: Vec<Pos2> = vus.iter().map(|&(point, _)| point).collect();
        if let Some(bouts) = graduations(&points) {
            let fiables = [vus[0].1, vus[vus.len() - 1].1];
            segments_vus.extend(bouts.into_iter().zip(fiables));
        }
    }
    segments(peintre, &segments_vus, Color32::WHITE, DISCRET);
}

/// Les graduations aux deux bouts d'un transversal vu en `points` : depuis chaque bout vers son voisin.
fn graduations(points: &[Pos2]) -> Option<[[Pos2; 2]; 2]> {
    let [premier, second, ..] = *points else {
        return None;
    };
    let [.., avant_dernier, dernier] = *points else {
        return None;
    };
    let longueur = GRADUATION.min(PART_DE_LA_GRADUATION * premier.distance(dernier));
    let depuis = |bout: Pos2, vers: Pos2| [bout, bout + (vers - bout).normalized() * longueur];
    Some([depuis(premier, second), depuis(dernier, avant_dernier)])
}

fn a_l_ecran(cadre: &Cadre, sommet: &Sommet) -> Option<Pos2> {
    cadre.vers_ecran(sommet.direction?)
}

/// Les segments visibles d'une ligne.
fn polyligne(peintre: &Painter, cadre: &Cadre, sommets: &[Sommet], couleur: Color32, style: Style) {
    let visibles: Vec<([Pos2; 2], bool)> = sommets
        .windows(2)
        .filter_map(|paire| {
            let points = [a_l_ecran(cadre, &paire[0])?, a_l_ecran(cadre, &paire[1])?];
            Some((points, paire[0].fiable && paire[1].fiable))
        })
        .collect();
    segments(peintre, &visibles, couleur, style);
}

/// Des segments, leur liseré d'abord ; atténués au-delà de la distance fiable.
fn segments(peintre: &Painter, segments: &[([Pos2; 2], bool)], couleur: Color32, style: Style) {
    let lisere = (LISERE, style.epaisseur + style.debord);
    for (couleur, epaisseur) in [lisere, (couleur, style.epaisseur)] {
        for &(points, fiable) in segments {
            let attenuation = if fiable { 1.0 } else { ATTENUATION };
            let couleur = couleur.gamma_multiply(style.opacite * attenuation);
            peintre.line_segment(points, Stroke::new(epaisseur, couleur));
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
        let attenuation = if bout.fiable { 1.0 } else { ATTENUATION };
        texte(
            peintre,
            point + vec2(6.0, -2.0),
            &format!("{} m", transversal.distance),
            Color32::WHITE.gamma_multiply(OPACITE_DES_ETIQUETTES * attenuation),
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

/// Points de la liste en cours : petits et pâles, pleins près du pointeur ou tenus.
fn pastilles(
    peintre: &Painter,
    cadre: &Cadre,
    points: &[Direction],
    couleur: Color32,
    prise: Prise,
) {
    let pointeur = peintre
        .ctx()
        .input(|i| i.pointer.latest_pos())
        .filter(|&p| cadre.zone.contains(p));
    for (rang, &direction) in points.iter().enumerate() {
        let Some(point) = cadre.vers_ecran(direction) else {
            continue;
        };
        let tenu = matches!(prise, Prise::Tenue { saisi: Saisi::Point(tenu), .. } if tenu == rang);
        let (rayon, opacite) = aspect_du_point(pointeur.map(|p| p.distance(point)), tenu);
        let bord = Stroke::new(1.5, LISERE.gamma_multiply(opacite));
        peintre.circle(point, rayon, couleur.gamma_multiply(opacite), bord);
    }
}

/// Rayon et opacité d'un point selon sa distance au pointeur ; `None` : pas de pointeur sur la photo.
fn aspect_du_point(distance: Option<f32>, tenu: bool) -> (f32, f32) {
    if tenu || distance.is_some_and(|d| d < PORTEE_DU_POINTEUR) {
        POINT_PRES
    } else {
        POINT_LOIN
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_point_n_est_plein_que_pres_du_pointeur_ou_tenu() {
        assert_eq!(aspect_du_point(None, false), POINT_LOIN);
        assert_eq!(aspect_du_point(Some(40.0), false), POINT_LOIN);
        assert_eq!(aspect_du_point(Some(39.0), false), POINT_PRES);
        assert_eq!(aspect_du_point(None, true), POINT_PRES);
    }

    #[test]
    fn la_grille_ne_gradue_que_les_bords() {
        let large = [pos2(0.0, 0.0), pos2(200.0, 0.0), pos2(400.0, 0.0)];
        let [gauche, droite] = graduations(&large).expect("graduations");
        assert_eq!(gauche, [pos2(0.0, 0.0), pos2(14.0, 0.0)]);
        assert_eq!(droite, [pos2(400.0, 0.0), pos2(386.0, 0.0)]);
        // Au loin, 15 % de la largeur vue
        let [gauche, _] = graduations(&[pos2(0.0, 0.0), pos2(20.0, 0.0)]).expect("graduations");
        assert_eq!(gauche, [pos2(0.0, 0.0), pos2(3.0, 0.0)]);
        assert!(graduations(&[pos2(0.0, 0.0)]).is_none());
    }
}
