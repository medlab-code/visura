// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! « Annuler » et « Refaire » : une pile par domaine (mesures, couche SIG), et un seul ordre chronologique entre elles.

use std::sync::atomic::{AtomicU64, Ordering};

use eframe::egui::{Key, Modifiers, Ui};

use crate::mesures::mesure_hauteur::Mesures;
use crate::sig::SessionSig;

/// Nombre de gestes gardés par domaine.
const GESTES_MAX: usize = 200;

/// Numéro du prochain geste, tous domaines confondus.
static PROCHAIN_GESTE: AtomicU64 = AtomicU64::new(1);

/// Gestes d'un domaine, numérotés dans l'ordre où ils ont été faits. `T` est de quoi passer à l'autre état.
pub struct Historique<T> {
    faits: Vec<(u64, T)>,
    /// Gestes annulés, à refaire ; vidés par tout nouveau geste du domaine.
    defaits: Vec<(u64, T)>,
}

impl<T> Default for Historique<T> {
    fn default() -> Self {
        Self {
            faits: Vec::new(),
            defaits: Vec::new(),
        }
    }
}

impl<T> Historique<T> {
    /// Retient un geste nouveau ; rend son numéro.
    pub fn retenir(&mut self, avant: T) -> u64 {
        if self.faits.len() == GESTES_MAX {
            self.faits.remove(0);
        }
        let numero = PROCHAIN_GESTE.fetch_add(1, Ordering::Relaxed);
        self.faits.push((numero, avant));
        self.defaits.clear();
        numero
    }

    /// Annule le dernier geste : `appliquer` rétablit l'état d'avant et rend de quoi refaire.
    pub fn annuler(&mut self, appliquer: impl FnOnce(T) -> T) {
        if let Some((numero, avant)) = self.faits.pop() {
            self.defaits.push((numero, appliquer(avant)));
        }
    }

    /// Refait le dernier geste annulé : `appliquer` rend de quoi l'annuler.
    pub fn refaire(&mut self, appliquer: impl FnOnce(T) -> T) {
        if let Some((numero, apres)) = self.defaits.pop() {
            self.faits.push((numero, appliquer(apres)));
        }
    }

    /// Retire le dernier geste sans pouvoir le refaire.
    pub fn abandonner(&mut self) -> Option<T> {
        self.faits.pop().map(|(_, avant)| avant)
    }

    pub fn dernier_fait(&self) -> Option<u64> {
        self.faits.last().map(|(numero, _)| *numero)
    }

    pub fn prochain_a_refaire(&self) -> Option<u64> {
        self.defaits.last().map(|(numero, _)| *numero)
    }

    #[cfg(test)]
    pub fn nombre(&self) -> usize {
        self.faits.len()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Domaine {
    Mesures,
    Sig,
}

/// Domaine du dernier geste fait ; aucun s'il est sur la couche SIG et qu'elle est bloquée.
fn a_annuler(mesures: &Mesures, sig: &SessionSig) -> Option<Domaine> {
    let (m, s) = (mesures.dernier_geste(), sig.dernier_geste());
    if m.is_none() && s.is_none() {
        None
    } else if m > s {
        Some(Domaine::Mesures)
    } else {
        (!sig.gestes_bloques()).then_some(Domaine::Sig)
    }
}

/// Domaine du premier geste à refaire ; aucun si un geste plus récent a été fait depuis dans l'autre domaine.
fn a_refaire(mesures: &Mesures, sig: &SessionSig) -> Option<Domaine> {
    let dernier = mesures.dernier_geste().max(sig.dernier_geste());
    [
        (mesures.geste_a_refaire(), Domaine::Mesures),
        (sig.geste_a_refaire(), Domaine::Sig),
    ]
    .into_iter()
    .filter_map(|(numero, domaine)| Some((numero?, domaine)))
    .min_by_key(|&(numero, _)| numero)
    .filter(|&(numero, _)| Some(numero) > dernier)
    .map(|(_, domaine)| domaine)
    .filter(|domaine| *domaine != Domaine::Sig || !sig.gestes_bloques())
}

pub fn peut_annuler(mesures: &Mesures, sig: &SessionSig) -> bool {
    a_annuler(mesures, sig).is_some()
}

pub fn peut_refaire(mesures: &Mesures, sig: &SessionSig) -> bool {
    a_refaire(mesures, sig).is_some()
}

/// Annule le dernier geste, mesure ou couche SIG.
pub fn annuler(mesures: &mut Mesures, sig: &mut SessionSig) {
    match a_annuler(mesures, sig) {
        Some(Domaine::Mesures) => mesures.annuler(),
        Some(Domaine::Sig) => sig.annuler(),
        None => {}
    }
}

/// Refait le dernier geste annulé, mesure ou couche SIG.
pub fn refaire(mesures: &mut Mesures, sig: &mut SessionSig) {
    match a_refaire(mesures, sig) {
        Some(Domaine::Mesures) => mesures.refaire(),
        Some(Domaine::Sig) => sig.refaire(),
        None => {}
    }
}

/// Ctrl+Z annule, Ctrl+Y ou Ctrl+Maj+Z refait. À n'appeler que hors saisie de texte.
pub fn raccourcis(ui: &Ui, mesures: &mut Mesures, sig: &mut SessionSig) {
    if !peut_annuler(mesures, sig) && !peut_refaire(mesures, sig) {
        return;
    }
    let a_refaire = ui.input_mut(|i| {
        i.consume_key(Modifiers::COMMAND, Key::Y)
            || i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)
    });
    if a_refaire {
        refaire(mesures, sig);
    } else if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Z)) {
        annuler(mesures, sig);
    }
}

#[cfg(test)]
mod tests {
    use geo::geodesie::LonLat;

    use super::*;
    use crate::mesures::mesure_carte::{MesureCarte, Resultat};
    use crate::sig::essais;

    fn mesurer(mesures: &mut Mesures) {
        mesures.ajouter_carte(MesureCarte {
            nom: String::new(),
            points: Vec::new(),
            resultat: Resultat::Surface {
                aire: 1.0,
                perimetre: 4.0,
            },
            photo: None,
        });
    }

    fn nombre_objets(sig: &SessionSig) -> usize {
        sig.couche().unwrap().couche.objets.len()
    }

    #[test]
    fn mesures_et_couche_s_annulent_et_se_refont_dans_l_ordre() {
        let mut mesures = Mesures::default();
        let mut sig = essais::session(&[(4.8, 47.0)]);
        let ici = LonLat {
            lon: 4.81,
            lat: 47.0,
        };
        assert!(!peut_annuler(&mesures, &sig));
        sig.ajouter_point_carte(ici);
        mesurer(&mut mesures);
        sig.ajouter_point_carte(ici);
        let etat = |m: &Mesures, s: &SessionSig| (m.nombre_total(), nombre_objets(s));
        assert_eq!(etat(&mesures, &sig), (1, 3));
        for attendu in [(1, 2), (0, 2), (0, 1)] {
            annuler(&mut mesures, &mut sig);
            assert_eq!(etat(&mesures, &sig), attendu);
        }
        assert!(!peut_annuler(&mesures, &sig));
        for attendu in [(0, 2), (1, 2), (1, 3)] {
            refaire(&mut mesures, &mut sig);
            assert_eq!(etat(&mesures, &sig), attendu);
        }
        assert!(!peut_refaire(&mesures, &sig));
    }

    /// Les fiches PDF désignent les objets par leur rang : il ne doit pas changer pendant leur préparation.
    #[test]
    fn la_couche_bloquee_ne_change_ni_en_annulant_ni_en_refaisant() {
        let mut mesures = Mesures::default();
        let mut sig = essais::session(&[(4.8, 47.0), (4.9, 47.0)]);
        sig.supprimer_objet(0);
        sig.bloquer_les_gestes(true);
        assert!(!peut_annuler(&mesures, &sig));
        annuler(&mut mesures, &mut sig);
        assert_eq!(nombre_objets(&sig), 1);
        sig.bloquer_les_gestes(false);
        annuler(&mut mesures, &mut sig);
        assert_eq!(nombre_objets(&sig), 2);
        sig.bloquer_les_gestes(true);
        assert!(!peut_refaire(&mesures, &sig));
        refaire(&mut mesures, &mut sig);
        assert_eq!(nombre_objets(&sig), 2);
        // Une mesure faite entre-temps s'annule toujours.
        mesurer(&mut mesures);
        assert!(peut_annuler(&mesures, &sig));
    }

    #[test]
    fn un_nouveau_geste_ferme_la_piste_du_refaire_de_l_autre_domaine() {
        let mut mesures = Mesures::default();
        let mut sig = essais::session(&[(4.8, 47.0)]);
        sig.supprimer_objet(0);
        annuler(&mut mesures, &mut sig);
        assert!(peut_refaire(&mesures, &sig));
        mesurer(&mut mesures);
        assert!(!peut_refaire(&mesures, &sig));
    }
}
