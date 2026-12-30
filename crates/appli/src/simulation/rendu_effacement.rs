// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Effacements peints par la carte graphique (`effacement.wgsl`) : l'enrobé voisin recouvre l'ancienne ligne.

use std::sync::Arc;

use coeur::simulation::effacement::{Gomme, SommetEfface};
use eframe::egui_wgpu::wgpu;

use crate::simulation::rendu::{Couche, Triangles, creer_pipeline};

/// Un sommet : direction, source, place en travers, demi-largeur, correction et opacité.
const ATTRIBUTS: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![
    0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Float32x3, 4 => Float32
];
const FLOTTANTS_PAR_SOMMET: usize = 12;

fn a_plat(s: &SommetEfface) -> [f32; FLOTTANTS_PAR_SOMMET] {
    let [x, y, z] = s.direction;
    let [a, b, c] = s.source;
    let [r, v, bleu] = s.correction;
    [x, y, z, a, b, c, s.e, s.demi_largeur, r, v, bleu, s.opacite]
}

pub struct RenduEffacement {
    pipeline: wgpu::RenderPipeline,
    triangles: Triangles<Gomme>,
}

impl RenduEffacement {
    /// `dispositions` : groupes 0 à 2.
    pub fn new(
        device: &wgpu::Device,
        dispositions: [&wgpu::BindGroupLayout; 3],
        format: wgpu::TextureFormat,
    ) -> Self {
        Self::avec(device, dispositions, format, "fs_effacement")
    }

    /// Les mêmes triangles, peints seulement sous le véhicule masqué.
    pub fn sous_le_vehicule(
        device: &wgpu::Device,
        dispositions: [&wgpu::BindGroupLayout; 3],
        format: wgpu::TextureFormat,
    ) -> Self {
        Self::avec(device, dispositions, format, "fs_effacement_sous")
    }

    fn avec(
        device: &wgpu::Device,
        dispositions: [&wgpu::BindGroupLayout; 3],
        format: wgpu::TextureFormat,
        fragment: &'static str,
    ) -> Self {
        let couche = Couche {
            nom: "effacement",
            shader: include_str!("effacement.wgsl"),
            sommet: "vs_effacement",
            fragment,
            attributs: &ATTRIBUTS,
            flottants: FLOTTANTS_PAR_SOMMET,
            dispositions: &dispositions,
            format,
        };
        Self {
            pipeline: creer_pipeline(device, &couche),
            triangles: Triangles::default(),
        }
    }

    pub fn ecrire(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        gomme: Option<&Arc<Gomme>>,
    ) {
        self.triangles.ecrire(device, queue, gomme, |g| {
            (g.sommets.iter().map(a_plat).collect(), &g.indices)
        });
    }

    pub fn vide(&self) -> bool {
        self.triangles.vides()
    }

    pub fn dessiner(&self, passe: &mut wgpu::RenderPass<'_>) {
        passe.set_pipeline(&self.pipeline);
        self.triangles.dessiner(passe);
    }
}
