// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Les deux médianes du projet : elles ne diffèrent que sur un nombre pair de valeurs.

/// Médiane usuelle, comme `statistics.median` de Python : moyenne des deux valeurs du milieu si le nombre est pair.
/// `None` sans valeur.
pub(crate) fn mediane(valeurs: impl IntoIterator<Item = f64>) -> Option<f64> {
    let triees = triees(valeurs);
    let milieu = triees.len() / 2;
    let haute = triees.get(milieu).copied()?;
    Some(if triees.len() % 2 == 1 {
        haute
    } else {
        (triees[milieu - 1] + haute) / 2.0
    })
}

/// Médiane haute, celle du site : toujours une des valeurs, la plus haute des deux du milieu si le nombre est pair.
/// `None` sans valeur.
pub(crate) fn mediane_haute(valeurs: impl IntoIterator<Item = f64>) -> Option<f64> {
    let triees = triees(valeurs);
    triees.get(triees.len() / 2).copied()
}

/// Médiane usuelle d'une tranche `f32` (moyenne des deux valeurs du milieu si le nombre est pair), en place en `O(n)`.
/// `None` sans valeur.
pub(crate) fn mediane_f32(valeurs: &mut [f32]) -> Option<f32> {
    let n = valeurs.len();
    if n == 0 {
        return None;
    }
    let milieu = n / 2;
    let haut = *valeurs.select_nth_unstable_by(milieu, f32::total_cmp).1;
    Some(if n % 2 == 1 {
        haut
    } else {
        let bas = valeurs[..milieu]
            .iter()
            .copied()
            .max_by(f32::total_cmp)
            .unwrap_or(haut);
        (bas + haut) / 2.0
    })
}

fn triees(valeurs: impl IntoIterator<Item = f64>) -> Vec<f64> {
    let mut triees: Vec<f64> = valeurs.into_iter().collect();
    triees.sort_by(f64::total_cmp);
    triees
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn les_deux_medianes_ne_different_que_sur_un_nombre_pair() {
        assert_eq!(mediane([3.0, 1.0, 2.0]), Some(2.0));
        assert_eq!(mediane_haute([3.0, 1.0, 2.0]), Some(2.0));
        assert_eq!(mediane([4.0, 1.0, 2.0, 3.0]), Some(2.5));
        assert_eq!(mediane_haute([4.0, 1.0, 2.0, 3.0]), Some(3.0));
        assert_eq!(mediane([]), None);
        assert_eq!(mediane_haute([]), None);
    }

    #[test]
    fn mediane_f32_couvre_impair_pair_et_vide() {
        assert_eq!(mediane_f32(&mut [3.0, 1.0, 2.0]), Some(2.0));
        assert_eq!(mediane_f32(&mut [4.0, 1.0, 2.0, 3.0]), Some(2.5));
        assert_eq!(mediane_f32(&mut []), None);
    }
}
