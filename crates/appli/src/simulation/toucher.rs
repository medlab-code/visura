// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Ce qui est sous le pointeur : la forme d'un objet à l'écran.

use coeur::hauteur::Direction;
use eframe::egui::Pos2;

use crate::mesures::dessin_hauteur::{Cadre, SAISIE_PX, projeter_sur_segment};
use crate::simulation::formes::Forme;

/// `point` est sur la forme, à la portée de saisie près ; une ligne large à l'écran se saisit sur toute sa largeur.
pub fn touche(cadre: &Cadre, forme: &Forme, point: Pos2) -> bool {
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

pub fn pres_du_bord(points: &[Pos2], point: Pos2) -> bool {
    cotes(points).any(|(a, b)| projeter_sur_segment(point, a, b).1 <= SAISIE_PX)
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
