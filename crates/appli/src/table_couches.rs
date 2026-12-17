// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Table des tuiles HD présentes dans le tableau de textures de la carte graphique : quelle couche porte quelle
//! tuile, et quelle couche céder quand il n'y en a plus de libre.

/// Entrées de la table envoyée au shader (limite des uniformes de la voie GL : 16 Ko).
pub const ENTREES_MAX: usize = 128;

pub struct TableCouches {
    colonnes: u32,
    /// Couche de chaque tuile (ligne × colonnes + colonne), si elle en a une.
    couche_de: Vec<Option<usize>>,
    /// Tuile portée par chaque couche, et dernière image où elle était visible.
    occupants: Vec<Option<(usize, u64)>>,
    image: u64,
}

impl TableCouches {
    /// Table pour une grille de `colonnes` × `lignes` tuiles (au plus [`ENTREES_MAX`]) et `couches` couches.
    pub fn new(colonnes: u32, lignes: u32, couches: usize) -> Self {
        Self {
            colonnes,
            couche_de: vec![None; (colonnes * lignes) as usize],
            occupants: vec![None; couches],
            image: 0,
        }
    }

    pub fn capacite(&self) -> usize {
        self.occupants.len()
    }

    fn indice(&self, (colonne, ligne): (u32, u32)) -> usize {
        (ligne * self.colonnes + colonne) as usize
    }

    pub fn contient(&self, tuile: (u32, u32)) -> bool {
        self.couche_de[self.indice(tuile)].is_some()
    }

    /// Note les tuiles visibles à cette image : la couche cédée est la moins récemment visible.
    pub fn marquer_visibles(&mut self, visibles: &[(u32, u32)]) {
        self.image += 1;
        for &tuile in visibles {
            if let Some(couche) = self.couche_de[self.indice(tuile)]
                && let Some((_, vue)) = self.occupants[couche].as_mut()
            {
                *vue = self.image;
            }
        }
    }

    /// Couche qui portera `tuile` : celle qu'elle a déjà, une couche libre, ou la moins récemment visible (sa tuile
    /// est alors retirée de la table).
    pub fn attribuer(&mut self, tuile: (u32, u32)) -> usize {
        let indice = self.indice(tuile);
        if let Some(couche) = self.couche_de[indice] {
            return couche;
        }
        let couche = self
            .occupants
            .iter()
            .position(Option::is_none)
            .or_else(|| {
                (0..self.occupants.len())
                    .min_by_key(|&c| self.occupants[c].map_or(0, |(_, vue)| vue))
            })
            .expect("au moins une couche");
        if let Some((ancienne, _)) = self.occupants[couche] {
            self.couche_de[ancienne] = None;
        }
        self.occupants[couche] = Some((indice, self.image));
        self.couche_de[indice] = Some(couche);
        couche
    }

    /// Table pour le shader : couche de chaque tuile, -1 si absente (et au-delà de la grille).
    pub fn uniforme(&self) -> [i32; ENTREES_MAX] {
        let mut table = [-1; ENTREES_MAX];
        for (entree, couche) in table.iter_mut().zip(&self.couche_de) {
            *entree = couche.map_or(-1, |c| c as i32);
        }
        table
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn une_tuile_garde_sa_couche() {
        let mut table = TableCouches::new(4, 2, 3);
        let a = table.attribuer((1, 0));
        assert_eq!(table.attribuer((1, 0)), a);
        assert!(table.contient((1, 0)) && !table.contient((2, 0)));
        assert_eq!(table.uniforme()[1], a as i32);
        assert_eq!(table.uniforme()[0], -1);
    }

    #[test]
    fn les_couches_libres_servent_d_abord() {
        let mut table = TableCouches::new(4, 2, 3);
        let couches = [(0, 0), (1, 0), (2, 0)].map(|t| table.attribuer(t));
        assert_eq!(couches, [0, 1, 2]);
    }

    #[test]
    fn la_couche_la_moins_recemment_visible_est_cedee() {
        let mut table = TableCouches::new(4, 2, 2);
        table.marquer_visibles(&[]);
        let a = table.attribuer((0, 0));
        let b = table.attribuer((1, 0));
        // Image suivante : seule (1, 0) est visible, (0, 0) est donc la plus ancienne.
        table.marquer_visibles(&[(1, 0)]);
        let c = table.attribuer((2, 1));
        assert_eq!(c, a);
        assert!(!table.contient((0, 0)) && table.contient((1, 0)) && table.contient((2, 1)));
        assert_eq!(table.uniforme()[4 + 2], c as i32);
        assert_eq!(table.uniforme()[1], b as i32);
        // Puis (1, 0) devient la plus ancienne.
        table.marquer_visibles(&[(2, 1)]);
        assert_eq!(table.attribuer((3, 1)), b);
        assert!(!table.contient((1, 0)));
    }

    #[test]
    fn la_table_du_shader_a_la_taille_de_l_uniforme() {
        let table = TableCouches::new(16, 8, 48);
        assert_eq!(table.uniforme().len(), 16 * 8);
        assert_eq!(table.capacite(), 48);
    }
}
