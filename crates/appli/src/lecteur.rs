// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Lecteur de séquence : ouvre les photos l'une après l'autre, dans le sens de la marche ou à rebours, à une vitesse
//! de 1 à 16 photos par seconde. Logique pure : l'instant est donné par l'appelant, l'ouverture des photos est dans
//! `main.rs` et le dessin dans `barre_lecture.rs`.

use std::time::{Duration, Instant};

use crate::voisines::{PHOTOS_DEVANT, Sens};

/// Vitesses de lecture demandées, en photos par seconde. Aux grandes vitesses, les photos pas encore prêtes sont
/// sautées (`choisir_pas`) : la charge du réseau reste bornée par la préparation des voisines, pas par la vitesse.
pub const VITESSES: [u32; 5] = [1, 2, 4, 8, 16];

/// Vitesse à partir de laquelle aucune image en haute définition n'est demandée : la photo passe avant qu'elle serve, et
/// ses tuiles retarderaient les photos suivantes.
const VITESSE_SANS_HD: u32 = 2;

/// Ce que l'utilisateur demande au lecteur.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Commande {
    /// Lancer la lecture, ou la mettre en pause ou la reprendre.
    Lecture,
    /// Lire dans ce sens (lance la lecture, ou la reprend si elle est en pause).
    Sens(Sens),
    /// Badge de vitesse : le survoler ouvre le sélecteur ; le cliquer ne fait rien.
    Vitesse,
    /// Lire à cette vitesse (photos par seconde), choisie dans le sélecteur.
    ChoisirVitesse(u32),
}

/// Lecture en cours ou en pause.
#[derive(Clone, Copy, Debug)]
pub struct Lecteur {
    pub sens: Sens,
    /// Rang dans `VITESSES`.
    rang_vitesse: usize,
    pub en_pause: bool,
    /// Instant du dernier pas ; au départ, un intervalle avant `maintenant`, pour que le premier pas soit immédiat.
    dernier_pas: Instant,
}

impl Lecteur {
    /// Lecture qui démarre dans le sens donné, à `vitesse` photos par seconde (1 si elle n'est pas dans `VITESSES`).
    pub fn nouveau(sens: Sens, vitesse: u32, maintenant: Instant) -> Self {
        let mut lecteur = Self {
            sens,
            rang_vitesse: 0,
            en_pause: false,
            dernier_pas: maintenant,
        };
        lecteur.choisir_vitesse(vitesse);
        lecteur.dernier_pas = maintenant
            .checked_sub(lecteur.intervalle())
            .unwrap_or(maintenant);
        lecteur
    }

    /// Photos par seconde.
    pub fn vitesse(&self) -> u32 {
        VITESSES[self.rang_vitesse]
    }

    /// La lecture tourne trop vite pour la haute définition ; en pause, elle est de nouveau permise.
    pub fn sans_hd(&self) -> bool {
        !self.en_pause && self.vitesse() >= VITESSE_SANS_HD
    }

    /// Intervalle entre deux pas.
    fn intervalle(&self) -> Duration {
        Duration::from_secs_f64(1.0 / f64::from(self.vitesse()))
    }

    /// Lit à `vitesse` photos par seconde si elle fait partie de `VITESSES`.
    pub fn choisir_vitesse(&mut self, vitesse: u32) {
        if let Some(rang) = VITESSES.iter().position(|v| *v == vitesse) {
            self.rang_vitesse = rang;
        }
    }

    /// Met en pause, ou reprend : à la reprise le temps de pause ne compte pas comme du retard, et un pas est dû tout de
    /// suite.
    pub fn basculer_pause(&mut self, maintenant: Instant) {
        if self.en_pause {
            self.reprendre(maintenant);
        } else {
            self.mettre_en_pause();
        }
    }

    pub fn mettre_en_pause(&mut self) {
        self.en_pause = true;
    }

    /// Lit dans ce sens, et reprend si la lecture était en pause.
    pub fn lire_dans_le_sens(&mut self, sens: Sens, maintenant: Instant) {
        self.sens = sens;
        if self.en_pause {
            self.reprendre(maintenant);
        }
    }

    fn reprendre(&mut self, maintenant: Instant) {
        self.en_pause = false;
        self.dernier_pas = maintenant
            .checked_sub(self.intervalle())
            .unwrap_or(maintenant);
    }

    /// Nombre d'intervalles écoulés depuis le dernier pas ; 0 en pause.
    pub fn intervalles_dus(&self, maintenant: Instant) -> usize {
        if self.en_pause {
            return 0;
        }
        (self.attente(maintenant).as_secs_f64() / self.intervalle().as_secs_f64()) as usize
    }

    /// Temps écoulé depuis le dernier pas.
    pub fn attente(&self, maintenant: Instant) -> Duration {
        maintenant.saturating_duration_since(self.dernier_pas)
    }

    /// Note qu'un pas vient d'avoir lieu.
    pub fn marquer_pas(&mut self, maintenant: Instant) {
        self.dernier_pas = maintenant;
    }

    /// Temps qu'il reste avant le prochain intervalle (zéro s'il est dû) ; `None` en pause.
    pub fn avant_prochain_pas(&self, maintenant: Instant) -> Option<Duration> {
        if self.en_pause {
            return None;
        }
        let ecoule = self.attente(maintenant);
        Some(self.intervalle().saturating_sub(ecoule))
    }
}

/// Attente au-delà de laquelle la voisine immédiate est ouverte même si elle n'est pas prête, en secondes
/// (valeur de départ, à ajuster à l'essai).
const ATTENTE_MAX_S: f64 = 1.0;

/// Choisit la photo du pas, parmi les photos devant la photo affichée (`pretes[0]` : la voisine immédiate), selon
/// qu'elles sont prêtes. `dus` intervalles sont écoulés : on peut sauter jusqu'à `dus - 1` photos pour tenir la
/// vitesse demandée, sans dépasser `PHOTOS_DEVANT`. Rend le rang de la plus lointaine candidate prête ; sinon rien,
/// sauf si l'attente (`attente_s`, depuis le dernier pas) dépasse une seconde et qu'il y a au moins une candidate : la
/// voisine immédiate est alors ouverte même si elle n'est pas prête.
pub fn choisir_pas(dus: usize, pretes: &[bool], attente_s: f64) -> Option<usize> {
    let candidates = &pretes[..dus.min(PHOTOS_DEVANT).min(pretes.len())];
    if let Some(rang) = candidates.iter().rposition(|prete| *prete) {
        return Some(rang);
    }
    (!candidates.is_empty() && attente_s > ATTENTE_MAX_S).then_some(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apres(depart: Instant, millisecondes: u64) -> Instant {
        depart + Duration::from_millis(millisecondes)
    }

    #[test]
    fn le_premier_pas_est_du_tout_de_suite() {
        let depart = Instant::now();
        let lecteur = Lecteur::nouveau(Sens::Avant, 1, depart);
        assert_eq!(lecteur.intervalles_dus(depart), 1);
    }

    #[test]
    fn les_intervalles_dus_se_comptent_depuis_le_dernier_pas() {
        let depart = Instant::now();
        let mut lecteur = Lecteur::nouveau(Sens::Avant, 1, depart);
        lecteur.marquer_pas(depart);
        assert_eq!(lecteur.intervalles_dus(apres(depart, 999)), 0);
        assert_eq!(lecteur.intervalles_dus(apres(depart, 1000)), 1);
        assert_eq!(lecteur.intervalles_dus(apres(depart, 2500)), 2);
        assert_eq!(
            lecteur.avant_prochain_pas(apres(depart, 400)),
            Some(Duration::from_millis(600))
        );
    }

    #[test]
    fn une_lecture_demarre_a_la_vitesse_donnee() {
        let depart = Instant::now();
        let lecteur = Lecteur::nouveau(Sens::Avant, 8, depart);
        assert_eq!(lecteur.vitesse(), 8);
        assert_eq!(lecteur.intervalles_dus(depart), 1);
    }

    #[test]
    fn pas_de_hd_a_partir_de_deux_photos_par_seconde_sauf_en_pause() {
        let mut lecteur = Lecteur::nouveau(Sens::Avant, 1, Instant::now());
        assert!(!lecteur.sans_hd());
        for vitesse in [2, 4, 8, 16] {
            lecteur.choisir_vitesse(vitesse);
            assert!(lecteur.sans_hd(), "{vitesse}×");
        }
        lecteur.basculer_pause(Instant::now());
        assert!(!lecteur.sans_hd());
    }

    #[test]
    fn la_vitesse_choisie_est_prise() {
        let mut lecteur = Lecteur::nouveau(Sens::Avant, 1, Instant::now());
        assert_eq!(lecteur.vitesse(), 1);
        lecteur.choisir_vitesse(16);
        assert_eq!(lecteur.vitesse(), 16);
        // Une vitesse hors de la liste ne change rien.
        lecteur.choisir_vitesse(3);
        assert_eq!(lecteur.vitesse(), 16);
    }

    #[test]
    fn la_pause_bloque_les_pas_et_la_reprise_les_rend() {
        let depart = Instant::now();
        let mut lecteur = Lecteur::nouveau(Sens::Avant, 1, depart);
        lecteur.marquer_pas(depart);
        lecteur.basculer_pause(depart);
        assert_eq!(lecteur.intervalles_dus(apres(depart, 5000)), 0);
        assert_eq!(lecteur.avant_prochain_pas(apres(depart, 5000)), None);
        // La pause ne compte pas comme du retard : un seul pas est dû à la reprise.
        lecteur.basculer_pause(apres(depart, 5000));
        assert_eq!(lecteur.intervalles_dus(apres(depart, 5000)), 1);
        assert_eq!(lecteur.intervalles_dus(apres(depart, 5500)), 1);
        assert_eq!(lecteur.intervalles_dus(apres(depart, 6000)), 2);
    }

    #[test]
    fn lire_dans_un_sens_reprend_la_lecture() {
        let mut lecteur = Lecteur::nouveau(Sens::Avant, 1, Instant::now());
        lecteur.basculer_pause(Instant::now());
        lecteur.lire_dans_le_sens(Sens::Arriere, Instant::now());
        assert_eq!(lecteur.sens, Sens::Arriere);
        assert!(!lecteur.en_pause);
    }

    #[test]
    fn en_retard_de_deux_le_pas_saute_a_la_deuxieme_si_elle_est_prete() {
        assert_eq!(choisir_pas(2, &[true, true, true], 0.5), Some(1));
    }

    #[test]
    fn en_retard_de_trois_seule_la_premiere_prete_est_ouverte() {
        assert_eq!(choisir_pas(3, &[true, false, false], 0.5), Some(0));
    }

    #[test]
    fn rien_n_est_ouvert_sans_candidate_prete_ni_retard() {
        assert_eq!(choisir_pas(3, &[false, false, false], 0.5), None);
        assert_eq!(choisir_pas(0, &[true, true, true], 0.5), None);
        assert_eq!(choisir_pas(2, &[false, false], 0.5), None);
    }

    #[test]
    fn la_voisine_immediate_est_ouverte_apres_une_seconde_meme_non_prete() {
        assert_eq!(choisir_pas(1, &[false, false, false], 1.5), Some(0));
        assert_eq!(choisir_pas(1, &[false, false, false], 0.9), None);
    }

    #[test]
    fn la_voisine_immediate_est_ouverte_apres_une_seconde_avec_plusieurs_candidates() {
        assert_eq!(choisir_pas(3, &[false, false, false], 1.5), Some(0));
        assert_eq!(choisir_pas(2, &[false, false, false], 0.9), None);
    }

    #[test]
    fn le_saut_est_limite_aux_photos_connues_et_a_trois() {
        assert_eq!(choisir_pas(8, &[true, true, true, true], 0.5), Some(2));
        assert_eq!(choisir_pas(3, &[true], 0.5), Some(0));
        assert_eq!(choisir_pas(1, &[], 5.0), None);
    }
}
