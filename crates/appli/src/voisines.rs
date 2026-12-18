// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Photos voisines préparées à l'avance (fiche et image SD), pour passer à la photo suivante ou précédente sans attendre.

use std::collections::HashMap;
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

/// Nombre maximal de fiches gardées (valeur de départ, à ajuster à l'essai).
const FICHES_MAX: usize = 300;

/// Fiches déjà rendues par la recherche de la séquence : les rouvrir n'appelle plus le serveur.
#[derive(Default)]
pub struct FichesConnues {
    fiches: HashMap<String, Photo>,
}

impl FichesConnues {
    /// Garde `nouvelles` ; si la mémoire déborde, elle est vidée entièrement d'abord.
    pub fn retenir(&mut self, nouvelles: Vec<Photo>) {
        if self.fiches.len() + nouvelles.len() > FICHES_MAX {
            self.fiches.clear();
        }
        for fiche in nouvelles.into_iter().take(FICHES_MAX) {
            self.fiches.insert(fiche.id.clone(), fiche);
        }
    }

    pub fn trouver(&self, id: &str) -> Option<Photo> {
        self.fiches.get(id).cloned()
    }
}

/// La fiche déjà connue, sinon celle que rend `demander` (appel au serveur).
fn fiche_connue_ou_demandee(
    connue: Option<Photo>,
    demander: impl FnOnce() -> Result<Photo, String>,
) -> Result<Photo, String> {
    connue.map_or_else(demander, Ok)
}

/// Charge la fiche (sauf si `connue`) et l'image SD de la photo `id` (UUID entier) en tâche de fond.
pub fn charger(
    contexte: &Context,
    client: &Arc<ClientWeb>,
    id: &str,
    connue: Option<Photo>,
) -> ChargementPhoto {
    let (client, id) = (Arc::clone(client), id.to_owned());
    Tache::lancer(contexte, move || {
        let fiche = fiche_connue_ou_demandee(connue, || photo_par_id(&client, &id))?;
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

/// Sens de la marche : celui de la dernière ouverture de la photo suivante ou précédente.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Sens {
    #[default]
    Avant,
    Arriere,
}

impl Sens {
    fn inverse(self) -> Self {
        match self {
            Self::Avant => Self::Arriere,
            Self::Arriere => Self::Avant,
        }
    }
}

/// Identifiant de la voisine de `photo` dans le sens `sens`.
fn voisine_dans_le_sens(photo: &Photo, sens: Sens) -> Option<&str> {
    let voisine = match sens {
        Sens::Avant => &photo.suivante,
        Sens::Arriere => &photo.precedente,
    };
    voisine.as_ref().map(|voisine| voisine.id.as_str())
}

/// Photos à préparer, dans l'ordre : la voisine immédiate dans le sens, celle de l'autre côté, puis celle à deux pas
/// dans le sens (voisine de `voisine_dans_le_sens`, si sa fiche est connue). Sans doublon ni la photo courante.
pub fn photos_a_preparer(
    courante: &Photo,
    sens: Sens,
    voisine_dans_le_sens_fiche: Option<&Photo>,
) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    let candidates = [
        voisine_dans_le_sens(courante, sens),
        voisine_dans_le_sens(courante, sens.inverse()),
        voisine_dans_le_sens_fiche.and_then(|fiche| voisine_dans_le_sens(fiche, sens)),
    ];
    for id in candidates.into_iter().flatten() {
        if id != courante.id && !ids.iter().any(|present| present == id) {
            ids.push(id.to_owned());
        }
    }
    ids
}

/// État d'un chargement gardé : le résultat d'un chargement fini n'est pas perdu.
enum Etat {
    EnCours(ChargementPhoto),
    Prete(Box<PhotoPrete>),
    Echec,
}

impl Etat {
    /// Relève le résultat d'un chargement fini.
    fn relever(&mut self) {
        let Self::EnCours(tache) = self else { return };
        match tache.relever() {
            Some(Ok(photo)) => *self = Self::Prete(Box::new(photo)),
            Some(Err(_)) => *self = Self::Echec,
            None if !tache.en_cours() => *self = Self::Echec,
            None => {}
        }
    }
}

#[derive(Default)]
pub struct Voisines {
    chargements: Vec<(String, Etat)>,
}

impl Voisines {
    /// Prépare les photos `ids` (lancées dans cet ordre) et oublie les autres. `lancer` démarre le chargement d'une photo.
    pub fn preparer(&mut self, ids: &[&str], lancer: impl Fn(&str) -> ChargementPhoto) {
        self.chargements
            .retain(|(id, _)| ids.contains(&id.as_str()));
        for &id in ids {
            if !self.chargements.iter().any(|(present, _)| present == id) {
                self.chargements
                    .push((id.to_owned(), Etat::EnCours(lancer(id))));
            }
        }
    }

    /// Fiche de la voisine `id` si elle est prête, sans la retirer.
    pub fn fiche(&mut self, id: &str) -> Option<&Photo> {
        let (_, etat) = self
            .chargements
            .iter_mut()
            .find(|(present, _)| present == id)?;
        etat.relever();
        match etat {
            Etat::Prete(photo) => Some(&photo.fiche),
            _ => None,
        }
    }

    /// Retire la photo `id` ; `None` si elle n'a pas été préparée ou si son chargement a échoué.
    pub fn prendre(&mut self, id: &str) -> Option<Voisine> {
        let rang = self
            .chargements
            .iter()
            .position(|(present, _)| present == id)?;
        let (_, mut etat) = self.chargements.swap_remove(rang);
        etat.relever();
        match etat {
            Etat::Prete(photo) => Some(Voisine::Prete(photo)),
            Etat::EnCours(tache) => Some(Voisine::EnCours(tache)),
            Etat::Echec => None,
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
    fn une_fiche_connue_n_est_pas_demandee() {
        let connue = fiche_connue_ou_demandee(Some(fiche_a_360(None)), || {
            panic!("la fiche connue ne doit pas être demandée")
        });
        assert!(connue.is_ok());
        let demandee = fiche_connue_ou_demandee(None, || Err("demandée".to_owned()));
        assert_eq!(demandee.err().as_deref(), Some("demandée"));
    }

    #[test]
    fn la_memoire_des_fiches_est_videe_quand_elle_deborde() {
        let fiche = |id: usize| Photo {
            id: id.to_string(),
            ..fiche_a_360(None)
        };
        let mut connues = FichesConnues::default();
        connues.retenir((0..FICHES_MAX).map(fiche).collect());
        assert!(connues.trouver("0").is_some());
        connues.retenir(vec![fiche(FICHES_MAX)]);
        assert!(connues.trouver("0").is_none(), "vidée");
        assert!(connues.trouver(&FICHES_MAX.to_string()).is_some());
    }

    fn fiche_liee(id: &str, precedente: Option<&str>, suivante: Option<&str>) -> Photo {
        let voisine = |id: &str| {
            Some(services::panoramax::Voisine {
                id: id.to_owned(),
                position: geo::geodesie::LonLat {
                    lon: 5.0,
                    lat: 47.0,
                },
            })
        };
        Photo {
            id: id.to_owned(),
            precedente: precedente.and_then(voisine),
            suivante: suivante.and_then(voisine),
            ..fiche_a_360(None)
        }
    }

    #[test]
    fn en_marche_avant_la_photo_a_deux_pas_vient_apres_la_suivante() {
        let courante = fiche_liee("c", Some("p"), Some("s"));
        let suivante = fiche_liee("s", Some("c"), Some("ss"));
        assert_eq!(
            photos_a_preparer(&courante, Sens::Avant, Some(&suivante)),
            ["s", "p", "ss"]
        );
    }

    #[test]
    fn en_marche_arriere_la_photo_a_deux_pas_vient_avant_la_precedente() {
        let courante = fiche_liee("c", Some("p"), Some("s"));
        let precedente = fiche_liee("p", Some("pp"), Some("c"));
        assert_eq!(
            photos_a_preparer(&courante, Sens::Arriere, Some(&precedente)),
            ["p", "s", "pp"]
        );
    }

    #[test]
    fn sans_fiche_de_la_voisine_pas_de_photo_a_deux_pas() {
        let courante = fiche_liee("c", Some("p"), Some("s"));
        assert_eq!(photos_a_preparer(&courante, Sens::Avant, None), ["s", "p"]);
    }

    #[test]
    fn en_fin_de_sequence_il_ne_reste_que_ce_qui_existe() {
        let courante = fiche_liee("c", Some("p"), Some("s"));
        let derniere = fiche_liee("s", Some("c"), None);
        assert_eq!(
            photos_a_preparer(&courante, Sens::Avant, Some(&derniere)),
            ["s", "p"]
        );
        let seule = fiche_liee("c", None, None);
        assert!(photos_a_preparer(&seule, Sens::Avant, None).is_empty());
    }

    #[test]
    fn la_fiche_d_une_voisine_prete_se_lit_sans_la_retirer() {
        let mut voisines = Voisines::default();
        voisines.preparer(&["a"], |_| {
            tache(Ok(PhotoPrete {
                fiche: fiche_liee("a", None, Some("b")),
                sd: None,
            }))
        });
        assert_eq!(voisines.fiche("a").map(|f| f.id.as_str()), Some("a"));
        assert_eq!(voisines.fiche("a").map(|f| f.id.as_str()), Some("a"));
        assert!(matches!(voisines.prendre("a"), Some(Voisine::Prete(_))));
        assert!(voisines.fiche("a").is_none());
    }

    #[test]
    fn un_echec_laisse_la_place_a_un_nouveau_chargement() {
        let mut voisines = Voisines::default();
        voisines.preparer(&["a"], |_| tache(Err("panne".to_owned())));
        assert!(voisines.prendre("a").is_none());
    }
}
