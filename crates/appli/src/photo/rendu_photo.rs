// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Affichage de la photo par la carte graphique (`photo.wgsl`) : texture de base (SD, ou HD entière) et, pour les
//! photos à 360°, tuiles HD dans un tableau de textures. Affichage seulement : aucune mesure ne s'appuie dessus.
//!
//! Limites de la voie GL (`downlevel_webgl2_defaults`) respectées : uniformes de 16 Ko, tableau de 256 couches au
//! plus, pas de storage buffer.

use std::sync::{Arc, Mutex, PoisonError};

use bytemuck::{Pod, Zeroable};
use coeur::vue::Vue;
use eframe::egui::{PaintCallbackInfo, Rect};
use eframe::egui_wgpu::wgpu;
use eframe::egui_wgpu::{CallbackResources, CallbackTrait, ScreenDescriptor};

use crate::dessus::rendu_masque::{Masque, RenduMasque};
use crate::photo::panorama::{Panorama, creer_disposition};
use crate::photo::photo_gardee::{Cle, PhotoGardee};
use crate::photo::table_couches::ENTREES_MAX;
use crate::simulation::rendu::{Cible as CibleDeSimulation, RenduSimulation, SimulationAPoser};
use coeur::simulation::cadrage::cadrer;

/// Couches du tableau de tuiles HD au plus.
/// 64 couches pour les tuiles du sol de la vue du dessus (moitié basse d'une grille de 16 × 8), plus celles que regarde
/// la visionneuse (valeur de départ, à ajuster à l'essai).
pub const COUCHES_MAX: usize = 80;
/// Couches de tuiles HD de la photo du second panneau : elle n'a pas les tuiles du sol de la vue du dessus (valeur de
/// départ, à ajuster à l'essai).
pub const COUCHES_SECOND: usize = 24;
#[cfg(test)]
use crate::photo::panorama::FORMAT_TEXTURE;

/// Image décodée, en RGBA 8 bits par canal (valeurs brutes : egui travaille en espace gamma).
pub struct Image {
    pub largeur: u32,
    pub hauteur: u32,
    pub rgba: Vec<u8>,
}

impl Image {
    /// Couleur moyenne (0 à 1) des 3 × 3 pixels autour de la place normalisée (`x`, `y`) d'un panorama, dont les bords
    /// gauche et droit se touchent.
    pub fn couleur_autour(&self, (x, y): (f64, f64)) -> [f32; 3] {
        if self.largeur == 0
            || self.hauteur == 0
            || self.rgba.len() < 4 * self.largeur as usize * self.hauteur as usize
        {
            return [0.0; 3];
        }
        let (largeur, hauteur) = (i64::from(self.largeur), i64::from(self.hauteur));
        let colonne = (x * largeur as f64).floor() as i64;
        let ligne = (y * hauteur as f64).floor() as i64;
        let mut somme = [0.0; 3];
        for (dx, dy) in (-1..=1).flat_map(|dy| (-1..=1).map(move |dx| (dx, dy))) {
            let place =
                (ligne + dy).clamp(0, hauteur - 1) * largeur + (colonne + dx).rem_euclid(largeur);
            let pixel = &self.rgba[4 * place as usize..][..3];
            for (total, &canal) in somme.iter_mut().zip(pixel) {
                *total += f32::from(canal);
            }
        }
        somme.map(|total| total / (9.0 * 255.0))
    }
}

/// Découpage de la photo en tuiles HD.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grille {
    pub largeur_tuile: u32,
    pub hauteur_tuile: u32,
    pub colonnes: u32,
    pub lignes: u32,
}

/// Changement à appliquer aux textures, dans l'ordre d'arrivée.
pub enum Envoi {
    /// Nouvelle photo : vide la base et les tuiles ; `couches` couches de tuiles si la photo a une grille.
    NouvellePhoto {
        grille: Option<Grille>,
        couches: usize,
    },
    /// Image de base (SD, puis HD entière si elle arrive).
    Base(Arc<Image>),
    /// Tuile HD, dans une couche du tableau.
    Tuile { couche: usize, image: Arc<Image> },
}

/// Envois en attente, partagés entre l'interface et la carte graphique.
pub type FileEnvois = Arc<Mutex<Vec<Envoi>>>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ProjectionImage {
    Equirectangulaire,
    /// Photo plane vue d'après son champ horizontal, en radians.
    Plane {
        champ_horizontal: f64,
    },
}

/// Ce qui change à chaque image.
#[derive(Clone, Copy)]
pub struct Parametres {
    pub vue: Vue,
    /// Largeur / hauteur de la zone d'affichage.
    pub rapport: f64,
    /// Place du centre de la zone dans le plan de l'image (droite, haut), à une unité de la caméra : (0, 0) pour la
    /// visionneuse ; la loupe montre un extrait de la même perspective, hors de son centre.
    pub decentrage: [f64; 2],
    /// Taille de la zone d'affichage en pixels.
    pub taille_pixels: [f32; 2],
    pub projection: ProjectionImage,
    /// Couleur hors de l'image (photos planes).
    pub fond: [f32; 3],
    /// Luminosité et contraste en facteurs (1 = inchangé) : voir `reglage_image`.
    pub reglage: [f32; 2],
    /// Le véhicule est masqué, si un masque est défini ([`RenduPhoto::definir_le_masque`]). Sans effet sur la loupe.
    pub vehicule_masque: bool,
}

/// Panneau de la visionneuse, seule ou coupée en deux : chacun a son [`RenduPhoto`], donc ses textures.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Panneau {
    #[default]
    Principal,
    Second,
}

/// Rendu de la photo du second panneau. Les ressources des rappels d'egui sont rangées par type : cette enveloppe le
/// distingue du rendu principal.
pub struct SecondRendu(pub RenduPhoto);

impl Panneau {
    fn rendu(self, ressources: &CallbackResources) -> Option<&RenduPhoto> {
        match self {
            Self::Principal => ressources.get::<RenduPhoto>(),
            Self::Second => ressources.get::<SecondRendu>().map(|second| &second.0),
        }
    }

    fn rendu_a_preparer(self, ressources: &mut CallbackResources) -> Option<&mut RenduPhoto> {
        match self {
            Self::Principal => ressources.get_mut::<RenduPhoto>(),
            Self::Second => ressources
                .get_mut::<SecondRendu>()
                .map(|second| &mut second.0),
        }
    }
}

/// Ce que dessine un rappel : la photo de la visionneuse, ou celle de la loupe (disque, vue et taille à elle).
/// Chaque cible a son uniforme : ils sont écrits tous deux avant le dessin de l'image.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cible {
    Principale,
    Loupe,
}

impl Cible {
    fn indice(self) -> usize {
        match self {
            Self::Principale => 0,
            Self::Loupe => 1,
        }
    }
}

/// Contenu de l'uniforme de `photo.wgsl` ; chaque champ est un `vec4` (voir le shader).
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct Uniforme {
    vue: [f32; 4],
    taille: [f32; 4],
    image: [f32; 4],
    fond: [f32; 4],
    disque: [f32; 4],
    droite: [f32; 4],
    haut: [f32; 4],
    avant: [f32; 4],
    reglage: [f32; 4],
}

/// Axes de la caméra (droite, haut, avant) dans le repère de la photo, avec un quatrième composant nul.
fn axes_de_la_vue(vue: &Vue) -> [[f32; 4]; 3] {
    let (droite, haut, avant) = vue.axes();
    [droite, haut, avant].map(|[x, y, z]| [x as f32, y as f32, z as f32, 0.0])
}

/// Échantillons par pixel dans le shader : 1 quand un texel de la photo couvre au moins un pixel de l'écran
/// (grossissement : un point au centre suffit), 4 (2×2) sinon. Tailles angulaires au centre de l'écran.
/// `largeur_texels` : largeur effective de la meilleure image présente (colonnes × largeur de tuile si la grille
/// de tuiles est active, sinon largeur de la base).
fn echantillons_par_pixel(
    champ_vertical: f64,
    hauteur_pixels: f32,
    projection: ProjectionImage,
    largeur_texels: u32,
) -> u32 {
    let pixel = 2.0 * (champ_vertical / 2.0).tan() / f64::from(hauteur_pixels.max(1.0));
    let largeur_texels = f64::from(largeur_texels.max(1));
    let texel = match projection {
        ProjectionImage::Equirectangulaire => std::f64::consts::TAU / largeur_texels,
        ProjectionImage::Plane { champ_horizontal } => {
            2.0 * (champ_horizontal / 2.0).tan() / largeur_texels
        }
    };
    if texel >= pixel { 1 } else { 4 }
}

impl Uniforme {
    fn new(parametres: &Parametres, cible: Cible, echantillons: u32) -> Self {
        let (projection, demi_largeur) = match parametres.projection {
            ProjectionImage::Equirectangulaire => (0.0, 0.0),
            ProjectionImage::Plane { champ_horizontal } => (1.0, (champ_horizontal / 2.0).tan()),
        };
        let [largeur, hauteur] = parametres.taille_pixels;
        let [droite, haut, avant] = axes_de_la_vue(&parametres.vue);
        let [vers_la_droite, vers_le_haut] = parametres.decentrage.map(|d| d as f32);
        let avant =
            std::array::from_fn(|i| avant[i] + droite[i] * vers_la_droite + haut[i] * vers_le_haut);
        Self {
            vue: [
                parametres.vue.lacet as f32,
                parametres.vue.tangage as f32,
                (parametres.vue.champ_vertical / 2.0).tan() as f32,
                parametres.rapport as f32,
            ],
            taille: [
                largeur,
                hauteur,
                2.0 / largeur.max(1.0),
                2.0 / hauteur.max(1.0),
            ],
            image: [
                projection,
                demi_largeur as f32,
                0.0, // rapport de l'image : rempli par `RenduPhoto`, qui connaît la texture de base
                0.0,
            ],
            fond: [
                parametres.fond[0],
                parametres.fond[1],
                parametres.fond[2],
                1.0,
            ],
            disque: [
                f32::from(u8::from(cible == Cible::Loupe)),
                echantillons as f32,
                0.0,
                0.0,
            ],
            droite,
            haut,
            avant,
            reglage: [parametres.reglage[0], parametres.reglage[1], 0.0, 0.0],
        }
    }
}

/// Ressources graphiques de la visionneuse, rangées dans les ressources des rappels d'egui. Le groupe de liaison du
/// panorama (base, tuiles, table des tuiles) est aussi prêté au rendu de la vue du dessus (`rendu_dessus`).
pub struct RenduPhoto {
    pipeline: wgpu::RenderPipeline,
    /// Disposition du groupe 0 (le panorama, `panorama.wgsl`).
    disposition_panorama: wgpu::BindGroupLayout,
    /// Disposition du groupe 1 (l'uniforme de `photo.wgsl`).
    disposition: wgpu::BindGroupLayout,
    format: wgpu::TextureFormat,
    panorama: Panorama,
    /// Uniformes et groupes de liaison (groupe 1) de chaque cible, dans l'ordre de `Cible::indice`.
    uniformes: [wgpu::Buffer; 2],
    groupes: [wgpu::BindGroup; 2],
    /// Dernier dessin de la visionneuse.
    gardee: PhotoGardee,
    /// Pipeline du véhicule masqué, créé au premier masque.
    rendu_masque: Option<RenduMasque>,
    masque: Option<Masque>,
    /// Change avec `masque` : fait partie de la clé de la photo gardée.
    version_du_masque: u64,
    /// Pipelines de la simulation, créés à la première.
    rendu_simulation: Option<RenduSimulation>,
    simulation: Option<SimulationAPoser>,
    /// Change avec `simulation`, comme `version_du_masque`.
    version_de_la_simulation: u64,
    /// Paramètres et table des tuiles de la photo à l'écran : l'export les reprend.
    affiche: Option<(Parametres, [i32; ENTREES_MAX])>,
    /// Essais : le véhicule compte comme masqué sans masque défini.
    #[cfg(test)]
    pub masque_suppose: bool,
}

/// Entrée de groupe de liaison pour un uniforme lu par les étapes `etapes`.
pub fn entree_uniforme(binding: u32, etapes: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: etapes,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

/// Tampon d'uniforme de `taille` octets.
pub fn creer_uniforme(device: &wgpu::Device, taille: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("uniforme"),
        size: taille as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// Octets d'images qu'on envoie à la carte graphique au plus par image affichée (valeur de départ, à ajuster à
/// l'essai) : au-delà, le reste attend l'image suivante.
const BUDGET_ENVOIS_PAR_IMAGE: usize = 12 * 1024 * 1024;

impl Envoi {
    /// Octets à envoyer à la carte graphique ; une nouvelle photo ne coûte rien (création de textures seulement).
    fn octets(&self) -> usize {
        match self {
            Self::NouvellePhoto { .. } => 0,
            Self::Base(image) | Self::Tuile { image, .. } => image.rgba.len(),
        }
    }
}

/// Nombre d'envois, pris dans l'ordre, à appliquer dans cette image d'après leur coût en octets : tous ceux qui
/// tiennent dans `budget`, et au moins un envoi d'image (coût non nul) même s'il dépasse le budget. Les envois
/// gratuits (coût nul) passent toujours ; on s'arrête au premier qui ne tient pas, pour garder l'ordre.
fn nombre_a_appliquer(couts: &[usize], budget: usize) -> usize {
    let mut total = 0;
    for (indice, &cout) in couts.iter().enumerate() {
        if cout > 0 && total > 0 && total + cout > budget {
            return indice;
        }
        total += cout;
    }
    couts.len()
}

/// Retire de la file les envois à appliquer dans cette image (voir `nombre_a_appliquer`) ; le reste y demeure.
pub fn prendre_envois(file: &mut Vec<Envoi>) -> Vec<Envoi> {
    let couts: Vec<usize> = file.iter().map(Envoi::octets).collect();
    let nombre = nombre_a_appliquer(&couts, BUDGET_ENVOIS_PAR_IMAGE);
    file.drain(..nombre).collect()
}

/// Table des couches sans celles dont la tuile attend encore dans la file : leur couche contient une image
/// périmée (la photo précédente, ou une tuile évincée), qu'on ne doit pas montrer.
pub fn table_sans_envois_en_attente(
    table: &[i32; ENTREES_MAX],
    file: &[Envoi],
) -> [i32; ENTREES_MAX] {
    let mut visible = *table;
    for envoi in file {
        if let Envoi::Tuile { couche, .. } = envoi {
            for entree in &mut visible {
                if *entree == *couche as i32 {
                    *entree = -1;
                }
            }
        }
    }
    visible
}

/// Vrai si la file porte encore une nouvelle photo ou une image de base : la carte graphique n'a pas encore le panorama de la
/// photo ouverte.
pub fn base_en_attente(file: &[Envoi]) -> bool {
    file.iter()
        .any(|envoi| matches!(envoi, Envoi::NouvellePhoto { .. } | Envoi::Base(_)))
}

impl RenduPhoto {
    /// Prépare le rendu vers une cible au format `format`.
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("photo"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(include_str!("panorama.wgsl"), include_str!("photo.wgsl")).into(),
            ),
        });
        let disposition_panorama = creer_disposition(device);
        let disposition = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("photo"),
            entries: &[entree_uniforme(0, wgpu::ShaderStages::VERTEX_FRAGMENT)],
        });
        let agencement = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("photo"),
            bind_group_layouts: &[Some(&disposition_panorama), Some(&disposition)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("photo"),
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
        });
        let uniformes = [(); 2].map(|()| creer_uniforme(device, size_of::<Uniforme>()));
        let groupes = uniformes.each_ref().map(|uniforme| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("photo"),
                layout: &disposition,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniforme.as_entire_binding(),
                }],
            })
        });
        Self {
            pipeline,
            disposition_panorama: disposition_panorama.clone(),
            disposition,
            format,
            panorama: Panorama::new(device, &disposition_panorama),
            uniformes,
            groupes,
            gardee: PhotoGardee::new(device, format),
            rendu_masque: None,
            masque: None,
            version_du_masque: 0,
            rendu_simulation: None,
            simulation: None,
            version_de_la_simulation: 0,
            affiche: None,
            #[cfg(test)]
            masque_suppose: false,
        }
    }

    /// Disposition du groupe 0 des shaders qui lisent le panorama.
    pub fn disposition_panorama(&self) -> &wgpu::BindGroupLayout {
        &self.disposition_panorama
    }

    /// Panorama de la photo affichée : la vue du dessus le lit aussi.
    pub fn panorama(&self) -> &Panorama {
        &self.panorama
    }

    /// Change ce qui masque le véhicule de la photo affichée ; `None` rend les panoramas des voisines. Un masque égal au
    /// précédent ne fait rien redessiner.
    pub fn definir_le_masque(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        masque: Option<Masque>,
    ) {
        if self.masque == masque {
            return;
        }
        if let Some(masque) = &masque {
            self.rendu_masque
                .get_or_insert_with(|| {
                    RenduMasque::new(
                        device,
                        &self.disposition_panorama,
                        &self.disposition,
                        self.format,
                    )
                })
                .ecrire(queue, masque);
        }
        self.masque = masque;
        self.version_du_masque += 1;
    }

    /// Change la simulation dessinée sur la photo affichée ; `None` l'ôte. Une simulation égale à la précédente ne fait
    /// rien redessiner. Vrai si elle change.
    pub fn definir_la_simulation(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        simulation: Option<SimulationAPoser>,
    ) -> bool {
        if self.simulation == simulation {
            return false;
        }
        match &simulation {
            Some(simulation) => {
                self.rendu_simulation
                    .get_or_insert_with(|| {
                        RenduSimulation::new(
                            device,
                            queue,
                            &self.disposition_panorama,
                            &self.disposition,
                            self.format,
                        )
                    })
                    .ecrire(device, queue, simulation);
            }
            None => {
                // Les pipelines restent : les refaire figerait l'affichage au retour de la simulation
                if let Some(rendu) = &mut self.rendu_simulation {
                    rendu.liberer_les_images();
                }
            }
        }
        self.simulation = simulation;
        self.version_de_la_simulation += 1;
        true
    }

    /// Applique les envois en attente et écrit les paramètres de cette image.
    #[cfg(test)]
    pub fn mettre_a_jour(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        envois: Vec<Envoi>,
        parametres: &Parametres,
        table: &[i32; ENTREES_MAX],
    ) -> Uniforme {
        self.appliquer_envois(device, queue, envois);
        self.ecrire_parametres(queue, Cible::Principale, parametres, table)
    }

    fn appliquer_envois(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, envois: Vec<Envoi>) {
        if !envois.is_empty() {
            self.gardee.perimer();
        }
        for envoi in envois {
            self.panorama.appliquer(device, queue, envoi);
        }
    }

    /// Comme `mettre_a_jour`, puis redessine la photo gardée, de `taille` pixels, si elle a changé ; vrai dans ce
    /// cas. Le dessin est soumis tout de suite : egui abandonne son encodeur quand la fenêtre n'a pas d'image à
    /// présenter, et la texture resterait alors périmée.
    pub fn preparer_principale(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        envois: Vec<Envoi>,
        parametres: &Parametres,
        table: &[i32; ENTREES_MAX],
        taille: [u32; 2],
    ) -> bool {
        self.appliquer_envois(device, queue, envois);
        self.affiche = Some((*parametres, *table));
        let uniforme = self.calculer_uniforme(Cible::Principale, parametres);
        let masquer = self.masque_a_dessiner(parametres);
        // Les maillages sont en directions d'un panorama : rien sur une photo plane.
        let simuler = self.simulation.is_some()
            && parametres.projection == ProjectionImage::Equirectangulaire;
        let vehicule_a_l_ecran = !(parametres.vehicule_masque && self.masque_defini());
        let cle = Cle {
            uniforme,
            table: *table,
            masque: masquer.then_some(self.version_du_masque),
            simulation: simuler.then_some(self.version_de_la_simulation),
            coupe: simuler && vehicule_a_l_ecran,
        };
        let Some(vue) = self.gardee.a_redessiner(device, taille, cle) else {
            return false;
        };
        self.ecrire_uniforme(queue, Cible::Principale, &uniforme, table);
        let mut encodeur =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        // Sortie le temps du dessin : elle lit la photo que ce rendu dessine.
        let mut simulation = if simuler {
            self.rendu_simulation.take()
        } else {
            None
        };
        if let Some(simulation) = &mut simulation {
            let cible = CibleDeSimulation {
                vue: &vue,
                taille,
                panorama: self.panorama.groupe(),
                uniforme: &self.groupes[Cible::Principale.indice()],
                vehicule_a_l_ecran,
            };
            simulation.dessiner(device, queue, &mut encodeur, &cible, |passe| {
                self.dessiner_la_photo(passe, parametres);
            });
        } else {
            let mut passe = passe_de_couche(&mut encodeur, &vue, true);
            self.dessiner_la_photo(&mut passe, parametres);
        }
        if simulation.is_some() {
            self.rendu_simulation = simulation;
        }
        queue.submit([encodeur.finish()]);
        true
    }

    /// La photo à l'écran rendue hors écran en `taille` pixels, seule puis avec `simulation`, dans le cadre 16:9 de la
    /// vue affichée (`simulation::cadrage`). `None` si aucune photo à 360° n'est à l'écran. La photo gardée n'est pas
    /// touchée ; l'uniforme et les copies sont réécrits au dessin suivant.
    pub fn rendre_pour_export(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        taille: [u32; 2],
        simulation: &SimulationAPoser,
    ) -> Option<[wgpu::Texture; 2]> {
        let limite = device.limits().max_texture_dimension_2d;
        if taille[0] == 0 || taille[1] == 0 || taille[0].max(taille[1]) > limite {
            return None;
        }
        let (orig_parametres, table) = self.affiche?;
        let mut parametres = orig_parametres;
        if parametres.projection != ProjectionImage::Equirectangulaire {
            return None;
        }
        parametres.vue.champ_vertical =
            cadrer(parametres.vue.champ_vertical, parametres.rapport).champ_vertical;
        parametres.rapport = f64::from(taille[0]) / f64::from(taille[1]);
        parametres.taille_pixels = taille.map(|n| n as f32);
        self.ecrire_parametres(queue, Cible::Principale, &parametres, &table);
        let images = [(), ()].map(|()| creer_image_exportee(device, taille, self.format));
        let [avant, apres] = &images;
        let vue = avant.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encodeur =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        self.dessiner_la_photo(&mut passe_de_couche(&mut encodeur, &vue, true), &parametres);
        queue.submit([encodeur.finish()]);
        self.rendre_la_simulation(device, queue, apres, &parametres, simulation);
        self.ecrire_parametres(queue, Cible::Principale, &orig_parametres, &table);
        Some(images)
    }

    /// La photo et, s'il y a lieu, son véhicule masqué.
    fn dessiner_la_photo(&self, passe: &mut wgpu::RenderPass<'_>, parametres: &Parametres) {
        self.dessiner(passe, Cible::Principale);
        if self.masque_a_dessiner(parametres) {
            self.masquer_le_vehicule(passe);
        }
    }

    /// Rend une vignette frontale de la photo affichée (pour le PDF du profil en travers) avec le véhicule masqué
    /// quand un masque est déjà présent ou fourni par `masque_temporaire`. Ne modifie pas l'état affiché.
    pub fn rendre_vignette_pdf(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        taille: [u32; 2],
        masque_temporaire: Option<Masque>,
    ) -> Option<CopieVignette> {
        let (mut parametres, table) = self.affiche?;
        let [largeur, hauteur] = taille;
        let limite = device.limits().max_texture_dimension_2d;
        if largeur == 0 || hauteur == 0 || largeur.max(hauteur) > limite {
            return None;
        }
        let rapport = f64::from(largeur) / f64::from(hauteur);
        if parametres.projection == ProjectionImage::Equirectangulaire {
            parametres.vue.lacet = 0.0;
            parametres.vue.tangage = -0.07;
            parametres.vue.champ_vertical =
                2.0 * ((85.0_f64.to_radians() * 0.5).tan() / rapport).atan();
        }
        parametres.rapport = rapport;
        parametres.taille_pixels = taille.map(|n| n as f32);
        parametres.vehicule_masque = true;

        let mut masque_pose = false;
        if self.masque.is_none() && masque_temporaire.is_some() {
            self.definir_le_masque(device, queue, masque_temporaire);
            masque_pose = true;
        }

        self.ecrire_parametres(queue, Cible::Principale, &parametres, &table);
        let cible = creer_image_exportee(device, taille, self.format);
        let alignement = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let octets_par_ligne = (largeur * 4).div_ceil(alignement) * alignement;
        let tampon = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("vignette PDF"),
            size: u64::from(octets_par_ligne) * u64::from(hauteur),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let mut encodeur =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let vue = cible.create_view(&wgpu::TextureViewDescriptor::default());
        self.dessiner_la_photo(&mut passe_de_couche(&mut encodeur, &vue, true), &parametres);
        encodeur.copy_texture_to_buffer(
            cible.as_image_copy(),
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

        if masque_pose {
            self.definir_le_masque(device, queue, None);
        }

        let bgra = matches!(
            self.format,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
        );
        Some(CopieVignette {
            device: device.clone(),
            tampon,
            largeur,
            hauteur,
            octets_par_ligne,
            bgra,
        })
    }

    fn masque_a_dessiner(&self, parametres: &Parametres) -> bool {
        parametres.vehicule_masque
            && self
                .masque
                .as_ref()
                .is_some_and(|m| m.dans_la_vue(parametres))
    }

    /// Dessine sur `cible` la photo et `simulation`, puis rend aux maillages ce qu'ils portaient pour l'écran.
    fn rendre_la_simulation(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        cible: &wgpu::Texture,
        parametres: &Parametres,
        simulation: &SimulationAPoser,
    ) {
        // Sorti le temps du dessin : il lit la photo que ce rendu dessine.
        let mut rendu = self.rendu_simulation.take().unwrap_or_else(|| {
            RenduSimulation::new(
                device,
                queue,
                &self.disposition_panorama,
                &self.disposition,
                self.format,
            )
        });
        rendu.ecrire(device, queue, simulation);
        let vue = cible.create_view(&wgpu::TextureViewDescriptor::default());
        let cible = CibleDeSimulation {
            vue: &vue,
            taille: [cible.width(), cible.height()],
            panorama: self.panorama.groupe(),
            uniforme: &self.groupes[Cible::Principale.indice()],
            vehicule_a_l_ecran: !(parametres.vehicule_masque && self.masque_defini()),
        };
        let mut encodeur =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        rendu.dessiner(device, queue, &mut encodeur, &cible, |passe| {
            self.dessiner_la_photo(passe, parametres);
        });
        queue.submit([encodeur.finish()]);
        if let Some(a_l_ecran) = &self.simulation {
            rendu.ecrire(device, queue, a_l_ecran);
        }
        rendu.liberer_les_copies();
        self.rendu_simulation = Some(rendu);
    }

    /// Les pipelines de la simulation sont prêts, et ses copies de la photo en mémoire.
    #[cfg(test)]
    pub fn etat_de_la_simulation(&self) -> (bool, bool) {
        let rendu = self.rendu_simulation.as_ref();
        (rendu.is_some(), rendu.is_some_and(|r| r.a_des_copies()))
    }

    /// De quoi masquer le véhicule est à la carte graphique.
    pub fn masque_defini(&self) -> bool {
        #[cfg(test)]
        if self.masque_suppose {
            return true;
        }
        self.masque.is_some()
    }

    /// Recopie la photo gardée sur toute la zone du rendu en cours.
    pub fn recopier(&self, passe: &mut wgpu::RenderPass<'_>) {
        self.gardee.recopier(passe);
    }

    /// Écrit les paramètres de `cible` pour cette image (les textures ne changent pas).
    pub fn ecrire_parametres(
        &self,
        queue: &wgpu::Queue,
        cible: Cible,
        parametres: &Parametres,
        table: &[i32; ENTREES_MAX],
    ) -> Uniforme {
        let uniforme = self.calculer_uniforme(cible, parametres);
        self.ecrire_uniforme(queue, cible, &uniforme, table);
        uniforme
    }

    fn calculer_uniforme(&self, cible: Cible, parametres: &Parametres) -> Uniforme {
        let echantillons = echantillons_par_pixel(
            parametres.vue.champ_vertical,
            parametres.taille_pixels[1],
            parametres.projection,
            self.panorama.largeur_texels(),
        );
        let mut uniforme = Uniforme::new(parametres, cible, echantillons);
        uniforme.image[2] = self.panorama.rapport_base();
        uniforme
    }

    fn ecrire_uniforme(
        &self,
        queue: &wgpu::Queue,
        cible: Cible,
        uniforme: &Uniforme,
        table: &[i32; ENTREES_MAX],
    ) {
        queue.write_buffer(
            &self.uniformes[cible.indice()],
            0,
            bytemuck::bytes_of(uniforme),
        );
        self.panorama.ecrire(queue, table);
    }

    /// Dessine la photo de `cible` sur toute la zone du rendu en cours.
    pub fn dessiner(&self, passe: &mut wgpu::RenderPass<'_>, cible: Cible) {
        passe.set_pipeline(&self.pipeline);
        passe.set_bind_group(0, self.panorama.groupe(), &[]);
        passe.set_bind_group(1, &self.groupes[cible.indice()], &[]);
        passe.draw(0..3, 0..1);
    }

    /// Remplace le véhicule par le sol des photos voisines, juste après [`RenduPhoto::dessiner`].
    fn masquer_le_vehicule(&self, passe: &mut wgpu::RenderPass<'_>) {
        if let (Some(rendu), Some(masque)) = (&self.rendu_masque, &self.masque) {
            rendu.dessiner(passe, masque);
        }
    }
}

/// Image d'export de `taille` pixels : on y dessine, la simulation la recopie, puis le processeur la lit.
fn creer_image_exportee(
    device: &wgpu::Device,
    [width, height]: [u32; 2],
    format: wgpu::TextureFormat,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("image exportée"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

/// Vignette rendue sur le GPU et copiée dans un tampon lisible sur un fil de fond.
pub struct CopieVignette {
    device: wgpu::Device,
    tampon: wgpu::Buffer,
    largeur: u32,
    hauteur: u32,
    octets_par_ligne: u32,
    bgra: bool,
}

impl CopieVignette {
    /// Attend la fin du rendu GPU puis convertit le tampon en pixels RGB8 serrés (ligne par ligne depuis le haut).
    pub fn lire_rgb8(self) -> Result<(u32, u32, Vec<u8>), String> {
        let (envoi, reception) = std::sync::mpsc::channel();
        self.tampon
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |resultat| {
                let _ = envoi.send(resultat);
            });
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| format!("attente de la carte graphique impossible : {e}"))?;
        reception
            .recv()
            .map_err(|e| format!("lecture de la vignette impossible : {e}"))?
            .map_err(|e| format!("lecture de la vignette impossible : {e}"))?;
        let brut = self
            .tampon
            .slice(..)
            .get_mapped_range()
            .map_err(|e| format!("tampon de vignette illisible : {e}"))?;
        let mut rgb = Vec::with_capacity((self.largeur * self.hauteur * 3) as usize);
        for y in 0..self.hauteur {
            let debut = (y * self.octets_par_ligne) as usize;
            let ligne = &brut[debut..debut + (self.largeur * 4) as usize];
            for px in ligne.as_chunks::<4>().0 {
                if self.bgra {
                    rgb.extend_from_slice(&[px[2], px[1], px[0]]);
                } else {
                    rgb.extend_from_slice(&[px[0], px[1], px[2]]);
                }
            }
        }
        drop(brut);
        self.tampon.unmap();
        Ok((self.largeur, self.hauteur, rgb))
    }
}

/// Passe de rendu sur `vue`, d'abord effacée en noir si `effacer`, sinon gardée telle qu'elle est.
pub fn passe_de_couche<'a>(
    encodeur: &'a mut wgpu::CommandEncoder,
    vue: &wgpu::TextureView,
    effacer: bool,
) -> wgpu::RenderPass<'a> {
    encodeur.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("photo"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: vue,
            resolve_target: None,
            depth_slice: None,
            ops: wgpu::Operations {
                load: if effacer {
                    wgpu::LoadOp::Clear(wgpu::Color::BLACK)
                } else {
                    wgpu::LoadOp::Load
                },
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

/// Taille en pixels entiers de la zone d'un rappel, comme egui la calcule pour son viewport : au moins 1 × 1, et au
/// plus `limite` de côté.
fn taille_de_la_zone(zone: Rect, ecran: &ScreenDescriptor, limite: u32) -> [u32; 2] {
    let info = PaintCallbackInfo {
        viewport: zone,
        clip_rect: zone,
        pixels_per_point: ecran.pixels_per_point,
        screen_size_px: ecran.size_in_pixels,
    };
    let viewport = info.viewport_in_pixels();
    [viewport.width_px, viewport.height_px].map(|cote| (cote.max(1) as u32).min(limite))
}

/// Rappel d'egui : photo à dessiner dans le rectangle de la visionneuse ou de la loupe. Les envois de textures
/// ne sont pris que par la visionneuse : la loupe montre les mêmes textures.
pub struct RappelPhoto {
    pub panneau: Panneau,
    pub cible: Cible,
    /// Zone du rappel, en points.
    pub zone: Rect,
    pub parametres: Parametres,
    pub table: [i32; ENTREES_MAX],
    pub envois: FileEnvois,
}

impl CallbackTrait for RappelPhoto {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        ecran: &ScreenDescriptor,
        _encodeur: &mut wgpu::CommandEncoder,
        ressources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        if let Some(rendu) = self.panneau.rendu_a_preparer(ressources) {
            match self.cible {
                Cible::Principale => {
                    let mut file = self.envois.lock().unwrap_or_else(PoisonError::into_inner);
                    let envois = prendre_envois(&mut file);
                    let table = table_sans_envois_en_attente(&self.table, &file);
                    drop(file);
                    let limite = device.limits().max_texture_dimension_2d;
                    let taille = taille_de_la_zone(self.zone, ecran, limite);
                    let parametres = &self.parametres;
                    rendu.preparer_principale(device, queue, envois, parametres, &table, taille);
                }
                Cible::Loupe => {
                    let file = self.envois.lock().unwrap_or_else(PoisonError::into_inner);
                    let table = table_sans_envois_en_attente(&self.table, &file);
                    drop(file);
                    rendu.ecrire_parametres(queue, Cible::Loupe, &self.parametres, &table);
                }
            }
        }
        Vec::new()
    }

    fn paint(
        &self,
        _info: PaintCallbackInfo,
        passe: &mut wgpu::RenderPass<'static>,
        ressources: &CallbackResources,
    ) {
        if let Some(rendu) = self.panneau.rendu(ressources) {
            match self.cible {
                Cible::Principale => rendu.recopier(passe),
                Cible::Loupe => rendu.dessiner(passe, Cible::Loupe),
            }
        }
    }
}

/// Rendu hors écran, pour les essais : un périphérique graphique, et une image lue sur la carte graphique.
#[cfg(test)]
pub mod hors_ecran {
    use std::future::Future;
    use std::pin::pin;
    use std::sync::Arc;
    use std::task::{Context, Poll, Wake, Waker};
    use std::thread::{self, Thread};

    use super::*;

    struct Reveil(Thread);

    impl Wake for Reveil {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }

    /// Attend la fin d'un calcul asynchrone de wgpu, sans exécuteur externe.
    fn bloquer<T>(futur: impl Future<Output = T>) -> T {
        let reveil = Waker::from(Arc::new(Reveil(thread::current())));
        let mut contexte = Context::from_waker(&reveil);
        let mut futur = pin!(futur);
        loop {
            match futur.as_mut().poll(&mut contexte) {
                Poll::Ready(valeur) => return valeur,
                Poll::Pending => thread::park(),
            }
        }
    }

    /// Périphérique graphique d'essai avec les limites les plus basses de la voie GL, ou `None` sans adaptateur
    /// (intégration continue).
    pub fn peripherique() -> Option<(wgpu::Device, wgpu::Queue)> {
        peripherique_avec(wgpu::Limits::downlevel_webgl2_defaults())
    }

    /// Périphérique graphique d'essai avec ces limites, ou `None` sans adaptateur.
    pub fn peripherique_avec(limites: wgpu::Limits) -> Option<(wgpu::Device, wgpu::Queue)> {
        ouvrir(wgpu::Backends::all(), limites)
    }

    /// Périphérique graphique d'essai par OpenGL, la voie de repli, ou `None` sans adaptateur.
    pub fn peripherique_gl() -> Option<(wgpu::Device, wgpu::Queue)> {
        ouvrir(
            wgpu::Backends::GL,
            wgpu::Limits::downlevel_webgl2_defaults(),
        )
    }

    fn ouvrir(voies: wgpu::Backends, limites: wgpu::Limits) -> Option<(wgpu::Device, wgpu::Queue)> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: voies,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adaptateur =
            bloquer(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
        bloquer(adaptateur.request_device(&wgpu::DeviceDescriptor {
            label: Some("essai"),
            required_limits: limites,
            ..Default::default()
        }))
        .ok()
    }

    /// Image de `largeur` × `hauteur` pixels dont chaque pixel vient de `couleur(x, y)`.
    pub fn image(largeur: u32, hauteur: u32, couleur: impl Fn(u32, u32) -> [u8; 3]) -> Arc<Image> {
        let mut rgba = Vec::with_capacity(4 * (largeur * hauteur) as usize);
        for y in 0..hauteur {
            for x in 0..largeur {
                let [r, g, b] = couleur(x, y);
                rgba.extend_from_slice(&[r, g, b, 255]);
            }
        }
        Arc::new(Image {
            largeur,
            hauteur,
            rgba,
        })
    }

    /// Rend `largeur` × `hauteur` pixels (largeur multiple de 64, pour l'alignement des lignes copiées) et rend
    /// les pixels RGBA, ligne par ligne depuis le haut.
    pub fn rendre(
        peripherique: &(wgpu::Device, wgpu::Queue),
        rendu: &mut RenduPhoto,
        envois: Vec<Envoi>,
        parametres: &Parametres,
        table: &[i32; ENTREES_MAX],
    ) -> Vec<[u8; 4]> {
        rendre_avec_loupe(peripherique, rendu, envois, parametres, table, None)
    }

    /// Comme `rendre`, avec en plus la loupe dans la même image : ses paramètres et le rectangle (x, y, largeur,
    /// hauteur, en pixels de l'image) où elle se dessine, comme le fait egui pour un rappel.
    pub fn rendre_avec_loupe(
        (device, queue): &(wgpu::Device, wgpu::Queue),
        rendu: &mut RenduPhoto,
        envois: Vec<Envoi>,
        parametres: &Parametres,
        table: &[i32; ENTREES_MAX],
        loupe: Option<(&Parametres, [f32; 4])>,
    ) -> Vec<[u8; 4]> {
        let taille = parametres.taille_pixels.map(|n| n as u32);
        rendu.mettre_a_jour(device, queue, envois, parametres, table);
        if let Some((parametres_loupe, _)) = loupe {
            rendu.ecrire_parametres(queue, Cible::Loupe, parametres_loupe, table);
        }
        lire_image(device, queue, taille, |passe| {
            rendu.dessiner(passe, Cible::Principale);
            if let Some((_, [x, y, l, h])) = loupe {
                passe.set_viewport(x, y, l, h, 0.0, 1.0);
                rendu.dessiner(passe, Cible::Loupe);
            }
        })
    }

    /// Remplit par `dessin` une image de `largeur` × `hauteur` pixels (largeur multiple de 64) et rend ses pixels.
    pub fn lire_image(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        [largeur, hauteur]: [u32; 2],
        dessin: impl FnOnce(&mut wgpu::RenderPass<'_>),
    ) -> Vec<[u8; 4]> {
        assert_eq!(largeur % 64, 0);
        let cible = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cible"),
            size: wgpu::Extent3d {
                width: largeur,
                height: hauteur,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT_TEXTURE,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let lecture = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("lecture"),
            size: u64::from(4 * largeur * hauteur),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encodeur =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let vue = cible.create_view(&wgpu::TextureViewDescriptor::default());
        dessin(&mut passe_de_couche(&mut encodeur, &vue, true));
        encodeur.copy_texture_to_buffer(
            cible.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &lecture,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * largeur),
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
                resultat.expect("lecture de l'image rendue");
            });
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("fin du rendu");
        let octets = lecture.slice(..).get_mapped_range().expect("image lisible");
        octets.as_chunks::<4>().0.to_vec()
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::TAU;

    use super::hors_ecran::{
        image, lire_image, peripherique, peripherique_gl, rendre, rendre_avec_loupe,
    };
    use super::*;
    use crate::dessus::voisines_dessus::COUCHES_PAR_VOISINE;

    const LARGEUR: u32 = 128;
    const HAUTEUR: u32 = 64;
    const RAPPORT: f64 = 2.0;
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

    fn degres(angle: f64) -> f64 {
        angle.to_radians()
    }

    fn parametres(vue: Vue, projection: ProjectionImage) -> Parametres {
        Parametres {
            vue,
            rapport: RAPPORT,
            decentrage: [0.0, 0.0],
            taille_pixels: [LARGEUR as f32, HAUTEUR as f32],
            projection,
            fond: [0.2, 0.2, 0.2],
            reglage: [1.0, 1.0],
            vehicule_masque: false,
        }
    }

    fn vue(lacet: f64, tangage: f64, champ: f64) -> Vue {
        Vue {
            lacet: degres(lacet),
            tangage: degres(tangage),
            champ_vertical: degres(champ),
            roulis: 0.0,
        }
    }

    /// Périphérique d'essai ; sans adaptateur graphique (intégration continue), l'essai s'arrête en le disant.
    fn peripherique_ou_arret() -> Option<(wgpu::Device, wgpu::Queue)> {
        let peripherique = peripherique();
        if peripherique.is_none() {
            println!("aucun adaptateur graphique : essai de rendu non exécuté");
        }
        peripherique
    }

    fn pixel(pixels: &[[u8; 4]], x: u32, y: u32) -> [u8; 3] {
        let p = pixels[(y * LARGEUR + x) as usize];
        assert_eq!(p[3], 255, "pixel opaque");
        [p[0], p[1], p[2]]
    }

    fn proche(a: [u8; 3], b: [u8; 3], tolerance: u8) -> bool {
        a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= tolerance)
    }

    /// Photo à 360° en huit bandes verticales de 45° : la bande k couvre les lacets de -180° + 45°·k à +45°·(k+1).
    fn bandes() -> Arc<Image> {
        image(1024, 512, |x, _| BANDES[(x / 128) as usize])
    }

    #[test]
    fn la_taille_de_l_uniforme_tient_dans_la_voie_gl() {
        assert_eq!(size_of::<Uniforme>() % 16, 0);
        assert!(size_of::<Uniforme>() <= 16 * 1024);
    }

    #[test]
    fn bandes_de_couleur_vues_de_droite_a_gauche_comme_dans_coeur() {
        let Some(peripherique) = peripherique_ou_arret() else {
            return;
        };
        let mut rendu = RenduPhoto::new(&peripherique.0, FORMAT_TEXTURE);
        let envois = vec![
            Envoi::NouvellePhoto {
                grille: None,
                couches: 0,
            },
            Envoi::Base(bandes()),
        ];
        let vue = vue(22.5, 0.0, 60.0);
        let pixels = rendre(
            &peripherique,
            &mut rendu,
            envois,
            &parametres(vue, ProjectionImage::Equirectangulaire),
            &SANS_TABLE,
        );
        // Centre : bande 4 (0° à 45°) ; à gauche, la 3 (-45° à 0°) ; à droite, la 5 (45° à 90°).
        assert_eq!(pixel(&pixels, 64, 32), BANDES[4]);
        assert_eq!(pixel(&pixels, 4, 32), BANDES[3]);
        assert_eq!(pixel(&pixels, 123, 32), BANDES[5]);
        // Chaque pixel a la couleur de la bande que coeur::vue donne à sa direction (hors des 1,5° de part et
        // d'autre d'une jonction de bandes, où l'interpolation mélange deux couleurs).
        let mut verifies = 0;
        for y in 0..HAUTEUR {
            for x in 0..LARGEUR {
                let nx = 2.0 * (f64::from(x) + 0.5) / f64::from(LARGEUR) - 1.0;
                let ny = 1.0 - 2.0 * (f64::from(y) + 0.5) / f64::from(HAUTEUR);
                let (lacet, _) = vue.direction(nx, ny, RAPPORT);
                let bande = (lacet.to_degrees() + 180.0) / 45.0;
                if (bande - bande.round()).abs() * 45.0 < 1.5 {
                    continue;
                }
                assert_eq!(
                    pixel(&pixels, x, y),
                    BANDES[bande.floor() as usize],
                    "pixel ({x}, {y})"
                );
                verifies += 1;
            }
        }
        assert!(verifies > 7000, "{verifies} pixels vérifiés");
    }

    /// En OpenGL, wgpu prend un tableau de textures carrées pour des cubes quand son nombre de couches est multiple de 6.
    #[test]
    fn les_tuiles_hd_s_affichent_en_opengl_quel_que_soit_le_nombre_de_couches() {
        let Some(peripherique) = peripherique_gl() else {
            println!("pas d'OpenGL : essai de rendu non exécuté");
            return;
        };
        let (rouge, vert) = ([255, 0, 0], [0, 255, 0]);
        let regard = parametres(vue(22.5, -22.5, 20.0), ProjectionImage::Equirectangulaire);
        for couches in [1, 2, 6, COUCHES_PAR_VOISINE, COUCHES_SECOND, COUCHES_MAX] {
            let mut rendu = RenduPhoto::new(&peripherique.0, FORMAT_TEXTURE);
            let grille = Grille {
                largeur_tuile: 16,
                hauteur_tuile: 16,
                colonnes: 8,
                lignes: 4,
            };
            // Tuile regardée : colonne 4, ligne 2, rangée dans la dernière couche
            let mut table = SANS_TABLE;
            table[2 * 8 + 4] = couches as i32 - 1;
            let envois = vec![
                Envoi::NouvellePhoto {
                    grille: Some(grille),
                    couches,
                },
                Envoi::Base(image(128, 64, |_, _| rouge)),
                Envoi::Tuile {
                    couche: couches - 1,
                    image: image(16, 16, |_, _| vert),
                },
            ];
            let pixels = rendre(&peripherique, &mut rendu, envois, &regard, &table);
            assert_eq!(pixel(&pixels, 64, 32), vert, "{couches} couches");
        }
    }

    #[test]
    fn la_loupe_a_sa_vue_dans_la_meme_image_et_ne_touche_pas_hors_du_cercle() {
        let Some(peripherique) = peripherique_ou_arret() else {
            return;
        };
        let mut rendu = RenduPhoto::new(&peripherique.0, FORMAT_TEXTURE);
        let envois = || {
            vec![
                Envoi::NouvellePhoto {
                    grille: None,
                    couches: 0,
                },
                Envoi::Base(bandes()),
            ]
        };
        let principale = parametres(vue(22.5, 0.0, 60.0), ProjectionImage::Equirectangulaire);
        let seule = rendre(
            &peripherique,
            &mut rendu,
            envois(),
            &principale,
            &SANS_TABLE,
        );
        // Loupe de 32 pixels au milieu de l'image, tournée vers la bande 6 (90° à 135°), que la principale ne montre pas là.
        let loupe = Parametres {
            rapport: 1.0,
            taille_pixels: [32.0, 32.0],
            ..parametres(vue(110.0, 0.0, 10.0), ProjectionImage::Equirectangulaire)
        };
        let avec = rendre_avec_loupe(
            &peripherique,
            &mut rendu,
            Vec::new(),
            &principale,
            &SANS_TABLE,
            Some((&loupe, [80.0, 16.0, 32.0, 32.0])),
        );
        let mut dedans = 0;
        let mut dehors = 0;
        for y in 0..HAUTEUR {
            for x in 0..LARGEUR {
                let distance = (f64::from(x) + 0.5 - 96.0).hypot(f64::from(y) + 0.5 - 32.0);
                if distance < 15.0 {
                    assert_eq!(pixel(&avec, x, y), BANDES[6], "dans le cercle ({x}, {y})");
                    dedans += 1;
                } else if distance > 17.0 {
                    assert_eq!(
                        pixel(&avec, x, y),
                        pixel(&seule, x, y),
                        "hors du cercle ({x}, {y})"
                    );
                    dehors += 1;
                }
            }
        }
        assert!(
            dedans > 600 && dehors > 7000,
            "{dedans} dedans, {dehors} dehors"
        );
        // Les coins du carré de la loupe gardent la photo de la visionneuse.
        assert_eq!(pixel(&avec, 81, 17), pixel(&seule, 81, 17));
        assert_ne!(pixel(&seule, 96, 32), BANDES[6]);
    }

    #[test]
    fn la_couture_a_180_degres_se_voit_de_chaque_cote() {
        let Some(peripherique) = peripherique_ou_arret() else {
            return;
        };
        let mut rendu = RenduPhoto::new(&peripherique.0, FORMAT_TEXTURE);
        let envois = vec![
            Envoi::NouvellePhoto {
                grille: None,
                couches: 0,
            },
            Envoi::Base(bandes()),
        ];
        let pixels = rendre(
            &peripherique,
            &mut rendu,
            envois,
            &parametres(vue(180.0, 0.0, 60.0), ProjectionImage::Equirectangulaire),
            &SANS_TABLE,
        );
        // À gauche de l'arrière : lacets de 135° à 180° (dernière bande) ; à droite : de -180° à -135° (première).
        assert_eq!(pixel(&pixels, 50, 32), BANDES[7]);
        assert_eq!(pixel(&pixels, 78, 32), BANDES[0]);
    }

    #[test]
    fn pas_de_saut_de_couleur_a_la_couture() {
        let Some(peripherique) = peripherique_ou_arret() else {
            return;
        };
        let mut rendu = RenduPhoto::new(&peripherique.0, FORMAT_TEXTURE);
        // Photo continue qui boucle sur elle-même : 4 périodes sur le tour.
        let onde = |u: f64| 128.0 + 127.0 * (TAU * 4.0 * u).sin();
        let source = image(1024, 512, |x, _| {
            let u = (f64::from(x) + 0.5) / 1024.0;
            [onde(u) as u8, onde(u + 0.25) as u8, 128]
        });
        let envois = vec![
            Envoi::NouvellePhoto {
                grille: None,
                couches: 0,
            },
            Envoi::Base(source),
        ];
        let pixels = rendre(
            &peripherique,
            &mut rendu,
            envois,
            &parametres(vue(180.0, 0.0, 60.0), ProjectionImage::Equirectangulaire),
            &SANS_TABLE,
        );
        // Sur une ligne, deux pixels voisins diffèrent peu, couture comprise (au centre de l'écran).
        for x in 1..LARGEUR {
            let (a, b) = (pixel(&pixels, x - 1, 32), pixel(&pixels, x, 32));
            assert!(
                proche(a, b, 12),
                "saut entre les pixels {} et {x} : {a:?} {b:?}",
                x - 1
            );
        }
    }

    /// Photo à 360° grise de 128 × 64, en tuiles de 16 × 16 (8 colonnes, 4 lignes).
    fn grille_et_fond_gris() -> Vec<Envoi> {
        vec![
            Envoi::NouvellePhoto {
                grille: Some(Grille {
                    largeur_tuile: 16,
                    hauteur_tuile: 16,
                    colonnes: 8,
                    lignes: 4,
                }),
                couches: 2,
            },
            Envoi::Base(image(128, 64, |_, _| [100, 100, 100])),
        ]
    }

    fn table_avec_tuile_rouge() -> [i32; ENTREES_MAX] {
        let mut table = SANS_TABLE;
        table[2 * 8 + 4] = 1; // colonne 4, ligne 2 : lacets 0° à 45°, tangages 0° à -45°
        table
    }

    #[test]
    fn une_tuile_hd_remplace_la_base_la_ou_elle_est() {
        let Some(peripherique) = peripherique_ou_arret() else {
            return;
        };
        let mut rendu = RenduPhoto::new(&peripherique.0, FORMAT_TEXTURE);
        let mut envois = grille_et_fond_gris();
        // Sans tuile chargée : la base partout.
        let vue_dans_la_tuile = vue(22.5, -22.5, 20.0);
        let avant = rendre(
            &peripherique,
            &mut rendu,
            std::mem::take(&mut envois),
            &parametres(vue_dans_la_tuile, ProjectionImage::Equirectangulaire),
            &SANS_TABLE,
        );
        assert!(avant.iter().all(|p| p[..3] == [100, 100, 100]));
        // Tuile rouge chargée dans la couche 1 : elle couvre tout l'écran.
        let rouge = image(16, 16, |_, _| [255, 0, 0]);
        let apres = rendre(
            &peripherique,
            &mut rendu,
            vec![Envoi::Tuile {
                couche: 1,
                image: rouge,
            }],
            &parametres(vue_dans_la_tuile, ProjectionImage::Equirectangulaire),
            &table_avec_tuile_rouge(),
        );
        assert!(apres.iter().all(|p| p[..3] == [255, 0, 0]));
        // À cheval sur le bord gauche de la tuile (lacet 0°) : base à gauche, tuile à droite, sans trait entre les deux.
        let a_cheval = rendre(
            &peripherique,
            &mut rendu,
            Vec::new(),
            &parametres(vue(0.0, -22.5, 20.0), ProjectionImage::Equirectangulaire),
            &table_avec_tuile_rouge(),
        );
        assert_eq!(pixel(&a_cheval, 10, 32), [100, 100, 100]);
        assert_eq!(pixel(&a_cheval, 118, 32), [255, 0, 0]);
        // Hors de la tuile : la base.
        let ailleurs = rendre(
            &peripherique,
            &mut rendu,
            Vec::new(),
            &parametres(vue(-22.5, -22.5, 20.0), ProjectionImage::Equirectangulaire),
            &table_avec_tuile_rouge(),
        );
        assert!(ailleurs.iter().all(|p| p[..3] == [100, 100, 100]));
    }

    #[test]
    fn une_tuile_trop_grande_ou_sans_pixels_est_refusee() {
        let Some(peripherique) = peripherique_ou_arret() else {
            return;
        };
        let mut rendu = RenduPhoto::new(&peripherique.0, FORMAT_TEXTURE);
        let envois = vec![
            grille_et_fond_gris().remove(0),
            Envoi::Base(image(128, 64, |_, _| [100, 100, 100])),
            // Plus grande que la grille, puis vide de pixels : ni l'une ni l'autre ne doit partir sur la carte.
            Envoi::Tuile {
                couche: 1,
                image: image(32, 32, |_, _| [255, 0, 0]),
            },
            Envoi::Tuile {
                couche: 1,
                image: Arc::new(Image {
                    largeur: 16,
                    hauteur: 16,
                    rgba: vec![0; 10],
                }),
            },
        ];
        let pixels = rendre(
            &peripherique,
            &mut rendu,
            envois,
            &parametres(vue(22.5, -22.5, 20.0), ProjectionImage::Equirectangulaire),
            &table_avec_tuile_rouge(),
        );
        // La couche reste vide (noire) : la grande tuile n'y a rien écrit.
        assert_eq!(pixel(&pixels, 64, 32), [0, 0, 0]);
    }

    #[test]
    fn photo_plane_entiere_sur_fond_neutre() {
        let Some(peripherique) = peripherique_ou_arret() else {
            return;
        };
        let mut rendu = RenduPhoto::new(&peripherique.0, FORMAT_TEXTURE);
        let quadrants = [[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 0]];
        let source = image(64, 48, |x, y| {
            quadrants[usize::from(x >= 32) + 2 * usize::from(y >= 24)]
        });
        let champ = degres(60.0);
        let vue = Vue::cadrer_plan(champ, 64.0 / 48.0, RAPPORT);
        let pixels = rendre(
            &peripherique,
            &mut rendu,
            vec![
                Envoi::NouvellePhoto {
                    grille: None,
                    couches: 0,
                },
                Envoi::Base(source),
            ],
            &parametres(
                vue,
                ProjectionImage::Plane {
                    champ_horizontal: champ,
                },
            ),
            &SANS_TABLE,
        );
        // L'image 4:3 occupe la hauteur de l'écran 2:1, centrée : environ de x = 21 à 107.
        assert_eq!(pixel(&pixels, 30, 10), quadrants[0]);
        assert_eq!(pixel(&pixels, 100, 10), quadrants[1]);
        assert_eq!(pixel(&pixels, 30, 54), quadrants[2]);
        assert_eq!(pixel(&pixels, 100, 54), quadrants[3]);
        assert!(
            proche(pixel(&pixels, 5, 32), [51, 51, 51], 1),
            "fond à gauche"
        );
        assert!(
            proche(pixel(&pixels, 122, 32), [51, 51, 51], 1),
            "fond à droite"
        );
        // Zoom arrière au-delà de l'image : derrière la caméra aussi, c'est le fond.
        let derriere = rendre(
            &peripherique,
            &mut rendu,
            Vec::new(),
            &parametres(
                vue_a_l_arriere(),
                ProjectionImage::Plane {
                    champ_horizontal: champ,
                },
            ),
            &SANS_TABLE,
        );
        assert!(
            derriere
                .iter()
                .all(|p| proche([p[0], p[1], p[2]], [51, 51, 51], 1))
        );
    }

    fn grille_16() -> Grille {
        Grille {
            largeur_tuile: 16,
            hauteur_tuile: 16,
            colonnes: 8,
            lignes: 4,
        }
    }

    fn tuile_d_octets(octets: usize) -> Envoi {
        Envoi::Tuile {
            couche: 0,
            image: Arc::new(Image {
                largeur: 1,
                hauteur: 1,
                rgba: vec![0; octets],
            }),
        }
    }

    #[test]
    fn une_nouvelle_photo_de_meme_grille_garde_les_textures_et_ne_montre_pas_l_ancienne() {
        let Some(peripherique) = peripherique_ou_arret() else {
            return;
        };
        let mut rendu = RenduPhoto::new(&peripherique.0, FORMAT_TEXTURE);
        let equirectangulaire = ProjectionImage::Equirectangulaire;
        let dans_la_tuile = parametres(vue(22.5, -22.5, 20.0), equirectangulaire);
        let rouge = Envoi::Tuile {
            couche: 1,
            image: image(16, 16, |_, _| [255, 0, 0]),
        };
        let mut premiere = grille_et_fond_gris();
        premiere.push(rouge);
        rendre(
            &peripherique,
            &mut rendu,
            premiere,
            &dans_la_tuile,
            &table_avec_tuile_rouge(),
        );
        let (tuiles, base) = rendu.panorama().textures();
        // Photo suivante, même grille : la tuile rouge de l'ancienne ne paraît pas (table vide : la base).
        let seconde = vec![
            Envoi::NouvellePhoto {
                grille: Some(grille_16()),
                couches: 2,
            },
            Envoi::Base(image(128, 64, |_, _| [50, 50, 50])),
        ];
        let pixels = rendre(
            &peripherique,
            &mut rendu,
            seconde,
            &dans_la_tuile,
            &SANS_TABLE,
        );
        assert!(pixels.iter().all(|p| p[..3] == [50, 50, 50]));
        assert_eq!(
            rendu.panorama().textures().0,
            tuiles,
            "texture des tuiles gardée"
        );
        assert_eq!(
            rendu.panorama().textures().1,
            base,
            "base reprise de la réserve"
        );
        // Une nouvelle tuile s'affiche bien.
        let verte = Envoi::Tuile {
            couche: 1,
            image: image(16, 16, |_, _| [0, 255, 0]),
        };
        let pixels = rendre(
            &peripherique,
            &mut rendu,
            vec![verte],
            &dans_la_tuile,
            &table_avec_tuile_rouge(),
        );
        assert!(pixels.iter().all(|p| p[..3] == [0, 255, 0]));
    }

    #[test]
    fn une_grille_ou_une_base_de_dimensions_differentes_donne_de_nouvelles_textures() {
        let Some(peripherique) = peripherique_ou_arret() else {
            return;
        };
        let mut rendu = RenduPhoto::new(&peripherique.0, FORMAT_TEXTURE);
        let parametres = parametres(vue(0.0, 0.0, 20.0), ProjectionImage::Equirectangulaire);
        rendre(
            &peripherique,
            &mut rendu,
            grille_et_fond_gris(),
            &parametres,
            &SANS_TABLE,
        );
        let (tuiles, base) = rendu.panorama().textures();
        let autre = vec![
            Envoi::NouvellePhoto {
                grille: Some(grille_16()),
                couches: 3,
            },
            Envoi::Base(image(256, 128, |_, _| [50, 50, 50])),
        ];
        rendre(&peripherique, &mut rendu, autre, &parametres, &SANS_TABLE);
        assert_ne!(rendu.panorama().textures().0, tuiles);
        assert_ne!(rendu.panorama().textures().1, base);
    }

    #[test]
    fn les_envois_sont_etales_dans_l_ordre_selon_le_budget() {
        // Tout tient.
        assert_eq!(nombre_a_appliquer(&[4, 4, 4], 12), 3);
        // Le troisième dépasse : il attend, et ceux d'après aussi (ordre gardé).
        assert_eq!(nombre_a_appliquer(&[4, 4, 5, 1], 12), 2);
        // Au moins un envoi d'image, même plus gros que le budget.
        assert_eq!(nombre_a_appliquer(&[100, 1], 12), 1);
        // Une nouvelle photo ne coûte rien : elle passe, et un envoi d'image la suit toujours.
        assert_eq!(nombre_a_appliquer(&[0, 100, 1], 12), 2);
        assert_eq!(nombre_a_appliquer(&[], 12), 0);
    }

    #[test]
    fn la_file_garde_le_reste_des_envois_dans_l_ordre() {
        let gros = BUDGET_ENVOIS_PAR_IMAGE / 2 + 1;
        let mut file = vec![
            Envoi::NouvellePhoto {
                grille: None,
                couches: 0,
            },
            tuile_d_octets(gros),
            tuile_d_octets(gros),
            tuile_d_octets(4),
        ];
        let pris = prendre_envois(&mut file);
        assert_eq!(pris.len(), 2); // nouvelle photo (gratuite) et une tuile
        assert_eq!(
            file.iter().map(Envoi::octets).collect::<Vec<_>>(),
            [gros, 4]
        );
        assert_eq!(prendre_envois(&mut file).len(), 2); // la grosse, puis la petite qui tient avec elle
        assert!(file.is_empty());
    }

    #[test]
    fn une_couche_en_attente_n_est_pas_montree() {
        let mut table = SANS_TABLE;
        table[0] = 0;
        table[1] = 1;
        let file = [tuile_d_octets(4)]; // tuile de la couche 0 pas encore envoyée
        let visible = table_sans_envois_en_attente(&table, &file);
        assert_eq!(visible[..3], [-1, 1, -1]);
        assert_eq!(table_sans_envois_en_attente(&table, &[]), table);
    }

    #[test]
    fn un_seul_echantillon_en_grossissement_quatre_en_reduction() {
        let champ = degres(60.0);
        let equi = ProjectionImage::Equirectangulaire;
        // Écran de 1000 pixels pour 60° : un pixel = 0,0011 rad ; texel de 2π / 2048 = 0,0031 rad : grossissement.
        assert_eq!(echantillons_par_pixel(champ, 1000.0, equi, 2048), 1);
        // 2π / 16384 = 0,00038 rad : un texel plus petit qu'un pixel.
        assert_eq!(echantillons_par_pixel(champ, 1000.0, equi, 16384), 4);
        // Égalité : un seul.
        let pixel = 2.0 * (champ / 2.0).tan() / 1000.0;
        let largeur = (std::f64::consts::TAU / pixel).floor() as u32;
        assert_eq!(echantillons_par_pixel(champ, 1000.0, equi, largeur), 1);
        let plane = ProjectionImage::Plane {
            champ_horizontal: degres(90.0),
        };
        // Plan : 2·tan(45°) / 800 = 0,0025 contre 0,0011 : grossissement ; 4000 texels : 0,0005, réduction.
        assert_eq!(echantillons_par_pixel(champ, 1000.0, plane, 800), 1);
        assert_eq!(echantillons_par_pixel(champ, 1000.0, plane, 4000), 4);
    }

    #[test]
    fn les_axes_de_la_vue_sont_orthonormes_et_regardent_devant_au_lacet_nul() {
        let [droite, haut, avant] = axes_de_la_vue(&vue(0.0, 0.0, 60.0));
        assert_eq!(droite, [1.0, 0.0, 0.0, 0.0]);
        assert_eq!(haut, [0.0, 1.0, 0.0, 0.0]);
        assert_eq!(avant, [0.0, 0.0, 1.0, 0.0]);
        let [d, h, a] = axes_de_la_vue(&vue(37.0, -20.0, 60.0));
        let produit = |u: [f32; 4], v: [f32; 4]| u[0] * v[0] + u[1] * v[1] + u[2] * v[2];
        assert!(
            produit(d, h).abs() < 1e-6 && produit(d, a).abs() < 1e-6 && produit(h, a).abs() < 1e-6
        );
        assert!((produit(a, a) - 1.0).abs() < 1e-6);
    }

    fn vue_a_l_arriere() -> Vue {
        vue(180.0, 0.0, 60.0)
    }

    /// Un extrait décentré à l'échelle de la photo, posé là où il a été pris, se confond avec elle : même perspective.
    #[test]
    fn un_extrait_decentre_montre_la_meme_perspective() {
        let Some(peripherique) = peripherique_ou_arret() else {
            return;
        };
        let mut rendu = RenduPhoto::new(&peripherique.0, FORMAT_TEXTURE);
        let principale = parametres(vue(30.0, -20.0, 80.0), ProjectionImage::Equirectangulaire);
        let seule = rendre(
            &peripherique,
            &mut rendu,
            vec![Envoi::Base(bandes())],
            &principale,
            &SANS_TABLE,
        );
        let par_pixel = 2.0 * (principale.vue.champ_vertical / 2.0).tan() / f64::from(HAUTEUR);
        // Carré de 32 pixels au bord droit de l'image, centre en (LARGEUR − 24, 40).
        let (x, y) = (LARGEUR as f32 - 24.0, 40.0);
        let extrait = Parametres {
            vue: Vue {
                champ_vertical: 2.0 * (16.0 * par_pixel).atan(),
                ..principale.vue
            },
            rapport: 1.0,
            decentrage: [
                (f64::from(x) - f64::from(LARGEUR) / 2.0) * par_pixel,
                (f64::from(HAUTEUR) / 2.0 - f64::from(y)) * par_pixel,
            ],
            taille_pixels: [32.0, 32.0],
            ..principale
        };
        let avec = rendre_avec_loupe(
            &peripherique,
            &mut rendu,
            Vec::new(),
            &principale,
            &SANS_TABLE,
            Some((&extrait, [x - 16.0, y - 16.0, 32.0, 32.0])),
        );
        let differents = (0..HAUTEUR)
            .flat_map(|y| (0..LARGEUR).map(move |x| (x, y)))
            .filter(|&(x, y)| pixel(&avec, x, y) != pixel(&seule, x, y))
            .count();
        // Arrondis sur la limite de deux bandes seulement
        assert!(differents <= 8, "{differents} pixels diffèrent");
        let sans_decentrage = Parametres {
            decentrage: [0.0, 0.0],
            ..extrait
        };
        let autre = rendre_avec_loupe(
            &peripherique,
            &mut rendu,
            Vec::new(),
            &principale,
            &SANS_TABLE,
            Some((&sans_decentrage, [x - 16.0, y - 16.0, 32.0, 32.0])),
        );
        let differents = (0..32)
            .filter(|i| pixel(&autre, LARGEUR - 40 + i, 40) != pixel(&seule, LARGEUR - 40 + i, 40))
            .count();
        assert!(differents > 8, "l'essai distingue le décentrage");
    }

    /// Photo à 360° sans aucune symétrie : ni haut et bas, ni gauche et droite ne se ressemblent.
    fn dissymetrique() -> Vec<Envoi> {
        vec![
            Envoi::NouvellePhoto {
                grille: None,
                couches: 0,
            },
            Envoi::Base(image(1024, 512, |x, y| {
                [(x / 4) as u8, (y / 2) as u8, (x * y / 2048) as u8]
            })),
        ]
    }

    #[test]
    fn la_photo_recopiee_est_celle_du_rendu_direct() {
        let Some(peripherique) = peripherique_ou_arret() else {
            return;
        };
        let (device, queue) = &peripherique;
        let mut rendu = RenduPhoto::new(device, FORMAT_TEXTURE);
        let parametres = parametres(vue(30.0, 20.0, 90.0), ProjectionImage::Equirectangulaire);
        let directe = rendre(
            &peripherique,
            &mut rendu,
            dissymetrique(),
            &parametres,
            &SANS_TABLE,
        );
        let taille = [LARGEUR, HAUTEUR];
        rendu.preparer_principale(device, queue, Vec::new(), &parametres, &SANS_TABLE, taille);
        let recopiee = lire_image(device, queue, taille, |passe| rendu.recopier(passe));
        assert_ne!(pixel(&directe, 10, 5), pixel(&directe, 10, 58));
        assert_ne!(pixel(&directe, 10, 5), pixel(&directe, 117, 5));
        assert_eq!(recopiee, directe);
    }

    #[test]
    fn la_photo_n_est_redessinee_que_si_elle_change() {
        let Some((device, queue)) = peripherique_ou_arret() else {
            return;
        };
        let mut rendu = RenduPhoto::new(&device, FORMAT_TEXTURE);
        let mut preparer = |envois, parametres: &Parametres, table, taille| {
            rendu.preparer_principale(&device, &queue, envois, parametres, table, taille)
        };
        let taille = [LARGEUR, HAUTEUR];
        let initiaux = parametres(vue(0.0, 0.0, 60.0), ProjectionImage::Equirectangulaire);
        assert!(preparer(dissymetrique(), &initiaux, &SANS_TABLE, taille));
        assert!(!preparer(Vec::new(), &initiaux, &SANS_TABLE, taille));

        let tournee = Parametres {
            vue: vue(1.0, 0.0, 60.0),
            ..initiaux
        };
        assert!(preparer(Vec::new(), &tournee, &SANS_TABLE, taille));
        let eclaircie = Parametres {
            reglage: [1.2, 1.0],
            ..tournee
        };
        assert!(preparer(Vec::new(), &eclaircie, &SANS_TABLE, taille));
        let mut table = SANS_TABLE;
        table[0] = 0;
        assert!(preparer(Vec::new(), &eclaircie, &table, taille));
        assert!(preparer(Vec::new(), &eclaircie, &table, [64, 64]));
        assert!(!preparer(Vec::new(), &eclaircie, &table, [64, 64]));
        let base = vec![Envoi::Base(bandes())];
        assert!(preparer(base, &eclaircie, &table, [64, 64]));
        assert!(!preparer(Vec::new(), &eclaircie, &table, [64, 64]));
    }

    #[test]
    fn la_taille_gardee_est_celle_du_viewport_d_egui() {
        let ecran = ScreenDescriptor {
            size_in_pixels: [1000, 800],
            pixels_per_point: 1.25,
        };
        let zone =
            |x: f32, y: f32, l: f32, h: f32| Rect::from_min_size([x, y].into(), [l, h].into());
        // Bords arrondis un à un : de 0,625 (1) à 126,25 (126), soit 125 pixels.
        let decalee = zone(0.5, 0.0, 100.5, 40.0);
        assert_eq!(taille_de_la_zone(decalee, &ecran, 4096), [125, 50]);
        assert_eq!(taille_de_la_zone(Rect::NOTHING, &ecran, 4096), [1, 1]);
        let immense = zone(0.0, 0.0, 800.0, 40.0);
        assert_eq!(taille_de_la_zone(immense, &ecran, 512), [512, 50]);
    }
}
