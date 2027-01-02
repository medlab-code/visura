// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! L'enregistrement des images de la simulation, côté application : ce qu'il faut savoir de la photo affichée, la file
//! des vues à ouvrir et à rendre, leurs vignettes, et les gestes retenus pendant ce temps.

use std::time::{Duration, Instant};

use eframe::egui::{Context, Event, Key, RawInput};

use crate::photo::fichier_image;
use crate::photo::rendu_photo::RenduPhoto;
use crate::simulation::export::Situation;
use crate::simulation::file_de_vues::{Constat, Ordre, Vue};
use crate::{Visura, horloge};

/// Rythme des images pendant la file : les attentes avancent même sans rien qui bouge.
const RYTHME: Duration = Duration::from_millis(100);

impl Visura {
    /// Dit à l'export de la simulation où en est la photo, et fait avancer la file des vues. Après
    /// [`Visura::peindre_la_simulation`], dans l'image du clic.
    pub(crate) fn suivre_l_export_de_la_simulation(
        &mut self,
        contexte: &Context,
        cadre: &eframe::Frame,
    ) {
        let (Some(wgpu), Some(photo)) = (cadre.wgpu_render_state(), &self.photo) else {
            return;
        };
        let masquable = self.vue_dessus.masquable() && !self.vue_dessus.masque_dans_la_photo;
        let situation = Situation {
            chargement: photo.en_chargement() || photo.hd_en_cours() || photo.envois_en_attente(),
            calcul: self.hauteur.simulation.calcul_en_attente(),
            taille_max: self.limite_texture,
            vehicule_a_masquer: masquable && self.hauteur.simulation.vehicule_dans_la_vue(photo),
        };
        let masque_attendu = self.vue_dessus.vehicule_masque
            && masquable
            && !wgpu
                .renderer
                .read()
                .callback_resources
                .get::<RenduPhoto>()
                .is_some_and(RenduPhoto::masque_defini);
        self.hauteur.simulation.lancer_l_import(contexte, cadre);
        if self.hauteur.simulation.export.situation.replace(situation) != Some(situation) {
            contexte.request_repaint();
        }
        self.fournir_les_vignettes(contexte);
        if self.hauteur.simulation.export.prendre_la_demande() {
            self.hauteur.simulation.lancer_la_file();
            contexte.request_repaint();
        }
        self.avancer_la_file(contexte, cadre, !masque_attendu);
    }

    /// Les vignettes des vues dont la fiche est connue ; les autres montrent leur nom.
    fn fournir_les_vignettes(&mut self, contexte: &Context) {
        if !self.hauteur.simulation.presente() {
            return;
        }
        for vue in self.hauteur.simulation.vues_a_enregistrer() {
            let id = vue.vue.photo;
            let fiche = self
                .photo
                .as_ref()
                .filter(|photo| photo.fiche.id == id)
                .map(|photo| photo.fiche.clone())
                .or_else(|| self.fiches_connues.trouver(&id));
            let url = fiche.and_then(|fiche| fiche.url_vignette);
            if let Some(texture) = self.vignettes.texture(contexte, &id, url.as_deref()) {
                self.hauteur.simulation.export.vignettes.insert(id, texture);
            }
        }
    }

    /// `masque_pret` : le véhicule masqué, s'il est demandé, est prêt à être dessiné.
    fn avancer_la_file(&mut self, contexte: &Context, cadre: &eframe::Frame, masque_pret: bool) {
        let Some(cible) = self
            .hauteur
            .simulation
            .export
            .file()
            .map(|file| file.cible().to_owned())
        else {
            return;
        };
        let Some(photo) = &self.photo else {
            return;
        };
        contexte.request_repaint_after(RYTHME);
        let affichee = photo.fiche.id.clone();
        let ici = affichee == cible;
        let erreur = if ici {
            photo.erreur.clone()
        } else if self.recherches.ouverture.is_none() {
            // L'ouverture a échoué : la photo précédente est restée
            self.message.clone()
        } else {
            None
        };
        let pret = ici
            && !photo.en_chargement()
            && !photo.hd_en_cours()
            && !photo.envois_en_attente()
            && photo.reste_avant_hd(Instant::now()).is_none()
            && self.hauteur.simulation.prete(&cible);
        let constat = Constat {
            affichee,
            pret,
            confort: masque_pret && !self.lieux.en_attente(&cible),
            erreur,
        };
        let Some(file) = self.hauteur.simulation.export.file() else {
            return;
        };
        match file.avancer(&constat, Instant::now()) {
            Ordre::Attendre => {}
            Ordre::Ouvrir(photo) => {
                self.hauteur.simulation.retablir_le_cadrage(&photo);
                self.aller_a(contexte, &photo, None);
                contexte.request_repaint();
            }
            Ordre::Rendre(vue) => self.rendre_la_vue(contexte, cadre, vue),
            Ordre::Finir => {
                // Annulée pendant un chargement, la file laisserait s'ouvrir la vue qu'elle attendait
                self.recherches.abandonner_les_ouvertures_sauf(&cible);
                self.hauteur.simulation.export.finir_la_file();
                contexte.request_repaint();
            }
        }
    }

    fn rendre_la_vue(&mut self, contexte: &Context, cadre: &eframe::Frame, vue: Vue) {
        let (Some(wgpu), Some(photo)) = (cadre.wgpu_render_state(), &self.photo) else {
            return;
        };
        let id = &photo.fiche.id;
        let nom = self.lieux.nom_de_fichier(id).map_or_else(
            || fichier_image::nom_sans_lieu(horloge::maintenant(), id),
            str::to_owned,
        );
        let complete = self
            .hauteur
            .simulation
            .simulation_complete(id, photo.sd_gardee().as_ref());
        let copies = {
            let mut renderer = wgpu.renderer.write();
            match renderer.callback_resources.get_mut::<RenduPhoto>() {
                Some(rendu) => self.hauteur.simulation.rendre_la_vue_pour_export(
                    (&wgpu.device, &wgpu.queue),
                    rendu,
                    complete.as_ref(),
                ),
                None => Err("la photo n'est pas affichée".to_owned()),
            }
        };
        let rendue = copies.and_then(|copies| {
            self.hauteur.simulation.enregistrer_les_copies(
                contexte,
                copies,
                &photo.fiche,
                (vue.numero, nom),
            )
        });
        if let Some(file) = self.hauteur.simulation.export.file() {
            match rendue {
                Ok(()) => file.rendue(Instant::now()),
                Err(erreur) => file.echouer(&erreur, Instant::now()),
            }
        }
        contexte.request_repaint();
    }

    /// Pendant la file, ni touche, ni molette, ni clic hors d'« Annuler » : rien ne doit changer la photo ou le projet.
    /// Échap annule.
    pub(crate) fn retenir_les_gestes_pendant_la_file(&mut self, entree: &mut RawInput) {
        let export = &mut self.hauteur.simulation.export;
        if !export.en_file() {
            return;
        }
        let bouton = export.bouton_annuler;
        let mut annuler = false;
        entree.events.retain(|evenement| match evenement {
            // Un bouton relâché passe toujours : sinon il resterait tenu
            Event::PointerButton { pos, pressed, .. } => {
                !pressed || bouton.is_some_and(|zone| zone.contains(*pos))
            }
            Event::Key { key, pressed, .. } => {
                annuler |= *pressed && *key == Key::Escape;
                !pressed
            }
            Event::Text(_) | Event::Paste(_) | Event::Copy | Event::Cut => false,
            Event::MouseWheel { .. } | Event::Zoom(_) => false,
            _ => true,
        });
        entree.dropped_files.clear();
        if annuler {
            export.annuler();
        }
    }
}
