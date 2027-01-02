// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! La simulation dessinée par la carte graphique, couche sur couche : la photo (véhicule masqué compris) dans une texture
//! à part, puis, sur la photo gardée, les tampons et les pièces rebouchées, les effacements, la peinture, les panneaux et les masques. Affichage seulement : aucune mesure ne
//! s'appuie dessus.
//!
//! Limites de la voie GL (`downlevel_webgl2_defaults`) respectées, comme pour la photo.

use std::ops::Range;
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use coeur::dessus::contour::COLONNES;
use coeur::simulation::effacement::Gomme;
use coeur::simulation::masque::Masquage;
use coeur::simulation::panneau::ScenePanneaux;
use coeur::simulation::peinture::Peinture;
use coeur::simulation::rebouchage::Piece;
use coeur::simulation::tampon::Tamponnage;
use eframe::egui_wgpu::wgpu;

use crate::photo::rendu_photo::{creer_uniforme, entree_uniforme, passe_de_couche};
use crate::simulation::import::DessinImporte;
use crate::simulation::rendu_effacement::RenduEffacement;
use crate::simulation::rendu_masques::RenduMasques;
use crate::simulation::rendu_panneaux::RenduPanneaux;
use crate::simulation::rendu_peinture::RenduPeinture;
use crate::simulation::rendu_pieces::RenduPieces;
use crate::simulation::rendu_tampons::RenduTampons;

/// La simulation d'une photo et son aspect ; deux égales donnent la même image.
pub struct SimulationAPoser {
    /// Les pièces rebouchées, à la place des tampons et des effacements qui se calculent d'après les alentours.
    pub pieces: Vec<Arc<Piece>>,
    pub tampons: Option<Arc<Tamponnage>>,
    pub effacements: Option<Arc<Gomme>>,
    /// Les effacements d'après les pièces : sous le véhicule masqué, qu'elles ne couvrent pas, l'ancienne méthode reste.
    pub effacements_sous_le_vehicule: Option<Arc<Gomme>>,
    pub peinture: Option<Arc<Peinture>>,
    pub panneaux: Option<Arc<ScenePanneaux>>,
    /// Les dessins importés que [`SimulationAPoser::panneaux`] désigne par leur rang.
    pub importes: Arc<Vec<DessinImporte>>,
    /// Force des ombres portées (0 à 1).
    pub force_des_ombres: f32,
    pub luminosite_des_panneaux: f32,
    pub masques: Option<Arc<Masquage>>,
    /// Couleur de l'enrobé au soleil (0 à 1).
    pub enrobe: [f32; 3],
    pub usure: f32,
    pub eclaircissement: f32,
    /// Élévations (degrés) du bord du véhicule vu ; `None` s'il n'est pas relevé.
    pub vehicule: Option<[f32; COLONNES]>,
    /// Volet : part de la largeur, depuis la gauche, qui reste la photo seule ; `None` : la simulation partout.
    pub volet: Option<f32>,
}

/// Le maillage est le même : il ne se compare pas sommet par sommet, étant gardé tant que rien ne le change.
fn meme<T>(a: Option<&Arc<T>>, b: Option<&Arc<T>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (a, b) => a.is_none() && b.is_none(),
    }
}

impl PartialEq for SimulationAPoser {
    fn eq(&self, autre: &Self) -> bool {
        self.pieces.len() == autre.pieces.len()
            && self
                .pieces
                .iter()
                .zip(&autre.pieces)
                .all(|(a, b)| Arc::ptr_eq(a, b))
            && meme(
                self.effacements_sous_le_vehicule.as_ref(),
                autre.effacements_sous_le_vehicule.as_ref(),
            )
            && meme(self.tampons.as_ref(), autre.tampons.as_ref())
            && meme(self.effacements.as_ref(), autre.effacements.as_ref())
            && meme(self.peinture.as_ref(), autre.peinture.as_ref())
            && meme(self.panneaux.as_ref(), autre.panneaux.as_ref())
            && meme(self.masques.as_ref(), autre.masques.as_ref())
            && self.force_des_ombres == autre.force_des_ombres
            && self.luminosite_des_panneaux == autre.luminosite_des_panneaux
            && self.enrobe == autre.enrobe
            && self.usure == autre.usure
            && self.eclaircissement == autre.eclaircissement
            && self.vehicule == autre.vehicule
            && self.volet == autre.volet
    }
}

/// Contenu de l'uniforme `Coupe` de `couche.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct UniformeCoupe {
    elevations: [[f32; 4]; COLONNES / 4],
    /// x : 1 si le contour est connu ; y : 1 si le véhicule est à l'écran.
    vehicule: [f32; 4],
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
                label: Some("simulation"),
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

/// Les triangles d'un maillage `T` dans la carte graphique, `N` flottants par sommet.
pub struct Triangles<T> {
    sommets: Tampon,
    indices: Tampon,
    nombre: u32,
    /// Maillage que portent les tampons.
    porte: Option<Arc<T>>,
}

impl<T> Default for Triangles<T> {
    fn default() -> Self {
        Self {
            sommets: Tampon::nouveau(wgpu::BufferUsages::VERTEX),
            indices: Tampon::nouveau(wgpu::BufferUsages::INDEX),
            nombre: 0,
            porte: None,
        }
    }
}

impl<T> Triangles<T> {
    /// Écrit `maillage` s'il a changé ; `lire` en donne les sommets à plat et les indices.
    pub fn ecrire<const N: usize>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        maillage: Option<&Arc<T>>,
        lire: impl FnOnce(&T) -> (Vec<[f32; N]>, &[u32]),
    ) {
        if meme(self.porte.as_ref(), maillage) {
            return;
        }
        self.porte = maillage.cloned();
        self.nombre = 0;
        let Some(maillage) = maillage else {
            return;
        };
        let (sommets, indices) = lire(maillage);
        if indices.is_empty() {
            return;
        }
        self.sommets
            .ecrire(device, queue, bytemuck::cast_slice(&sommets));
        self.indices
            .ecrire(device, queue, bytemuck::cast_slice(indices));
        self.nombre = indices.len() as u32;
    }

    pub fn vides(&self) -> bool {
        self.nombre == 0
    }

    /// Dessine, pipeline et groupes déjà liés.
    pub fn dessiner(&self, passe: &mut wgpu::RenderPass<'_>) {
        self.dessiner_plage(passe, 0..self.nombre);
    }

    /// Comme [`Triangles::dessiner`], les seuls indices de `plage`.
    pub fn dessiner_plage(&self, passe: &mut wgpu::RenderPass<'_>, plage: Range<u32>) {
        let (Some(sommets), Some(indices)) = (&self.sommets.tampon, &self.indices.tampon) else {
            return;
        };
        if self.nombre == 0 || plage.is_empty() {
            return;
        }
        passe.set_vertex_buffer(0, sommets.slice(..));
        passe.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
        passe.draw_indexed(plage, 0, 0..1);
    }
}

/// La couche recouvre la photo selon son opacité ; la photo, elle, reste opaque.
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

/// Ce qui distingue le pipeline d'une couche des autres.
pub struct Couche<'a> {
    pub nom: &'static str,
    /// Le shader, après `panorama.wgsl`, `photo.wgsl` et `couche.wgsl`.
    pub shader: &'static str,
    pub sommet: &'static str,
    pub fragment: &'static str,
    pub attributs: &'a [wgpu::VertexAttribute],
    /// Flottants par sommet.
    pub flottants: usize,
    /// Groupes 0 et 1 de `photo.wgsl`, 2 de `couche.wgsl`, et ceux de la couche.
    pub dispositions: &'a [&'a wgpu::BindGroupLayout],
    pub format: wgpu::TextureFormat,
}

pub fn creer_pipeline(device: &wgpu::Device, couche: &Couche<'_>) -> wgpu::RenderPipeline {
    let source = [
        include_str!("../photo/panorama.wgsl"),
        include_str!("../photo/photo.wgsl"),
        include_str!("couche.wgsl"),
        couche.shader,
    ]
    .concat();
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(couche.nom),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let dispositions: Vec<_> = couche.dispositions.iter().map(|&d| Some(d)).collect();
    let agencement = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(couche.nom),
        bind_group_layouts: &dispositions,
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(couche.nom),
        layout: Some(&agencement),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some(couche.sommet),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: (couche.flottants * size_of::<f32>()) as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: couche.attributs,
            })],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some(couche.fragment),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: couche.format,
                blend: Some(FONDU),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// Une copie de l'image, que les shaders lisent (groupe 2 de `couche.wgsl`).
struct Copie {
    texture: wgpu::Texture,
    vue: wgpu::TextureView,
    groupe: wgpu::BindGroup,
}

/// Les deux copies, de la taille de la photo gardée : la photo, puis la photo retouchée jusqu'ici (objets ôtés, puis
/// lignes effacées, puis peinture pour les ombres des panneaux).
struct Copies {
    taille: [u32; 2],
    photo: Copie,
    effacee: Copie,
}

/// Les couches, leurs maillages et les copies qu'elles lisent.
pub struct RenduSimulation {
    format: wgpu::TextureFormat,
    disposition: wgpu::BindGroupLayout,
    echantillonneur: wgpu::Sampler,
    coupe: wgpu::Buffer,
    elevations: Option<[f32; COLONNES]>,
    volet: Option<f32>,
    copies: Option<Copies>,
    pieces: RenduPieces,
    tampons: RenduTampons,
    effacement: RenduEffacement,
    effacement_sous: RenduEffacement,
    peinture: RenduPeinture,
    panneaux: RenduPanneaux,
    masques: RenduMasques,
}

/// Les liaisons et la photo que [`RenduSimulation::dessiner`] reçoit de la visionneuse.
pub struct Cible<'a> {
    pub vue: &'a wgpu::TextureView,
    pub taille: [u32; 2],
    /// Groupes 0 et 1 de `photo.wgsl`.
    pub panorama: &'a wgpu::BindGroup,
    pub uniforme: &'a wgpu::BindGroup,
    /// Faux quand le véhicule est masqué : rien n'est alors coupé à son contour.
    pub vehicule_a_l_ecran: bool,
}

impl RenduSimulation {
    /// `disposition_panorama` et `disposition_photo` : groupes 0 et 1 de `photo.wgsl` ; `format` : celui de sa cible.
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        disposition_panorama: &wgpu::BindGroupLayout,
        disposition_photo: &wgpu::BindGroupLayout,
        format: wgpu::TextureFormat,
    ) -> Self {
        let disposition = creer_disposition(device);
        let dispositions = [disposition_panorama, disposition_photo, &disposition];
        Self {
            format,
            echantillonneur: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("couche"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..wgpu::SamplerDescriptor::default()
            }),
            coupe: creer_uniforme(device, size_of::<UniformeCoupe>()),
            elevations: None,
            volet: None,
            copies: None,
            pieces: RenduPieces::new(device, dispositions, format),
            tampons: RenduTampons::new(device, dispositions, format),
            effacement: RenduEffacement::new(device, dispositions, format),
            effacement_sous: RenduEffacement::sous_le_vehicule(device, dispositions, format),
            peinture: RenduPeinture::new(device, queue, dispositions, format),
            panneaux: RenduPanneaux::new(device, queue, dispositions, format),
            masques: RenduMasques::new(device, dispositions, format),
            disposition,
        }
    }

    /// Écrit les maillages qui ont changé et l'aspect de la peinture, à faire avant de dessiner.
    pub fn ecrire(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, pose: &SimulationAPoser) {
        self.elevations = pose.vehicule;
        self.volet = pose.volet;
        self.pieces.ecrire(device, queue, &pose.pieces);
        self.tampons.ecrire(device, queue, pose.tampons.as_ref());
        self.effacement_sous
            .ecrire(device, queue, pose.effacements_sous_le_vehicule.as_ref());
        self.effacement
            .ecrire(device, queue, pose.effacements.as_ref());
        self.peinture.ecrire(device, queue, pose);
        self.panneaux.ecrire(device, queue, pose);
        self.masques.ecrire(device, queue, pose.masques.as_ref());
    }

    fn ecrire_la_coupe(&self, queue: &wgpu::Queue, vehicule_a_l_ecran: bool) {
        let mut uniforme = UniformeCoupe::zeroed();
        if let Some(elevations) = self.elevations {
            uniforme
                .elevations
                .as_flattened_mut()
                .copy_from_slice(&elevations);
            uniforme.vehicule = [1.0, f32::from(u8::from(vehicule_a_l_ecran)), 0.0, 0.0];
        }
        queue.write_buffer(&self.coupe, 0, bytemuck::bytes_of(&uniforme));
    }

    fn creer_copie(
        &self,
        device: &wgpu::Device,
        [width, height]: [u32; 2],
        usage: wgpu::TextureUsages,
    ) -> Copie {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("couche lue"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | usage,
            view_formats: &[],
        });
        let vue = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let groupe = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("couche"),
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
                    resource: self.coupe.as_entire_binding(),
                },
            ],
        });
        Copie {
            texture,
            vue,
            groupe,
        }
    }

    /// Les copies de `taille` pixels, refaites si elle change.
    fn copies(&mut self, device: &wgpu::Device, taille: [u32; 2]) -> Copies {
        if let Some(copies) = self.copies.take().filter(|c| c.taille == taille) {
            return copies;
        }
        let photo = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC;
        Copies {
            taille,
            photo: self.creer_copie(device, taille, photo),
            effacee: self.creer_copie(device, taille, wgpu::TextureUsages::COPY_DST),
        }
    }

    /// Rend la mémoire des copies, refaites au dessin suivant : après un export, elles sont à sa taille.
    pub fn liberer_les_copies(&mut self) {
        self.copies = None;
    }

    /// Rend la mémoire des grandes images, copies et pièces, quand il n'y a plus rien à dessiner.
    pub fn liberer_les_images(&mut self) {
        self.liberer_les_copies();
        self.pieces.liberer();
    }

    #[cfg(test)]
    pub fn a_des_copies(&self) -> bool {
        self.copies.is_some()
    }

    /// Dessine sur `cible` la photo, que `photo` rend, puis les couches de la simulation.
    pub fn dessiner(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encodeur: &mut wgpu::CommandEncoder,
        cible: &Cible<'_>,
        photo: impl FnOnce(&mut wgpu::RenderPass<'_>),
    ) {
        if cible.taille[0] == 0 || cible.taille[1] == 0 {
            return;
        }
        self.ecrire_la_coupe(queue, cible.vehicule_a_l_ecran);
        // La photo est posée partout, les couches à droite du volet seulement
        let volet = self.volet;
        let copies = self.copies(device, cible.taille);
        let entiere = copies.photo.texture.size();
        photo(&mut passe_de_couche(encodeur, &copies.photo.vue, true));
        let fond = cible.vue.texture();
        encodeur.copy_texture_to_texture(
            copies.photo.texture.as_image_copy(),
            fond.as_image_copy(),
            entiere,
        );
        if !self.tampons.vide() || !self.pieces.vide() {
            let mut passe = passe_liee(encodeur, cible, volet, &copies.photo);
            if !self.tampons.vide() {
                self.tampons.dessiner(&mut passe);
            }
            if !self.pieces.vide() {
                self.pieces.dessiner(&mut passe);
            }
        }
        if !self.effacement.vide() || !self.effacement_sous.vide() {
            // Sur un objet ôté, l'enrobé se copie dans la photo sans lui : l'effacement ne le ramène pas
            let lue = if self.tampons.vide() && self.pieces.vide() {
                &copies.photo
            } else {
                encodeur.copy_texture_to_texture(
                    fond.as_image_copy(),
                    copies.effacee.texture.as_image_copy(),
                    entiere,
                );
                &copies.effacee
            };
            let mut passe = passe_liee(encodeur, cible, volet, lue);
            if !self.effacement.vide() {
                self.effacement.dessiner(&mut passe);
            }
            if !self.effacement_sous.vide() {
                self.effacement_sous.dessiner(&mut passe);
            }
        }
        if !self.peinture.vide() {
            encodeur.copy_texture_to_texture(
                fond.as_image_copy(),
                copies.effacee.texture.as_image_copy(),
                entiere,
            );
            let mut passe = passe_liee(encodeur, cible, volet, &copies.effacee);
            self.peinture.dessiner(&mut passe);
        }
        if !self.panneaux.vide() {
            // Les ombres assombrissent aussi la peinture : la copie lue est refaite après elle
            encodeur.copy_texture_to_texture(
                fond.as_image_copy(),
                copies.effacee.texture.as_image_copy(),
                entiere,
            );
            let mut passe = passe_liee(encodeur, cible, volet, &copies.effacee);
            self.panneaux.dessiner(&mut passe);
        }
        if !self.masques.vide() {
            let mut passe = passe_liee(encodeur, cible, volet, &copies.photo);
            self.masques.dessiner(&mut passe);
        }
        self.copies = Some(copies);
    }
}

/// Une passe sur la cible qui garde ce qu'elle porte, les groupes 0 à 2 liés pour lire `copie`, coupée au volet.
fn passe_liee<'a>(
    encodeur: &'a mut wgpu::CommandEncoder,
    cible: &Cible<'_>,
    volet: Option<f32>,
    copie: &Copie,
) -> wgpu::RenderPass<'a> {
    let mut passe = passe_de_couche(encodeur, cible.vue, false);
    if let Some(part) = volet {
        let [largeur, hauteur] = cible.taille;
        if largeur > 0 && hauteur > 0 {
            let gauche =
                ((part * largeur as f32).round().max(0.0) as u32).min(largeur.saturating_sub(1));
            passe.set_scissor_rect(gauche, 0, largeur - gauche, hauteur);
        }
    }
    passe.set_bind_group(0, cible.panorama, &[]);
    passe.set_bind_group(1, cible.uniforme, &[]);
    passe.set_bind_group(2, &copie.groupe, &[]);
    passe
}

/// Disposition du groupe 2 de `couche.wgsl` : la copie lue, son échantillonneur et la coupe au véhicule.
fn creer_disposition(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let entree = |binding, ty| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty,
        count: None,
    };
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("couche"),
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
