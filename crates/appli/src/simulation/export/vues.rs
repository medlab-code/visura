// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Les vues à enregistrer : celles qui ont de quoi montrer, la file qu'on lance et le rendu de chacune.

use std::time::Instant;

use coeur::simulation::objets::Objet;
use eframe::egui::Context;
use eframe::egui_wgpu::wgpu;
use interface::tache::Tache;
use services::panoramax::Photo;

use super::ecriture::{Copie, Description, copier, exporter};
use crate::photo::rendu_photo::RenduPhoto;
use crate::simulation::file_de_vues::{FileDeVues, Vue as VueDeFile};
use crate::simulation::legende::Origine;
use crate::simulation::{Saisie, Simulation};

/// Une vue du projet proposée à l'enregistrement.
#[derive(Clone, Debug, PartialEq)]
pub struct VueAEnregistrer {
    pub vue: VueDeFile,
    pub affichee: bool,
    /// Pourquoi elle ne peut pas être cochée.
    pub raison: Option<&'static str>,
}

/// Pourquoi la vue de `saisie` n'aurait rien à montrer ; `None` si elle a de quoi.
fn raison_de_rien(saisie: &Saisie) -> Option<&'static str> {
    let tampons = saisie
        .tampons
        .iter()
        .any(|t| t.visible && t.points.len() >= 3);
    let au_carrefour = saisie.objets.iter().any(|o| {
        o.visible && matches!(o.objet, Objet::Panneau(panneau) if panneau.carrefour.is_some())
    });
    // Les autres objets et les effacements se placent d'après le bord
    let sur_le_bord = saisie.objets.iter().any(|o| o.visible)
        || saisie
            .effacements
            .iter()
            .any(|e| e.visible && e.points.len() >= 2);
    if tampons || au_carrefour || (sur_le_bord && saisie.bord.len() >= 2) {
        None
    } else if sur_le_bord {
        Some("Bord de la route à cliquer")
    } else {
        Some("Rien à montrer sur cette vue")
    }
}

impl Simulation {
    /// Les vues du projet, celle affichée seule tant qu'il n'est vu que d'elle.
    pub fn vues_a_enregistrer(&self) -> Vec<VueAEnregistrer> {
        let Some(ici) = self.photo_affichee() else {
            return Vec::new();
        };
        let mut photos: Vec<String> = self
            .vues_de_l_amenagement()
            .into_iter()
            .map(|vue| vue.photo)
            .collect();
        if !photos.contains(&ici) {
            photos = vec![ici.clone()];
        }
        photos
            .into_iter()
            .enumerate()
            .map(|(rang, photo)| VueAEnregistrer {
                affichee: photo == ici,
                raison: raison_de_rien(&self.saisie_de(&photo).cloned().unwrap_or_default()),
                vue: VueDeFile {
                    photo,
                    numero: rang + 1,
                },
            })
            .collect()
    }

    /// Les vues cochées, qui seront enregistrées.
    pub fn vues_cochees(&self) -> Vec<VueDeFile> {
        self.vues_a_enregistrer()
            .into_iter()
            .filter(|v| v.raison.is_none() && !self.export.decochees.contains(&v.vue.photo))
            .map(|v| v.vue)
            .collect()
    }

    /// Lance la file des vues cochées.
    pub fn lancer_la_file(&mut self) {
        let vues = self.vues_cochees();
        let Some(depart) = self.photo_affichee().filter(|_| !vues.is_empty()) else {
            return;
        };
        let file = FileDeVues::nouvelle(depart, vues, Instant::now());
        if let Err(erreur) = self.export.commencer(file) {
            self.export.echouer(&erreur);
        }
    }

    /// Rend la photo et sa retouche GPU avec `complete` déjà calculée (appelé sous verrou `wgpu.renderer.write()`).
    pub fn rendre_la_vue_pour_export(
        &self,
        (device, queue): (&wgpu::Device, &wgpu::Queue),
        rendu: &mut RenduPhoto,
        complete: Option<&crate::simulation::rendu::SimulationAPoser>,
    ) -> Result<Option<[Copie; 2]>, String> {
        let Some(taille) = self.export.lot.as_ref().map(|lot| lot.taille) else {
            return Ok(None);
        };
        let complete = complete.ok_or("rien à montrer sur cette vue")?;
        let [avant, apres] = rendu
            .rendre_pour_export(device, queue, taille.pixels(), complete)
            .ok_or("la photo n'est pas affichée")?;
        Ok(Some([
            copier(device, queue, &avant)?,
            copier(device, queue, &apres)?,
        ]))
    }

    /// Lance l'écriture disque des deux images déjà copiées hors du verrou GPU.
    pub fn enregistrer_les_copies(
        &mut self,
        contexte: &Context,
        copies: Option<[Copie; 2]>,
        fiche: &Photo,
        (numero, nom): (usize, String),
    ) -> Result<(), String> {
        let (Some(copies), Some((images, dossier))) = (
            copies,
            self.export
                .lot
                .as_ref()
                .map(|lot| (lot.images, lot.dossier.clone())),
        ) else {
            return Ok(());
        };
        let description = Description {
            origine: Origine::de(fiche),
            nom,
        };
        let tache = Tache::lancer(contexte, move || {
            exporter(copies, &description, images, &dossier)
        });
        if let Some(lot) = &mut self.export.lot {
            lot.ecritures.push((numero, tache));
        }
        Ok(())
    }
}
