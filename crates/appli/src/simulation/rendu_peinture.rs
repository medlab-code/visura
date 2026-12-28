// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Marquage peint par la carte graphique (`peinture.wgsl`) par-dessus la photo déjà dessinée.
//! Affichage seulement : aucune mesure ne s'appuie dessus.
//!
//! Limites de la voie GL (`downlevel_webgl2_defaults`) respectées, comme pour la photo.

use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use coeur::simulation::peinture::{Peinture, SommetPeint};
use eframe::egui_wgpu::wgpu;

use crate::photo::rendu_photo::{creer_uniforme, entree_uniforme};
use crate::simulation::motifs::{HAUTEUR, LARGEUR, MOTIFS, NIVEAUX, taille};

/// Le marquage d'une photo et son aspect ; deux peintures égales donnent la même image.
pub struct PeintureAPoser {
    pub maillage: Arc<Peinture>,
    /// Couleur de l'enrobé au soleil (0 à 1).
    pub enrobe: [f32; 3],
    pub usure: f32,
    pub eclaircissement: f32,
}

impl PartialEq for PeintureAPoser {
    /// Le maillage ne se compare pas sommet par sommet : il est gardé tant que rien ne le change.
    fn eq(&self, autre: &Self) -> bool {
        Arc::ptr_eq(&self.maillage, &autre.maillage)
            && self.enrobe == autre.enrobe
            && self.usure == autre.usure
            && self.eclaircissement == autre.eclaircissement
    }
}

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

/// Tampon gardé d'une image à l'autre, recréé plus grand quand il le faut.
struct Tampon {
    usage: wgpu::BufferUsages,
    tampon: Option<wgpu::Buffer>,
}

impl Tampon {
    fn nouveau(usage: wgpu::BufferUsages) -> Self {
        Self {
            usage: usage | wgpu::BufferUsages::COPY_DST,
            tampon: None,
        }
    }

    fn ecrire(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, octets: &[u8]) {
        let besoin = octets.len() as u64;
        if self.tampon.as_ref().is_none_or(|t| t.size() < besoin) {
            self.tampon = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("peinture"),
                size: besoin.next_power_of_two(),
                usage: self.usage,
                mapped_at_creation: false,
            }));
        }
        if let Some(tampon) = &self.tampon {
            queue.write_buffer(tampon, 0, octets);
        }
    }
}

/// Pipeline de `peinture.wgsl`, motifs, et maillage en cours.
pub struct RenduPeinture {
    pipeline: wgpu::RenderPipeline,
    uniforme: wgpu::Buffer,
    groupe: wgpu::BindGroup,
    sommets: Tampon,
    indices: Tampon,
    nombre: u32,
    /// Maillage que portent `sommets` et `indices`.
    maillage: Option<Arc<Peinture>>,
}

impl RenduPeinture {
    /// `disposition_panorama` et `disposition_photo` : groupes 0 et 1 de `photo.wgsl` ; `format` : celui de sa cible.
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        disposition_panorama: &wgpu::BindGroupLayout,
        disposition_photo: &wgpu::BindGroupLayout,
        format: wgpu::TextureFormat,
    ) -> Self {
        let disposition = creer_disposition(device);
        let uniforme = creer_uniforme(device, size_of::<UniformePeinture>());
        let groupe = creer_groupe(device, queue, &disposition, &uniforme);
        let dispositions = [disposition_panorama, disposition_photo, &disposition];
        Self {
            pipeline: creer_pipeline(device, dispositions, format),
            uniforme,
            groupe,
            sommets: Tampon::nouveau(wgpu::BufferUsages::VERTEX),
            indices: Tampon::nouveau(wgpu::BufferUsages::INDEX),
            nombre: 0,
            maillage: None,
        }
    }

    /// Écrit l'uniforme, et le maillage s'il a changé, à faire avant de dessiner.
    pub fn ecrire(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, pose: &PeintureAPoser) {
        let [r, v, b] = pose.enrobe;
        let uniforme = UniformePeinture {
            enrobe: [r, v, b, 1.0],
            reglage: [pose.usure, pose.eclaircissement, 0.0, 0.0],
        };
        queue.write_buffer(&self.uniforme, 0, bytemuck::bytes_of(&uniforme));
        let a_jour = self
            .maillage
            .as_ref()
            .is_some_and(|m| Arc::ptr_eq(m, &pose.maillage));
        if a_jour {
            return;
        }
        let sommets: Vec<_> = pose.maillage.sommets.iter().map(a_plat).collect();
        self.sommets
            .ecrire(device, queue, bytemuck::cast_slice(&sommets));
        self.indices
            .ecrire(device, queue, bytemuck::cast_slice(&pose.maillage.indices));
        self.nombre = pose.maillage.indices.len() as u32;
        self.maillage = Some(Arc::clone(&pose.maillage));
    }

    /// Peint par-dessus la photo ; les groupes 0 et 1 de `photo.wgsl` sont déjà liés à la passe.
    pub fn dessiner(&self, passe: &mut wgpu::RenderPass<'_>) {
        let (Some(sommets), Some(indices)) = (&self.sommets.tampon, &self.indices.tampon) else {
            return;
        };
        if self.nombre == 0 {
            return;
        }
        passe.set_pipeline(&self.pipeline);
        passe.set_bind_group(2, &self.groupe, &[]);
        passe.set_vertex_buffer(0, sommets.slice(..));
        passe.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
        passe.draw_indexed(0..self.nombre, 0, 0..1);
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

/// La peinture recouvre la photo selon son opacité ; la photo, elle, reste opaque.
const FONDU: wgpu::BlendState = wgpu::BlendState {
    color: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::SrcAlpha,
        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
        operation: wgpu::BlendOperation::Add,
    },
    alpha: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::Zero,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    },
};

fn creer_pipeline(
    device: &wgpu::Device,
    dispositions: [&wgpu::BindGroupLayout; 3],
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("peinture"),
        source: wgpu::ShaderSource::Wgsl(
            concat!(
                include_str!("../photo/panorama.wgsl"),
                include_str!("../photo/photo.wgsl"),
                include_str!("peinture.wgsl")
            )
            .into(),
        ),
    });
    let agencement = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("peinture"),
        bind_group_layouts: &dispositions.map(Some),
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("peinture"),
        layout: Some(&agencement),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_peinture"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: (FLOTTANTS_PAR_SOMMET * size_of::<f32>()) as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &ATTRIBUTS,
            })],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs_peinture"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(FONDU),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}
