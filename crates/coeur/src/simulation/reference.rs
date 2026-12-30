// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Ligne de référence : quelques points du bord de chaussée, cliqués dans n'importe quel ordre, reliés par une courbe
//! lisse. Les objets se placent à une abscisse et à un décalage de cette courbe.

use geo::geodesie::LonLat;

use crate::hauteur::Direction;
use crate::repere::{PointLocal, vers_geographique};
use crate::simulation::courbe::Courbe;
use crate::simulation::redressement::TraceDuBord;
use crate::simulation::sol::{DISTANCE_DU_LOINTAIN, PORTEE_RAYON, SolSimulation};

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

/// Les clics d'une ligne posés au sol.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PointsAuSol {
    /// Dans l'ordre de la ligne, les clics lointains compris ([`SolSimulation::point_lointain`]).
    pub points: Vec<PointLocal>,
    /// Clics lointains, au-delà de la portée des rayons.
    pub lointains: Vec<Direction>,
    /// Clics dans le ciel, laissés de côté.
    pub ignores: usize,
}

impl PointsAuSol {
    /// Les points sans les lointains, dont la distance n'est pas connue.
    pub fn proches(&self) -> Vec<PointLocal> {
        self.points
            .iter()
            .copied()
            .filter(|p| p.est.hypot(p.nord) < (PORTEE_RAYON + DISTANCE_DU_LOINTAIN) / 2.0)
            .collect()
    }

    /// La courbe faite de ces points, coupée à la portée des rayons si des lointains y ont servi ; `None` s'il n'en
    /// reste rien.
    pub fn couper(&self, courbe: Courbe) -> Option<Courbe> {
        if self.lointains.is_empty() {
            return Some(courbe);
        }
        courbe.coupee(PORTEE_RAYON)
    }

    /// Comme [`PointsAuSol::couper`], pour une ligne de référence.
    pub fn couper_la_reference(&self, reference: Reference) -> Option<Reference> {
        let courbe = self.couper(reference.courbe)?;
        Some(Reference { courbe })
    }
}

/// Les points cliqués projetés sur le sol et rangés dans l'ordre de la ligne.
pub fn points_au_sol(sol: &SolSimulation, clics: &[Direction]) -> PointsAuSol {
    let mut au_sol = PointsAuSol::default();
    for &clic in clics {
        let point = sol.point_de_la_direction(clic).or_else(|| {
            let lointain = sol.point_lointain(clic)?;
            au_sol.lointains.push(clic);
            Some(lointain)
        });
        match point {
            Some(p) => au_sol.points.insert(rang_d_insertion(&au_sol.points, p), p),
            None => au_sol.ignores += 1,
        }
    }
    au_sol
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
        Self::selon(points, cap, Courbe::par)
    }

    /// Comme [`Reference::nouvelle`], les points reliés de la façon demandée ; `hauteur` (m) : celle de la caméra.
    pub fn du_bord(
        points: &[PointLocal],
        cap: f64,
        trace: TraceDuBord,
        hauteur: f64,
    ) -> Option<Self> {
        Self::selon(points, cap, |p| Courbe::du_bord(p, trace, hauteur))
    }

    fn selon(
        points: &[PointLocal],
        cap: f64,
        courbe: impl FnOnce(&[PointLocal]) -> Option<Courbe>,
    ) -> Option<Self> {
        let (premier, dernier) = (points.first()?, points.last()?);
        let (sin, cos) = cap.to_radians().sin_cos();
        let mut ordonnes = points.to_vec();
        if (dernier.est - premier.est) * sin + (dernier.nord - premier.nord) * cos < 0.0 {
            ordonnes.reverse();
        }
        Some(Self {
            courbe: courbe(&ordonnes)?,
        })
    }

    pub fn courbe(&self) -> &Courbe {
        &self.courbe
    }

    /// Distance (m) jusqu'où peindre : la distance fiable, sauf si le bord est cliqué (`points`) plus loin ; les clics
    /// tiennent alors la ligne à l'image jusqu'à son dernier point devant la caméra (`cap`, degrés).
    pub fn portee_de_peinture(&self, points: &[PointLocal], cap: f64, distance_fiable: f64) -> f64 {
        let bout = self.courbe.point(self.courbe.longueur(), 0.0);
        let (sin, cos) = cap.to_radians().sin_cos();
        let clique_au_loin = points.iter().any(|p| p.est.hypot(p.nord) > distance_fiable);
        if clique_au_loin && bout.est * sin + bout.nord * cos > 0.0 {
            distance_fiable.max(bout.est.hypot(bout.nord))
        } else {
            distance_fiable
        }
    }

    /// Plus grand écart (m) en travers entre les `points` cliqués et la ligne.
    pub fn ecart_aux_clics(&self, points: &[PointLocal]) -> f64 {
        points
            .iter()
            .map(|&p| self.courbe.projeter(p).1.abs())
            .fold(0.0, f64::max)
    }

    /// La ligne en géographique, un point tous les `pas` m et son bout ; `origine` : position de la caméra.
    pub fn geographique(&self, origine: LonLat, pas: f64) -> Vec<LonLat> {
        let longueur = self.courbe.longueur();
        let nombre = (longueur / pas).ceil().max(1.0) as usize;
        (0..=nombre)
            .map(|k| {
                let s = longueur * k as f64 / nombre as f64;
                vers_geographique(self.courbe.point(s, 0.0), origine)
            })
            .collect()
    }
}

/// Écart d'un bord opposé à la ligne de référence, abscisse par abscisse : les deux bords d'une route ne sont pas
/// toujours parallèles.
#[derive(Clone, Debug, PartialEq)]
pub struct EcartAuBord {
    /// (abscisse, décalage) des sommets du bord opposé sur la référence, par abscisses croissantes.
    releves: Vec<(f64, f64)>,
    /// Longueur (m) de la référence.
    longueur: f64,
}

impl EcartAuBord {
    pub fn nouveau(reference: &Reference, bord_oppose: &Courbe) -> Self {
        let courbe = reference.courbe();
        let mut releves: Vec<(f64, f64)> = bord_oppose
            .sommets()
            .iter()
            .map(|&p| courbe.projeter(p))
            .collect();
        releves.sort_by(|a, b| a.0.total_cmp(&b.0));
        Self {
            releves,
            longueur: courbe.longueur(),
        }
    }

    /// Premières et dernières abscisses où l'écart est connu ; `None` si les deux bords ne se font jamais face.
    pub fn etendue_connue(&self) -> Option<(f64, f64)> {
        let premier = self.releves.first()?.0.max(0.0);
        let dernier = self.releves.last()?.0.min(self.longueur);
        (premier <= dernier).then_some((premier, dernier))
    }

    /// Décalage signé (m, positif à droite) du bord opposé à cette abscisse, selon la normale de la référence. `None`
    /// hors de ce qui est cliqué de l'un ou l'autre bord : rien n'est extrapolé.
    pub fn a(&self, abscisse: f64) -> Option<f64> {
        if !(0.0..=self.longueur).contains(&abscisse) {
            return None;
        }
        let rang = self.releves.partition_point(|r| r.0 < abscisse);
        let &(s1, d1) = self.releves.get(rang)?;
        if s1 == abscisse {
            return Some(d1);
        }
        let &(s0, d0) = self.releves.get(rang.checked_sub(1)?)?;
        Some(d0 + (d1 - d0) * (abscisse - s0) / (s1 - s0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::essais::{point, pose, sur_la_route};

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

    /// Courbe d'un bord cliqué dans cet ordre.
    fn bord_clique(clics: &[PointLocal]) -> Courbe {
        let mut points: Vec<PointLocal> = Vec::new();
        for &clic in clics {
            points.insert(rang_d_insertion(&points, clic), clic);
        }
        Courbe::par(&points).expect("bord")
    }

    #[test]
    fn des_bords_paralleles_gardent_le_meme_ecart_en_virage_aussi() {
        for rayon in [None, Some(80.0), Some(-80.0)] {
            let points: Vec<_> = (0..7)
                .map(|k| sur_la_route(rayon, f64::from(k) * 10.0))
                .collect();
            let reference = Reference::nouvelle(&points, 0.0).expect("référence");
            let clics: Vec<_> = [40.0, 0.0, 60.0, 20.0, 50.0, 10.0, 30.0]
                .map(|s| reference.courbe().point(s, -6.0))
                .into();
            let ecart = EcartAuBord::nouveau(&reference, &bord_clique(&clics));
            for s in [1.0, 10.0, 25.0, 44.4, 59.0] {
                let d = ecart.a(s).expect("cliqué");
                assert!((d + 6.0).abs() < 0.01, "{rayon:?} {s} : {d}");
            }
        }
    }

    #[test]
    fn des_bords_qui_s_ecartent_donnent_l_ecart_entre_les_clics() {
        let reference =
            Reference::nouvelle(&[point(0.0, 0.0), point(0.0, 60.0)], 0.0).expect("référence");
        // De 6 à 7 m sur 60 m, cliqués dans le désordre
        let clics = [45.0, 0.0, 60.0, 15.0, 30.0].map(|n| point(-6.0 - n / 60.0, n));
        let ecart = EcartAuBord::nouveau(&reference, &bord_clique(&clics));
        for s in [0.5, 10.0, 22.5, 37.0, 59.5] {
            let d = ecart.a(s).expect("cliqué");
            assert!((d + 6.0 + s / 60.0).abs() < 0.01, "{s} : {d}");
        }
    }

    /// Clics au bord droit, à 3 m, d'une route droite à plat, à ces distances (m) devant.
    fn clics_au_bord(sol: &SolSimulation, distances: &[f64]) -> PointsAuSol {
        let clics: Vec<Direction> = distances
            .iter()
            .map(|&n| sol.direction_du_point(point(3.0, n)).expect("direction"))
            .collect();
        points_au_sol(sol, &clics)
    }

    #[test]
    fn un_clic_lointain_prolonge_la_courbe_jusqu_a_la_portee() {
        let sol = SolSimulation::nouveau(pose(0.0, 0.0, 0.0, 2.0), None);
        let au_sol = clics_au_bord(&sol, &[5.0, 20.0, 40.0, 61.0, 500.0]);
        assert_eq!((au_sol.lointains.len(), au_sol.ignores), (1, 0));
        assert_eq!((au_sol.points.len(), au_sol.proches().len()), (5, 4));
        for trace in [TraceDuBord::Redresse, TraceDuBord::ParLesClics] {
            let reference = Reference::du_bord(&au_sol.points, 0.0, trace, 2.0)
                .and_then(|r| au_sol.couper_la_reference(r))
                .expect("référence");
            let courbe = reference.courbe();
            let bout = courbe.point(courbe.longueur(), 0.0);
            assert!((bout.est.hypot(bout.nord) - 200.0).abs() < 0.02, "{bout:?}");
            let ecart = courbe.projeter(point(3.0, 110.0)).1;
            assert!(ecart.abs() < 0.5, "{trace:?} : {ecart}");
        }
    }

    #[test]
    fn un_clic_au_ciel_est_ignore() {
        let sol = SolSimulation::nouveau(pose(0.0, 0.0, 0.0, 2.0), None);
        let ciel = Direction {
            cap: 0.0,
            elevation: 5.0,
        };
        let au_sol = points_au_sol(&sol, &[ciel]);
        assert!(au_sol.points.is_empty() && au_sol.lointains.is_empty());
        assert_eq!(au_sol.ignores, 1);
    }

    #[test]
    fn sans_clic_lointain_la_courbe_ne_change_pas() {
        let sol = SolSimulation::nouveau(pose(0.0, 0.0, 0.0, 2.0), None);
        let au_sol = clics_au_bord(&sol, &[5.0, 30.0, 61.0]);
        let courbe = Courbe::par(&au_sol.points).expect("courbe");
        assert_eq!(au_sol.couper(courbe.clone()), Some(courbe.clone()));
        assert_eq!(courbe.coupee(200.0), Some(courbe));
    }

    #[test]
    fn hors_de_ce_qui_est_clique_il_n_y_a_pas_d_ecart() {
        let reference =
            Reference::nouvelle(&[point(0.0, 0.0), point(0.0, 60.0)], 0.0).expect("référence");
        let court = bord_clique(&[point(-6.0, 50.0), point(-6.0, 10.0)]);
        let ecart = EcartAuBord::nouveau(&reference, &court);
        assert!(ecart.a(5.0).is_none() && ecart.a(55.0).is_none());
        assert!(ecart.a(30.0).is_some());
        // Un bord opposé plus long que la référence ne la prolonge pas
        let long = bord_clique(&[point(-6.0, -20.0), point(-6.0, 90.0)]);
        let ecart = EcartAuBord::nouveau(&reference, &long);
        assert!(ecart.a(-1.0).is_none() && ecart.a(61.0).is_none());
        assert!(ecart.a(0.0).is_some() && ecart.a(60.0).is_some());
    }
}
