// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Le dessin du panneau, en grand : on y clique la partie à modifier. Les dessins d'un même mât sont montrés l'un
//! sous l'autre.

use coeur::simulation::direction::{Zone, partie_au_point};
use coeur::simulation::objets::{Dessin, Panneau};
use eframe::egui::{
    Color32, CornerRadius, CursorIcon, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, vec2,
};
use interface::theme::COULEUR_ACCENT;

use super::Choix;
use crate::simulation::{Simulation, vignettes};

/// Hauteur (points) la plus grande d'un dessin, seul ou avec d'autres.
const HAUTEUR_SEUL: f32 = 200.0;
const HAUTEUR_A_PLUSIEURS: f32 = 120.0;

/// Le nom sous lequel les essais retrouvent le dessin de la place `place`.
pub(super) fn id(objet: usize, place: usize) -> Id {
    Id::unique(("panneau_texte : dessin", objet, place))
}

/// La zone de `zone` (fractions) dans le dessin peint en `dessin`.
fn dans(dessin: Rect, [x, y, w, h]: [f64; 4]) -> Rect {
    let coin = dessin.min + vec2(x as f32 * dessin.width(), y as f32 * dessin.height());
    let taille = vec2(w as f32 * dessin.width(), h as f32 * dessin.height());
    Rect::from_min_size(coin, taille)
}

fn fraction(dessin: Rect, point: Pos2) -> [f64; 2] {
    let p = point - dessin.min;
    [
        f64::from(p.x / dessin.width()),
        f64::from(p.y / dessin.height()),
    ]
}

/// Peint les dessins du mât ; rend vrai si un clic a choisi une partie. `encadrer` : la partie choisie a lieu d'être
/// montrée.
pub(super) fn dessins(
    ui: &mut Ui,
    simulation: &mut Simulation,
    panneau: &Panneau,
    choix: &mut Choix,
    encadrer: bool,
) -> bool {
    let presents: Vec<(usize, Dessin)> = panneau
        .dessins
        .iter()
        .enumerate()
        .filter_map(|(place, d)| d.map(|d| (place, d)))
        .collect();
    let hauteur_max = if presents.len() > 1 {
        HAUTEUR_A_PLUSIEURS
    } else {
        HAUTEUR_SEUL
    };
    let mut clic = false;
    for (place, dessin) in presents {
        let (proportion, zones) = match dessin {
            Dessin::Importe(rang) => simulation.importes().get(rang as usize).map_or_else(
                || (1.0, Vec::new()),
                |d| (d.proportion as f32, d.zones.clone()),
            ),
            Dessin::Modele(modele) => {
                let (l, h) = modele.dimensions(panneau.gamme);
                ((h / l) as f32, Vec::new())
            }
        };
        let largeur = ui.available_width();
        let hauteur = (largeur * proportion).min(hauteur_max);
        let (bande, _) = ui.allocate_exact_size(vec2(largeur, hauteur), Sense::hover());
        let taille = vec2(hauteur / proportion, hauteur);
        let zone = Rect::from_center_size(bande.center(), taille);
        vignettes::peindre_en_grand(ui, simulation, dessin, zone);
        if zones.is_empty() {
            continue;
        }
        let reponse = ui.interact(zone, id(choix.objet, place), Sense::click());
        let survolee = reponse
            .hover_pos()
            .and_then(|p| partie_au_point(&zones, fraction(zone, p)));
        if let Some(partie) = survolee {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            for z in zones.iter().filter(|z| z.partie == partie) {
                contour(ui, dans(zone, z.rect), Stroke::new(1.0, COULEUR_ACCENT));
            }
        }
        if reponse.clicked() {
            let ici = reponse.interact_pointer_pos();
            if let Some(partie) = ici.and_then(|p| partie_au_point(&zones, fraction(zone, p))) {
                choix.place = place;
                choix.partie = partie;
                clic = true;
            }
        }
        if encadrer && place == choix.place {
            encadrer_la_partie(ui, zone, &zones, choix.partie);
        }
    }
    clic
}

/// Le cadre bleu autour du texte de la partie choisie : son premier rectangle.
fn encadrer_la_partie(ui: &Ui, dessin: Rect, zones: &[Zone], partie: usize) {
    if let Some(z) = zones.iter().find(|z| z.partie == partie) {
        let cadre = dans(dessin, z.rect).expand(2.0);
        // Un liseré clair détache le bleu d'un panneau sombre
        contour(ui, cadre.expand(1.0), Stroke::new(1.0, Color32::WHITE));
        contour(ui, cadre, Stroke::new(2.5, COULEUR_ACCENT));
    }
}

fn contour(ui: &Ui, rect: Rect, trait_: Stroke) {
    ui.painter()
        .rect_stroke(rect, CornerRadius::same(3), trait_, StrokeKind::Middle);
}
