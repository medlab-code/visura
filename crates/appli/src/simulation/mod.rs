// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Outil « Simulation » de la photo (`docs/SIMULATION.md`, lots S1 et S2) : caler le sol sur des traits, cliquer le bord
//! de chaussée, voir la ligne de référence et un tracé de contrôle (parallèle, ou le long du bord opposé cliqué), puis
//! poser des marquages peints dans la photo.
//!
//! Les anciennes lignes s'effacent et des masques font repasser la photo devant (lot S3). Des panneaux se posent sur
//! l'accotement, avec leurs mâts et leurs ombres (lot S4).
//!
//! Ici, l'état saisi et les gestes ; les calculs sont ceux de `coeur::simulation`.
//! - [`calcul`] : sol, calage, ligne de référence, tracés et marquage d'une saisie ;
//! - [`lecture`] : relief le long de la route, lu en tâche de fond ;
//! - [`amenagement`] : objets posés, réglages d'affichage et ce qu'il faut peindre ;
//! - [`formes`] : contour d'un objet dans la photo ;
//! - [`dessin`] : tracés dans la photo ;
//! - [`gestes`] : saisie à la souris ;
//! - [`panneau`] et [`panneau_amenagement`] : réglages et résultats ;
//! - [`enrobe`] : couleur de l'enrobé ;
//! - [`saisies`] : effacements, masques et points cliqués de la photo affichée ;
//! - [`source`] : couleur de la photo sur le sol, pour les effacements ;
//! - [`motifs`], [`rendu`], [`rendu_effacement`], [`rendu_peinture`] et [`rendu_masques`] : dessin par la carte graphique
//!   (`couche.wgsl`, `effacement.wgsl`, `peinture.wgsl`, `masques.wgsl`) ;
//! - [`panneau_saisies`] : réglages des effacements et des masques ;
//! - [`signaux`] et [`panneau_signaux`] : panneaux posés, leurs alertes et leurs réglages ;
//! - [`import`] et [`textures_panneaux`] : dessins importés et rastérisation des panneaux ;
//! - [`rendu_panneaux`] : leur dessin par la carte graphique (`panneaux.wgsl`) ;
//! - [`export`], [`cadrage`], [`legende`], [`composition`] et [`panneau_export`] : export avant/après en PNG.

pub mod amenagement;
pub mod cadrage;
mod calcul;
mod composition;
pub mod dessin;
mod enrobe;
pub mod export;
mod formes;
pub mod gestes;
mod import;
mod lecture;
mod legende;
mod motifs;
pub mod panneau;
mod panneau_amenagement;
mod panneau_export;
mod panneau_saisies;
mod panneau_signaux;
pub mod rendu;
mod rendu_effacement;
mod rendu_masques;
mod rendu_panneaux;
mod rendu_peinture;
mod saisies;
mod signaux;
mod source;
mod textures_panneaux;

use std::collections::HashMap;
use std::sync::Arc;

use coeur::dessus::projection::Projection;
use coeur::hauteur::Direction;
use coeur::simulation::couloir::Couloir;
use coeur::simulation::effacement::Effacement;
use coeur::simulation::masque::Masque;
use coeur::simulation::objets::ObjetPose;
use coeur::simulation::soleil::Soleil;
use coeur::simulation::traits::{Modulation, TRAITS_MIN};
use eframe::egui::Context;
use serde::{Deserialize, Serialize};
use services::ClientWeb;
use services::panoramax::Photo;

use crate::dessus::vue_dessus::{EtatCalage, PhotoCalee};
use crate::mesures::lectures::est_a_360;
use amenagement::Affichage;
use calcul::{Calcul, Entrees};
use gestes::Prise;
use import::{DessinImporte, Import};
use lecture::{Lectures, SansCouloir};

/// Décalage (m) du tracé de contrôle proposé au départ : à gauche du véhicule.
const DECALAGE_DE_DEPART: f64 = -3.0;
/// Décalage (m) le plus grand du tracé de contrôle, d'un côté ou de l'autre.
pub const DECALAGE_MAX: f64 = 15.0;

/// Ce que désignent les clics dans la photo.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pointage {
    /// Le début des traits d'une ligne discontinue, pour caler le sol.
    #[default]
    Traits,
    /// Le bord de la chaussée, pour la ligne de référence.
    Bord,
    /// Le bord opposé, que suit alors le tracé de contrôle.
    BordOppose,
    /// Les objets posés, qu'on choisit et qu'on glisse : les clics n'ajoutent aucun point.
    Objets,
    /// Les anciennes lignes à effacer.
    Effacements,
    /// Les contours où la photo repasse devant.
    Masques,
}

/// Ce que l'utilisateur a saisi sur une photo, dans l'ordre des clics.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Saisie {
    pub modulation: Modulation,
    pub traits: Vec<Direction>,
    pub bord: Vec<Direction>,
    #[serde(default)]
    pub bord_oppose: Vec<Direction>,
    /// Décalage (m) du tracé de contrôle, positif à droite du véhicule.
    pub decalage: f64,
    #[serde(default)]
    pub objets: Vec<ObjetPose>,
    #[serde(default)]
    pub effacements: Vec<Effacement>,
    #[serde(default)]
    pub masques: Vec<Masque>,
}

impl Default for Saisie {
    fn default() -> Self {
        Self {
            modulation: Modulation::T2,
            traits: Vec::new(),
            bord: Vec::new(),
            bord_oppose: Vec::new(),
            decalage: DECALAGE_DE_DEPART,
            objets: Vec::new(),
            effacements: Vec::new(),
            masques: Vec::new(),
        }
    }
}

#[derive(Default)]
struct EtatDeLaPhoto {
    saisie: Saisie,
    pointage: Pointage,
    /// Rang de l'objet choisi.
    choisi: Option<usize>,
    /// Rang de l'effacement et du masque que les clics allongent ; aucun : le prochain clic en commence un.
    effacement: Option<usize>,
    masque: Option<usize>,
}

/// La photo affichée à cette image.
struct Affichee {
    photo: String,
    /// Photo à 360° munie de son cap.
    possible: bool,
    /// Sa pose, une fois le calage de Visura fini.
    posee: Option<PhotoCalee>,
    /// Soleil à l'instant de la prise de vue ; `None` si la photo n'est pas datée.
    soleil: Option<Soleil>,
}

/// L'état de l'outil, tenu par `SessionHauteur`.
#[derive(Default)]
pub struct Simulation {
    active: bool,
    /// Saisie de chaque photo, par UUID entier.
    photos: HashMap<String, EtatDeLaPhoto>,
    lectures: Lectures,
    affichee: Option<Affichee>,
    calcul: Option<Calcul>,
    /// Ce que la souris saisit.
    prise: Prise,
    affichage: Affichage,
    pub export: export::Export,
    /// Dessins importés pendant la séance, jamais retirés : les panneaux les désignent par leur rang.
    importes: Arc<Vec<DessinImporte>>,
    import: Import,
}

impl Simulation {
    pub fn active(&self) -> bool {
        self.active
    }

    pub fn definir_active(&mut self, active: bool) {
        self.active = active;
        self.actualiser();
    }

    /// À chaque image : relève les lectures du relief, lance celle de la photo affichée si l'outil est actif, puis refait
    /// le calcul si la photo, sa pose ou son relief ont changé.
    pub fn avancer(
        &mut self,
        contexte: &Context,
        client: &Arc<ClientWeb>,
        affichee: Option<&Photo>,
        posee: Option<PhotoCalee>,
    ) {
        self.lectures.relever();
        self.export.relever();
        self.relever_l_import();
        if let Some(fiche) = affichee.filter(|fiche| self.active && possible(fiche)) {
            self.lectures.lancer_si_absente(contexte, client, fiche);
        }
        self.suivre(affichee, posee);
    }

    /// Retient la photo affichée et sa pose.
    fn suivre(&mut self, affichee: Option<&Photo>, posee: Option<PhotoCalee>) {
        self.affichee = affichee.map(|fiche| Affichee {
            photo: fiche.id.clone(),
            possible: possible(fiche),
            posee: posee
                .filter(|posee| posee.photo == fiche.id && posee.etat != EtatCalage::EnCours),
            soleil: signaux::soleil_de(fiche),
        });
        self.actualiser();
    }

    /// Refait le calcul de la photo affichée, seulement si ce dont il dépend a changé.
    fn actualiser(&mut self) {
        let Some(entrees) = self.entrees() else {
            self.calcul = None;
            return;
        };
        let saisie = self.saisie();
        let calcul_photo = entrees.photo.clone();
        match &mut self.calcul {
            Some(calcul) if calcul.entrees == entrees => {
                calcul.regler_le_controle(saisie.decalage, &saisie.bord_oppose);
            }
            _ => {
                let calcul = Calcul::nouveau(entrees, saisie.decalage, &saisie.bord_oppose);
                self.calcul = Some(calcul);
            }
        }
        self.dresser(&calcul_photo);
    }

    /// Ce dont le calcul dépend ; `None` outil arrêté, sans pose ou sans rien de saisi.
    fn entrees(&self) -> Option<Entrees> {
        let affichee = self.affichee.as_ref().filter(|_| self.active)?;
        let posee = affichee.posee.as_ref()?;
        let saisie = &self.photos.get(&affichee.photo)?.saisie;
        Some(Entrees {
            photo: affichee.photo.clone(),
            pose: posee.pose,
            couloir: self.couloir(),
            contour: posee.contour,
            modulation: saisie.modulation,
            traits: saisie.traits.clone(),
            bord: saisie.bord.clone(),
        })
    }

    /// Relief de la photo affichée ; `None` s'il n'est pas lu, ou si la pose suppose un sol plat.
    fn couloir(&self) -> Option<Arc<Couloir>> {
        let affichee = self.affichee.as_ref()?;
        affichee
            .posee
            .as_ref()?
            .pose
            .sol_plat
            .is_none()
            .then_some(())?;
        match self.lectures.issue(&affichee.photo)? {
            Ok(couloir) => Some(Arc::clone(couloir)),
            Err(_) => None,
        }
    }

    // -- Gestes --------------------------------------------------------------------------------------------------

    /// Applique `geste` à la saisie de la photo affichée.
    fn modifier(&mut self, geste: impl FnOnce(&mut EtatDeLaPhoto)) {
        let Some(affichee) = &self.affichee else {
            return;
        };
        geste(self.photos.entry(affichee.photo.clone()).or_default());
        self.actualiser();
    }

    pub fn choisir_le_pointage(&mut self, pointage: Pointage) {
        self.modifier(|etat| etat.pointage = pointage);
    }

    pub fn choisir_la_modulation(&mut self, modulation: Modulation) {
        self.modifier(|etat| etat.saisie.modulation = modulation);
    }

    pub fn regler_le_decalage(&mut self, decalage: f64) {
        self.modifier(|etat| etat.saisie.decalage = decalage.clamp(-DECALAGE_MAX, DECALAGE_MAX));
    }

    /// Relance la lecture du relief de la photo affichée.
    pub fn reessayer_la_lecture(&mut self) {
        if let Some(affichee) = &self.affichee {
            self.lectures.oublier(&affichee.photo);
        }
    }

    // -- Lecture de l'état ---------------------------------------------------------------------------------------

    fn etat_affiche(&self) -> Option<&EtatDeLaPhoto> {
        self.photos.get(&self.affichee.as_ref()?.photo)
    }

    /// Saisie de la photo affichée (vide tant que rien n'y est fait).
    pub fn saisie(&self) -> Saisie {
        self.etat_affiche()
            .map_or_else(Saisie::default, |etat| etat.saisie.clone())
    }

    /// Saisie d'une photo, si elle en a une.
    pub fn saisie_de(&self, photo: &str) -> Option<&Saisie> {
        self.photos.get(photo).map(|etat| &etat.saisie)
    }

    pub fn pointage(&self) -> Pointage {
        self.etat_affiche()
            .map_or_else(Pointage::default, |etat| etat.pointage)
    }

    /// Calcul de la photo affichée, outil actif.
    fn calcul(&self) -> Option<&Calcul> {
        self.calcul.as_ref()
    }

    /// Le tracé de contrôle suit le bord opposé cliqué.
    fn bord_oppose_clique(&self) -> bool {
        self.calcul()
            .is_some_and(|calcul| calcul.bord_oppose.is_some())
    }

    /// Photo affichée sur laquelle on peut simuler.
    fn photo_possible(&self) -> bool {
        self.affichee.as_ref().is_some_and(|a| a.possible)
    }

    fn posee(&self) -> Option<&PhotoCalee> {
        self.affichee.as_ref()?.posee.as_ref()
    }

    /// Verticale vraie dans le repère de `photo` (droite, haut, avant), pour redresser sa vue ; `None` : ne pas la
    /// redresser (outil arrêté, case décochée ou photo pas encore calée). Sans la correction des traits, pour que l'image
    /// ne bouge pas pendant qu'on les clique.
    pub fn zenith(&self, photo: &str) -> Option<[f64; 3]> {
        let affichee = self.affichee.as_ref()?;
        let voulue = self.active && self.affichage.image_redressee && affichee.photo == photo;
        let pose = affichee.posee.as_ref().filter(|_| voulue)?.pose;
        Some(Projection::nouvelle(pose.verticale_vraie, pose.cap).direction_photo([0.0, 0.0, 1.0]))
    }

    /// Issue de la lecture du relief de la photo affichée ; `None` tant qu'elle est en cours.
    fn relief(&self) -> Option<Result<(), &SansCouloir>> {
        let issue = self.lectures.issue(&self.affichee.as_ref()?.photo)?;
        Some(issue.as_ref().map(|_| ()))
    }

    /// Consigne d'une ligne en haut de la photo.
    pub fn consigne(&self, possible: bool) -> String {
        if !possible {
            return "La simulation demande une photo à 360° qui a son cap".to_owned();
        }
        if self.posee().is_none() {
            return "Calage de la photo en cours…".to_owned();
        }
        let saisie = self.saisie();
        let calage = self.calcul().and_then(|calcul| calcul.calage.as_ref());
        match self.pointage() {
            Pointage::Traits => match calage {
                Some(Ok(_)) => {
                    "Sol calé : ajoutez des traits, ou passez au bord de chaussée dans le panneau"
                        .to_owned()
                }
                Some(Err(_)) if saisie.traits.len() >= TRAITS_MIN => {
                    "Calage refusé : voir le panneau".to_owned()
                }
                _ => format!(
                    "Cliquez le début d'au moins {TRAITS_MIN} traits successifs d'une ligne discontinue ({} cliqués)",
                    saisie.traits.len()
                ),
            },
            Pointage::Bord if saisie.bord.len() < 2 => {
                "Cliquez des points le long du bord de chaussée".to_owned()
            }
            Pointage::Bord if self.bord_oppose_clique() => {
                "Ajoutez des points au bord de chaussée".to_owned()
            }
            Pointage::Bord => {
                "Glissez le tracé bleu pour l'écarter, ou ajoutez des points au bord".to_owned()
            }
            Pointage::BordOppose if saisie.bord_oppose.len() < 2 => {
                "Cliquez des points le long du bord opposé".to_owned()
            }
            Pointage::BordOppose => {
                "Ajoutez des points au bord opposé, ou passez à l'aménagement".to_owned()
            }
            Pointage::Objets if saisie.objets.is_empty() => {
                "Ajoutez une bande, une ligne, un motif ou un panneau de signalisation".to_owned()
            }
            Pointage::Objets => {
                "Glissez une ligne, un motif ou un panneau pour le déplacer".to_owned()
            }
            Pointage::Effacements if self.points_en_cours().len() < 2 => {
                "Cliquez au moins deux points le long de l'ancienne ligne".to_owned()
            }
            Pointage::Effacements => {
                "Ajoutez ou glissez des points, ou commencez une « Nouvelle ligne » dans le panneau"
                    .to_owned()
            }
            Pointage::Masques if self.points_en_cours().len() < 3 => {
                "Entourez ce qui passe devant la peinture : au moins trois points".to_owned()
            }
            Pointage::Masques => {
                "Ajoutez ou glissez des points, ou commencez un « Nouveau masque » dans le panneau"
                    .to_owned()
            }
        }
    }
}

/// On ne simule que sur une photo à 360° munie de son cap.
fn possible(fiche: &Photo) -> bool {
    est_a_360(fiche) && fiche.cap_de_mesure().is_some()
}

#[cfg(test)]
pub mod essais;
#[cfg(test)]
mod essais_du_rendu;
