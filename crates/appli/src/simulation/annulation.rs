// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! « Annuler » et « Refaire » de la simulation : l'état saisi entier est retenu quand il a changé et que la souris est
//! relâchée.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use coeur::simulation::repere_de_vue::RepereDeVue;

use crate::historique::Historique;
use crate::simulation::gestes::Prise;
use crate::simulation::vues::{Amenagement, Teintes};
use crate::simulation::{Saisie, Simulation};

/// Temps sous lequel deux changements sans clic (molette, clavier) font un seul geste : choix de Visura.
const DANS_LE_MEME_GESTE: Duration = Duration::from_millis(500);

/// Ce qui est saisi sur une photo.
#[derive(Clone, PartialEq)]
struct VueSaisie {
    /// Sans les objets quand un aménagement les donne.
    saisie: Saisie,
    amenagement: Option<u32>,
    repere: RepereDeVue,
    origine_calculee: Option<f64>,
    teintes: Teintes,
}

/// Tout l'état saisi.
#[derive(Clone, Default, PartialEq)]
pub struct Instantane {
    amenagements: BTreeMap<u32, Amenagement>,
    /// Les seules photos où quelque chose est saisi.
    vues: BTreeMap<String, VueSaisie>,
    /// (largeur, hauteur) des dessins importés, à leur rang.
    tailles: Vec<[f64; 2]>,
}

#[derive(Default)]
pub struct Annulation {
    historique: Historique<Instantane>,
    /// Dernier état retenu.
    retenu: Instantane,
    /// Augmentée par les gestes ; `comparee` : celle du dernier examen.
    revision: u64,
    comparee: u64,
    /// Instant du dernier geste retenu.
    dernier: Option<Instant>,
    /// Un clic a eu lieu depuis.
    clic: bool,
}

impl Annulation {
    pub(super) fn noter_un_changement(&mut self) {
        self.revision += 1;
    }

    /// Le prochain changement fait un geste à lui, même sans clic et aussitôt après un autre.
    pub(super) fn commencer_un_geste(&mut self) {
        self.clic = true;
    }

    /// Augmente à chaque changement de ce qui est saisi.
    pub(super) fn revision(&self) -> u64 {
        self.revision
    }
}

impl Simulation {
    /// L'état présent devient le point de départ : rien à annuler de ce qui l'a mis là.
    pub(super) fn partir_de_l_etat_present(&mut self) {
        self.annulation.retenu = self.instantane();
        self.annulation.comparee = self.annulation.revision;
    }

    fn instantane(&self) -> Instantane {
        let vues = self
            .photos
            .iter()
            .filter_map(|(photo, etat)| {
                let mut saisie = etat.saisie.clone();
                if etat.amenagement.is_some() {
                    saisie.objets.clear();
                }
                let vierge = etat.amenagement.is_none()
                    && saisie == Saisie::default()
                    && etat.teintes == etat.teintes_de_depart;
                let vue = VueSaisie {
                    saisie,
                    amenagement: etat.amenagement,
                    repere: etat.repere,
                    origine_calculee: etat.origine_calculee,
                    teintes: etat.teintes,
                };
                (!vierge).then(|| (photo.clone(), vue))
            })
            .collect();
        Instantane {
            amenagements: self.amenagements.clone(),
            vues,
            tailles: self.dimensions_importees(),
        }
    }

    /// À chaque image, après l'interface : retient le geste fini. `tenue` : un bouton de la souris est enfoncé ;
    /// `clic` : un bouton vient d'être enfoncé ou lâché.
    pub fn noter_le_geste(&mut self, tenue: bool, clic: bool, maintenant: Instant) {
        self.annulation.clic |= clic;
        if tenue || self.annulation.revision == self.annulation.comparee {
            return;
        }
        self.annulation.comparee = self.annulation.revision;
        let courant = self.instantane();
        let annulation = &mut self.annulation;
        if courant == annulation.retenu {
            return;
        }
        let meme_geste = !annulation.clic
            && annulation
                .dernier
                .is_some_and(|d| maintenant.duration_since(d) < DANS_LE_MEME_GESTE);
        let avant = std::mem::replace(&mut annulation.retenu, courant);
        if !meme_geste {
            annulation.historique.retenir(avant);
        }
        annulation.dernier = Some(maintenant);
        annulation.clic = false;
    }

    /// Numéro du dernier geste, `None` s'il n'y a rien à annuler.
    pub fn dernier_geste(&self) -> Option<u64> {
        self.annulation.historique.dernier_fait()
    }

    pub fn geste_a_refaire(&self) -> Option<u64> {
        self.annulation.historique.prochain_a_refaire()
    }

    pub fn annuler(&mut self) {
        self.passer(true);
    }

    pub fn refaire(&mut self) {
        self.passer(false);
    }

    fn passer(&mut self, en_arriere: bool) {
        // Un geste pas encore retenu passe d'abord dans l'historique
        self.noter_le_geste(false, true, Instant::now());
        let mut historique = std::mem::take(&mut self.annulation.historique);
        let echanger = |autre| {
            let courant = self.instantane();
            self.retablir(autre);
            courant
        };
        if en_arriere {
            historique.annuler(echanger);
        } else {
            historique.refaire(echanger);
        }
        self.annulation.historique = historique;
        self.annulation.retenu = self.instantane();
        // La séance s'enregistre d'après la révision
        self.annulation.noter_un_changement();
        self.annulation.comparee = self.annulation.revision;
        self.annulation.dernier = None;
    }

    fn retablir(&mut self, instantane: Instantane) {
        self.pied_attendu = None;
        self.brouillons.clear();
        self.amenagements = instantane.amenagements;
        for (photo, etat) in &mut self.photos {
            let Some(vue) = instantane.vues.get(photo) else {
                etat.saisie = Saisie::default();
                etat.amenagement = None;
                etat.repere = RepereDeVue::default();
                etat.origine_calculee = None;
                etat.teintes = etat.teintes_de_depart;
                continue;
            };
            etat.saisie = vue.saisie.clone();
            etat.amenagement = vue.amenagement;
            etat.repere = vue.repere;
            etat.origine_calculee = vue.origine_calculee;
            etat.teintes = vue.teintes;
        }
        for (dessin, taille) in Arc::make_mut(&mut self.importes)
            .iter_mut()
            .zip(instantane.tailles)
        {
            dessin.regler_la_largeur(taille[0]);
        }
        let ids: Vec<u32> = self.amenagements.keys().copied().collect();
        for id in ids {
            self.recopier(id, None);
        }
        // Une fois les objets des aménagements recopiés dans les vues
        for etat in self.photos.values_mut() {
            etat.borner_les_choix();
            etat.noter_le_depart();
        }
        self.prise = Prise::default();
        self.charger_la_vue();
        self.actualiser();
    }
}
