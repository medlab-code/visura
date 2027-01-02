// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Panneaux dessinés par la carte graphique (`panneaux.wgsl`) par-dessus la photo peinte : les ombres, puis les
//! éléments du plus loin au plus proche. Affichage seulement : aucune mesure ne s'appuie dessus.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Weak};

use bytemuck::{Pod, Zeroable};
use coeur::simulation::objets::Dessin;
use coeur::simulation::panneau::{ScenePanneaux, SommetPanneau};
use eframe::egui_wgpu::wgpu;
use resvg::tiny_skia::Pixmap;

use crate::photo::rendu_photo::{creer_uniforme, entree_uniforme};
use crate::simulation::rendu::{Couche, SimulationAPoser, Triangles, creer_pipeline};
use crate::simulation::textures_panneaux::{
    Texels, avec_les_niveaux, du_modele, texture_galvanisee,
};

/// Contenu de l'uniforme `Aspect` de `panneaux.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct UniformePanneaux {
    reglage: [f32; 4],
}

/// Un sommet : direction, uv, nature, lumière, repère du mât et bornes du mât.
const ATTRIBUTS: [wgpu::VertexAttribute; 6] = wgpu::vertex_attr_array![
    0 => Float32x3, 1 => Float32x2, 2 => Float32, 3 => Float32, 4 => Float32x3, 5 => Float32x2
];
const FLOTTANTS_PAR_SOMMET: usize = 12;

fn a_plat(s: &SommetPanneau) -> [f32; FLOTTANTS_PAR_SOMMET] {
    let [x, y, z] = s.direction;
    let [u, v] = s.uv;
    let [sx, sz, biais] = s.repere_mat;
    let [bas, haut] = s.bornes_mat;
    [x, y, z, u, v, s.nature, s.lumiere, sx, sz, biais, bas, haut]
}

/// Texture à la carte graphique : son groupe de liaison et, pour un dessin importé, l'image dont elle vient, pour voir
/// qu'un rang en a changé.
struct EntreeGroupe {
    groupe: wgpu::BindGroup,
    image: Option<Weak<Pixmap>>,
}

/// Vrai si `gardee` désigne `image`. La référence faible empêche une autre image de prendre l'adresse de celle-ci.
fn meme_image(gardee: &Weak<Pixmap>, image: &Arc<Pixmap>) -> bool {
    std::ptr::eq(gardee.as_ptr(), Arc::as_ptr(image))
}

/// Nombre maximal de textures de modèles du catalogue conservées hors scène courante.
const MODELES_HORS_SCENE_MAX: usize = 16;

/// Pipeline de `panneaux.wgsl`, une texture par dessin (créée au premier emploi puis gardée) et maillage en cours.
pub struct RenduPanneaux {
    pipeline: wgpu::RenderPipeline,
    disposition: wgpu::BindGroupLayout,
    echantillonneur: wgpu::Sampler,
    uniforme: wgpu::Buffer,
    galvanise: wgpu::BindGroup,
    groupes: HashMap<Dessin, EntreeGroupe>,
    triangles: Triangles<ScenePanneaux>,
    scene: Option<Arc<ScenePanneaux>>,
}

impl RenduPanneaux {
    /// `dispositions` : groupes 0 à 2.
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        [panorama, photo, couche_lue]: [&wgpu::BindGroupLayout; 3],
        format: wgpu::TextureFormat,
    ) -> Self {
        let disposition = creer_disposition(device);
        let couche = Couche {
            nom: "panneaux",
            shader: include_str!("panneaux.wgsl"),
            sommet: "vs_panneau",
            fragment: "fs_panneau",
            attributs: &ATTRIBUTS,
            flottants: FLOTTANTS_PAR_SOMMET,
            dispositions: &[panorama, photo, couche_lue, &disposition],
            format,
        };
        let pipeline = creer_pipeline(device, &couche);
        let echantillonneur = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("dessins"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 8,
            ..wgpu::SamplerDescriptor::default()
        });
        let uniforme = creer_uniforme(device, size_of::<UniformePanneaux>());
        let echantillonneur_mat = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("galvanise"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..wgpu::SamplerDescriptor::default()
        });
        let vue = creer_texture(device, queue, &texture_galvanisee());
        let galvanise = creer_groupe(device, &disposition, &uniforme, &vue, &echantillonneur_mat);
        Self {
            pipeline,
            disposition,
            echantillonneur,
            uniforme,
            galvanise,
            groupes: HashMap::new(),
            triangles: Triangles::default(),
            scene: None,
        }
    }

    /// Écrit l'uniforme, le maillage s'il a changé, et les textures qui manquent.
    pub fn ecrire(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, pose: &SimulationAPoser) {
        let uniforme = UniformePanneaux {
            reglage: [
                pose.force_des_ombres,
                pose.luminosite_des_panneaux,
                0.0,
                0.0,
            ],
        };
        queue.write_buffer(&self.uniforme, 0, bytemuck::bytes_of(&uniforme));
        self.scene = pose.panneaux.clone();
        self.triangles
            .ecrire(device, queue, pose.panneaux.as_ref(), |s| {
                (s.sommets.iter().map(a_plat).collect(), &s.indices)
            });
        let Some(scene) = &self.scene else {
            return;
        };
        let utilises: HashSet<Dessin> = scene.elements.iter().filter_map(|e| e.dessin).collect();
        self.groupes.retain(|dessin, entree| match dessin {
            Dessin::Importe(rang) => pose.importes.get(*rang as usize).is_some_and(|importe| {
                let gardee = entree.image.as_ref();
                !importe.sans_image() && gardee.is_some_and(|g| meme_image(g, &importe.image))
            }),
            Dessin::Modele(_) => true,
        });
        let modeles_caches = self
            .groupes
            .keys()
            .filter(|d| matches!(d, Dessin::Modele(_)) && !utilises.contains(d))
            .count();
        if modeles_caches > MODELES_HORS_SCENE_MAX {
            self.groupes.retain(|dessin, _| {
                !matches!(dessin, Dessin::Modele(_)) || utilises.contains(dessin)
            });
        }
        for dessin in utilises {
            if self.groupes.contains_key(&dessin) {
                continue;
            }
            let image = match dessin {
                Dessin::Modele(modele) => du_modele(modele).map(|image| {
                    let (largeur, hauteur) = modele.fiche().taille;
                    (Arc::new(image), hauteur / largeur, None)
                }),
                Dessin::Importe(rang) => pose
                    .importes
                    .get(rang as usize)
                    .filter(|importe| !importe.sans_image())
                    .map(|importe| {
                        (
                            Arc::clone(&importe.image),
                            importe.proportion,
                            Some(Arc::downgrade(&importe.image)),
                        )
                    }),
            };
            let Some((image, proportion, identite)) = image else {
                continue;
            };
            let vue = creer_texture(device, queue, &avec_les_niveaux(&image, proportion));
            let groupe = creer_groupe(
                device,
                &self.disposition,
                &self.uniforme,
                &vue,
                &self.echantillonneur,
            );
            self.groupes.insert(
                dessin,
                EntreeGroupe {
                    groupe,
                    image: identite,
                },
            );
        }
    }

    pub fn vide(&self) -> bool {
        self.triangles.vides()
    }

    /// Dessine ; les groupes 0 à 2 sont déjà liés à la passe.
    pub fn dessiner(&self, passe: &mut wgpu::RenderPass<'_>) {
        let Some(scene) = &self.scene else {
            return;
        };
        passe.set_pipeline(&self.pipeline);
        for element in scene.ombres.iter().chain(&scene.elements) {
            let groupe = match element.dessin {
                Some(dessin) => self.groupes.get(&dessin).map(|e| &e.groupe),
                None => Some(&self.galvanise),
            };
            if let Some(groupe) = groupe {
                passe.set_bind_group(3, groupe, &[]);
                self.triangles
                    .dessiner_plage(passe, element.indices.clone());
            }
        }
    }
}

/// Texture avec tous ses niveaux.
fn creer_texture(device: &wgpu::Device, queue: &wgpu::Queue, texels: &Texels) -> wgpu::TextureView {
    let taille = |niveau: usize| {
        let [width, height] = texels.taille.map(|cote| (cote >> niveau).max(1));
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        }
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("dessin"),
        size: taille(0),
        mip_level_count: texels.niveaux.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (niveau, donnees) in texels.niveaux.iter().enumerate() {
        let etendue = taille(niveau);
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: niveau as u32,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            donnees,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * etendue.width),
                rows_per_image: Some(etendue.height),
            },
            etendue,
        );
    }
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

fn creer_disposition(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let entree = |binding, ty| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty,
        count: None,
    };
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("panneaux"),
        entries: &[
            entree_uniforme(0, wgpu::ShaderStages::FRAGMENT),
            entree(
                1,
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
            ),
            entree(
                2,
                wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            ),
        ],
    })
}

fn creer_groupe(
    device: &wgpu::Device,
    disposition: &wgpu::BindGroupLayout,
    uniforme: &wgpu::Buffer,
    vue: &wgpu::TextureView,
    echantillonneur: &wgpu::Sampler,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("panneaux"),
        layout: disposition,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniforme.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(vue),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(echantillonneur),
            },
        ],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn une_image_neuve_n_est_jamais_prise_pour_une_image_liberee() {
        let image = || Arc::new(Pixmap::new(4, 4).expect("image"));
        let ancienne = image();
        let gardee = Arc::downgrade(&ancienne);
        assert!(meme_image(&gardee, &Arc::clone(&ancienne)));
        drop(ancienne);
        assert!(!meme_image(&gardee, &image()));
    }
}
