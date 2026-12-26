// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Petits outils : résolution d'un système linéaire, médiane, calcul en parallèle.

/// Résout `a x = b` (`a` carrée de `n` lignes, rangée par lignes) par élimination de Gauss à pivot partiel, ou `None` si
/// le pivot est trop petit (matrice singulière) ou si une valeur n'est pas finie.
pub fn resoudre(mut a: Vec<f64>, mut b: Vec<f64>) -> Option<Vec<f64>> {
    let n = b.len();
    for colonne in 0..n {
        let pivot = (colonne..n).max_by(|&p, &q| {
            a[p * n + colonne]
                .abs()
                .total_cmp(&a[q * n + colonne].abs())
        })?;
        let valeur = a[pivot * n + colonne];
        if !valeur.is_finite() || valeur.abs() < 1e-12 {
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
    b.iter().all(|x| x.is_finite()).then_some(b)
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
    fn refuse_une_valeur_non_finie() {
        assert!(resoudre(vec![1.0, 0.0, f64::NAN, 1.0], vec![1.0, 2.0]).is_none());
        assert!(resoudre(vec![1.0, 0.0, 0.0, 1.0], vec![1.0, f64::NAN]).is_none());
        assert!(resoudre(vec![f64::INFINITY], vec![1.0]).is_none());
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
}
