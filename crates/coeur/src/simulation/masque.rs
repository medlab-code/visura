// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Masques : des contours tracés sur la photo (voiture, branche, herbe) où la photo d'origine repasse devant la
//! simulation. Triangulation dans le plan tangent à la direction moyenne du contour, et une étroite frange fondue autour.

use serde::{Deserialize, Serialize};

use crate::hauteur::Direction;
use crate::points::{Vecteur, direction};

/// Largeur (degrés) de la frange d'opacité décroissante autour d'un masque : choix de Visura.
const FRANGE: f64 = 0.1;
/// Cosinus sous lequel un point est trop loin de la direction moyenne pour le plan tangent (84°) : choix de Visura.
const COSINUS_MIN: f64 = 0.1;
/// Écart dans le plan sous lequel deux points sont confondus : choix de Visura, moins d'un millième de degré.
const CONFONDUS: f64 = 1e-5;

/// Contour tracé sur une photo, dans l'ordre des clics ; au moins trois points pour compter.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Masque {
    pub points: Vec<Direction>,
    pub visible: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SommetMasque {
    /// Dans le repère de la photo, non normalisée.
    pub direction: [f32; 3],
    pub opacite: f32,
}

/// Triangles où recopier la photo.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Masquage {
    pub sommets: Vec<SommetMasque>,
    pub indices: Vec<u32>,
}

impl Masquage {
    /// Maillage des masques visibles d'une photo de cap `cap` (degrés).
    pub fn nouveau(masques: &[Masque], cap: f64) -> Self {
        let mut maillage = Self::default();
        for masque in masques.iter().filter(|masque| masque.visible) {
            maillage.ajouter(&masque.points, cap);
        }
        maillage
    }

    fn ajouter(&mut self, points: &[Direction], cap: f64) {
        let Some(plan) = Plan::nouveau(points, cap) else {
            return;
        };
        let contour = contour_oriente(&plan.points);
        if contour.len() < 3 {
            return;
        }
        for triangle in trianguler(&contour) {
            let sommets = triangle.map(|i| (contour[i], 1.0));
            self.triangle(&plan, sommets);
        }
        self.franger(&plan, &contour);
    }

    fn triangle(&mut self, plan: &Plan, sommets: [([f64; 2], f32); 3]) {
        for (point, opacite) in sommets {
            self.indices.push(self.sommets.len() as u32);
            self.sommets.push(SommetMasque {
                direction: plan.direction(point).map(|x| x as f32),
                opacite,
            });
        }
    }

    /// Un quadrilatère hors de chaque côté, et un coin entre deux côtés.
    fn franger(&mut self, plan: &Plan, contour: &[[f64; 2]]) {
        let largeur = FRANGE.to_radians().tan();
        let n = contour.len();
        let dehors = vers_le_dehors(contour, largeur);
        let plus = |p: [f64; 2], d: [f64; 2]| [p[0] + d[0], p[1] + d[1]];
        for i in 0..n {
            let (a, b) = (contour[i], contour[(i + 1) % n]);
            let (da, db) = ((plus(a, dehors[i]), 0.0), (plus(b, dehors[i]), 0.0));
            self.triangle(plan, [(a, 1.0), (b, 1.0), db]);
            self.triangle(plan, [(a, 1.0), db, da]);
            let suivant = (plus(b, dehors[(i + 1) % n]), 0.0);
            self.triangle(plan, [(b, 1.0), db, suivant]);
        }
    }
}

/// Pour chaque côté d'un contour de sens direct (le côté `i` part du point `i`), le vecteur de longueur `largeur` qui
/// s'en éloigne.
pub(super) fn vers_le_dehors(contour: &[[f64; 2]], largeur: f64) -> Vec<[f64; 2]> {
    let n = contour.len();
    (0..n)
        .map(|i| {
            let (a, b) = (contour[i], contour[(i + 1) % n]);
            let (x, y) = (b[0] - a[0], b[1] - a[1]);
            let longueur = x.hypot(y);
            [y / longueur * largeur, -x / longueur * largeur]
        })
        .collect()
}

/// Plan tangent à la direction moyenne d'un contour, et ses points dans ce plan.
pub(super) struct Plan {
    centre: Vecteur,
    droite: Vecteur,
    haut: Vecteur,
    pub(super) points: Vec<[f64; 2]>,
}

fn scalaire(a: Vecteur, b: Vecteur) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn unitaire(v: Vecteur) -> Option<Vecteur> {
    let norme = scalaire(v, v).sqrt();
    (norme > 1e-9).then(|| v.map(|x| x / norme))
}

/// Vecteur unitaire d'une direction dans le repère de la photo (x à droite, y en haut, z devant).
fn dans_la_photo(d: Direction, cap: f64) -> Vecteur {
    let [est, nord, haut] = direction(d.cap - cap, d.elevation);
    [est, haut, nord]
}

impl Plan {
    /// `None` sans points, ou s'ils couvrent trop large.
    pub(super) fn nouveau(points: &[Direction], cap: f64) -> Option<Self> {
        let vecteurs: Vec<Vecteur> = points.iter().map(|&d| dans_la_photo(d, cap)).collect();
        let somme = vecteurs
            .iter()
            .fold([0.0; 3], |s, v| std::array::from_fn(|i| s[i] + v[i]));
        let centre = unitaire(somme)?;
        let droite = unitaire([centre[2], 0.0, -centre[0]]).unwrap_or([1.0, 0.0, 0.0]);
        let haut = [
            centre[1] * droite[2] - centre[2] * droite[1],
            centre[2] * droite[0] - centre[0] * droite[2],
            centre[0] * droite[1] - centre[1] * droite[0],
        ];
        let mut plan = Self {
            centre,
            droite,
            haut,
            points: Vec::new(),
        };
        plan.points = vecteurs
            .iter()
            .map(|&v| plan.place(v))
            .collect::<Option<_>>()?;
        Some(plan)
    }

    /// `None` trop loin du centre.
    fn place(&self, v: Vecteur) -> Option<[f64; 2]> {
        let devant = scalaire(v, self.centre);
        (devant > COSINUS_MIN)
            .then(|| [self.droite, self.haut].map(|axe| scalaire(v, axe) / devant))
    }

    /// Place d'une direction de la photo de cap `cap` ; `None` trop loin du centre.
    pub(super) fn place_de(&self, d: Direction, cap: f64) -> Option<[f64; 2]> {
        self.place(dans_la_photo(d, cap))
    }

    pub(super) fn direction(&self, [x, y]: [f64; 2]) -> Vecteur {
        std::array::from_fn(|i| self.centre[i] + x * self.droite[i] + y * self.haut[i])
    }
}

/// Produit vectoriel de `b − a` et `c − a` : positif quand `c` est à gauche de `a`→`b`.
fn tournant(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// Aire signée : positive dans le sens direct.
pub(super) fn aire(points: &[[f64; 2]]) -> f64 {
    let n = points.len();
    (0..n)
        .map(|i| {
            let (a, b) = (points[i], points[(i + 1) % n]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum::<f64>()
        / 2.0
}

/// Le contour sans points confondus, dans le sens direct.
pub(super) fn contour_oriente(points: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let proches = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]) < CONFONDUS;
    let mut contour: Vec<[f64; 2]> = Vec::with_capacity(points.len());
    for &p in points {
        if contour.last().is_none_or(|&q| !proches(p, q)) {
            contour.push(p);
        }
    }
    while contour.len() > 1 && proches(contour[0], contour[contour.len() - 1]) {
        contour.pop();
    }
    if aire(&contour) < 0.0 {
        contour.reverse();
    }
    contour
}

pub(super) fn dans_le_triangle(p: [f64; 2], [a, b, c]: [[f64; 2]; 3]) -> bool {
    tournant(a, b, p) >= 0.0 && tournant(b, c, p) >= 0.0 && tournant(c, a, p) >= 0.0
}

/// Découpage par oreilles d'un contour de sens direct. Un contour croisé rend les triangles qu'on a pu en tirer.
pub(super) fn trianguler(points: &[[f64; 2]]) -> Vec<[usize; 3]> {
    let mut restants: Vec<usize> = (0..points.len()).collect();
    let mut triangles = Vec::new();
    while restants.len() >= 3 {
        let n = restants.len();
        let voisins = |k: usize| {
            [
                restants[(k + n - 1) % n],
                restants[k],
                restants[(k + 1) % n],
            ]
        };
        let oreille = (0..n).find(|&k| {
            let [a, b, c] = voisins(k);
            let sommets = [points[a], points[b], points[c]];
            let plat = tournant(sommets[0], sommets[1], sommets[2]);
            plat >= 0.0
                && restants
                    .iter()
                    .filter(|&&i| i != a && i != b && i != c)
                    .all(|&i| !dans_le_triangle(points[i], sommets))
        });
        let Some(k) = oreille else {
            break;
        };
        triangles.push(voisins(k));
        restants.remove(k);
    }
    triangles
}

#[cfg(test)]
mod tests {
    use super::*;

    fn aire_couverte(points: &[[f64; 2]]) -> f64 {
        let contour = contour_oriente(points);
        trianguler(&contour)
            .iter()
            .map(|t| aire(&t.map(|i| contour[i])))
            .inspect(|&a| assert!(a >= 0.0))
            .sum()
    }

    const CARRE: [[f64; 2]; 4] = [[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]];
    const EN_L: [[f64; 2]; 6] = [
        [0.0, 0.0],
        [3.0, 0.0],
        [3.0, 1.0],
        [1.0, 1.0],
        [1.0, 3.0],
        [0.0, 3.0],
    ];

    #[test]
    fn l_aire_est_couverte_exactement_dans_les_deux_sens() {
        for (contour, attendue) in [(CARRE.to_vec(), 4.0), (EN_L.to_vec(), 5.0)] {
            assert!((aire_couverte(&contour) - attendue).abs() < 1e-12);
            let inverse: Vec<_> = contour.iter().rev().copied().collect();
            assert!((aire_couverte(&inverse) - attendue).abs() < 1e-12);
        }
    }

    #[test]
    fn les_points_confondus_et_les_contours_croises_ne_genent_pas() {
        let double: Vec<_> = CARRE
            .iter()
            .flat_map(|&p| [p, p])
            .chain([CARRE[0]])
            .collect();
        assert!((aire_couverte(&double) - 4.0).abs() < 1e-12);
        let croise = [[0.0, 0.0], [2.0, 2.0], [2.0, 0.0], [0.0, 2.0]];
        assert!(aire_couverte(&croise) <= 4.0);
        assert!(trianguler(&[[0.0, 0.0]; 2]).is_empty());
    }

    #[test]
    fn seul_un_masque_visible_de_trois_points_est_maille_avec_sa_frange() {
        let points: Vec<Direction> = [(-5.0, -5.0), (5.0, -5.0), (5.0, 5.0)]
            .map(|(cap, elevation)| Direction { cap, elevation })
            .to_vec();
        let masque = |n: usize, visible| Masque {
            points: points[..n].to_vec(),
            visible,
        };
        let vide = Masquage::nouveau(&[masque(2, true), masque(3, false)], 0.0);
        assert!(vide.indices.is_empty());
        let plein = Masquage::nouveau(&[masque(3, true)], 0.0);
        // Un triangle dedans, trois par côté dehors
        assert_eq!(plein.indices.len(), 3 * (1 + 3 * 3));
        assert!(plein.sommets.iter().any(|s| s.opacite == 0.0));
        assert!(plein.sommets.iter().all(|s| s.direction[2] > 0.9));
    }

    #[test]
    fn un_masque_se_relit() {
        let masque = Masque {
            points: vec![Direction {
                cap: 1.0,
                elevation: -2.0,
            }],
            visible: true,
        };
        let texte = serde_json::to_string(&masque).expect("écriture");
        assert_eq!(serde_json::from_str::<Masque>(&texte).ok(), Some(masque));
    }
}
