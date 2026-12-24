// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Gestes annulables sur les objets de la couche SIG : seul l'objet touché est gardé, pas la couche entière.

use coeur::sig::{CoucheSig, ObjetSig};

/// Changement d'un objet, avec les colonnes de la couche une fois ce changement fait.
pub struct GesteSig {
    changement: Changement,
    colonnes: Vec<String>,
}

enum Changement {
    Remplacer(usize, Box<ObjetSig>),
    Inserer(usize, Box<ObjetSig>),
    Retirer(usize),
}

impl GesteSig {
    fn nouveau(couche: &CoucheSig, changement: Changement) -> Self {
        Self {
            changement,
            colonnes: couche.colonnes.clone(),
        }
    }

    /// De quoi rendre l'objet `index` tel qu'il est maintenant ; `None` s'il n'existe pas.
    pub fn rendre(couche: &CoucheSig, index: usize) -> Option<Self> {
        let objet = Box::new(couche.objets.get(index)?.clone());
        Some(Self::nouveau(couche, Changement::Remplacer(index, objet)))
    }

    /// De quoi remettre l'objet `index`, sur le point d'être supprimé.
    pub fn remettre(couche: &CoucheSig, index: usize) -> Option<Self> {
        let objet = Box::new(couche.objets.get(index)?.clone());
        Some(Self::nouveau(couche, Changement::Inserer(index, objet)))
    }

    /// De quoi retirer l'objet sur le point d'être ajouté à la fin de la couche.
    pub fn retirer_le_prochain(couche: &CoucheSig) -> Self {
        Self::nouveau(couche, Changement::Retirer(couche.objets.len()))
    }

    /// Fait le changement ; rend le geste inverse et l'objet à sélectionner.
    pub fn appliquer(self, couche: &mut CoucheSig) -> (Self, Option<usize>) {
        let colonnes = std::mem::replace(&mut couche.colonnes, self.colonnes);
        let (changement, selection) = match self.changement {
            Changement::Remplacer(index, mut objet) => {
                std::mem::swap(&mut couche.objets[index], &mut *objet);
                (Changement::Remplacer(index, objet), Some(index))
            }
            Changement::Inserer(index, objet) => {
                couche.objets.insert(index, *objet);
                (Changement::Retirer(index), Some(index))
            }
            Changement::Retirer(index) => {
                let objet = Box::new(couche.objets.remove(index));
                (Changement::Inserer(index, objet), None)
            }
        };
        let inverse = Self {
            changement,
            colonnes,
        };
        (inverse, selection)
    }
}
