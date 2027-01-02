// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Panorama graphique : texture de base (SD, ou HD entière), tableau de textures des tuiles HD, table des couches et
//! groupe de liaison 0 de `panorama.wgsl`. La visionneuse (`rendu_photo`) en a un ; la vue du dessus
//! (`rendu_dessus`) en a un par photo voisine dont elle compose le sol. Affichage seulement.
//!
//! Limites de la voie GL (`downlevel_webgl2_defaults`) respectées : uniformes de 16 Ko, tableau de 256 couches au
//! plus, pas de storage buffer.

use bytemuck::{Pod, Zeroable};
use eframe::egui_wgpu::wgpu;

use crate::photo::rendu_photo::{
    COUCHES_MAX, Envoi, Grille, Image, creer_uniforme, entree_uniforme,
};
use crate::photo::table_couches::ENTREES_MAX;

/// Format des textures du panorama.
pub const FORMAT_TEXTURE: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// Contenu de l'uniforme de `panorama.wgsl` : tuiles HD présentes et leur table (voir le shader).
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Pod, Zeroable)]
struct UniformePanorama {
    grille: [f32; 4],
    presentes: [f32; 4],
    table: [[i32; 4]; ENTREES_MAX / 4],
}

// Limite des uniformes de la voie GL.
const _: () = assert!(size_of::<UniformePanorama>() <= 16 * 1024);

impl UniformePanorama {
    fn new(grille: Option<Grille>, table: &[i32; ENTREES_MAX]) -> Self {
        let g = grille.unwrap_or(Grille {
            largeur_tuile: 1,
            hauteur_tuile: 1,
            colonnes: 1,
            lignes: 1,
        });
        let mut groupes = [[0; 4]; ENTREES_MAX / 4];
        for (indice, couche) in table.iter().enumerate() {
            groupes[indice / 4][indice % 4] = *couche;
        }
        Self {
            grille: [
                g.colonnes as f32,
                g.lignes as f32,
                g.largeur_tuile as f32,
                g.hauteur_tuile as f32,
            ],
            presentes: [f32::from(u8::from(grille.is_some())), 0.0, 0.0, 0.0],
            table: groupes,
        }
    }
}

pub fn entree_texture(
    binding: u32,
    dimension: wgpu::TextureViewDimension,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            multisampled: false,
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: dimension,
        },
        count: None,
    }
}

/// Disposition du groupe 0 des shaders qui lisent un panorama : uniforme, échantillonneur, base et tuiles.
pub fn creer_disposition(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("panorama"),
        entries: &[
            entree_uniforme(0, wgpu::ShaderStages::FRAGMENT),
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            entree_texture(2, wgpu::TextureViewDimension::D2),
            entree_texture(3, wgpu::TextureViewDimension::D2Array),
        ],
    })
}

/// Dimensions (largeur, hauteur, couches) de la texture des tuiles pour une photo : de 1 texel de côté sans grille.
pub fn dimensions_tuiles(grille: Option<Grille>, couches: usize) -> [u32; 3] {
    let couches = couches_en_tableau(couches as u32);
    grille.map_or([1, 1, couches], |g| {
        [g.largeur_tuile, g.hauteur_tuile, couches]
    })
}

/// Couches à créer pour en avoir au moins `couches`. En OpenGL, wgpu devine le genre d'une texture : une seule couche fait
/// une image simple, un multiple de 6 des cubes, et les tuiles y seraient noires. Une couche de plus en fait un tableau.
fn couches_en_tableau(couches: u32) -> u32 {
    match couches {
        0 | 1 => 2,
        _ if couches.is_multiple_of(6) => couches + 1,
        _ => couches,
    }
}

fn dimensions(texture: &wgpu::Texture) -> [u32; 3] {
    [
        texture.width(),
        texture.height(),
        texture.depth_or_array_layers(),
    ]
}

/// Texture RGBA de `largeur` × `hauteur` et `couches` couches (au moins 1).
fn creer_texture(device: &wgpu::Device, largeur: u32, hauteur: u32, couches: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("photo"),
        size: wgpu::Extent3d {
            width: largeur,
            height: hauteur,
            depth_or_array_layers: couches,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT_TEXTURE,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

fn ecrire_texture(queue: &wgpu::Queue, texture: &wgpu::Texture, couche: u32, image: &Image) {
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d {
                x: 0,
                y: 0,
                z: couche,
            },
            aspect: wgpu::TextureAspect::All,
        },
        &image.rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4 * image.largeur),
            rows_per_image: Some(image.hauteur),
        },
        wgpu::Extent3d {
            width: image.largeur,
            height: image.hauteur,
            depth_or_array_layers: 1,
        },
    );
}

/// Complète une tuile de bord plus petite que la grille en répétant son dernier pixel valide à droite et en bas, pour
/// éviter les texels résiduels d'une photo précédente et un liseré noir au filtrage bilinéaire.
fn completer_tuile(image: &Image, largeur: u32, hauteur: u32) -> Image {
    let mut rgba = vec![0u8; 4 * largeur as usize * hauteur as usize];
    for y in 0..hauteur {
        let sy = y.min(image.hauteur - 1) as usize;
        let dest_ligne = 4 * y as usize * largeur as usize;
        let src_ligne = 4 * sy * image.largeur as usize;
        let copie = 4 * image.largeur as usize;
        rgba[dest_ligne..dest_ligne + copie]
            .copy_from_slice(&image.rgba[src_ligne..src_ligne + copie]);
        if image.largeur < largeur {
            let dernier = &image.rgba[src_ligne + copie - 4..src_ligne + copie];
            for x in image.largeur..largeur {
                let d = dest_ligne + 4 * x as usize;
                rgba[d..d + 4].copy_from_slice(dernier);
            }
        }
    }
    Image {
        largeur,
        hauteur,
        rgba,
    }
}

/// Image non vide, dont les pixels correspondent aux dimensions, et que la carte graphique accepte.
fn dimensions_valides(image: &Image, limite: u32) -> bool {
    image.largeur > 0
        && image.hauteur > 0
        && image.largeur.max(image.hauteur) <= limite
        && image.rgba.len() == 4 * image.largeur as usize * image.hauteur as usize
}

/// Un panorama dans la carte graphique, prêt à être lu par `panorama.wgsl` (groupe 0).
pub struct Panorama {
    disposition: wgpu::BindGroupLayout,
    echantillonneur: wgpu::Sampler,
    uniforme: wgpu::Buffer,
    base: wgpu::Texture,
    /// Base de la photo précédente, gardée pour la réutiliser si la suivante a les mêmes dimensions.
    reserve_base: Option<wgpu::Texture>,
    tuiles: wgpu::Texture,
    grille: Option<Grille>,
    groupe: wgpu::BindGroup,
    dernier_uniforme: Option<UniformePanorama>,
    /// Plus grande dimension de texture que la carte graphique accepte.
    limite_texture: u32,
}

impl Panorama {
    /// Panorama vide (base et tuiles de 1 texel) ; `disposition` vient de [`creer_disposition`].
    pub fn new(device: &wgpu::Device, disposition: &wgpu::BindGroupLayout) -> Self {
        // Répétée en x (couture à ±180°), bornée en y (pôles).
        let echantillonneur = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("photo"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let uniforme = creer_uniforme(device, size_of::<UniformePanorama>());
        let base = creer_texture(device, 1, 1, 1);
        let [largeur, hauteur, couches] = dimensions_tuiles(None, 0);
        let tuiles = creer_texture(device, largeur, hauteur, couches);
        let groupe = Self::creer_groupe(
            device,
            disposition,
            &uniforme,
            &echantillonneur,
            &base,
            &tuiles,
        );
        Self {
            disposition: disposition.clone(),
            echantillonneur,
            uniforme,
            base,
            reserve_base: None,
            tuiles,
            grille: None,
            groupe,
            dernier_uniforme: None,
            limite_texture: device.limits().max_texture_dimension_2d,
        }
    }

    /// Groupe de liaison : uniforme, échantillonneur, base et tuiles.
    fn creer_groupe(
        device: &wgpu::Device,
        disposition: &wgpu::BindGroupLayout,
        uniforme: &wgpu::Buffer,
        echantillonneur: &wgpu::Sampler,
        base: &wgpu::Texture,
        tuiles: &wgpu::Texture,
    ) -> wgpu::BindGroup {
        let vue_base = base.create_view(&wgpu::TextureViewDescriptor::default());
        let vue_tuiles = tuiles.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("panorama"),
            layout: disposition,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniforme.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(echantillonneur),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&vue_base),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&vue_tuiles),
                },
            ],
        })
    }

    fn reconstruire_groupe(&mut self, device: &wgpu::Device) {
        self.groupe = Self::creer_groupe(
            device,
            &self.disposition,
            &self.uniforme,
            &self.echantillonneur,
            &self.base,
            &self.tuiles,
        );
    }

    /// Groupe 0 des shaders qui lisent le panorama (base, tuiles et table) : à jour des textures reçues.
    pub fn groupe(&self) -> &wgpu::BindGroup {
        &self.groupe
    }

    /// Écrit la table des tuiles HD présentes, lue par `panorama.wgsl`. Tous les dessins d'une image lisent la même.
    pub fn ecrire(&self, queue: &wgpu::Queue, table: &[i32; ENTREES_MAX]) {
        let uniforme = UniformePanorama::new(self.grille, table);
        queue.write_buffer(&self.uniforme, 0, bytemuck::bytes_of(&uniforme));
    }

    /// Comme [`Panorama::ecrire`], mais évite l'envoi GPU si l'uniforme n'a pas changé.
    pub fn ecrire_si_change(&mut self, queue: &wgpu::Queue, table: &[i32; ENTREES_MAX]) {
        let uniforme = UniformePanorama::new(self.grille, table);
        if self.dernier_uniforme == Some(uniforme) {
            return;
        }
        queue.write_buffer(&self.uniforme, 0, bytemuck::bytes_of(&uniforme));
        self.dernier_uniforme = Some(uniforme);
    }

    /// Largeur (texels) de la meilleure image présente : colonnes × largeur de tuile si la grille de tuiles est
    /// active, sinon largeur de la base.
    pub fn largeur_texels(&self) -> u32 {
        self.grille
            .map_or(self.base.width(), |g| g.colonnes * g.largeur_tuile)
    }

    /// Largeur / hauteur de la base.
    pub fn rapport_base(&self) -> f32 {
        self.base.width() as f32 / self.base.height() as f32
    }

    /// Applique un envoi : nouvelle photo, base ou tuile.
    pub fn appliquer(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, envoi: Envoi) {
        match envoi {
            Envoi::NouvellePhoto { grille, couches } => {
                // Base 1×1 : jamais l'ancienne photo avec la nouvelle vue ; l'ancienne attend en réserve.
                let ancienne = std::mem::replace(&mut self.base, creer_texture(device, 1, 1, 1));
                if dimensions(&ancienne) != [1, 1, 1] {
                    self.reserve_base = Some(ancienne);
                }
                self.dernier_uniforme = None;
                self.grille = grille.filter(|g| {
                    g.largeur_tuile.max(g.hauteur_tuile) <= self.limite_texture
                        && g.colonnes * g.lignes <= ENTREES_MAX as u32
                        && (1..=COUCHES_MAX).contains(&couches)
                });
                // Mêmes dimensions : on garde la texture (la table des couches, -1 si absente, empêche de lire
                // une couche de la photo précédente).
                let voulues = dimensions_tuiles(self.grille, couches);
                if dimensions(&self.tuiles) != voulues {
                    self.tuiles = creer_texture(device, voulues[0], voulues[1], voulues[2]);
                }
            }
            Envoi::Base(image) => {
                if !dimensions_valides(&image, self.limite_texture) {
                    return;
                }
                let voulues = [image.largeur, image.hauteur, 1];
                self.base = match self.reserve_base.take() {
                    Some(reserve) if dimensions(&reserve) == voulues => reserve,
                    _ => creer_texture(device, image.largeur, image.hauteur, 1),
                };
                ecrire_texture(queue, &self.base, 0, &image);
            }
            Envoi::Tuile { couche, image } => {
                let Some(grille) = self.grille else { return };
                // Une tuile de bord peut être plus petite que la grille ; plus grande, elle déborderait.
                if !dimensions_valides(&image, self.limite_texture)
                    || image.largeur > grille.largeur_tuile
                    || image.hauteur > grille.hauteur_tuile
                    || couche as u32 >= self.tuiles.depth_or_array_layers()
                {
                    return;
                }
                if image.largeur < grille.largeur_tuile || image.hauteur < grille.hauteur_tuile {
                    let complete =
                        completer_tuile(&image, grille.largeur_tuile, grille.hauteur_tuile);
                    ecrire_texture(queue, &self.tuiles, couche as u32, &complete);
                } else {
                    ecrire_texture(queue, &self.tuiles, couche as u32, &image);
                }
                return;
            }
        }
        self.reconstruire_groupe(device);
    }

    /// Textures de base et de tuiles, pour comparer leur identité dans les essais.
    #[cfg(test)]
    pub fn textures(&self) -> (wgpu::Texture, wgpu::Texture) {
        (self.tuiles.clone(), self.base.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grille_16() -> Grille {
        Grille {
            largeur_tuile: 16,
            hauteur_tuile: 16,
            colonnes: 8,
            lignes: 4,
        }
    }

    #[test]
    fn les_dimensions_identiques_se_reconnaissent() {
        assert_eq!(dimensions_tuiles(Some(grille_16()), 2), [16, 16, 2]);
        assert_ne!(
            dimensions_tuiles(Some(grille_16()), 2),
            dimensions_tuiles(Some(grille_16()), 3)
        );
        assert_eq!(dimensions_tuiles(None, 0), [1, 1, 2]);
    }

    #[test]
    fn une_tuile_de_bord_est_completee_avec_ses_bords() {
        let petite = Image {
            largeur: 2,
            hauteur: 2,
            rgba: vec![
                1, 2, 3, 255, 10, 20, 30, 255, // ligne 0
                4, 5, 6, 255, 40, 50, 60, 255, // ligne 1
            ],
        };
        let complete = completer_tuile(&petite, 4, 3);
        assert_eq!((complete.largeur, complete.hauteur), (4, 3));
        assert_eq!(complete.rgba.len(), 4 * 4 * 3);
        let pixel = |x: usize, y: usize| {
            let i = 4 * (y * 4 + x);
            &complete.rgba[i..i + 4]
        };
        assert_eq!(pixel(0, 0), &[1, 2, 3, 255]);
        assert_eq!(pixel(1, 0), &[10, 20, 30, 255]);
        assert_eq!(pixel(2, 0), &[10, 20, 30, 255]);
        assert_eq!(pixel(3, 0), &[10, 20, 30, 255]);
        assert_eq!(pixel(0, 2), &[4, 5, 6, 255]);
        assert_eq!(pixel(3, 2), &[40, 50, 60, 255]);
    }
}
