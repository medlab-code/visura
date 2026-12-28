// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Cadre de l'export : le plus grand rectangle 16:9 centré inscrit dans la photo affichée. La vue est la même, seul le
//! champ vertical change ; aucune tuile de plus n'est donc à charger.

/// Largeur sur hauteur des images exportées (1920 × 1080, 3840 × 2160).
pub const RAPPORT_EXPORTE: f64 = 16.0 / 9.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cadrage {
    /// Champ vertical (radians) de la vue exportée.
    pub champ_vertical: f64,
    /// Part de la largeur et de la hauteur affichées que couvre le cadre (0 à 1).
    pub part: [f64; 2],
}

/// Cadre d'une vue de champ vertical `champ_vertical`, affichée dans une zone de rapport largeur/hauteur `rapport`.
/// La perspective est plane : les longueurs dans le plan de l'image sont proportionnelles à la tangente.
pub fn cadrer(champ_vertical: f64, rapport: f64) -> Cadrage {
    if rapport >= RAPPORT_EXPORTE {
        return Cadrage {
            champ_vertical,
            part: [RAPPORT_EXPORTE / rapport, 1.0],
        };
    }
    let hauteur = rapport / RAPPORT_EXPORTE;
    Cadrage {
        champ_vertical: 2.0 * ((champ_vertical / 2.0).tan() * hauteur).atan(),
        part: [1.0, hauteur],
    }
}

#[cfg(test)]
mod tests {
    use coeur::vue::Vue;

    use super::*;

    const CHAMP: f64 = 1.2;

    fn vue(champ_vertical: f64) -> Vue {
        Vue {
            lacet: 0.3,
            tangage: -0.2,
            champ_vertical,
            roulis: 0.0,
        }
    }

    /// Le coin du cadre, vu dans la photo affichée, est le coin de la vue exportée.
    fn coins_confondus(rapport: f64) {
        let cadrage = cadrer(CHAMP, rapport);
        let [x, y] = cadrage.part;
        let affiche = vue(CHAMP).direction(x, y, rapport);
        let exporte = vue(cadrage.champ_vertical).direction(1.0, 1.0, RAPPORT_EXPORTE);
        assert!((affiche.0 - exporte.0).abs() < 1e-12, "{rapport}");
        assert!((affiche.1 - exporte.1).abs() < 1e-12, "{rapport}");
        assert!(x <= 1.0 && y <= 1.0 && x.max(y) == 1.0);
    }

    #[test]
    fn une_fenetre_plus_large_garde_la_hauteur() {
        assert_eq!(cadrer(CHAMP, 2.4).champ_vertical, CHAMP);
        assert!(cadrer(CHAMP, 2.4).part[0] < 1.0);
        coins_confondus(2.4);
    }

    #[test]
    fn une_fenetre_plus_haute_garde_la_largeur() {
        assert!(cadrer(CHAMP, 1.0).champ_vertical < CHAMP);
        assert!(cadrer(CHAMP, 1.0).part[1] < 1.0);
        coins_confondus(1.0);
    }

    #[test]
    fn une_fenetre_en_16_9_est_exportee_entiere() {
        let cadrage = cadrer(CHAMP, RAPPORT_EXPORTE);
        assert_eq!(cadrage.champ_vertical, CHAMP);
        assert_eq!(cadrage.part, [1.0, 1.0]);
    }
}
