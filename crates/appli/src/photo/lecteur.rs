// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Lecteur de séquence : ouvre les photos l'une après l'autre, dans le sens de la marche ou à rebours, à une vitesse
//! de 1 à 16 photos par seconde. Logique pure : l'instant est donné par l'appelant, l'ouverture des photos est dans
//! `main.rs` et le dessin dans `barre_lecture.rs`.

use std::time::{Duration, Instant};

use services::panoramax::Photo;

use crate::photo::voisines::{PHOTOS_DEVANT, Sens, voisine_dans_le_sens};

/// Vitesses de lecture demandées, en photos par seconde. Aux grandes vitesses, les photos pas encore prêtes sont
/// sautées (`choisir_pas`) : la charge du réseau reste bornée par la préparation des voisines, pas par la vitesse.
pub const VITESSES: [u32; 5] = [1, 2, 4, 8, 16];

/// Vitesse à partir de laquelle aucune image en haute définition n'est demandée : la photo passe avant qu'elle serve, et
/// ses tuiles retarderaient les photos suivantes.
const VITESSE_SANS_HD: u32 = 2;

/// Délai avant de revérifier si une photo est prête, quand le pas est déjà dû (valeur de départ, à ajuster à l'essai).
const ATTENTE_IMAGE: Duration = Duration::from_millis(30);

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

    /// Délai avant de revenir voir si un pas est possible ; `None` en pause. Avant l'échéance, c'est le temps restant, sans
    /// plancher : une image dessinée juste avant (photo reçue, souris) retarderait sinon le pas, et la lecture saccaderait.
    pub fn prochain_reveil(&self, maintenant: Instant) -> Option<Duration> {
        if self.en_pause {
            return None;
        }
        let reste = self.intervalle().saturating_sub(self.attente(maintenant));
        Some(if reste.is_zero() {
            ATTENTE_IMAGE
        } else {
            reste
        })
    }
}

/// Marche dans la séquence : son sens, la lecture éventuelle et sa vitesse.
pub struct Lecture {
    /// Sens de la dernière ouverture de la photo suivante ou précédente.
    sens: Sens,
    /// Lecture de la séquence, en cours ou en pause ; `None` si elle est arrêtée.
    lecteur: Option<Lecteur>,
    /// Vitesse choisie, en photos par seconde : gardée le temps de la séance.
    vitesse: u32,
    /// Sens de la barre d'espace : celui de la lecture, gardé en pause et au bout de la séquence, pour que la touche
    /// tenue ne reparte pas dans l'autre sens ; en avant sinon. La flèche ↓ seule ne le change pas.
    sens_espace: Sens,
}

impl Default for Lecture {
    fn default() -> Self {
        Self {
            sens: Sens::default(),
            lecteur: None,
            vitesse: VITESSES[0],
            sens_espace: Sens::Avant,
        }
    }
}

impl Lecture {
    pub fn sens(&self) -> Sens {
        self.sens
    }

    pub fn sens_espace(&self) -> Sens {
        self.sens_espace
    }

    pub fn lecteur(&self) -> Option<Lecteur> {
        self.lecteur
    }

    pub fn vitesse(&self) -> u32 {
        self.vitesse
    }

    /// La lecture tourne : ni arrêtée, ni en pause.
    pub fn en_cours(&self) -> bool {
        self.lecteur.is_some_and(|lecteur| !lecteur.en_pause)
    }

    /// La lecture tourne trop vite pour la haute définition.
    pub fn sans_hd(&self) -> bool {
        self.lecteur.is_some_and(|lecteur| lecteur.sans_hd())
    }

    /// Arrête la lecture ; la barre d'espace revient en avant.
    pub fn arreter(&mut self) {
        self.lecteur = None;
        self.sens_espace = Sens::Avant;
    }

    /// Arrête la lecture au bout de la séquence ; la barre d'espace garde son sens.
    pub fn finir(&mut self) {
        self.lecteur = None;
    }

    pub fn mettre_en_pause(&mut self) {
        if let Some(lecteur) = &mut self.lecteur {
            lecteur.mettre_en_pause();
        }
    }

    /// Note qu'un pas vient d'avoir lieu.
    pub fn marquer_pas(&mut self, maintenant: Instant) {
        if let Some(lecteur) = &mut self.lecteur {
            lecteur.marquer_pas(maintenant);
        }
    }

    /// Suit l'ouverture de la photo `id`, demandée par l'utilisateur depuis `affichee`. Une voisine immédiate (flèches,
    /// boutons) change seulement le sens et compte comme un pas ; toute autre photo arrête la lecture.
    pub fn suivre_la_demande(&mut self, affichee: Option<&Photo>, id: &str, maintenant: Instant) {
        let sens = affichee.and_then(|photo| {
            [Sens::Avant, Sens::Arriere]
                .into_iter()
                .find(|sens| voisine_dans_le_sens(photo, *sens) == Some(id))
        });
        let Some(sens) = sens else {
            self.arreter();
            return;
        };
        self.sens = sens;
        if let Some(lecteur) = &mut self.lecteur {
            lecteur.sens = sens;
            lecteur.marquer_pas(maintenant);
            self.sens_espace = sens;
        } else if sens == Sens::Avant {
            self.sens_espace = Sens::Avant;
        }
    }

    /// Exécute une commande de la barre de lecture.
    pub fn commander(&mut self, commande: Commande, affichee: Option<&Photo>, maintenant: Instant) {
        match commande {
            Commande::Lecture => match &mut self.lecteur {
                Some(lecteur) => lecteur.basculer_pause(maintenant),
                None => self.demarrer(affichee, maintenant),
            },
            Commande::Sens(sens) => {
                self.sens = sens;
                self.sens_espace = sens;
                self.lecteur
                    .get_or_insert_with(|| Lecteur::nouveau(sens, self.vitesse, maintenant))
                    .lire_dans_le_sens(sens, maintenant);
            }
            Commande::ChoisirVitesse(vitesse) => {
                self.vitesse = vitesse;
                if let Some(lecteur) = &mut self.lecteur {
                    lecteur.choisir_vitesse(vitesse);
                }
            }
            Commande::Vitesse => {}
        }
    }

    /// Lance la lecture dans le sens de la marche ; au bout de la séquence, dans l'autre sens.
    fn demarrer(&mut self, affichee: Option<&Photo>, maintenant: Instant) {
        let voisine = |sens| affichee.and_then(|photo| voisine_dans_le_sens(photo, sens));
        if voisine(self.sens).is_none() && voisine(self.sens.inverse()).is_some() {
            self.sens = self.sens.inverse();
        }
        self.sens_espace = self.sens;
        self.lecteur = Some(Lecteur::nouveau(self.sens, self.vitesse, maintenant));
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
    use geo::geodesie::LonLat;
    use services::panoramax::Voisine;

    use super::*;
    use crate::photo::essais::photo_pour_essai;

    /// Photo « b », entre « a » et « c » si elles sont demandées.
    fn photo(precedente: bool, suivante: bool) -> Photo {
        let voisine = |presente: bool, id: &str| {
            presente.then(|| Voisine {
                id: id.to_owned(),
                position: LonLat {
                    lon: 5.04,
                    lat: 47.32,
                },
            })
        };
        Photo {
            id: "b".to_owned(),
            precedente: voisine(precedente, "a"),
            suivante: voisine(suivante, "c"),
            ..photo_pour_essai(None).fiche
        }
    }

    #[test]
    fn une_voisine_change_le_sens_et_une_autre_photo_arrete_la_lecture() {
        let depart = Instant::now();
        let affichee = photo(true, true);
        let mut lecture = Lecture::default();
        lecture.commander(Commande::Lecture, Some(&affichee), depart);
        lecture.suivre_la_demande(Some(&affichee), "a", depart);
        assert_eq!(lecture.sens(), Sens::Arriere);
        let lecteur = lecture.lecteur().expect("lecture en cours");
        assert_eq!(lecteur.sens, Sens::Arriere);
        assert_eq!(lecteur.intervalles_dus(depart), 0, "la flèche est un pas");

        lecture.suivre_la_demande(Some(&affichee), "ailleurs", depart);
        assert!(lecture.lecteur().is_none());
        assert_eq!(lecture.sens(), Sens::Arriere, "le sens est gardé");
    }

    #[test]
    fn une_voisine_ne_lance_pas_la_lecture() {
        let mut lecture = Lecture::default();
        lecture.suivre_la_demande(Some(&photo(true, true)), "a", Instant::now());
        assert_eq!(lecture.sens(), Sens::Arriere);
        assert!(lecture.lecteur().is_none());
    }

    #[test]
    fn l_espace_suit_la_lecture_meme_en_pause_et_au_bout_de_la_sequence() {
        let maintenant = Instant::now();
        let affichee = photo(true, true);
        let mut lecture = Lecture::default();
        lecture.suivre_la_demande(Some(&affichee), "a", maintenant);
        assert_eq!(lecture.sens_espace(), Sens::Avant, "↓ seule");

        lecture.commander(Commande::Sens(Sens::Arriere), Some(&affichee), maintenant);
        assert_eq!(lecture.sens_espace(), Sens::Arriere);
        lecture.commander(Commande::Lecture, Some(&affichee), maintenant);
        assert!(!lecture.en_cours());
        assert_eq!(lecture.sens_espace(), Sens::Arriere, "en pause");
        lecture.finir();
        assert_eq!(lecture.sens_espace(), Sens::Arriere, "au bout");

        lecture.suivre_la_demande(Some(&affichee), "c", maintenant);
        assert_eq!(lecture.sens_espace(), Sens::Avant, "↑ remet en avant");
        lecture.commander(Commande::Sens(Sens::Arriere), Some(&affichee), maintenant);
        lecture.suivre_la_demande(Some(&affichee), "ailleurs", maintenant);
        assert_eq!(lecture.sens_espace(), Sens::Avant, "autre photo");
    }

    #[test]
    fn la_lecture_part_dans_l_autre_sens_au_bout_de_la_sequence() {
        for (precedente, suivante, attendu) in [
            (true, true, Sens::Avant),
            (true, false, Sens::Arriere),
            (false, true, Sens::Avant),
            (false, false, Sens::Avant),
        ] {
            let mut lecture = Lecture::default();
            let affichee = photo(precedente, suivante);
            lecture.commander(Commande::Lecture, Some(&affichee), Instant::now());
            assert_eq!(lecture.sens(), attendu, "{precedente} {suivante}");
            assert_eq!(lecture.lecteur().map(|l| l.sens), Some(attendu));
        }
    }

    #[test]
    fn la_vitesse_choisie_sert_a_la_lecture_suivante() {
        let maintenant = Instant::now();
        let mut lecture = Lecture::default();
        assert_eq!(lecture.vitesse(), 1);
        lecture.commander(Commande::ChoisirVitesse(8), None, maintenant);
        assert!(!lecture.en_cours());
        lecture.commander(Commande::Sens(Sens::Arriere), None, maintenant);
        assert!(lecture.en_cours() && lecture.sans_hd());
        assert_eq!(lecture.sens(), Sens::Arriere);
        assert_eq!(lecture.lecteur().map(|l| l.vitesse()), Some(8));
        lecture.commander(Commande::Lecture, None, maintenant);
        assert!(!lecture.en_cours() && lecture.lecteur().is_some());
        lecture.arreter();
        assert_eq!(lecture.vitesse(), 8);
    }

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
            lecteur.prochain_reveil(apres(depart, 400)),
            Some(Duration::from_millis(600))
        );
    }

    #[test]
    fn une_image_dessinee_juste_avant_l_echeance_ne_retarde_pas_le_pas() {
        let depart = Instant::now();
        let mut lecteur = Lecteur::nouveau(Sens::Avant, 16, depart);
        lecteur.marquer_pas(depart);
        assert_eq!(
            lecteur.prochain_reveil(apres(depart, 62)),
            Some(Duration::from_micros(500))
        );
        // Le pas est dû mais la photo n'est pas prête : on revient voir plus tard, sans redessiner en boucle.
        assert_eq!(
            lecteur.prochain_reveil(apres(depart, 63)),
            Some(ATTENTE_IMAGE)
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
        assert_eq!(lecteur.prochain_reveil(apres(depart, 5000)), None);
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
