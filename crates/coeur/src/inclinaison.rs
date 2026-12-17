// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Inclinaison d'une caméra 360° : rotations et composantes.
//!
//! Une caméra montée sur un véhicule est rarement de niveau. Son inclinaison est donnée par la **verticale vraie vue
//! de la caméra**, un vecteur unitaire `[est, nord, haut]` : `[0, 0, 1]` pour une caméra de niveau.
//!
//! Une direction est un couple (cap absolu en degrés, 0 = nord, sens horaire ; élévation en degrés). Les corrections
//! s'appliquent dans cet ordre : inclinaison, puis cap.
//!
//! Convention (avant, droite) : pour un cap donné (celui de la caméra), la verticale vraie penche de `avant` degrés
//! vers l'avant et de `droite` degrés vers la droite. Une caméra qui monte une pente de p° voit la verticale pencher de
//! p° vers l'avant ; inclinée vers la gauche, elle la voit pencher vers la droite. `avant` est le tangage, `droite`
//! le roulis.
//!
//! Porté de `web-measures` (`py/core/calibration.py`).

use crate::points::{Vecteur, direction};

/// Direction (cap en degrés dans [0, 360[, élévation en degrés) d'un vecteur (est, nord, haut).
pub fn angles(v: Vecteur) -> (f64, f64) {
    let [x, y, z] = v;
    (
        x.atan2(y).to_degrees().rem_euclid(360.0),
        z.atan2(x.hypot(y)).to_degrees(),
    )
}

pub(crate) fn produit_vectoriel(a: Vecteur, b: Vecteur) -> Vecteur {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(crate) fn produit_scalaire(a: Vecteur, b: Vecteur) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn unitaire(v: Vecteur) -> Vecteur {
    let norme = produit_scalaire(v, v).sqrt();
    [v[0] / norme, v[1] / norme, v[2] / norme]
}

/// (avant, droite) en degrés : de combien la verticale vraie `verticale` penche vers l'avant (cap `cap`) et vers la
/// droite.
pub fn composantes(verticale: Vecteur, cap: f64) -> (f64, f64) {
    let h = cap.to_radians();
    (
        (verticale[0] * h.sin() + verticale[1] * h.cos())
            .atan2(verticale[2])
            .to_degrees(),
        (verticale[0] * h.cos() - verticale[1] * h.sin())
            .atan2(verticale[2])
            .to_degrees(),
    )
}

/// Verticale vraie penchée de `avant`° vers l'avant (cap `cap`) et de `droite`° vers la droite : inverse de
/// [`composantes`].
pub fn verticale_depuis_composantes(avant: f64, droite: f64, cap: f64) -> Vecteur {
    let h = cap.to_radians();
    let (f, r) = (avant.to_radians().tan(), droite.to_radians().tan());
    unitaire([f * h.sin() + r * h.cos(), f * h.cos() - r * h.sin(), 1.0])
}

/// Direction vraie d'une direction vue par la caméra penchée : rotation qui ramène la verticale `verticale` au zénith.
pub fn redresser(verticale: Vecteur, cap: f64, elevation: f64) -> (f64, f64) {
    tourner(verticale, cap, elevation, false)
}

/// Direction vue par la caméra penchée d'une direction vraie : la rotation contraire de [`redresser`].
pub fn incliner(verticale: Vecteur, cap: f64, elevation: f64) -> (f64, f64) {
    tourner(verticale, cap, elevation, true)
}

/// Rotation de Rodrigues autour de l'axe horizontal `verticale × zénith`, d'angle l'inclinaison (ou son opposé).
fn tourner(verticale: Vecteur, cap: f64, elevation: f64, sens_contraire: bool) -> (f64, f64) {
    let v = direction(cap, elevation);
    let axe = [verticale[1], -verticale[0], 0.0];
    let mut sinus = axe[0].hypot(axe[1]);
    if sinus < 1e-12 {
        return (cap.rem_euclid(360.0), elevation); // caméra de niveau : rien à tourner
    }
    let axe = [axe[0] / sinus, axe[1] / sinus, 0.0];
    let cosinus = verticale[2];
    if sens_contraire {
        sinus = -sinus;
    }
    let axe_vectoriel_v = produit_vectoriel(axe, v);
    let axe_scalaire_v = produit_scalaire(axe, v);
    let tourne = std::array::from_fn(|i| {
        v[i] * cosinus + axe_vectoriel_v[i] * sinus + axe[i] * axe_scalaire_v * (1.0 - cosinus)
    });
    angles(tourne)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Une verticale penchée de 2° vers l'avant (cap 90°) : la composante avant vaut 2°, la droite 0°.
    #[test]
    fn composantes_et_inverse() {
        let verticale = verticale_depuis_composantes(2.0, -1.0, 90.0);
        let (avant, droite) = composantes(verticale, 90.0);
        assert!((avant - 2.0).abs() < 1e-9);
        assert!((droite + 1.0).abs() < 1e-9);
        // Penchée vers l'avant, cap est : la verticale pointe vers l'est
        let vers_l_est = verticale_depuis_composantes(2.0, 0.0, 90.0);
        assert!(vers_l_est[0] > 0.0 && vers_l_est[1].abs() < 1e-12);
    }

    #[test]
    fn redresser_ramene_la_verticale_au_zenith() {
        let verticale = verticale_depuis_composantes(1.5, -0.7, 40.0);
        let (cap, elevation) = angles(verticale);
        let (cap, elevation) = redresser(verticale, cap, elevation);
        assert!((elevation - 90.0).abs() < 1e-9, "{cap} {elevation}");
    }

    #[test]
    fn incliner_est_l_inverse_de_redresser() {
        let verticale = verticale_depuis_composantes(2.0, 1.0, 200.0);
        for (cap, elevation) in [(10.0, 5.0), (350.0, -20.0), (123.0, 60.0)] {
            let (c, e) = redresser(verticale, cap, elevation);
            let (cap2, elevation2) = incliner(verticale, c, e);
            assert!((cap2 - cap).abs() < 1e-9 && (elevation2 - elevation).abs() < 1e-9);
        }
    }

    #[test]
    fn camera_de_niveau_sans_effet() {
        assert_eq!(redresser([0.0, 0.0, 1.0], 725.0, 12.0), (5.0, 12.0));
        assert_eq!(incliner([0.0, 0.0, 1.0], -90.0, 12.0), (270.0, 12.0));
    }
}
