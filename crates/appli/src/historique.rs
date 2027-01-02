// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! « Annuler » et « Refaire » : une pile par domaine (mesures, couche SIG, simulation), et un seul ordre chronologique
//! entre les deux premières. Outil « Simulation » actif, ils ne concernent que lui ; arrêté, jamais lui.

use std::sync::atomic::{AtomicU64, Ordering};

use eframe::egui::{Key, Modifiers, Ui};

use crate::mesures::mesure_hauteur::SessionHauteur;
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

    /// Gestes faits et annulés, en lecture seule.
    pub fn tous(&self) -> impl Iterator<Item = &T> {
        self.faits
            .iter()
            .chain(&self.defaits)
            .map(|(_, geste)| geste)
    }

    /// Gestes faits et annulés, pour reporter dans l'état qu'ils gardent un changement qui ne s'annule pas.
    pub fn tous_mut(&mut self) -> impl Iterator<Item = &mut T> {
        let tous = self.faits.iter_mut().chain(&mut self.defaits);
        tous.map(|(_, geste)| geste)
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
    /// Visées de l'objet en cours de relevé.
    Releve,
    Sig,
    Simulation,
}

/// Domaine du dernier geste fait ; aucun s'il est sur la couche SIG et qu'elle est bloquée.
fn a_annuler(hauteur: &SessionHauteur, sig: &SessionSig) -> Option<Domaine> {
    if hauteur.simulation.active() {
        return hauteur
            .simulation
            .dernier_geste()
            .map(|_| Domaine::Simulation);
    }
    [
        (hauteur.mesures.dernier_geste(), Domaine::Mesures),
        (hauteur.releve.pointage.dernier_geste(), Domaine::Releve),
        (sig.dernier_geste(), Domaine::Sig),
    ]
    .into_iter()
    .filter_map(|(numero, domaine)| Some((numero?, domaine)))
    .max_by_key(|&(numero, _)| numero)
    .map(|(_, domaine)| domaine)
    .filter(|domaine| *domaine != Domaine::Sig || !sig.gestes_bloques())
}

/// Domaine du premier geste à refaire ; aucun si un geste plus récent a été fait depuis dans un autre domaine, ou s'il
/// touche la couche SIG et qu'elle est bloquée : une visée ne revient pas sans l'objet qu'elle a placé.
fn a_refaire(hauteur: &SessionHauteur, sig: &SessionSig) -> Option<Domaine> {
    if hauteur.simulation.active() {
        return hauteur
            .simulation
            .geste_a_refaire()
            .map(|_| Domaine::Simulation);
    }
    let pointage = &hauteur.releve.pointage;
    let dernier = hauteur
        .mesures
        .dernier_geste()
        .max(pointage.dernier_geste())
        .max(sig.dernier_geste());
    [
        (hauteur.mesures.geste_a_refaire(), Domaine::Mesures),
        (pointage.geste_a_refaire(), Domaine::Releve),
        (sig.geste_a_refaire(), Domaine::Sig),
    ]
    .into_iter()
    .filter_map(|(numero, domaine)| Some((numero?, domaine)))
    .min_by_key(|&(numero, _)| numero)
    .filter(|&(numero, _)| Some(numero) > dernier)
    .map(|(_, domaine)| domaine)
    .filter(|domaine| {
        let touche_la_couche = match domaine {
            Domaine::Mesures | Domaine::Simulation => false,
            Domaine::Releve => hauteur
                .releve
                .sont_lies(pointage.geste_a_refaire(), sig.geste_a_refaire()),
            Domaine::Sig => true,
        };
        !touche_la_couche || !sig.gestes_bloques()
    })
}

pub fn peut_annuler(hauteur: &SessionHauteur, sig: &SessionSig) -> bool {
    a_annuler(hauteur, sig).is_some()
}

pub fn peut_refaire(hauteur: &SessionHauteur, sig: &SessionSig) -> bool {
    a_refaire(hauteur, sig).is_some()
}

/// Annule le dernier geste, mesure ou couche SIG ; l'objet relevé part avec la visée qui l'a placé.
pub fn annuler(hauteur: &mut SessionHauteur, sig: &mut SessionSig) {
    match a_annuler(hauteur, sig) {
        Some(Domaine::Mesures) => hauteur.mesures.annuler(),
        Some(Domaine::Releve) => hauteur.releve.pointage.annuler(),
        Some(Domaine::Sig) => {
            let releve = &mut hauteur.releve;
            let lies = releve.sont_lies(releve.pointage.dernier_geste(), sig.dernier_geste());
            sig.annuler();
            if lies {
                releve.pointage.annuler();
            }
        }
        Some(Domaine::Simulation) => hauteur.simulation.annuler(),
        None => {}
    }
}

/// Refait le dernier geste annulé, mesure ou couche SIG ; la visée qui a placé un objet revient avec lui.
pub fn refaire(hauteur: &mut SessionHauteur, sig: &mut SessionSig) {
    match a_refaire(hauteur, sig) {
        Some(Domaine::Mesures) => hauteur.mesures.refaire(),
        Some(Domaine::Releve) => {
            let releve = &mut hauteur.releve;
            let lies = releve.sont_lies(releve.pointage.geste_a_refaire(), sig.geste_a_refaire());
            releve.pointage.refaire();
            if lies {
                sig.refaire();
            }
        }
        Some(Domaine::Sig) => sig.refaire(),
        Some(Domaine::Simulation) => hauteur.simulation.refaire(),
        None => {}
    }
}

/// Ctrl+Z annule, Ctrl+Y ou Ctrl+Maj+Z refait. À n'appeler que hors saisie de texte.
pub fn raccourcis(ui: &Ui, hauteur: &mut SessionHauteur, sig: &mut SessionSig) {
    if !peut_annuler(hauteur, sig) && !peut_refaire(hauteur, sig) {
        return;
    }
    let a_refaire = ui.input_mut(|i| {
        i.consume_key(Modifiers::COMMAND, Key::Y)
            || i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)
    });
    if a_refaire {
        refaire(hauteur, sig);
    } else if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Z)) {
        annuler(hauteur, sig);
    }
}

#[cfg(test)]
mod tests {
    use geo::geodesie::LonLat;

    use super::*;
    use crate::mesures::mesure_carte::{MesureCarte, Resultat};
    use crate::sig::essais;

    fn mesurer(hauteur: &mut SessionHauteur) {
        hauteur.mesures.ajouter_carte(MesureCarte {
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
        let mut mesures = SessionHauteur::default();
        let mut sig = essais::session(&[(4.8, 47.0)]);
        let ici = LonLat {
            lon: 4.81,
            lat: 47.0,
        };
        assert!(!peut_annuler(&mesures, &sig));
        sig.ajouter_point_carte(ici);
        mesurer(&mut mesures);
        sig.ajouter_point_carte(ici);
        let etat =
            |m: &SessionHauteur, s: &SessionSig| (m.mesures.nombre_total(), nombre_objets(s));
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
        let mut mesures = SessionHauteur::default();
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
    fn outil_actif_seule_la_simulation_s_annule_arrete_jamais_elle() {
        let (simulation, _) = crate::simulation::essais::scene();
        let mut hauteur = SessionHauteur::default();
        hauteur.simulation = simulation;
        let mut sig = essais::session(&[(4.8, 47.0)]);
        sig.supprimer_objet(0);
        mesurer(&mut hauteur);
        hauteur
            .simulation
            .noter_le_geste(false, true, std::time::Instant::now());
        let etat =
            |h: &SessionHauteur, s: &SessionSig| (h.mesures.nombre_total(), nombre_objets(s));
        let autres = etat(&hauteur, &sig);
        let bord = |h: &SessionHauteur| h.simulation.saisie().bord.len();

        assert!(peut_annuler(&hauteur, &sig) && !peut_refaire(&hauteur, &sig));
        annuler(&mut hauteur, &mut sig);
        assert_eq!((bord(&hauteur), etat(&hauteur, &sig)), (0, autres));
        assert!(!peut_annuler(&hauteur, &sig));
        annuler(&mut hauteur, &mut sig);
        assert_eq!(etat(&hauteur, &sig), autres);
        refaire(&mut hauteur, &mut sig);
        assert_eq!((bord(&hauteur), etat(&hauteur, &sig)), (4, autres));

        hauteur.simulation.definir_active(false);
        annuler(&mut hauteur, &mut sig);
        annuler(&mut hauteur, &mut sig);
        assert_eq!(etat(&hauteur, &sig), (0, autres.1 + 1));
        assert!(!peut_annuler(&hauteur, &sig));
        assert_eq!(
            hauteur.simulation.saisie_de("a").map(|s| s.bord.len()),
            Some(4)
        );
    }

    #[test]
    fn un_nouveau_geste_ferme_la_piste_du_refaire_de_l_autre_domaine() {
        let mut mesures = SessionHauteur::default();
        let mut sig = essais::session(&[(4.8, 47.0)]);
        sig.supprimer_objet(0);
        annuler(&mut mesures, &mut sig);
        assert!(peut_refaire(&mesures, &sig));
        mesurer(&mut mesures);
        assert!(!peut_refaire(&mesures, &sig));
    }
}
