// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Les rebouchages de la photo affichée : les trous voulus, groupés, un seul calcul à la fois sur un fil à part, les
//! dernières pièces gardées. La pièce d'avant reste montrée tant que la suivante n'est pas prête. Rien n'est
//! enregistré : une pièce se recalcule de la saisie et de la photo.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use coeur::dessus::contour::COLONNES;
use coeur::hauteur::Direction;
use coeur::simulation::rebouchage::{Demande, Piece, Trou, groupes, voisin};
use eframe::egui::Context;
use interface::tache::Tache;

use crate::simulation::retrait_pixels::{Sources, calculer};

/// Pièces gardées au plus, au-delà de celles de la photo affichée : choix de Visura, quelques « Annuler ».
const GARDEES: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Genre {
    Objet,
    Ligne,
}

/// Un objet à ôter ou une ligne à effacer d'après les alentours.
#[derive(Clone, Debug)]
pub struct Element {
    pub genre: Genre,
    pub rang: usize,
    pub points: Vec<Direction>,
    /// Un objet en a un ; une ligne un par partie vue.
    pub trous: Vec<Trou>,
}

/// Ce qui n'est pas à calculer mais compte pour le calcul.
pub struct Autour {
    /// Ce qui est ôté autrement : rien ne s'y copie.
    pub interdits: Vec<Trou>,
    pub vehicule: Option<[f32; COLONNES]>,
}

/// Où en est un élément.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Avancement {
    Calcul,
    /// Pixels rebouchés.
    Pret(usize),
    Echec(String),
}

#[derive(Clone, PartialEq)]
struct Cle {
    photo: String,
    demande: Demande,
}

struct Travail {
    cle: Cle,
    annuler: Arc<AtomicBool>,
    tache: Tache<Result<Piece, String>>,
}

/// Une pièce à l'écran et les éléments qu'elle ôte.
struct Montree {
    elements: Vec<(Genre, Vec<Direction>)>,
    piece: Arc<Piece>,
}

#[derive(Default)]
pub struct Retraits {
    /// La plus ancienne en tête.
    faits: VecDeque<(Cle, Result<Arc<Piece>, String>)>,
    travail: Option<Travail>,
    photo: String,
    montrees: Vec<Montree>,
    avancements: Vec<(Genre, usize, Avancement)>,
    en_attente: bool,
}

/// Les éléments de `montree` existent encore : chacun garde au moins un point d'un élément voulu du même genre.
fn encore_voulue(montree: &Montree, elements: &[Element]) -> bool {
    montree.elements.iter().all(|(genre, points)| {
        elements
            .iter()
            .any(|e| e.genre == *genre && e.points.iter().any(|p| points.contains(p)))
    })
}

impl Retraits {
    /// Les pièces à poser sur la photo de la dernière [`Retraits::avancer`].
    pub fn pieces(&self) -> Vec<Arc<Piece>> {
        self.montrees.iter().map(|m| Arc::clone(&m.piece)).collect()
    }

    /// Un calcul manque encore : un export attend.
    pub fn en_attente(&self) -> bool {
        self.en_attente
    }

    pub fn avancement(&self, genre: Genre, rang: usize) -> Option<&Avancement> {
        self.avancements
            .iter()
            .find(|(g, r, _)| (*g, *r) == (genre, rang))
            .map(|(_, _, a)| a)
    }

    /// Plus de photo à reboucher : le calcul en cours est annulé, les pièces restent gardées.
    pub fn quitter(&mut self) {
        if let Some(travail) = &self.travail {
            travail.annuler.store(true, Ordering::Relaxed);
        }
        self.montrees.clear();
        self.avancements.clear();
        self.en_attente = false;
    }

    /// À chaque image : relève le calcul fini, annule celui qui ne sert plus, lance le suivant (`libre` : rien n'est en
    /// train d'être glissé) et choisit les pièces à montrer. `sources` : `None` tant que l'image n'est pas là. Vrai si
    /// ce qu'il y a à dire ou à montrer a changé.
    pub fn avancer(
        &mut self,
        contexte: &Context,
        photo: &str,
        elements: &[Element],
        autour: &Autour,
        sources: Option<&Sources>,
        libre: bool,
    ) -> bool {
        if self.photo != photo {
            self.montrees.clear();
            photo.clone_into(&mut self.photo);
        }
        self.relever();
        let voulus = sources.map_or_else(Vec::new, |s| {
            demandes(photo, elements, autour, s.dimensions())
        });
        if let Some(travail) = &self.travail
            && !voulus.iter().any(|(cle, _)| *cle == travail.cle)
        {
            travail.annuler.store(true, Ordering::Relaxed);
            // Détache l'ancien fil annulé pour ne pas bloquer le lancement immédiat de la demande courante.
            self.travail = None;
        }
        if let Some(sources) = sources
            && libre
            && self.travail.is_none()
            && let Some((cle, _)) = voulus.iter().find(|(cle, _)| self.fait(cle).is_none())
        {
            self.lancer(contexte, cle.clone(), sources.clone());
        }
        self.borner(&voulus);
        let avancements = self.avancements_de(elements, &voulus, sources.is_none());
        let en_attente = avancements.iter().any(|(_, _, a)| *a == Avancement::Calcul);
        let montrees = self.a_montrer(elements, &voulus, sources.is_none());
        let change = avancements != self.avancements
            || !montrees
                .iter()
                .map(|m| Arc::as_ptr(&m.piece))
                .eq(self.montrees.iter().map(|m| Arc::as_ptr(&m.piece)));
        self.avancements = avancements;
        self.en_attente = en_attente;
        self.montrees = montrees;
        change
    }

    fn fait(&self, cle: &Cle) -> Option<&Result<Arc<Piece>, String>> {
        self.faits
            .iter()
            .find(|(autre, _)| autre == cle)
            .map(|(_, issue)| issue)
    }

    fn relever(&mut self) {
        let Some(travail) = &mut self.travail else {
            return;
        };
        let Some(issue) = travail.tache.relever_l_issue() else {
            return;
        };
        if let Some(travail) = self.travail.take()
            && !travail.annuler.load(Ordering::Relaxed)
        {
            self.faits.push_back((travail.cle, issue.map(Arc::new)));
        }
    }

    fn lancer(&mut self, contexte: &Context, cle: Cle, sources: Sources) {
        let annuler = Arc::new(AtomicBool::new(false));
        let (demande, drapeau) = (cle.demande.clone(), Arc::clone(&annuler));
        let tache = Tache::lancer(contexte, move || calculer(&demande, &sources, &drapeau));
        self.travail = Some(Travail {
            cle,
            annuler,
            tache,
        });
    }

    /// Oublie les plus anciennes pièces qui ne servent pas à la photo affichée.
    fn borner(&mut self, voulus: &[(Cle, Vec<usize>)]) {
        let mut rang = 0;
        while self.faits.len() > GARDEES.max(voulus.len()) && rang < self.faits.len() {
            if voulus.iter().any(|(cle, _)| *cle == self.faits[rang].0) {
                rang += 1;
            } else {
                self.faits.remove(rang);
            }
        }
    }

    fn avancements_de(
        &self,
        elements: &[Element],
        voulus: &[(Cle, Vec<usize>)],
        sans_image: bool,
    ) -> Vec<(Genre, usize, Avancement)> {
        elements
            .iter()
            .enumerate()
            .map(|(e, element)| {
                let (mut pixels, mut avancement) = (0, None);
                for (cle, des_elements) in voulus {
                    if !des_elements.contains(&e) {
                        continue;
                    }
                    match self.fait(cle) {
                        None => avancement = Some(Avancement::Calcul),
                        Some(Err(erreur)) => {
                            avancement = Some(Avancement::Echec(erreur.clone()));
                            break;
                        }
                        Some(Ok(piece)) => {
                            let siens = piece.pixels.iter().zip(des_elements);
                            pixels += siens
                                .filter(|(_, a)| **a == e)
                                .map(|(n, _)| n)
                                .sum::<usize>();
                        }
                    }
                }
                let avancement = avancement.unwrap_or(if sans_image {
                    Avancement::Calcul
                } else {
                    Avancement::Pret(pixels)
                });
                (element.genre, element.rang, avancement)
            })
            .collect()
    }

    /// Les pièces prêtes, et celles d'avant pour les groupes qui se recalculent.
    fn a_montrer(
        &self,
        elements: &[Element],
        voulus: &[(Cle, Vec<usize>)],
        sans_image: bool,
    ) -> Vec<Montree> {
        let mut montrees: Vec<Montree> = Vec::new();
        let mut recalcules: Vec<(Genre, &[Direction])> = Vec::new();
        for (cle, des_elements) in voulus {
            let mut rangs = des_elements.clone();
            rangs.sort_unstable();
            rangs.dedup();
            let siens = rangs.into_iter().map(|e| &elements[e]);
            match self.fait(cle) {
                Some(Ok(piece)) if !piece.niveaux.is_empty() => montrees.push(Montree {
                    elements: siens.map(|e| (e.genre, e.points.clone())).collect(),
                    piece: Arc::clone(piece),
                }),
                Some(_) => {}
                None => recalcules.extend(siens.map(|e| (e.genre, e.points.as_slice()))),
            }
        }
        for avant in &self.montrees {
            let sert = sans_image
                || recalcules.iter().any(|(genre, points)| {
                    avant
                        .elements
                        .iter()
                        .any(|(g, p)| g == genre && p.iter().any(|point| points.contains(point)))
                });
            if sert && encore_voulue(avant, elements) {
                montrees.push(Montree {
                    elements: avant.elements.clone(),
                    piece: Arc::clone(&avant.piece),
                });
            }
        }
        montrees
    }
}

/// Les calculs voulus : un par groupe de trous proches, avec pour chacun de ses trous le rang (dans `elements`) de ce
/// qu'il ôte.
fn demandes(
    photo: &str,
    elements: &[Element],
    autour: &Autour,
    image: [usize; 2],
) -> Vec<(Cle, Vec<usize>)> {
    let trous: Vec<(usize, &Trou)> = elements
        .iter()
        .enumerate()
        .flat_map(|(e, element)| element.trous.iter().map(move |t| (e, t)))
        .collect();
    let tous: Vec<Trou> = trous.iter().map(|(_, t)| (*t).clone()).collect();
    groupes(&tous, image)
        .into_iter()
        .filter_map(|groupe| {
            let mut demande = Demande {
                image,
                trous: groupe.iter().map(|&r| tous[r].clone()).collect(),
                interdits: Vec::new(),
                vehicule: autour.vehicule,
            };
            let fenetre = demande.fenetre()?;
            let ailleurs = tous
                .iter()
                .enumerate()
                .filter(|(r, _)| !groupe.contains(r))
                .map(|(_, t)| t);
            demande.interdits = autour
                .interdits
                .iter()
                .chain(ailleurs)
                .filter(|t| voisin(t, fenetre))
                .cloned()
                .collect();
            let des_elements = groupe.iter().map(|&r| trous[r].0).collect();
            let cle = Cle {
                photo: photo.to_owned(),
                demande,
            };
            Some((cle, des_elements))
        })
        .collect()
}

#[cfg(test)]
mod tests;
