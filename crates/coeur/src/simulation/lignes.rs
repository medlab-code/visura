// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Types de lignes de marquage longitudinal.

use serde::{Deserialize, Serialize};

use crate::simulation::traits::Modulation;

/// Trait et période (m) de la modulation T4 (IISR 7e partie, § B).
const MOTIF_T4: (f64, f64) = (39.0, 52.0);

/// Type d'une ligne : continue ou modulation d'une ligne discontinue.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TypeLigne {
    Continue,
    T1,
    /// T'1.
    T1Court,
    T2,
    T3,
    T4,
}

impl TypeLigne {
    pub const TOUS: [Self; 6] = [
        Self::Continue,
        Self::T1,
        Self::T1Court,
        Self::T2,
        Self::T3,
        Self::T4,
    ];

    /// Modulation commune avec le calage sur les traits.
    fn modulation(self) -> Option<Modulation> {
        match self {
            Self::T1 => Some(Modulation::T1),
            Self::T1Court => Some(Modulation::T1Court),
            Self::T2 => Some(Modulation::T2),
            Self::T3 => Some(Modulation::T3),
            Self::Continue | Self::T4 => None,
        }
    }

    pub fn nom(self) -> &'static str {
        match self {
            Self::Continue => "continue",
            Self::T4 => "T4",
            _ => self.modulation().map_or("", Modulation::nom),
        }
    }

    /// (longueur du trait, période) en mètres ; `None` pour une ligne continue.
    pub fn motif_m(self) -> Option<(f64, f64)> {
        match self {
            Self::T4 => Some(MOTIF_T4),
            _ => self.modulation().map(|m| (m.trait_m(), m.periode())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noms_et_motifs() {
        let noms: Vec<_> = TypeLigne::TOUS.iter().map(|t| t.nom()).collect();
        assert_eq!(noms, ["continue", "T1", "T'1", "T2", "T3", "T4"]);
        assert_eq!(TypeLigne::Continue.motif_m(), None);
        assert_eq!(TypeLigne::T1Court.motif_m(), Some((1.5, 6.5)));
        assert_eq!(TypeLigne::T4.motif_m(), Some((39.0, 52.0)));
    }
}
