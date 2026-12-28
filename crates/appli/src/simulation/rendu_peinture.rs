// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Marquage peint par la carte graphique (`peinture.wgsl`) par-dessus la photo aux anciennes lignes effacées.
//! Affichage seulement : aucune mesure ne s'appuie dessus.

use bytemuck::{Pod, Zeroable};
use coeur::simulation::peinture::{Peinture, SommetPeint};
use eframe::egui_wgpu::wgpu;

use crate::photo::rendu_photo::{creer_uniforme, entree_uniforme};
use crate::simulation::motifs::{HAUTEUR, LARGEUR, MOTIFS, NIVEAUX, taille};
use crate::simulation::rendu::{Couche, SimulationAPoser, Triangles, creer_pipeline};

/// Contenu de l'uniforme `Aspect` de `peinture.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct UniformePeinture {
    enrobe: [f32; 4],
    reglage: [f32; 4],
}

/// Un sommet : direction, place, opacité, forme, demi-largeur et motif.
const ATTRIBUTS: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![
    0 => Float32x3, 1 => Float32x2, 2 => Float32, 3 => Float32x4, 4 => Float32x2
];
const FLOTTANTS_PAR_SOMMET: usize = 12;

fn a_plat(s: &SommetPeint) -> [f32; FLOTTANTS_PAR_SOMMET] {
    let [x, y, z] = s.direction;
    let [a, b, c, d] = s.forme;
    [
        x,
        y,
        z,
        s.s,
        s.e,
        s.opacite,
        a,
        b,
        c,
        d,
        s.demi_largeur,
        s.motif,
    ]
}

/// Pipeline de `peinture.wgsl`, motifs, et maillage en cours.
pub struct RenduPeinture {
    pipeline: wgpu::RenderPipeline,
    uniforme: wgpu::Buffer,
    groupe: wgpu::BindGroup,
    triangles: Triangles<Peinture>,
}

impl RenduPeinture {
    /// `dispositions` : groupes 0 à 2.
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        [panorama, photo, couche_lue]: [&wgpu::BindGroupLayout; 3],
        format: wgpu::TextureFormat,
    ) -> Self {
        let disposition = creer_disposition(device);
        let uniforme = creer_uniforme(device, size_of::<UniformePeinture>());
        let groupe = creer_groupe(device, queue, &disposition, &uniforme);
        let couche = Couche {
            nom: "peinture",
            shader: include_str!("peinture.wgsl"),
            sommet: "vs_peinture",
            fragment: "fs_peinture",
            attributs: &ATTRIBUTS,
            flottants: FLOTTANTS_PAR_SOMMET,
            dispositions: &[panorama, photo, couche_lue, &disposition],
            format,
        };
        Self {
            pipeline: creer_pipeline(device, &couche),
            uniforme,
            groupe,
            triangles: Triangles::default(),
        }
    }

    /// Écrit l'uniforme, et le maillage s'il a changé.
    pub fn ecrire(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, pose: &SimulationAPoser) {
        let [r, v, b] = pose.enrobe;
        let uniforme = UniformePeinture {
            enrobe: [r, v, b, 1.0],
            reglage: [pose.usure, pose.eclaircissement, 0.0, 0.0],
        };
        queue.write_buffer(&self.uniforme, 0, bytemuck::bytes_of(&uniforme));
        self.triangles
            .ecrire(device, queue, pose.peinture.as_ref(), |p| {
                (p.sommets.iter().map(a_plat).collect(), &p.indices)
            });
    }

    pub fn vide(&self) -> bool {
        self.triangles.vides()
    }

    /// Peint ; les groupes 0 à 2 sont déjà liés à la passe.
    pub fn dessiner(&self, passe: &mut wgpu::RenderPass<'_>) {
        passe.set_pipeline(&self.pipeline);
        passe.set_bind_group(3, &self.groupe, &[]);
        self.triangles.dessiner(passe);
    }
}

fn creer_disposition(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let entree = |binding, ty| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty,
        count: None,
    };
    let texture = wgpu::BindingType::Texture {
        sample_type: wgpu::TextureSampleType::Float { filterable: true },
        view_dimension: wgpu::TextureViewDimension::D2Array,
        multisampled: false,
    };
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("peinture"),
        entries: &[
            entree_uniforme(0, wgpu::ShaderStages::FRAGMENT),
            entree(1, texture),
            entree(
                2,
                wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            ),
        ],
    })
}

/// La texture des motifs : une couche par motif, avec tous ses niveaux.
fn creer_motifs(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("motifs"),
        size: wgpu::Extent3d {
            width: LARGEUR,
            height: HAUTEUR,
            depth_or_array_layers: MOTIFS.len() as u32,
        },
        mip_level_count: NIVEAUX,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (couche, motif) in MOTIFS.iter().enumerate() {
        for (niveau, texels) in motif.niveaux.iter().enumerate() {
            let (largeur, hauteur) = taille(niveau as u32);
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: niveau as u32,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: couche as u32,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                texels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(largeur),
                    rows_per_image: Some(hauteur),
                },
                wgpu::Extent3d {
                    width: largeur,
                    height: hauteur,
                    depth_or_array_layers: 1,
                },
            );
        }
    }
    texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..wgpu::TextureViewDescriptor::default()
    })
}

fn creer_groupe(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    disposition: &wgpu::BindGroupLayout,
    uniforme: &wgpu::Buffer,
) -> wgpu::BindGroup {
    let motifs = creer_motifs(device, queue);
    let echantillonneur = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("motifs"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        ..wgpu::SamplerDescriptor::default()
    });
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("peinture"),
        layout: disposition,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniforme.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&motifs),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(&echantillonneur),
            },
        ],
    })
}
