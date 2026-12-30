// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Masques tracés à la main (`masques.wgsl`) : la photo d'origine repasse devant la simulation.

use std::sync::Arc;

use coeur::simulation::masque::{Masquage, SommetMasque};
use eframe::egui_wgpu::wgpu;

use crate::simulation::rendu::{Couche, Triangles, creer_pipeline};

/// Un sommet : direction et opacité.
const ATTRIBUTS: [wgpu::VertexAttribute; 2] =
    wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32];
const FLOTTANTS_PAR_SOMMET: usize = 4;

fn a_plat(s: &SommetMasque) -> [f32; FLOTTANTS_PAR_SOMMET] {
    let [x, y, z] = s.direction;
    [x, y, z, s.opacite]
}

pub struct RenduMasques {
    pipeline: wgpu::RenderPipeline,
    triangles: Triangles<Masquage>,
}

impl RenduMasques {
    /// `dispositions` : groupes 0 à 2.
    pub fn new(
        device: &wgpu::Device,
        dispositions: [&wgpu::BindGroupLayout; 3],
        format: wgpu::TextureFormat,
    ) -> Self {
        let couche = Couche {
            nom: "masques",
            shader: include_str!("masques.wgsl"),
            sommet: "vs_masque",
            fragment: "fs_masque",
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
        masquage: Option<&Arc<Masquage>>,
    ) {
        self.triangles.ecrire(device, queue, masquage, |m| {
            (m.sommets.iter().map(a_plat).collect(), &m.indices)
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
