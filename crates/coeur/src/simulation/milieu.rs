// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Milieu de la largeur laissée aux voitures : entre le bord intérieur des bandes cyclables et le bord opposé. Une ligne
//! appuyée sur lui suit la route qui change de largeur et se recale quand une bande change. Les abscisses (m) courent le
//! long de la ligne de référence depuis le droit de la caméra.

use std::sync::Arc;

use crate::repere::PointLocal;
use crate::simulation::objets::{
    Appui, LARGEUR_LIGNE_DE_BANDE_U, Ligne, Objet, ObjetPose, largeur_de_ligne,
};
use crate::simulation::reference::{EcartAuBord, Reference};

/// Longueur (m) de la rampe droite sur laquelle la place d'une bande s'annule hors de son tronçon : choix de Visura.
const RAMPE: f64 = 20.0;
/// Longueur (m) au plus sur laquelle le dernier écart connu est gardé au-delà du bord opposé cliqué : choix de Visura.
const PROLONGEMENT: f64 = 10.0;

/// La place qu'une bande prend depuis la ligne de référence, sa ligne comprise.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Prise {
    largeur: f64,
    debut: Option<f64>,
    fin: Option<f64>,
}

impl Prise {
    fn a(&self, abscisse: f64) -> f64 {
        let avant = self.debut.map_or(0.0, |d| d - abscisse);
        let apres = self.fin.map_or(0.0, |f| abscisse - f);
        let dehors = avant.max(apres).max(0.0);
        self.largeur * (1.0 - dehors / RAMPE).max(0.0)
    }
}

/// Le milieu d'une chaussée, abscisse par abscisse.
#[derive(Clone, Debug, PartialEq)]
pub struct Milieu {
    /// `None` : bord opposé parallèle, à [`Milieu::parallele`].
    ecart: Option<Arc<EcartAuBord>>,
    /// Décalage (m) du bord opposé supposé parallèle.
    parallele: f64,
    /// Abscisse de la courbe au droit de la caméra.
    droit: f64,
    /// Côté de la chaussée par rapport à la ligne de référence : −1 à gauche, +1 à droite.
    cote: f64,
    prises: Vec<Prise>,
}

impl Milieu {
    /// `ecart` : celui du bord opposé cliqué ; sinon il est à `parallele` m de la référence. Les bandes visibles de
    /// `objets` prennent leur place, u valant `u_cm` cm.
    pub fn nouveau(
        reference: &Reference,
        ecart: Option<Arc<EcartAuBord>>,
        parallele: f64,
        objets: &[ObjetPose],
        u_cm: f64,
    ) -> Self {
        let (droit, camera) = reference.courbe().projeter(PointLocal {
            est: 0.0,
            nord: 0.0,
        });
        let ligne = largeur_de_ligne(LARGEUR_LIGNE_DE_BANDE_U, u_cm);
        let prises = objets
            .iter()
            .filter(|pose| pose.visible)
            .filter_map(|pose| match pose.objet {
                Objet::Bande(bande) => Some(Prise {
                    largeur: bande.largeur + ligne,
                    debut: bande.debut,
                    fin: bande.fin,
                }),
                Objet::Ligne(_) | Objet::Marque(_) | Objet::Panneau(_) | Objet::Aplat(_) => None,
            })
            .collect();
        Self {
            ecart,
            parallele,
            droit,
            cote: if camera < 0.0 { -1.0 } else { 1.0 },
            prises,
        }
    }

    /// Abscisses entre lesquelles le milieu est connu ; une étendue vide s'il ne l'est nulle part.
    fn etendue(&self) -> (f64, f64) {
        let Some(ecart) = &self.ecart else {
            return (f64::NEG_INFINITY, f64::INFINITY);
        };
        ecart
            .etendue_connue()
            .map_or((0.0, 0.0), |(premier, dernier)| {
                (
                    premier - self.droit - PROLONGEMENT,
                    dernier - self.droit + PROLONGEMENT,
                )
            })
    }

    /// Décalage (m, positif à droite) du bord opposé, le dernier connu au-delà des points cliqués.
    pub fn oppose(&self, abscisse: f64) -> f64 {
        let Some(ecart) = &self.ecart else {
            return self.parallele;
        };
        ecart
            .etendue_connue()
            .and_then(|(premier, dernier)| ecart.a((self.droit + abscisse).clamp(premier, dernier)))
            .unwrap_or(self.parallele)
    }

    /// Décalage (m, positif à droite) du milieu à cette abscisse.
    pub fn a(&self, abscisse: f64) -> f64 {
        let prise = self
            .prises
            .iter()
            .map(|prise| prise.a(abscisse))
            .fold(0.0, f64::max);
        (self.cote * prise + self.oppose(abscisse)) / 2.0
    }

    /// Décalage (m) de l'axe de `ligne` depuis la ligne de référence à cette abscisse.
    pub fn decalage_de(&self, ligne: &Ligne, abscisse: f64) -> f64 {
        match ligne.appui {
            Appui::Bord => ligne.decalage,
            Appui::Milieu => self.a(abscisse) + ligne.decalage,
        }
    }

    /// Bornes de `ligne` entre `debut` et `fin` : une ligne au milieu s'arrête où il n'est plus connu.
    pub fn bornes(&self, ligne: &Ligne, debut: f64, fin: f64) -> (f64, f64) {
        match ligne.appui {
            Appui::Bord => (debut, fin),
            Appui::Milieu => {
                let (premier, dernier) = self.etendue();
                (debut.max(premier), fin.min(dernier))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::courbe::Courbe;
    use crate::simulation::essais::point;
    use crate::simulation::objets::BandeCyclable;

    /// Bord à 3 m à droite de la caméra, de 20 m derrière à 100 m devant : la chaussée est à sa gauche.
    fn reference() -> Reference {
        Reference::nouvelle(&[point(3.0, -20.0), point(3.0, 100.0)], 0.0).expect("référence")
    }

    fn bande(largeur: f64, debut: Option<f64>, fin: Option<f64>) -> ObjetPose {
        ObjetPose {
            objet: Objet::Bande(BandeCyclable {
                largeur,
                debut,
                fin,
                ..BandeCyclable::default()
            }),
            visible: true,
            gardees: Default::default(),
        }
    }

    #[test]
    fn entre_deux_bords_paralleles_avec_et_sans_bande() {
        let sans = Milieu::nouveau(&reference(), None, -7.0, &[], 5.0);
        let avec = Milieu::nouveau(&reference(), None, -7.0, &[bande(1.5, None, None)], 5.0);
        for s in [-10.0, 0.0, 40.0] {
            assert!((sans.a(s) + 3.5).abs() < 1e-9);
            assert!(
                (avec.a(s) + (1.75 + 7.0) / 2.0).abs() < 1e-9,
                "{}",
                avec.a(s)
            );
        }
    }

    #[test]
    fn des_bords_qui_s_ecartent_deplacent_le_milieu() {
        let oppose = Courbe::par(&[point(-3.0, 0.0), point(-5.0, 60.0)]).expect("bord");
        let ecart = Arc::new(EcartAuBord::nouveau(&reference(), &oppose));
        let milieu = Milieu::nouveau(&reference(), Some(ecart), -7.0, &[], 5.0);
        for (s, largeur) in [(0.0, 6.0), (30.0, 7.0), (60.0, 8.0)] {
            assert!(
                (milieu.a(s) + largeur / 2.0).abs() < 0.01,
                "{s} {}",
                milieu.a(s)
            );
        }
        // Au-delà des points : le dernier écart, sur 10 m au plus
        assert!((milieu.a(68.0) + 4.0).abs() < 0.01);
        let ligne = Ligne {
            appui: Appui::Milieu,
            ..Ligne::default()
        };
        let (debut, fin) = milieu.bornes(&ligne, -20.0, 100.0);
        assert!(
            (debut + 10.0).abs() < 0.01 && (fin - 70.0).abs() < 0.01,
            "{debut} {fin}"
        );
        assert_eq!(
            milieu.bornes(&Ligne::default(), -20.0, 100.0),
            (-20.0, 100.0)
        );
    }

    #[test]
    fn hors_de_sa_bande_l_axe_revient_en_rampe() {
        let pose = bande(1.5, Some(30.0), Some(60.0));
        let milieu = Milieu::nouveau(&reference(), None, -7.0, &[pose], 5.0);
        let plein = -(1.75 + 7.0) / 2.0;
        for (s, attendu) in [
            (5.0, -3.5),
            (10.0, -3.5),
            (20.0, -3.5 - 1.75 / 4.0),
            (30.0, plein),
            (60.0, plein),
            (70.0, -3.5 - 1.75 / 4.0),
            (80.0, -3.5),
        ] {
            assert!((milieu.a(s) - attendu).abs() < 1e-9, "{s} {}", milieu.a(s));
        }
    }

    #[test]
    fn elargir_la_bande_deplace_l_axe_de_la_moitie() {
        let axe = |largeur| {
            Milieu::nouveau(&reference(), None, -7.0, &[bande(largeur, None, None)], 5.0).a(10.0)
        };
        assert!((axe(2.5) - axe(1.5) + 0.5).abs() < 1e-9);
    }
}
