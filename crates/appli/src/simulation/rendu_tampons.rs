// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Tampons peints par la carte graphique (`tampon.wgsl`) : la photo prise à côté recouvre l'objet ôté.

use std::sync::Arc;

use coeur::simulation::tampon::{SommetTampon, Tamponnage};
use eframe::egui_wgpu::wgpu;

use crate::simulation::rendu::{Couche, Triangles, creer_pipeline};

/// Un sommet : direction, source, correction et opacité.
const ATTRIBUTS: [wgpu::VertexAttribute; 4] = wgpu::vertex_attr_array![
    0 => Float32x3, 1 => Float32x3, 2 => Float32x3, 3 => Float32
];
const FLOTTANTS_PAR_SOMMET: usize = 10;

fn a_plat(s: &SommetTampon) -> [f32; FLOTTANTS_PAR_SOMMET] {
    let [x, y, z] = s.direction;
    let [a, b, c] = s.source;
    let [r, v, bleu] = s.correction;
    [x, y, z, a, b, c, r, v, bleu, s.opacite]
}

pub struct RenduTampons {
    pipeline: wgpu::RenderPipeline,
    triangles: Triangles<Tamponnage>,
}

impl RenduTampons {
    /// `dispositions` : groupes 0 à 2.
    pub fn new(
        device: &wgpu::Device,
        dispositions: [&wgpu::BindGroupLayout; 3],
        format: wgpu::TextureFormat,
    ) -> Self {
        let couche = Couche {
            nom: "tampon",
            shader: include_str!("tampon.wgsl"),
            sommet: "vs_tampon",
            fragment: "fs_tampon",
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
        tamponnage: Option<&Arc<Tamponnage>>,
    ) {
        self.triangles.ecrire(device, queue, tamponnage, |t| {
            (t.sommets.iter().map(a_plat).collect(), &t.indices)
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
