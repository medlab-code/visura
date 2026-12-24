// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Vignettes des autres passages : chargées en tâche de fond à la demande, gardées en texture egui.

use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui::{ColorImage, Context, TextureHandle, TextureOptions};
use interface::tache::Tache;
use services::ClientWeb;
use services::panoramax::octets;

use crate::photo::rendu_photo::Image;
use crate::photo::telechargement::{Contenu, decoder};

/// Nombre maximal de vignettes gardées ; la mémoire est vidée entièrement si elle déborde (valeur de départ, à ajuster
/// à l'essai).
const VIGNETTES_MAX: usize = 64;

enum Entree {
    EnCours(Tache<Result<Image, String>>),
    Prete(TextureHandle),
    /// Chargement échoué : mémorisé pour ne pas le relancer à chaque image.
    Echec,
}

/// Vignettes par identifiant de photo (UUID entier).
pub struct Vignettes {
    client: Arc<ClientWeb>,
    entrees: HashMap<String, Entree>,
}

impl Vignettes {
    pub fn new(client: Arc<ClientWeb>) -> Self {
        Self {
            client,
            entrees: HashMap::new(),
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
            if self.entrees.len() >= VIGNETTES_MAX {
                self.entrees.clear();
            }
            let tache = self.lancer(contexte, url);
            self.entrees.insert(id.to_owned(), Entree::EnCours(tache));
        }
        let entree = self.entrees.get_mut(id)?;
        if let Entree::EnCours(tache) = entree {
            let fini = match tache.relever() {
                Some(Ok(image)) => Some(Entree::Prete(texture(contexte, id, &image))),
                Some(Err(_)) => Some(Entree::Echec),
                None => (!tache.en_cours()).then_some(Entree::Echec),
            };
            if let Some(fini) = fini {
                *entree = fini;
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
