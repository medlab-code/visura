// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Vignettes des autres passages : chargées en tâche de fond à la demande, gardées en texture egui.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use eframe::egui::{ColorImage, Context, TextureHandle, TextureOptions};
use interface::tache::Tache;
use services::ClientWeb;
use services::panoramax::octets;

use crate::photo::echecs::{DELAI_DU_NOUVEL_ESSAI, Echecs};
use crate::photo::rendu_photo::Image;
use crate::photo::telechargement::{Contenu, decoder};

/// Nombre maximal de vignettes gardées en mémoire (éviction de la moins récemment utilisée).
const VIGNETTES_MAX: usize = 64;

enum Entree {
    EnCours(Tache<Result<Image, String>>),
    Prete(TextureHandle),
}

/// Vignettes par identifiant de photo (UUID entier).
pub struct Vignettes {
    client: Arc<ClientWeb>,
    entrees: HashMap<String, (Entree, u64)>,
    horloge: u64,
    echecs: Echecs<String>,
}

impl Vignettes {
    pub fn new(client: Arc<ClientWeb>) -> Self {
        Self {
            client,
            entrees: HashMap::new(),
            horloge: 0,
            echecs: Echecs::default(),
        }
    }

    fn tictac(&mut self) -> u64 {
        self.horloge = self.horloge.wrapping_add(1);
        self.horloge
    }

    fn evincer_une(&mut self) {
        let victime = self
            .entrees
            .iter()
            .filter(|(_, (entree, _))| matches!(entree, Entree::Prete(_)))
            .min_by_key(|(_, (_, vu))| *vu)
            .or_else(|| self.entrees.iter().min_by_key(|(_, (_, vu))| *vu))
            .map(|(cle, _)| cle.clone());
        if let Some(cle) = victime {
            self.entrees.remove(&cle);
        }
    }

    /// Texture de la vignette de la photo `id` si elle est prête. Le chargement de `url` démarre au premier appel ;
    /// sans adresse, rien n'est chargé.
    pub fn texture(
        &mut self,
        contexte: &Context,
        id: &str,
        url: Option<&str>,
    ) -> Option<TextureHandle> {
        if !self.entrees.contains_key(id) {
            let url = url?;
            self.echecs.relacher(Instant::now());
            if self.echecs.ecarte(id) {
                return None;
            }
            if self.entrees.len() >= VIGNETTES_MAX {
                self.evincer_une();
            }
            let tache = self.lancer(contexte, url);
            let horodatage = self.tictac();
            self.entrees
                .insert(id.to_owned(), (Entree::EnCours(tache), horodatage));
        }
        let horodatage = self.tictac();
        let (entree, vu) = self.entrees.get_mut(id)?;
        *vu = horodatage;
        if let Entree::EnCours(tache) = entree {
            match tache.relever() {
                Some(Ok(image)) => *entree = Entree::Prete(texture(contexte, id, &image)),
                None if tache.en_cours() => {}
                Some(Err(_)) | None => {
                    self.entrees.remove(id);
                    self.echecs.noter(id.to_owned(), Instant::now());
                    contexte.request_repaint_after(DELAI_DU_NOUVEL_ESSAI);
                    return None;
                }
            }
        }
        match entree {
            Entree::Prete(texture) => Some(texture.clone()),
            _ => None,
        }
    }

    fn lancer(&self, contexte: &Context, url: &str) -> Tache<Result<Image, String>> {
        let (client, url) = (Arc::clone(&self.client), url.to_owned());
        Tache::lancer(contexte, move || {
            octets(&client, &url).and_then(|octets| decoder(&octets, Contenu::Sd))
        })
    }
}

fn texture(contexte: &Context, id: &str, image: &Image) -> TextureHandle {
    let taille = [image.largeur as usize, image.hauteur as usize];
    let couleurs = ColorImage::from_rgba_unmultiplied(taille, &image.rgba);
    contexte.load_texture(format!("vignette_{id}"), couleurs, TextureOptions::LINEAR)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evincer_une_retire_la_vignette_prete_la_plus_ancienne() {
        use eframe::egui::Color32;

        let ctx = Context::default();
        let client = Arc::new(ClientWeb::new(
            services::Application {
                dossier_cache: "visura-essais",
                agent: "visura-essais",
            },
            None,
        ));
        let mut vignettes = Vignettes::new(client);
        let tex = |nom: &str| {
            ctx.load_texture(
                nom,
                ColorImage::filled([1, 1], Color32::WHITE),
                TextureOptions::LINEAR,
            )
        };
        vignettes
            .entrees
            .insert("a".to_owned(), (Entree::Prete(tex("a")), 1));
        vignettes
            .entrees
            .insert("b".to_owned(), (Entree::Prete(tex("b")), 5));
        vignettes
            .entrees
            .insert("c".to_owned(), (Entree::Prete(tex("c")), 3));
        vignettes.evincer_une();
        assert!(!vignettes.entrees.contains_key("a"));
        assert!(vignettes.entrees.contains_key("b"));
        assert!(vignettes.entrees.contains_key("c"));
    }
}
