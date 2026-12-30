// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Calage du tangage et de la hauteur sur les traits d'une ligne discontinue. L'utilisateur ne dit pas de quelle ligne il
//! s'agit : les périodes réglementaires sont essayées toutes, et celle qui colle le mieux aux clics est retenue.
//!
//! On ajuste les positions cumulées des traits le long de la ligne, et non les écarts entre traits successifs : cet
//! autre ajustement tombe dans un minimum local (essai du 28/12/2026 : 12 m d'erreur à 77 m).

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::hauteur::Direction;
use crate::repere::PointLocal;
use crate::simulation::sol::{Correction, SolSimulation};

/// Précision d'un clic (écart-type, degrés) : un pixel et demi d'une image HD de 8 192 pixels (choix de Visura).
pub const ERREUR_DE_POINTAGE: f64 = 0.06;
/// Nombre de traits demandés : choix de Visura, un de plus que les trois inconnues.
pub const TRAITS_MIN: usize = 4;
/// Écart (m) du début d'un trait à sa place théorique (peinture, choix du bord) : choix de Visura.
const SIGMA_PEINTURE: f64 = 0.05;
/// Balayage du tangage de départ : écarts-types de part et d'autre, demi-largeur minimale et pas (degrés). Choix de
/// Visura, assez large et assez fin pour partir dans le bon creux.
const BALAYAGE_SIGMAS: f64 = 4.0;
const BALAYAGE_MIN: f64 = 2.0;
const BALAYAGE_PAS: f64 = 0.1;
/// Pas des dérivées numériques en tangage (degrés) et en hauteur (m) : choix de Visura.
const DERIVEES: [f64; 2] = [0.002, 0.002];
/// Pas (degrés, m) sous lequel l'ajustement a convergé : choix de Visura, quelques millimètres au plus à 60 m.
const CONVERGENCE: f64 = 1e-4;
/// Itérations au plus de Gauss-Newton et divisions au plus d'un pas : choix de Visura.
const ITERATIONS: usize = 30;
const DIVISIONS: usize = 20;
/// Racine du χ² réduit (a priori compris) au-delà de laquelle les traits ne collent pas : choix de Visura, trois
/// écarts-types. Les a priori comptent : un faux type de ligne s'ajuste en partie par une hauteur invraisemblable.
const RESIDU_MAX: f64 = 3.0;
/// Écart de coût (Δχ²) sous lequel deux périodes ne se départagent pas : une période fausse donnerait des distances fausses
/// sans que rien ne le montre. Choix de Visura, trois écarts-types.
const ECART_ENTRE_PERIODES: f64 = 9.0;
/// Périodes (m) essayées. T'1 a celle de T2 : le calage est le même.
const PERIODES: [f64; 3] = [
    Modulation::T1.periode(),
    Modulation::T2.periode(),
    Modulation::T3.periode(),
];
/// Plus petit écart-type a priori, pour ne pas diviser par zéro : choix de Visura.
const SIGMA_MIN: f64 = 1e-6;

/// Modulation d'une ligne discontinue (IISR 7e partie, § B : multiples ou sous-multiples de 13 m).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Modulation {
    T1,
    /// T'1.
    T1Court,
    T2,
    T3,
}

impl Modulation {
    /// Trait plus vide (m).
    pub const fn periode(self) -> f64 {
        match self {
            Self::T1 => 13.0,
            Self::T1Court | Self::T2 => 6.5,
            Self::T3 => 13.0 / 3.0,
        }
    }

    /// Longueur du trait (m).
    pub fn trait_m(self) -> f64 {
        match self {
            Self::T1Court => 1.5,
            Self::T1 | Self::T2 | Self::T3 => 3.0,
        }
    }

    pub fn nom(self) -> &'static str {
        match self {
            Self::T1 => "T1",
            Self::T1Court => "T'1",
            Self::T2 => "T2",
            Self::T3 => "T3",
        }
    }
}

/// Allure d'une ligne discontinue, que chacun reconnaît sans connaître son nom : le vide comparé au trait. Demandée
/// seulement quand les clics ne suffisent pas à trouver l'espacement (hauteur de caméra mal connue).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Allure {
    VideCourt,
    VideEgal,
    VideLong,
}

impl Allure {
    pub const TOUTES: [Self; 3] = [Self::VideCourt, Self::VideEgal, Self::VideLong];

    /// Lignes de cette allure.
    pub fn modulations(self) -> &'static [Modulation] {
        match self {
            Self::VideCourt => &[Modulation::T3],
            Self::VideEgal => &[Modulation::T2],
            Self::VideLong => &[Modulation::T1, Modulation::T1Court],
        }
    }

    fn admet(self, periode: f64) -> bool {
        self.modulations().iter().any(|m| m.periode() == periode)
    }
}

/// Calage trouvé.
#[derive(Clone, Debug, PartialEq)]
pub struct CalageTraits {
    pub correction: Correction,
    /// Covariance de (tangage en degrés, hauteur en m).
    pub covariance: [[f64; 2]; 2],
    /// Écart (m) de chaque trait à sa place, du plus proche au plus lointain.
    pub ecarts: Vec<f64>,
    pub traits: usize,
    /// Distance (m) d'un trait au suivant, reconnue parmi [`PERIODES`].
    pub periode: f64,
}

/// Calage refusé.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefusCalage {
    PasAssezDeTraits,
    HorsDuSol,
    NeCollentPas,
    /// Plusieurs périodes expliquent les clics.
    PeriodeIndecise,
}

impl fmt::Display for RefusCalage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PasAssezDeTraits => write!(
                f,
                "Cliquez le début d'au moins {TRAITS_MIN} traits successifs."
            ),
            Self::HorsDuSol => write!(
                f,
                "Un clic ne touche pas le sol : cliquez sur la chaussée, sous l'horizon."
            ),
            Self::NeCollentPas => write!(
                f,
                "Les traits ne collent pas : cliquez le même bout de chaque trait, sans en sauter."
            ),
            Self::PeriodeIndecise => write!(
                f,
                "Pas encore assez de traits pour connaître leur espacement : cliquez le suivant."
            ),
        }
    }
}

impl std::error::Error for RefusCalage {}

/// Le problème à résoudre, quelle que soit la période : clics triés et sol de départ.
struct Probleme {
    depart: SolSimulation,
    clics: Vec<Direction>,
    /// Distance (m) du premier clic sur le sol de départ.
    premiere_distance: f64,
    /// Écarts-types a priori du tangage et de la hauteur.
    a_priori: [f64; 2],
}

/// Une période essayée.
struct Hypothese {
    periode: f64,
    /// Écart-type (m) de la position de chaque trait.
    sigmas: Vec<f64>,
}

/// Tangages balayés à hauteur inchangée, avec les points au sol des clics : les mêmes pour toutes les périodes.
type Balayage = Vec<([f64; 2], Vec<PointLocal>)>;

/// Correction ajustée et ses résidus.
struct Solution {
    x: [f64; 2],
    r: Residus,
}

/// Résidus d'une correction : les normalisés (traits puis les deux a priori) et les écarts des traits en mètres.
struct Residus {
    normalises: Vec<f64>,
    ecarts: Vec<f64>,
}

impl Residus {
    fn cout(&self) -> f64 {
        self.normalises.iter().map(|r| r * r).sum()
    }
}

/// Inverse d'une matrice 2 × 2 symétrique définie positive.
fn inverse(m: [[f64; 2]; 2]) -> Option<[[f64; 2]; 2]> {
    let det = m[0][0] * m[1][1] - m[0][1] * m[1][0];
    (det > 0.0).then(|| {
        [
            [m[1][1] / det, -m[0][1] / det],
            [-m[1][0] / det, m[0][0] / det],
        ]
    })
}

fn distance(a: PointLocal, b: PointLocal) -> f64 {
    (a.est - b.est).hypot(a.nord - b.nord)
}

impl Probleme {
    fn nouveau(sol: &SolSimulation, clics: &[Direction]) -> Option<Self> {
        let depart = sol.non_cale();
        let mut clics = clics.to_vec();
        clics.sort_by(|a, b| a.elevation.total_cmp(&b.elevation));
        let premier = depart.point_de_la_direction(*clics.first()?)?;
        let c = depart.covariance();
        Some(Self {
            premiere_distance: premier.est.hypot(premier.nord),
            a_priori: [c[0][0].sqrt().max(SIGMA_MIN), c[1][1].sqrt().max(SIGMA_MIN)],
            depart,
            clics,
        })
    }

    fn hypothese(&self, periode: f64) -> Hypothese {
        let sigmas = (0..self.clics.len())
            .map(|i| {
                let d = self.premiere_distance + i as f64 * periode;
                let pointage =
                    ERREUR_DE_POINTAGE.to_radians() * d * d / self.depart.hauteur_camera();
                SIGMA_PEINTURE.hypot(pointage)
            })
            .collect();
        Hypothese { periode, sigmas }
    }

    /// Points au sol des clics ; `None` si un rayon ne touche pas le sol.
    fn points(&self, x: [f64; 2]) -> Option<Vec<PointLocal>> {
        let sol = self.depart.corrige(Correction {
            tangage: x[0],
            hauteur: x[1],
        });
        self.clics
            .iter()
            .map(|&clic| sol.point_de_la_direction(clic))
            .collect()
    }

    /// Résidus des points au sol. La phase, linéaire, est la moyenne pondérée : les résidus sont recentrés à chaque
    /// fois.
    fn residus_des_points(&self, h: &Hypothese, points: &[PointLocal], x: [f64; 2]) -> Residus {
        let mut cumul = 0.0;
        let mut precedent = points[0];
        let positions: Vec<f64> = points
            .iter()
            .enumerate()
            .map(|(i, &p)| {
                cumul += distance(p, precedent);
                precedent = p;
                cumul - i as f64 * h.periode
            })
            .collect();
        let poids = || h.sigmas.iter().map(|s| 1.0 / (s * s));
        let phase = positions
            .iter()
            .zip(poids())
            .map(|(l, p)| l * p)
            .sum::<f64>()
            / poids().sum::<f64>();
        let ecarts: Vec<f64> = positions.iter().map(|l| l - phase).collect();
        let mut normalises: Vec<f64> = ecarts.iter().zip(&h.sigmas).map(|(e, s)| e / s).collect();
        normalises.extend([x[0] / self.a_priori[0], x[1] / self.a_priori[1]]);
        Residus { normalises, ecarts }
    }

    fn residus(&self, h: &Hypothese, x: [f64; 2]) -> Option<Residus> {
        Some(self.residus_des_points(h, &self.points(x)?, x))
    }

    fn balayage(&self) -> Balayage {
        let demi = (BALAYAGE_SIGMAS * self.a_priori[0]).max(BALAYAGE_MIN);
        let n = (demi / BALAYAGE_PAS).round() as i32;
        (-n..=n)
            .filter_map(|k| {
                let x = [f64::from(k) * BALAYAGE_PAS, 0.0];
                Some((x, self.points(x)?))
            })
            .collect()
    }

    /// Matrice normale JᵀJ et gradient Jᵀr en `x`, par dérivées centrées.
    fn normales(
        &self,
        h: &Hypothese,
        x: [f64; 2],
        r: &Residus,
    ) -> Option<([[f64; 2]; 2], [f64; 2])> {
        let mut j = [Vec::new(), Vec::new()];
        for k in 0..2 {
            let (mut plus, mut moins) = (x, x);
            plus[k] += DERIVEES[k];
            moins[k] -= DERIVEES[k];
            let (a, b) = (self.residus(h, plus)?, self.residus(h, moins)?);
            j[k] = a
                .normalises
                .iter()
                .zip(&b.normalises)
                .map(|(a, b)| (a - b) / (2.0 * DERIVEES[k]))
                .collect();
        }
        let produit = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f64>();
        let jtj = std::array::from_fn(|a| std::array::from_fn(|b| produit(&j[a], &j[b])));
        let jtr = std::array::from_fn(|a| produit(&j[a], &r.normalises));
        Some((jtj, jtr))
    }

    /// Pas de Gauss-Newton depuis `x`, divisé par deux tant qu'il augmente le coût ou perd un rayon.
    fn avancer(&self, h: &Hypothese, x: [f64; 2], r: &Residus) -> Option<([f64; 2], Residus)> {
        let (jtj, jtr) = self.normales(h, x, r)?;
        let inv = inverse(jtj)?;
        let mut pas: [f64; 2] = std::array::from_fn(|a| -(inv[a][0] * jtr[0] + inv[a][1] * jtr[1]));
        for _ in 0..DIVISIONS {
            if pas[0].abs().max(pas[1].abs()) < CONVERGENCE {
                break;
            }
            let essai = [x[0] + pas[0], x[1] + pas[1]];
            if let Some(nouveaux) = self.residus(h, essai)
                && nouveaux.cout() < r.cout()
            {
                return Some((essai, nouveaux));
            }
            pas = [pas[0] / 2.0, pas[1] / 2.0];
        }
        None
    }

    /// Ajustement depuis le meilleur tangage du balayage ; `None` si aucun ne garde tous les rayons au sol.
    fn ajuster(&self, h: &Hypothese, balayage: &Balayage) -> Option<Solution> {
        let (mut x, mut r) = balayage
            .iter()
            .map(|(x, points)| (*x, self.residus_des_points(h, points, *x)))
            .min_by(|a, b| a.1.cout().total_cmp(&b.1.cout()))?;
        for _ in 0..ITERATIONS {
            let Some((suivant, nouveaux)) = self.avancer(h, x, &r) else {
                break;
            };
            (x, r) = (suivant, nouveaux);
        }
        Some(Solution { x, r })
    }

    /// χ² réduit : n traits et 2 a priori, moins 3 inconnues (tangage, hauteur, phase).
    fn reduit(&self, s: &Solution) -> f64 {
        s.r.cout() / (self.clics.len() - 1) as f64
    }

    fn acceptable(&self, s: &Solution) -> bool {
        self.reduit(s).sqrt() <= RESIDU_MAX
    }

    /// Un ajustement par période, du meilleur au moins bon.
    fn essais(&self) -> Vec<(Hypothese, Solution)> {
        let balayage = self.balayage();
        let mut essais: Vec<_> = PERIODES
            .into_iter()
            .filter_map(|periode| {
                let h = self.hypothese(periode);
                let s = self.ajuster(&h, &balayage)?;
                Some((h, s))
            })
            .collect();
        essais.sort_by(|a, b| a.1.r.cout().total_cmp(&b.1.r.cout()));
        essais
    }

    /// Le premier des `essais` colle-t-il, et nettement mieux que le deuxième ? L'écart demandé grandit avec la dispersion
    /// des clics.
    fn departager(&self, essais: &[(Hypothese, Solution)]) -> Result<(), RefusCalage> {
        let (_, meilleur) = essais.first().ok_or(RefusCalage::HorsDuSol)?;
        if !self.acceptable(meilleur) {
            return Err(RefusCalage::NeCollentPas);
        }
        let ecart_demande = ECART_ENTRE_PERIODES * self.reduit(meilleur).max(1.0);
        match essais.get(1) {
            Some((_, autre)) if autre.r.cout() - meilleur.r.cout() < ecart_demande => {
                Err(RefusCalage::PeriodeIndecise)
            }
            _ => Ok(()),
        }
    }

    /// La période des traits et son ajustement. L'allure ne sert que si les clics hésitent : des clics clairs l'emportent.
    fn reconnaitre(&self, allure: Option<Allure>) -> Result<(Hypothese, Solution), RefusCalage> {
        let mut essais = self.essais();
        let mut verdict = self.departager(&essais);
        if let (Err(RefusCalage::PeriodeIndecise), Some(allure)) = (verdict, allure) {
            essais.retain(|(h, _)| allure.admet(h.periode));
            verdict = self.departager(&essais);
        }
        verdict?;
        essais.into_iter().next().ok_or(RefusCalage::HorsDuSol)
    }

    fn resoudre(&self, allure: Option<Allure>) -> Result<CalageTraits, RefusCalage> {
        let (h, s) = self.reconnaitre(allure)?;
        let (jtj, _) = self.normales(&h, s.x, &s.r).ok_or(RefusCalage::HorsDuSol)?;
        let inv = inverse(jtj).ok_or(RefusCalage::NeCollentPas)?;
        let facteur = self.reduit(&s).max(1.0);
        Ok(CalageTraits {
            correction: Correction {
                tangage: s.x[0],
                hauteur: s.x[1],
            },
            covariance: inv.map(|ligne| ligne.map(|v| v * facteur)),
            ecarts: s.r.ecarts,
            traits: self.clics.len(),
            periode: h.periode,
        })
    }
}

/// Cale le tangage et la hauteur sur les débuts (même bout) de traits successifs, donnés dans n'importe quel ordre, et
/// reconnaît leur espacement, aidé de l'`allure` de la ligne si les clics n'y suffisent pas. Part toujours du sol non calé.
pub fn caler_sur_les_traits(
    sol: &SolSimulation,
    clics: &[Direction],
    allure: Option<Allure>,
) -> Result<CalageTraits, RefusCalage> {
    if clics.len() < TRAITS_MIN {
        return Err(RefusCalage::PasAssezDeTraits);
    }
    Probleme::nouveau(sol, clics)
        .ok_or(RefusCalage::HorsDuSol)?
        .resoudre(allure)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::simulation::couloir::Couloir;
    use crate::simulation::courbe::Courbe;
    use crate::simulation::essais::{couloir, pose, sur_la_route, trajet};

    const TANGAGE: f64 = 0.8;
    const HAUTEUR: f64 = 0.05;

    fn relief(rayon: Option<f64>) -> Arc<Couloir> {
        couloir(trajet(rayon), |p| {
            50.0 + 0.03 * p.nord + 0.02 * p.est + 0.2 * (p.nord / 20.0).sin()
        })
    }

    /// Sol de départ et clics vus sur le sol vrai, sur une ligne à 3 m à gauche de l'axe.
    fn scene(rayon: Option<f64>, periode: f64, n: usize) -> (SolSimulation, Vec<Direction>) {
        let depart = SolSimulation::nouveau(pose(0.0, 0.3, -1.0, 2.0), Some(relief(rayon)));
        let vrai = depart.corrige(Correction {
            tangage: TANGAGE,
            hauteur: HAUTEUR,
        });
        let axe: Vec<_> = (0..30)
            .map(|k| sur_la_route(rayon, f64::from(k) * 5.0))
            .collect();
        let axe = Courbe::par(&axe).expect("axe");
        let ligne = Courbe::par(&axe.decalee(-3.0, 1.0)).expect("ligne");
        let clics = (0..n)
            .map(|i| {
                let p = ligne.point(7.0 + i as f64 * periode, 0.0);
                vrai.direction_du_point(p).expect("direction")
            })
            .collect();
        (depart, clics)
    }

    #[test]
    fn retrouve_le_tangage_et_la_hauteur() {
        for modulation in [Modulation::T1, Modulation::T2, Modulation::T3] {
            for rayon in [None, Some(150.0)] {
                let (sol, clics) = scene(rayon, modulation.periode(), 8);
                // Hauteur seulement supposée (σ 30 cm) : les traits la retrouvent, sans rappel vers la valeur de départ
                let mut supposee = *sol.pose();
                supposee.hauteur_sigma = 0.3;
                let sol = SolSimulation::nouveau(supposee, Some(relief(rayon)));
                let allure = Allure::TOUTES
                    .into_iter()
                    .find(|a| a.modulations().contains(&modulation));
                let calage = caler_sur_les_traits(&sol, &clics, allure).expect("calage");
                let c = calage.correction;
                assert!(
                    (c.tangage - TANGAGE).abs() < 0.03 && (c.hauteur - HAUTEUR).abs() < 0.01,
                    "{modulation:?} {rayon:?} : {c:?}"
                );
                assert_eq!(calage.traits, 8);
                assert_eq!(calage.periode, modulation.periode());
                assert!(sol.avec_calage(&calage).cale());
                // Un second calage repart du sol non calé
                let encore = caler_sur_les_traits(&sol.avec_calage(&calage), &clics, allure);
                assert_eq!(encore, Ok(calage));
            }
        }
    }

    #[test]
    fn clics_bruites_dans_l_incertitude() {
        for rayon in [None, Some(150.0)] {
            let (sol, mut clics) = scene(rayon, 6.5, 10);
            for (i, clic) in clics.iter_mut().enumerate() {
                clic.elevation += 0.05 * (i as f64 * 2.4 + 0.5).sin();
                clic.cap += 0.05 * (i as f64 * 1.7).cos();
            }
            let calage = caler_sur_les_traits(&sol, &clics, None).expect("calage");
            let (c, v) = (calage.correction, calage.covariance);
            assert!(
                (c.tangage - TANGAGE).abs() < 3.0 * v[0][0].sqrt(),
                "{c:?} {v:?}"
            );
            assert!(
                (c.hauteur - HAUTEUR).abs() < 3.0 * v[1][1].sqrt(),
                "{c:?} {v:?}"
            );
        }
    }

    #[test]
    fn un_trait_saute_ne_colle_pas() {
        let (sol, mut clics) = scene(None, 6.5, 9);
        clics.remove(3);
        assert_eq!(
            caler_sur_les_traits(&sol, &clics, None),
            Err(RefusCalage::NeCollentPas)
        );
    }

    /// Un trait T2 sur deux : l'espacement est celui de T1, et le calage reste juste.
    #[test]
    fn un_trait_sur_deux_donne_le_meme_calage() {
        let (sol, clics) = scene(None, 6.5, 12);
        let un_sur_deux: Vec<_> = clics.iter().copied().step_by(2).collect();
        let calage = caler_sur_les_traits(&sol, &un_sur_deux, None).expect("calage");
        assert_eq!(calage.periode, 13.0);
        assert!((calage.correction.tangage - TANGAGE).abs() < 0.03);
    }

    #[test]
    fn l_ordre_des_clics_est_indifferent() {
        let (sol, clics) = scene(None, 6.5, 6);
        let melanges: Vec<_> = [3, 0, 5, 1, 4, 2].iter().map(|&i| clics[i]).collect();
        assert_eq!(
            caler_sur_les_traits(&sol, &melanges, None),
            caler_sur_les_traits(&sol, &clics, None)
        );
    }

    #[test]
    fn refus_sans_assez_de_traits_ou_hors_du_sol() {
        let (sol, mut clics) = scene(None, 6.5, 4);
        assert_eq!(
            caler_sur_les_traits(&sol, &clics[..3], None),
            Err(RefusCalage::PasAssezDeTraits)
        );
        clics[0].elevation = 30.0;
        clics[1].elevation = 31.0;
        clics[2].elevation = 32.0;
        clics[3].elevation = 33.0;
        assert_eq!(
            caler_sur_les_traits(&sol, &clics, None),
            Err(RefusCalage::HorsDuSol)
        );
    }

    /// Route plate et droite, traits T2 relevés sur une photo (essai du 28/12/2026), caméra à 1,93 m : élévations
    /// brutes déduites des distances lues sans calage.
    fn clics_reels() -> Vec<Direction> {
        let lues = [
            6.0, 11.92, 16.94, 21.58, 25.98, 29.94, 33.46, 36.82, 40.18, 43.38, 46.2, 48.9, 51.44,
            54.2, 56.18, 58.18,
        ];
        lues.iter()
            .map(|y: &f64| Direction {
                cap: 0.0,
                elevation: -(1.93 / y).atan().to_degrees(),
            })
            .collect()
    }

    /// Sol plat de la route réelle, hauteur connue à `sigma` m près.
    fn sol_reel(sigma: f64) -> SolSimulation {
        let mut p = pose(0.0, 0.0, 0.0, 1.93);
        p.hauteur_sigma = sigma;
        SolSimulation::nouveau(p, None)
    }

    #[test]
    fn cas_reel_espacement_reconnu() {
        let clics = clics_reels();
        for sigma in [0.05, 0.1] {
            for n in [4, 5, 6, 10] {
                let calage =
                    caler_sur_les_traits(&sol_reel(sigma), &clics[..n], None).expect("calage");
                assert_eq!(calage.periode, 6.5, "σ {sigma}, {n} traits");
            }
        }
    }

    /// Hauteur seulement supposée : plutôt que de se tromper en silence, on demande l'allure de la ligne.
    #[test]
    fn cas_reel_hauteur_supposee_l_allure_tranche() {
        let (sol, clics) = (sol_reel(0.3), clics_reels());
        assert_eq!(
            caler_sur_les_traits(&sol, &clics[..10], None),
            Err(RefusCalage::PeriodeIndecise)
        );
        let calage =
            caler_sur_les_traits(&sol, &clics[..10], Some(Allure::VideEgal)).expect("calage");
        assert_eq!(calage.periode, 6.5);
    }

    #[test]
    fn des_clics_clairs_l_emportent_sur_l_allure() {
        let clics = clics_reels();
        let calage = caler_sur_les_traits(&sol_reel(0.05), &clics[..10], Some(Allure::VideLong))
            .expect("calage");
        assert_eq!(calage.periode, 6.5);
    }

    #[test]
    fn cas_reel_incertitude_honnete() {
        let clics = clics_reels();
        let mut pires = Vec::new();
        for sigma in [0.05, 0.1] {
            for n in [5, 6, 8, 10] {
                let sol = sol_reel(sigma);
                let calage = caler_sur_les_traits(&sol, &clics[..n], None).expect("calage");
                let cale = sol.avec_calage(&calage);
                let distance = |i: usize| {
                    let p = cale.point_de_la_direction(clics[i]).expect("sol");
                    p.est.hypot(p.nord)
                };
                let pire = (0..16)
                    .map(|i| {
                        let ecart = distance(i) - distance(0) - i as f64 * 6.5;
                        let relative = cale.erreur_relative(distance(i)).expect("erreur");
                        ecart.abs() / (distance(i) * relative)
                    })
                    .fold(0.0, f64::max);
                pires.push((sigma, n, pire));
            }
        }
        println!("pires rapports (σ hauteur, traits, rapport) : {pires:?}");
        assert!(pires.iter().all(|p| p.2 <= 2.0), "{pires:?}");
    }

    #[test]
    fn cas_reel_de_la_route_plate() {
        let clics = clics_reels();
        let sol = sol_reel(0.05);
        let calage = caler_sur_les_traits(&sol, &clics[..10], None).expect("calage");
        // Au loin, les distances lues sont trop courtes : la vraie visée est plus haute, l'avant est relevé
        assert!(
            (calage.correction.tangage - 0.83).abs() < 0.1,
            "{:?}",
            calage.correction
        );
        let distance = |s: &SolSimulation, i: usize| {
            let p = s.point_de_la_direction(clics[i]).expect("sol");
            p.est.hypot(p.nord)
        };
        // Écart du trait `i` à sa place, comptée depuis le premier
        let ecart = |s: &SolSimulation, i: usize| distance(s, i) - distance(s, 0) - i as f64 * 6.5;
        let cale = sol.avec_calage(&calage);
        for i in 0..16 {
            // Au-delà des 10 traits du calage, la hauteur laissée libre (σ 5 cm) coûte jusqu'à 4,7 m
            let tolerance = if i < 10 { 1.0 } else { 5.0 };
            assert!(
                ecart(&cale, i).abs() < tolerance,
                "trait {i} : {}",
                ecart(&cale, i)
            );
        }
        assert!(ecart(&sol, 15) < -30.0);
        // Hauteur connue à 5 mm : les 16 traits à moins de 3 m
        let sol = sol_reel(0.005);
        let calage = caler_sur_les_traits(&sol, &clics[..10], None).expect("calage");
        let cale = sol.avec_calage(&calage);
        for i in 0..16 {
            assert!(
                ecart(&cale, i).abs() < 3.0,
                "trait {i} : {}",
                ecart(&cale, i)
            );
        }
    }
}
