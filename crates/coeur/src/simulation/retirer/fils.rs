// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Partage de travaux indépendants entre fils (`std::thread::scope`). Chaque travail écrit dans sa propre tranche :
//! le résultat ne dépend ni du nombre de fils ni de l'ordre de passage.

use std::sync::{Mutex, PoisonError};

/// Fait `faire` sur chaque travail, avec `fils` fils au plus, celui de l'appelant compris. Les fils puisent dans une
/// file commune : un découpage fixe laisserait des fils oisifs, le trou n'occupant qu'une partie de l'image.
pub(super) fn repartir<I>(fils: usize, travaux: I, faire: impl Fn(I::Item) + Sync)
where
    I: Iterator + Send,
    I::Item: Send,
{
    if fils <= 1 {
        travaux.for_each(faire);
        return;
    }
    let file = Mutex::new(travaux);
    // Le verrou est rendu au retour de `suivant`, avant de commencer le travail.
    let suivant = || file.lock().unwrap_or_else(PoisonError::into_inner).next();
    let travailler = || {
        while let Some(travail) = suivant() {
            faire(travail);
        }
    };
    std::thread::scope(|s| {
        for _ in 1..fils {
            s.spawn(travailler);
        }
        travailler();
    });
}
