// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Calcul d'une saisie : sol calé sur les traits, ligne de référence, et ce qui se trace dans la photo. Les tracés sont
//! gardés en directions de la photo : tourner la vue ne les recalcule pas.

use std::sync::Arc;

use coeur::dessus::pose::PoseDessus;
use coeur::hauteur::Direction;
use coeur::repere::PointLocal;
use coeur::simulation::couloir::Couloir;
use coeur::simulation::reference::{Reference, rang_d_insertion};
use coeur::simulation::sol::SolSimulation;
use coeur::simulation::traits::{CalageTraits, Modulation, RefusCalage, caler_sur_les_traits};

/// Pas (m) des points de la ligne tracée, et pas plus fin près de la caméra, sous [`PROCHE`].
const PAS: f64 = 0.5;
const PAS_PROCHE: f64 = 0.25;
const PROCHE: f64 = 15.0;
/// Écart (m) entre les traits transversaux.
const ECART_DES_TRANSVERSAUX: f64 = 10.0;
/// Distances (m) auxquelles la largeur est donnée avec son incertitude.
pub const DISTANCES_DES_LARGEURS: [f64; 4] = [10.0, 30.0, 60.0, 100.0];

/// Ce dont un calcul dépend : il n'est refait que si cela change.
#[derive(Clone, Debug)]
pub struct Entrees {
    pub photo: String,
    pub pose: PoseDessus,
    pub couloir: Option<Arc<Couloir>>,
    pub modulation: Modulation,
    pub traits: Vec<Direction>,
    pub bord: Vec<Direction>,
}

impl PartialEq for Entrees {
    fn eq(&self, autre: &Self) -> bool {
        let meme_relief = match (&self.couloir, &autre.couloir) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        meme_relief
            && self.photo == autre.photo
            && self.pose == autre.pose
            && self.modulation == autre.modulation
            && self.traits == autre.traits
            && self.bord == autre.bord
    }
}

/// Un point d'un tracé.
#[derive(Clone, Copy, Debug)]
pub struct Sommet {
    /// `None` : sous le véhicule.
    pub direction: Option<Direction>,
    /// Plus près que la distance fiable du sol.
    pub fiable: bool,
}

/// Trait en travers, entre la ligne de référence et le tracé de contrôle.
#[derive(Clone, Debug)]
pub struct Transversal {
    /// Distance (m) le long de la ligne depuis le droit de la caméra.
    pub distance: f64,
    /// De la ligne de référence au tracé de contrôle.
    pub sommets: Vec<Sommet>,
}

/// Ce qui dépend du décalage du tracé de contrôle.
#[derive(Clone, Debug, Default)]
pub struct Traces {
    pub decalage: f64,
    pub ligne: Vec<Sommet>,
    pub controle: Vec<Sommet>,
    pub transversaux: Vec<Transversal>,
    /// Incertitude (m) de la largeur à chacune des [`DISTANCES_DES_LARGEURS`] ; `None` au-delà de la distance fiable.
    pub incertitudes: [Option<f64>; 4],
}

/// Résultat d'une saisie.
pub struct Calcul {
    pub entrees: Entrees,
    /// Calé sur les traits s'ils le permettent.
    pub sol: SolSimulation,
    /// `None` : aucun trait cliqué.
    pub calage: Option<Result<CalageTraits, RefusCalage>>,
    pub distance_fiable: f64,
    pub reference: Option<Reference>,
    /// Clics du bord qui ne touchent pas le sol.
    pub hors_du_sol: usize,
    pub traces: Traces,
}

/// Les points du bord projetés sur le sol, rangés dans l'ordre de la ligne, et le nombre de clics hors du sol.
fn points_du_bord(sol: &SolSimulation, clics: &[Direction]) -> (Vec<PointLocal>, usize) {
    let mut points = Vec::with_capacity(clics.len());
    let mut hors_du_sol = 0;
    for &clic in clics {
        match sol.point_de_la_direction(clic) {
            Some(p) => points.insert(rang_d_insertion(&points, p), p),
            None => hors_du_sol += 1,
        }
    }
    (points, hors_du_sol)
}

/// Abscisses des points de la ligne tracée, bouts compris ; `droit` : celle du droit de la caméra.
fn abscisses(longueur: f64, droit: f64) -> Vec<f64> {
    let mut s = 0.0;
    let mut toutes = Vec::new();
    while s < longueur {
        toutes.push(s);
        s += if (s - droit).abs() < PROCHE {
            PAS_PROCHE
        } else {
            PAS
        };
    }
    toutes.push(longueur);
    toutes
}

impl Calcul {
    pub fn nouveau(entrees: Entrees, decalage: f64) -> Self {
        let depart = SolSimulation::nouveau(entrees.pose, entrees.couloir.clone());
        let calage = (!entrees.traits.is_empty())
            .then(|| caler_sur_les_traits(&depart, &entrees.traits, entrees.modulation));
        let sol = match &calage {
            Some(Ok(calage)) => depart.avec_calage(calage),
            _ => depart,
        };
        let (points, hors_du_sol) = points_du_bord(&sol, &entrees.bord);
        let mut calcul = Self {
            distance_fiable: sol.distance_fiable(),
            reference: Reference::nouvelle(&points, entrees.pose.cap),
            entrees,
            sol,
            calage,
            hors_du_sol,
            traces: Traces::default(),
        };
        calcul.tracer(decalage);
        calcul
    }

    /// Retrace seulement si le décalage a changé.
    pub fn regler_decalage(&mut self, decalage: f64) {
        if self.traces.decalage != decalage {
            self.tracer(decalage);
        }
    }

    fn tracer(&mut self, decalage: f64) {
        self.traces = Traces {
            decalage,
            incertitudes: DISTANCES_DES_LARGEURS.map(|distance| {
                (distance <= self.distance_fiable)
                    .then(|| self.sol.incertitude_largeur(decalage, distance))
                    .flatten()
            }),
            ..Traces::default()
        };
        let Some(reference) = &self.reference else {
            return;
        };
        let courbe = reference.courbe();
        let droit = courbe
            .projeter(PointLocal {
                est: 0.0,
                nord: 0.0,
            })
            .0;
        let abscisses = abscisses(courbe.longueur(), droit);
        let le_long = |ecart: f64| -> Vec<Sommet> {
            abscisses
                .iter()
                .map(|&s| self.sommet(courbe.point(s, ecart)))
                .collect()
        };
        let pas_en_travers = (decalage.abs() / PAS).ceil().max(1.0) as u32;
        let transversaux = (1..)
            .map(|k| f64::from(k) * ECART_DES_TRANSVERSAUX)
            .take_while(|distance| droit + distance <= courbe.longueur())
            .filter(|distance| droit + distance >= 0.0)
            .map(|distance| Transversal {
                distance,
                sommets: (0..=pas_en_travers)
                    .map(|i| {
                        let ecart = decalage * f64::from(i) / f64::from(pas_en_travers);
                        self.sommet(courbe.point(droit + distance, ecart))
                    })
                    .collect(),
            })
            .collect();
        let (ligne, controle) = (le_long(0.0), le_long(decalage));
        self.traces.ligne = ligne;
        self.traces.controle = controle;
        self.traces.transversaux = transversaux;
    }

    fn sommet(&self, p: PointLocal) -> Sommet {
        Sommet {
            direction: self.sol.direction_du_point(p),
            fiable: p.est.hypot(p.nord) <= self.distance_fiable,
        }
    }
}
