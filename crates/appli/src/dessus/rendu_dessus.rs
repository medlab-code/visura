// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Rendu hors écran de la vue du dessus (`dessus.wgsl`) : le sol autour de la caméra lu dans le panorama de la
//! visionneuse, dessiné une seule fois par changement dans une texture que la carte affiche (texture native d'egui).
//! « Véhicule masqué » : une seule passe, avec un tampon de profondeur, dessine la photo affichée puis chaque voisine
//! (un panorama et un uniforme par photo) ; le shader choisit la photo de chaque point comme `choisir_source`. Avec des
//! voisines, la teinte (`teinte.rs`) est calculée avant, dans le même encodeur, et lue par le dessin final (groupe 2).
//! Affichage seulement : aucune mesure ne s'appuie dessus. Aucun calcul ici : les poses, le cadre, les matrices, les
//! sommets, la caméra de chaque photo et les coefficients de l'erreur viennent de `coeur::dessus`.

use std::sync::{Arc, mpsc};

use bytemuck::{Pod, Zeroable};
use coeur::dessus::cadre::Cadre;
use coeur::dessus::raccords::deformation::ChampDeformation;
use coeur::dessus::source::{PhotoDessus, Photos};
use coeur::dessus::terrain::{COTE_VUE, Grille, SOMMETS_SOL_PLAT};
use eframe::egui::TextureId;
use eframe::egui_wgpu::{Renderer, wgpu};

use crate::dessus::photo_au_sol::PhotoAuSol;
use crate::dessus::rendu_masque::{EntreesDuMasque, Masque, PanoramaVoisin};
use crate::dessus::teinte::{self, Maillage, PhotoSeule, Teinte};
use crate::photo::panorama::Panorama;
use crate::photo::rendu_photo::{Envoi, creer_uniforme, entree_uniforme};
use crate::photo::table_couches::ENTREES_MAX;
use crate::photo::telechargement::Cote;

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
// Une grille d'écart de teinte par voisine.
const _: () = assert!(DESSINS_MAX == 1 + teinte::VOISINES_MAX);

/// Contenu de l'uniforme de `dessus.wgsl` (voir le shader), un par photo dessinée.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct UniformeDessus {
    cadre: [f32; 4],
    reglages: [f32; 4],
    photos: [PhotoAuSol; 2],
}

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
    /// Champ de déformation légère de chaque voisine (même ordre que `voisines`), ou `None` (affichage seulement).
    pub deformations: Vec<Option<&'a ChampDeformation>>,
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
    disposition_finale: wgpu::BindGroupLayout,
    echantillonneur_final: wgpu::Sampler,
    teinte_nulle: wgpu::TextureView,
    deformation_nulle: wgpu::TextureView,
    /// Teinte des voisines ; `None` si l'adaptateur ne sait pas la calculer (l'image est alors sans teinte).
    teinte: Option<Teinte>,
    /// Groupe 2 sans écart de teinte ni déformation : photo affichée, ou voisine nue.
    sans_teinte: wgpu::BindGroup,
    /// Groupes 2 des voisines gardés tant que les textures de teinte et de déformation ne changent pas.
    groupes_finaux: [Option<GroupeFinalCache>; teinte::VOISINES_MAX],
    /// Panorama de chaque voisine (précédente, suivante) : présent tant qu'elle sert.
    panoramas: [Option<Panorama>; 2],
    /// Texture et dernier contenu du champ de déformation de chaque voisine (`Rg8Snorm`).
    deformations: [Option<DeformationGpu>; 2],
    prochaine_generation: u64,
    /// Un uniforme par photo dessinée : la photo affichée, puis ses voisines.
    dessins: [DessinGpu; DESSINS_MAX],
    sommets: wgpu::Buffer,
    indices_maillage: wgpu::Buffer,
    nombre_indices_maillage: u32,
    indices_sol_plat: wgpu::Buffer,
    cible: Option<Cible>,
}

/// Groupe 2 en cache pour une voisine, identifié par la génération des textures de teinte et de déformation.
struct GroupeFinalCache {
    teinte: Option<u64>,
    deformation: Option<u64>,
    groupe: wgpu::BindGroup,
}

/// Texture et contenu mémorisé d'un champ de déformation envoyé au GPU.
struct DeformationGpu {
    texture: wgpu::Texture,
    vue: wgpu::TextureView,
    donnees: Vec<[i8; 2]>,
    generation: u64,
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

/// Tampon d'indices rempli sans `mapped_at_creation` (évite une panique si le pilote refuse de mapper le tampon).
fn tampon_d_indices(device: &wgpu::Device, queue: &wgpu::Queue, indices: &[u16]) -> wgpu::Buffer {
    let tampon = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("dessus : indices"),
        size: size_of_val(indices) as u64,
        usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&tampon, 0, bytemuck::cast_slice(indices));
    tampon
}

fn creer_texture_deformation(device: &wgpu::Device, cote: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("dessus : déformation"),
        size: wgpu::Extent3d {
            width: cote,
            height: cote,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rg8Snorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

fn ecrire_texture_deformation(
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    cote: u32,
    donnees: &[[i8; 2]],
) {
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        bytemuck::cast_slice(donnees),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(cote * 2),
            rows_per_image: Some(cote),
        },
        wgpu::Extent3d {
            width: cote,
            height: cote,
            depth_or_array_layers: 1,
        },
    );
}

fn creer_deformation_nulle(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
    let texture = creer_texture_deformation(device, 1);
    ecrire_texture_deformation(queue, &texture, 1, &[[0_i8, 0_i8]]);
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

/// Où un pipeline dessine : l'image finale (avec profondeur) ou une grille de la teinte (une photo seule).
#[derive(Clone, Copy)]
enum Sortie {
    Ecran,
    GrilleDeTeinte,
}

/// Pipeline de `dessus.wgsl` : `fs_main` vers l'image (profondeur écrite par le shader : plus petite gagne, effacée à 1)
/// ou `fs_seul` vers une grille de la teinte (sans profondeur).
fn creer_pipeline(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    agencement: &wgpu::PipelineLayout,
    sortie: Sortie,
) -> wgpu::RenderPipeline {
    let (fragment, format, profondeur) = match sortie {
        Sortie::Ecran => (
            "fs_main",
            FORMAT_CIBLE,
            Some(wgpu::DepthStencilState {
                format: FORMAT_PROFONDEUR,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
        ),
        Sortie::GrilleDeTeinte => ("fs_seul", teinte::FORMAT, None),
    };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(fragment),
        layout: Some(agencement),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("vs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: size_of::<[f32; 3]>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![0 => Float32x3],
            })],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: profondeur,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(fragment),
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
    // Parité avec `dessus.wgsl` (`DEMI_EMPRISE_DEFORMATION` et `DEPLACEMENT_MAX`).
    const _: () = assert!(coeur::dessus::raccords::deformation::DEMI_EMPRISE == 15.0);
    const _: () = assert!(coeur::dessus::raccords::deformation::DEPLACEMENT_MAX == 0.15);
    UniformeDessus {
        cadre: [
            sin_axe as f32,
            cos_axe as f32,
            cadre.demi_long as f32,
            cadre.demi_large as f32,
        ],
        reglages: [PORTEE, 0.0, DISTANCE_SURE, ECHANTILLONS_PAR_COTE],
        photos: [
            PhotoAuSol::nouvelle(photos, photo, voisine, masque),
            PhotoAuSol::nouvelle(photos, &photos.affichee, false, masque),
        ],
    }
}

impl RenduDessus {
    /// Prépare le rendu ; `disposition_panorama` est celle du groupe 0 de `RenduPhoto` (voir
    /// [`crate::photo::rendu_photo::RenduPhoto::disposition_panorama`]). `teinte_permise` : l'adaptateur sait calculer la
    /// teinte des voisines ([`teinte::adaptateur_sait_la_teinte`]), sinon l'image est celle sans teinte.
    pub fn new(
        device: &wgpu::Device,
        disposition_panorama: &wgpu::BindGroupLayout,
        teinte_permise: bool,
        queue: &wgpu::Queue,
    ) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("dessus"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("../photo/panorama.wgsl"),
                    include_str!("photo_au_sol.wgsl"),
                    include_str!("dessus.wgsl")
                )
                .into(),
            ),
        });
        let disposition = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("dessus"),
            entries: &[entree_uniforme(
                0,
                wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
            )],
        });
        let disposition_finale = teinte::disposition_finale(device);
        let agencement = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("dessus"),
            bind_group_layouts: &[
                Some(disposition_panorama),
                Some(&disposition),
                Some(&disposition_finale),
            ],
            immediate_size: 0,
        });
        let pipeline = creer_pipeline(device, &module, &agencement, Sortie::Ecran);
        let teinte = teinte_permise.then(|| {
            let agencement_seul = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("dessus : photo seule"),
                bind_group_layouts: &[Some(disposition_panorama), Some(&disposition)],
                immediate_size: 0,
            });
            let pipeline_seul =
                creer_pipeline(device, &module, &agencement_seul, Sortie::GrilleDeTeinte);
            Teinte::new(device, pipeline_seul)
        });
        let echantillonneur_final = teinte::echantillonneur(device);
        let teinte_nulle = teinte::texture_nulle(device);
        let deformation_nulle = creer_deformation_nulle(device, queue);
        let sans_teinte = teinte::groupe_final(
            device,
            &disposition_finale,
            &teinte_nulle,
            &echantillonneur_final,
            &deformation_nulle,
        );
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
            disposition_finale,
            echantillonneur_final,
            teinte_nulle,
            deformation_nulle,
            teinte,
            sans_teinte,
            groupes_finaux: [const { None }; teinte::VOISINES_MAX],
            panoramas: [None, None],
            deformations: [None, None],
            prochaine_generation: 1,
            dessins,
            sommets,
            nombre_indices_maillage: indices_maillage.len() as u32,
            indices_maillage: tampon_d_indices(device, queue, &indices_maillage),
            // Deux triangles sur les quatre coins du sol plat : (0, 1, 2) et (1, 3, 2)
            indices_sol_plat: tampon_d_indices(device, queue, &[0, 1, 2, 1, 3, 2]),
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

    /// Libère les panoramas et champs de déformation des voisines qui ne servent plus : ceux dont le côté n'est pas
    /// dans `gardees`.
    pub fn liberer_sauf(&mut self, gardees: &[Cote]) {
        for cote in [Cote::Precedente, Cote::Suivante] {
            if !gardees.contains(&cote) {
                self.panoramas[rang(cote)] = None;
                self.deformations[rang(cote)] = None;
            }
        }
        if let Some(teinte) = &mut self.teinte
            && self.panoramas.iter().all(Option::is_none)
        {
            teinte.liberer();
        }
    }

    /// Cible de la taille du cadre, avec son tampon de profondeur, créée ou recréée si la taille change. Vrai si elle est
    /// neuve : elle est alors à enregistrer de nouveau auprès d'egui.
    fn preparer_la_cible(&mut self, device: &wgpu::Device, cadre: &Cadre) -> bool {
        let (largeur, hauteur) = (cadre.largeur_px, cadre.hauteur_px);
        let limite = device.limits().max_texture_dimension_2d;
        if largeur == 0 || hauteur == 0 || largeur > limite || hauteur > limite {
            return false;
        }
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
        let (largeur, hauteur) = (entrees.cadre.largeur_px, entrees.cadre.hauteur_px);
        let limite = device.limits().max_texture_dimension_2d;
        if largeur == 0 || hauteur == 0 || largeur > limite || hauteur > limite {
            return neuve;
        }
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
            .take(teinte::VOISINES_MAX)
            .enumerate()
        {
            let slot = rang(*cote);
            let Some(panorama) = &mut self.panoramas[slot] else {
                continue;
            };
            panorama.ecrire_si_change(queue, table);
            ecrire_uniforme(1 + k, photo, true);
            let deformation_gen = match entrees.deformations.get(k).copied().flatten() {
                Some(champ) => {
                    let cote_tex = champ.cote as u32;
                    let donnees = champ.vers_snorm8();
                    let gpu = match self.deformations[slot].take() {
                        Some(mut existant)
                            if existant.texture.width() == cote_tex
                                && existant.texture.height() == cote_tex =>
                        {
                            if existant.donnees != donnees {
                                ecrire_texture_deformation(
                                    queue,
                                    &existant.texture,
                                    cote_tex,
                                    &donnees,
                                );
                                existant.donnees = donnees;
                            }
                            existant
                        }
                        _ => {
                            let texture = creer_texture_deformation(device, cote_tex);
                            ecrire_texture_deformation(queue, &texture, cote_tex, &donnees);
                            let vue = texture.create_view(&wgpu::TextureViewDescriptor::default());
                            let generation = self.prochaine_generation;
                            self.prochaine_generation = self.prochaine_generation.wrapping_add(1);
                            DeformationGpu {
                                texture,
                                vue,
                                donnees,
                                generation,
                            }
                        }
                    };
                    let generation = gpu.generation;
                    self.deformations[slot] = Some(gpu);
                    Some(generation)
                }
                None => None,
            };
            voisines.push((1 + k, slot, deformation_gen));
        }
        if !voisines.is_empty()
            && let Some(teinte) = &mut self.teinte
        {
            teinte.preparer(device, entrees.cadre);
        }
        let teinte_active = self.teinte.as_ref().filter(|_| !voisines.is_empty());
        for &(rang, slot, deformation_gen) in &voisines {
            let vue_teinte = teinte_active.and_then(|t| t.vue_ecart(rang - 1));
            let teinte_gen = vue_teinte.and(teinte_active.map(Teinte::generation));
            if teinte_gen.is_none() && deformation_gen.is_none() {
                self.groupes_finaux[rang - 1] = None;
                continue;
            }
            let deja = self.groupes_finaux[rang - 1]
                .as_ref()
                .is_some_and(|c| c.teinte == teinte_gen && c.deformation == deformation_gen);
            if !deja {
                let vue_deformation = deformation_gen
                    .and_then(|_| self.deformations[slot].as_ref().map(|d| &d.vue))
                    .unwrap_or(&self.deformation_nulle);
                let groupe = teinte::groupe_final(
                    device,
                    &self.disposition_finale,
                    vue_teinte.unwrap_or(&self.teinte_nulle),
                    &self.echantillonneur_final,
                    vue_deformation,
                );
                self.groupes_finaux[rang - 1] = Some(GroupeFinalCache {
                    teinte: teinte_gen,
                    deformation: deformation_gen,
                    groupe,
                });
            }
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
        let teinte = self.teinte.as_ref().filter(|_| !voisines.is_empty());
        if let Some(teinte) = teinte {
            let photos_seules: Vec<PhotoSeule> =
                std::iter::once((0, panorama))
                    .chain(voisines.iter().filter_map(|&(rang, slot, _)| {
                        Some((rang, self.panoramas[slot].as_ref()?))
                    }))
                    .map(|(rang, panorama)| PhotoSeule {
                        rang,
                        panorama: panorama.groupe(),
                        dessin: &self.dessins[rang].groupe,
                    })
                    .collect();
            let maillage = Maillage {
                sommets: &self.sommets,
                indices,
                nombre,
            };
            teinte.calculer(
                &mut encodeur,
                queue,
                entrees.cadre,
                &photos_seules,
                &maillage,
            );
        }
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
            passe.set_bind_group(2, &self.sans_teinte, &[]);
            passe.draw_indexed(0..nombre, 0, 0..1);
            for &(rang, slot, _) in &voisines {
                let Some(panorama) = &self.panoramas[slot] else {
                    continue;
                };
                let groupe_final = self.groupes_finaux[rang - 1]
                    .as_ref()
                    .map_or(&self.sans_teinte, |c| &c.groupe);
                passe.set_bind_group(0, panorama.groupe(), &[]);
                passe.set_bind_group(1, &self.dessins[rang].groupe, &[]);
                passe.set_bind_group(2, groupe_final, &[]);
                passe.draw_indexed(0..nombre, 0, 0..1);
            }
        }
        queue.submit([encodeur.finish()]);
        neuve
    }

    /// De quoi masquer le véhicule dans la visionneuse, sans rendre la vue du dessus. Voir [`Masque::nouveau`]. Les
    /// tables des tuiles HD sont écrites ici : la visionneuse les lit dès cette image, même vue du dessus éteinte.
    pub fn masque_de_la_visionneuse(
        &mut self,
        queue: &wgpu::Queue,
        entrees: &EntreesDuMasque,
    ) -> Option<Masque> {
        let panoramas = entrees
            .tables
            .iter()
            .map(|(cote, table)| {
                let panorama = self.panoramas[rang(*cote)].as_mut()?;
                panorama.ecrire_si_change(queue, table);
                Some(PanoramaVoisin {
                    groupe: panorama.groupe().clone(),
                    table: *table,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        Masque::nouveau(
            &entrees.sous_le_vehicule(),
            Arc::clone(&entrees.nappe),
            entrees.accords,
            panoramas,
        )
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

    /// Copie, dans un tampon, la texture du dernier rendu (celle que la carte affiche) : la copie est mise en file tout
    /// de suite, avant tout nouveau rendu, et sa lecture se fait plus tard, ailleurs que sur le fil de l'interface.
    pub fn copier_l_image(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<CopieImage, String> {
        let cible = self.cible.as_ref().ok_or("Aucune vue du dessus rendue")?;
        copier_texture(device, queue, &cible.texture)
    }
}

/// Texture copiée dans un tampon lisible par le processeur, lignes comprises avec leur remplissage.
pub struct CopieImage {
    device: wgpu::Device,
    tampon: wgpu::Buffer,
    largeur: u32,
    hauteur: u32,
    octets_par_ligne: u32,
}

impl CopieImage {
    pub fn taille(&self) -> (u32, u32) {
        (self.largeur, self.hauteur)
    }

    /// Octets RGBA de l'image, ligne par ligne depuis le haut, sans remplissage. Attend la carte graphique : à appeler
    /// ailleurs que sur le fil de l'interface.
    pub fn lire(self) -> Result<Vec<u8>, String> {
        let (envoi, reception) = mpsc::channel();
        self.tampon
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |resultat| {
                // Sans récepteur, la lecture est abandonnée : rien à faire.
                let _ = envoi.send(resultat);
            });
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| format!("Attente de la carte graphique impossible : {e}"))?;
        reception
            .recv()
            .map_err(|e| format!("Lecture de l'image impossible : {e}"))?
            .map_err(|e| format!("Lecture de l'image impossible : {e}"))?;
        let brut = self
            .tampon
            .slice(..)
            .get_mapped_range()
            .map_err(|e| format!("Lecture de l'image impossible : {e}"))?;
        Ok(sans_remplissage(
            &brut,
            self.largeur,
            self.hauteur,
            self.octets_par_ligne,
        ))
    }
}

/// Octets d'une ligne dans le tampon : 4 octets par pixel, remplis jusqu'au multiple de l'alignement exigé par la copie.
fn octets_par_ligne_remplis(largeur: u32) -> u32 {
    (4 * largeur).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
}

/// Copie `texture` (RGBA 8 bits) dans un tampon et la met en file de la carte graphique ; erreur si le tampon dépasse la
/// taille permise par la carte (une image de 4 096 × 4 096 pixels fait 64 Mio).
pub fn copier_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
) -> Result<CopieImage, String> {
    let (largeur, hauteur) = (texture.width(), texture.height());
    let octets_par_ligne = octets_par_ligne_remplis(largeur);
    let taille = u64::from(octets_par_ligne) * u64::from(hauteur);
    if taille > device.limits().max_buffer_size {
        return Err(format!(
            "Image de {largeur} × {hauteur} pixels trop grande pour la carte graphique"
        ));
    }
    let tampon = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("lecture d'une texture"),
        size: taille,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encodeur = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    encodeur.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &tampon,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(octets_par_ligne),
                rows_per_image: Some(hauteur),
            },
        },
        wgpu::Extent3d {
            width: largeur,
            height: hauteur,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([encodeur.finish()]);
    Ok(CopieImage {
        device: device.clone(),
        tampon,
        largeur,
        hauteur,
        octets_par_ligne,
    })
}

/// Octets de l'image sans le remplissage qui termine chaque ligne du tampon.
fn sans_remplissage(brut: &[u8], largeur: u32, hauteur: u32, octets_par_ligne: u32) -> Vec<u8> {
    let utiles = 4 * largeur as usize;
    brut.chunks_exact(octets_par_ligne as usize)
        .take(hauteur as usize)
        .flat_map(|ligne| &ligne[..utiles])
        .copied()
        .collect()
}

/// Essais : rendu hors écran, relu sur le processeur.
#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use coeur::dessus::cadre::cadre;
    use coeur::dessus::contour::{CAPTUR, CLIO_5_BLANCHE, Contour};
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
    use crate::photo::panorama::creer_disposition;
    use crate::photo::rendu_photo::Image;
    use crate::photo::rendu_photo::hors_ecran::{image, peripherique, peripherique_avec};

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

    /// Le rendu et les panoramas d'une scène d'essai.
    struct Montage {
        panorama: Panorama,
        rendu: RenduDessus,
        tables_voisines: Vec<(Cote, [i32; ENTREES_MAX])>,
    }

    /// Un panorama pour la photo affichée et un par voisine (précédente, puis suivante) ; `teinte` : le rendu calcule
    /// la teinte des voisines.
    fn monter(
        (device, queue): &(wgpu::Device, wgpu::Queue),
        images: (Arc<Image>, Vec<Arc<Image>>),
        teinte: bool,
    ) -> Montage {
        let disposition = creer_disposition(device);
        let mut panorama = Panorama::new(device, &disposition);
        for envoi in envois_de(images.0) {
            panorama.appliquer(device, queue, envoi);
        }
        let mut rendu = RenduDessus::new(device, &disposition, teinte, queue);
        let cotes = [Cote::Precedente, Cote::Suivante];
        let mut tables_voisines = Vec::new();
        for (cote, base) in cotes.into_iter().zip(images.1) {
            rendu.appliquer_aux_voisines(device, queue, cote, envois_de(base));
            tables_voisines.push((cote, SANS_TABLE));
        }
        Montage {
            panorama,
            rendu,
            tables_voisines,
        }
    }

    fn entrees_de<'a>(photos: &Photos<'a>, cadre: &'a Cadre, montage: &Montage) -> Entrees<'a> {
        Entrees {
            affichee: photos.affichee,
            voisines: photos.voisines.to_vec(),
            sol: photos.sol,
            cadre,
            table: &SANS_TABLE,
            tables_voisines: montage.tables_voisines.clone(),
            deformations: Vec::new(),
        }
    }

    /// Dessine `photos` dans le cadre `cadre` : pixels rendus et rendu, pour relecture. Rend deux fois (même taille :
    /// même texture).
    fn rendre_scene(
        peripherique: &(wgpu::Device, wgpu::Queue),
        photos: &Photos,
        images: (Arc<Image>, Vec<Arc<Image>>),
        cadre: &Cadre,
        teinte: bool,
    ) -> (Vec<[u8; 4]>, Montage) {
        let (device, queue) = peripherique;
        let mut montage = monter(peripherique, images, teinte);
        let entrees = entrees_de(photos, cadre, &montage);
        assert!(
            montage
                .rendu
                .rendre(device, queue, &montage.panorama, &entrees),
            "texture neuve"
        );
        assert!(
            !montage
                .rendu
                .rendre(device, queue, &montage.panorama, &entrees),
            "même taille : même texture"
        );
        let pixels = lire(
            peripherique,
            &montage.rendu.cible.as_ref().expect("cible").texture,
        );
        (pixels, montage)
    }

    /// Dessine `photos` sans teinte, dans le cadre d'essai vers le nord.
    fn rendre_photos(
        peripherique: &(wgpu::Device, wgpu::Queue),
        photos: &Photos,
        images: (Arc<Image>, Vec<Arc<Image>>),
    ) -> Vec<[u8; 4]> {
        rendre_scene(peripherique, photos, images, &cadre_d_essai(), false).0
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
        let octets = copier_texture(device, queue, texture)
            .expect("copie de l'image rendue")
            .lire()
            .expect("image lisible");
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
    fn les_lignes_du_tampon_sont_remplies_jusqu_a_256_octets() {
        assert_eq!(octets_par_ligne_remplis(64), 256);
        assert_eq!(octets_par_ligne_remplis(50), 256);
        assert_eq!(octets_par_ligne_remplis(65), 512);
        // Trois pixels de deux lignes : le remplissage (0xEE) disparaît, les octets utiles restent dans l'ordre
        let ligne = |valeur: u8| [[valeur; 12].as_slice(), &[0xEE; 244]].concat();
        let brut = [ligne(1), ligne(2)].concat();
        let attendu = [[1; 12], [2; 12]].concat();
        assert_eq!(sans_remplissage(&brut, 3, 2, 256), attendu);
    }

    #[test]
    fn une_texture_de_50_pixels_de_large_est_relue_sans_remplissage() {
        let Some((device, queue)) = peripherique_ou_arret() else {
            return;
        };
        let (largeur, hauteur) = (50_u32, 3_u32);
        let octets: Vec<u8> = (0..largeur * hauteur * 4).map(|k| (k * 7) as u8).collect();
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("essai"),
            size: wgpu::Extent3d {
                width: largeur,
                height: hauteur,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT_CIBLE,
            usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        queue.write_texture(
            texture.as_image_copy(),
            &octets,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * largeur),
                rows_per_image: Some(hauteur),
            },
            texture.size(),
        );
        let copie = copier_texture(&device, &queue, &texture).expect("copie");
        assert_eq!(copie.taille(), (largeur, hauteur));
        assert_eq!(copie.lire().expect("lecture"), octets);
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
    fn le_nadir_ne_reste_pas_ou_les_deux_voisines_mordent_sur_leur_marge() {
        let Some(peripherique) = peripherique_ou_arret() else {
            return;
        };
        let scene = Scene {
            positions: [point(0.0, 0.0), point(0.0, -4.5), point(0.0, 4.5)],
            ..Scene::nouvelle(false, Contour::Releve(&CAPTUR), false)
        };
        let voisines = scene.voisines();
        let photos = photos_de(&scene, &voisines);
        let milieu = point(0.0, 0.0);
        assert!(voisines.iter().all(|v| v.cache(milieu, None)));
        let comptes = comparer_aux_sources(&peripherique, &photos, "bande cachée par toutes");
        assert!(comptes.iter().all(|&n| n > 20), "{comptes:?}");
        let pixels = rendre_photos(&peripherique, &photos, images_unies());
        let [r, v, b] = COULEURS[0];
        assert!(
            !proche(pixel_a(&pixels, 0.0, 0.0), [r, v, b, 255], 3),
            "le nadir"
        );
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

    /// Panorama équirectangulaire de 2048 × 1024 pixels d'un sol plat dont la couleur au point (est, nord) est
    /// `couleur`, vu de la caméra de hauteur `hauteur` posée en `camera` (cap nord, niveau).
    fn panorama_du_sol(
        camera: PointLocal,
        hauteur: f64,
        couleur: impl Fn(f64, f64) -> [u8; 3],
    ) -> Arc<Image> {
        image(2048, 1024, move |x, y| {
            let lacet = ((f64::from(x) + 0.5) / 2048.0 - 0.5) * std::f64::consts::TAU;
            let tangage = (0.5 - (f64::from(y) + 0.5) / 1024.0) * std::f64::consts::PI;
            if tangage > -0.01 {
                return [0, 0, 0];
            }
            let portee = hauteur / -tangage.sin();
            let est = camera.est + portee * lacet.sin() * tangage.cos();
            let nord = camera.nord + portee * lacet.cos() * tangage.cos();
            couleur(est, nord)
        })
    }

    /// Damier de 1 m sur le sol.
    fn panorama_du_damier(camera: PointLocal, hauteur: f64) -> Arc<Image> {
        panorama_du_sol(camera, hauteur, damier)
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

    // --- Teinte des voisines (D3c) ---

    /// Photos d'une scène d'essai : la photo affichée et ses voisines.
    fn photos_de<'a>(scene: &'a Scene, voisines: &'a [PhotoDessus<'a>]) -> Photos<'a> {
        Photos {
            affichee: PhotoDessus::nouvelle(
                scene.positions[0],
                &scene.poses[0],
                &scene.contours[0],
            ),
            voisines,
            sol: scene.sol.as_ref(),
        }
    }

    /// Pixels (x, y) à moins de 9 m de la photo affichée (opaques) dont la source ne change pas à 12 cm près, avec
    /// cette source.
    fn pixels_stables(photos: &Photos) -> Vec<(u32, u32, Source)> {
        let mut stables = Vec::new();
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
                if stable {
                    stables.push((x, y, source));
                }
            }
        }
        stables
    }

    fn pixel(pixels: &[[u8; 4]], x: u32, y: u32) -> [u8; 4] {
        pixels[(y * LARGEUR + x) as usize]
    }

    /// Écart, par canal (niveaux), de la couleur `avec` à la couleur `sans`.
    fn ecart_de_couleur(avec: [u8; 4], sans: [u8; 4]) -> [f64; 3] {
        [0, 1, 2].map(|c| f64::from(avec[c]) - f64::from(sans[c]))
    }

    /// Images unies : la photo affichée, la précédente, la suivante.
    fn unies(couleurs: [[u8; 3]; 3]) -> (Arc<Image>, Vec<Arc<Image>>) {
        (uni(couleurs[0]), vec![uni(couleurs[1]), uni(couleurs[2])])
    }

    /// Écart maximal, par canal, de la couleur des pixels d'une voisine (`rang` 0 ou 1) à `attendu`.
    fn ecart_maximal(
        pixels: &[[u8; 4]],
        stables: &[(u32, u32, Source)],
        rang: usize,
        attendu: [u8; 3],
    ) -> (u8, usize) {
        let mut maximal = 0;
        let mut comptes = 0;
        for &(x, y, _) in stables
            .iter()
            .filter(|(_, _, source)| *source == Source::Voisine(rang))
        {
            let obtenu = pixel(pixels, x, y);
            assert_eq!(obtenu[3], 255, "opaque à ({x}, {y})");
            for canal in 0..3 {
                maximal = maximal.max(obtenu[canal].abs_diff(attendu[canal]));
            }
            comptes += 1;
        }
        (maximal, comptes)
    }

    /// Tolérance des essais de teinte sur des couleurs unies (niveaux sur 255) : l'écart de teinte est un rapport de
    /// sommes pondérées sur des grilles `Rgba16Float` (11 bits de mantisse, soit 0,05 % de la valeur, 0,12 niveau) et
    /// la couleur finale est arrondie à l'octet (0,5 niveau) ; 1 niveau couvre les deux.
    const TOLERANCE_UNIE: u8 = 1;
    /// `PLANCHER` de `teinte.wgsl` et de `dessus.wgsl`, en niveaux.
    const PLANCHER: f64 = 0.02 * 255.0;

    #[test]
    fn une_voisine_plus_claire_prend_la_couleur_de_la_photo_affichee_sous_le_vehicule() {
        let Some(peripherique) = peripherique_ou_arret() else {
            return;
        };
        let scene = Scene::nouvelle(false, Contour::Ellipse, false);
        let voisines = scene.voisines();
        let photos = photos_de(&scene, &voisines);
        let couleurs = [[100, 120, 140], [130, 150, 170], [140, 160, 150]];
        let stables = pixels_stables(&photos);
        let (sans, _) = rendre_scene(
            &peripherique,
            &photos,
            unies(couleurs),
            &cadre_d_essai(),
            false,
        );
        let (avec, _) = rendre_scene(
            &peripherique,
            &photos,
            unies(couleurs),
            &cadre_d_essai(),
            true,
        );
        for rang in 0..2 {
            // Sans teinte : la couleur de la voisine ; avec : celle de la photo affichée
            let (brut, comptes) = ecart_maximal(&sans, &stables, rang, couleurs[1 + rang]);
            assert!(comptes > 20, "voisine {rang} : {comptes} pixels");
            assert_eq!(brut, 0, "voisine {rang} sans teinte");
            let (ecart, _) = ecart_maximal(&avec, &stables, rang, couleurs[0]);
            assert!(
                ecart <= TOLERANCE_UNIE,
                "voisine {rang} : écart de {ecart} niveaux à la photo affichée"
            );
        }
    }

    #[test]
    fn l_ecart_est_signe_par_canal_et_propre_a_chaque_voisine() {
        let Some(peripherique) = peripherique_ou_arret() else {
            return;
        };
        let scene = Scene::nouvelle(false, Contour::Ellipse, false);
        let voisines = scene.voisines();
        let photos = photos_de(&scene, &voisines);
        // Précédente : plus claire en rouge, plus sombre en vert, égale en bleu ; suivante : l'inverse, et d'autres écarts
        let couleurs = [[120, 100, 80], [150, 70, 80], [90, 140, 115]];
        let stables = pixels_stables(&photos);
        let (avec, _) = rendre_scene(
            &peripherique,
            &photos,
            unies(couleurs),
            &cadre_d_essai(),
            true,
        );
        for rang in 0..2 {
            let (ecart, comptes) = ecart_maximal(&avec, &stables, rang, couleurs[0]);
            assert!(comptes > 20, "voisine {rang} : {comptes} pixels");
            assert!(
                ecart <= TOLERANCE_UNIE,
                "voisine {rang} : écart de {ecart} niveaux à la photo affichée"
            );
        }
    }

    #[test]
    fn la_photo_affichee_est_identique_pixel_pour_pixel_avec_et_sans_teinte() {
        let Some(peripherique) = peripherique_ou_arret() else {
            return;
        };
        let scene = Scene::nouvelle(true, Contour::Releve(&CLIO_5_BLANCHE), true);
        let voisines = scene.voisines();
        let photos = photos_de(&scene, &voisines);
        let couleurs = [[120, 100, 80], [180, 70, 80], [60, 200, 115]];
        let (sans, _) = rendre_scene(
            &peripherique,
            &photos,
            unies(couleurs),
            &cadre_d_essai(),
            false,
        );
        let (avec, _) = rendre_scene(
            &peripherique,
            &photos,
            unies(couleurs),
            &cadre_d_essai(),
            true,
        );
        let mut comptes = 0;
        for (x, y, source) in pixels_stables(&photos) {
            if source == Source::Affichee {
                assert_eq!(pixel(&sans, x, y), pixel(&avec, x, y), "({x}, {y})");
                comptes += 1;
            }
        }
        assert!(comptes > 1000, "{comptes} pixels de la photo affichée");
        assert_ne!(sans, avec, "les voisines sont bien corrigées");
    }

    /// Damier de 1 m aux couleurs moyennes, pour que l'écart ajouté ne sature pas.
    fn damier_moyen(est: f64, nord: f64) -> [u8; 3] {
        if (est.floor() + nord.floor()).rem_euclid(2.0) < 0.5 {
            [150, 150, 60]
        } else {
            [60, 60, 150]
        }
    }

    #[test]
    fn le_detail_fin_de_la_voisine_est_garde_seule_la_moyenne_change() {
        let Some(peripherique) = peripherique_ou_arret() else {
            return;
        };
        let scene = Scene::nouvelle(false, Contour::Ellipse, false);
        let voisines = scene.voisines();
        let photos = photos_de(&scene, &voisines);
        let images = (
            uni([130, 110, 90]),
            (1..3)
                .map(|k| panorama_du_sol(scene.positions[k], 1.9, damier_moyen))
                .collect(),
        );
        let (sans, _) = rendre_scene(
            &peripherique,
            &photos,
            images.clone(),
            &cadre_d_essai(),
            false,
        );
        let (avec, _) = rendre_scene(&peripherique, &photos, images, &cadre_d_essai(), true);
        // Rapport (avec sur sans), par canal, sur les cases jaunes et sur les cases bleues, loin des bords de case
        let mut rapports = [[0.0_f64; 3]; 2];
        let mut comptes = [0_usize; 2];
        for (x, y, source) in pixels_stables(&photos) {
            let centre = point_du_pixel(x, y);
            let loin_des_bords = |v: f64| (v - v.round()).abs() > 0.3;
            if matches!(source, Source::Affichee)
                || !loin_des_bords(centre.est)
                || !loin_des_bords(centre.nord)
            {
                continue;
            }
            let jaune = usize::from(damier_moyen(centre.est, centre.nord)[0] > 100);
            let (avec, sans) = (pixel(&avec, x, y), pixel(&sans, x, y));
            for (canal, somme) in rapports[jaune].iter_mut().enumerate() {
                *somme += (f64::from(avec[canal]) + PLANCHER) / (f64::from(sans[canal]) + PLANCHER);
            }
            comptes[jaune] += 1;
        }
        assert!(comptes.iter().all(|&n| n > 100), "{comptes:?}");
        let moyens = [0, 1].map(|c| rapports[c].map(|somme| somme / comptes[c] as f64));
        // Le même rapport sur les deux couleurs de case : le contraste de la voisine est gardé (effacé, les rapports
        // différeraient d'un facteur 2,4), à 3 % près (écart lent : il varie un peu d'une case à l'autre)
        for canal in 0..3 {
            assert!(
                (moyens[0][canal] / moyens[1][canal] - 1.0).abs() < 0.03,
                "canal {canal} : {moyens:?}"
            );
        }
        // Et la moyenne a bien changé : la photo affichée (130, 110, 90) sur la moyenne géométrique du damier (150 et 60)
        let damier = ((150.0 + PLANCHER) * (60.0 + PLANCHER)).sqrt();
        for (canal, niveau) in [130.0, 110.0, 90.0].into_iter().enumerate() {
            let attendu = (niveau + PLANCHER) / damier;
            let moyenne = (moyens[0][canal] + moyens[1][canal]) / 2.0;
            assert!(
                (moyenne / attendu - 1.0).abs() < 0.1,
                "canal {canal} : {moyenne} au lieu de {attendu}"
            );
        }
    }

    /// Valeur d'un flottant de 16 bits (IEEE 754 binary16).
    fn demi_vers_f32(bits: u16) -> f32 {
        let signe = if bits >> 15 == 1 { -1.0 } else { 1.0 };
        let exposant = i32::from((bits >> 10) & 0x1f);
        let mantisse = f32::from(bits & 0x3ff);
        match exposant {
            0 => signe * mantisse * 2.0_f32.powi(-24),
            31 if mantisse == 0.0 => signe * f32::INFINITY,
            31 => f32::NAN,
            _ => signe * (1.0 + mantisse / 1024.0) * 2.0_f32.powi(exposant - 15),
        }
    }

    /// Texels (largeur, hauteur, RGBA ligne par ligne depuis le haut) d'une grille `Rgba16Float` de la teinte.
    fn lire_grille(
        (device, queue): &(wgpu::Device, wgpu::Queue),
        texture: &wgpu::Texture,
    ) -> (u32, u32, Vec<[f32; 4]>) {
        let (largeur, hauteur) = (texture.width(), texture.height());
        let par_ligne = (8 * largeur).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let lecture = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("lecture de la grille"),
            size: u64::from(par_ligne * hauteur),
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
                    bytes_per_row: Some(par_ligne),
                    rows_per_image: Some(hauteur),
                },
            },
            wgpu::Extent3d {
                width: largeur,
                height: hauteur,
                depth_or_array_layers: 1,
            },
        );
        queue.submit([encodeur.finish()]);
        lecture
            .slice(..)
            .map_async(wgpu::MapMode::Read, |resultat| {
                resultat.expect("lecture de la grille");
            });
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("fin de la lecture");
        let octets = lecture
            .slice(..)
            .get_mapped_range()
            .expect("grille lisible");
        let mut texels = Vec::new();
        for ligne in 0..hauteur as usize {
            let debut = ligne * par_ligne as usize;
            let ligne_d_octets = &octets[debut..debut + 8 * largeur as usize];
            for texel in ligne_d_octets.as_chunks::<8>().0 {
                texels.push(std::array::from_fn(|c| {
                    demi_vers_f32(u16::from_le_bytes([texel[2 * c], texel[2 * c + 1]]))
                }));
            }
        }
        (largeur, hauteur, texels)
    }

    fn cadre_oblique(axe: f64) -> Cadre {
        Cadre {
            largeur_px: LARGEUR,
            hauteur_px: HAUTEUR,
            ..cadre(POSITION, axe, false, false)
        }
    }

    #[test]
    fn sans_voisine_la_teinte_permise_ne_change_rien() {
        let Some(peripherique) = peripherique_ou_arret() else {
            return;
        };
        let pose = pose(Some(RaisonSolPlat::Case), None);
        let contour = Contour::Releve(&CLIO_5_BLANCHE);
        let photos = Photos {
            affichee: PhotoDessus::nouvelle(point(0.0, 0.0), &pose, &contour),
            voisines: &[],
            sol: None,
        };
        let bandes = || image(1024, 512, |x, _| BANDES[(x / 128) as usize]);
        let (sans, _) = rendre_scene(
            &peripherique,
            &photos,
            (bandes(), Vec::new()),
            &cadre_d_essai(),
            false,
        );
        let (avec, montage) = rendre_scene(
            &peripherique,
            &photos,
            (bandes(), Vec::new()),
            &cadre_d_essai(),
            true,
        );
        assert_eq!(sans, avec);
        let teinte = montage.rendu.teinte.as_ref().expect("teinte permise");
        assert!(
            teinte.texture_de_l_ecart(0).is_none(),
            "aucune grille sans voisine"
        );
    }

    #[test]
    fn les_grilles_de_la_teinte_sont_liberees_sans_voisine() {
        let Some(peripherique) = peripherique_ou_arret() else {
            return;
        };
        let scene = Scene::nouvelle(false, Contour::Ellipse, false);
        let voisines = scene.voisines();
        let photos = photos_de(&scene, &voisines);
        let (_, mut montage) = rendre_scene(
            &peripherique,
            &photos,
            unies(COULEURS),
            &cadre_d_essai(),
            true,
        );
        let ecart = |montage: &Montage| {
            montage
                .rendu
                .teinte
                .as_ref()
                .and_then(|teinte| teinte.texture_de_l_ecart(0))
                .is_some()
        };
        assert!(ecart(&montage), "grilles créées avec des voisines");
        montage.rendu.liberer_sauf(&[Cote::Precedente]);
        assert!(ecart(&montage), "une voisine est encore tenue");
        montage.rendu.liberer_sauf(&[]);
        assert!(!ecart(&montage), "plus aucune voisine : grilles libérées");
    }

    #[test]
    fn sans_recouvrement_aucune_correction_et_aucune_valeur_aberrante() {
        let Some(peripherique) = peripherique_ou_arret() else {
            return;
        };
        // La voisine est à 31 m : ses 15 m de portée n'atteignent pas les 15 m de la vue autour de la photo affichée
        let positions = [point(0.0, 0.0), point(0.0, -31.0)];
        let poses = [pose(Some(RaisonSolPlat::Case), None); 2];
        let contour = Contour::Ellipse;
        let voisines = [PhotoDessus::nouvelle(positions[1], &poses[1], &contour)];
        let photos = Photos {
            affichee: PhotoDessus::nouvelle(positions[0], &poses[0], &contour),
            voisines: &voisines,
            sol: None,
        };
        let images = || (uni([100, 120, 140]), vec![uni([190, 150, 90])]);
        let (sans, _) = rendre_scene(&peripherique, &photos, images(), &cadre_d_essai(), false);
        let (avec, montage) =
            rendre_scene(&peripherique, &photos, images(), &cadre_d_essai(), true);
        assert_eq!(sans, avec);
        let teinte = montage.rendu.teinte.as_ref().expect("teinte permise");
        let ecart = teinte.texture_de_l_ecart(0).expect("grille de l'écart");
        let (_, _, texels) = lire_grille(&peripherique, ecart);
        assert!(
            texels.iter().all(|t| *t == [0.0; 4]),
            "écart nul partout, sans valeur aberrante"
        );
        let seule = teinte.texture_de_la_photo_seule(1).expect("photo seule");
        let (_, _, texels) = lire_grille(&peripherique, seule);
        assert!(
            texels.iter().all(|t| *t == [0.0; 4]),
            "la voisine ne voit rien du cadre"
        );
    }

    #[test]
    fn l_ecart_est_au_bon_endroit_sur_un_cadre_non_carre_a_axe_oblique() {
        let Some(peripherique) = peripherique_ou_arret() else {
            return;
        };
        let axe: f64 = 35.0;
        let cadre = cadre_oblique(axe);
        let scene = Scene::nouvelle(false, Contour::Ellipse, false);
        let voisines = scene.voisines()[..1].to_vec();
        let photos = photos_de(&scene, &voisines);
        // Un halo plus clair de 60 niveaux sur le sol de la précédente seulement, à 6 m devant et 3 m à droite
        let (sin, cos) = axe.to_radians().sin_cos();
        let (le_long, en_travers) = (6.0, 3.0);
        let halo = point(
            le_long * sin + en_travers * cos,
            le_long * cos - en_travers * sin,
        );
        let images = (
            uni([100, 100, 100]),
            vec![panorama_du_sol(
                scene.positions[1],
                1.9,
                move |est, nord| {
                    let carre = (est - halo.est).powi(2) + (nord - halo.nord).powi(2);
                    let niveau = 100.0 + 60.0 * (-carre / (2.0 * 0.6 * 0.6)).exp();
                    [niveau.round() as u8; 3]
                },
            )],
        );
        let (_, montage) = rendre_scene(&peripherique, &photos, images, &cadre, true);
        let teinte = montage.rendu.teinte.as_ref().expect("teinte permise");
        // La précédente seule : couleur / présence, halo au-dessus de 101 niveaux (1 niveau au-dessus du fond pour
        // écarter l'arrondi 16 bits flottant). Aucun bord du cadre à moins de 4 écarts-types du halo :
        // son centre de gravité est exact.
        let seule = teinte.texture_de_la_photo_seule(1).expect("photo seule");
        let (largeur, hauteur, texels) = lire_grille(&peripherique, seule);
        // 256 cases dans la longueur (30 m), le nombre proportionnel en travers (16 m)
        assert_eq!((largeur, hauteur), (137, 256));
        let halo_seul = centre_de_gravite(&texels, largeur, |t| {
            if t[3] > 0.05 {
                f64::from(t[0] / t[3] - 101.0 / 255.0).max(0.0)
            } else {
                0.0
            }
        });
        assert!(
            (halo_seul.0 - le_long).abs() < 0.1 && (halo_seul.1 - en_travers).abs() < 0.1,
            "halo seul à {halo_seul:?} au lieu de ({le_long}, {en_travers})"
        );
        // L'écart (flou multi-échelles) : négatif, au même endroit ; le bord du cadre, à 5 m, en retranche
        // le bout de la gaussienne large et le centre de gravité s'en écarte de 0,4 m au plus
        let ecart = teinte.texture_de_l_ecart(0).expect("grille de l'écart");
        let (_, _, texels) = lire_grille(&peripherique, ecart);
        let halo_ecart = centre_de_gravite(&texels, largeur, |t| f64::from(-t[0]).max(0.0));
        assert!(
            (halo_ecart.0 - le_long).abs() < 0.4 && (halo_ecart.1 - en_travers).abs() < 0.5,
            "écart à {halo_ecart:?} au lieu de ({le_long}, {en_travers})"
        );
        assert!(
            texels.iter().all(|t| t[0] < 1e-3),
            "la voisine est plus claire : aucun écart positif"
        );
    }

    /// Centre de gravité (mètres le long de l'axe, mètres à droite de l'axe) des poids `poids(texel)` d'une grille qui
    /// couvre le cadre de 30 × 16 m ; `largeur` cases par ligne.
    fn centre_de_gravite(
        texels: &[[f32; 4]],
        largeur: u32,
        poids: impl Fn(&[f32; 4]) -> f64,
    ) -> (f64, f64) {
        let hauteur = texels.len() as u32 / largeur;
        let (mut total, mut long_somme, mut travers_somme) = (0.0, 0.0, 0.0);
        for (k, texel) in texels.iter().enumerate() {
            let (i, j) = (f64::from(k as u32 % largeur), f64::from(k as u32 / largeur));
            let p = poids(texel);
            total += p;
            long_somme += p * (0.5 - (j + 0.5) / f64::from(hauteur)) * 30.0;
            travers_somme += p * ((i + 0.5) / f64::from(largeur) - 0.5) * 16.0;
        }
        assert!(total > 0.0, "un halo est mesuré");
        (long_somme / total, travers_somme / total)
    }

    /// Lecture bilinéaire (bords prolongés) d'une grille `Rgba16Float` en (`u`, `v`), de 0 à 1 sur le cadre, puis
    /// couleur / poids comme `ecart_de_teinte` de `dessus.wgsl`.
    fn ecart_lu(texels: &[[f32; 4]], largeur: u32, u: f64, v: f64) -> [f64; 3] {
        let hauteur = texels.len() as u32 / largeur;
        let (x, y) = (
            (u * f64::from(largeur) - 0.5).clamp(0.0, f64::from(largeur - 1)),
            (v * f64::from(hauteur) - 0.5).clamp(0.0, f64::from(hauteur - 1)),
        );
        let (i, j) = (x.floor() as u32, y.floor() as u32);
        let (tx, ty) = (x - f64::from(i), y - f64::from(j));
        let texel =
            |i: u32, j: u32| texels[(j.min(hauteur - 1) * largeur + i.min(largeur - 1)) as usize];
        let mut somme = [0.0_f64; 4];
        for (di, dj, poids) in [
            (0, 0, (1.0 - tx) * (1.0 - ty)),
            (1, 0, tx * (1.0 - ty)),
            (0, 1, (1.0 - tx) * ty),
            (1, 1, tx * ty),
        ] {
            for (total, valeur) in somme.iter_mut().zip(texel(i + di, j + dj)) {
                *total += poids * f64::from(valeur);
            }
        }
        if somme[3] > 1e-3 {
            [0, 1, 2].map(|c| somme[c] / somme[3])
        } else {
            [0.0; 3]
        }
    }

    #[test]
    fn la_correction_est_lue_a_la_place_du_pixel_dans_la_grille_basse() {
        let Some(peripherique) = peripherique_ou_arret() else {
            return;
        };
        let cadre = cadre_oblique(35.0);
        let scene = Scene::nouvelle(false, Contour::Ellipse, false);
        let voisines = scene.voisines()[..1].to_vec();
        let photos = photos_de(&scene, &voisines);
        // Sol de la précédente plus clair, d'une luminosité qui monte avec l'est et le nord : l'écart varie sur le cadre
        let images = || {
            (
                uni([100, 100, 100]),
                vec![panorama_du_sol(scene.positions[1], 1.9, |est, nord| {
                    [(130.0 + 3.0 * est + 2.0 * nord).round() as u8; 3]
                })],
            )
        };
        let (sans, _) = rendre_scene(&peripherique, &photos, images(), &cadre, false);
        let (avec, montage) = rendre_scene(&peripherique, &photos, images(), &cadre, true);
        let teinte = montage.rendu.teinte.as_ref().expect("teinte permise");
        let ecart = teinte.texture_de_l_ecart(0).expect("grille de l'écart");
        let (largeur, _, texels) = lire_grille(&peripherique, ecart);
        let (mut comparees, mut plus_grand) = (0, 0.0_f64);
        for y in 0..HAUTEUR {
            for x in 0..LARGEUR {
                let (u, v) = (
                    (f64::from(x) + 0.5) / f64::from(LARGEUR),
                    (f64::from(y) + 0.5) / f64::from(HAUTEUR),
                );
                // Pixel du cadre : à (15 − 30 v) m devant, (16 u − 8) m à droite ; au sol (est, nord)
                let (le_long, en_travers) = (15.0 - 30.0 * v, 16.0 * u - 8.0);
                let (sin, cos) = 35.0_f64.to_radians().sin_cos();
                let sol = point(
                    le_long * sin + en_travers * cos,
                    le_long * cos - en_travers * sin,
                );
                if sol.est.hypot(sol.nord) > 9.0 || photos.source(sol) != Source::Voisine(0) {
                    continue;
                }
                let sans = pixel(&sans, x, y);
                let ecart = ecart_lu(&texels, largeur, u, v);
                let attendu: [f64; 3] = std::array::from_fn(|c| {
                    (f64::from(sans[c]) + PLANCHER) * (ecart[c].exp() - 1.0)
                });
                let ajoute = ecart_de_couleur(pixel(&avec, x, y), sans);
                for (obtenu, attendu) in ajoute.into_iter().zip(attendu) {
                    plus_grand = plus_grand.max((obtenu - attendu).abs());
                }
                comparees += 1;
            }
        }
        assert!(comparees > 300, "{comparees} pixels de la voisine");
        assert!(
            plus_grand < 2.0,
            "écart ajouté et écart de la grille diffèrent de {plus_grand} niveaux"
        );
    }

    #[test]
    fn teinte_multi_echelles_suit_le_bord_sans_baver_le_lointain() {
        let Some(peripherique) = peripherique() else {
            return;
        };
        let pose_photo = pose(Some(RaisonSolPlat::Case), None);
        let contour = Contour::Ellipse;
        // Photo affichée : sombre [40, 40, 40] près du véhicule (< 7,5 m, soit sous −14,9°), claire [220, 220, 220] au loin.
        let seuil_y = ((0.5 + 14.9 / 180.0) * 256.0) as u32;
        let affichee_img = image(512, 256, |_, y| {
            if y >= seuil_y {
                [40, 40, 40]
            } else {
                [220, 220, 220]
            }
        });
        let voisine_img = image(256, 128, |_, _| [130, 130, 130]);
        let voisines = [PhotoDessus::nouvelle(
            point(0.0, 9.0),
            &pose_photo,
            &contour,
        )];
        let photos = Photos {
            affichee: PhotoDessus::nouvelle(point(0.0, 0.0), &pose_photo, &contour),
            voisines: &voisines,
            sol: None,
        };
        let (avec, _) = rendre_scene(
            &peripherique,
            &photos,
            (affichee_img, vec![voisine_img]),
            &cadre_d_essai(),
            true,
        );
        // Juste à l'intérieur du bord avant de l'ellipse (5,0 m < 5,8 m), l'échelle fine suit le sombre local (< 90).
        let bord = pixel_a(&avec, 5.0, 0.0);
        assert!(
            bord[0] < 90,
            "au bord du masque la teinte doit suivre le sombre local : {bord:?}"
        );
        // Au centre sous le véhicule (0,0 m), l'échelle large comble sans trou.
        let centre = pixel_a(&avec, 0.0, 0.0);
        assert_eq!(centre[3], 255, "opacité pleine au centre : {centre:?}");
        assert!(
            centre[0] <= 130,
            "centre corrigé vers le sombre : {centre:?}"
        );
    }

    /// Images d'une chaussée grise bordée à droite, à 2 m de la photo affichée, d'un accotement : celle de la photo
    /// affichée, puis celles des voisines, d'exposition `exposition` et qui voient l'accotement `decalage` m plus loin.
    fn images_avec_accotement(
        scene: &Scene,
        accotement: [f64; 3],
        exposition: f64,
        decalage: f64,
    ) -> (Arc<Image>, Vec<Arc<Image>>) {
        let vue = |rang: usize, exposition: f64, bord: f64| {
            panorama_du_sol(scene.positions[rang], 1.9, move |est, _| {
                let couleur = if est > bord { accotement } else { [110.0; 3] };
                couleur.map(|niveau| (niveau * exposition).round() as u8)
            })
        };
        let voisines = (1..3)
            .map(|rang| vue(rang, exposition, 2.0 + decalage))
            .collect();
        (vue(0, 1.0, 2.0), voisines)
    }

    #[test]
    fn la_chaussee_reconstituee_ne_prend_pas_la_couleur_de_l_accotement() {
        let Some(peripherique) = peripherique_ou_arret() else {
            return;
        };
        let scene = Scene::nouvelle(false, Contour::Ellipse, false);
        let voisines = scene.voisines();
        let photos = photos_de(&scene, &voisines);
        // Chaussée sous le véhicule, à plus de 20 cm de l'accotement
        let mut chaussee = pixels_stables(&photos);
        chaussee.retain(|&(x, y, _)| point_du_pixel(x, y).est < 1.8);
        let (herbe, graves) = ([90.0, 130.0, 60.0], [200.0, 200.0, 195.0]);
        // (exposition des voisines, décalage de l'accotement, tolérance en niveaux). Trois photos identiques : rien à
        // corriger ; exposition seule différente : un rapport la corrige partout ; sinon il reste la frange où l'accotement
        // est décalé.
        for (exposition, decalage, tolerance) in
            [(1.0, 0.0, TOLERANCE_UNIE), (0.6, 0.0, 2), (1.1, 0.1, 10)]
        {
            for accotement in [herbe, graves] {
                let images = images_avec_accotement(&scene, accotement, exposition, decalage);
                let (avec, _) =
                    rendre_scene(&peripherique, &photos, images, &cadre_d_essai(), true);
                for rang in 0..2 {
                    let (ecart, comptes) = ecart_maximal(&avec, &chaussee, rang, [110; 3]);
                    assert!(comptes > 100, "voisine {rang} : {comptes} pixels");
                    assert!(
                        ecart <= tolerance,
                        "exposition {exposition}, décalage {decalage} m, accotement {accotement:?}, voisine {rang} : \
                         la chaussée s'écarte de {ecart} niveaux"
                    );
                }
            }
        }
    }

    #[test]
    fn une_ombre_decalee_entre_les_photos_deteint_peu_sur_la_chaussee() {
        let Some(peripherique) = peripherique_ou_arret() else {
            return;
        };
        let scene = Scene::nouvelle(false, Contour::Ellipse, false);
        let voisines = scene.voisines();
        let photos = photos_de(&scene, &voisines);
        let mut chaussee = pixels_stables(&photos);
        chaussee.retain(|&(x, y, _)| point_du_pixel(x, y).est < 1.8);
        // Bord de l'ombre à 2 m sur la photo affichée, à 2,4 m sur les voisines. Écart obtenu : 18 niveaux, et 40 si toutes
        // les cases comptent autant.
        let images = images_avec_accotement(&scene, [30.0; 3], 1.0, 0.4);
        let (avec, _) = rendre_scene(&peripherique, &photos, images, &cadre_d_essai(), true);
        for rang in 0..2 {
            let (ecart, comptes) = ecart_maximal(&avec, &chaussee, rang, [110; 3]);
            assert!(comptes > 100, "voisine {rang} : {comptes} pixels");
            assert!(
                ecart <= 22,
                "voisine {rang} : la chaussée s'écarte de {ecart} niveaux"
            );
        }
    }

    /// Durée moyenne et plus courte d'un rendu (`REPETITIONS` rendus après `CHAUFFE`), en attendant la fin du travail de
    /// la carte graphique après chacun. Sur une scène de relief à deux voisines, contour relevé, caméras penchées.
    fn mesurer_le_rendu(
        peripherique: &(wgpu::Device, wgpu::Queue),
        cadre: &Cadre,
        teinte: bool,
    ) -> (f64, f64) {
        const CHAUFFE: usize = 5;
        const REPETITIONS: usize = 30;
        let (device, queue) = peripherique;
        let scene = Scene::nouvelle(true, Contour::Releve(&CLIO_5_BLANCHE), true);
        let voisines = scene.voisines();
        let photos = photos_de(&scene, &voisines);
        let bandes = || image(2048, 1024, |x, _| BANDES[(x / 256) as usize]);
        let mut montage = monter(peripherique, (bandes(), vec![bandes(), bandes()]), teinte);
        let entrees = entrees_de(&photos, cadre, &montage);
        let mut durees = Vec::new();
        for k in 0..CHAUFFE + REPETITIONS {
            let debut = std::time::Instant::now();
            montage
                .rendu
                .rendre(device, queue, &montage.panorama, &entrees);
            device
                .poll(wgpu::PollType::wait_indefinitely())
                .expect("fin du rendu");
            if k >= CHAUFFE {
                durees.push(debut.elapsed().as_secs_f64() * 1000.0);
            }
        }
        let plus_courte = durees.iter().copied().fold(f64::INFINITY, f64::min);
        (
            durees.iter().sum::<f64>() / durees.len() as f64,
            plus_courte,
        )
    }

    /// `cargo test -p appli --release mesure_du_rendu -- --ignored --nocapture`, seul (aucune autre commande).
    #[test]
    #[ignore = "mesure : à lancer seule, en --release"]
    fn mesure_du_rendu_avec_et_sans_teinte() {
        let Some(peripherique) = peripherique_avec(wgpu::Limits::default()) else {
            println!("aucun adaptateur graphique");
            return;
        };
        for (nom, haute_resolution) in [("normale", false), ("haute résolution", true)] {
            let cadre = cadre(POSITION, 0.0, false, haute_resolution);
            for teinte in [false, true] {
                let (moyenne, plus_courte) = mesurer_le_rendu(&peripherique, &cadre, teinte);
                println!(
                    "MESURE {nom} {}×{} px, teinte {} : moyenne {moyenne:.2} ms, plus courte {plus_courte:.2} ms",
                    cadre.largeur_px,
                    cadre.hauteur_px,
                    if teinte { "oui" } else { "non" },
                );
            }
        }
    }

    #[test]
    fn la_taille_de_l_uniforme_tient_dans_la_voie_gl() {
        assert_eq!(size_of::<UniformeDessus>() % 16, 0);
        assert!(size_of::<UniformeDessus>() <= 16 * 1024);
    }

    #[test]
    fn deformation_legere_decale_la_voisine_dans_le_bon_sens_et_laisse_l_affichee_intacte() {
        use coeur::dessus::raccords::ajustement::EcartRestant;
        use coeur::dessus::raccords::deformation::calculer as calculer_deformation;
        let Some((device, queue)) = peripherique() else {
            return;
        };
        let pose_affichee = pose(Some(RaisonSolPlat::Case), None);
        let pose_voisine = pose(Some(RaisonSolPlat::Case), None);
        let contour = Contour::Ellipse;
        let affichee_img = image(256, 128, |_, _| [120, 120, 120]);
        // Voisine : ouest noir, est blanc (séparation à x = 0,5, soit est = 0 à cap = 0°)
        let voisine_img = image(512, 256, |x, _| {
            if x >= 256 {
                [240, 240, 240]
            } else {
                [20, 20, 20]
            }
        });
        let voisines = [PhotoDessus::nouvelle(
            point(0.0, 8.0),
            &pose_voisine,
            &contour,
        )];
        let photos = Photos {
            affichee: PhotoDessus::nouvelle(point(0.0, 0.0), &pose_affichee, &contour),
            voisines: &voisines,
            sol: None,
        };
        let cadre = cadre_d_essai();
        let (sans, _) = rendre_scene(
            &(device.clone(), queue.clone()),
            &photos,
            (affichee_img.clone(), vec![voisine_img.clone()]),
            &cadre,
            false,
        );

        // Champ de déformation constant +0,10 m vers l'est autour de l'origine
        let ecarts = [
            EcartRestant {
                paire: (0, 1),
                point: point(0.0, 0.0),
                direction: [1.0, 0.0],
                valeur: 0.13,
            },
            EcartRestant {
                paire: (0, 1),
                point: point(0.0, 0.0),
                direction: [0.0, 1.0],
                valeur: 0.0,
            },
        ];
        let champ = calculer_deformation(&ecarts, 1);
        assert!(champ.au_point(point(0.0, 0.0))[0] > 0.09);

        let mut montage = monter(
            &(device.clone(), queue.clone()),
            (affichee_img.clone(), vec![voisine_img.clone()]),
            false,
        );
        let mut entrees = entrees_de(&photos, &cadre, &montage);
        entrees.deformations = vec![Some(&champ)];
        montage
            .rendu
            .rendre(&device, &queue, &montage.panorama, &entrees);
        let avec = lire(
            &(device.clone(), queue.clone()),
            &montage.rendu.cible.as_ref().expect("cible").texture,
        );

        // À 5 cm à l'ouest de l'axe sous le véhicule : sans déformation la voisine est noire, avec (+0,10 m, 0) elle lit
        // côté est (blanc), donc le bord blanc/noir s'est décalé vers l'ouest.
        let p_sans = pixel_a(&sans, 0.0, -0.05);
        let p_avec = pixel_a(&avec, 0.0, -0.05);
        assert!(p_sans[0] < 60, "sans déformation : {p_sans:?}");
        assert!(p_avec[0] > 180, "avec déformation : {p_avec:?}");

        // Hors du véhicule (8 m devant), c'est la photo affichée qui dessine : strictement identique pixel par pixel.
        assert_eq!(pixel_a(&sans, 8.0, 0.0), pixel_a(&avec, 8.0, 0.0));

        // Avec `None` explicite, identique à sans déformation.
        entrees.deformations = vec![None];
        montage
            .rendu
            .rendre(&device, &queue, &montage.panorama, &entrees);
        let avec_none = lire(
            &(device, queue),
            &montage.rendu.cible.as_ref().expect("cible").texture,
        );
        assert_eq!(sans, avec_none);
    }
}
