// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Rendu hors écran de la vue du dessus (`dessus.wgsl`) : le sol autour de la caméra lu dans le panorama de la
//! visionneuse, dessiné une seule fois par changement dans une texture que la carte affiche (texture native d'egui).
//! Affichage seulement : aucune mesure ne s'appuie dessus. Aucun calcul ici : la pose, le cadre, la matrice et les
//! sommets viennent de `coeur::dessus`.

use bytemuck::{Pod, Zeroable};
use coeur::dessus::cadre::Cadre;
use coeur::dessus::pose::PoseDessus;
use coeur::dessus::projection::Projection;
use coeur::dessus::terrain::{COTE_VUE, Grille, SOMMETS_SOL_PLAT};
use eframe::egui::TextureId;
use eframe::egui_wgpu::{Renderer, wgpu};

use crate::rendu_photo::{RenduPhoto, creer_uniforme, entree_uniforme};
use crate::table_couches::ENTREES_MAX;

/// Format de la cible : celui qu'egui attend d'une texture native, sans conversion sRGB. Les couleurs gardent donc
/// les valeurs de la photo, comme dans la visionneuse.
const FORMAT_CIBLE: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// Portée de la vue (m) : au-delà, rien n'est dessiné (`REACH`, `src/dessus.js:23`).
const PORTEE: f32 = 15.0;
/// Distance (m) à partir de laquelle l'image est grisée et à demi transparente (`SURE`, `src/dessus-webgl.js:11`).
const DISTANCE_SURE: f32 = 10.0;
/// Échantillons par côté d'un pixel : 4 × 4 points par pixel (valeur de départ, à ajuster à l'essai).
const ECHANTILLONS_PAR_COTE: f32 = 4.0;
/// Sommets du maillage du terrain.
const SOMMETS_MAILLAGE: usize = COTE_VUE * COTE_VUE;

/// Contenu de l'uniforme de `dessus.wgsl` (voir le shader).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct UniformeDessus {
    matrice: [[f32; 4]; 3],
    cadre: [f32; 4],
    camera: [f32; 4],
}

/// Ce qu'il faut pour dessiner une vue.
pub struct Entrees<'a> {
    pub pose: &'a PoseDessus,
    pub cadre: &'a Cadre,
    /// Terrain lissé du maillage ; `None` en sol plat.
    pub maillage: Option<&'a Grille>,
    /// Table des tuiles HD présentes dans le panorama (celle de la visionneuse).
    pub table: &'a [i32; ENTREES_MAX],
}

/// Texture rendue et son identifiant auprès d'egui.
struct Cible {
    texture: wgpu::Texture,
    /// Identifiant egui, attribué par [`RenduDessus::enregistrer`].
    id: Option<TextureId>,
}

/// Ressources graphiques de la vue du dessus.
pub struct RenduDessus {
    pipeline: wgpu::RenderPipeline,
    uniforme: wgpu::Buffer,
    groupe: wgpu::BindGroup,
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

impl RenduDessus {
    /// Prépare le rendu ; `disposition_panorama` est celle du groupe 0 de `RenduPhoto` (voir
    /// [`RenduPhoto::disposition_panorama`]).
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
            depth_stencil: None,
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
        let uniforme = creer_uniforme(device, size_of::<UniformeDessus>());
        let groupe = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("dessus"),
            layout: &disposition,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniforme.as_entire_binding(),
            }],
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
            uniforme,
            groupe,
            sommets,
            nombre_indices_maillage: indices_maillage.len() as u32,
            indices_maillage: tampon_d_indices(device, &indices_maillage),
            // Deux triangles sur les quatre coins du sol plat : (0, 1, 2) et (1, 3, 2)
            indices_sol_plat: tampon_d_indices(device, &[0, 1, 2, 1, 3, 2]),
            cible: None,
        }
    }

    /// Uniforme de la vue : matrice de la caméra, cadre de l'image, hauteur de la caméra et réglages du grisé.
    fn uniforme_de(entrees: &Entrees) -> UniformeDessus {
        let (sin, cos) = entrees.cadre.axe.to_radians().sin_cos();
        let projection = Projection::nouvelle(entrees.pose.verticale_vraie, entrees.pose.cap);
        UniformeDessus {
            matrice: projection.matrice_f32(),
            cadre: [
                sin as f32,
                cos as f32,
                entrees.cadre.demi_long as f32,
                entrees.cadre.demi_large as f32,
            ],
            camera: [
                entrees.pose.hauteur as f32,
                PORTEE,
                DISTANCE_SURE,
                ECHANTILLONS_PAR_COTE,
            ],
        }
    }

    /// Cible de la taille du cadre, créée ou recréée si la taille change. Vrai si elle est neuve : elle est alors à
    /// enregistrer de nouveau auprès d'egui.
    fn preparer_la_cible(&mut self, device: &wgpu::Device, cadre: &Cadre) -> bool {
        let (largeur, hauteur) = (cadre.largeur_px, cadre.hauteur_px);
        if let Some(cible) = &self.cible
            && cible.texture.width() == largeur
            && cible.texture.height() == hauteur
        {
            return false;
        }
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("dessus"),
            size: wgpu::Extent3d {
                width: largeur,
                height: hauteur,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT_CIBLE,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let id = self.cible.take().and_then(|cible| cible.id);
        self.cible = Some(Cible { texture, id });
        true
    }

    /// Dessine la vue dans sa texture, au format du cadre. Le panorama (`rendu_photo`) est celui de la visionneuse.
    /// Retourne vrai si la texture est neuve (voir [`RenduDessus::enregistrer`]).
    pub fn rendre(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        panorama: &RenduPhoto,
        entrees: &Entrees,
    ) -> bool {
        let neuve = self.preparer_la_cible(device, entrees.cadre);
        let Some(cible) = &self.cible else {
            return neuve;
        };
        panorama.ecrire_panorama(queue, entrees.table);
        queue.write_buffer(
            &self.uniforme,
            0,
            bytemuck::bytes_of(&Self::uniforme_de(entrees)),
        );
        let maillage = entrees.maillage.zip(entrees.pose.niveau_sol);
        let (nombre, indices) = match maillage {
            Some((grille, niveau)) => {
                queue.write_buffer(
                    &self.sommets,
                    0,
                    bytemuck::cast_slice(&grille.sommets(niveau)),
                );
                (self.nombre_indices_maillage, &self.indices_maillage)
            }
            None => {
                queue.write_buffer(&self.sommets, 0, bytemuck::cast_slice(&SOMMETS_SOL_PLAT));
                (6, &self.indices_sol_plat)
            }
        };
        let vue = cible
            .texture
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
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            passe.set_pipeline(&self.pipeline);
            passe.set_bind_group(0, panorama.groupe_panorama(), &[]);
            passe.set_bind_group(1, &self.groupe, &[]);
            passe.set_vertex_buffer(0, self.sommets.slice(..));
            passe.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint16);
            passe.draw_indexed(0..nombre, 0, 0..1);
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
    use coeur::dessus::cadre::cadre;
    use coeur::dessus::pose::{OrigineHauteur, OrigineInclinaison, OrigineSigmaSol, RaisonSolPlat};
    use coeur::dessus::terrain::Grille;
    use geo::geodesie::LonLat;

    use super::*;
    use crate::rendu_photo::hors_ecran::{image, peripherique};
    use crate::rendu_photo::{Envoi, Parametres, ProjectionImage};
    use coeur::vue::Vue;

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

    fn pose(sol_plat: Option<RaisonSolPlat>, niveau_sol: Option<f64>) -> PoseDessus {
        PoseDessus {
            position: POSITION,
            cap: 0.0,
            hauteur: HAUTEUR_CAMERA,
            origine_hauteur: OrigineHauteur::Supposee,
            hauteur_sigma: 0.3,
            verticale_vraie: [0.0, 0.0, 1.0],
            sigma_inclinaison: coeur::dessus::pose::SigmaInclinaison::egale(0.1),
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

    /// Panorama à 360° en huit bandes verticales de 45° : la bande k couvre les lacets de −180° + 45°·k à +45°·(k+1).
    fn rendre_les_bandes(
        peripherique: &(wgpu::Device, wgpu::Queue),
        pose: &PoseDessus,
        maillage: Option<&Grille>,
    ) -> Vec<[u8; 4]> {
        let (device, queue) = peripherique;
        let mut panorama = RenduPhoto::new(device, FORMAT_CIBLE);
        let parametres = Parametres {
            vue: Vue {
                lacet: 0.0,
                tangage: 0.0,
                champ_vertical: 1.0,
            },
            rapport: 1.0,
            taille_pixels: [64.0, 64.0],
            projection: ProjectionImage::Equirectangulaire,
            fond: [0.0; 3],
            reglage: [1.0, 1.0],
        };
        panorama.mettre_a_jour(
            device,
            queue,
            vec![
                Envoi::NouvellePhoto {
                    grille: None,
                    couches: 0,
                },
                Envoi::Base(image(1024, 512, |x, _| BANDES[(x / 128) as usize])),
            ],
            &parametres,
            &SANS_TABLE,
        );
        let cadre = cadre_d_essai();
        let mut rendu = RenduDessus::new(device, panorama.disposition_panorama());
        let entrees = Entrees {
            pose,
            cadre: &cadre,
            maillage,
            table: &SANS_TABLE,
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

    #[test]
    fn la_taille_de_l_uniforme_tient_dans_la_voie_gl() {
        assert_eq!(size_of::<UniformeDessus>() % 16, 0);
        assert!(size_of::<UniformeDessus>() <= 16 * 1024);
    }
}
