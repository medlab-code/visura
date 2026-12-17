// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Photos voisines préparées à l'avance (fiche et image SD), pour passer à la photo suivante ou précédente sans attendre.

use std::sync::Arc;

use eframe::egui::Context;
use interface::tache::Tache;
use services::ClientWeb;
use services::panoramax::{Photo, octets, photo_par_id};

use crate::rendu_photo::Image;
use crate::telechargement::{Contenu, decoder};

/// Photo à ouvrir ; sans image SD, la visionneuse la télécharge elle-même.
pub struct PhotoPrete {
    pub fiche: Photo,
    pub sd: Option<Image>,
}

pub type ChargementPhoto = Tache<Result<PhotoPrete, String>>;

/// Charge la fiche et l'image SD de la photo `id` (UUID entier) en tâche de fond.
pub fn charger(contexte: &Context, client: &Arc<ClientWeb>, id: &str) -> ChargementPhoto {
    let (client, id) = (Arc::clone(client), id.to_owned());
    Tache::lancer(contexte, move || {
        let fiche = photo_par_id(&client, &id)?;
        let sd = octets(&client, &fiche.url_sd)
            .and_then(|octets| decoder(&octets, Contenu::Sd))
            .ok();
        Ok(PhotoPrete { fiche, sd })
    })
}

/// État d'une voisine demandée par l'utilisateur.
pub enum Voisine {
    Prete(Box<PhotoPrete>),
    EnCours(ChargementPhoto),
}

#[derive(Default)]
pub struct Voisines {
    chargements: Vec<(String, ChargementPhoto)>,
}

impl Voisines {
    /// Prépare les photos `ids` et oublie les autres. `lancer` démarre le chargement d'une photo.
    pub fn preparer(&mut self, ids: &[&str], lancer: impl Fn(&str) -> ChargementPhoto) {
        self.chargements
            .retain(|(id, _)| ids.contains(&id.as_str()));
        for &id in ids {
            if !self.chargements.iter().any(|(present, _)| present == id) {
                self.chargements.push((id.to_owned(), lancer(id)));
            }
        }
    }

    /// Retire la photo `id` ; `None` si elle n'a pas été préparée ou si son chargement a échoué.
    pub fn prendre(&mut self, id: &str) -> Option<Voisine> {
        let rang = self
            .chargements
            .iter()
            .position(|(present, _)| present == id)?;
        let (_, mut tache) = self.chargements.swap_remove(rang);
        match tache.relever() {
            Some(resultat) => resultat.ok().map(|photo| Voisine::Prete(Box::new(photo))),
            None => tache.en_cours().then_some(Voisine::EnCours(tache)),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::photo::essais::fiche_a_360;

    fn tache(resultat: Result<PhotoPrete, String>) -> ChargementPhoto {
        let tache = Tache::lancer(&Context::default(), move || resultat);
        std::thread::sleep(std::time::Duration::from_millis(50));
        tache
    }

    #[test]
    fn chaque_voisine_est_chargee_une_fois_puis_rendue() {
        let lances = RefCell::new(Vec::new());
        let lancer = |id: &str| {
            lances.borrow_mut().push(id.to_owned());
            tache(Ok(PhotoPrete {
                fiche: fiche_a_360(None),
                sd: None,
            }))
        };
        let mut voisines = Voisines::default();
        voisines.preparer(&["a", "b"], lancer);
        voisines.preparer(&["a", "b"], lancer);
        voisines.preparer(&["b", "c"], lancer);
        assert_eq!(*lances.borrow(), ["a", "b", "c"]);
        assert!(voisines.prendre("a").is_none(), "oubliée");
        assert!(matches!(voisines.prendre("b"), Some(Voisine::Prete(_))));
        assert!(voisines.prendre("b").is_none(), "déjà prise");
    }

    #[test]
    fn un_echec_laisse_la_place_a_un_nouveau_chargement() {
        let mut voisines = Voisines::default();
        voisines.preparer(&["a"], |_| tache(Err("panne".to_owned())));
        assert!(voisines.prendre("a").is_none());
    }
}
