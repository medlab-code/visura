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
        let premier = maillage.vertices.len() as u32;
        for &sommet in trapeze {
            maillage.colored_vertex(placer(sommet), couleur);
        }
        maillage.add_triangle(premier, premier + 1, premier + 2);
        maillage.add_triangle(premier, premier + 2, premier + 3);
    }
    maillage
}
