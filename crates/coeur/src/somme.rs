// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Somme de flottants comme le `sum` de Python (depuis la version 3.12).

/// Somme des valeurs avec la compensation de Neumaier (variante de Kahan-Babuška), comme `sum` de Python 3.12 et
/// suivants : les erreurs d'arrondi des additions sont cumulées à part puis ajoutées à la fin. Une somme naïve
/// diffère de celle de Python au dernier chiffre, ce qui s'amplifie quand les visées sont presque parallèles.
pub(crate) fn somme(valeurs: impl IntoIterator<Item = f64>) -> f64 {
    let mut valeurs = valeurs.into_iter();
    let Some(mut total) = valeurs.next() else {
        return 0.0;
    };
    let mut compensation = 0.0;
    for x in valeurs {
        let t = total + x;
        if total.abs() >= x.abs() {
            compensation += (total - t) + x;
        } else {
            compensation += (x - t) + total;
        }
        total = t;
    }
    if compensation != 0.0 && compensation.is_finite() {
        total += compensation;
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compensation_des_arrondis() {
        // Une somme naïve donne 0 ; la valeur exacte est 2
        assert_eq!(somme([1.0, 1e100, 1.0, -1e100]), 2.0);
        assert_eq!(somme([0.1; 10]), 1.0);
        assert_eq!(somme([]), 0.0);
        assert_eq!(somme([3.5]), 3.5);
    }
}
