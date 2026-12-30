// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Courbe lisse passant par des points : spline de Catmull-Rom centripète (ni boucle ni rebroussement quand les points
//! sont inégalement espacés), échantillonnée en polyligne.

use crate::repere::PointLocal;
use crate::simulation::redressement::{TraceDuBord, redresser};

/// Pas d'échantillonnage (m) : choix de Visura, la flèche entre deux sommets reste sous 1 mm dès 10 m de rayon.
const PAS: f64 = 0.25;
/// Distance (m) sous laquelle deux points sont confondus : choix de Visura, bien sous la précision d'un clic.
const CONFONDUS: f64 = 0.01;
/// Itérations au plus pour la projection sur la normale interpolée : choix de Visura, la suite converge en quelques pas.
const ITERATIONS: usize = 20;
/// Segments voisins du plus proche essayés par la projection : choix de Visura, la normale interpolée ne déplace le
/// pied que d'un segment ou deux.
const VOISINS: usize = 2;

/// Segments par paquet dans la recherche du plus proche : choix de Visura, 4 m au pas de [`PAS`].
const PAQUET: usize = 16;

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

/// Les points, sans ceux confondus avec le précédent.
fn distincts(points: &[PointLocal]) -> Vec<PointLocal> {
    let mut gardes: Vec<PointLocal> = Vec::with_capacity(points.len());
    for &p in points {
        if gardes
            .last()
            .is_none_or(|&q| norme(moins(p, q)) >= CONFONDUS)
        {
            gardes.push(p);
        }
    }
    gardes
}

impl Courbe {
    /// Courbe passant par les points, dans leur ordre ; `None` s'il y en a moins de deux distincts.
    pub fn par(points: &[PointLocal]) -> Option<Self> {
        let controle = distincts(points);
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

    /// Courbe la plus tendue qui reste à la précision d'un clic des points, cliqués d'une caméra à `hauteur` m du sol, à
    /// l'origine du repère ; `None` s'il y en a moins de deux distincts.
    pub fn redressee(points: &[PointLocal], hauteur: f64) -> Option<Self> {
        Self::des_sommets(&redresser(&distincts(points), hauteur, PAS))
    }

    /// Courbe d'un bord cliqué, reliant les points de la façon demandée.
    pub fn du_bord(points: &[PointLocal], trace: TraceDuBord, hauteur: f64) -> Option<Self> {
        match trace {
            TraceDuBord::Redresse => Self::redressee(points, hauteur),
            TraceDuBord::ParLesClics => Self::par(points),
        }
    }

    /// Polyligne passant par des sommets déjà lissés ; `None` s'il y en a moins de deux distincts.
    pub(crate) fn des_sommets(points: &[PointLocal]) -> Option<Self> {
        let gardes = distincts(points);
        (gardes.len() >= 2).then(|| Self::par_sommets(gardes))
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

    /// La partie d'un seul tenant à `portee` m au plus de la caméra, à l'origine du repère, autour du sommet le plus
    /// proche d'elle, avec un sommet interpolé à chaque coupe. Inchangée si rien ne dépasse ; `None` s'il n'en reste
    /// rien.
    pub fn coupee(&self, portee: f64) -> Option<Self> {
        let dehors = |p: &PointLocal| norme(*p) > portee;
        if !self.points.iter().any(dehors) {
            return Some(self.clone());
        }
        let proche = (0..self.points.len())
            .min_by(|&a, &b| norme(self.points[a]).total_cmp(&norme(self.points[b])))?;
        if dehors(&self.points[proche]) {
            return None;
        }
        let debut = self.points[..proche]
            .iter()
            .rposition(dehors)
            .map_or(0, |i| i + 1);
        let fin = self.points[proche..]
            .iter()
            .position(dehors)
            .map_or(self.points.len(), |i| proche + i);
        // Du sommet gardé `a` au sommet ôté `b` : le point à `portee` m
        let coupe = |a: PointLocal, b: PointLocal| {
            let d = moins(b, a);
            let (ad, dd) = (scalaire(a, d), scalaire(d, d));
            let t = ((ad * ad + dd * (portee * portee - scalaire(a, a))).sqrt() - ad) / dd;
            plus(a, d, t)
        };
        let mut gardes = self.points[debut..fin].to_vec();
        if debut > 0 {
            gardes.insert(0, coupe(self.points[debut], self.points[debut - 1]));
        }
        if fin < self.points.len() {
            gardes.push(coupe(self.points[fin - 1], self.points[fin]));
        }
        Self::des_sommets(&gardes)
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

    /// Carré de la distance de `p` au segment `i`, les segments des bouts prolongés en demi-droites.
    fn carre_au_segment(&self, i: usize, p: PointLocal) -> f64 {
        let (a, b) = (self.points[i], self.points[i + 1]);
        let d = moins(b, a);
        let mut t = scalaire(moins(p, a), d) / scalaire(d, d);
        if i > 0 {
            t = t.max(0.0);
        }
        if i + 2 < self.points.len() {
            t = t.min(1.0);
        }
        let ecart = moins(p, plus(a, d, t));
        scalaire(ecart, ecart)
    }

    /// Segment le plus proche de `p`. La projection sert à chaque point du sol dessiné : seuls sont parcourus les paquets
    /// de segments qui peuvent battre le meilleur. Un paquet tient dans le cercle centré sur son sommet du milieu, de
    /// rayon la plus grande longueur de courbe jusqu'à ses bouts.
    fn segment_le_plus_proche(&self, p: PointLocal) -> usize {
        let dernier = self.points.len() - 2;
        // Les segments des bouts, prolongés, sortent de tout cercle
        let mut meilleur = (self.carre_au_segment(0, p), 0);
        let mut essayer = |i: usize| {
            let carre = self.carre_au_segment(i, p);
            if carre < meilleur.0 {
                meilleur = (carre, i);
            }
            meilleur.0
        };
        let mut record = essayer(dernier);
        let milieu = |debut: usize| (debut + PAQUET / 2).min(dernier);
        // Le paquet au milieu le plus proche d'abord : un bon record écarte presque tous les autres
        let carre_du_milieu = |debut: usize| {
            let ecart = moins(p, self.points[milieu(debut)]);
            scalaire(ecart, ecart)
        };
        let debuts = || (0..=dernier).step_by(PAQUET);
        let premier = debuts()
            .map(|debut| (carre_du_milieu(debut), debut))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map_or(0, |(_, debut)| debut);
        let fin = |debut: usize| (debut + PAQUET - 1).min(dernier);
        for i in premier..=fin(premier) {
            record = essayer(i);
        }
        for debut in debuts().filter(|&debut| debut != premier) {
            let ici = self.abscisses[milieu(debut)];
            let rayon = (ici - self.abscisses[debut]).max(self.abscisses[fin(debut) + 1] - ici);
            let portee = record.sqrt() + rayon;
            if carre_du_milieu(debut) < portee * portee {
                for i in debut..=fin(debut) {
                    record = essayer(i);
                }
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

    /// La recherche par paquets trouve la même place que le parcours de tous les segments.
    #[test]
    fn le_segment_trouve_est_le_plus_proche() {
        let virage: Vec<PointLocal> = (0..40)
            .map(|k| {
                let nord = 5.0 * f64::from(k) - 90.0;
                point(12.0 * (nord / 25.0).sin(), nord)
            })
            .collect();
        for courbe in [
            Courbe::par(&virage).expect("courbe"),
            Courbe::par(&virage[..3]).expect("courbe"),
            Courbe::par_sommets(virage[..2].to_vec()),
            Courbe::par_sommets(virage.clone()),
        ] {
            for k in 0..3000 {
                let p = point(
                    f64::from(k * 37 % 601) / 5.0 - 60.0,
                    f64::from(k * 53 % 1201) / 5.0 - 120.0,
                );
                let trouve = courbe.carre_au_segment(courbe.segment_le_plus_proche(p), p);
                let attendu = (0..courbe.points.len() - 1)
                    .map(|i| courbe.carre_au_segment(i, p))
                    .fold(f64::INFINITY, f64::min);
                assert_eq!(trouve, attendu, "{p:?}");
            }
        }
    }
}
