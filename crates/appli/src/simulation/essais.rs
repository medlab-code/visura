// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Scène de synthèse de la simulation : une route plate, et une pose de départ un peu fausse.

use coeur::dessus::pose::{HAUTEUR_SIGMA_SUPPOSEE, PoseDessus};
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
    scene_de("a")
}

/// [`scene`] sur la photo `id`.
pub fn scene_de(id: &str) -> (Simulation, Photo) {
    let photo = fiche(id, 0.0);
    let posee = posee(&photo, 2.0, EtatCalage::Calee);
    scene_posee(photo, posee)
}

/// [`scene`] avec une caméra inconnue, de hauteur seulement supposée ; l'outil des traits est en main.
pub fn scene_a_hauteur_supposee() -> Simulation {
    let photo = fiche("a", 0.0);
    let mut posee = posee(&photo, 2.0, EtatCalage::Calee);
    posee.pose.hauteur_sigma = HAUTEUR_SIGMA_SUPPOSEE;
    let (mut simulation, _) = scene_posee(photo, posee);
    simulation.choisir_le_pointage(Pointage::Traits);
    simulation
}

fn scene_posee(photo: Photo, posee: crate::dessus::vue_dessus::PhotoCalee) -> (Simulation, Photo) {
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

/// Photo calée à l'étape « Aménager », sans trait ni bord cliqué.
pub fn sans_bord() -> (Simulation, Photo) {
    let photo = fiche("507b4204-ff1f-411b-93ed-63c88df9e514", 0.0);
    let mut simulation = Simulation::default();
    simulation.definir_active(true);
    montrer(&mut simulation, &photo);
    simulation.aller_a(Etape::Amenager);
    assert!(simulation.calcul().expect("calcul").reference.is_none());
    (simulation, photo)
}

/// Distance (m) entre les deux photos de [`deux_vues`].
pub const ENTRE_LES_VUES: f64 = 22.0;

/// Affiche la photo, calée.
pub fn montrer(simulation: &mut Simulation, photo: &Photo) {
    let posee = posee(photo, 2.0, EtatCalage::Calee);
    simulation.suivre(Some(photo), Some(posee));
}

/// [`scene`], et une photo « b » [`ENTRE_LES_VUES`] m plus loin, ses traits et le même bord cliqués. « b » reste affichée.
pub fn deux_vues() -> (Simulation, Photo, Photo) {
    deux_vues_de("a", "b")
}

/// [`deux_vues`] sur les photos `premiere` et `seconde`.
pub fn deux_vues_de(premiere: &str, seconde: &str) -> (Simulation, Photo, Photo) {
    let (mut simulation, une) = scene_de(premiere);
    let autre = fiche(seconde, ENTRE_LES_VUES);
    montrer(&mut simulation, &autre);
    let sol = verite(posee(&autre, 2.0, EtatCalage::Calee).pose);
    for i in 0..6 {
        simulation.pointer(&autre.id, vue(&sol, RIVE, 6.0 + 6.5 * f64::from(i)));
    }
    simulation.choisir_le_pointage(Pointage::Bord);
    for nord in [30.0, 6.0, 70.0, 15.0] {
        simulation.pointer(&autre.id, vue(&sol, BORD, nord));
    }
    (simulation, une, autre)
}

#[cfg(test)]
mod tests {
    use coeur::dessus::pose::RaisonSolPlat;
    use coeur::simulation::couloir::Trajet;

    use super::*;
    use crate::mesures::mesure_largeur::essais::vers_geographique_local;

    #[test]
    fn la_vue_ne_se_redresse_que_pour_la_photo_calee_case_cochee() {
        let (mut simulation, photo) = scene();
        // Appareil qui pique ou se relève : la verticale quitte l'axe haut de la photo vers l'avant ou l'arrière
        let zenith = simulation.zenith(&photo.id).expect("photo calée");
        assert!((zenith[2].abs() - TANGAGE_VRAI.to_radians().sin().abs()).abs() < 2e-2);
        assert!(zenith[1] > 0.99);
        assert_eq!(simulation.zenith("autre"), None);
        let mut affichage = simulation.affichage();
        affichage.image_redressee = false;
        simulation.regler_l_affichage(affichage);
        assert_eq!(simulation.zenith(&photo.id), None);
        affichage.image_redressee = true;
        simulation.regler_l_affichage(affichage);
        simulation.definir_active(false);
        assert_eq!(simulation.zenith(&photo.id), None);
    }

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

    /// Largeur (m) de la chaussée qui s'élargit, à `nord` m devant.
    fn largeur_vraie(nord: f64) -> f64 {
        5.0 + 0.04 * nord
    }

    #[test]
    fn le_bord_passe_par_les_clics_si_on_le_demande() {
        let (mut simulation, _) = scene();
        assert_eq!(simulation.saisie().trace, TraceDuBord::Redresse);
        simulation.choisir_le_trace(TraceDuBord::ParLesClics);
        let ecart = simulation.calcul().and_then(|c| c.ecart_aux_clics);
        assert!(ecart.is_some_and(|e| e < 1e-6), "{ecart:?}");
    }

    /// Clique le bord opposé d'une chaussée qui s'élargit.
    fn cliquer_le_bord_oppose(simulation: &mut Simulation, photo: &Photo) {
        let sol = verite(simulation.posee().expect("posée").pose);
        simulation.choisir_le_pointage(Pointage::BordOppose);
        for nord in [45.0, 5.0, 65.0, 20.0] {
            simulation.pointer(&photo.id, vue(&sol, BORD - largeur_vraie(nord), nord));
        }
    }

    #[test]
    fn un_bord_oppose_qui_s_ecarte_donne_des_largeurs_differentes() {
        let (mut simulation, photo) = scene();
        let calage = simulation.calcul().expect("calcul").calage.clone();
        cliquer_le_bord_oppose(&mut simulation, &photo);
        let calcul = simulation.calcul().expect("calcul");
        assert!(calcul.bord_oppose.is_some());
        assert_eq!(calcul.calage, calage);
        for (rang, distance) in [(0, 10.0), (1, 30.0)] {
            let largeur = calcul.traces.largeurs[rang].expect("largeur");
            assert!(
                (largeur.metres - largeur_vraie(distance)).abs() < 0.2,
                "{distance} : {}",
                largeur.metres
            );
            assert!(largeur.incertitude > 0.0);
        }
        // Au-delà du dernier point opposé
        assert!(calcul.traces.largeurs[3].is_none());
        let traits = &calcul.traces.transversaux;
        assert!(!traits.is_empty());
        assert!(traits.iter().all(|t| t.distance <= 66.0));
    }

    #[test]
    fn effacer_le_bord_oppose_rend_le_trace_parallele_a_son_decalage() {
        let (mut simulation, photo) = scene();
        simulation.regler_le_decalage(-4.5);
        let largeurs = |s: &Simulation| s.calcul().expect("calcul").traces.largeurs;
        let avant = largeurs(&simulation);
        cliquer_le_bord_oppose(&mut simulation, &photo);
        assert_ne!(largeurs(&simulation), avant);
        simulation.effacer_la_liste();
        assert!(simulation.saisie().bord_oppose.is_empty());
        assert_eq!(simulation.saisie().bord.len(), 4);
        assert_eq!(simulation.saisie().decalage, -4.5);
        assert_eq!(largeurs(&simulation), avant);
    }

    #[test]
    fn un_clic_au_ciel_au_bord_oppose_est_compte() {
        let (mut simulation, photo) = scene();
        simulation.choisir_le_pointage(Pointage::BordOppose);
        let ciel = Direction {
            cap: 0.0,
            elevation: 5.0,
        };
        simulation.pointer(&photo.id, ciel);
        let calcul = simulation.calcul().expect("calcul");
        assert_eq!(calcul.hors_du_sol_oppose, 1);
        assert!(calcul.bord_oppose.is_none());
    }

    impl Simulation {
        fn effacer_la_liste_des_traits_pour_essai(&mut self) {
            self.choisir_le_pointage(Pointage::Traits);
            self.effacer_la_liste();
        }
    }
}
