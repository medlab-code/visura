// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Rendu hors écran de la vue du dessus (`dessus.wgsl`) : le sol autour de la caméra lu dans le panorama de la
//! visionneuse, dessiné une seule fois par changement dans une texture que la carte affiche (texture native d'egui).
//! « Véhicule masqué » : une seule passe, avec un tampon de profondeur, dessine la photo affichée puis chaque voisine
//! (un panorama et un uniforme par photo) ; le shader choisit la photo de chaque point comme `choisir_source`.
//! Affichage seulement : aucune mesure ne s'appuie dessus. Aucun calcul ici : les poses, le cadre, les matrices, les
//! sommets, la caméra de chaque photo et les coefficients de l'erreur viennent de `coeur::dessus`.

use bytemuck::{Pod, Zeroable};
use coeur::dessus::cadre::Cadre;
use coeur::dessus::contour::{COLONNES, Contour, ELLIPSE_DEMI_LARGE, ELLIPSE_DEMI_LONG};
use coeur::dessus::source::{FACTEUR_OMBRE, PORTEE_VOISINE, PhotoDessus, Photos};
use coeur::dessus::terrain::{COTE_VUE, Grille, SOMMETS_SOL_PLAT};
use eframe::egui::TextureId;
use eframe::egui_wgpu::{Renderer, wgpu};

use crate::panorama::Panorama;
use crate::rendu_photo::{Envoi, creer_uniforme, entree_uniforme};
use crate::table_couches::ENTREES_MAX;
use crate::telechargement::Cote;

/// Format de la cible : celui qu'egui attend d'une texture native, sans conversion sRGB. Les couleurs gardent donc
/// les valeurs de la photo, comme dans la visionneuse.
const FORMAT_CIBLE: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// Format du tampon de profondeur, de la taille de la cible.
const FORMAT_PROFONDEUR: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Portée de la vue (m) : au-delà, rien n'est dessiné (`REACH`, `src/dessus.js:23`).
const PORTEE: f32 = 15.0;
/// Distance (m) à partir de laquelle l'image est grisée et à demi transparente (`SURE`, `src/dessus-webgl.js:11`).
const DISTANCE_SURE: f32 = 10.0;
/// Échantillons par côté d'un pixel : 4 × 4 points par pixel (valeur de départ, à ajuster à l'essai).
const ECHANTILLONS_PAR_COTE: f32 = 4.0;
/// Sommets du maillage du terrain.
const SOMMETS_MAILLAGE: usize = COTE_VUE * COTE_VUE;
/// Photos dessinées au plus : la photo affichée et ses deux voisines.
const DESSINS_MAX: usize = 3;
/// Valeurs de `genre du contour` de `dessus.wgsl` (AUCUN, RELEVE, ELLIPSE).
const GENRE_AUCUN: f32 = 0.0;
const GENRE_RELEVE: f32 = 1.0;
const GENRE_ELLIPSE: f32 = 2.0;

/// Contenu de l'uniforme de `dessus.wgsl` (voir le shader), un par photo dessinée.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct UniformeDessus {
    matrice: [[f32; 4]; 3],
    cadre: [f32; 4],
    reglages: [f32; 4],
    camera: [f32; 4],
    photo: [f32; 4],
    erreur: [f32; 4],
    ellipse: [f32; 4],
    contour: [[f32; 4]; COLONNES / 4],
}

// Le tableau du contour est lu par 4 dans le shader : `array<vec4<f32>, 32>`.
const _: () = assert!(COLONNES == 4 * 32);
// Limite des uniformes de la voie GL.
const _: () = assert!(size_of::<UniformeDessus>() <= 16 * 1024);

/// Ce qu'il faut pour dessiner une vue.
pub struct Entrees<'a> {
    /// La photo affichée (position nulle).
    pub affichee: PhotoDessus<'a>,
    /// Les voisines à dessiner, dont la base est dans la carte graphique.
    pub voisines: Vec<PhotoDessus<'a>>,
    /// Maillage du terrain ; `None` en sol plat.
    pub sol: Option<&'a Grille>,
    pub cadre: &'a Cadre,
    /// Table des tuiles HD présentes dans le panorama de la photo affichée (celle de la visionneuse).
    pub table: &'a [i32; ENTREES_MAX],
    /// Côté et table des tuiles HD présentes de chaque voisine de `voisines`, dans le même ordre.
    pub tables_voisines: Vec<(Cote, [i32; ENTREES_MAX])>,
}

impl Entrees<'_> {
    fn photos(&self) -> Photos<'_> {
        Photos {
            affichee: self.affichee,
            voisines: &self.voisines,
            sol: self.sol,
        }
    }
}

/// Texture rendue et son identifiant auprès d'egui.
struct Cible {
    texture: wgpu::Texture,
    profondeur: wgpu::Texture,
    /// Identifiant egui, attribué par [`RenduDessus::enregistrer`].
    id: Option<TextureId>,
}

/// Uniforme et groupe de liaison (groupe 1) d'une photo dessinée.
struct DessinGpu {
    uniforme: wgpu::Buffer,
    groupe: wgpu::BindGroup,
}

/// Ressources graphiques de la vue du dessus.
pub struct RenduDessus {
    pipeline: wgpu::RenderPipeline,
    disposition_panorama: wgpu::BindGroupLayout,
    /// Panorama de chaque voisine (précédente, suivante) : présent tant qu'elle sert.
    panoramas: [Option<Panorama>; 2],
    /// Un uniforme par photo dessinée : la photo affichée, puis ses voisines.
    dessins: [DessinGpu; DESSINS_MAX],
    sommets: wgpu::Buffer,
    indices_maillage: wgpu::Buffer,
    nombre_indices_maillage: u32,
    indices_sol_plat: wgpu::Buffer,
    cible: Option<Cible>,
}

/// Indices des triangles du maillage de `cote` × `cote` sommets : deux triangles par case.
fn indices_du_maillage(cote: usize) -> Vec<u16> {
    let mut indices = Vec::with_capacity(6 * (cote - 1) * (cote - 1));
    for j in 0..cote - 1 {
        for i in 0..cote - 1 {
            let coin = (j * cote + i) as u16;
            let au_dessus = coin + cote as u16;
            indices.extend([
                coin,
                coin + 1,
                au_dessus,
                coin + 1,
                au_dessus + 1,
                au_dessus,
            ]);
        }
    }
    indices
}

/// Tampon d'indices rempli.
fn tampon_d_indices(device: &wgpu::Device, indices: &[u16]) -> wgpu::Buffer {
    let tampon = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("dessus : indices"),
        size: size_of_val(indices) as u64,
        usage: wgpu::BufferUsages::INDEX,
        mapped_at_creation: true,
    });
    tampon
        .slice(..)
        .get_mapped_range_mut()
        .expect("tampon d'indices accessible à sa création")
        .copy_from_slice(bytemuck::cast_slice(indices));
    tampon.unmap();
    tampon
}

/// Rang du panorama d'une voisine.
fn rang(cote: Cote) -> usize {
    match cote {
        Cote::Precedente => 0,
        Cote::Suivante => 1,
    }
}

/// Uniforme d'une photo : sa matrice, sa caméra, son contour et ses coefficients de l'erreur. `voisine` : photo à
/// départager par l'erreur plutôt que photo affichée ; `masque` : le contour sert (sinon le shader l'ignore).
fn uniforme_de(
    photos: &Photos,
    photo: &PhotoDessus,
    cadre: &Cadre,
    voisine: bool,
    masque: bool,
) -> UniformeDessus {
    let (sin_axe, cos_axe) = cadre.axe.to_radians().sin_cos();
    let (sin_cap, cos_cap) = photo.pose.cap.to_radians().sin_cos();
    let camera = photos.camera_dans_les_sommets(photo);
    let (coefficient, ordonnee) = photo.coefficients_de_l_erreur();
    let (genre, contour) = match (masque, photo.contour) {
        (false, _) => (GENRE_AUCUN, [0.0; COLONNES]),
        (true, Contour::Ellipse) => (GENRE_ELLIPSE, [0.0; COLONNES]),
        (true, releve @ Contour::Releve(_)) => (
            GENRE_RELEVE,
            releve.pour_le_shader().unwrap_or([0.0; COLONNES]),
        ),
    };
    UniformeDessus {
        matrice: photo.projection().matrice_f32(),
        cadre: [
            sin_axe as f32,
            cos_axe as f32,
            cadre.demi_long as f32,
            cadre.demi_large as f32,
        ],
        reglages: [
            PORTEE,
            PORTEE_VOISINE as f32,
            DISTANCE_SURE,
            ECHANTILLONS_PAR_COTE,
        ],
        camera: [camera[0] as f32, camera[1] as f32, camera[2] as f32, 0.0],
        photo: [
            f32::from(u8::from(voisine)),
            genre,
            COLONNES as f32,
            FACTEUR_OMBRE as f32,
        ],
        erreur: [coefficient as f32, ordonnee as f32, 0.0, 0.0],
        ellipse: [
            ELLIPSE_DEMI_LONG as f32,
            ELLIPSE_DEMI_LARGE as f32,
            sin_cap as f32,
            cos_cap as f32,
        ],
        contour: bytemuck::cast(contour),
    }
}

impl RenduDessus {
    /// Prépare le rendu ; `disposition_panorama` est celle du groupe 0 de `RenduPhoto` (voir
    /// [`crate::rendu_photo::RenduPhoto::disposition_panorama`]).
    pub fn new(device: &wgpu::Device, disposition_panorama: &wgpu::BindGroupLayout) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("dessus"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(include_str!("panorama.wgsl"), include_str!("dessus.wgsl")).into(),
            ),
        });
        let disposition = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("dessus"),
            entries: &[entree_uniforme(
                0,
                wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
            )],
        });
        let agencement = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("dessus"),
            bind_group_layouts: &[Some(disposition_panorama), Some(&disposition)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("dessus"),
            layout: Some(&agencement),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<[f32; 3]>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3],
                })],
            },
            primitive: wgpu::PrimitiveState::default(),
            // La profondeur est écrite par le shader : plus petite gagne, effacée à 1.
            depth_stencil: Some(wgpu::DepthStencilState {
                format: FORMAT_PROFONDEUR,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: FORMAT_CIBLE,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let dessins = [(); DESSINS_MAX].map(|()| {
            let uniforme = creer_uniforme(device, size_of::<UniformeDessus>());
            let groupe = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("dessus"),
                layout: &disposition,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniforme.as_entire_binding(),
                }],
            });
            DessinGpu { uniforme, groupe }
        });
        let sommets = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("dessus : sommets"),
            size: (SOMMETS_MAILLAGE * size_of::<[f32; 3]>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let indices_maillage = indices_du_maillage(COTE_VUE);
        Self {
            pipeline,
            disposition_panorama: disposition_panorama.clone(),
            panoramas: [None, None],
            dessins,
            sommets,
            nombre_indices_maillage: indices_maillage.len() as u32,
            indices_maillage: tampon_d_indices(device, &indices_maillage),
            // Deux triangles sur les quatre coins du sol plat : (0, 1, 2) et (1, 3, 2)
            indices_sol_plat: tampon_d_indices(device, &[0, 1, 2, 1, 3, 2]),
            cible: None,
        }
    }

    /// Applique à la voisine `cote` les envois pris dans sa file (le premier crée son panorama s'il manque).
    pub fn appliquer_aux_voisines(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        cote: Cote,
        envois: Vec<Envoi>,
    ) {
        let disposition = &self.disposition_panorama;
        let panorama =
            self.panoramas[rang(cote)].get_or_insert_with(|| Panorama::new(device, disposition));
        for envoi in envois {
            panorama.appliquer(device, queue, envoi);
        }
    }

    /// Libère les panoramas des voisines qui ne servent plus : ceux dont le côté n'est pas dans `gardees`.
    pub fn liberer_sauf(&mut self, gardees: &[Cote]) {
        for cote in [Cote::Precedente, Cote::Suivante] {
            if !gardees.contains(&cote) {
                self.panoramas[rang(cote)] = None;
            }
        }
    }

    /// Cible de la taille du cadre, avec son tampon de profondeur, créée ou recréée si la taille change. Vrai si elle est
    /// neuve : elle est alors à enregistrer de nouveau auprès d'egui.
    fn preparer_la_cible(&mut self, device: &wgpu::Device, cadre: &Cadre) -> bool {
        let (largeur, hauteur) = (cadre.largeur_px, cadre.hauteur_px);
        if let Some(cible) = &self.cible
            && cible.texture.width() == largeur
            && cible.texture.height() == hauteur
        {
            return false;
        }
        let creer = |format, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("dessus"),
                size: wgpu::Extent3d {
                    width: largeur,
                    height: hauteur,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let texture = creer(
            FORMAT_CIBLE,
            wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
        );
        let profondeur = creer(FORMAT_PROFONDEUR, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let id = self.cible.take().and_then(|cible| cible.id);
        self.cible = Some(Cible {
            texture,
            profondeur,
            id,
        });
        true
    }

    /// Écrit les sommets du maillage (ou du sol plat) et retourne le tampon d'indices et leur nombre.
    fn ecrire_les_sommets(&self, queue: &wgpu::Queue, photos: &Photos) -> (&wgpu::Buffer, u32) {
        match photos.sol.zip(photos.affichee.pose.niveau_sol) {
            Some((grille, niveau)) => {
                queue.write_buffer(
                    &self.sommets,
                    0,
                    bytemuck::cast_slice(&grille.sommets(niveau)),
                );
                (&self.indices_maillage, self.nombre_indices_maillage)
            }
            None => {
                queue.write_buffer(&self.sommets, 0, bytemuck::cast_slice(&SOMMETS_SOL_PLAT));
                (&self.indices_sol_plat, 6)
            }
        }
    }

    /// Dessine la vue dans sa texture, au format du cadre. `panorama` est celui de la photo affichée (visionneuse) ;
    /// les voisines ont les leurs ([`RenduDessus::appliquer_aux_voisines`]). Retourne vrai si la texture est neuve (voir
    /// [`RenduDessus::enregistrer`]).
    pub fn rendre(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        panorama: &Panorama,
        entrees: &Entrees,
    ) -> bool {
        let neuve = self.preparer_la_cible(device, entrees.cadre);
        let Some(cible) = &self.cible else {
            return neuve;
        };
        let photos = &entrees.photos();
        let masque = !photos.voisines.is_empty();
        panorama.ecrire(queue, entrees.table);
        let ecrire_uniforme = |rang: usize, photo: &PhotoDessus, voisine: bool| {
            let uniforme = uniforme_de(photos, photo, entrees.cadre, voisine, masque);
            queue.write_buffer(
                &self.dessins[rang].uniforme,
                0,
                bytemuck::bytes_of(&uniforme),
            );
        };
        ecrire_uniforme(0, &photos.affichee, false);
        let mut voisines = Vec::new();
        for (k, (photo, (cote, table))) in photos
            .voisines
            .iter()
            .zip(&entrees.tables_voisines)
            .enumerate()
        {
            let Some(panorama) = &self.panoramas[rang(*cote)] else {
                continue;
            };
            panorama.ecrire(queue, table);
            ecrire_uniforme(1 + k, photo, true);
            voisines.push((1 + k, panorama));
        }
        let (indices, nombre) = self.ecrire_les_sommets(queue, photos);
        let vue = cible
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let vue_profondeur = cible
            .profondeur
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encodeur =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut passe = encodeur.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("dessus"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &vue,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &vue_profondeur,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            passe.set_pipeline(&self.pipeline);
            passe.set_vertex_buffer(0, self.sommets.slice(..));
            passe.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint16);
            // La photo affichée d'abord, puis ses voisines : à profondeur égale, la première dessinée garde le point.
            passe.set_bind_group(0, panorama.groupe(), &[]);
            passe.set_bind_group(1, &self.dessins[0].groupe, &[]);
            passe.draw_indexed(0..nombre, 0, 0..1);
            for (rang, panorama) in voisines {
                passe.set_bind_group(0, panorama.groupe(), &[]);
                passe.set_bind_group(1, &self.dessins[rang].groupe, &[]);
                passe.draw_indexed(0..nombre, 0, 0..1);
            }
        }
        queue.submit([encodeur.finish()]);
        neuve
    }

    /// Enregistre la texture auprès d'egui (la première fois, ou quand elle a changé de taille) et retourne son
    /// identifiant ; `None` si rien n'a encore été rendu.
    pub fn enregistrer(
        &mut self,
        device: &wgpu::Device,
        renderer: &mut Renderer,
    ) -> Option<TextureId> {
        let cible = self.cible.as_mut()?;
        let vue = cible
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let filtre = wgpu::FilterMode::Linear;
        let id = match cible.id {
            Some(id) => {
                renderer.update_egui_texture_from_wgpu_texture(device, &vue, filtre, id);
                id
            }
            None => renderer.register_native_texture(device, &vue, filtre),
        };
        cible.id = Some(id);
        Some(id)
    }
}

/// Essais : rendu hors écran, relu sur le processeur.
#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use coeur::dessus::cadre::cadre;
    use coeur::dessus::contour::{CLIO_5_BLANCHE, Contour};
    use coeur::dessus::pose::{
        OrigineHauteur, OrigineInclinaison, OrigineSigmaSol, PoseDessus, RaisonSolPlat,
        SigmaInclinaison,
    };
    use coeur::dessus::source::Source;
    use coeur::dessus::terrain::Grille;
    use coeur::inclinaison::verticale_depuis_composantes;
    use coeur::repere::PointLocal;
    use geo::geodesie::LonLat;

    use super::*;
    use crate::panorama::creer_disposition;
    use crate::rendu_photo::Image;
    use crate::rendu_photo::hors_ecran::{image, peripherique};

    const LARGEUR: u32 = 128;
    const HAUTEUR: u32 = 256;
    const HAUTEUR_CAMERA: f64 = 2.0;
    const BANDES: [[u8; 3]; 8] = [
        [255, 0, 0],
        [0, 255, 0],
        [0, 0, 255],
        [255, 255, 0],
        [255, 0, 255],
        [0, 255, 255],
        [255, 128, 0],
        [128, 0, 255],
    ];
    const SANS_TABLE: [i32; ENTREES_MAX] = [-1; ENTREES_MAX];
    const POSITION: LonLat = LonLat {
        lon: 5.0,
        lat: 47.0,
    };
    /// Couleurs unies des trois photos : affichée, précédente, suivante.
    const COULEURS: [[u8; 3]; 3] = [[220, 40, 40], [40, 220, 40], [40, 40, 220]];

    fn pose(sol_plat: Option<RaisonSolPlat>, niveau_sol: Option<f64>) -> PoseDessus {
        PoseDessus {
            position: POSITION,
            cap: 0.0,
            hauteur: HAUTEUR_CAMERA,
            origine_hauteur: OrigineHauteur::Supposee,
            hauteur_sigma: 0.3,
            verticale_vraie: [0.0, 0.0, 1.0],
            sigma_inclinaison: SigmaInclinaison::egale(0.1),
            origine_inclinaison: OrigineInclinaison::Niveau,
            sol_plat,
            niveau_sol,
            sigma_sol: 0.1,
            origine_sigma_sol: OrigineSigmaSol::SolPlat,
        }
    }

    /// Cadre vers le nord, de 128 × 256 pixels (largeur multiple de 64 pour la lecture de la texture).
    fn cadre_d_essai() -> Cadre {
        Cadre {
            largeur_px: LARGEUR,
            hauteur_px: HAUTEUR,
            ..cadre(POSITION, 0.0, false, false)
        }
    }

    fn point(est: f64, nord: f64) -> PointLocal {
        PointLocal { est, nord }
    }

    /// Envois d'un panorama de base `base`, sans tuiles.
    fn envois_de(base: Arc<Image>) -> Vec<Envoi> {
        vec![
            Envoi::NouvellePhoto {
                grille: None,
                couches: 0,
            },
            Envoi::Base(base),
        ]
    }

    /// Dessine `photos` : un panorama pour la photo affichée et un par voisine (précédente, puis suivante).
    /// Rend aussi le rendu pour relecture.
    fn rendre_photos(
        peripherique: &(wgpu::Device, wgpu::Queue),
        photos: &Photos,
        images: (Arc<Image>, Vec<Arc<Image>>),
    ) -> Vec<[u8; 4]> {
        let (device, queue) = peripherique;
        let disposition = creer_disposition(device);
        let mut panorama = Panorama::new(device, &disposition);
        for envoi in envois_de(images.0) {
            panorama.appliquer(device, queue, envoi);
        }
        let mut rendu = RenduDessus::new(device, &disposition);
        let cotes = [Cote::Precedente, Cote::Suivante];
        let mut tables_voisines = Vec::new();
        for (cote, base) in cotes.into_iter().zip(images.1) {
            rendu.appliquer_aux_voisines(device, queue, cote, envois_de(base));
            tables_voisines.push((cote, SANS_TABLE));
        }
        let cadre = cadre_d_essai();
        let entrees = Entrees {
            affichee: photos.affichee,
            voisines: photos.voisines.to_vec(),
            sol: photos.sol,
            cadre: &cadre,
            table: &SANS_TABLE,
            tables_voisines,
        };
        assert!(
            rendu.rendre(device, queue, &panorama, &entrees),
            "texture neuve"
        );
        assert!(
            !rendu.rendre(device, queue, &panorama, &entrees),
            "même taille : même texture"
        );
        lire(peripherique, &rendu.cible.as_ref().expect("cible").texture)
    }

    /// Panorama à 360° en huit bandes verticales de 45° : la bande k couvre les lacets de −180° + 45°·k à +45°·(k+1).
    fn rendre_les_bandes(
        peripherique: &(wgpu::Device, wgpu::Queue),
        pose: &PoseDessus,
        maillage: Option<&Grille>,
    ) -> Vec<[u8; 4]> {
        let bandes = image(1024, 512, |x, _| BANDES[(x / 128) as usize]);
        let contour = Contour::Ellipse;
        let photos = Photos {
            affichee: PhotoDessus::nouvelle(point(0.0, 0.0), pose, &contour),
            voisines: &[],
            sol: maillage,
        };
        rendre_photos(peripherique, &photos, (bandes, Vec::new()))
    }

    /// Pixels RGBA de la texture, ligne par ligne depuis le haut.
    fn lire(
        (device, queue): &(wgpu::Device, wgpu::Queue),
        texture: &wgpu::Texture,
    ) -> Vec<[u8; 4]> {
        let lecture = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("lecture"),
            size: u64::from(4 * LARGEUR * HAUTEUR),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encodeur =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encodeur.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &lecture,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * LARGEUR),
                    rows_per_image: Some(HAUTEUR),
                },
            },
            wgpu::Extent3d {
                width: LARGEUR,
                height: HAUTEUR,
                depth_or_array_layers: 1,
            },
        );
        queue.submit([encodeur.finish()]);
        lecture
            .slice(..)
            .map_async(wgpu::MapMode::Read, |resultat| {
                resultat.expect("lecture de l'image rendue");
            });
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("fin du rendu");
        let octets = lecture.slice(..).get_mapped_range().expect("image lisible");
        octets.as_chunks::<4>().0.to_vec()
    }

    /// Pixel du cadre vers le nord dont le centre est à `le_long` m devant la caméra et `en_travers` m à sa droite.
    fn pixel_a(pixels: &[[u8; 4]], le_long: f64, en_travers: f64) -> [u8; 4] {
        let x = ((en_travers + 8.0) / 16.0 * f64::from(LARGEUR)).floor() as u32;
        let y = ((15.0 - le_long) / 30.0 * f64::from(HAUTEUR)).floor() as u32;
        pixels[(y * LARGEUR + x) as usize]
    }

    fn proche(a: [u8; 4], b: [u8; 4], tolerance: u8) -> bool {
        a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= tolerance)
    }

    fn peripherique_ou_arret() -> Option<(wgpu::Device, wgpu::Queue)> {
        let peripherique = peripherique();
        if peripherique.is_none() {
            println!("aucun adaptateur graphique : essai de rendu non exécuté");
        }
        peripherique
    }

    /// Bande du panorama que voit la caméra dans la direction du point (devant, à droite) : le cap est le nord,
    /// donc le lacet est le gisement.
    fn bande_du_point(le_long: f64, en_travers: f64) -> [u8; 3] {
        let gisement = en_travers.atan2(le_long).to_degrees();
        BANDES[((gisement + 180.0) / 45.0).floor() as usize]
    }

    #[test]
    fn le_sol_plat_a_la_couleur_du_panorama_dans_la_direction_du_point() {
        let Some(peripherique) = peripherique_ou_arret() else {
            return;
        };
        let pixels = rendre_les_bandes(&peripherique, &pose(Some(RaisonSolPlat::Case), None), None);
        // Points à moins de 10 m, loin des jonctions de bandes : opaques, de la couleur de leur bande
        for (le_long, en_travers) in [
            (5.0, 2.0),
            (5.0, -3.0),
            (-5.0, 2.0),
            (-4.0, -3.0),
            (3.0, 6.0),
        ] {
            let [r, g, b] = bande_du_point(le_long, en_travers);
            let obtenu = pixel_a(&pixels, le_long, en_travers);
            assert!(
                proche(obtenu, [r, g, b, 255], 2),
                "({le_long}, {en_travers}) : {obtenu:?} au lieu de {:?}",
                [r, g, b, 255]
            );
        }
    }

    #[test]
    fn rien_au_dela_de_15_m_et_grise_a_demi_transparent_au_dela_de_10_m() {
        let Some(peripherique) = peripherique_ou_arret() else {
            return;
        };
        let pixels = rendre_les_bandes(&peripherique, &pose(Some(RaisonSolPlat::Case), None), None);
        // À 14,5 m en long et 7 m en travers : 16,1 m de la caméra, rien du tout
        assert_eq!(pixel_a(&pixels, 14.5, 7.0), [0, 0, 0, 0]);
        // Au bord du cadre en travers (7,9 m) et à 13,5 m en long : 15,6 m, rien non plus
        assert_eq!(pixel_a(&pixels, 13.5, -7.9), [0, 0, 0, 0]);
        // À 12 m devant, dans la bande de gisement 7°, loin d'une jonction : opacité 1 − 0,5 × far
        let (le_long, en_travers) = (12.0, 1.5);
        let distance = f64::from(12.0_f32).hypot(en_travers);
        let t = ((distance - 10.0) / 5.0).clamp(0.0, 1.0);
        let eloigne = t * t * (3.0 - 2.0 * t);
        let opacite = 1.0 - 0.5 * eloigne;
        let [r, g, b] = bande_du_point(le_long, en_travers);
        let couleur = [r, g, b].map(f64::from);
        let gris = 0.30 * couleur[0] + 0.59 * couleur[1] + 0.11 * couleur[2];
        let attendu =
            couleur.map(|c| ((c * (1.0 - eloigne) + gris * eloigne) * opacite).round() as u8);
        let obtenu = pixel_a(&pixels, le_long, en_travers);
        let attendu = [
            attendu[0],
            attendu[1],
            attendu[2],
            (opacite * 255.0).round() as u8,
        ];
        assert!(
            proche(obtenu, attendu, 4),
            "{obtenu:?} au lieu de {attendu:?}"
        );
        assert!(
            obtenu[3] < 255 && obtenu[3] > 200,
            "demi-transparence : {obtenu:?}"
        );
    }

    #[test]
    fn un_maillage_plat_donne_la_meme_image_que_le_sol_plat() {
        let Some(peripherique) = peripherique_ou_arret() else {
            return;
        };
        let plat = rendre_les_bandes(&peripherique, &pose(Some(RaisonSolPlat::Case), None), None);
        // Terrain plat à 312,4 m d'altitude : la référence des sommets est le niveau de la caméra
        let terrain = Grille::nouvelle(COTE_VUE, vec![312.4; COTE_VUE * COTE_VUE]).expect("grille");
        let maille = rendre_les_bandes(&peripherique, &pose(None, Some(312.4)), Some(&terrain));
        let ecarts = plat
            .iter()
            .zip(&maille)
            .filter(|(a, b)| !proche(**a, **b, 1))
            .count();
        assert_eq!(ecarts, 0, "pixels différents");
    }

    #[test]
    fn les_indices_du_maillage_couvrent_chaque_case_de_deux_triangles() {
        let indices = indices_du_maillage(3);
        assert_eq!(indices.len(), 6 * 2 * 2);
        assert_eq!(indices[..6], [0, 1, 3, 1, 4, 3]);
        assert_eq!(indices.iter().max(), Some(&8));
        assert_eq!(indices_du_maillage(COTE_VUE).len(), 6 * 30 * 30);
    }

    // --- Véhicule masqué : trois photos ---

    /// Relief d'essai : un plan incliné courbé de 2 cm par mètre carré (les triangles du maillage et l'interpolation
    /// bilinéaire de `Grille::altitude` ne diffèrent que de quelques millimètres).
    fn relief() -> Grille {
        let demi = (COTE_VUE / 2) as f64;
        let altitudes = (0..COTE_VUE * COTE_VUE)
            .map(|k| {
                let (est, nord) = ((k % COTE_VUE) as f64 - demi, (k / COTE_VUE) as f64 - demi);
                300.0 + 0.05 * est + 0.08 * nord + 0.01 * est * est
            })
            .collect();
        Grille::nouvelle(COTE_VUE, altitudes).expect("grille")
    }

    /// Pose d'une photo de hauteur `hauteur` posée à (`est`, `nord`) sur le relief (ou sur un sol plat sans niveau),
    /// caméra penchée de `avant` et `droite` degrés, d'écart-type d'inclinaison `sigma`.
    fn pose_sur(
        sol: Option<&Grille>,
        (est, nord): (f64, f64),
        hauteur: f64,
        (avant, droite): (f64, f64),
        sigma: f64,
    ) -> PoseDessus {
        PoseDessus {
            hauteur,
            verticale_vraie: verticale_depuis_composantes(avant, droite, 0.0),
            sigma_inclinaison: SigmaInclinaison::egale(sigma),
            niveau_sol: sol.map(|grille| grille.altitude(est, nord)),
            sol_plat: sol.is_none().then_some(RaisonSolPlat::Case),
            ..pose(None, None)
        }
    }

    /// Photos d'essai : l'affichée et ses voisines (à 5 m derrière et devant) ; chaque photo a son contour.
    struct Scene {
        poses: [PoseDessus; 3],
        contours: [Contour; 3],
        positions: [PointLocal; 3],
        sol: Option<Grille>,
    }

    impl Scene {
        fn nouvelle(avec_relief: bool, contour: Contour, penchee: bool) -> Self {
            let sol = avec_relief.then(relief);
            let positions = [point(0.0, 0.0), point(0.3, -5.0), point(-0.2, 5.5)];
            let inclinaisons = if penchee {
                [(2.5, -1.5), (-1.0, 3.0), (1.5, 2.0)]
            } else {
                [(0.0, 0.0); 3]
            };
            let hauteurs = [1.9, 1.9, 1.9];
            let sigmas = [0.5, 0.6, 0.4];
            let poses = std::array::from_fn(|k| {
                let p = positions[k];
                pose_sur(
                    sol.as_ref(),
                    (p.est, p.nord),
                    hauteurs[k],
                    inclinaisons[k],
                    sigmas[k],
                )
            });
            Self {
                poses,
                contours: [contour; 3],
                positions,
                sol,
            }
        }

        fn voisines(&self) -> Vec<PhotoDessus<'_>> {
            (1..3)
                .map(|k| {
                    PhotoDessus::nouvelle(self.positions[k], &self.poses[k], &self.contours[k])
                })
                .collect()
        }
    }

    fn uni(couleur: [u8; 3]) -> Arc<Image> {
        image(64, 32, move |_, _| couleur)
    }

    fn images_unies() -> (Arc<Image>, Vec<Arc<Image>>) {
        (uni(COULEURS[0]), vec![uni(COULEURS[1]), uni(COULEURS[2])])
    }

    /// Point du sol (mètres depuis la photo affichée) au centre du pixel (`x`, `y`) du cadre vers le nord.
    fn point_du_pixel(x: u32, y: u32) -> PointLocal {
        point(
            (f64::from(x) + 0.5) / f64::from(LARGEUR) * 16.0 - 8.0,
            15.0 - (f64::from(y) + 0.5) / f64::from(HAUTEUR) * 30.0,
        )
    }

    /// Compare, à moins de 9 m de la photo affichée (opaque, pas encore grisé), la couleur de chaque pixel à la photo
    /// que désigne `Photos::source`, sauf dans une bande de 12 cm de part et d'autre d'une frontière entre sources.
    /// Retourne combien de pixels ont été comparés pour chaque source (affichée, précédente, suivante).
    fn comparer_aux_sources(
        peripherique: &(wgpu::Device, wgpu::Queue),
        photos: &Photos,
        etiquette: &str,
    ) -> [usize; 3] {
        let pixels = rendre_photos(peripherique, photos, images_unies());
        let numero = |source: Source| match source {
            Source::Affichee => 0,
            Source::Voisine(rang) => 1 + rang,
        };
        let mut comptes = [0; 3];
        for y in 0..HAUTEUR {
            for x in 0..LARGEUR {
                let centre = point_du_pixel(x, y);
                if centre.est.hypot(centre.nord) > 9.0 {
                    continue;
                }
                let source = photos.source(centre);
                let stable = [(0.12, 0.0), (-0.12, 0.0), (0.0, 0.12), (0.0, -0.12)]
                    .into_iter()
                    .all(|(de, dn)| {
                        photos.source(point(centre.est + de, centre.nord + dn)) == source
                    });
                if !stable {
                    continue;
                }
                let [r, g, b] = COULEURS[numero(source)];
                let obtenu = pixel_a(&pixels, centre.nord, centre.est);
                assert!(
                    proche(obtenu, [r, g, b, 255], 3),
                    "{etiquette} : ({}, {}) devrait venir de {source:?} : {obtenu:?} au lieu de {:?}",
                    centre.est,
                    centre.nord,
                    [r, g, b, 255]
                );
                comptes[numero(source)] += 1;
            }
        }
        comptes
    }

    #[test]
    fn la_couleur_de_chaque_pixel_designe_la_photo_que_choisit_la_regle_du_coeur() {
        let Some(peripherique) = peripherique_ou_arret() else {
            return;
        };
        for (relief, contour, penchee) in [
            (false, Contour::Releve(&CLIO_5_BLANCHE), false),
            (false, Contour::Ellipse, false),
            (true, Contour::Releve(&CLIO_5_BLANCHE), true),
            (true, Contour::Ellipse, true),
            (false, Contour::Releve(&CLIO_5_BLANCHE), true),
        ] {
            let scene = Scene::nouvelle(relief, contour, penchee);
            let voisines = scene.voisines();
            let photos = Photos {
                affichee: PhotoDessus::nouvelle(
                    scene.positions[0],
                    &scene.poses[0],
                    &scene.contours[0],
                ),
                voisines: &voisines,
                sol: scene.sol.as_ref(),
            };
            let etiquette = format!("relief {relief}, {contour:?}, penchée {penchee}");
            let comptes = comparer_aux_sources(&peripherique, &photos, &etiquette);
            assert!(
                comptes.iter().all(|&n| n > 20),
                "{etiquette} : les trois photos doivent paraître, comptes {comptes:?}"
            );
        }
    }

    #[test]
    fn sol_cache_par_toutes_les_photos_la_photo_affichee_reste() {
        let Some(peripherique) = peripherique_ou_arret() else {
            return;
        };
        // Trois véhicules l'un sur l'autre : l'ellipse de chacun couvre le centre
        let contour = Contour::Ellipse;
        let poses = [pose(None, None); 3];
        let voisines = [
            PhotoDessus::nouvelle(point(0.0, 0.5), &poses[1], &contour),
            PhotoDessus::nouvelle(point(0.0, -0.5), &poses[2], &contour),
        ];
        let photos = Photos {
            affichee: PhotoDessus::nouvelle(point(0.0, 0.0), &poses[0], &contour),
            voisines: &voisines,
            sol: None,
        };
        assert_eq!(photos.source(point(0.0, 0.0)), Source::Affichee);
        let pixels = rendre_photos(&peripherique, &photos, images_unies());
        let [r, g, b] = COULEURS[0];
        for (le_long, en_travers) in [(0.0, 0.0), (1.0, 0.5), (-1.0, -0.5), (0.5, -1.0)] {
            let obtenu = pixel_a(&pixels, le_long, en_travers);
            assert!(
                proche(obtenu, [r, g, b, 255], 3),
                "({le_long}, {en_travers}) : {obtenu:?}, la photo affichée reste"
            );
        }
        comparer_aux_sources(&peripherique, &photos, "sol caché partout");
    }

    #[test]
    fn sans_voisine_le_contour_de_la_photo_affichee_ne_change_rien() {
        let Some(peripherique) = peripherique_ou_arret() else {
            return;
        };
        let pose = pose(Some(RaisonSolPlat::Case), None);
        let rendre_avec = |contour: Contour| {
            let photos = Photos {
                affichee: PhotoDessus::nouvelle(point(0.0, 0.0), &pose, &contour),
                voisines: &[],
                sol: None,
            };
            let bandes = image(1024, 512, |x, _| BANDES[(x / 128) as usize]);
            rendre_photos(&peripherique, &photos, (bandes, Vec::new()))
        };
        let relevee = rendre_avec(Contour::Releve(&CLIO_5_BLANCHE));
        assert_eq!(relevee, rendre_avec(Contour::Ellipse));
        assert_eq!(relevee, rendre_les_bandes(&peripherique, &pose, None));
        // Le véhicule n'est pas masqué : sous la caméra, la couleur de la bande du point
        let [r, g, b] = bande_du_point(1.0, 0.5);
        assert!(proche(pixel_a(&relevee, 1.0, 0.5), [r, g, b, 255], 2));
    }

    /// Damier de 1 m sur le sol, vu de la caméra de hauteur `hauteur` posée en `camera` (cap nord, niveau) : panorama
    /// équirectangulaire de 2048 × 1024 pixels.
    fn panorama_du_damier(camera: PointLocal, hauteur: f64) -> Arc<Image> {
        image(2048, 1024, move |x, y| {
            let lacet = ((f64::from(x) + 0.5) / 2048.0 - 0.5) * std::f64::consts::TAU;
            let tangage = (0.5 - (f64::from(y) + 0.5) / 1024.0) * std::f64::consts::PI;
            if tangage > -0.01 {
                return [0, 0, 0];
            }
            let portee = hauteur / -tangage.sin();
            let est = camera.est + portee * lacet.sin() * tangage.cos();
            let nord = camera.nord + portee * lacet.cos() * tangage.cos();
            damier(est, nord)
        })
    }

    fn damier(est: f64, nord: f64) -> [u8; 3] {
        if (est.floor() + nord.floor()).rem_euclid(2.0) < 0.5 {
            [250, 250, 20]
        } else {
            [20, 20, 250]
        }
    }

    #[test]
    fn un_motif_du_sol_est_bien_place_vu_depuis_la_camera_decalee_de_la_voisine() {
        let Some(peripherique) = peripherique_ou_arret() else {
            return;
        };
        let contour = Contour::Ellipse;
        let pose_affichee = pose(Some(RaisonSolPlat::Case), None);
        let position = point(0.0, -5.0);
        let pose_voisine = pose(Some(RaisonSolPlat::Case), None);
        let voisines = [PhotoDessus::nouvelle(position, &pose_voisine, &contour)];
        let photos = Photos {
            affichee: PhotoDessus::nouvelle(point(0.0, 0.0), &pose_affichee, &contour),
            voisines: &voisines,
            sol: None,
        };
        let images = (
            uni(COULEURS[0]),
            vec![panorama_du_damier(position, HAUTEUR_CAMERA)],
        );
        let pixels = rendre_photos(&peripherique, &photos, images);
        let mut comparees = 0;
        for y in 0..HAUTEUR {
            for x in 0..LARGEUR {
                let centre = point_du_pixel(x, y);
                let loin_des_bords = |v: f64| (v - v.round()).abs() > 0.3;
                if photos.source(centre) != Source::Voisine(0)
                    || centre.nord > 3.5
                    || !loin_des_bords(centre.est)
                    || !loin_des_bords(centre.nord)
                {
                    continue;
                }
                let [r, g, b] = damier(centre.est, centre.nord);
                let obtenu = pixel_a(&pixels, centre.nord, centre.est);
                assert!(
                    proche(obtenu, [r, g, b, 255], 12),
                    "({}, {}) : {obtenu:?} au lieu de {:?}",
                    centre.est,
                    centre.nord,
                    [r, g, b, 255]
                );
                comparees += 1;
            }
        }
        assert!(comparees > 100, "{comparees} pixels comparés");
    }

    #[test]
    fn la_taille_de_l_uniforme_tient_dans_la_voie_gl() {
        assert_eq!(size_of::<UniformeDessus>() % 16, 0);
        assert!(size_of::<UniformeDessus>() <= 16 * 1024);
    }
}
