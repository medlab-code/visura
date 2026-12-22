// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Résultat d'une mesure prêt à afficher : la valeur, que l'on met en avant, et ce qui la précise.

use interface::theme::nombre;

#[derive(Clone, Debug, PartialEq)]
pub struct ValeurMesuree {
    /// « 6,42 m ».
    pub valeur: String,
    /// « ± 0,38 m », ou une autre précision.
    pub precision: String,
}

impl ValeurMesuree {
    /// Valeur et incertitude en mètres.
    pub fn en_metres(metres: f64, incertitude: f64) -> Self {
        Self {
            valeur: format!("{} m", nombre(metres, 2)),
            precision: format!("± {} m", nombre(incertitude, 2)),
        }
    }

    /// Valeur en mètres sans incertitude, et la raison.
    pub fn sans_incertitude(metres: f64, raison: &str) -> Self {
        Self {
            valeur: format!("{} m", nombre(metres, 2)),
            precision: format!("({raison})"),
        }
    }

    /// « 6,42 m ± 0,38 m ».
    pub fn texte(&self) -> String {
        format!("{} {}", self.valeur, self.precision)
    }
}
