// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Types et conversions géographiques, sans entrées-sorties ni dépendance.

pub mod departements;
pub mod geodesie;
pub mod territoire;

/// Point 2D en coordonnées métriques planes (Lambert 93).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point2 {
    pub x: f64,
    pub y: f64,
}
