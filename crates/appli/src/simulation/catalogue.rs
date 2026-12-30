// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Le choix d'un panneau au catalogue : ce qu'on veut en faire, ce que la fenêtre montre et ce qu'un clic change. La
//! fenêtre est dans [`fenetre`], ses cartes dans [`grille`]. Rien ici n'est enregistré ni annulé : seul le choix l'est.

mod fenetre;
mod grille;

use coeur::simulation::catalogue::{classer, nom_court, proposer};
use coeur::simulation::modeles::{Famille, Format, Modele, Usage};
use coeur::simulation::objets::{Dessin, Objet, Panneau};

pub use fenetre::fenetre;

use crate::simulation::etape::Etape;
use crate::simulation::panneau_signaux::{
    dessins_de, est_cylindre, nom_du_dessin, poser_les_dessins,
};
use crate::simulation::{Simulation, import, panneau_texte};

const BALISE_SOUS_UN_PANNEAU: &str = "Une balise cylindrique est posée au sol, seule";
const TITRE_DES_TEXTES: &str = "Direction et lieux : vous écrivez le texte";

/// Ce qu'on fait du panneau choisi.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Geste {
    /// Poser un nouveau panneau au bord de la route.
    Ajouter,
    /// Changer le dessin à cette place du panneau en page.
    Remplacer(usize),
    /// Ajouter un dessin sous ceux du panneau en page.
    Dessous,
}

/// Ce que montre la colonne de gauche.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Rubrique {
    #[default]
    Proposes,
    Famille(Famille),
    Direction,
    Agglomeration,
    Rares,
    MesDessins,
}

impl Rubrique {
    pub fn nom(self) -> &'static str {
        match self {
            Self::Proposes => "Proposés",
            Self::Famille(famille) => famille.nom(),
            Self::Direction => "Direction et lieux",
            Self::Agglomeration => "Agglomération",
            Self::Rares => "Autoroute et rares",
            Self::MesDessins => "Mes dessins",
        }
    }
}

/// Ce qu'une carte donne à poser.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choix {
    Modele(Modele),
    /// Un panneau à texte, à son rang dans [`panneau_texte::modeles_a_texte`].
    Texte(usize),
    /// Un dessin importé ou déjà composé.
    Dessin(Dessin),
}

struct Carte {
    choix: Choix,
    code: String,
    nom: String,
    /// Le nom entier, au survol.
    entier: String,
    /// Pourquoi on ne peut pas la prendre.
    raison: Option<&'static str>,
}

struct Section {
    titre: Option<&'static str>,
    cartes: Vec<Carte>,
}

/// La fenêtre ouverte, et ce dont elle est partie : si cela change, elle se ferme.
pub struct Catalogue {
    pub geste: Geste,
    photo: String,
    etape: Etape,
    /// Rang et dessins du panneau qu'on change.
    objet: Option<(usize, [Option<Dessin>; 3])>,
    pub rubrique: Rubrique,
    pub recherche: String,
    /// Le champ de recherche doit prendre la main.
    focaliser: bool,
}

impl Catalogue {
    /// Le dessin qu'on remplace.
    fn actuel(&self) -> Option<Dessin> {
        let (Geste::Remplacer(place), Some((_, dessins))) = (self.geste, self.objet) else {
            return None;
        };
        dessins.into_iter().flatten().nth(place)
    }

    /// On complète un panneau, ou on change un panonceau.
    fn veut_un_panonceau(&self) -> bool {
        let panonceau =
            |dessin| matches!(dessin, Dessin::Modele(m) if m.fiche().format == Format::Panonceau);
        self.geste == Geste::Dessous || self.actuel().is_some_and(panonceau)
    }

    /// Le dessin choisi ira sous un autre.
    fn sous_un_autre(&self) -> bool {
        matches!(self.geste, Geste::Dessous | Geste::Remplacer(1..))
    }
}

impl Simulation {
    pub fn catalogue_ouvert(&self) -> bool {
        self.catalogue.is_some()
    }

    /// Ouvre le catalogue ; rien s'il n'y a pas où poser, ou pas de panneau à changer.
    pub fn ouvrir_le_catalogue(&mut self, geste: Geste) {
        let Some(photo) = self.photo_affichee() else {
            return;
        };
        let objet = if geste == Geste::Ajouter {
            // Sans bord de route, le panneau se posera au carrefour
            if self.calcul().is_none() {
                return;
            }
            None
        } else {
            let Some((rang, panneau)) = self
                .objet_en_page()
                .and_then(|rang| self.panneau_de(rang).map(|p| (rang, p)))
            else {
                return;
            };
            Some((rang, panneau.dessins))
        };
        self.catalogue = Some(Catalogue {
            geste,
            photo,
            etape: self.etape(),
            objet,
            rubrique: Rubrique::default(),
            recherche: String::new(),
            focaliser: true,
        });
    }

    fn panneau_de(&self, rang: usize) -> Option<Panneau> {
        match self.objets().get(rang)?.objet {
            Objet::Panneau(panneau) => Some(panneau),
            _ => None,
        }
    }

    /// Ferme la fenêtre dont le point de départ n'est plus là : outil, photo, étape ou panneau.
    fn fermer_le_catalogue_perime(&mut self) {
        let Some(catalogue) = &self.catalogue else {
            return;
        };
        let la = self.active()
            && self.photo_affichee().as_ref() == Some(&catalogue.photo)
            && self.etape() == catalogue.etape
            && catalogue.objet.is_none_or(|(rang, dessins)| {
                self.panneau_de(rang)
                    .is_some_and(|panneau| panneau.dessins == dessins)
            });
        if !la {
            self.catalogue = None;
        }
    }

    /// Fait ce pour quoi la fenêtre était ouverte, en un seul geste à annuler, et la ferme.
    pub fn choisir_au_catalogue(&mut self, choix: Choix) {
        self.fermer_le_catalogue_perime();
        let Some(catalogue) = self.catalogue.take() else {
            return;
        };
        let texte = |rang: usize| panneau_texte::modeles_a_texte().into_iter().nth(rang);
        let Some((objet, _)) = catalogue.objet else {
            match choix {
                Choix::Modele(modele) => self.poser_un_panneau(Dessin::Modele(modele)),
                Choix::Dessin(dessin) => self.poser_un_panneau(dessin),
                Choix::Texte(rang) => {
                    if let Some((.., saisie)) = texte(rang) {
                        self.ajouter_un_panneau_a_texte(&saisie);
                    }
                }
            }
            return;
        };
        let dessin = match choix {
            Choix::Modele(modele) => Dessin::Modele(modele),
            Choix::Dessin(dessin) => dessin,
            Choix::Texte(rang) => {
                let Some((.., saisie)) = texte(rang) else {
                    return;
                };
                match import::composer(&saisie) {
                    Ok(dessin) => Dessin::Importe(self.rang_du_dessin(dessin)),
                    Err(erreur) => {
                        self.import.message = Some(erreur);
                        return;
                    }
                }
            }
        };
        let Some(mut panneau) = self.panneau_de(objet) else {
            return;
        };
        let avant = panneau;
        let mut dessins = dessins_de(&panneau);
        match catalogue.geste {
            Geste::Remplacer(place) if place < dessins.len() => dessins[place] = dessin,
            Geste::Dessous => dessins.push(dessin),
            _ => return,
        }
        poser_les_dessins(&mut panneau, dessins);
        if panneau != avant {
            self.changer(objet, Objet::Panneau(panneau));
        }
    }

    fn poser_un_panneau(&mut self, dessin: Dessin) {
        self.ajouter(Objet::Panneau(Panneau {
            dessins: [Some(dessin), None, None],
            ..Panneau::default()
        }));
    }

    /// Les dessins importés, et les panneaux à texte qu'un panneau du projet porte : chaque changement d'une saisie
    /// donne un dessin, les autres ne servent plus.
    fn mes_dessins(&self) -> Vec<Dessin> {
        let portes: Vec<Dessin> = self
            .objets()
            .iter()
            .filter_map(|pose| match pose.objet {
                Objet::Panneau(panneau) => Some(panneau.dessins),
                _ => None,
            })
            .flatten()
            .flatten()
            .collect();
        (0..self.importes().len() as u32)
            .map(Dessin::Importe)
            .filter(|&d| !panneau_texte::est_a_texte(self, d) || portes.contains(&d))
            .collect()
    }

    /// Les rubriques qui ont de quoi montrer, dans l'ordre.
    fn rubriques(&self) -> Vec<Rubrique> {
        let mut rubriques = vec![Rubrique::Proposes];
        rubriques.extend(
            Famille::TOUTES
                .into_iter()
                .filter(|&f| du_catalogue(f, Usage::Courant).next().is_some())
                .map(Rubrique::Famille),
        );
        rubriques.extend([
            Rubrique::Direction,
            Rubrique::Agglomeration,
            Rubrique::Rares,
        ]);
        if !self.mes_dessins().is_empty() {
            rubriques.push(Rubrique::MesDessins);
        }
        rubriques
    }

    /// Ce que la grille montre : la rubrique, ou les réponses à la recherche.
    fn sections(&self) -> Vec<Section> {
        let Some(catalogue) = &self.catalogue else {
            return Vec::new();
        };
        let sous = catalogue.sous_un_autre();
        let modeles = |titre, liste: Vec<Modele>| Section {
            titre,
            cartes: liste.into_iter().map(|m| carte(m, sous)).collect(),
        };
        let textes = |titre| Section {
            titre,
            cartes: (0..panneau_texte::modeles_a_texte().len())
                .filter_map(carte_a_texte)
                .collect(),
        };
        if !catalogue.recherche.trim().is_empty() {
            return vec![Section {
                titre: None,
                cartes: reponses(&catalogue.recherche, sous),
            }];
        }
        match catalogue.rubrique {
            Rubrique::Proposes => proposer(self.objets(), catalogue.veut_un_panonceau())
                .into_iter()
                .map(|p| modeles(Some(p.titre), p.modeles))
                .chain([textes(Some(TITRE_DES_TEXTES))])
                .collect(),
            Rubrique::Famille(famille) => vec![modeles(
                None,
                du_catalogue(famille, Usage::Courant).collect(),
            )],
            Rubrique::Direction => vec![textes(None)],
            Rubrique::Agglomeration | Rubrique::Rares => {
                let usage = if catalogue.rubrique == Rubrique::Rares {
                    Usage::Rare
                } else {
                    Usage::Agglomeration
                };
                Famille::TOUTES
                    .into_iter()
                    .map(|f| modeles(Some(f.nom()), du_catalogue(f, usage).collect()))
                    .filter(|section| !section.cartes.is_empty())
                    .collect()
            }
            Rubrique::MesDessins => vec![Section {
                titre: None,
                cartes: self
                    .mes_dessins()
                    .into_iter()
                    .filter_map(|d| self.carte_de_dessin(d))
                    .collect(),
            }],
        }
    }

    fn carte_de_dessin(&self, dessin: Dessin) -> Option<Carte> {
        let Dessin::Importe(rang) = dessin else {
            return None;
        };
        let importe = self.importes().get(rang as usize)?;
        let (code, nom) = match &importe.compose {
            Some(saisie) => (saisie.code().to_owned(), saisie.nom_court().to_owned()),
            None => (importe.nom.clone(), "Dessin importé".to_owned()),
        };
        Some(Carte {
            choix: Choix::Dessin(dessin),
            code,
            nom,
            entier: importe.nom.clone(),
            raison: None,
        })
    }

    /// « Choisir un panneau », « Remplacer le C113 » ou « Ajouter dessous ».
    fn titre_du_catalogue(&self) -> String {
        let Some(catalogue) = &self.catalogue else {
            return String::new();
        };
        match (catalogue.geste, catalogue.actuel()) {
            (Geste::Dessous, _) => "Ajouter dessous".to_owned(),
            (Geste::Remplacer(_), Some(dessin)) => {
                let compose = match dessin {
                    Dessin::Importe(rang) => self
                        .importes()
                        .get(rang as usize)
                        .map(|d| d.compose.as_ref().map(|c| c.code())),
                    Dessin::Modele(_) => None,
                };
                match compose {
                    // Un fichier importé n'a pas de code : son nom, entre guillemets
                    Some(None) => format!("Remplacer « {} »", nom_du_dessin(self, dessin)),
                    Some(Some(code)) => format!("Remplacer le {code}"),
                    None => format!("Remplacer le {}", nom_du_dessin(self, dessin)),
                }
            }
            _ => "Choisir un panneau".to_owned(),
        }
    }
}

/// Les modèles d'une famille pour un usage.
fn du_catalogue(famille: Famille, usage: Usage) -> impl Iterator<Item = Modele> {
    Modele::tous().filter(move |m| m.fiche().famille == famille && m.usage() == usage)
}

fn carte(modele: Modele, sous_un_autre: bool) -> Carte {
    let fiche = modele.fiche();
    Carte {
        choix: Choix::Modele(modele),
        code: fiche.code.to_owned(),
        nom: nom_court(modele).into_owned(),
        entier: format!("{} — {}", fiche.code, fiche.nom),
        raison: (sous_un_autre && est_cylindre(Dessin::Modele(modele)))
            .then_some(BALISE_SOUS_UN_PANNEAU),
    }
}

fn carte_a_texte(rang: usize) -> Option<Carte> {
    let (code, nom, _) = panneau_texte::modeles_a_texte().into_iter().nth(rang)?;
    Some(Carte {
        choix: Choix::Texte(rang),
        code: code.to_owned(),
        nom: nom.to_owned(),
        entier: format!("{code} — {nom}"),
        raison: None,
    })
}

/// Modèles et panneaux à texte qui répondent à la recherche, les plus proches d'abord.
fn reponses(recherche: &str, sous_un_autre: bool) -> Vec<Carte> {
    let textes = panneau_texte::modeles_a_texte();
    let modeles = Modele::tous().map(|m| {
        let fiche = m.fiche();
        (fiche.code, fiche.nom, m.usage(), Choix::Modele(m))
    });
    let a_texte = textes
        .iter()
        .enumerate()
        .map(|(rang, &(code, nom, _))| (code, nom, Usage::Courant, Choix::Texte(rang)));
    classer(recherche, modeles.chain(a_texte))
        .into_iter()
        .filter_map(|choix| match choix {
            Choix::Modele(modele) => Some(carte(modele, sous_un_autre)),
            Choix::Texte(rang) => carte_a_texte(rang),
            Choix::Dessin(_) => None,
        })
        .collect()
}

#[cfg(test)]
mod tests;
