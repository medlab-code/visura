// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Photo de la visionneuse gardée dans une texture : egui redessine toute la fenêtre à chaque mouvement de souris,
//! mais la projection (`photo.wgsl`) n'est refaite que si ses pixels changent ; sinon la texture est recopiée.

use eframe::egui_wgpu::wgpu;

use crate::photo::rendu_photo::Uniforme;
use crate::photo::table_couches::ENTREES_MAX;

/// Ce qui décide des pixels de la photo, hors les textures du panorama (voir [`PhotoGardee::perimer`]) et la taille
/// de la texture gardée.
#[derive(Clone, Copy, PartialEq)]
pub struct Cle {
    pub uniforme: Uniforme,
    pub table: [i32; ENTREES_MAX],
    /// Version du masque du véhicule dessiné par-dessus la photo ; `None` : véhicule visible.
    pub masque: Option<u64>,
    /// Version de la simulation dessinée sur la photo ; `None` : photo d'origine.
    pub simulation: Option<u64>,
    /// La simulation est coupée au contour du véhicule, qui est à l'écran.
    pub coupe: bool,
}

pub struct PhotoGardee {
    format: wgpu::TextureFormat,
    pipeline: wgpu::RenderPipeline,
    disposition: wgpu::BindGroupLayout,
    echantillonneur: wgpu::Sampler,
    image: Option<ImageGardee>,
}

struct ImageGardee {
    taille: [u32; 2],
    vue: wgpu::TextureView,
    /// Groupe de liaison de `copie.wgsl`.
    groupe: wgpu::BindGroup,
    /// Clé du dessin que porte la texture ; `None` s'il est à refaire.
    cle: Option<Cle>,
}

impl PhotoGardee {
    /// `format` : celui de l'écran, et de la texture gardée.
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let disposition = creer_disposition(device);
        Self {
            format,
            pipeline: creer_pipeline(device, &disposition, format),
            disposition,
            // « Nearest » par défaut : la copie ne mélange aucun texel.
            echantillonneur: device.create_sampler(&wgpu::SamplerDescriptor::default()),
            image: None,
        }
    }

    /// Les textures du panorama ont changé : le dessin gardé est à refaire.
    pub fn perimer(&mut self) {
        if let Some(image) = &mut self.image {
            image.cle = None;
        }
    }

    /// La texture où redessiner la photo, ou `None` si elle porte déjà ce dessin. Elle est recréée si `taille`
    /// change ; l'appelant doit ensuite la remplir.
    pub fn a_redessiner(
        &mut self,
        device: &wgpu::Device,
        taille: [u32; 2],
        cle: Cle,
    ) -> Option<wgpu::TextureView> {
        if self
            .image
            .as_ref()
            .is_none_or(|image| image.taille != taille)
        {
            self.image = Some(self.creer_image(device, taille));
        }
        let image = self.image.as_mut()?;
        if image.cle == Some(cle) {
            return None;
        }
        image.cle = Some(cle);
        Some(image.vue.clone())
    }

    /// Recopie la photo gardée sur toute la zone du rendu en cours.
    pub fn recopier(&self, passe: &mut wgpu::RenderPass<'_>) {
        if let Some(image) = &self.image {
            passe.set_pipeline(&self.pipeline);
            passe.set_bind_group(0, &image.groupe, &[]);
            passe.draw(0..3, 0..1);
        }
    }

    fn creer_image(&self, device: &wgpu::Device, [largeur, hauteur]: [u32; 2]) -> ImageGardee {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("photo gardée"),
            size: wgpu::Extent3d {
                width: largeur,
                height: hauteur,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.format,
            // Les copies : la simulation y pose la photo, puis la relit (`simulation::rendu`).
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let vue = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let groupe = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("copie"),
            layout: &self.disposition,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&vue),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.echantillonneur),
                },
            ],
        });
        ImageGardee {
            taille: [largeur, hauteur],
            vue,
            groupe,
            cle: None,
        }
    }
}

/// Disposition du groupe 0 de `copie.wgsl` : la texture gardée et son échantillonneur.
fn creer_disposition(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("copie"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    multisampled: false,
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    })
}

fn creer_pipeline(
    device: &wgpu::Device,
    disposition: &wgpu::BindGroupLayout,
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let module = device.create_shader_module(wgpu::include_wgsl!("copie.wgsl"));
    let agencement = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("copie"),
        bind_group_layouts: &[Some(disposition)],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("copie"),
        layout: Some(&agencement),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}
