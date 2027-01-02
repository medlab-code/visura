// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Images qui n'ont pas pu se charger : elles ne se redemandent pas à chaque image de l'interface, mais une seule fois,
//! après un délai. Une panne passagère ne laisse ainsi pas de trou jusqu'à la fermeture de la photo.

use std::borrow::Borrow;
use std::collections::HashMap;
use std::hash::Hash;
use std::time::{Duration, Instant};

/// Temps entre un échec et le nouvel essai (valeur de départ, à ajuster à l'essai).
pub const DELAI_DU_NOUVEL_ESSAI: Duration = Duration::from_secs(10);
/// Nombre maximal de clés retenues pour borner la mémoire sur de longues séances.
const ECHECS_MAX: usize = 512;

#[derive(Clone, Copy, PartialEq)]
enum Etat {
    /// Échec à cet instant, à redemander après le délai.
    Echoue(Instant),
    Redemande,
    Abandonne,
}

pub struct Echecs<C>(HashMap<C, Etat>);

impl<C> Default for Echecs<C> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}

impl<C: Eq + Hash> Echecs<C> {
    /// Le chargement de `cle` a échoué ; au second échec, il est abandonné.
    pub fn noter(&mut self, cle: C, maintenant: Instant) {
        let etat = match self.0.get(&cle) {
            Some(Etat::Redemande | Etat::Abandonne) => Etat::Abandonne,
            _ => Etat::Echoue(maintenant),
        };
        if !self.0.contains_key(&cle) {
            self.faire_de_la_place();
        }
        self.0.insert(cle, etat);
    }

    /// Ne redemande jamais `cle` : sa réponse ne convient pas.
    pub fn abandonner(&mut self, cle: C) {
        if !self.0.contains_key(&cle) {
            self.faire_de_la_place();
        }
        self.0.insert(cle, Etat::Abandonne);
    }

    fn faire_de_la_place(&mut self) {
        if self.0.len() < ECHECS_MAX {
            return;
        }
        self.0.retain(|_, etat| !matches!(etat, Etat::Redemande));
        if self.0.len() >= ECHECS_MAX {
            self.0.clear();
        }
    }

    /// Laisse redemander ce dont le délai est passé.
    pub fn relacher(&mut self, maintenant: Instant) {
        for etat in self.0.values_mut() {
            if matches!(etat, Etat::Echoue(depuis) if maintenant.duration_since(*depuis) >= DELAI_DU_NOUVEL_ESSAI)
            {
                *etat = Etat::Redemande;
            }
        }
    }

    /// Vrai si `cle` ne doit pas être demandée en ce moment.
    pub fn ecarte<Q: ?Sized + Eq + Hash>(&self, cle: &Q) -> bool
    where
        C: Borrow<Q>,
    {
        matches!(self.0.get(cle), Some(Etat::Echoue(_) | Etat::Abandonne))
    }

    /// Temps qui reste avant le prochain nouvel essai.
    pub fn reste(&self, maintenant: Instant) -> Option<Duration> {
        let attentes = self.0.values().filter_map(|etat| match etat {
            Etat::Echoue(depuis) => {
                Some(DELAI_DU_NOUVEL_ESSAI.saturating_sub(maintenant.duration_since(*depuis)))
            }
            Etat::Redemande | Etat::Abandonne => None,
        });
        attentes.filter(|reste| !reste.is_zero()).min()
    }

    #[cfg(test)]
    pub fn vide(&self) -> bool {
        self.0.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_echec_se_redemande_une_seule_fois_apres_le_delai() {
        let debut = Instant::now();
        let plus_tard = debut + DELAI_DU_NOUVEL_ESSAI;
        let mut echecs = Echecs::default();
        echecs.noter("tuile", debut);
        echecs.relacher(debut + DELAI_DU_NOUVEL_ESSAI / 2);
        assert!(echecs.ecarte(&"tuile"));
        assert_eq!(echecs.reste(debut), Some(DELAI_DU_NOUVEL_ESSAI));
        echecs.relacher(plus_tard);
        assert!(!echecs.ecarte(&"tuile"));
        assert_eq!(echecs.reste(plus_tard), None);
        echecs.noter("tuile", plus_tard);
        echecs.relacher(plus_tard + DELAI_DU_NOUVEL_ESSAI);
        assert!(echecs.ecarte(&"tuile"), "abandonnée au second échec");
    }

    #[test]
    fn la_table_d_echecs_reste_bornee() {
        let debut = Instant::now();
        let mut echecs = Echecs::default();
        for i in 0..(ECHECS_MAX + 10) {
            echecs.noter(i, debut);
        }
        assert!(echecs.0.len() <= ECHECS_MAX);
    }
}
