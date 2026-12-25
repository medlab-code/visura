// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Dernières images HD téléchargées, gardées en mémoire telles que reçues (JPEG) : d'une photo à la suivante, la plupart des
//! tuiles resservent, d'abord pour la photo affichée, puis pour elle comme voisine du véhicule masqué, ou l'inverse. Rien n'est
//! écrit sur disque.

use std::collections::HashMap;
use std::sync::Arc;

/// Octets gardés au plus : environ 800 tuiles, soit une trentaine de photos. Valeur de départ, à ajuster à l'essai.
const OCTETS_MAX: usize = 48 * 1024 * 1024;

struct Gardee {
    octets: Arc<Vec<u8>>,
    /// Rang de la dernière lecture : la plus ancienne part la première.
    lue: u64,
}

pub struct MemoireImages {
    images: HashMap<String, Gardee>,
    octets: usize,
    octets_max: usize,
    lectures: u64,
}

impl Default for MemoireImages {
    fn default() -> Self {
        Self::de_taille(OCTETS_MAX)
    }
}

impl MemoireImages {
    fn de_taille(octets_max: usize) -> Self {
        Self {
            images: HashMap::new(),
            octets: 0,
            octets_max,
            lectures: 0,
        }
    }

    /// L'image de l'adresse `url` est gardée ; ne compte pas comme une lecture.
    pub fn contient(&self, url: &str) -> bool {
        self.images.contains_key(url)
    }

    /// Image de l'adresse `url`, si elle est gardée.
    pub fn lire(&mut self, url: &str) -> Option<Arc<Vec<u8>>> {
        self.lectures += 1;
        let gardee = self.images.get_mut(url)?;
        gardee.lue = self.lectures;
        Some(Arc::clone(&gardee.octets))
    }

    /// Garde l'image de l'adresse `url`, à la place des moins récemment lues s'il le faut ; trop grande, elle ne l'est pas.
    pub fn garder(&mut self, url: String, octets: Arc<Vec<u8>>) {
        if octets.len() > self.octets_max {
            return;
        }
        self.lectures += 1;
        self.octets += octets.len();
        let gardee = Gardee {
            octets,
            lue: self.lectures,
        };
        if let Some(remplacee) = self.images.insert(url, gardee) {
            self.octets -= remplacee.octets.len();
        }
        while self.octets > self.octets_max {
            self.oublier_la_plus_ancienne();
        }
    }

    fn oublier_la_plus_ancienne(&mut self) {
        let ancienne = self
            .images
            .iter()
            .min_by_key(|(_, gardee)| gardee.lue)
            .map(|(url, _)| url.clone());
        if let Some(gardee) = ancienne.and_then(|url| self.images.remove(&url)) {
            self.octets -= gardee.octets.len();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(octets: usize) -> Arc<Vec<u8>> {
        Arc::new(vec![0; octets])
    }

    #[test]
    fn la_moins_recemment_lue_part_la_premiere() {
        let mut memoire = MemoireImages::de_taille(100);
        memoire.garder("a".to_owned(), image(40));
        memoire.garder("b".to_owned(), image(40));
        assert!(memoire.lire("a").is_some());
        memoire.garder("c".to_owned(), image(40));
        assert!(memoire.lire("b").is_none(), "la plus ancienne");
        assert!(memoire.lire("a").is_some() && memoire.lire("c").is_some());
        assert_eq!(memoire.octets, 80);
    }

    #[test]
    fn une_image_regardee_ne_compte_qu_une_fois_et_une_trop_grande_n_est_pas_gardee() {
        let mut memoire = MemoireImages::de_taille(100);
        memoire.garder("a".to_owned(), image(40));
        memoire.garder("a".to_owned(), image(60));
        assert_eq!(memoire.octets, 60);
        memoire.garder("b".to_owned(), image(101));
        assert!(memoire.lire("b").is_none() && memoire.lire("a").is_some());
    }
}
