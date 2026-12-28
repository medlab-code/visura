// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Courbe lisse passant par des points : spline de Catmull-Rom centripète (ni boucle ni rebroussement quand les points
//! sont inégalement espacés), échantillonnée en polyligne.

use crate::repere::PointLocal;

/// Pas d'échantillonnage (m) : choix de Visura, la flèche entre deux sommets reste sous 1 mm dès 10 m de rayon.
const PAS: f64 = 0.25;
/// Distance (m) sous laquelle deux points sont confondus : choix de Visura, bien sous la précision d'un clic.
const CONFONDUS: f64 = 0.01;
/// Itérations au plus pour la projection sur la normale interpolée : choix de Visura, la suite converge en quelques pas.
const ITERATIONS: usize = 20;
/// Segments voisins du plus proche essayés par la projection : choix de Visura, la normale interpolée ne déplace le
/// pied que d'un segment ou deux.
const VOISINS: usize = 2;

/// Un segment sur tant au premier tour de la recherche du plus proche : choix de Visura, 4 m au pas de [`PAS`].
const PAS_GROSSIER: usize = 16;

/// Polyligne lisse et ses abscisses curvilignes (m).
#[derive(Clone, Debug, PartialEq)]
pub struct Courbe {
    points: Vec<PointLocal>,
    abscisses: Vec<f64>,
    /// Normale à droite en chaque sommet.
    normales: Vec<PointLocal>,
}

fn plus(a: PointLocal, b: PointLocal, k: f64) -> PointLocal {
    PointLocal {
        est: a.est + k * b.est,
        nord: a.nord + k * b.nord,
    }
}

fn moins(a: PointLocal, b: PointLocal) -> PointLocal {
    plus(a, b, -1.0)
}

fn scalaire(a: PointLocal, b: PointLocal) -> f64 {
    a.est * b.est + a.nord * b.nord
}

fn norme(a: PointLocal) -> f64 {
    a.est.hypot(a.nord)
}

fn unitaire(a: PointLocal) -> PointLocal {
    let n = norme(a).max(1e-12);
    PointLocal {
        est: a.est / n,
        nord: a.nord / n,
    }
}

/// Normale unitaire à droite du segment de `a` vers `b`.
fn a_droite(a: PointLocal, b: PointLocal) -> PointLocal {
    let d = unitaire(moins(b, a));
    PointLocal {
        est: d.nord,
        nord: -d.est,
    }
}

/// Point de l'arc de Catmull-Rom de `p[1]` à `p[2]`, à la fraction `u` (formule de Barry et Goldman).
fn arc(p: [PointLocal; 4], u: f64) -> PointLocal {
    let mut t = [0.0; 4];
    for i in 1..4 {
        t[i] = t[i - 1] + norme(moins(p[i], p[i - 1])).sqrt();
    }
    let x = t[1] + u * (t[2] - t[1]);
    let entre = |a, b, ta: f64, tb: f64| plus(a, moins(b, a), (x - ta) / (tb - ta));
    let a1 = entre(p[0], p[1], t[0], t[1]);
    let a2 = entre(p[1], p[2], t[1], t[2]);
    let a3 = entre(p[2], p[3], t[2], t[3]);
    let b1 = entre(a1, a2, t[0], t[2]);
    let b2 = entre(a2, a3, t[1], t[3]);
    entre(b1, b2, t[1], t[2])
}

/// Normale à droite au sommet `i` : moyenne de celles des segments qu'il joint.
fn normale(p: &[PointLocal], i: usize) -> PointLocal {
    let avant = a_droite(p[i.saturating_sub(1)], p[i.max(1)]);
    let j = i.min(p.len() - 2);
    unitaire(plus(avant, a_droite(p[j], p[j + 1]), 1.0))
}

impl Courbe {
    /// Courbe passant par les points, dans leur ordre ; `None` s'il y en a moins de deux distincts.
    pub fn par(points: &[PointLocal]) -> Option<Self> {
        let mut controle: Vec<PointLocal> = Vec::with_capacity(points.len());
        for &p in points {
            if controle
                .last()
                .is_none_or(|&q| norme(moins(p, q)) >= CONFONDUS)
            {
                controle.push(p);
            }
        }
        let n = controle.len();
        if n < 2 {
            return None;
        }
        let mut echantillons = vec![controle[0]];
        for i in 0..n - 1 {
            let (a, b) = (controle[i], controle[i + 1]);
            // Aux bouts, point fantôme symétrique du voisin
            let avant = if i == 0 {
                plus(a, moins(a, b), 1.0)
            } else {
                controle[i - 1]
            };
            let apres = controle
                .get(i + 2)
                .copied()
                .unwrap_or_else(|| plus(b, moins(b, a), 1.0));
            let pas = (norme(moins(b, a)) / PAS).ceil().max(1.0) as usize;
            echantillons.extend((1..pas).map(|k| arc([avant, a, b, apres], k as f64 / pas as f64)));
            echantillons.push(b);
        }
        Some(Self::par_sommets(echantillons))
    }

    fn par_sommets(points: Vec<PointLocal>) -> Self {
        let mut abscisses = vec![0.0];
        let mut s = 0.0;
        for paire in points.windows(2) {
            s += norme(moins(paire[1], paire[0]));
            abscisses.push(s);
        }
        let normales = (0..points.len()).map(|i| normale(&points, i)).collect();
        Self {
            points,
            abscisses,
            normales,
        }
    }

    pub fn longueur(&self) -> f64 {
        self.abscisses[self.abscisses.len() - 1]
    }

    /// Sommets de la polyligne, dans l'ordre de parcours.
    pub(crate) fn sommets(&self) -> &[PointLocal] {
        &self.points
    }

    /// Abscisse du sommet égal à `p` (un des points de passage).
    pub(crate) fn abscisse_du_sommet(&self, p: PointLocal) -> Option<f64> {
        let i = self.points.iter().position(|&q| q == p)?;
        Some(self.abscisses[i])
    }

    /// Point et normale du segment `i` à la fraction `t` ; hors de [0, 1], la normale reste celle du sommet.
    fn repere(&self, i: usize, t: f64) -> (PointLocal, PointLocal) {
        let (a, b) = (self.points[i], self.points[i + 1]);
        let (na, nb) = (self.normales[i], self.normales[i + 1]);
        let normale = unitaire(plus(na, moins(nb, na), t.clamp(0.0, 1.0)));
        (plus(a, moins(b, a), t), normale)
    }

    /// Point à l'abscisse `abscisse`, à `decalage` m à droite du sens de parcours. Hors de la courbe, les bouts sont
    /// prolongés en ligne droite.
    pub fn point(&self, abscisse: f64, decalage: f64) -> PointLocal {
        let i = self
            .abscisses
            .partition_point(|&s| s <= abscisse)
            .clamp(1, self.points.len() - 1)
            - 1;
        let t = (abscisse - self.abscisses[i]) / (self.abscisses[i + 1] - self.abscisses[i]);
        let (p, n) = self.repere(i, t);
        plus(p, n, decalage)
    }

    /// Distance de `p` au segment `i`, les segments des bouts prolongés en demi-droites.
    fn distance_au_segment(&self, i: usize, p: PointLocal) -> f64 {
        let (a, b) = (self.points[i], self.points[i + 1]);
        let d = moins(b, a);
        let mut t = scalaire(moins(p, a), d) / scalaire(d, d);
        if i > 0 {
            t = t.max(0.0);
        }
        if i + 2 < self.points.len() {
            t = t.min(1.0);
        }
        norme(moins(p, plus(a, d, t)))
    }

    /// Segment le plus proche de `p`. La distance à la courbe ne varie pas plus vite que l'abscisse : les segments trop
    /// courts pour rattraper le meilleur sont sautés.
    fn segment_le_plus_proche(&self, p: PointLocal) -> usize {
        let dernier = self.points.len() - 2;
        let mut meilleur = (self.distance_au_segment(0, p), 0);
        let mut essayer = |i: usize| {
            let d = self.distance_au_segment(i, p);
            if d < meilleur.0 {
                meilleur = (d, i);
            }
            meilleur.0
        };
        // Un premier tour grossier donne un bon record, sans lequel rien n'est sauté avant le point
        for i in (0..dernier).step_by(PAS_GROSSIER) {
            essayer(i);
        }
        essayer(dernier);
        let mut i = 1;
        while i < dernier {
            let record = essayer(i);
            let marge = norme(moins(p, self.points[i])) - record;
            let depart = self.abscisses[i];
            i += 1;
            while i < dernier && self.abscisses[i + 1] - depart < marge {
                i += 1;
            }
        }
        meilleur.1
    }

    /// (fraction, décalage) du pied de `p` sur le segment `i`, le long de la normale interpolée.
    fn pied(&self, i: usize, p: PointLocal) -> (f64, f64) {
        let d = moins(self.points[i + 1], self.points[i]);
        let mut t = scalaire(moins(p, self.points[i]), d) / scalaire(d, d);
        let mut decalage = 0.0;
        for _ in 0..ITERATIONS {
            let (c, n) = self.repere(i, t);
            decalage = scalaire(moins(p, c), n);
            let correction = scalaire(moins(p, plus(c, n, decalage)), d) / scalaire(d, d);
            t += correction;
            if correction.abs() < 1e-10 {
                break;
            }
        }
        (t, decalage)
    }

    /// (abscisse, décalage) de `p` : l'inverse de [`Courbe::point`]. Avant le début, l'abscisse est négative ; après la
    /// fin, elle dépasse la longueur.
    pub fn projeter(&self, p: PointLocal) -> (f64, f64) {
        let proche = self.segment_le_plus_proche(p);
        let dernier = self.points.len() - 2;
        let dans_le_segment =
            |i: usize, t: f64| (i == 0 || t >= -1e-9) && (i == dernier || t <= 1.0 + 1e-9);
        // Le plus proche d'abord, puis ses voisins : le premier qui contient le pied de la normale
        let voisins = (1..=VOISINS).flat_map(|k| [proche.checked_sub(k), Some(proche + k)]);
        let (i, t, decalage) = std::iter::once(Some(proche))
            .chain(voisins)
            .flatten()
            .filter(|&i| i <= dernier)
            .map(|i| {
                let (t, decalage) = self.pied(i, p);
                (i, t, decalage)
            })
            .find(|&(i, t, _)| dans_le_segment(i, t))
            .unwrap_or_else(|| {
                let (t, decalage) = self.pied(proche, p);
                (proche, t, decalage)
            });
        let longueur = self.abscisses[i + 1] - self.abscisses[i];
        (self.abscisses[i] + t * longueur, decalage)
    }

    /// Courbe décalée de `decalage` m à droite, échantillonnée tous les `pas` m environ, bouts compris.
    pub fn decalee(&self, decalage: f64, pas: f64) -> Vec<PointLocal> {
        let n = (self.longueur() / pas.max(CONFONDUS)).ceil().max(1.0) as usize;
        (0..=n)
            .map(|k| self.point(self.longueur() * k as f64 / n as f64, decalage))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::essais::{point, sur_la_route};

    #[test]
    fn passe_par_les_points() {
        let points = [point(0.0, 0.0), point(2.0, 10.0), point(-1.0, 25.0)];
        let courbe = Courbe::par(&points).expect("courbe");
        for p in points {
            assert!(courbe.abscisse_du_sommet(p).is_some());
            assert!(courbe.projeter(p).1.abs() < 1e-9);
        }
    }

    #[test]
    fn deux_points_font_une_droite_decalee_a_droite() {
        let courbe = Courbe::par(&[point(0.0, 0.0), point(0.0, 10.0)]).expect("courbe");
        assert!((courbe.longueur() - 10.0).abs() < 1e-9);
        for s in [-5.0, 3.0, 17.0] {
            let p = courbe.point(s, 2.0);
            assert!((p.est - 2.0).abs() < 1e-9 && (p.nord - s).abs() < 1e-9);
            let (abscisse, decalage) = courbe.projeter(p);
            assert!((abscisse - s).abs() < 1e-9 && (decalage - 2.0).abs() < 1e-9);
        }
        assert_eq!(courbe.decalee(1.0, 2.5).len(), 5);
    }

    #[test]
    fn points_confondus_ignores() {
        let p = point(1.0, 1.0);
        assert!(Courbe::par(&[p, point(1.001, 1.0)]).is_none());
        assert!(Courbe::par(&[]).is_none());
        assert!(Courbe::par(&[p, p, point(1.0, 5.0)]).is_some());
    }

    #[test]
    fn aller_retour_point_projeter() {
        let points: Vec<_> = (0..6)
            .map(|k| sur_la_route(Some(40.0), f64::from(k) * 9.0))
            .collect();
        let courbe = Courbe::par(&points).expect("courbe");
        for s in [-4.0, 0.0, 7.3, 22.51, 44.0, 50.0] {
            for decalage in [-6.0, -1.0, 0.0, 3.5, 8.0] {
                let (a, d) = courbe.projeter(courbe.point(s, decalage));
                assert!((a - s).abs() < 1e-4, "{s} {decalage} : {a}");
                assert!((d - decalage).abs() < 1e-4, "{s} {decalage} : {d}");
            }
        }
    }

    #[test]
    fn arc_de_cercle_de_100_m() {
        let points: Vec<_> = (0..6)
            .map(|k| sur_la_route(Some(100.0), f64::from(k) * 8.0))
            .collect();
        let courbe = Courbe::par(&points).expect("courbe");
        for p in courbe.decalee(0.0, 0.5) {
            let rayon = (p.est - 100.0).hypot(p.nord);
            assert!((rayon - 100.0).abs() <= 0.05, "{rayon}");
        }
    }

    #[test]
    fn espacements_inegaux_sans_boucle() {
        let points: Vec<_> = [0.0, 3.0, 8.0, 18.0, 58.0]
            .iter()
            .map(|&s| sur_la_route(Some(60.0), s))
            .collect();
        let courbe = Courbe::par(&points).expect("courbe");
        let sommets = courbe.decalee(0.0, 0.25);
        for paire in sommets.windows(2) {
            assert!(paire[1].nord > paire[0].nord, "{paire:?}");
        }
        assert!((courbe.longueur() - 58.0).abs() < 1.0);
    }
}
