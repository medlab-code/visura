// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Découpage de l'intérieur d'un polygone en trapèzes à bases horizontales, pour le remplissage à l'écran.

type Sommet = [f32; 2];

/// Arête non horizontale, orientée vers les y croissants.
#[derive(Clone, Copy)]
struct Arete {
    haut: Sommet,
    bas: Sommet,
}

impl Arete {
    fn x_a(&self, y: f32) -> f32 {
        let part = (y - self.haut[1]) / (self.bas[1] - self.haut[1]);
        self.haut[0] + part * (self.bas[0] - self.haut[0])
    }
}

/// Découpe l'intérieur d'un polygone (règle pair-impair), limité à la bande [`y_min`, `y_max`], en trapèzes dont les
/// sommets sont donnés dans l'ordre haut gauche, haut droit, bas droit, bas gauche (y croissant vers le bas).
///
/// Les anneaux sont fermés ou non. Leurs arêtes ne doivent pas se croiser.
pub fn trapezes(anneaux: &[Vec<Sommet>], y_min: f32, y_max: f32) -> Vec<[Sommet; 4]> {
    let mut resultat = Vec::new();
    if !(y_min.is_finite() && y_max.is_finite() && y_min < y_max) {
        return resultat;
    }
    let mut aretes = aretes_dans_la_bande(anneaux, y_min, y_max);
    aretes.sort_by(|a, b| a.haut[1].total_cmp(&b.haut[1]));
    let ordonnees = ordonnees_de_coupe(&aretes, y_min, y_max);

    let mut a_venir = aretes.into_iter().peekable();
    let mut actives: Vec<Arete> = Vec::new();
    for bande in ordonnees.windows(2) {
        let (y0, y1) = (bande[0], bande[1]);
        actives.retain(|a| a.bas[1] > y0);
        while let Some(arete) = a_venir.next_if(|a| a.haut[1] <= y0) {
            actives.push(arete);
        }
        let milieu = 0.5 * (y0 + y1);
        actives.sort_by(|a, b| a.x_a(milieu).total_cmp(&b.x_a(milieu)));
        ajouter_trapezes(&actives, y0, y1, &mut resultat);
    }
    resultat
}

/// Arêtes non horizontales qui traversent la bande ; les sommets non finis sont écartés de leur anneau.
fn aretes_dans_la_bande(anneaux: &[Vec<Sommet>], y_min: f32, y_max: f32) -> Vec<Arete> {
    let mut aretes = Vec::new();
    for anneau in anneaux {
        let sommets: Vec<Sommet> = anneau
            .iter()
            .copied()
            .filter(|s| s[0].is_finite() && s[1].is_finite())
            .collect();
        for (i, &a) in sommets.iter().enumerate() {
            let b = sommets[(i + 1) % sommets.len()];
            let (haut, bas) = if a[1] < b[1] { (a, b) } else { (b, a) };
            if haut[1] < bas[1] && bas[1] > y_min && haut[1] < y_max {
                aretes.push(Arete { haut, bas });
            }
        }
    }
    aretes
}

/// Ordonnées distinctes et croissantes des extrémités d'arêtes, ramenées dans la bande, bornes comprises.
fn ordonnees_de_coupe(aretes: &[Arete], y_min: f32, y_max: f32) -> Vec<f32> {
    let mut ordonnees: Vec<f32> = aretes
        .iter()
        .flat_map(|a| [a.haut[1], a.bas[1]])
        .map(|y| y.clamp(y_min, y_max))
        .chain([y_min, y_max])
        .collect();
    ordonnees.sort_by(f32::total_cmp);
    ordonnees.dedup();
    ordonnees
}

/// Prend les arêtes actives, triées de gauche à droite, deux à deux.
fn ajouter_trapezes(actives: &[Arete], y0: f32, y1: f32, resultat: &mut Vec<[Sommet; 4]>) {
    for &[gauche, droite] in actives.as_chunks::<2>().0 {
        let (haut_g, haut_d) = (gauche.x_a(y0), droite.x_a(y0));
        let (bas_g, bas_d) = (gauche.x_a(y1), droite.x_a(y1));
        if haut_d > haut_g || bas_d > bas_g {
            resultat.push([[haut_g, y0], [haut_d, y0], [bas_d, y1], [bas_g, y1]]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn carre(x: f32, y: f32, cote: f32) -> Vec<Sommet> {
        vec![[x, y], [x + cote, y], [x + cote, y + cote], [x, y + cote]]
    }

    fn en_l() -> Vec<Sommet> {
        vec![
            [0.0, 0.0],
            [2.0, 0.0],
            [2.0, 1.0],
            [1.0, 1.0],
            [1.0, 2.0],
            [0.0, 2.0],
            [0.0, 0.0],
        ]
    }

    fn aire(trapezes: &[[Sommet; 4]]) -> f32 {
        trapezes
            .iter()
            .map(|[hg, hd, bd, bg]| 0.5 * (hd[0] - hg[0] + bd[0] - bg[0]) * (bg[1] - hg[1]))
            .sum()
    }

    fn contient([hg, hd, bd, bg]: &[Sommet; 4], [x, y]: Sommet) -> bool {
        if y < hg[1] || y > bg[1] {
            return false;
        }
        let part = (y - hg[1]) / (bg[1] - hg[1]);
        x >= hg[0] + part * (bg[0] - hg[0]) && x <= hd[0] + part * (bd[0] - hd[0])
    }

    #[test]
    fn aire_carre_concave_et_troue() {
        let aire_de = |anneaux: &[Vec<Sommet>]| aire(&trapezes(anneaux, -10.0, 10.0));
        assert!((aire_de(&[carre(0.0, 0.0, 2.0)]) - 4.0).abs() < 1e-5);
        assert!((aire_de(&[en_l()]) - 3.0).abs() < 1e-5);
        let troue = [carre(0.0, 0.0, 4.0), carre(1.0, 1.0, 2.0)];
        assert!((aire_de(&troue) - 12.0).abs() < 1e-5);
    }

    #[test]
    fn carre_coupe_par_la_bande() {
        let t = trapezes(&[carre(0.0, 0.0, 2.0)], 0.5, 1.5);
        assert_eq!(t, [[[0.0, 0.5], [2.0, 0.5], [2.0, 1.5], [0.0, 1.5]]]);
    }

    #[test]
    fn creux_du_l_non_rempli() {
        let t = trapezes(&[en_l()], 0.0, 2.0);
        assert!(t.iter().any(|q| contient(q, [0.5, 1.5])));
        assert!(!t.iter().any(|q| contient(q, [1.5, 1.5])));
    }

    #[test]
    fn anneau_degenere_vide() {
        let degeneres = [
            vec![],
            vec![[1.0, 1.0]],
            vec![[0.0, 0.0], [2.0, 2.0]],
            vec![[0.0, 1.0], [1.0, 1.0], [2.0, 1.0]],
            vec![[f32::NAN, 0.0], [1.0, f32::INFINITY]],
        ];
        for anneau in degeneres {
            assert!(trapezes(&[anneau], -10.0, 10.0).is_empty());
        }
    }
}
