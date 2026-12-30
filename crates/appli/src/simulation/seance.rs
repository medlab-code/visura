// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! La simulation gardée d'une séance à l'autre, à côté des mesures. Un fichier illisible est mis de côté, jamais écrasé.

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;

use crate::mesures::seance::{garder, mettre_de_cote};
use crate::simulation::Simulation;
use crate::simulation::format::{SimulationGardee, verifier};
use crate::simulation::vues::CadrageDeVue;

/// Ce qui suffit à savoir que rien n'a changé : la révision de l'état saisi et les cadrages.
type Repere = (u64, BTreeMap<String, CadrageDeVue>);

/// Où est gardée la simulation, et ce que contient le fichier. Sans chemin, rien n'est écrit.
#[derive(Default)]
pub(super) struct Seance {
    chemin: Option<PathBuf>,
    ecrit: Option<String>,
    /// L'état au dernier enregistrement réussi.
    vu: Option<Repere>,
    /// Le dernier enregistrement a échoué, et l'avertissement affiché le dit.
    echec: bool,
    avertissement: Option<String>,
}

impl Simulation {
    pub fn avertissement_de_seance(&self) -> Option<&str> {
        self.seance.avertissement.as_deref()
    }

    fn repere_de_seance(&self) -> Repere {
        let cadrages = self
            .photos
            .iter()
            .filter_map(|(photo, etat)| Some((photo.clone(), etat.cadrage?)))
            .collect();
        (self.annulation.revision(), cadrages)
    }

    /// Reprend la simulation gardée dans `chemin` ; `None` : rien n'est repris ni gardé.
    pub fn reprendre_la_seance(&mut self, chemin: Option<PathBuf>) {
        let Some(chemin) = chemin else {
            return;
        };
        let lu = match fs::read_to_string(&chemin) {
            Ok(texte) => SimulationGardee::lire(&texte).map(|gardee| (gardee, texte)),
            Err(erreur) if erreur.kind() == ErrorKind::NotFound => {
                self.seance.chemin = Some(chemin);
                return;
            }
            Err(erreur) => Err(erreur.to_string()),
        };
        match lu {
            Ok((gardee, texte)) => {
                self.integrer(gardee);
                self.partir_de_l_etat_present();
                self.seance.vu = Some(self.repere_de_seance());
                self.seance.chemin = Some(chemin);
                self.seance.ecrit = Some(texte);
            }
            Err(raison) => {
                let suite = match mettre_de_cote(&chemin, "simulation-non-reprise") {
                    Ok(garde) => {
                        self.seance.chemin = Some(chemin);
                        format!("Son fichier est gardé : {}", garde.display())
                    }
                    Err(_) => format!(
                        "Son fichier est laissé en place, et la simulation de cette séance ne sera pas gardée : {}",
                        chemin.display()
                    ),
                };
                self.seance.avertissement = Some(format!(
                    "La simulation de la séance précédente n'a pas pu être reprise ({raison}). {suite}"
                ));
            }
        }
    }

    /// Écrit la simulation si elle a changé depuis la dernière fois ; sans rien à garder, retire le fichier.
    pub fn enregistrer_la_seance(&mut self) {
        let Some(chemin) = self.seance.chemin.clone() else {
            return;
        };
        let repere = self.repere_de_seance();
        if !self.seance.echec && self.seance.vu.as_ref() == Some(&repere) {
            return;
        }
        let resultat = self.a_garder().and_then(|texte| {
            if texte != self.seance.ecrit {
                if let Some(texte) = &texte {
                    verifier(texte)?;
                }
                garder(&chemin, texte.as_deref())?;
                self.seance.ecrit = texte;
            }
            Ok(())
        });
        match resultat {
            Ok(()) => {
                self.seance.vu = Some(repere);
                if std::mem::take(&mut self.seance.echec) {
                    self.seance.avertissement = None;
                }
            }
            Err(raison) => {
                self.seance.echec = true;
                self.seance.avertissement = Some(format!(
                    "La simulation n'a pas pu être enregistrée : {raison}"
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests;
