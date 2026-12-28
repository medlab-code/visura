// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Saisie à la souris. On glisse le tracé de contrôle parallèle pour l'écarter du bord de chaussée ou l'en rapprocher (un
//! tracé qui suit le bord opposé cliqué ne se glisse pas : ses points le commandent) ; en
//! pointant l'aménagement, on glisse aussi une ligne (décalage), la ligne d'une bande (largeur) ou une marque (décalage
//! et abscisse) ; un panneau se saisit par sa silhouette et son pied suit. Dans les pointages à points, on glisse aussi une pastille de la liste en cours. Pas de tracé pendant le
//! calage : les clics près de lui désignent alors des traits.

use coeur::hauteur::Direction;
use coeur::simulation::objets::{
    Appui, LARGEUR_LIGNE_DE_BANDE_U, Objet, Panneau, largeur_de_ligne,
};
use eframe::egui::{CursorIcon, Pos2, Ui};

use crate::mesures::dessin_hauteur::{Cadre, SAISIE_PX, projeter_sur_segment};
use crate::simulation::calcul::Calcul;
use crate::simulation::formes::{Forme, forme};
use crate::simulation::signaux::{distance_du_pied, place_du_pied};
use crate::simulation::{DECALAGE_MAX, Pointage, Simulation};

/// Bornes (m) de la largeur d'une bande cyclable : choix de Visura.
pub const LARGEURS_DE_BANDE: [f64; 2] = [0.5, 4.0];
/// Rayon (points d'écran) de la prise d'une pastille : choix de Visura.
const PRISE_D_UN_POINT: f32 = 10.0;

/// Ce que la souris saisit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Saisi {
    Controle,
    /// Rang de l'objet sur la photo.
    Objet(usize),
    /// Rang du point dans la liste en cours.
    Point(usize),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Prise {
    #[default]
    Aucune,
    /// Le pointeur est dessus.
    Survol(Saisi),
    /// Le bouton le tient : écart entre les valeurs et ce que montre le pointeur à la saisie, pour qu'il ne saute pas.
    Tenue { saisi: Saisi, ecart: [f64; 2] },
}

impl Prise {
    pub fn saisi(self) -> Option<Saisi> {
        match self {
            Self::Aucune => None,
            Self::Survol(saisi) | Self::Tenue { saisi, .. } => Some(saisi),
        }
    }
}

/// Lit le pointeur : saisit, glisse et lâche. Vrai si le pointeur sert ici pendant cette image (la visionneuse ne tourne
/// pas et n'ajoute pas de point). `sur_la_photo` : le pointeur est sur la photo, sans rien par-dessus.
pub fn saisir(
    ui: &Ui,
    cadre: Option<&Cadre>,
    sur_la_photo: bool,
    simulation: &mut Simulation,
) -> bool {
    let etait_tenue = matches!(simulation.prise, Prise::Tenue { .. });
    simulation.prise = cadre
        .zip(ui.input(|i| i.pointer.latest_pos()))
        .and_then(|(cadre, point)| nouvelle_prise(ui, cadre, point, sur_la_photo, simulation))
        .unwrap_or_default();
    if let Some(saisi) = simulation.prise.saisi() {
        ui.ctx().set_cursor_icon(curseur(simulation, saisi));
    }
    // L'image où le bouton est lâché sert encore au geste : elle ne doit pas ajouter de point.
    etait_tenue || simulation.prise != Prise::Aucune
}

fn curseur(simulation: &Simulation, saisi: Saisi) -> CursorIcon {
    match saisi {
        Saisi::Point(_) => CursorIcon::Move,
        Saisi::Objet(rang)
            if matches!(
                objet(simulation, rang),
                Some(Objet::Marque(_) | Objet::Panneau(_))
            ) =>
        {
            CursorIcon::Move
        }
        _ => CursorIcon::ResizeHorizontal,
    }
}

fn nouvelle_prise(
    ui: &Ui,
    cadre: &Cadre,
    point: Pos2,
    sur_la_photo: bool,
    simulation: &mut Simulation,
) -> Option<Prise> {
    let (appui, tenu, glisse) = ui.input(|i| {
        (
            i.pointer.primary_pressed(),
            i.pointer.primary_down(),
            i.pointer.is_decidedly_dragging(),
        )
    });
    let direction = cadre.depuis_ecran(point);
    if let (Prise::Tenue { saisi, ecart }, true) = (simulation.prise, tenu) {
        // Au-dessus de l'horizon, rien ne bouge.
        if glisse && let Some([a, b]) = vu(simulation, saisi, direction) {
            regler(simulation, saisi, [a + ecart[0], b + ecart[1]]);
            ui.ctx().request_repaint();
        }
        return Some(simulation.prise);
    }
    if !sur_la_photo {
        return None;
    }
    let saisi = sous_le_pointeur(cadre, simulation, point)?;
    if !appui {
        return (!tenu).then_some(Prise::Survol(saisi));
    }
    if let Saisi::Objet(rang) = saisi {
        simulation.choisir(rang);
    }
    let [a, b] = vu(simulation, saisi, direction)?;
    let [x, y] = valeur(simulation, saisi)?;
    Some(Prise::Tenue {
        saisi,
        ecart: [x - a, y - b],
    })
}

fn objet(simulation: &Simulation, rang: usize) -> Option<Objet> {
    simulation.objets().get(rang).map(|pose| pose.objet)
}

/// Les valeurs de ce qui est saisi : cap et élévation, décalage, largeur, ou décalage et abscisse.
fn valeur(simulation: &Simulation, saisi: Saisi) -> Option<[f64; 2]> {
    let rang = match saisi {
        Saisi::Point(rang) => {
            let point = *simulation.points_en_cours().get(rang)?;
            return Some([point.cap, point.elevation]);
        }
        Saisi::Controle => return Some([simulation.calcul()?.traces.decalage, 0.0]),
        Saisi::Objet(rang) => rang,
    };
    Some(match objet(simulation, rang)? {
        Objet::Bande(bande) => [bande.largeur, 0.0],
        Objet::Ligne(ligne) => [ligne.decalage, 0.0],
        Objet::Marque(marque) => [marque.decalage, marque.abscisse],
        // La direction du pied : la souris saisit la silhouette, le pied suit
        Objet::Panneau(_) => {
            let pied = simulation.pied_du_panneau(rang)?;
            [pied.cap, pied.elevation]
        }
    })
}

/// Les mêmes valeurs, lues dans cette direction ou au point du sol qu'on y voit.
fn vu(simulation: &Simulation, saisi: Saisi, direction: Direction) -> Option<[f64; 2]> {
    let en_direction = match saisi {
        Saisi::Point(_) => true,
        Saisi::Objet(rang) => matches!(objet(simulation, rang), Some(Objet::Panneau(_))),
        Saisi::Controle => false,
    };
    if en_direction {
        return Some([direction.cap, direction.elevation]);
    }
    let calcul = simulation.calcul()?;
    let (abscisse, decalage) = calcul.place_vue(direction)?;
    let Saisi::Objet(rang) = saisi else {
        return Some([decalage, 0.0]);
    };
    Some(match objet(simulation, rang)? {
        Objet::Bande(_) => {
            let ligne = largeur_de_ligne(LARGEUR_LIGNE_DE_BANDE_U, simulation.affichage().u_cm);
            [calcul.cote() * decalage - ligne / 2.0, 0.0]
        }
        Objet::Ligne(ligne) if ligne.appui == Appui::Milieu => {
            let milieu = calcul.milieu(simulation.objets(), simulation.affichage().u_cm)?;
            [decalage - milieu.a(abscisse), 0.0]
        }
        Objet::Ligne(_) => [decalage, 0.0],
        Objet::Marque(_) => [decalage, abscisse],
        Objet::Panneau(_) => return None,
    })
}

fn au_centimetre(valeur: f64) -> f64 {
    (valeur * 100.0).round() / 100.0
}

fn regler(simulation: &mut Simulation, saisi: Saisi, valeurs: [f64; 2]) {
    if let Saisi::Point(rang) = saisi {
        let [cap, elevation] = valeurs;
        let cap = cap.rem_euclid(360.0);
        simulation.deplacer_le_point(rang, Direction { cap, elevation });
        return;
    }
    if let Saisi::Objet(rang) = saisi
        && let Some(Objet::Panneau(panneau)) = objet(simulation, rang)
    {
        deplacer_le_panneau(simulation, rang, panneau, valeurs);
        return;
    }
    let [valeur, abscisse] = valeurs.map(au_centimetre);
    let Saisi::Objet(rang) = saisi else {
        simulation.regler_le_decalage(valeur);
        return;
    };
    let Some(mut objet) = objet(simulation, rang) else {
        return;
    };
    let decalage = valeur.clamp(-DECALAGE_MAX, DECALAGE_MAX);
    match &mut objet {
        Objet::Bande(bande) => {
            bande.largeur = valeur.clamp(LARGEURS_DE_BANDE[0], LARGEURS_DE_BANDE[1]);
        }
        Objet::Ligne(ligne) => ligne.decalage = decalage,
        Objet::Panneau(_) => return,
        Objet::Marque(marque) => {
            let etendue = simulation.calcul().and_then(Calcul::etendue);
            let (premier, dernier) = etendue.unwrap_or((marque.abscisse, marque.abscisse));
            marque.decalage = decalage;
            marque.abscisse = abscisse.max(premier).min(dernier);
        }
    }
    simulation.changer(rang, objet);
}

/// Met le pied du panneau au point vu dans la direction (cap, élévation), sur la ligne de référence au plus loin.
fn deplacer_le_panneau(
    simulation: &mut Simulation,
    rang: usize,
    mut panneau: Panneau,
    [cap, elevation]: [f64; 2],
) {
    let direction = Direction {
        cap: cap.rem_euclid(360.0),
        elevation,
    };
    let place = simulation
        .calcul()
        .and_then(|calcul| place_du_pied(calcul, direction, panneau.pied));
    if let Some((abscisse, decalage)) = place {
        panneau.abscisse = au_centimetre(abscisse);
        panneau.decalage = au_centimetre(decalage.clamp(-DECALAGE_MAX, DECALAGE_MAX));
        simulation.changer(rang, Objet::Panneau(panneau));
    }
}

/// Ce qui est à portée de saisie de `point` : les pastilles et les objets d'abord, puis le tracé de contrôle.
fn sous_le_pointeur(cadre: &Cadre, simulation: &Simulation, point: Pos2) -> Option<Saisi> {
    if let Some(rang) = point_sous(cadre, simulation, point) {
        return Some(Saisi::Point(rang));
    }
    if simulation.pointage() == Pointage::Traits {
        return None;
    }
    if simulation.pointage() == Pointage::Objets
        && let Some(rang) = objet_sous(cadre, simulation, point)
    {
        return Some(Saisi::Objet(rang));
    }
    let calcul = simulation.calcul()?;
    (trace_glissable(simulation) && sur_le_trace(cadre, calcul, point)).then_some(Saisi::Controle)
}

/// La pastille de la liste en cours la plus proche de `point`, à portée de saisie ; repères montrés seulement.
fn point_sous(cadre: &Cadre, simulation: &Simulation, point: Pos2) -> Option<usize> {
    if !simulation.affichage().reperes {
        return None;
    }
    simulation
        .points_en_cours()
        .iter()
        .enumerate()
        .filter_map(|(rang, &d)| Some((rang, cadre.vers_ecran(d)?.distance(point))))
        .filter(|&(_, distance)| distance <= PRISE_D_UN_POINT)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(rang, _)| rang)
}

/// Le tracé de contrôle se glisse : montré, parallèle, et pas en train de pointer le bord opposé (on clique dessus).
fn trace_glissable(simulation: &Simulation) -> bool {
    simulation.affichage().reperes
        && simulation.pointage() != Pointage::BordOppose
        && !simulation.bord_oppose_clique()
}

/// L'objet visible sous `point` : celui qui est choisi, sinon les panneaux du plus proche au plus loin, puis les
/// marques avant les lignes, les derniers posés d'abord.
fn objet_sous(cadre: &Cadre, simulation: &Simulation, point: Pos2) -> Option<usize> {
    let affichage = simulation.affichage();
    let calcul = simulation.calcul()?;
    if !affichage.projet_visible {
        return None;
    }
    let objets = simulation.objets();
    let milieu = calcul.milieu(objets, affichage.u_cm)?;
    let marque = |rang: &usize| matches!(objets[*rang].objet, Objet::Marque(_));
    let rangs = (0..objets.len()).rev();
    let mut panneaux: Vec<(f64, usize)> = objets
        .iter()
        .enumerate()
        .filter_map(|(rang, pose)| match pose.objet {
            Objet::Panneau(p) => Some((distance_du_pied(calcul, &p), rang)),
            _ => None,
        })
        .collect();
    panneaux.sort_by(|a, b| a.0.total_cmp(&b.0));
    let panneau = |rang: &usize| matches!(objets[*rang].objet, Objet::Panneau(_));
    let importees = simulation.dimensions_importees();
    let ordre = simulation
        .choisi()
        .into_iter()
        .chain(panneaux.into_iter().map(|(_, rang)| rang))
        .chain(rangs.clone().filter(marque))
        .chain(rangs.filter(|rang| !marque(rang) && !panneau(rang)));
    ordre.into_iter().find(|&rang| {
        objets[rang].visible
            && forme(
                calcul,
                &objets[rang].objet,
                &milieu,
                affichage.u_cm,
                &importees,
            )
            .is_some_and(|forme| touche(cadre, &forme, point))
    })
}

/// `point` est sur la forme, à la portée de saisie près ; une ligne large à l'écran se saisit sur toute sa largeur.
fn touche(cadre: &Cadre, forme: &Forme, point: Pos2) -> bool {
    let a_l_ecran = |d: Option<Direction>| cadre.vers_ecran(d?);
    match forme {
        Forme::Ligne(stations) => stations.windows(2).any(|paire| {
            let (Some(a), Some(b)) = (a_l_ecran(paire[0][0]), a_l_ecran(paire[1][0])) else {
                return false;
            };
            let demi_largeur = a_l_ecran(paire[0][1]).map_or(0.0, |bord| bord.distance(a));
            projeter_sur_segment(point, a, b).1 <= demi_largeur.max(SAISIE_PX)
        }),
        Forme::Marque(pourtour) => pourtour
            .iter()
            .map(|&d| a_l_ecran(d))
            .collect::<Option<Vec<Pos2>>>()
            .is_some_and(|points| dans_le_polygone(&points, point) || pres_du_bord(&points, point)),
        Forme::Panneau(silhouettes) => silhouettes.iter().any(|silhouette| {
            let points: Option<Vec<Pos2>> =
                silhouette.iter().map(|&d| cadre.vers_ecran(d)).collect();
            points.is_some_and(|p| dans_le_polygone(&p, point) || pres_du_bord(&p, point))
        }),
    }
}

fn cotes(points: &[Pos2]) -> impl Iterator<Item = (Pos2, Pos2)> + '_ {
    points
        .iter()
        .copied()
        .zip(points.iter().copied().cycle().skip(1))
}

/// Règle du nombre impair de côtés traversés.
fn dans_le_polygone(points: &[Pos2], point: Pos2) -> bool {
    cotes(points)
        .filter(|(a, b)| {
            (a.y > point.y) != (b.y > point.y)
                && point.x < a.x + (point.y - a.y) / (b.y - a.y) * (b.x - a.x)
        })
        .count()
        % 2
        == 1
}

fn pres_du_bord(points: &[Pos2], point: Pos2) -> bool {
    cotes(points).any(|(a, b)| projeter_sur_segment(point, a, b).1 <= SAISIE_PX)
}

/// Le tracé de contrôle est à portée de saisie de `point`.
fn sur_le_trace(cadre: &Cadre, calcul: &Calcul, point: Pos2) -> bool {
    let a_l_ecran = |rang: usize| cadre.vers_ecran(calcul.traces.controle[rang].direction?);
    (1..calcul.traces.controle.len()).any(|i| {
        a_l_ecran(i - 1)
            .zip(a_l_ecran(i))
            .is_some_and(|(a, b)| projeter_sur_segment(point, a, b).1 <= SAISIE_PX)
    })
}

#[cfg(test)]
mod tests {
    use eframe::egui::pos2;

    use super::*;

    #[test]
    fn un_point_dedans_un_point_dehors() {
        let carre = [
            pos2(0.0, 0.0),
            pos2(40.0, 0.0),
            pos2(40.0, 40.0),
            pos2(0.0, 40.0),
        ];
        assert!(dans_le_polygone(&carre, pos2(20.0, 20.0)));
        assert!(!dans_le_polygone(&carre, pos2(60.0, 20.0)));
    }
}
