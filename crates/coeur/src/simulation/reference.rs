// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Ligne de référence : quelques points du bord de chaussée, cliqués dans n'importe quel ordre, reliés par une courbe
//! lisse. Les objets se placent à une abscisse et à un décalage de cette courbe.

use crate::repere::PointLocal;
use crate::simulation::courbe::Courbe;

fn distance(a: PointLocal, b: PointLocal) -> f64 {
    (a.est - b.est).hypot(a.nord - b.nord)
}

/// Rang où insérer `nouveau` dans la suite `points` pour allonger le moins la polyligne ouverte, bouts compris :
/// `points.insert(rang, nouveau)`.
pub fn rang_d_insertion(points: &[PointLocal], nouveau: PointLocal) -> usize {
    let n = points.len();
    let allongement = |rang: usize| {
        let avant = rang.checked_sub(1).map(|i| points[i]);
        let apres = points.get(rang).copied();
        let joint = |p: Option<PointLocal>| p.map_or(0.0, |p| distance(p, nouveau));
        let coupe = avant.zip(apres).map_or(0.0, |(a, b)| distance(a, b));
        joint(avant) + joint(apres) - coupe
    };
    (0..=n)
        .min_by(|&a, &b| allongement(a).total_cmp(&allongement(b)))
        .unwrap_or(n)
}

/// Ligne de référence, orientée dans le sens du cap de la photo : un décalage positif est à droite du véhicule.
#[derive(Clone, Debug, PartialEq)]
pub struct Reference {
    courbe: Courbe,
}

impl Reference {
    /// `points` : dans l'ordre de la ligne ([`rang_d_insertion`]) ; `cap` : celui de la photo (degrés). `None` s'il
    /// n'y a pas deux points distincts.
    pub fn nouvelle(points: &[PointLocal], cap: f64) -> Option<Self> {
        let (premier, dernier) = (points.first()?, points.last()?);
        let (sin, cos) = cap.to_radians().sin_cos();
        let mut ordonnes = points.to_vec();
        if (dernier.est - premier.est) * sin + (dernier.nord - premier.nord) * cos < 0.0 {
            ordonnes.reverse();
        }
        Some(Self {
            courbe: Courbe::par(&ordonnes)?,
        })
    }

    pub fn courbe(&self) -> &Courbe {
        &self.courbe
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::essais::{point, sur_la_route};

    #[test]
    fn les_clics_dans_le_desordre_sont_ranges() {
        let route: Vec<_> = (0..6)
            .map(|k| sur_la_route(Some(80.0), f64::from(k) * 12.0))
            .collect();
        let mut points: Vec<PointLocal> = Vec::new();
        for i in [2, 5, 0, 3, 1, 4] {
            points.insert(rang_d_insertion(&points, route[i]), route[i]);
        }
        if points[0] != route[0] {
            points.reverse();
        }
        assert_eq!(points, route);
    }

    #[test]
    fn la_reference_suit_le_cap() {
        let points = [point(3.0, 40.0), point(3.0, 20.0), point(3.0, 5.0)];
        for (cap, depart) in [(10.0, 5.0), (190.0, 40.0)] {
            let reference = Reference::nouvelle(&points, cap).expect("référence");
            assert!((reference.courbe().point(0.0, 0.0).nord - depart).abs() < 1e-9);
        }
        // Vers le nord, à droite est à l'est
        let reference = Reference::nouvelle(&points, 0.0).expect("référence");
        assert!(reference.courbe().point(10.0, 1.0).est > 3.9);
        assert!(Reference::nouvelle(&points[..1], 0.0).is_none());
    }
}
