// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Le fil de fond : les copies lues de la carte graphique, composées et écrites en PNG, sans rien remplacer.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use eframe::egui_wgpu::wgpu;
use image::codecs::png::PngEncoder;
use image::{ExtendedColorType, ImageEncoder};
use services::fichier::ecrire_atomique;

use super::{Fin, ImagesChoisies, SUFFIXES};
use crate::dessus::rendu_dessus::{CopieImage, copier_texture};
use crate::profil::export::polices::Polices;
use crate::simulation::composition::{Image, cote_a_cote, poser_le_bandeau};
use crate::simulation::legende::{Origine, texte_apres, texte_avant};

/// Deux écritures ne choisissent pas le même numéro : la seconde attend que la première ait créé ses fichiers.
static ECRITURE: Mutex<()> = Mutex::new(());

/// Ce qui décrit les fichiers d'une vue à écrire.
pub struct Description {
    pub origine: Origine,
    /// Nom des fichiers, sans suffixe ni extension.
    pub nom: String,
}

/// Une image copiée de la carte graphique, et l'ordre de ses canaux.
pub(super) struct Copie {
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

pub(super) fn copier(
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

/// Sur le fil de fond : lit les deux images, les compose et écrit dans `dossier` celles que veut `images`.
pub(super) fn exporter(
    [avant, apres]: [Copie; 2],
    description: &Description,
    images: ImagesChoisies,
    dossier: &Path,
) -> Fin {
    let polices = Polices::charger()?;
    let (mut avant, mut apres) = (avant.lire()?, apres.lire()?);
    poser_le_bandeau(&mut avant, polices, &texte_avant(&description.origine));
    poser_le_bandeau(&mut apres, polices, &texte_apres(&description.origine));
    let ensemble = images
        .cote_a_cote
        .then(|| cote_a_cote(&avant, &apres, polices));
    let voulues = [
        images.avant.then_some(&avant),
        images.apres.then_some(&apres),
        ensemble.as_ref(),
    ];
    ecrire(dossier, &description.nom, voulues)?;
    Ok(images.nombre())
}

/// Noms des trois fichiers au premier rang où aucun des trois n'existe : `nom-avant.png`, puis `nom_2-avant.png`…
pub(super) fn noms_libres(dossier: &Path, nom: &str) -> [String; 3] {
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

/// Écrit les images voulues, sous un même numéro ; à la première erreur, retire celles que cet appel venait d'écrire.
pub(super) fn ecrire(dossier: &Path, nom: &str, images: [Option<&Image>; 3]) -> Result<(), String> {
    let _seule = ECRITURE.lock().unwrap_or_else(PoisonError::into_inner);
    let chemins = noms_libres(dossier, nom).map(|n| dossier.join(n));
    let mut ecrits: Vec<&PathBuf> = Vec::new();
    for (image, chemin) in images.into_iter().zip(&chemins) {
        let Some(image) = image else {
            continue;
        };
        if let Err(erreur) = png(image).and_then(|octets| ecrire_atomique(chemin, &octets)) {
            for ecrit in ecrits {
                // Déjà en échec : un fichier qui resterait ne change pas le message.
                let _ = std::fs::remove_file(ecrit);
            }
            return Err(erreur);
        }
        ecrits.push(chemin);
    }
    Ok(())
}
