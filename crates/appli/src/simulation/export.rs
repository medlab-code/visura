// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Images avant, après et côte à côte, en PNG, des vues cochées (`docs/SIMULATION.md` § 3.9).
//!
//! Déroulement : au clic, une file ([`file_de_vues`](super::file_de_vues)) ouvre chaque vue ; prête, elle est rendue
//! hors écran, photo seule puis retouchée, et la copie vers le processeur part aussitôt : rien de ce qui change ensuite
//! n'atteint les fichiers. Un fil de fond (`Tache`) par vue pose les bandeaux, compose le côte à côte et écrit les
//! images choisies, sous un même numéro, sans rien remplacer.

use std::collections::{HashMap, HashSet};
use std::f64::consts::TAU;
use std::path::{Component, Path, PathBuf};
use std::time::Instant;

use coeur::dessus::contour::COLONNES;
use coeur::vue::Vue;
use eframe::egui::{Context, Rect, TextureHandle};
use interface::tache::Tache;
use rfd::FileDialog;

use crate::photo::PhotoOuverte;
use crate::photo::fichier_image;
use crate::simulation::Simulation;
use crate::simulation::file_de_vues::FileDeVues;

mod ecriture;
mod vues;

pub use vues::VueAEnregistrer;

/// Fin de l'écriture d'une vue : le nombre d'images écrites, ou l'erreur.
type Fin = Result<usize, String>;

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
    /// Un rebouchage de la photo n'est pas fini.
    pub calcul: bool,
    /// Plus grande dimension de texture de la carte graphique.
    pub taille_max: u32,
    /// Le véhicule est à l'écran et pourrait être masqué.
    pub vehicule_a_masquer: bool,
}

/// Les images voulues de chaque vue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImagesChoisies {
    pub avant: bool,
    pub apres: bool,
    pub cote_a_cote: bool,
}

impl Default for ImagesChoisies {
    fn default() -> Self {
        Self {
            avant: true,
            apres: true,
            cote_a_cote: true,
        }
    }
}

impl ImagesChoisies {
    /// Dans l'ordre de [`SUFFIXES`].
    fn voulues(self) -> [bool; 3] {
        [self.avant, self.apres, self.cote_a_cote]
    }

    pub fn nombre(self) -> usize {
        self.voulues().into_iter().filter(|&v| v).count()
    }
}

/// Ce que le pied dit de la dernière file.
#[derive(Clone, Debug, PartialEq)]
pub struct Issue {
    pub texte: String,
    pub dossier: Option<PathBuf>,
    pub erreur: bool,
}

/// « 1 image », « 6 images ».
pub fn images_en_clair(nombre: usize) -> String {
    format!("{nombre} image{}", if nombre > 1 { "s" } else { "" })
}

/// Ce qui se dit à la fin d'une file.
fn issue_de_la_file(
    ecrites: usize,
    dossier: &Path,
    echecs: &[(usize, String)],
    annulee: bool,
) -> Issue {
    let dans = |ecrites: usize| {
        let accord = if ecrites > 1 { "s" } else { "" };
        let images = images_en_clair(ecrites);
        // Le chemin entier se lit au survol du dossier, sous le bouton
        format!(
            "{images} enregistrée{accord} dans {}",
            chemin_court(dossier)
        )
    };
    let mut lignes = Vec::new();
    match (ecrites, annulee) {
        (0, true) => lignes.push("Enregistrement annulé : aucune image écrite".to_owned()),
        (_, true) => lignes.push(format!("Enregistrement annulé : {}", dans(ecrites))),
        (0, false) => {}
        (_, false) => lignes.push(dans(ecrites)),
    }
    lignes.extend(
        echecs
            .iter()
            .map(|(vue, raison)| format!("Vue {vue} non enregistrée : {raison}")),
    );
    Issue {
        texte: lignes.join("\n"),
        dossier: (ecrites > 0).then(|| dossier.to_path_buf()),
        erreur: !echecs.is_empty(),
    }
}

/// « Images / Visura » : les deux derniers noms du chemin, ou le chemin entier d'une racine (« D:\ »).
pub fn chemin_court(chemin: &Path) -> String {
    // Ni la racine, ni la lettre du disque sous Windows.
    let noms: Vec<_> = chemin
        .components()
        .filter_map(|partie| match partie {
            Component::Normal(nom) => Some(nom.to_string_lossy()),
            _ => None,
        })
        .collect();
    if noms.is_empty() {
        return chemin.display().to_string();
    }
    noms[noms.len().saturating_sub(2)..].join(" / ")
}

/// Une file en cours, et ce qu'elle a produit.
struct Lot {
    file: FileDeVues,
    dossier: PathBuf,
    images: ImagesChoisies,
    taille: Taille,
    /// Les écritures en cours, avec le numéro de leur vue.
    ecritures: Vec<(usize, Tache<Fin>)>,
    ecrites: usize,
    echecs: Vec<(usize, String)>,
    /// La file a fini d'ouvrir des vues : il ne reste que les écritures.
    rendus_finis: bool,
}

/// État de l'export, tenu par la simulation.
#[derive(Default)]
pub struct Export {
    pub taille: Taille,
    pub images: ImagesChoisies,
    /// Vues décochées, par photo : toutes le sont au départ.
    pub decochees: HashSet<String>,
    /// Dossier choisi ; `None` : le dossier des captures.
    pub dossier: Option<PathBuf>,
    pub situation: Option<Situation>,
    /// Vignettes des vues dont l'application connaît la fiche.
    pub vignettes: HashMap<String, TextureHandle>,
    /// « Annuler », là où il a été dessiné : seul endroit où un clic agit pendant la file.
    pub bouton_annuler: Option<Rect>,
    demande: bool,
    /// Image d'egui au dernier survol du bouton : le cadre se montre alors sur la photo.
    survol: Option<u64>,
    lot: Option<Lot>,
    choix_du_dossier: Option<Tache<Option<PathBuf>>>,
    issue: Option<Issue>,
}

impl Export {
    /// Pourquoi le bouton est grisé ; `None` s'il peut servir. `proposees` : les vues qui ont de quoi montrer ;
    /// `cochees` : celles d'entre elles qui le sont.
    pub fn raison_de_l_interdiction(
        &self,
        proposees: usize,
        cochees: usize,
    ) -> Option<&'static str> {
        let Some(situation) = self.situation.filter(|s| !s.chargement) else {
            return Some("La photo est en cours de chargement");
        };
        if situation.calcul {
            Some("Calcul en cours…")
        } else if self.lot.is_some() {
            Some("Un enregistrement est déjà en cours")
        } else if proposees == 0 {
            Some("Rien à enregistrer : effacez une ligne ou posez un objet visible")
        } else if cochees == 0 {
            Some("Cochez au moins une vue")
        } else if self.images.nombre() == 0 {
            Some("Cochez « Avant », « Après » ou les deux côte à côte")
        } else if self.taille.pixels()[0].max(self.taille.pixels()[1]) > situation.taille_max {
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

    /// Une file ouvre encore des vues : les commandes sont bloquées.
    pub fn en_file(&self) -> bool {
        self.lot.as_ref().is_some_and(|lot| !lot.rendus_finis)
    }

    /// Les dernières images s'écrivent encore.
    pub fn en_ecriture(&self) -> bool {
        self.lot.as_ref().is_some_and(|lot| lot.rendus_finis)
    }

    pub fn avancement(&self) -> String {
        self.lot
            .as_ref()
            .map_or_else(String::new, |lot| lot.file.avancement())
    }

    pub fn issue(&self) -> Option<&Issue> {
        self.issue.as_ref()
    }

    pub fn echouer(&mut self, erreur: &str) {
        self.issue = Some(Issue {
            texte: format!("Enregistrement impossible : {erreur}"),
            dossier: None,
            erreur: true,
        });
    }

    /// Le dossier des images, créé au besoin.
    pub fn dossier_des_images(&self) -> Result<PathBuf, String> {
        let Some(dossier) = &self.dossier else {
            return fichier_image::dossier();
        };
        std::fs::create_dir_all(dossier)
            .map_err(|e| format!("dossier {} : {e}", dossier.display()))?;
        Ok(dossier.clone())
    }

    /// Demande un autre dossier, sur un fil à part : la fenêtre du système bloque.
    pub fn changer_de_dossier(&mut self, contexte: &Context) {
        if self.choix_du_dossier.as_ref().is_some_and(Tache::en_cours) {
            return;
        }
        let depart = self.dossier_des_images().ok();
        self.choix_du_dossier = Some(Tache::lancer(contexte, move || {
            let dialogue = FileDialog::new();
            depart
                .map_or(dialogue, |d| FileDialog::new().set_directory(d))
                .pick_folder()
        }));
    }

    pub fn commencer(&mut self, file: FileDeVues) -> Result<(), String> {
        self.issue = None;
        self.lot = Some(Lot {
            file,
            dossier: self.dossier_des_images()?,
            images: self.images,
            taille: self.taille,
            ecritures: Vec::new(),
            ecrites: 0,
            echecs: Vec::new(),
            rendus_finis: false,
        });
        Ok(())
    }

    /// La file, tant qu'elle ouvre des vues.
    pub fn file(&mut self) -> Option<&mut FileDeVues> {
        self.lot
            .as_mut()
            .filter(|lot| !lot.rendus_finis)
            .map(|lot| &mut lot.file)
    }

    /// La file a fini : restent les écritures.
    pub fn finir_la_file(&mut self) {
        if let Some(lot) = &mut self.lot {
            lot.rendus_finis = true;
        }
        self.bouton_annuler = None;
    }

    pub fn annuler(&mut self) {
        if let Some(file) = self.file() {
            file.annuler(Instant::now());
        }
    }

    /// À chaque image : relève les écritures et le choix du dossier ; dit la fin d'un lot.
    pub fn relever(&mut self) {
        if let Some(tache) = &mut self.choix_du_dossier {
            let choisi = tache.relever();
            if !tache.en_cours() {
                self.choix_du_dossier = None;
                if let Some(dossier) = choisi.flatten() {
                    self.dossier = Some(dossier);
                }
            }
        }
        let Some(lot) = &mut self.lot else {
            return;
        };
        lot.ecritures.retain_mut(|(vue, tache)| {
            match tache.relever_l_issue() {
                Some(Ok(ecrites)) => lot.ecrites += ecrites,
                Some(Err(erreur)) => lot.echecs.push((*vue, erreur)),
                None => return true,
            }
            false
        });
        if lot.rendus_finis && lot.ecritures.is_empty() {
            let mut echecs = lot.echecs.clone();
            echecs.extend_from_slice(lot.file.echecs());
            echecs.sort();
            let annulee = lot.file.annulee();
            self.issue = Some(issue_de_la_file(
                lot.ecrites,
                &lot.dossier,
                &echecs,
                annulee,
            ));
            self.lot = None;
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

impl Simulation {
    /// Le véhicule de la photo affichée, `photo`, dépasse au bas de sa vue.
    pub fn vehicule_dans_la_vue(&self, photo: &PhotoOuverte) -> bool {
        self.calcul()
            .filter(|calcul| calcul.entrees.photo == photo.fiche.id)
            .and_then(|calcul| calcul.vehicule())
            .is_some_and(|elevations| vehicule_a_l_ecran(&elevations, &photo.vue, photo.rapport()))
    }
}

#[cfg(test)]
mod tests;
