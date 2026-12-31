// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Remplissage des polygones à l'écran, concavités et trous compris : egui ne sait remplir que les polygones convexes.

use coeur::sig::remplissage::trapezes;
use eframe::egui::{Color32, Mesh, Pos2, Rect};

/// Intérieur d'un polygone donné par ses anneaux à l'écran, dans la hauteur de `zone`.
pub fn maillage_du_polygone(anneaux: &[Vec<[f32; 2]>], zone: Rect, couleur: Color32) -> Mesh {
    let trapezes = trapezes(anneaux, zone.top(), zone.bottom());
    maillage_des_trapezes(&trapezes, couleur, Pos2::from)
}

/// Maillage de trapèzes, dont `placer` donne la place à l'écran de chaque sommet.
pub fn maillage_des_trapezes(
    trapezes: &[[[f32; 2]; 4]],
    couleur: Color32,
    placer: impl Fn([f32; 2]) -> Pos2,
) -> Mesh {
    let mut maillage = Mesh::default();
    maillage.reserve_vertices(4 * trapezes.len());
    maillage.reserve_triangles(2 * trapezes.len());
    for trapeze in trapezes {
        ajouter_trapeze(&mut maillage, trapeze, couleur, &placer);
    }
    maillage
}

/// Comme [`maillage_des_trapezes`], en ignorant les trapèzes dont la boîte en coordonnées locales est hors de `zone`.
pub fn maillage_des_trapezes_dans(
    trapezes: &[[[f32; 2]; 4]],
    zone: Rect,
    couleur: Color32,
    placer: impl Fn([f32; 2]) -> Pos2,
) -> Mesh {
    let mut maillage = Mesh::default();
    for trapeze in trapezes {
        let mut min_x = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for &[x, y] in trapeze {
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
        if max_x < zone.min.x || min_x > zone.max.x || max_y < zone.min.y || min_y > zone.max.y {
            continue;
        }
        ajouter_trapeze(&mut maillage, trapeze, couleur, &placer);
    }
    maillage
}

fn ajouter_trapeze(
    maillage: &mut Mesh,
    trapeze: &[[f32; 2]; 4],
    couleur: Color32,
    placer: &impl Fn([f32; 2]) -> Pos2,
) {
    let premier = maillage.vertices.len() as u32;
    for &sommet in trapeze {
        maillage.colored_vertex(placer(sommet), couleur);
    }
    maillage.add_triangle(premier, premier + 1, premier + 2);
    maillage.add_triangle(premier, premier + 2, premier + 3);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maillage_des_trapezes_dans_ignore_ceux_hors_zone() {
        let dedans = [[10.0, 10.0], [20.0, 10.0], [20.0, 20.0], [10.0, 20.0]];
        let dehors = [
            [200.0, 200.0],
            [220.0, 200.0],
            [220.0, 220.0],
            [200.0, 220.0],
        ];
        let zone = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(100.0, 100.0));
        let maillage =
            maillage_des_trapezes_dans(&[dedans, dehors], zone, Color32::WHITE, Pos2::from);
        assert_eq!(maillage.vertices.len(), 4);
        assert_eq!(maillage.indices.len(), 6);
    }
}
