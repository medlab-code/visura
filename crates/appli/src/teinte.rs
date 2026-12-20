// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Teinte des voisines de « Véhicule masqué » : la luminosité lente de chaque voisine est amenée à celle de la photo
//! affichée, entièrement sur la carte graphique (aucune relecture), comme `renderBlended` de `src/dessus-webgl.js`.
//!
//! Sur une grille basse qui couvre le cadre (256 cases dans sa longueur) : chaque photo seule est dessinée hors de son
//! véhicule (`fs_seul` de `dessus.wgsl`), puis floutée (1 m) ; l'écart de chaque voisine à la photo affichée (signé, par
//! canal) est mesuré là où les deux photos se voient, puis flouté (3 m) pour s'étendre sous le véhicule. `dessus.wgsl`
//! l'ajoute à la couleur de la voisine ; la photo affichée n'est jamais retouchée.
//! Écart au site : flous gaussiens (noyau à 3 écarts-types) au lieu de trois flous en boîte, dont l'écart-type vaut environ
//! 1,7 fois le rayon : mêmes largeurs, sans l'arrondi du rayon à une case.
//! Affichage seulement : aucune mesure ne doit s'appuyer sur ce fichier.

use bytemuck::bytes_of;
use coeur::dessus::cadre::Cadre;
use eframe::egui_wgpu::wgpu;

use crate::panorama::entree_texture;
use crate::rendu_photo::{creer_uniforme, entree_uniforme};

/// Format des grilles : flottant, pour l'écart signé et les sommes pondérées ; dessinable et filtrable.
pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Voisines dont la teinte est corrigée : la précédente et la suivante.
pub const VOISINES_MAX: usize = 2;
/// Photos dessinées seules : la photo affichée et ses voisines.
const PHOTOS_MAX: usize = 1 + VOISINES_MAX;
/// Cases de la grille basse dans la longueur du cadre (`LOW`, `src/dessus-webgl.js:362`) : 256 cases pour 30 m.
const CASES_DANS_LA_LONGUEUR: u32 = 256;
/// Écart-type du flou de la luminosité lente d'une photo (m) : suit les ombres jusqu'au bord du masque.
const SIGMA_LUMINOSITE: f64 = 0.5;
/// Écarts-types du flou multi-échelles de l'écart de teinte (m) : précis au bord, doux sous le véhicule.
const SIGMA_FIN: f64 = 0.5;
const SIGMA_MOYEN: f64 = 1.5;
const SIGMA_LARGE: f64 = 3.5;
/// Rayon du noyau gaussien, en écarts-types : au-delà, le poids est inférieur à 1 % (choix de Visura).
const RAYON_EN_SIGMAS: f64 = 3.0;

/// Le maillage du terrain, tel que `RenduDessus` le dessine.
pub struct Maillage<'a> {
    pub sommets: &'a wgpu::Buffer,
    pub indices: &'a wgpu::Buffer,
    pub nombre: u32,
}

/// Une photo à dessiner seule : son rang (0 pour la photo affichée, 1 et 2 pour ses voisines), son panorama (groupe 0)
/// et son uniforme (groupe 1).
pub struct PhotoSeule<'a> {
    pub rang: usize,
    pub panorama: &'a wgpu::BindGroup,
    pub dessin: &'a wgpu::BindGroup,
}

/// L'adaptateur sait dessiner dans une texture `Rgba16Float` et la lire en bilinéaire (pas toujours le cas en OpenGL) :
/// sinon, pas de teinte.
pub fn adaptateur_sait_la_teinte(adaptateur: &wgpu::Adapter) -> bool {
    let capacites = adaptateur.get_texture_format_features(FORMAT);
    let usages = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
    capacites.allowed_usages.contains(usages)
        && capacites
            .flags
            .contains(wgpu::TextureFormatFeatureFlags::FILTERABLE)
}

/// Disposition du groupe 2 de `dessus.wgsl` : texture de teinte, échantillonneur et texture de déformation.
pub fn disposition_finale(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("teinte : lecture"),
        entries: &[
            entree_texture(0, wgpu::TextureViewDimension::D2),
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            entree_texture(2, wgpu::TextureViewDimension::D2),
        ],
    })
}

/// Échantillonneur bilinéaire des grilles de teinte et de déformation, bords prolongés.
pub fn echantillonneur(device: &wgpu::Device) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("teinte"),
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    })
}

/// Texture d'un texel nul (`Rgba8Unorm`, toujours filtrable).
pub fn texture_nulle(device: &wgpu::Device) -> wgpu::TextureView {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("teinte : nulle"),
        size: wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

/// Groupe 2 de `dessus.wgsl` combinant la grille de teinte et le champ de déformation.
pub fn groupe_final(
    device: &wgpu::Device,
    disposition: &wgpu::BindGroupLayout,
    vue_teinte: &wgpu::TextureView,
    echantillonneur: &wgpu::Sampler,
    vue_deformation: &wgpu::TextureView,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("teinte : lecture"),
        layout: disposition,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(vue_teinte),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(echantillonneur),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(vue_deformation),
            },
        ],
    })
}

/// Cases de la grille basse (largeur, hauteur) : 256 dans la longueur du cadre, le nombre proportionnel en travers.
fn cases_du_cadre(cadre: &Cadre) -> [u32; 2] {
    let largeur = f64::from(CASES_DANS_LA_LONGUEUR) * cadre.demi_large / cadre.demi_long;
    [largeur.round().max(1.0) as u32, CASES_DANS_LA_LONGUEUR]
}

/// Contenu de l'uniforme `Flou` de `teinte.wgsl` : sens, écart-type et rayon du noyau, en cases de l'axe.
fn uniforme_de_flou(direction: [f32; 2], sigma_en_cases: f64) -> [f32; 4] {
    let rayon = (RAYON_EN_SIGMAS * sigma_en_cases).ceil();
    [
        direction[0],
        direction[1],
        sigma_en_cases as f32,
        rayon as f32,
    ]
}

/// Grille de `largeur` × `hauteur` cases ; la texture se retrouve par `TextureView::texture`.
fn creer_grille(device: &wgpu::Device, [largeur, hauteur]: [u32; 2]) -> wgpu::TextureView {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("teinte"),
        size: wgpu::Extent3d {
            width: largeur,
            height: hauteur,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

/// Un flou séparable : un uniforme par sens, écrit à chaque rendu (il dépend du cadre).
struct Flou {
    horizontal: wgpu::Buffer,
    vertical: wgpu::Buffer,
}

impl Flou {
    fn new(device: &wgpu::Device) -> Self {
        Self {
            horizontal: creer_uniforme(device, size_of::<[f32; 4]>()),
            vertical: creer_uniforme(device, size_of::<[f32; 4]>()),
        }
    }

    /// `sigma` en mètres ; `cases_par_metre` selon x puis y (les cases ne sont pas carrées).
    fn ecrire(&self, queue: &wgpu::Queue, sigma: f64, cases_par_metre: [f64; 2]) {
        let horizontal = uniforme_de_flou([1.0, 0.0], sigma * cases_par_metre[0]);
        let vertical = uniforme_de_flou([0.0, 1.0], sigma * cases_par_metre[1]);
        queue.write_buffer(&self.horizontal, 0, bytes_of(&horizontal));
        queue.write_buffer(&self.vertical, 0, bytes_of(&vertical));
    }
}

/// Ce qui dépend de la taille de la grille : textures, uniformes et groupes de liaison.
struct Ressources {
    cases: [u32; 2],
    /// Chaque photo seule, puis floutée (couleur × présence, présence), par rang.
    seules: [wgpu::TextureView; PHOTOS_MAX],
    /// Résultat de la première passe d'un flou.
    intermediaire: wgpu::TextureView,
    /// Tampons partagés pour l'écart brut et les trois échelles de flou avant combinaison.
    ecart_brut: wgpu::TextureView,
    ecart_fin: wgpu::TextureView,
    ecart_moyen: wgpu::TextureView,
    ecart_large: wgpu::TextureView,
    /// Écart de chaque voisine (écart, 1), combiné sur les trois échelles.
    ecarts: [wgpu::TextureView; VOISINES_MAX],
    flou_bas: Flou,
    flou_fin: Flou,
    flou_moyen: Flou,
    flou_large: Flou,
    /// Passe horizontale du flou de chaque photo seule.
    horizontale_des_seules: [wgpu::BindGroup; PHOTOS_MAX],
    verticale_des_seules: wgpu::BindGroup,
    mesure_des_ecarts: [wgpu::BindGroup; VOISINES_MAX],
    horizontale_fin: wgpu::BindGroup,
    verticale_fin: wgpu::BindGroup,
    horizontale_moyen: wgpu::BindGroup,
    verticale_moyen: wgpu::BindGroup,
    horizontale_large: wgpu::BindGroup,
    verticale_large: wgpu::BindGroup,
    combinaison_ecarts: wgpu::BindGroup,
}

/// Passes de la teinte et leurs ressources, créées au premier besoin.
pub struct Teinte {
    pipeline_seul: wgpu::RenderPipeline,
    pipeline_flou: wgpu::RenderPipeline,
    pipeline_ecart: wgpu::RenderPipeline,
    pipeline_combiner: wgpu::RenderPipeline,
    disposition_flou: wgpu::BindGroupLayout,
    disposition_ecart: wgpu::BindGroupLayout,
    disposition_combiner: wgpu::BindGroupLayout,
    ressources: Option<Ressources>,
}

fn entree_de_groupe(binding: u32, vue: &wgpu::TextureView) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: wgpu::BindingResource::TextureView(vue),
    }
}

/// Pipeline plein cadre vers une grille de teinte.
fn pipeline_plein_cadre(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    disposition: &wgpu::BindGroupLayout,
    fragment: &str,
) -> wgpu::RenderPipeline {
    let agencement = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(fragment),
        bind_group_layouts: &[Some(disposition)],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(fragment),
        layout: Some(&agencement),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("vs_plein_cadre"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(fragment),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: FORMAT,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// Passe qui efface la grille `cible` en (0, 0, 0, 0) puis y dessine.
fn commencer_une_passe<'a>(
    encodeur: &'a mut wgpu::CommandEncoder,
    cible: &wgpu::TextureView,
    etiquette: &str,
) -> wgpu::RenderPass<'a> {
    encodeur.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(etiquette),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: cible,
            resolve_target: None,
            depth_slice: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

impl Teinte {
    pub fn new(device: &wgpu::Device, pipeline_seul: wgpu::RenderPipeline) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("teinte"),
            source: wgpu::ShaderSource::Wgsl(include_str!("teinte.wgsl").into()),
        });
        let disposition_flou = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("teinte : flou"),
            entries: &[
                entree_uniforme(0, wgpu::ShaderStages::FRAGMENT),
                entree_texture(1, wgpu::TextureViewDimension::D2),
            ],
        });
        let disposition_ecart = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("teinte : écart"),
            entries: &[
                entree_texture(2, wgpu::TextureViewDimension::D2),
                entree_texture(3, wgpu::TextureViewDimension::D2),
            ],
        });
        let disposition_combiner =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("teinte : combiner"),
                entries: &[
                    entree_texture(4, wgpu::TextureViewDimension::D2),
                    entree_texture(5, wgpu::TextureViewDimension::D2),
                    entree_texture(6, wgpu::TextureViewDimension::D2),
                ],
            });
        Self {
            pipeline_seul,
            pipeline_flou: pipeline_plein_cadre(device, &module, &disposition_flou, "fs_flou"),
            pipeline_ecart: pipeline_plein_cadre(device, &module, &disposition_ecart, "fs_ecart"),
            pipeline_combiner: pipeline_plein_cadre(
                device,
                &module,
                &disposition_combiner,
                "fs_combiner",
            ),
            disposition_flou,
            disposition_ecart,
            disposition_combiner,
            ressources: None,
        }
    }

    /// Crée les grilles de la taille du cadre, ou les recrée si elle a changé.
    pub fn preparer(&mut self, device: &wgpu::Device, cadre: &Cadre) {
        let cases = cases_du_cadre(cadre);
        if self.ressources.as_ref().is_some_and(|r| r.cases == cases) {
            return;
        }
        self.ressources = Some(self.creer_les_ressources(device, cases));
    }

    /// Libère les grilles : plus aucune voisine n'est tenue.
    pub fn liberer(&mut self) {
        self.ressources = None;
    }

    fn creer_les_ressources(&self, device: &wgpu::Device, cases: [u32; 2]) -> Ressources {
        let seules = [(); PHOTOS_MAX].map(|()| creer_grille(device, cases));
        let intermediaire = creer_grille(device, cases);
        let ecart_brut = creer_grille(device, cases);
        let ecart_fin = creer_grille(device, cases);
        let ecart_moyen = creer_grille(device, cases);
        let ecart_large = creer_grille(device, cases);
        let ecarts = [(); VOISINES_MAX].map(|()| creer_grille(device, cases));
        let (flou_bas, flou_fin, flou_moyen, flou_large) = (
            Flou::new(device),
            Flou::new(device),
            Flou::new(device),
            Flou::new(device),
        );
        let flou = |uniforme: &wgpu::Buffer, entree: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("teinte : flou"),
                layout: &self.disposition_flou,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: uniforme.as_entire_binding(),
                    },
                    entree_de_groupe(1, entree),
                ],
            })
        };
        let mesure = |affichee: &wgpu::TextureView, voisine: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("teinte : écart"),
                layout: &self.disposition_ecart,
                entries: &[entree_de_groupe(2, affichee), entree_de_groupe(3, voisine)],
            })
        };
        let combinaison_ecarts = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("teinte : combiner"),
            layout: &self.disposition_combiner,
            entries: &[
                entree_de_groupe(4, &ecart_fin),
                entree_de_groupe(5, &ecart_moyen),
                entree_de_groupe(6, &ecart_large),
            ],
        });
        Ressources {
            cases,
            horizontale_des_seules: std::array::from_fn(|k| flou(&flou_bas.horizontal, &seules[k])),
            verticale_des_seules: flou(&flou_bas.vertical, &intermediaire),
            mesure_des_ecarts: std::array::from_fn(|k| mesure(&seules[0], &seules[1 + k])),
            horizontale_fin: flou(&flou_fin.horizontal, &ecart_brut),
            verticale_fin: flou(&flou_fin.vertical, &intermediaire),
            horizontale_moyen: flou(&flou_moyen.horizontal, &ecart_brut),
            verticale_moyen: flou(&flou_moyen.vertical, &intermediaire),
            horizontale_large: flou(&flou_large.horizontal, &ecart_brut),
            verticale_large: flou(&flou_large.vertical, &intermediaire),
            combinaison_ecarts,
            seules,
            intermediaire,
            ecart_brut,
            ecart_fin,
            ecart_moyen,
            ecart_large,
            ecarts,
            flou_bas,
            flou_fin,
            flou_moyen,
            flou_large,
        }
    }

    /// Vue de la grille d'écart de la voisine `k` ; `None` sans grilles.
    pub fn vue_ecart(&self, k: usize) -> Option<&wgpu::TextureView> {
        self.ressources.as_ref().map(|r| &r.ecarts[k])
    }

    /// Enregistre toutes les passes dans `encodeur`, à jouer avant le dessin final. `photos` : la photo affichée (rang 0)
    /// et les voisines dessinées (rangs 1 et 2), au moins une voisine ; [`Teinte::preparer`] doit avoir été appelé.
    pub fn calculer(
        &self,
        encodeur: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        cadre: &Cadre,
        photos: &[PhotoSeule],
        maillage: &Maillage,
    ) {
        let Some(r) = &self.ressources else {
            return;
        };
        let [largeur, hauteur] = r.cases.map(f64::from);
        let cases_par_metre = [
            largeur / (2.0 * cadre.demi_large),
            hauteur / (2.0 * cadre.demi_long),
        ];
        r.flou_bas.ecrire(queue, SIGMA_LUMINOSITE, cases_par_metre);
        r.flou_fin.ecrire(queue, SIGMA_FIN, cases_par_metre);
        r.flou_moyen.ecrire(queue, SIGMA_MOYEN, cases_par_metre);
        r.flou_large.ecrire(queue, SIGMA_LARGE, cases_par_metre);
        for photo in photos {
            self.dessiner_seule(encodeur, &r.seules[photo.rang], photo, maillage);
            self.passe(
                encodeur,
                &self.pipeline_flou,
                &r.horizontale_des_seules[photo.rang],
                &r.intermediaire,
            );
            self.passe(
                encodeur,
                &self.pipeline_flou,
                &r.verticale_des_seules,
                &r.seules[photo.rang],
            );
        }
        let echelles = [
            (&r.horizontale_fin, &r.verticale_fin, &r.ecart_fin),
            (&r.horizontale_moyen, &r.verticale_moyen, &r.ecart_moyen),
            (&r.horizontale_large, &r.verticale_large, &r.ecart_large),
        ];
        for photo in photos.iter().filter(|photo| photo.rang > 0) {
            let k = photo.rang - 1;
            self.passe(
                encodeur,
                &self.pipeline_ecart,
                &r.mesure_des_ecarts[k],
                &r.ecart_brut,
            );
            for (horizontale, verticale, cible) in echelles {
                self.passe(encodeur, &self.pipeline_flou, horizontale, &r.intermediaire);
                self.passe(encodeur, &self.pipeline_flou, verticale, cible);
            }
            self.passe(
                encodeur,
                &self.pipeline_combiner,
                &r.combinaison_ecarts,
                &r.ecarts[k],
            );
        }
    }

    /// Dessine la photo seule dans `cible`, avec le maillage et l'uniforme du dessin final.
    fn dessiner_seule(
        &self,
        encodeur: &mut wgpu::CommandEncoder,
        cible: &wgpu::TextureView,
        photo: &PhotoSeule,
        maillage: &Maillage,
    ) {
        let mut passe = commencer_une_passe(encodeur, cible, "teinte : photo seule");
        passe.set_pipeline(&self.pipeline_seul);
        passe.set_vertex_buffer(0, maillage.sommets.slice(..));
        passe.set_index_buffer(maillage.indices.slice(..), wgpu::IndexFormat::Uint16);
        passe.set_bind_group(0, photo.panorama, &[]);
        passe.set_bind_group(1, photo.dessin, &[]);
        passe.draw_indexed(0..maillage.nombre, 0, 0..1);
    }

    /// Une passe plein cadre : `groupe` lu, `cible` écrite.
    fn passe(
        &self,
        encodeur: &mut wgpu::CommandEncoder,
        pipeline: &wgpu::RenderPipeline,
        groupe: &wgpu::BindGroup,
        cible: &wgpu::TextureView,
    ) {
        let mut passe = commencer_une_passe(encodeur, cible, "teinte : plein cadre");
        passe.set_pipeline(pipeline);
        passe.set_bind_group(0, groupe, &[]);
        passe.draw(0..3, 0..1);
    }

    /// Texture de l'écart de la voisine `k`, pour les essais qui la relisent.
    #[cfg(test)]
    pub fn texture_de_l_ecart(&self, k: usize) -> Option<&wgpu::Texture> {
        self.ressources.as_ref().map(|r| r.ecarts[k].texture())
    }

    /// Texture de la photo `rang` seule et floutée, pour les essais qui la relisent.
    #[cfg(test)]
    pub fn texture_de_la_photo_seule(&self, rang: usize) -> Option<&wgpu::Texture> {
        self.ressources.as_ref().map(|r| r.seules[rang].texture())
    }
}
