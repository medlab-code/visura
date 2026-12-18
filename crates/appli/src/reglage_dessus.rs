// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Réglettes de tangage et de roulis de la vue du dessus : réglage retenu par séquence d'une session à l'autre (texte du
//! stockage d'eframe), ou par photo pour la session seulement quand la photo n'a pas de séquence ; pas de la molette.

use std::collections::HashMap;

#[cfg(test)]
use coeur::dessus::pose::tangage_retenu;
use coeur::dessus::pose::{REGLETTE_MAX, REGLETTE_MIN, REGLETTE_PAS, Reglage};
use eframe::egui::{Event, MouseWheelUnit};

/// Clé du réglage par séquence dans le stockage de l'application : une ligne `séquence tangage roulis` par séquence,
/// la plus récemment réglée en dernier ; le tangage vaut `_` quand c'est celui du profil.
pub const CLE_REGLAGES_DESSUS: &str = "reglages_dessus";

/// Nombre maximal de séquences dont le réglage est retenu : la plus anciennement réglée est oubliée la première (valeur
/// de départ, à ajuster à l'essai).
pub const SEQUENCES_MAX: usize = 200;

/// Réglages des réglettes : par séquence (gardés d'une session à l'autre) et par photo sans séquence (session seule).
#[derive(Default)]
pub struct Reglages {
    /// Du plus ancien au plus récent.
    sequences: Vec<(String, Reglage)>,
    photos: HashMap<String, Reglage>,
}

impl Reglages {
    /// Relit le texte enregistré par [`Reglages::texte`] ; une ligne illisible est ignorée, et seules les
    /// [`SEQUENCES_MAX`] dernières séquences sont gardées.
    pub fn lire(texte: &str) -> Self {
        let mut reglages = Self::default();
        for (sequence, reglage) in texte.lines().filter_map(lire_une_ligne) {
            reglages.retenir_sequence(sequence, reglage);
        }
        reglages
    }

    /// Texte à enregistrer dans le stockage.
    pub fn texte(&self) -> String {
        self.sequences
            .iter()
            .map(|(sequence, reglage)| {
                let tangage = reglage.tangage.map_or("_".to_owned(), |t| t.to_string());
                format!("{sequence} {tangage} {}\n", reglage.roulis)
            })
            .collect()
    }

    /// Réglage de la photo : celui de sa séquence, ou celui de la photo si elle n'a pas de séquence.
    pub fn de(&self, photo: &str, sequence: Option<&str>) -> Reglage {
        match sequence {
            Some(sequence) => self
                .sequences
                .iter()
                .find(|(autre, _)| autre == sequence)
                .map(|(_, reglage)| *reglage),
            None => self.photos.get(photo).copied(),
        }
        .unwrap_or_default()
    }

    pub fn definir(&mut self, photo: &str, sequence: Option<&str>, reglage: Reglage) {
        match sequence {
            Some(sequence) => self.retenir_sequence(sequence.to_owned(), reglage),
            None => {
                self.photos.insert(photo.to_owned(), reglage);
            }
        }
    }

    /// Retient le réglage de la séquence en dernier ; un réglage par défaut n'est pas retenu.
    fn retenir_sequence(&mut self, sequence: String, reglage: Reglage) {
        self.sequences.retain(|(autre, _)| *autre != sequence);
        if reglage == Reglage::default() {
            return;
        }
        if self.sequences.len() == SEQUENCES_MAX {
            self.sequences.remove(0);
        }
        self.sequences.push((sequence, reglage));
    }
}

fn lire_une_ligne(ligne: &str) -> Option<(String, Reglage)> {
    let mut champs = ligne.split(' ');
    let (sequence, tangage, roulis) = (champs.next()?, champs.next()?, champs.next()?);
    if sequence.is_empty() || champs.next().is_some() {
        return None;
    }
    let nombre_fini = |texte: &str| texte.parse::<f64>().ok().filter(|v| v.is_finite());
    let tangage = match tangage {
        "_" => None,
        texte => Some(nombre_fini(texte)?),
    };
    let reglage = Reglage {
        tangage,
        roulis: nombre_fini(roulis)?,
    };
    Some((sequence.to_owned(), reglage))
}

/// Remise de la réglette de tangage : retour à la valeur du profil (`None`), qui n'est pas un tangage de 0° réglé.
pub fn tangage_remis(reglage: Reglage) -> Reglage {
    Reglage {
        tangage: None,
        ..reglage
    }
}

/// Remise de la réglette de roulis à 0°.
pub fn roulis_remis(reglage: Reglage) -> Reglage {
    Reglage {
        roulis: 0.0,
        ..reglage
    }
}

/// Nombre de crans de molette (positif : vers le haut) dans les événements de l'image. Seule une molette à crans compte ;
/// un pavé tactile, qui envoie des glissements fins, ne règle rien.
pub fn crans_de_molette(evenements: &[Event]) -> i32 {
    evenements
        .iter()
        .map(|evenement| match evenement {
            Event::MouseWheel {
                unit: MouseWheelUnit::Line,
                delta,
                ..
            } if delta.y != 0.0 => delta.y.signum() as i32,
            _ => 0,
        })
        .sum()
}

/// Valeur de la réglette après `crans` pas de [`REGLETTE_PAS`], ramenée sur la grille des pas et bornée.
pub fn regler_par_crans(valeur: f64, crans: i32) -> f64 {
    let pas = (valeur / REGLETTE_PAS).round() + f64::from(crans);
    (pas * REGLETTE_PAS).clamp(REGLETTE_MIN, REGLETTE_MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Modifiers, Vec2};

    fn reglage(tangage: Option<f64>, roulis: f64) -> Reglage {
        Reglage { tangage, roulis }
    }

    #[test]
    fn le_texte_enregistre_fait_l_aller_retour() {
        let mut reglages = Reglages::default();
        reglages.definir("p1", Some("seq-a"), reglage(Some(-1.25), 0.5));
        reglages.definir("p2", Some("seq-b"), reglage(None, -0.05));
        let relus = Reglages::lire(&reglages.texte());
        assert_eq!(relus.de("p1", Some("seq-a")), reglage(Some(-1.25), 0.5));
        assert_eq!(relus.de("p9", Some("seq-b")), reglage(None, -0.05));
        assert_eq!(relus.texte(), reglages.texte());
    }

    #[test]
    fn la_photo_prend_le_reglage_de_sa_sequence() {
        let mut reglages = Reglages::default();
        reglages.definir("p1", Some("seq"), reglage(Some(1.0), 0.0));
        assert_eq!(reglages.de("p2", Some("seq")).tangage, Some(1.0));
        assert_eq!(reglages.de("p2", Some("autre")), Reglage::default());
    }

    #[test]
    fn une_photo_sans_sequence_garde_son_reglage_pour_la_session_seulement() {
        let mut reglages = Reglages::default();
        reglages.definir("p1", None, reglage(None, 1.5));
        assert_eq!(reglages.de("p1", None).roulis, 1.5);
        assert_eq!(reglages.de("p2", None), Reglage::default());
        assert_eq!(reglages.texte(), "");
    }

    #[test]
    fn la_plus_ancienne_sequence_est_oubliee_apres_deux_cents() {
        let mut reglages = Reglages::default();
        for rang in 0..=SEQUENCES_MAX {
            reglages.definir("p", Some(&format!("seq-{rang}")), reglage(None, 1.0));
        }
        assert_eq!(reglages.texte().lines().count(), SEQUENCES_MAX);
        assert_eq!(reglages.de("p", Some("seq-0")), Reglage::default());
        assert_eq!(reglages.de("p", Some("seq-1")).roulis, 1.0);
        // Réglée de nouveau, une séquence redevient la plus récente et la plus ancienne part ensuite.
        reglages.definir("p", Some("seq-1"), reglage(None, 2.0));
        reglages.definir("p", Some("nouvelle"), reglage(None, 1.0));
        assert_eq!(reglages.de("p", Some("seq-1")).roulis, 2.0);
        assert_eq!(reglages.de("p", Some("seq-2")), Reglage::default());
        // Un texte trop long est coupé à la relecture, en gardant les dernières
        let long: String = (0..SEQUENCES_MAX + 5)
            .map(|r| format!("s{r} _ 1\n"))
            .collect();
        let relus = Reglages::lire(&long);
        assert_eq!(relus.de("p", Some("s4")), Reglage::default());
        assert_eq!(relus.de("p", Some("s5")).roulis, 1.0);
    }

    #[test]
    fn une_valeur_illisible_est_ignoree() {
        let texte = "bonne 1.5 0.5\nmauvaise abc 0.5\nvide\nnan NaN 0\ninf 0 inf\ntrop 1 2 3\nautre _ -0.25\n";
        let reglages = Reglages::lire(texte);
        assert_eq!(reglages.de("p", Some("bonne")), reglage(Some(1.5), 0.5));
        assert_eq!(reglages.de("p", Some("autre")), reglage(None, -0.25));
        assert_eq!(reglages.texte().lines().count(), 2);
    }

    #[test]
    fn un_reglage_remis_a_zero_n_est_plus_retenu() {
        let mut reglages = Reglages::default();
        reglages.definir("p", Some("seq"), reglage(Some(0.0), 0.0));
        assert_eq!(
            reglages.texte().lines().count(),
            1,
            "0° réglé n'est pas la valeur du profil"
        );
        reglages.definir("p", Some("seq"), Reglage::default());
        assert_eq!(reglages.texte(), "");
    }

    #[test]
    fn la_remise_du_tangage_rend_celui_du_profil_et_non_zero() {
        let profil = coeur::dessus::profils::profils()
            .iter()
            .find(|p| p.tangage != 0.0)
            .expect("un profil du site a un tangage");
        let regle = reglage(Some(0.0), 1.0);
        assert_eq!(tangage_retenu(Some(profil), regle), 0.0);
        let remis = tangage_remis(regle);
        assert_eq!(remis, reglage(None, 1.0));
        assert_eq!(tangage_retenu(Some(profil), remis), profil.tangage);
        assert_eq!(roulis_remis(regle), reglage(Some(0.0), 0.0));
    }

    fn molette(unite: MouseWheelUnit, y: f32) -> Event {
        Event::MouseWheel {
            unit: unite,
            delta: Vec2::new(0.0, y),
            phase: eframe::egui::TouchPhase::Move,
            source: eframe::egui::MouseWheelSource::Wheel,
            modifiers: Modifiers::NONE,
        }
    }

    #[test]
    fn la_molette_compte_un_pas_par_cran() {
        let evenements = [
            molette(MouseWheelUnit::Line, 1.0),
            molette(MouseWheelUnit::Line, 2.0),
            molette(MouseWheelUnit::Line, -1.0),
            molette(MouseWheelUnit::Point, 40.0),
        ];
        assert_eq!(crans_de_molette(&evenements), 1);
        assert_eq!(regler_par_crans(0.0, 1), 0.05);
        assert_eq!(regler_par_crans(0.3, -1), 0.25);
        assert_eq!(regler_par_crans(REGLETTE_MAX, 3), REGLETTE_MAX);
        assert_eq!(regler_par_crans(REGLETTE_MIN, -1), REGLETTE_MIN);
    }
}
