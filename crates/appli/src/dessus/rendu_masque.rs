// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! « Véhicule masqué » dans la visionneuse (`masque.wgsl`) : le sol que cache le véhicule, lu dans les photos voisines que
//! tient la vue du dessus, allumée ou non (`voisines_dessus`) : rien n'est chargé ni posé ici.
//! Affichage seulement : aucune mesure ne s'appuie dessus.

use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use coeur::dessus::contour::COLONNES;
use coeur::dessus::masque::{
    Accord, FONDU_DU_CONTOUR, LONGUEUR_DE_L_ACCORD, Limite, PLANCHER, SousLeVehicule, VOISINES_MAX,
};
use coeur::dessus::nappe::{INDICES_MAX, Nappe, SOMMETS, Sommet};
use coeur::dessus::source::{PhotoDessus, Photos};
use coeur::dessus::terrain::Grille;
use eframe::egui_wgpu::wgpu;

use crate::photo::rendu_photo::{Parametres, ProjectionImage, creer_uniforme, entree_uniforme};
use crate::photo::table_couches::ENTREES_MAX;
use crate::photo::telechargement::Cote;

/// Une photo au-dessus du sol (voir le shader).
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Pod, Zeroable)]
struct Camera {
    matrice: [[f32; 4]; 3],
    position: [f32; 4],
}

impl Camera {
    fn nouvelle(photos: &Photos, photo: &PhotoDessus) -> Self {
        let [est, nord, haut] = photos.camera_dans_les_sommets(photo).map(|v| v as f32);
        Self {
            matrice: photo.projection().matrice_f32(),
            position: [est, nord, haut, 0.0],
        }
    }
}

/// Contenu de l'uniforme de `masque.wgsl` (voir le shader), un par voisine.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Pod, Zeroable)]
struct UniformeMasque {
    affichee: Camera,
    voisine: Camera,
    passe: [f32; 4],
    cote: [f32; 4],
    au_raccord: [f32; 4],
    au_bout: [f32; 4],
    limite: [f32; 4],
}

/// Une voisine dans la carte graphique : son panorama (groupe 0) et la table de ses tuiles HD présentes.
#[derive(Clone, PartialEq)]
pub struct PanoramaVoisin {
    pub groupe: wgpu::BindGroup,
    pub table: [i32; ENTREES_MAX],
}

/// Ce que la vue du dessus sait pour masquer le véhicule de la photo affichée dans la visionneuse.
pub struct EntreesDuMasque<'a> {
    pub affichee: PhotoDessus<'a>,
    /// Les voisines dont la base est dans la carte graphique, l'accord de leur couleur, leur côté et leurs tuiles HD présentes.
    pub voisines: Vec<PhotoDessus<'a>>,
    pub accords: &'a [Accord],
    pub tables: Vec<(Cote, [i32; ENTREES_MAX])>,
    /// Maillage du terrain, `None` en sol plat.
    pub sol: Option<&'a Grille>,
    /// Voir [`SousLeVehicule::limite`].
    pub limite: Option<Limite>,
    /// Maillage du sol reconstitué avec ces voisines.
    pub nappe: Arc<Nappe>,
}

impl EntreesDuMasque<'_> {
    pub fn sous_le_vehicule(&self) -> SousLeVehicule<'_> {
        SousLeVehicule {
            photos: Photos {
                affichee: self.affichee,
                voisines: &self.voisines,
                sol: self.sol,
            },
            limite: self.limite,
        }
    }
}

/// De quoi masquer le véhicule de la photo affichée ; deux masques égaux donnent la même image.
pub struct Masque {
    uniformes: Vec<UniformeMasque>,
    panoramas: Vec<PanoramaVoisin>,
    nappe: Arc<Nappe>,
    /// Élévation maximale (radians) atteinte par le véhicule et son fondu.
    elevation_max: f64,
}

impl PartialEq for Masque {
    /// Le maillage ne se compare pas sommet par sommet : il est gardé tant que rien ne le change.
    fn eq(&self, autre: &Self) -> bool {
        Arc::ptr_eq(&self.nappe, &autre.nappe)
            && self.uniformes == autre.uniformes
            && self.panoramas == autre.panoramas
            && self.elevation_max == autre.elevation_max
    }
}

impl Masque {
    /// Masque de la photo affichée de `sol`, dont le maillage est `nappe` ; `accords` et `panoramas` : ceux de ses voisines,
    /// dans le même ordre. `None` sans voisine.
    pub fn nouveau(
        sol: &SousLeVehicule,
        nappe: Arc<Nappe>,
        accords: &[Accord],
        panoramas: Vec<PanoramaVoisin>,
    ) -> Option<Self> {
        let photos = &sol.photos;
        let nombre = photos.voisines.len();
        let complet = panoramas.len() == nombre && accords.len() == nombre;
        if nombre == 0 || nombre > VOISINES_MAX || !complet {
            return None;
        }
        // Sans mesure, un sens nul : tous les points sont en deçà.
        let limite = sol.limite.map_or([0.0, 0.0, 1.0, 0.0], |limite| {
            [limite.sens[0], limite.sens[1], limite.distance, 0.0].map(|v| v as f32)
        });
        let sur_quatre = |[r, v, b]: [f32; 3]| [r, v, b, 0.0];
        let uniformes = photos
            .voisines
            .iter()
            .zip(accords)
            .enumerate()
            .map(|(rang, (voisine, accord))| {
                let [est, nord] = sol.cote_de_la_voisine(rang).map(|v| v as f32);
                UniformeMasque {
                    affichee: Camera::nouvelle(photos, &photos.affichee),
                    voisine: Camera::nouvelle(photos, voisine),
                    passe: [rang as f32, 0.0, 0.0, 0.0],
                    cote: [est, nord, LONGUEUR_DE_L_ACCORD as f32, PLANCHER],
                    au_raccord: sur_quatre(accord.au_raccord),
                    au_bout: sur_quatre(accord.au_bout),
                    limite,
                }
            })
            .collect();
        let elevation_max = (0..COLONNES)
            .map(|colonne| {
                photos
                    .affichee
                    .contour
                    .elevation(colonne as f64 / COLONNES as f64)
            })
            .collect::<Option<Vec<f64>>>()
            .and_then(|elevations| elevations.into_iter().reduce(f64::max))
            .map_or(std::f64::consts::FRAC_PI_2, |max_deg| {
                (max_deg + FONDU_DU_CONTOUR + 1.0).to_radians()
            });
        Some(Self {
            uniformes,
            panoramas,
            nappe,
            elevation_max,
        })
    }

    /// Vrai si le maillage du véhicule masqué peut apparaître dans la vue courante.
    pub fn dans_la_vue(&self, parametres: &Parametres) -> bool {
        if parametres.projection != ProjectionImage::Equirectangulaire {
            return false;
        }
        if parametres.decentrage != [0.0, 0.0] {
            return true;
        }
        parametres.vue.tangage - 0.5 * parametres.vue.champ_vertical <= self.elevation_max
    }
}

/// Un sommet du maillage pour `vs_sol` : point du sol (est, nord, hauteur), part puis étirement de chaque voisine.
const ATTRIBUTS_D_UN_SOMMET: [wgpu::VertexAttribute; 3] =
    wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32x2];
const OCTETS_PAR_SOMMET: usize = 7 * size_of::<f32>();

/// Pipeline de `masque.wgsl`, maillage du sol, triangles et uniforme (groupe 2) de chaque voisine.
pub struct RenduMasque {
    pipeline: wgpu::RenderPipeline,
    uniformes: [wgpu::Buffer; VOISINES_MAX],
    groupes: [wgpu::BindGroup; VOISINES_MAX],
    sommets: wgpu::Buffer,
    triangles: [wgpu::Buffer; VOISINES_MAX],
    /// Indices écrits dans chaque tampon de `triangles`.
    nombres: [u32; VOISINES_MAX],
    /// Maillage que portent `sommets` et `triangles`.
    nappe: Option<Arc<Nappe>>,
}

impl RenduMasque {
    /// `disposition_panorama` et `disposition_photo` : groupes 0 et 1 de `photo.wgsl` ; `format` : celui de sa cible.
    pub fn new(
        device: &wgpu::Device,
        disposition_panorama: &wgpu::BindGroupLayout,
        disposition_photo: &wgpu::BindGroupLayout,
        format: wgpu::TextureFormat,
    ) -> Self {
        let disposition = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("masque"),
            entries: &[entree_uniforme(0, wgpu::ShaderStages::VERTEX_FRAGMENT)],
        });
        let uniformes =
            [(); VOISINES_MAX].map(|()| creer_uniforme(device, size_of::<UniformeMasque>()));
        let groupes = uniformes.each_ref().map(|uniforme| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("masque"),
                layout: &disposition,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniforme.as_entire_binding(),
                }],
            })
        });
        let tampon = |octets: usize, usage: wgpu::BufferUsages| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("sol sous le véhicule"),
                size: octets as u64,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let dispositions = [disposition_panorama, disposition_photo, &disposition];
        Self {
            pipeline: creer_pipeline(device, dispositions, format),
            uniformes,
            groupes,
            sommets: tampon(SOMMETS * OCTETS_PAR_SOMMET, wgpu::BufferUsages::VERTEX),
            triangles: [(); VOISINES_MAX]
                .map(|()| tampon(INDICES_MAX * size_of::<u16>(), wgpu::BufferUsages::INDEX)),
            nombres: [0; VOISINES_MAX],
            nappe: None,
        }
    }

    /// Écrit les uniformes de `masque`, et son maillage s'il a changé, à faire avant de le dessiner.
    pub fn ecrire(&mut self, queue: &wgpu::Queue, masque: &Masque) {
        for (tampon, uniforme) in self.uniformes.iter().zip(&masque.uniformes) {
            queue.write_buffer(tampon, 0, bytemuck::bytes_of(uniforme));
        }
        let a_jour = self
            .nappe
            .as_ref()
            .is_some_and(|nappe| Arc::ptr_eq(nappe, &masque.nappe));
        if !a_jour {
            self.ecrire_le_maillage(queue, &masque.nappe);
            self.nappe = Some(Arc::clone(&masque.nappe));
        }
    }

    fn ecrire_le_maillage(&mut self, queue: &wgpu::Queue, nappe: &Nappe) {
        let sommets: Vec<[f32; 7]> = nappe
            .sommets
            .iter()
            .map(
                |Sommet {
                     point,
                     hauteur,
                     sol,
                 }| {
                    let ([part, autre], [etirement, autre_etirement]) = (sol.parts, sol.etirements);
                    [
                        point.est,
                        point.nord,
                        *hauteur,
                        part,
                        autre,
                        etirement,
                        autre_etirement,
                    ]
                    .map(|v| v as f32)
                },
            )
            .collect();
        queue.write_buffer(&self.sommets, 0, bytemuck::cast_slice(&sommets));
        for (rang, tampon) in self.triangles.iter().enumerate() {
            // Une écriture se fait par 4 octets : deux indices de 16 bits.
            let mut indices = nappe.triangles(rang);
            self.nombres[rang] = indices.len() as u32;
            indices.resize(indices.len().next_multiple_of(2), 0);
            queue.write_buffer(tampon, 0, bytemuck::cast_slice(&indices));
        }
    }

    /// Dessine le sol caché par-dessus la photo ; le groupe 1 de `photo.wgsl` est déjà lié à la passe.
    pub fn dessiner(&self, passe: &mut wgpu::RenderPass<'_>, masque: &Masque) {
        passe.set_pipeline(&self.pipeline);
        passe.set_vertex_buffer(0, self.sommets.slice(..));
        for (rang, panorama) in masque.panoramas.iter().enumerate() {
            if self.nombres[rang] == 0 {
                continue;
            }
            passe.set_bind_group(0, &panorama.groupe, &[]);
            passe.set_bind_group(2, &self.groupes[rang], &[]);
            passe.set_index_buffer(self.triangles[rang].slice(..), wgpu::IndexFormat::Uint16);
            passe.draw_indexed(0..self.nombres[rang], 0, 0..1);
        }
    }
}

/// La couleur d'une passe recouvre l'image selon son opacité ; la photo, elle, reste opaque.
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
        label: Some("masque"),
        source: wgpu::ShaderSource::Wgsl(
            concat!(
                include_str!("../photo/panorama.wgsl"),
                include_str!("../photo/photo.wgsl"),
                include_str!("masque.wgsl")
            )
            .into(),
        ),
    });
    let agencement = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("masque"),
        bind_group_layouts: &dispositions.map(Some),
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("masque"),
        layout: Some(&agencement),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_sol"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: OCTETS_PAR_SOMMET as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &ATTRIBUTS_D_UN_SOMMET,
            })],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs_sol"),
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

#[cfg(test)]
mod tests {
    use coeur::dessus::contour::{CLIO_5_BLANCHE, Contour};
    use coeur::dessus::pose::{
        OrigineHauteur, OrigineInclinaison, OrigineSigmaSol, PoseDessus, SigmaInclinaison,
    };
    use coeur::dessus::raccords::camera::Sol;
    use coeur::dessus::source::Source;
    use coeur::dessus::terrain::COTE_VUE;
    use coeur::inclinaison::verticale_depuis_composantes;
    use coeur::repere::PointLocal;
    use coeur::vue::Vue;
    use geo::geodesie::LonLat;

    use super::*;
    use crate::dessus::rendu_dessus::RenduDessus;
    use crate::photo::panorama::{FORMAT_TEXTURE, Panorama, creer_disposition};
    use crate::photo::rendu_photo::hors_ecran::{
        image, lire_image, peripherique, peripherique_avec,
    };
    use crate::photo::rendu_photo::{Envoi, Image, Parametres, ProjectionImage, RenduPhoto};

    type Peripherique = (wgpu::Device, wgpu::Queue);

    const TAILLE: [u32; 2] = [320, 192];
    const SANS_TABLE: [i32; ENTREES_MAX] = [-1; ENTREES_MAX];
    const RELEVE: Contour = Contour::Releve(&CLIO_5_BLANCHE);
    const CAP: f64 = 35.0;
    /// Montée de la route vers l'est et vers le nord, à quoi s'ajoute une bosse devant la photo affichée.
    const MONTEE: [f64; 2] = [0.03, -0.05];
    /// Couleurs unies des trois photos : affichée, précédente, suivante.
    const COULEURS: [[u8; 3]; 3] = [[220, 40, 40], [40, 220, 40], [40, 40, 220]];
    const NOIR: [u8; 3] = [0, 0, 0];
    /// Lacet et tangage (degrés) : vers l'avant, vers l'arrière et de côté en regardant le véhicule, puis à la verticale.
    const REGARDS: [(f64, f64); 4] = [(0.0, -35.0), (180.0, -35.0), (90.0, -45.0), (0.0, -90.0)];

    fn hauteur_de_la_route(est: f64, nord: f64) -> f64 {
        let bosse = 0.25 * (-((est - 2.0).powi(2) + (nord - 3.0).powi(2)) / 8.0).exp();
        MONTEE[0] * est + MONTEE[1] * nord + bosse
    }

    fn route() -> Grille {
        let demi = (COTE_VUE / 2) as f64;
        let altitudes = (0..COTE_VUE * COTE_VUE)
            .map(|k| {
                let (est, nord) = ((k % COTE_VUE) as f64 - demi, (k / COTE_VUE) as f64 - demi);
                300.0 + hauteur_de_la_route(est, nord)
            })
            .collect();
        Grille::nouvelle(COTE_VUE, altitudes).expect("grille")
    }

    /// La photo affichée, puis ses voisines à `avances` m devant elle, sur la route en pente, caméras penchées.
    struct Scene {
        route: Grille,
        contour: Contour,
        poses: Vec<PoseDessus>,
        positions: Vec<PointLocal>,
    }

    impl Scene {
        fn nouvelle(contour: Contour, avances: &[f64]) -> Self {
            let route = route();
            let (sin, cos) = CAP.to_radians().sin_cos();
            let positions: Vec<PointLocal> = std::iter::once(&0.0)
                .chain(avances)
                .map(|avance| PointLocal {
                    est: avance * sin,
                    nord: avance * cos,
                })
                .collect();
            let inclinaisons = [(2.5, -1.5), (-1.0, 2.0), (1.5, 1.0)];
            let poses = positions
                .iter()
                .zip(inclinaisons)
                .map(|(p, inclinaison)| pose(route.altitude(p.est, p.nord), inclinaison))
                .collect();
            Self {
                route,
                contour,
                poses,
                positions,
            }
        }

        fn photo(&self, rang: usize) -> PhotoDessus<'_> {
            PhotoDessus::nouvelle(self.positions[rang], &self.poses[rang], &self.contour)
        }

        fn voisines(&self) -> Vec<PhotoDessus<'_>> {
            (1..self.poses.len()).map(|rang| self.photo(rang)).collect()
        }

        fn photos<'a>(&'a self, voisines: &'a [PhotoDessus<'a>]) -> Photos<'a> {
            Photos {
                affichee: self.photo(0),
                voisines,
                sol: Some(&self.route),
            }
        }

        /// Panorama de la photo `rang` : `sol(est, nord)` sur la route, `vehicule` sous son contour, gris au-dessus. Le
        /// véhicule est un peu plus petit que le contour, dont les relevés ont une marge.
        fn panorama(
            &self,
            rang: usize,
            vehicule: Option<[u8; 3]>,
            sol: impl Fn(f64, f64) -> [u8; 3],
        ) -> Arc<Image> {
            let voisines = self.voisines();
            let photos = self.photos(&voisines);
            let photo = self.photo(rang);
            let camera = photos.camera_dans_les_sommets(&photo);
            image(2048, 1024, |x, y| {
                let place = |v: u32, taille: f64| (f64::from(v) + 0.5) / taille;
                let rayon = photo
                    .projection()
                    .direction_vraie(place(x, 2048.0), place(y, 1024.0));
                let Some(point) = point_de_la_route(&self.route, camera, rayon) else {
                    return [128; 3];
                };
                match vehicule {
                    Some(couleur)
                        if photo.cache(plus_loin(photo.position, point), Some(&self.route)) =>
                    {
                        couleur
                    }
                    _ => sol(point.est, point.nord),
                }
            })
        }
    }

    fn pose(niveau: f64, (avant, droite): (f64, f64)) -> PoseDessus {
        PoseDessus {
            position: LonLat {
                lon: 5.0,
                lat: 47.0,
            },
            cap: CAP,
            hauteur: 1.9,
            origine_hauteur: OrigineHauteur::Profil,
            hauteur_sigma: 0.04,
            verticale_vraie: verticale_depuis_composantes(avant, droite, CAP),
            sigma_inclinaison: SigmaInclinaison::egale(0.5),
            origine_inclinaison: OrigineInclinaison::Route,
            sol_plat: None,
            niveau_sol: Some(niveau),
            sigma_sol: 0.02,
            origine_sigma_sol: OrigineSigmaSol::LidarHd,
        }
    }

    /// Point de la route dans la direction `rayon` depuis `camera`, à 14 m au plus, par le calcul des raccords.
    fn point_de_la_route(
        route: &Grille,
        [est, nord, haut]: [f64; 3],
        rayon: [f64; 3],
    ) -> Option<PointLocal> {
        let origine = [est, nord, haut + route.altitude(0.0, 0.0)];
        let [est, nord, _] = Sol::nouveau(Some(route)).croiser(origine, rayon, 14.0)?;
        Some(PointLocal { est, nord })
    }

    /// Le point, 10 % plus loin de la caméra.
    fn plus_loin(camera: PointLocal, point: PointLocal) -> PointLocal {
        PointLocal {
            est: camera.est + 1.1 * (point.est - camera.est),
            nord: camera.nord + 1.1 * (point.nord - camera.nord),
        }
    }

    fn damier(est: f64, nord: f64) -> [u8; 3] {
        if (est.floor() + nord.floor()).rem_euclid(2.0) < 0.5 {
            [250, 250, 20]
        } else {
            [20, 20, 250]
        }
    }

    fn uni(couleur: [u8; 3]) -> Arc<Image> {
        image(64, 32, move |_, _| couleur)
    }

    fn envois(base: Arc<Image>) -> Vec<Envoi> {
        let photo = Envoi::NouvellePhoto {
            grille: None,
            couches: 0,
        };
        vec![photo, Envoi::Base(base)]
    }

    fn parametres((lacet, tangage): (f64, f64), vehicule_masque: bool) -> Parametres {
        Parametres {
            vue: Vue {
                lacet: lacet.to_radians(),
                tangage: tangage.to_radians(),
                champ_vertical: 80.0_f64.to_radians(),
                roulis: 0.0,
            },
            rapport: f64::from(TAILLE[0]) / f64::from(TAILLE[1]),
            decentrage: [0.0, 0.0],
            taille_pixels: TAILLE.map(|n| n as f32),
            projection: ProjectionImage::Equirectangulaire,
            fond: [0.2, 0.2, 0.2],
            reglage: [1.0, 1.0],
            vehicule_masque,
        }
    }

    fn sous_le_vehicule<'a>(photos: &Photos<'a>) -> SousLeVehicule<'a> {
        SousLeVehicule {
            photos: *photos,
            limite: None,
        }
    }

    /// Masque de `sol`, son maillage compris.
    fn masque_de(
        sol: &SousLeVehicule,
        accords: &[Accord],
        panoramas: Vec<PanoramaVoisin>,
    ) -> Option<Masque> {
        Masque::nouveau(sol, Arc::new(Nappe::nouvelle(sol)?), accords, panoramas)
    }

    fn sans_accord(photos: &Photos) -> Vec<Accord> {
        vec![Accord::default(); photos.voisines.len()]
    }

    fn masque(
        (device, queue): &Peripherique,
        photos: &Photos,
        images: Vec<Arc<Image>>,
    ) -> Option<Masque> {
        let disposition = creer_disposition(device);
        let panoramas = images
            .into_iter()
            .map(|base| {
                let mut panorama = Panorama::new(device, &disposition);
                for envoi in envois(base) {
                    panorama.appliquer(device, queue, envoi);
                }
                panorama.ecrire(queue, &SANS_TABLE);
                PanoramaVoisin {
                    groupe: panorama.groupe().clone(),
                    table: SANS_TABLE,
                }
            })
            .collect();
        let sol = sous_le_vehicule(photos);
        masque_de(&sol, &sans_accord(photos), panoramas)
    }

    /// La visionneuse qui montre `affichee`, avec le masque que donnent les images `voisines`.
    fn visionneuse(
        peripherique: &Peripherique,
        scene: &Scene,
        affichee: Arc<Image>,
        voisines: Vec<Arc<Image>>,
    ) -> RenduPhoto {
        let (device, queue) = peripherique;
        let mut rendu = RenduPhoto::new(device, FORMAT_TEXTURE);
        let debut = parametres(REGARDS[0], false);
        rendu.preparer_principale(device, queue, envois(affichee), &debut, &SANS_TABLE, TAILLE);
        let photos_voisines = scene.voisines();
        let masque = masque(peripherique, &scene.photos(&photos_voisines), voisines);
        assert!(masque.is_some(), "masque attendu");
        rendu.definir_le_masque(device, queue, masque);
        rendu
    }

    fn dessiner(
        (device, queue): &Peripherique,
        rendu: &mut RenduPhoto,
        regard: (f64, f64),
        vehicule_masque: bool,
    ) -> Vec<[u8; 4]> {
        let parametres = parametres(regard, vehicule_masque);
        rendu.preparer_principale(device, queue, Vec::new(), &parametres, &SANS_TABLE, TAILLE);
        lire_image(device, queue, TAILLE, |passe| rendu.recopier(passe))
    }

    /// Point de la route au centre du pixel `rang` de l'image.
    fn point_du_pixel(photos: &Photos, regard: (f64, f64), rang: usize) -> Option<PointLocal> {
        let (x, y) = (rang % TAILLE[0] as usize, rang / TAILLE[0] as usize);
        let normalise = |v: usize, taille: u32| (v as f64 + 0.5) / f64::from(taille) * 2.0 - 1.0;
        let vise = parametres(regard, false);
        let (lacet, tangage) = vise.vue.direction(
            normalise(x, TAILLE[0]),
            -normalise(y, TAILLE[1]),
            vise.rapport,
        );
        let (tour, demi_tour) = (std::f64::consts::TAU, std::f64::consts::PI);
        let rayon = photos
            .affichee
            .projection()
            .direction_vraie(lacet / tour + 0.5, 0.5 - tangage / demi_tour);
        let camera = photos.camera_dans_les_sommets(&photos.affichee);
        point_de_la_route(photos.sol?, camera, rayon)
    }

    fn peripherique_ou_arret() -> Option<Peripherique> {
        let peripherique = peripherique();
        if peripherique.is_none() {
            println!("aucun adaptateur graphique : essai de rendu non exécuté");
        }
        peripherique
    }

    fn proche(a: [u8; 4], b: [u8; 3], tolerance: u8) -> bool {
        a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= tolerance)
    }

    #[test]
    fn le_masque_montre_les_tuiles_hd_sans_rendu_de_la_vue_du_dessus() {
        let Some(peripherique) = peripherique_ou_arret() else {
            return;
        };
        let (device, queue) = &peripherique;
        let [rouge, vert, bleu] = COULEURS;
        let scene = Scene::nouvelle(RELEVE, &[-5.0]);
        let voisines = scene.voisines();
        let photos = scene.photos(&voisines);
        // La voisine : base verte, et une seule tuile HD, bleue, qui couvre tout le panorama
        let grille = crate::photo::rendu_photo::Grille {
            largeur_tuile: 64,
            hauteur_tuile: 32,
            colonnes: 1,
            lignes: 1,
        };
        let mut dessus = RenduDessus::new(device, &creer_disposition(device), false, queue);
        let envois_de_la_voisine = vec![
            Envoi::NouvellePhoto {
                grille: Some(grille),
                couches: 1,
            },
            Envoi::Base(uni(vert)),
            Envoi::Tuile {
                couche: 0,
                image: uni(bleu),
            },
        ];
        dessus.appliquer_aux_voisines(device, queue, Cote::Precedente, envois_de_la_voisine);
        let mut table = SANS_TABLE;
        table[0] = 0;
        let accords = sans_accord(&photos);
        let entrees = EntreesDuMasque {
            affichee: photos.affichee,
            voisines: photos.voisines.to_vec(),
            accords: &accords,
            tables: vec![(Cote::Precedente, table)],
            sol: photos.sol,
            limite: None,
            nappe: Arc::new(Nappe::nouvelle(&sous_le_vehicule(&photos)).expect("contour relevé")),
        };
        let masque = dessus.masque_de_la_visionneuse(queue, &entrees);
        assert!(masque.is_some(), "masque attendu");
        let mut rendu = RenduPhoto::new(device, FORMAT_TEXTURE);
        let debut = parametres(REGARDS[1], false);
        let affichee = envois(uni(rouge));
        rendu.preparer_principale(device, queue, affichee, &debut, &SANS_TABLE, TAILLE);
        rendu.definir_le_masque(device, queue, masque);
        let pixels = dessiner(&peripherique, &mut rendu, REGARDS[1], true);
        let compter = |couleur| pixels.iter().filter(|p| proche(**p, couleur, 3)).count();
        assert!(compter(bleu) > 1_000, "{} pixels en HD", compter(bleu));
        assert_eq!(compter(vert), 0, "pixels restés en SD");
    }

    #[test]
    fn le_motif_du_sol_est_a_sa_place_sous_le_vehicule() {
        let Some(peripherique) = peripherique_ou_arret() else {
            return;
        };
        let scene = Scene::nouvelle(RELEVE, &[-5.0, 5.0]);
        let magenta = Some([255, 0, 255]);
        let mut rendu = visionneuse(
            &peripherique,
            &scene,
            scene.panorama(0, Some(NOIR), damier),
            vec![
                scene.panorama(1, magenta, damier),
                scene.panorama(2, magenta, damier),
            ],
        );
        let voisines = scene.voisines();
        let photos = scene.photos(&voisines);
        // Loin d'un bord de case : la texture d'une voisine rasante est floue de plusieurs centimètres
        let au_milieu = |v: f64| (v - v.round()).abs() > 0.25;
        for regard in REGARDS {
            let pixels = dessiner(&peripherique, &mut rendu, regard, true);
            let mut compares = 0;
            for (rang, &pixel) in pixels.iter().enumerate() {
                let Some(point) = point_du_pixel(&photos, regard, rang) else {
                    continue;
                };
                if photos.source(point) == Source::Affichee {
                    continue;
                }
                assert!(
                    !proche(pixel, [255, 0, 255], 40) && !proche(pixel, NOIR, 40),
                    "{regard:?}, {point:?} : ni trou ni véhicule, {pixel:?}"
                );
                if au_milieu(point.est) && au_milieu(point.nord) {
                    let attendu = damier(point.est, point.nord);
                    assert!(
                        proche(pixel, attendu, 12),
                        "{regard:?}, {point:?} : {pixel:?} au lieu de {attendu:?}"
                    );
                    compares += 1;
                }
            }
            assert!(compares > 1000, "{regard:?} : {compares} pixels comparés");
        }
    }

    #[test]
    fn chaque_pixel_melange_les_photos_selon_les_parts_du_coeur() {
        let Some(peripherique) = peripherique_ou_arret() else {
            return;
        };
        // Deux voisines, une seule, puis une trop proche : son véhicule cache presque tout le même sol
        for (avances, reste_du_vehicule) in
            [(&[-5.0, 5.0][..], false), (&[6.0], true), (&[1.0], true)]
        {
            let scene = Scene::nouvelle(RELEVE, avances);
            let images = (1..=avances.len()).map(|k| uni(COULEURS[k])).collect();
            let mut rendu = visionneuse(&peripherique, &scene, uni(COULEURS[0]), images);
            let voisines = scene.voisines();
            let photos = scene.photos(&voisines);
            let sol = sous_le_vehicule(&photos);
            let (mut vehicule, mut melanges) = (0, 0);
            for regard in REGARDS {
                let pixels = dessiner(&peripherique, &mut rendu, regard, true);
                let mut differents = 0;
                for (rang, &pixel) in pixels.iter().enumerate() {
                    let point = point_du_pixel(&photos, regard, rang);
                    let parts = point.map_or([0.0; 2], |p| sol.parts(p));
                    let reste = 1.0 - parts[0] - parts[1];
                    let attendue = std::array::from_fn(|c| {
                        let canal = |k: usize| f64::from(COULEURS[k][c]);
                        (reste * canal(0) + parts[0] * canal(1) + parts[1] * canal(2)).round() as u8
                    });
                    differents += usize::from(!proche(pixel, attendue, 4));
                    assert!(
                        reste_du_vehicule || proche(pixel, attendue, 12),
                        "{avances:?} {regard:?} {point:?} : {pixel:?}, {attendue:?}"
                    );
                    melanges += usize::from(parts.iter().any(|part| (0.1..0.9).contains(part)));
                    let cache = point.is_some_and(|p| photos.affichee.cache(p, photos.sol));
                    vehicule += usize::from(cache && reste > 0.99);
                }
                // Le maillage interpole la règle ; là où le véhicule reste, il adoucit son bord franc sur une maille
                let permis = if reste_du_vehicule { 5 } else { 1 } * pixels.len() / 100;
                assert!(differents < permis, "{avances:?} {regard:?} : {differents}");
            }
            assert!(melanges > 1000, "{avances:?} : {melanges} pixels fondus");
            assert_eq!(
                vehicule > 1000,
                reste_du_vehicule,
                "{avances:?} : {vehicule}"
            );
        }
    }

    #[test]
    fn le_sol_reconstitue_s_arrete_avant_la_droite_de_largeur() {
        let Some(peripherique) = peripherique_ou_arret() else {
            return;
        };
        let (device, queue) = &peripherique;
        let scene = Scene::nouvelle(RELEVE, &[-5.0, 5.0]);
        let images = || vec![uni(COULEURS[1]), uni(COULEURS[2])];
        let mut rendu = visionneuse(&peripherique, &scene, uni(COULEURS[0]), images());
        let voisines = scene.voisines();
        let photos = scene.photos(&voisines);
        let panoramas = masque(&peripherique, &photos, images())
            .expect("masque")
            .panoramas;
        // Une droite de biais, qui traverse le véhicule
        let limite = Limite {
            sens: [0.6, 0.8],
            distance: 1.5,
        };
        let sol = SousLeVehicule {
            limite: Some(limite),
            ..sous_le_vehicule(&photos)
        };
        rendu.definir_le_masque(
            device,
            queue,
            masque_de(&sol, &sans_accord(&photos), panoramas),
        );
        let (mut au_dela, mut reconstitues) = (0, 0);
        for regard in REGARDS {
            let pixels = dessiner(&peripherique, &mut rendu, regard, true);
            for (rang, &pixel) in pixels.iter().enumerate() {
                let Some(p) = point_du_pixel(&photos, regard, rang) else {
                    continue;
                };
                let depassement = 0.6 * p.est + 0.8 * p.nord - limite.distance;
                let affichee = proche(pixel, COULEURS[0], 4);
                if depassement > 0.01 {
                    assert!(affichee, "{regard:?} {p:?} : {pixel:?}");
                    au_dela += usize::from(photos.affichee.cache(p, photos.sol));
                } else {
                    reconstitues += usize::from(!affichee);
                }
            }
        }
        assert!(
            au_dela > 1000 && reconstitues > 1000,
            "{au_dela} {reconstitues}"
        );
    }

    #[test]
    fn les_couleurs_des_voisines_sont_accordees() {
        let Some(peripherique) = peripherique_ou_arret() else {
            return;
        };
        let (device, queue) = &peripherique;
        let scene = Scene::nouvelle(RELEVE, &[-5.0, 5.0]);
        let (gris, sombre, clair) = ([120; 3], [80; 3], [170; 3]);
        let mut rendu = visionneuse(
            &peripherique,
            &scene,
            uni(gris),
            vec![uni(sombre), uni(clair)],
        );
        let voisines = scene.voisines();
        let photos = scene.photos(&voisines);
        let panoramas = masque(&peripherique, &photos, vec![uni(sombre), uni(clair)])
            .expect("masque")
            .panoramas;
        let sol = sous_le_vehicule(&photos);
        let accords = sol.accords(|source, _| {
            let [gris, sombre, clair] =
                [gris, sombre, clair].map(|c| c.map(|v| f32::from(v) / 255.0));
            match source {
                Source::Affichee => gris,
                Source::Voisine(0) => sombre,
                Source::Voisine(_) => clair,
            }
        });
        for regard in REGARDS {
            let avant = dessiner(&peripherique, &mut rendu, regard, true);
            assert!(avant.iter().any(|p| !proche(*p, gris, 20)), "{regard:?}");
        }
        rendu.definir_le_masque(device, queue, masque_de(&sol, &accords, panoramas));
        for regard in REGARDS {
            let apres = dessiner(&peripherique, &mut rendu, regard, true);
            assert!(apres.iter().all(|p| proche(*p, gris, 2)), "{regard:?}");
        }
    }

    #[test]
    fn sans_masquage_l_image_est_celle_d_une_visionneuse_sans_masque() {
        let Some(peripherique) = peripherique_ou_arret() else {
            return;
        };
        let (device, queue) = &peripherique;
        let scene = Scene::nouvelle(RELEVE, &[-5.0, 5.0]);
        let affichee = scene.panorama(0, Some(NOIR), damier);
        let mut nue = RenduPhoto::new(device, FORMAT_TEXTURE);
        let debut = parametres(REGARDS[0], false);
        nue.preparer_principale(
            device,
            queue,
            envois(affichee.clone()),
            &debut,
            &SANS_TABLE,
            TAILLE,
        );
        let voisines = vec![uni(COULEURS[1]), uni(COULEURS[2])];
        let mut rendu = visionneuse(&peripherique, &scene, affichee, voisines);
        for regard in REGARDS {
            let attendue = dessiner(&peripherique, &mut nue, regard, false);
            // Case cochée, mais un outil de photo est actif
            let outil = dessiner(&peripherique, &mut rendu, regard, false);
            assert!(outil == attendue, "{regard:?} : le véhicule est visible");
            let masquee = dessiner(&peripherique, &mut rendu, regard, true);
            assert!(masquee != attendue, "{regard:?} : le véhicule est masqué");
        }
        rendu.definir_le_masque(device, queue, None);
        for regard in REGARDS {
            // Case décochée : sans masque, la demande de la visionneuse n'a pas d'effet
            let decochee = dessiner(&peripherique, &mut rendu, regard, true);
            assert!(decochee == dessiner(&peripherique, &mut nue, regard, false));
        }
    }

    #[test]
    fn la_photo_n_est_refaite_que_si_le_masque_visible_change() {
        let Some(peripherique) = peripherique_ou_arret() else {
            return;
        };
        let (device, queue) = &peripherique;
        let scene = Scene::nouvelle(RELEVE, &[-5.0, 5.0]);
        let images = || vec![uni(COULEURS[1]), uni(COULEURS[2])];
        let mut rendu = visionneuse(&peripherique, &scene, uni(COULEURS[0]), images());
        let refaite = |rendu: &mut RenduPhoto, vehicule_masque| {
            let parametres = parametres(REGARDS[0], vehicule_masque);
            rendu.preparer_principale(device, queue, Vec::new(), &parametres, &SANS_TABLE, TAILLE)
        };
        assert!(
            !refaite(&mut rendu, false),
            "masque défini, mais pas montré"
        );
        assert!(refaite(&mut rendu, true), "véhicule masqué");
        assert!(!refaite(&mut rendu, true), "rien n'a changé");
        // Les mêmes panoramas, un sol plat, puis exactement le même masque
        let voisines = scene.voisines();
        let photos = scene.photos(&voisines);
        let panoramas = masque(&peripherique, &photos, images())
            .expect("masque")
            .panoramas;
        let a_plat = Photos {
            sol: None,
            ..photos
        };
        let sol = sous_le_vehicule(&a_plat);
        let nappe = || Arc::new(Nappe::nouvelle(&sol).expect("contour relevé"));
        let definir = |rendu: &mut RenduPhoto, nappe| {
            let masque = Masque::nouveau(&sol, nappe, &sans_accord(&photos), panoramas.clone());
            rendu.definir_le_masque(device, queue, masque);
        };
        let gardee = nappe();
        definir(&mut rendu, Arc::clone(&gardee));
        assert!(refaite(&mut rendu, true), "le masque a changé");
        definir(&mut rendu, gardee);
        assert!(!refaite(&mut rendu, true), "le même masque");
        assert!(refaite(&mut rendu, false), "un outil de photo est actif");
        definir(&mut rendu, nappe());
        assert!(
            !refaite(&mut rendu, false),
            "masque changé sans être montré"
        );
    }

    #[test]
    fn pas_de_masque_sans_contour_releve_ni_sans_voisine() {
        let Some(peripherique) = peripherique_ou_arret() else {
            return;
        };
        let images = || vec![uni(COULEURS[1]), uni(COULEURS[2])];
        let ellipse = Scene::nouvelle(Contour::Ellipse, &[-5.0, 5.0]);
        let voisines = ellipse.voisines();
        assert!(masque(&peripherique, &ellipse.photos(&voisines), images()).is_none());
        let seule = Scene::nouvelle(RELEVE, &[]);
        assert!(masque(&peripherique, &seule.photos(&[]), Vec::new()).is_none());
    }

    #[test]
    fn la_taille_de_l_uniforme_tient_dans_la_voie_gl() {
        assert!(size_of::<UniformeMasque>() <= 16 * 1024);
    }

    /// Médiane (ms) de 100 dessins de la photo gardée, carte graphique comprise ; la vue tourne d'un rien à chaque fois,
    /// sinon la photo ne serait pas refaite.
    fn duree_du_dessin(
        (device, queue): &Peripherique,
        rendu: &mut RenduPhoto,
        taille: [u32; 2],
        tangage: f64,
        vehicule_masque: bool,
    ) -> f64 {
        const CHAUFFE: usize = 10;
        const REPETITIONS: usize = 100;
        let mut durees: Vec<f64> = (0..CHAUFFE + REPETITIONS)
            .map(|k| {
                let parametres = Parametres {
                    rapport: f64::from(taille[0]) / f64::from(taille[1]),
                    taille_pixels: taille.map(|n| n as f32),
                    ..parametres((k as f64 * 0.01, tangage), vehicule_masque)
                };
                let debut = std::time::Instant::now();
                assert!(rendu.preparer_principale(
                    device,
                    queue,
                    Vec::new(),
                    &parametres,
                    &SANS_TABLE,
                    taille
                ));
                device
                    .poll(wgpu::PollType::wait_indefinitely())
                    .expect("fin du dessin");
                debut.elapsed().as_secs_f64() * 1000.0
            })
            .skip(CHAUFFE)
            .collect();
        durees.sort_by(f64::total_cmp);
        durees[REPETITIONS / 2]
    }

    /// `cargo test -p appli --release mesure_du_masque -- --ignored --nocapture`, seul (aucune autre commande).
    #[test]
    #[ignore = "mesure : à lancer seule, en --release"]
    fn mesure_du_masque() {
        let Some(peripherique) = peripherique_avec(wgpu::Limits::default()) else {
            println!("aucun adaptateur graphique");
            return;
        };
        let scene = Scene::nouvelle(RELEVE, &[-5.0, 5.0]);
        let grain = || image(8192, 4096, |x, y| [(x * 7 + y * 13) as u8; 3]);
        let mut rendu = visionneuse(&peripherique, &scene, grain(), vec![grain(), grain()]);
        for taille in [[1366, 768], [1920, 1080], [1920, 1200]] {
            for (vue, tangage) in [
                ("horizon", 0.0),
                ("35° vers le bas", -35.0),
                ("verticale", -90.0),
            ] {
                let [sans, avec] = [false, true].map(|masque| {
                    duree_du_dessin(&peripherique, &mut rendu, taille, tangage, masque)
                });
                println!("MESURE {taille:?}, {vue} : sans {sans:.1} ms, avec {avec:.1} ms");
            }
        }
    }

    #[test]
    fn dans_la_vue_filtre_les_vues_hors_vehicule() {
        let Some(peripherique) = peripherique_ou_arret() else {
            return;
        };
        let scene = Scene::nouvelle(RELEVE, &[-5.0, 5.0]);
        let voisines = scene.voisines();
        let masque = masque(
            &peripherique,
            &scene.photos(&voisines),
            vec![uni(COULEURS[1]), uni(COULEURS[2])],
        )
        .expect("masque");
        assert!(masque.dans_la_vue(&parametres((0.0, -35.0), true)));
        assert!(!masque.dans_la_vue(&parametres((0.0, 30.0), true)));
        let zoom_horizon = Parametres {
            vue: Vue {
                lacet: 0.0,
                tangage: 0.0,
                champ_vertical: 20.0_f64.to_radians(),
                roulis: 0.0,
            },
            ..parametres((0.0, 0.0), true)
        };
        assert!(!masque.dans_la_vue(&zoom_horizon));
        let plane = Parametres {
            projection: ProjectionImage::Plane {
                champ_horizontal: 60.0_f64.to_radians(),
            },
            ..parametres((0.0, -35.0), true)
        };
        assert!(!masque.dans_la_vue(&plane));
    }
}
