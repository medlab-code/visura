// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Gestes annulables sur les objets de la couche SIG : seul l'objet touché est gardé, pas la couche entière.

use coeur::sig::{CoucheSig, ObjetSig, Valeur};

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

    /// Copie gardée de l'objet `id`, si ce geste porte sur lui.
    pub fn copie_de(&mut self, id: usize) -> Option<&mut ObjetSig> {
        match &mut self.changement {
            Changement::Remplacer(_, objet) | Changement::Inserer(_, objet) => {
                Some(&mut **objet).filter(|objet| objet.id == id)
            }
            Changement::Retirer(_) => None,
        }
    }

    /// Reporte ici le champ `nom`, ajouté à la `couche` depuis ce geste : le défaire ne retire pas le champ.
    pub fn ajouter_un_champ(&mut self, nom: &str, couche: &CoucheSig) {
        if !self.colonnes.iter().any(|colonne| colonne == nom) {
            self.colonnes.push(nom.to_owned());
        }
        let (Changement::Remplacer(_, copie) | Changement::Inserer(_, copie)) =
            &mut self.changement
        else {
            return;
        };
        let present = couche.objets.iter().find(|objet| objet.id == copie.id);
        let valeur = present.and_then(|objet| objet.attributs.get(nom)).cloned();
        copie
            .attributs
            .entry(nom.to_owned())
            .or_insert(valeur.unwrap_or(Valeur::Nulle));
    }

    /// Fait le changement ; rend le geste inverse et l'objet à sélectionner. Une colonne ajoutée depuis reste si un objet y a
    /// une valeur.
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
        for colonne in &colonnes {
            let remplie = |objet: &ObjetSig| {
                let valeur = objet.attributs.get(colonne);
                valeur.is_some_and(|valeur| !valeur.est_vide())
            };
            if !couche.colonnes.contains(colonne) && couche.objets.iter().any(remplie) {
                couche.colonnes.push(colonne.clone());
            }
        }
        let inverse = Self {
            changement,
            colonnes,
        };
        (inverse, selection)
    }
}
