// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Petits outils : résolution d'un système linéaire, médiane, calcul en parallèle.

/// Résout `a x = b` (`a` carrée de `n` lignes, rangée par lignes) par élimination de Gauss à pivot partiel, ou `None` si
/// le pivot est trop petit (matrice singulière).
pub fn resoudre(mut a: Vec<f64>, mut b: Vec<f64>) -> Option<Vec<f64>> {
    let n = b.len();
    for colonne in 0..n {
        let pivot = (colonne..n).max_by(|&p, &q| {
            a[p * n + colonne]
                .abs()
                .total_cmp(&a[q * n + colonne].abs())
        })?;
        if a[pivot * n + colonne].abs() < 1e-12 {
            return None;
        }
        for k in 0..n {
            a.swap(colonne * n + k, pivot * n + k);
        }
        b.swap(colonne, pivot);
        for ligne in colonne + 1..n {
            let facteur = a[ligne * n + colonne] / a[colonne * n + colonne];
            for k in colonne..n {
                a[ligne * n + k] -= facteur * a[colonne * n + k];
            }
            b[ligne] -= facteur * b[colonne];
        }
    }
    for ligne in (0..n).rev() {
        let reste: f64 = (ligne + 1..n).map(|k| a[ligne * n + k] * b[k]).sum();
        b[ligne] = (b[ligne] - reste) / a[ligne * n + ligne];
    }
    Some(b)
}

/// Médiane d'une suite non vide (moyenne des deux valeurs du milieu si le nombre est pair), `None` si elle est vide.
pub fn mediane(valeurs: impl IntoIterator<Item = f64>) -> Option<f64> {
    let mut triees: Vec<f64> = valeurs.into_iter().collect();
    if triees.is_empty() {
        return None;
    }
    triees.sort_by(f64::total_cmp);
    let milieu = triees.len() / 2;
    Some(if triees.len() % 2 == 1 {
        triees[milieu]
    } else {
        (triees[milieu - 1] + triees[milieu]) / 2.0
    })
}

/// Applique `f` à chaque élément de `elements`, chacun dans son fil, et rend les résultats dans l'ordre.
pub fn en_parallele<T: Sync, R: Send>(elements: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    std::thread::scope(|portee| {
        let fils: Vec<_> = elements.iter().map(|e| portee.spawn(|| f(e))).collect();
        fils.into_iter()
            .map(|fil| {
                fil.join()
                    .unwrap_or_else(|panique| std::panic::resume_unwind(panique))
            })
            .collect()
    })
}

/// Calcule `f` et `g` en même temps, chacun dans son fil.
pub fn en_meme_temps<A: Send, B: Send>(
    f: impl FnOnce() -> A + Send,
    g: impl FnOnce() -> B + Send,
) -> (A, B) {
    std::thread::scope(|portee| {
        let fil = portee.spawn(f);
        let b = g();
        let a = fil
            .join()
            .unwrap_or_else(|panique| std::panic::resume_unwind(panique));
        (a, b)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resout_un_systeme_qui_demande_un_pivot() {
        // 0 x + 2 y = 4 ; 3 x + y = 5 : x = 1, y = 2
        let x = resoudre(vec![0.0, 2.0, 3.0, 1.0], vec![4.0, 5.0]).unwrap();
        assert!((x[0] - 1.0).abs() < 1e-12 && (x[1] - 2.0).abs() < 1e-12);
    }

    #[test]
    fn refuse_une_matrice_singuliere() {
        assert!(resoudre(vec![1.0, 2.0, 2.0, 4.0], vec![1.0, 2.0]).is_none());
    }

    #[test]
    fn le_calcul_en_parallele_garde_l_ordre() {
        let carres = en_parallele(&[3, 1, 2], |x| x * x);
        assert_eq!(carres, vec![9, 1, 4]);
    }

    #[test]
    fn deux_calculs_en_meme_temps() {
        assert_eq!(
            en_meme_temps(|| 2 + 3, || "a".repeat(2)),
            (5, "aa".to_owned())
        );
    }

    #[test]
    fn mediane_impaire_paire_et_vide() {
        assert_eq!(mediane([3.0, 1.0, 2.0]), Some(2.0));
        assert_eq!(mediane([4.0, 1.0, 2.0, 3.0]), Some(2.5));
        assert_eq!(mediane([]), None);
    }
}
