// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Scène de synthèse de la simulation : une route plate, et une pose de départ un peu fausse.

use coeur::dessus::pose::PoseDessus;
use coeur::inclinaison::verticale_depuis_composantes;
use coeur::repere::PointLocal;
use coeur::simulation::sol::SolSimulation;
use services::panoramax::Photo;

use super::*;
use crate::mesures::mesure_largeur::essais::{fiche, posee};

/// Tangage (degrés) et hauteur (m) vrais, que la pose de départ (0°, 2 m) ne connaît pas.
const TANGAGE_VRAI: f64 = 0.5;
const HAUTEUR_VRAIE: f64 = 2.02;
/// Bord de chaussée à droite du véhicule (m), et rive aux traits.
pub const BORD: f64 = 3.5;
const RIVE: f64 = 3.3;

pub fn verite(pose: PoseDessus) -> SolSimulation {
    let pose = PoseDessus {
        hauteur: HAUTEUR_VRAIE,
        verticale_vraie: verticale_depuis_composantes(TANGAGE_VRAI, 0.0, pose.cap),
        ..pose
    };
    SolSimulation::nouveau(pose, None)
}

/// Direction, dans la photo, du point du vrai sol à `est` m à droite et `nord` m devant.
fn vue(sol: &SolSimulation, est: f64, nord: f64) -> Direction {
    sol.direction_du_point(PointLocal { est, nord })
        .expect("point hors du véhicule")
}

/// Simulation active sur la photo « a », six traits `T2` et quatre points du bord cliqués.
pub fn scene() -> (Simulation, Photo) {
    let photo = fiche("a", 0.0);
    let posee = posee(&photo, 2.0, EtatCalage::Calee);
    let sol = verite(posee.pose);
    let mut simulation = Simulation::default();
    simulation.definir_active(true);
    simulation.suivre(Some(&photo), Some(posee));
    for i in 0..6 {
        simulation.pointer(&photo.id, vue(&sol, RIVE, 6.0 + 6.5 * f64::from(i)));
    }
    simulation.choisir_le_pointage(Pointage::Bord);
    for nord in [30.0, 6.0, 70.0, 15.0] {
        simulation.pointer(&photo.id, vue(&sol, BORD, nord));
    }
    (simulation, photo)
}

#[cfg(test)]
mod tests {
    use coeur::dessus::pose::RaisonSolPlat;
    use coeur::simulation::couloir::Trajet;

    use super::*;
    use crate::mesures::mesure_largeur::essais::vers_geographique_local;

    #[test]
    fn les_traits_calent_le_sol_et_le_trace_est_a_son_decalage() {
        let (simulation, _) = scene();
        let calcul = simulation.calcul().expect("calcul");
        let calage = calcul
            .calage
            .as_ref()
            .expect("traits")
            .as_ref()
            .expect("calage");
        assert!((calage.correction.tangage - TANGAGE_VRAI).abs() < 0.1);
        assert!(calcul.distance_fiable > 30.0);
        let sol = verite(calcul.entrees.pose);
        assert!(!calcul.traces.transversaux.is_empty());
        for transversal in &calcul.traces.transversaux {
            let bout = transversal.sommets.last().expect("bout");
            let p = sol
                .point_de_la_direction(bout.direction.expect("visible"))
                .expect("au sol");
            assert!((p.est - (BORD - 3.0)).abs() < 0.15, "{}", p.est);
        }
    }

    #[test]
    fn la_saisie_revient_avec_la_photo_et_se_retire() {
        let (mut simulation, photo) = scene();
        let autre = fiche("b", 5.0);
        simulation.suivre(Some(&autre), None);
        assert_eq!(simulation.saisie(), Saisie::default());
        assert_eq!(simulation.pointage(), Pointage::Traits);
        simulation.suivre(Some(&photo), Some(posee(&photo, 2.0, EtatCalage::Calee)));
        assert_eq!(simulation.saisie().bord.len(), 4);
        simulation.retirer_le_dernier_point();
        assert_eq!(simulation.saisie().bord.len(), 3);
        simulation.effacer_la_liste();
        assert!(simulation.saisie().bord.is_empty());
        assert_eq!(simulation.saisie().traits.len(), 6);
    }

    #[test]
    fn une_autre_pose_deplace_les_points_au_sol_des_memes_clics() {
        let (mut simulation, photo) = scene();
        let debut = |s: &Simulation| {
            let calcul = s.calcul().expect("calcul");
            calcul
                .reference
                .as_ref()
                .expect("ligne")
                .courbe()
                .point(0.0, 0.0)
        };
        simulation.effacer_la_liste_des_traits_pour_essai();
        let avant = debut(&simulation);
        simulation.suivre(Some(&photo), Some(posee(&photo, 2.5, EtatCalage::Calee)));
        let apres = debut(&simulation);
        assert!(
            apres.nord > avant.nord + 1.0,
            "{} {}",
            avant.nord,
            apres.nord
        );
        assert_eq!(simulation.saisie().bord.len(), 4);
    }

    #[test]
    fn sans_pose_ou_outil_arrete_il_n_y_a_pas_de_calcul() {
        let (mut simulation, photo) = scene();
        simulation.suivre(Some(&photo), Some(posee(&photo, 2.0, EtatCalage::EnCours)));
        assert!(simulation.calcul().is_none());
        simulation.suivre(Some(&photo), Some(posee(&photo, 2.0, EtatCalage::Calee)));
        assert!(simulation.calcul().is_some());
        simulation.definir_active(false);
        assert!(simulation.calcul().is_none());
    }

    #[test]
    fn le_relief_lu_sert_sauf_si_la_pose_suppose_un_sol_plat() {
        let (mut simulation, photo) = scene();
        let positions = [-20.0, 0.0, 20.0].map(vers_geographique_local);
        let trajet = Trajet::nouveau(&positions, 1).expect("trajet");
        let altitudes = vec![Some(300.0); trajet.points_de_lecture().len()];
        let couloir = Couloir::depuis_lecture(trajet, &altitudes).expect("couloir");
        simulation.lectures.noter(&photo.id, Ok(Arc::new(couloir)));
        let mut posee = posee(&photo, 2.0, EtatCalage::Calee);
        simulation.suivre(Some(&photo), Some(posee.clone()));
        assert!(
            simulation
                .calcul()
                .expect("calcul")
                .entrees
                .couloir
                .is_some()
        );
        posee.pose.sol_plat = Some(RaisonSolPlat::Case);
        simulation.suivre(Some(&photo), Some(posee));
        assert!(
            simulation
                .calcul()
                .expect("calcul")
                .entrees
                .couloir
                .is_none()
        );
    }

    impl Simulation {
        fn effacer_la_liste_des_traits_pour_essai(&mut self) {
            self.choisir_le_pointage(Pointage::Traits);
            self.effacer_la_liste();
        }
    }
}
