// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Saisie du tracé de contrôle à la souris : on le glisse pour l'écarter du bord de chaussée ou l'en rapprocher.
//! Seulement quand on pointe le bord : pendant le calage, les clics près du tracé désignent des traits.

use coeur::hauteur::Direction;
use eframe::egui::{CursorIcon, Pos2, Ui};

use crate::mesures::dessin_hauteur::{Cadre, SAISIE_PX, projeter_sur_segment};
use crate::simulation::calcul::Calcul;
use crate::simulation::{Pointage, Simulation};

/// Le tracé de contrôle sous la souris.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Prise {
    #[default]
    Aucune,
    /// Le pointeur est dessus.
    Survol,
    /// Le bouton le tient : écart (m) entre le tracé et le pointeur à la saisie, pour qu'il ne saute pas.
    Tenue { ecart: f64 },
}

/// Lit le pointeur : saisit, glisse et lâche le tracé. Vrai si le pointeur lui sert pendant cette image (la visionneuse ne
/// tourne pas et n'ajoute pas de point). `sur_la_photo` : le pointeur est sur la photo, sans rien par-dessus.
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
    if simulation.prise != Prise::Aucune {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }
    // L'image où le bouton est lâché sert encore au geste : elle ne doit pas ajouter de point.
    etait_tenue || simulation.prise != Prise::Aucune
}

fn nouvelle_prise(
    ui: &Ui,
    cadre: &Cadre,
    point: Pos2,
    sur_la_photo: bool,
    simulation: &mut Simulation,
) -> Option<Prise> {
    if simulation.pointage() != Pointage::Bord {
        return None;
    }
    let (appui, tenu, glisse) = ui.input(|i| {
        (
            i.pointer.primary_pressed(),
            i.pointer.primary_down(),
            i.pointer.is_decidedly_dragging(),
        )
    });
    let direction = cadre.depuis_ecran(point);
    if let (Prise::Tenue { ecart }, true) = (simulation.prise, tenu) {
        // Au-dessus de l'horizon, le tracé reste où il est.
        if glisse && let Some(sous_le_pointeur) = decalage_vu(simulation.calcul()?, direction) {
            simulation.regler_le_decalage(sous_le_pointeur + ecart);
            ui.ctx().request_repaint();
        }
        return Some(simulation.prise);
    }
    let calcul = simulation.calcul()?;
    if !sur_la_photo || !sur_le_trace(cadre, calcul, point) {
        return None;
    }
    if !appui {
        return (!tenu).then_some(Prise::Survol);
    }
    let ecart = calcul.traces.decalage - decalage_vu(calcul, direction)?;
    Some(Prise::Tenue { ecart })
}

/// Décalage (m) du point du sol vu dans cette direction.
fn decalage_vu(calcul: &Calcul, direction: Direction) -> Option<f64> {
    let point = calcul.sol.point_de_la_direction(direction)?;
    Some(calcul.reference.as_ref()?.courbe().projeter(point).1)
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
