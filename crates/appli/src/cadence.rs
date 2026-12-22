// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Limite facultative à 30 images par seconde, pour les ordinateurs modestes : egui redessine la fenêtre à chaque
//! mouvement de souris, aussi vite que l'écran le permet.

use std::time::{Duration, Instant};

/// Écart entre deux débuts d'image : un peu moins de 1/30 s, pour ne pas manquer le rafraîchissement d'un écran à
/// 60 Hz et tomber à 20 images par seconde.
const INTERVALLE: Duration = Duration::from_millis(32);

#[derive(Default)]
pub struct Cadence {
    /// Limite choisie dans l'onglet « Application ».
    pub limitee: bool,
    /// Début de la dernière image.
    derniere: Option<Instant>,
}

impl Cadence {
    pub fn new(limitee: bool) -> Self {
        Self {
            limitee,
            derniere: None,
        }
    }

    /// À appeler au début de chaque image : patiente si la précédente est trop récente. Au repos, sans image à
    /// dessiner, rien n'attend ; les gestes faits pendant l'attente sont pris à l'image suivante.
    pub fn patienter(&mut self) {
        let attente = self.attente(Instant::now());
        if !attente.is_zero() {
            std::thread::sleep(attente);
        }
        self.derniere = Some(Instant::now());
    }

    fn attente(&self, maintenant: Instant) -> Duration {
        match self.derniere {
            Some(derniere) if self.limitee => {
                INTERVALLE.saturating_sub(maintenant.saturating_duration_since(derniere))
            }
            _ => Duration::ZERO,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cadence(limitee: bool, derniere: Instant) -> Cadence {
        Cadence {
            limitee,
            derniere: Some(derniere),
        }
    }

    #[test]
    fn une_image_trop_proche_attend_le_reste_de_l_intervalle() {
        let debut = Instant::now();
        let dix = Duration::from_millis(10);
        assert_eq!(cadence(true, debut).attente(debut + dix), INTERVALLE - dix);
    }

    #[test]
    fn rien_n_attend_apres_un_repos_ni_a_la_premiere_image_ni_sans_limite() {
        let debut = Instant::now();
        assert!(cadence(true, debut).attente(debut + INTERVALLE).is_zero());
        assert!(Cadence::new(true).attente(debut).is_zero());
        assert!(cadence(false, debut).attente(debut).is_zero());
    }
}
