// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Pièces rebouchées peintes par la carte graphique (`pieces.wgsl`) : chacune a sa texture, avec ses réductions pour
//! les vues larges, et un maillage en directions de la partie du panorama qu'elle couvre.

use std::sync::Arc;

use coeur::simulation::rebouchage::{Niveau, Piece};
use coeur::simulation::trous::direction_de_la_place;
use eframe::egui_wgpu::wgpu;

use crate::photo::rendu_photo::{creer_uniforme, entree_uniforme};
use crate::simulation::rendu::{Couche, Triangles, creer_pipeline};

/// Côté (pixels de la pièce) des mailles : assez fines pour que leurs côtés droits suivent le panorama.
const MAILLE: usize = 32;

const ATTRIBUTS: [wgpu::VertexAttribute; 1] = wgpu::vertex_attr_array![0 => Float32x3];

struct Posee {
    piece: Arc<Piece>,
    groupe: wgpu::BindGroup,
    triangles: Triangles<Maillage>,
}

#[derive(Default)]
struct Maillage {
    sommets: Vec<[f32; 3]>,
    indices: Vec<u32>,
}

/// Vrai si la maille de la colonne `i` et de la ligne `j` a des pixels à poser.
fn occupee(niveau: &Niveau, (i, j): (usize, usize)) -> bool {
    let lignes = j * MAILLE..((j + 1) * MAILLE).min(niveau.hauteur);
    lignes.into_iter().any(|y| {
        (i * MAILLE..((i + 1) * MAILLE).min(niveau.largeur))
            .any(|x| niveau.rgba[4 * (y * niveau.largeur + x) + 3] > 0)
    })
}

fn mailler(piece: &Piece) -> Maillage {
    let mut maillage = Maillage::default();
    let Some(niveau) = piece.niveaux.first() else {
        return maillage;
    };
    let fenetre = piece.fenetre;
    let [colonnes, lignes] = fenetre.image.map(|n| n as f64);
    let mut sommet = |x: usize, y: usize| {
        let place = [
            (fenetre.gauche as f64 + x as f64) / colonnes,
            (fenetre.haut + y) as f64 / lignes,
        ];
        let direction = direction_de_la_place(place).map(|v| v as f32);
        maillage.sommets.push(direction);
        maillage.sommets.len() as u32 - 1
    };
    let mut indices = Vec::new();
    for j in 0..niveau.hauteur.div_ceil(MAILLE) {
        for i in 0..niveau.largeur.div_ceil(MAILLE) {
            if !occupee(niveau, (i, j)) {
                continue;
            }
            let x = [i * MAILLE, ((i + 1) * MAILLE).min(niveau.largeur)];
            let y = [j * MAILLE, ((j + 1) * MAILLE).min(niveau.hauteur)];
            let [a, b] = x.map(|x| sommet(x, y[0]));
            let [c, d] = x.map(|x| sommet(x, y[1]));
            indices.extend([a, b, c, b, d, c]);
        }
    }
    maillage.indices = indices;
    maillage
}

pub struct RenduPieces {
    pipeline: wgpu::RenderPipeline,
    disposition: wgpu::BindGroupLayout,
    echantillonneur: wgpu::Sampler,
    posees: Vec<Posee>,
}

impl RenduPieces {
    /// `dispositions` : groupes 0 à 2.
    pub fn new(
        device: &wgpu::Device,
        dispositions: [&wgpu::BindGroupLayout; 3],
        format: wgpu::TextureFormat,
    ) -> Self {
        let disposition = creer_disposition(device);
        let [panorama, photo, copie] = dispositions;
        let couche = Couche {
            nom: "pièces",
            shader: include_str!("pieces.wgsl"),
            sommet: "vs_piece",
            fragment: "fs_piece",
            attributs: &ATTRIBUTS,
            flottants: 3,
            dispositions: &[panorama, photo, copie, &disposition],
            format,
        };
        Self {
            pipeline: creer_pipeline(device, &couche),
            echantillonneur: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("pièce"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                ..wgpu::SamplerDescriptor::default()
            }),
            disposition,
            posees: Vec::new(),
        }
    }

    /// Envoie à la carte les pièces qui n'y sont pas, et lui rend celles qui ne servent plus.
    pub fn ecrire(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, pieces: &[Arc<Piece>]) {
        let mut anciennes = std::mem::take(&mut self.posees);
        self.posees = pieces
            .iter()
            .filter_map(|piece| {
                let rang = anciennes.iter().position(|p| Arc::ptr_eq(&p.piece, piece));
                match rang {
                    Some(rang) => Some(anciennes.swap_remove(rang)),
                    None => self.poser(device, queue, piece),
                }
            })
            .collect();
    }

    /// Rend la mémoire de toutes les pièces.
    pub fn liberer(&mut self) {
        self.posees.clear();
    }

    fn poser(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        piece: &Arc<Piece>,
    ) -> Option<Posee> {
        // Une pièce plus grande que ce que la carte accepte se montre réduite
        let limite = device.limits().max_texture_dimension_2d as usize;
        let premier = piece
            .niveaux
            .iter()
            .position(|n| n.largeur.max(n.hauteur) <= limite)?;
        let niveaux = &piece.niveaux[premier..];
        let taille = |n: &Niveau| wgpu::Extent3d {
            width: n.largeur as u32,
            height: n.hauteur as u32,
            depth_or_array_layers: 1,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("pièce"),
            size: taille(&niveaux[0]),
            mip_level_count: niveaux.len() as u32,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        for (rang, niveau) in niveaux.iter().enumerate() {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    mip_level: rang as u32,
                    ..texture.as_image_copy()
                },
                &niveau.rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * niveau.largeur as u32),
                    rows_per_image: None,
                },
                taille(niveau),
            );
        }
        let fenetre = piece.fenetre;
        let [colonnes, lignes] = fenetre.image.map(|n| n as f64);
        let cadre = [
            fenetre.gauche as f64 / colonnes,
            fenetre.haut as f64 / lignes,
            fenetre.largeur as f64 / colonnes,
            fenetre.hauteur as f64 / lignes,
        ]
        .map(|v| v as f32);
        let uniforme = creer_uniforme(device, size_of_val(&cadre));
        queue.write_buffer(&uniforme, 0, bytemuck::cast_slice(&cadre));
        let vue = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let groupe = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("pièce"),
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
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: uniforme.as_entire_binding(),
                },
            ],
        });
        let mut triangles = Triangles::default();
        let maillage = Arc::new(mailler(piece));
        triangles.ecrire(device, queue, Some(&maillage), |m| {
            (m.sommets.clone(), &m.indices)
        });
        Some(Posee {
            piece: Arc::clone(piece),
            groupe,
            triangles,
        })
    }

    pub fn vide(&self) -> bool {
        self.posees.is_empty()
    }

    pub fn dessiner(&self, passe: &mut wgpu::RenderPass<'_>) {
        passe.set_pipeline(&self.pipeline);
        for posee in &self.posees {
            passe.set_bind_group(3, &posee.groupe, &[]);
            posee.triangles.dessiner(passe);
        }
    }
}

fn creer_disposition(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let entree = |binding, ty| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty,
        count: None,
    };
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("pièce"),
        entries: &[
            entree(
                0,
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
            ),
            entree(
                1,
                wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            ),
            entree_uniforme(2, wgpu::ShaderStages::FRAGMENT),
        ],
    })
}
