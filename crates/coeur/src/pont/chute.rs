// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Hauteur de chute d'un pont d'après le nuage LiDAR HD : la plus grande différence entre le tablier (points classés pont)
//! et le sol ou l'eau dessous ou à côté, sur toute la longueur du pont. Ni GPS ni hauteur de caméra n'y entrent.
//!
//! Porté de `web-measures` (`src/nuage.js::bridgeHeight`), qui part de la photo et réunit deux ponts voisins : à
//! Vandenesse-en-Auxois, ceux du canal et de la rivière, à 9 m l'un de l'autre, avaient la même chute. Repère : Lambert 93 et altitude IGN69, ceux du nuage.

use std::collections::{HashMap, HashSet};

use crate::profil::projeter;
use crate::repere::PointLocal;

/// Classes LAS lues : sol, eau et pont.
pub const CLASSES: [u8; 3] = [SOL, EAU, PONT];
const SOL: u8 = 2;
const EAU: u8 = 9;
const PONT: u8 = 17;

/// Côté des cases du tablier et du dessous (m).
const CASE: f64 = 2.0;
/// Points classés pont au moins dans une case du tablier.
const POINTS_PAR_CASE: usize = 3;
/// Cases au moins d'un tablier : en deçà, des points isolés mal classés.
const CASES_MIN: usize = 4;
/// Le tablier se cherche à cette distance de la ligne du pont (m), puis de proche en proche.
const PORTEE_DE_LA_LIGNE: f64 = 5.0;
/// Le dessous est cherché jusqu'à cette distance du tablier (m). Le site va à 10 m, ce qui compte la descente du ruisseau
/// ou un fossé voisin : au Pont de la Planche (D10E), 3,0 m au lieu de 2,45 m sous le pont.
pub const PORTEE_DU_DESSOUS: f64 = 5.0;
/// Cases du tablier encore reliées à cette distance (m) : le laser laisse parfois un trou de 8 m au milieu d'un pont.
const LIEN: f64 = 12.0;

/// Marge à lire autour du tablier (m).
pub const MARGE_DE_LECTURE: f64 = PORTEE_DU_DESSOUS + 2.0 * CASE;

/// Point du nuage : est, nord, altitude, intensité, classe, nombre de retours.
type Point = [f64; 6];
type Case = (i64, i64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dessous {
    Sol,
    /// Niveau le jour du relevé, et non le fond.
    Eau,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chute {
    /// Mètres, du tablier au point le plus bas.
    pub hauteur: f64,
    pub dessous: Dessous,
}

/// Tablier lu dans le nuage.
#[derive(Clone, Debug, PartialEq)]
pub struct Tablier {
    /// Centres de ses cases (m) : le nuage est à lire jusqu'à [`MARGE_DE_LECTURE`] autour d'eux.
    pub cases: Vec<[f64; 2]>,
    /// Points classés pont de ces cases : est, nord, altitude.
    pub points: Vec<[f64; 3]>,
    /// La plus grande chute ; `None` si rien n'est lu dessous.
    pub chute: Option<Chute>,
}

/// Tablier du pont fait de `lignes` et sa hauteur de chute ; `None` sans points classés pont près d'elles. Les cases plus
/// proches des `voisins`, les autres ponts, sont à eux.
pub fn mesurer(
    points: &[Point],
    lignes: &[Vec<PointLocal>],
    voisins: &[Vec<PointLocal>],
) -> Option<Tablier> {
    let hauteurs = altitudes_du_pont(points);
    let cases = tablier_du_pont(&hauteurs, lignes, voisins)?;
    let dessous = altitudes_du_dessous(points);
    let chute = chute_maximale(&sans_le_bord(&cases), &hauteurs, &dessous);
    let points = points
        .iter()
        .filter(|p| p[4] == f64::from(PONT) && cases.contains(&case_de(p)))
        .map(|p| [p[0], p[1], p[2]])
        .collect();
    let mut centres: Vec<[f64; 2]> = cases.into_iter().map(centre).collect();
    centres.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    Some(Tablier {
        cases: centres,
        points,
        chute,
    })
}

/// Altitude médiane des points classés pont, par case.
fn altitudes_du_pont(points: &[Point]) -> HashMap<Case, f64> {
    par_case(points, PONT)
        .into_iter()
        .filter(|(_, z)| z.len() >= POINTS_PAR_CASE)
        .map(|(case, z)| (case, mediane(z)))
        .collect()
}

/// Cases du tablier : celles qui touchent les `lignes` du pont, et celles qui leur sont reliées.
fn tablier_du_pont(
    hauteurs: &HashMap<Case, f64>,
    lignes: &[Vec<PointLocal>],
    voisins: &[Vec<PointLocal>],
) -> Option<HashSet<Case>> {
    let au_pont: HashMap<Case, f64> = hauteurs
        .keys()
        .map(|case| (*case, ecart_aux_lignes(*case, lignes)))
        .filter(|(case, ecart)| *ecart <= ecart_aux_lignes(*case, voisins))
        .collect();
    let mut a_suivre: Vec<Case> = au_pont
        .iter()
        .filter(|(_, ecart)| **ecart <= PORTEE_DE_LA_LIGNE)
        .map(|(case, _)| *case)
        .collect();
    let mut cases: HashSet<Case> = a_suivre.iter().copied().collect();
    let liens = cases_a_moins_de(LIEN);
    while let Some((i, j)) = a_suivre.pop() {
        for (di, dj) in &liens {
            let voisine = (i + di, j + dj);
            if au_pont.contains_key(&voisine) && cases.insert(voisine) {
                a_suivre.push(voisine);
            }
        }
    }
    (cases.len() >= CASES_MIN).then_some(cases)
}

/// Distance du centre de la case à la plus proche des lignes ; infinie sans ligne.
fn ecart_aux_lignes(case: Case, lignes: &[Vec<PointLocal>]) -> f64 {
    let [est, nord] = centre(case);
    lignes
        .iter()
        .map(|ligne| projeter(ligne, PointLocal { est, nord }).0)
        .fold(f64::INFINITY, f64::min)
}

/// Le tablier sans sa rangée de bord (parapets, flancs) ; tel quel s'il n'a que des bords.
fn sans_le_bord(cases: &HashSet<Case>) -> Vec<Case> {
    let entouree =
        |&(i, j): &Case| (-1..=1).all(|di| (-1..=1).all(|dj| cases.contains(&(i + di, j + dj))));
    let interieur: Vec<Case> = cases.iter().copied().filter(entouree).collect();
    if interieur.is_empty() {
        cases.iter().copied().collect()
    } else {
        interieur
    }
}

/// Altitude du sol (deuxième point le plus bas : le premier peut être aberrant) ou de l'eau si elle est plus basse.
fn altitudes_du_dessous(points: &[Point]) -> HashMap<Case, (f64, Dessous)> {
    let mut dessous: HashMap<Case, (f64, Dessous)> = par_case(points, SOL)
        .into_iter()
        .filter(|(_, z)| z.len() >= 2)
        .map(|(case, mut z)| {
            z.sort_by(f64::total_cmp);
            (case, (z[1], Dessous::Sol))
        })
        .collect();
    for (case, z) in par_case(points, EAU) {
        let eau = mediane(z);
        if dessous.get(&case).is_none_or(|(sol, _)| eau < *sol) {
            dessous.insert(case, (eau, Dessous::Eau));
        }
    }
    dessous
}

/// La plus grande différence entre une case du tablier et ce qui est sous elle ou à portée.
fn chute_maximale(
    tablier: &[Case],
    hauteurs: &HashMap<Case, f64>,
    dessous: &HashMap<Case, (f64, Dessous)>,
) -> Option<Chute> {
    // Portée comptée depuis la case gardée, à une rangée du bord du tablier
    let alentour = cases_a_moins_de(PORTEE_DU_DESSOUS + CASE);
    tablier
        .iter()
        .flat_map(|case| {
            let haut = hauteurs[case];
            alentour.iter().filter_map(move |(di, dj)| {
                let (bas, nature) = dessous.get(&(case.0 + di, case.1 + dj))?;
                Some(Chute {
                    hauteur: haut - bas,
                    dessous: *nature,
                })
            })
        })
        .max_by(|a, b| a.hauteur.total_cmp(&b.hauteur))
}

fn case_de(point: &Point) -> Case {
    let [i, j] = [point[0], point[1]].map(|v| (v / CASE).floor() as i64);
    (i, j)
}

fn par_case(points: &[Point], classe: u8) -> HashMap<Case, Vec<f64>> {
    let mut cases: HashMap<Case, Vec<f64>> = HashMap::new();
    for point in points.iter().filter(|p| p[4] == f64::from(classe)) {
        cases.entry(case_de(point)).or_default().push(point[2]);
    }
    cases
}

/// Décalages des cases dont le centre est à `portee` mètres au plus.
fn cases_a_moins_de(portee: f64) -> Vec<Case> {
    let rangees = (portee / CASE).ceil() as i64;
    (-rangees..=rangees)
        .flat_map(|i| (-rangees..=rangees).map(move |j| (i, j)))
        .filter(|&(i, j)| (i as f64).hypot(j as f64) * CASE <= portee)
        .collect()
}

fn centre((i, j): Case) -> [f64; 2] {
    [(i as f64 + 0.5) * CASE, (j as f64 + 0.5) * CASE]
}

/// Médiane haute, comme le site.
fn mediane(mut valeurs: Vec<f64>) -> f64 {
    valeurs.sort_by(f64::total_cmp);
    valeurs[valeurs.len() / 2]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Points d'une classe, tous les 50 cm, sur un rectangle [est, est] × [nord, nord], à l'altitude `z(est, nord)`.
    fn nappe(classe: u8, est: [f64; 2], nord: [f64; 2], z: impl Fn(f64, f64) -> f64) -> Vec<Point> {
        let pas = |[de, a]: [f64; 2]| {
            (0..((a - de) / 0.5) as usize).map(move |k| de + 0.25 + 0.5 * k as f64)
        };
        pas(est)
            .flat_map(|e| pas(nord).map(move |n| (e, n)))
            .map(|(e, n)| [e, n, z(e, n), 100.0, f64::from(classe), 1.0])
            .collect()
    }

    /// Pont de 40 m vers le nord et de 8 m de large, tablier à 100 m, au-dessus d'un terrain à `sol` m.
    fn pont(sol: f64) -> Vec<Point> {
        let mut points = nappe(PONT, [0.0, 8.0], [0.0, 40.0], |_, _| 100.0);
        points.extend(nappe(SOL, [-10.0, 18.0], [0.0, 40.0], |_, _| sol));
        points
    }

    fn chute(points: &[Point]) -> Option<Chute> {
        mesurer(points, &[axe(0.0, 40.0)], &[])
            .expect("tablier")
            .chute
    }

    /// Ligne de la BD TOPO, au milieu d'un tablier de 8 m vers le nord.
    fn axe(de: f64, a: f64) -> Vec<PointLocal> {
        [de, a].map(|nord| PointLocal { est: 4.0, nord }).to_vec()
    }

    /// Vandenesse-en-Auxois, D977BIS : le pont du canal est à 9 m de celui de la rivière.
    #[test]
    fn deux_ponts_qui_se_suivent_ont_chacun_leur_chute() {
        let mut points = nappe(PONT, [0.0, 8.0], [0.0, 20.0], |_, _| 100.0);
        points.extend(nappe(PONT, [0.0, 8.0], [30.0, 40.0], |_, _| 100.0));
        points.extend(nappe(SOL, [-10.0, 18.0], [0.0, 20.0], |_, _| 95.0));
        points.extend(nappe(SOL, [-10.0, 18.0], [30.0, 40.0], |_, _| 96.0));
        let (riviere, canal) = ([axe(0.0, 20.0)], [axe(30.0, 40.0)]);
        let hauteur = |pont: &[Vec<PointLocal>], voisin: &[Vec<PointLocal>]| {
            let tablier = mesurer(&points, pont, voisin).unwrap();
            tablier.chute.unwrap().hauteur
        };
        assert_eq!(hauteur(&riviere, &canal), 5.0);
        assert_eq!(hauteur(&canal, &riviere), 4.0);
    }

    #[test]
    fn la_chute_va_du_tablier_au_point_le_plus_bas_dessous_ou_a_cote() {
        let mut points = pont(95.0);
        assert_eq!(chute(&points).unwrap().hauteur, 5.0);
        // Un fossé à 2 m du bord compte ; à plus de 5 m, non.
        points.extend(nappe(SOL, [10.0, 12.0], [10.0, 12.0], |_, _| 93.0));
        points.extend(nappe(SOL, [16.0, 18.0], [10.0, 12.0], |_, _| 80.0));
        let trouvee = chute(&points).unwrap();
        assert_eq!((trouvee.hauteur, trouvee.dessous), (7.0, Dessous::Sol));
    }

    #[test]
    fn l_eau_plus_basse_que_la_berge_est_dite() {
        let mut points = pont(95.0);
        points.extend(nappe(EAU, [-10.0, 18.0], [16.0, 24.0], |_, _| 92.5));
        let trouvee = chute(&points).unwrap();
        assert_eq!((trouvee.hauteur, trouvee.dessous), (7.5, Dessous::Eau));
    }

    #[test]
    fn ni_parapet_ni_point_aberrant_ne_changent_la_chute() {
        let mut points = pont(95.0);
        // Parapets : la rangée de bord du tablier, 1 m plus haut.
        points.retain(|p| p[4] != f64::from(PONT));
        points.extend(nappe(PONT, [0.0, 8.0], [0.0, 40.0], |e, _| {
            if (2.0..6.0).contains(&e) {
                100.0
            } else {
                101.0
            }
        }));
        points.push([5.0, 21.0, 60.0, 100.0, f64::from(SOL), 1.0]);
        assert_eq!(chute(&points).unwrap().hauteur, 5.0);
    }

    #[test]
    fn un_pont_bombe_est_mesure_case_par_case_sur_toute_sa_longueur() {
        let mut points = nappe(PONT, [0.0, 8.0], [0.0, 80.0], |_, n| 100.0 + 0.05 * n);
        points.extend(nappe(SOL, [0.0, 8.0], [0.0, 80.0], |_, n| 95.0 + 0.05 * n));
        // Un trou de 8 m sans point classé pont ne coupe pas le tablier.
        points.retain(|p| p[4] != f64::from(PONT) || !(40.0..48.0).contains(&p[1]));
        // La ligne s'arrête à mi-pont : le tablier est suivi jusqu'au bout.
        let tablier = mesurer(&points, &[axe(0.0, 38.0)], &[]).unwrap();
        assert!(tablier.cases.iter().any(|case| case[1] > 78.0));
        // 5 m sous chaque case, et 7 m de pente à 5 % à portée au plus.
        assert!((5.0..=5.4).contains(&tablier.chute.unwrap().hauteur));
    }

    #[test]
    fn sans_tablier_pres_de_la_ligne_ou_sans_rien_dessous() {
        assert_eq!(mesurer(&pont(95.0), &[axe(60.0, 80.0)], &[]), None);
        let tablier_seul = nappe(PONT, [0.0, 8.0], [0.0, 40.0], |_, _| 100.0);
        assert_eq!(chute(&tablier_seul), None);
        let isoles = nappe(PONT, [0.0, 2.0], [0.0, 4.0], |_, _| 100.0);
        assert_eq!(mesurer(&isoles, &[axe(0.0, 4.0)], &[]), None);
    }
}
