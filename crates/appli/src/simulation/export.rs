// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Export avant/après en trois PNG (`docs/SIMULATION.md` § 3.9).
//!
//! Déroulement : au clic, `main.rs` fait rendre hors écran la photo seule puis la photo retouchée, et met tout de suite
//! en file leur copie vers le processeur ; rien de ce qui change ensuite n'atteint donc les fichiers. Un fil de fond
//! (`Tache`) lit les copies, pose les bandeaux, compose le côte à côte et écrit les trois fichiers dans le dossier des
//! captures, sous un même numéro, sans rien remplacer.

use std::f64::consts::TAU;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use coeur::dessus::contour::COLONNES;
use coeur::vue::Vue;
use eframe::egui::Context;
use eframe::egui_wgpu::wgpu;
use image::codecs::png::PngEncoder;
use image::{ExtendedColorType, ImageEncoder};
use interface::tache::Tache;
use services::fichier::ecrire_atomique;
use services::panoramax::Photo;

use crate::dessus::rendu_dessus::{CopieImage, copier_texture};
use crate::photo::PhotoOuverte;
use crate::photo::fichier_image;
use crate::photo::rendu_photo::{Image as ImageDeLaPhoto, RenduPhoto};
use crate::profil::export::polices::Polices;
use crate::simulation::Simulation;
use crate::simulation::composition::{Image, cote_a_cote, poser_le_bandeau};
use crate::simulation::legende::{Origine, texte_apres, texte_avant};

/// Fin d'un export : le dossier des trois images, ou l'erreur.
type Fin = Result<PathBuf, String>;

/// Suffixes des trois fichiers, dans l'ordre : avant, après, côte à côte.
const SUFFIXES: [&str; 3] = ["avant", "apres", "avant-apres"];
/// Points regardés au bas de l'écran pour y chercher le véhicule : choix de Visura.
const POINTS_DU_BAS: u32 = 32;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Taille {
    #[default]
    Hd,
    Uhd,
}

impl Taille {
    pub const TOUTES: [Self; 2] = [Self::Hd, Self::Uhd];

    pub fn pixels(self) -> [u32; 2] {
        match self {
            Self::Hd => [1920, 1080],
            Self::Uhd => [3840, 2160],
        }
    }

    pub fn nom(self) -> String {
        let [largeur, hauteur] = self.pixels();
        format!("{largeur} × {hauteur}")
    }
}

/// Ce que l'application dit de la photo affichée et de la carte graphique, à chaque image.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Situation {
    /// La photo ou sa haute définition n'est pas encore à la carte graphique.
    pub chargement: bool,
    /// Plus grande dimension de texture de la carte graphique.
    pub taille_max: u32,
    /// Le véhicule est à l'écran et pourrait être masqué.
    pub vehicule_a_masquer: bool,
}

/// État de l'export, tenu par la simulation.
#[derive(Default)]
pub struct Export {
    pub taille: Taille,
    pub situation: Option<Situation>,
    demande: bool,
    /// Image d'egui au dernier survol du bouton : le cadre se montre alors sur la photo.
    survol: Option<u64>,
    tache: Option<Tache<Fin>>,
    issue: Option<Fin>,
}

impl Export {
    /// Pourquoi le bouton est grisé ; `None` s'il peut servir. `retouchee` : la simulation efface ou peint quelque chose.
    pub fn raison_de_l_interdiction(&self, retouchee: bool) -> Option<&'static str> {
        let Some(situation) = self.situation.filter(|s| !s.chargement) else {
            return Some("La photo est en cours de chargement");
        };
        if self.tache.is_some() {
            Some("Un export est déjà en cours")
        } else if !retouchee {
            Some("Rien à exporter : effacez une ligne ou posez un objet visible")
        } else if self.taille.pixels()[0] > situation.taille_max {
            Some("La carte graphique est limitée : choisissez une taille plus petite")
        } else {
            None
        }
    }

    pub fn demander(&mut self) {
        self.demande = true;
    }

    /// Vrai une fois par demande.
    pub fn prendre_la_demande(&mut self) -> bool {
        std::mem::take(&mut self.demande)
    }

    pub fn noter_le_survol(&mut self, image: u64) {
        self.survol = Some(image);
    }

    /// Le bouton est survolé à l'image `image` d'egui, ou l'était à la précédente (le panneau se dessine après la photo).
    pub fn cadre_a_montrer(&self, image: u64) -> bool {
        self.survol.is_some_and(|survol| image <= survol + 1)
    }

    pub fn en_cours(&self) -> bool {
        self.tache.is_some()
    }

    /// Issue du dernier export : le dossier, ou l'erreur.
    pub fn issue(&self) -> Option<&Fin> {
        self.issue.as_ref()
    }

    pub fn echouer(&mut self, erreur: &str) {
        self.issue = Some(Err(format!("Export impossible : {erreur}")));
    }

    /// À chaque image : relève la fin de l'export.
    pub fn relever(&mut self) {
        let Some(fin) = self.tache.as_mut().and_then(Tache::relever_l_issue) else {
            return;
        };
        self.tache = None;
        match fin {
            Ok(dossier) => self.issue = Some(Ok(dossier)),
            Err(erreur) => self.echouer(&erreur),
        }
    }
}

/// Le véhicule, de bord `elevations` (degrés), dépasse-t-il au bas de la vue ?
pub fn vehicule_a_l_ecran(elevations: &[f32; COLONNES], vue: &Vue, rapport: f64) -> bool {
    (0..=POINTS_DU_BAS).any(|k| {
        let x = 2.0 * f64::from(k) / f64::from(POINTS_DU_BAS) - 1.0;
        let (lacet, tangage) = vue.direction(x, -1.0, rapport);
        let place = (lacet / TAU + 0.5).rem_euclid(1.0) * COLONNES as f64;
        tangage.to_degrees() < f64::from(elevations[place as usize % COLONNES])
    })
}

/// Ce qui décrit les fichiers à écrire, figé au clic.
pub struct Description {
    pub origine: Origine,
    /// Nom des fichiers, sans suffixe ni extension.
    pub nom: String,
}

/// Une image copiée de la carte graphique, et l'ordre de ses canaux.
struct Copie {
    copie: CopieImage,
    /// Rouge et bleu échangés (format de certains écrans).
    bleu_en_tete: bool,
}

impl Copie {
    fn lire(self) -> Result<Image, String> {
        let (largeur, hauteur) = self.copie.taille();
        let mut rgba = self.copie.lire()?;
        for pixel in rgba.as_chunks_mut::<4>().0 {
            if self.bleu_en_tete {
                pixel.swap(0, 2);
            }
            pixel[3] = 255;
        }
        Ok(Image {
            largeur,
            hauteur,
            rgba,
        })
    }
}

fn copier(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
) -> Result<Copie, String> {
    use wgpu::TextureFormat::{Bgra8Unorm, Bgra8UnormSrgb};
    Ok(Copie {
        bleu_en_tete: matches!(texture.format(), Bgra8Unorm | Bgra8UnormSrgb),
        copie: copier_texture(device, queue, texture)?,
    })
}

impl Simulation {
    /// Le véhicule de la photo affichée, `photo`, dépasse au bas de sa vue.
    pub fn vehicule_dans_la_vue(&self, photo: &PhotoOuverte) -> bool {
        self.calcul()
            .filter(|calcul| calcul.entrees.photo == photo.fiche.id)
            .and_then(|calcul| calcul.vehicule())
            .is_some_and(|elevations| vehicule_a_l_ecran(&elevations, &photo.vue, photo.rapport()))
    }

    /// Rend la photo de `fiche`, seule puis retouchée, et lance l'écriture des trois images.
    pub fn lancer_l_export(
        &mut self,
        contexte: &Context,
        (device, queue): (&wgpu::Device, &wgpu::Queue),
        rendu: &mut RenduPhoto,
        (fiche, sd): (&Photo, Option<&Arc<ImageDeLaPhoto>>),
        nom: String,
    ) {
        self.export.issue = None;
        let Some(complete) = self.simulation_complete(&fiche.id, sd) else {
            self.export.echouer("rien à exporter");
            return;
        };
        let taille = self.export.taille.pixels();
        let Some([avant, apres]) = rendu.rendre_pour_export(device, queue, taille, &complete)
        else {
            self.export.echouer("la photo n'est pas affichée");
            return;
        };
        let copies = copier(device, queue, &avant)
            .and_then(|avant| Ok([avant, copier(device, queue, &apres)?]));
        let description = Description {
            origine: Origine::de(fiche),
            nom,
        };
        match copies {
            Ok(copies) => {
                self.export.tache = Some(Tache::lancer(contexte, move || {
                    exporter(copies, &description, &fichier_image::dossier()?)
                }));
            }
            Err(erreur) => self.export.echouer(&erreur),
        }
    }
}

/// Sur le fil de fond : lit les deux images, les compose et les écrit dans `dossier`.
fn exporter([avant, apres]: [Copie; 2], description: &Description, dossier: &Path) -> Fin {
    let polices = Polices::charger()?;
    let (mut avant, mut apres) = (avant.lire()?, apres.lire()?);
    poser_le_bandeau(&mut avant, polices, &texte_avant(&description.origine));
    poser_le_bandeau(&mut apres, polices, &texte_apres(&description.origine));
    let ensemble = cote_a_cote(&avant, &apres, polices);
    ecrire_les_trois(dossier, &description.nom, [&avant, &apres, &ensemble])?;
    Ok(dossier.to_path_buf())
}

/// Noms des trois fichiers au premier rang où aucun des trois n'existe : `nom-avant.png`, puis `nom_2-avant.png`…
fn noms_libres(dossier: &Path, nom: &str) -> [String; 3] {
    let mut rang = 1;
    loop {
        let base = if rang == 1 {
            nom.to_owned()
        } else {
            format!("{nom}_{rang}")
        };
        let noms = SUFFIXES.map(|suffixe| format!("{base}-{suffixe}.png"));
        if !noms.iter().any(|n| dossier.join(n).exists()) {
            return noms;
        }
        rang += 1;
    }
}

fn png(image: &Image) -> Result<Vec<u8>, String> {
    let rgb: Vec<u8> = image
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|&[r, v, b, _]| [r, v, b])
        .collect();
    let mut octets = Vec::new();
    PngEncoder::new(&mut octets)
        .write_image(&rgb, image.largeur, image.hauteur, ExtendedColorType::Rgb8)
        .map_err(|e| format!("encodage PNG : {e}"))?;
    Ok(octets)
}

/// Écrit les trois images ; à la première erreur, retire celles que cet export venait d'écrire.
fn ecrire_les_trois(dossier: &Path, nom: &str, images: [&Image; 3]) -> Result<(), String> {
    let chemins = noms_libres(dossier, nom).map(|n| dossier.join(n));
    for (rang, (image, chemin)) in images.into_iter().zip(&chemins).enumerate() {
        let ecrite = png(image).and_then(|octets| ecrire_atomique(chemin, &octets));
        if let Err(erreur) = ecrite {
            for ecrit in &chemins[..rang] {
                // Déjà en échec : un fichier qui resterait ne change pas le message.
                let _ = std::fs::remove_file(ecrit);
            }
            return Err(erreur);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::photo::rendu_photo::hors_ecran::peripherique;

    fn situation() -> Situation {
        Situation {
            chargement: false,
            taille_max: 2048,
            vehicule_a_masquer: false,
        }
    }

    #[test]
    fn le_bouton_dit_pourquoi_il_est_grise() {
        let mut export = Export::default();
        let raison = |e: &Export, retouchee| e.raison_de_l_interdiction(retouchee).unwrap_or("");
        assert!(raison(&export, true).contains("chargement"));
        export.situation = Some(situation());
        assert!(raison(&export, false).contains("Rien à exporter"));
        assert_eq!(export.raison_de_l_interdiction(true), None);
        export.taille = Taille::Uhd;
        assert!(raison(&export, true).contains("carte graphique"));
        export.tache = Some(Tache::lancer(&Context::default(), || Err(String::new())));
        assert!(raison(&export, true).contains("en cours"));
    }

    #[test]
    fn le_vehicule_n_est_a_l_ecran_que_vue_baissee() {
        let elevations = [-40.0; COLONNES];
        let vue = |tangage: f64| Vue {
            lacet: 0.0,
            tangage: tangage.to_radians(),
            champ_vertical: 60.0_f64.to_radians(),
            roulis: 0.0,
        };
        assert!(!vehicule_a_l_ecran(&elevations, &vue(0.0), 1.6));
        assert!(vehicule_a_l_ecran(&elevations, &vue(-30.0), 1.6));
    }

    fn dossier_d_essai(nom: &str) -> PathBuf {
        let dossier =
            std::env::temp_dir().join(format!("visura-essai-{nom}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dossier);
        fs::create_dir_all(&dossier).expect("dossier d'essai");
        dossier
    }

    /// Une texture unie, copiée comme au clic.
    fn copie((device, queue): &(wgpu::Device, wgpu::Queue), format: wgpu::TextureFormat) -> Copie {
        let size = wgpu::Extent3d {
            width: 128,
            height: 72,
            depth_or_array_layers: 1,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("essai"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let pixels = [10, 20, 30, 255].repeat((size.width * size.height) as usize);
        let lignes = wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4 * size.width),
            rows_per_image: None,
        };
        queue.write_texture(texture.as_image_copy(), &pixels, lignes, size);
        copier(device, queue, &texture).expect("copie")
    }

    #[test]
    fn le_fil_de_fond_ecrit_trois_png_aux_bonnes_tailles_et_couleurs() {
        let Some(peripherique) = peripherique() else {
            println!("aucun adaptateur graphique : essai de rendu non exécuté");
            return;
        };
        let dossier = dossier_d_essai("export-complet");
        let formats = [
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureFormat::Bgra8Unorm,
        ];
        let copies = formats.map(|format| copie(&peripherique, format));
        let description = Description {
            origine: Origine::default(),
            nom: "D1".to_owned(),
        };
        exporter(copies, &description, &dossier).expect("export");
        let lue = |nom: &str| {
            let image = image::open(dossier.join(nom)).expect("PNG").to_rgb8();
            (image.width(), image.height(), image.get_pixel(64, 20).0)
        };
        assert_eq!(lue("D1-avant.png"), (128, 72, [10, 20, 30]));
        // Les octets écrits en tête d'une texture BGRA sont le bleu
        assert_eq!(lue("D1-apres.png"), (128, 72, [30, 20, 10]));
        assert_eq!(lue("D1-avant-apres.png").0, 257);
        fs::remove_dir_all(&dossier).expect("retrait");
    }

    #[test]
    fn les_trois_fichiers_partagent_leur_numero_et_ne_remplacent_rien() {
        let dossier = dossier_d_essai("export");
        let image = Image {
            largeur: 2,
            hauteur: 2,
            rgba: vec![255; 16],
        };
        ecrire_les_trois(&dossier, "D1", [&image; 3]).expect("écriture");
        assert!(dossier.join("D1-avant.png").exists());
        assert!(dossier.join("D1-avant-apres.png").exists());
        // Un seul des trois pris suffit à changer de rang
        fs::remove_file(dossier.join("D1-avant.png")).expect("retrait");
        assert_eq!(
            noms_libres(&dossier, "D1"),
            ["D1_2-avant.png", "D1_2-apres.png", "D1_2-avant-apres.png"]
        );
        let absent = dossier.join("absent");
        let erreur = ecrire_les_trois(&absent, "D1", [&image; 3]).unwrap_err();
        assert!(erreur.contains("impossible"), "{erreur}");
        fs::remove_dir_all(&dossier).expect("retrait");
    }
}
