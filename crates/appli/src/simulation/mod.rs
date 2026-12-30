// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Outil « Simulation » de la photo (`docs/SIMULATION.md`, lots S1 et S2) : caler le sol sur des traits, cliquer le bord
//! de chaussée, voir la ligne de référence et un tracé de contrôle (parallèle, ou le long du bord opposé cliqué), puis
//! poser des marquages peints dans la photo.
//!
//! Les anciennes lignes s'effacent et des masques font repasser la photo devant (lot S3). Des panneaux se posent sur
//! l'accotement, avec leurs mâts et leurs ombres (lot S4). Un tampon ôte un objet de la photo (lot S6), sans ligne de
//! référence : rebouché d'après ses alentours ([`retrait`]), ou recouvert d'un morceau voisin.
//!
//! Ici, l'état saisi et les gestes ; les calculs sont ceux de `coeur::simulation`.
//! - [`calcul`] : sol, calage, ligne de référence, tracés et marquage d'une saisie ;
//! - [`lecture`] : relief le long de la route, lu en tâche de fond ;
//! - [`amenagement`] : objets posés, réglages d'affichage et ce qu'il faut peindre ;
//! - [`formes`] : contour d'un objet dans la photo ;
//! - [`dessin`] : tracés dans la photo ;
//! - [`gestes`] : saisie à la souris ; [`toucher`] : ce qui est sous le pointeur ;
//! - [`cote`] : cote de l'objet au bord de la route ;
//! - [`manipulation`] : copie de l'objet et flèches du clavier ;
//! - [`barre_affichage`] : « Repères » et « Voir l'avant », à côté de la barre de lecture ;
//! - [`etape`] : les quatre étapes (caler, retoucher, aménager, présenter), leurs touches et les points à vérifier ;
//! - [`panneau`] : en-tête, étapes et pied du panneau ; son contenu dans [`panneau_caler`], [`panneau_retoucher`],
//!   [`panneau_amenagement`], [`panneau_objet`] et [`panneau_presenter`] ; [`panneau_composants`] et [`vignettes`] ;
//! - [`enrobe`] : couleur de l'enrobé ;
//! - [`saisies`] : effacements, tampons, masques et points cliqués de la photo affichée ;
//! - [`vues`] et [`panneau_vues`] : un aménagement partagé entre plusieurs photos ;
//! - [`annulation`] : « Annuler » et « Refaire » de l'état saisi ;
//! - [`format`] : la simulation gardée dans un fichier (dossier de travail et séance) ;
//! - [`reprise`] : ajout d'une simulation gardée à l'état ;
//! - [`seance`] : ce qui est gardé d'une séance à l'autre ;
//! - [`rebouchages`], [`retrait`] et [`retrait_pixels`] : objets ôtés et lignes effacées rebouchés d'après les
//!   alentours, sur un fil à part ;
//! - [`source`] : couleur de la photo sur le sol et dans une direction, pour les effacements et les tampons ;
//! - [`motifs`], [`rendu`], [`rendu_tampons`], [`rendu_effacement`], [`rendu_pieces`], [`rendu_peinture`] et [`rendu_masques`] : dessin par
//!   la carte graphique (`couche.wgsl`, `tampon.wgsl`, `effacement.wgsl`, `pieces.wgsl`, `peinture.wgsl`, `masques.wgsl`) ;
//! - [`signaux`] et [`panneau_signaux`] : panneaux posés, leurs alertes et leurs réglages ;
//! - [`carrefour`] : panneaux posés d'un clic au sol, sans ligne de référence ;
//! - [`panneau_texte`] : saisie des panneaux à texte ;
//! - [`catalogue`] : la fenêtre où choisir un panneau ;
//! - [`import`] et [`textures_panneaux`] : dessins importés et rastérisation des panneaux ;
//! - [`rendu_panneaux`] : leur dessin par la carte graphique (`panneaux.wgsl`) ;
//! - [`volet`] : avant à gauche, projet à droite d'un trait qu'on glisse ;
//! - [`export`], [`file_de_vues`], [`cadrage`], [`legende`] et [`composition`] : images avant/après en PNG, de toutes les
//!   vues cochées.

pub mod amenagement;
mod annulation;
pub mod barre_affichage;
pub mod cadrage;
mod calcul;
mod carrefour;
pub mod catalogue;
mod composition;
pub mod cote;
pub mod dessin;
mod enrobe;
mod etape;
pub mod export;
pub mod file_de_vues;
pub mod format;
mod formes;
pub mod gestes;
mod import;
mod lecture;
mod legende;
mod manipulation;
mod motifs;
pub mod panneau;
mod panneau_amenagement;
mod panneau_caler;
mod panneau_composants;
mod panneau_images;
mod panneau_objet;
mod panneau_presenter;
mod panneau_retoucher;
mod panneau_signaux;
mod panneau_texte;
mod panneau_vues;
mod rebouchages;
pub mod rendu;
mod rendu_effacement;
mod rendu_masques;
mod rendu_panneaux;
mod rendu_peinture;
mod rendu_pieces;
mod rendu_tampons;
mod reprise;
mod retrait;
pub mod retrait_pixels;
mod saisies;
mod seance;
mod signaux;
mod source;
mod textures_panneaux;
mod toucher;
mod vignettes;
pub mod volet;
pub mod vues;

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use coeur::dessus::projection::Projection;
use coeur::hauteur::Direction;
use coeur::simulation::couloir::Couloir;
use coeur::simulation::effacement::Effacement;
use coeur::simulation::masque::Masque;
use coeur::simulation::objets::{Objet, ObjetPose};
use coeur::simulation::redressement::TraceDuBord;
use coeur::simulation::repere_de_vue::RepereDeVue;
use coeur::simulation::soleil::Soleil;
use coeur::simulation::tampon::{SourceDuTampon, Tampon};
use coeur::simulation::traits::{Allure, RefusCalage, TRAITS_MIN};
use eframe::egui::Context;
use geo::geodesie::LonLat;
use serde::{Deserialize, Serialize};
use services::ClientWeb;
use services::panoramax::Photo;

use crate::dessus::vue_dessus::{EtatCalage, PhotoCalee};
use crate::mesures::lectures::est_a_360;
use amenagement::Affichage;
use annulation::Annulation;
use calcul::{Calcul, Entrees};
use etape::Etape;
use gestes::Prise;
use import::{DessinImporte, Import};
use lecture::{Lectures, SansCouloir};
use seance::Seance;
use vues::{Amenagement, CadrageDeVue, Teintes};

/// Décalage (m) du tracé de contrôle proposé au départ : à gauche du véhicule.
const DECALAGE_DE_DEPART: f64 = -3.0;
/// Décalage (m) le plus grand du tracé de contrôle, d'un côté ou de l'autre.
pub const DECALAGE_MAX: f64 = 15.0;
/// Pas (m) de la ligne de référence gardée en géographique.
const PAS_DE_LA_REFERENCE_GARDEE: f64 = 1.0;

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
    /// Les objets de la photo à ôter.
    Tampons,
    /// Les contours où la photo repasse devant.
    Masques,
}

/// Ce que l'utilisateur a saisi sur une photo, dans l'ordre des clics.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Saisie {
    /// Allure de la ligne discontinue, si le calage a dû la demander.
    #[serde(default)]
    pub allure: Option<Allure>,
    pub traits: Vec<Direction>,
    pub bord: Vec<Direction>,
    #[serde(default)]
    pub bord_oppose: Vec<Direction>,
    /// Façon de relier les points des deux bords.
    #[serde(default)]
    pub trace: TraceDuBord,
    /// Décalage (m) du tracé de contrôle, positif à droite du véhicule.
    pub decalage: f64,
    #[serde(default)]
    pub objets: Vec<ObjetPose>,
    #[serde(default)]
    pub effacements: Vec<Effacement>,
    #[serde(default)]
    pub masques: Vec<Masque>,
    #[serde(default)]
    pub tampons: Vec<Tampon>,
}

impl Default for Saisie {
    fn default() -> Self {
        Self {
            allure: None,
            traits: Vec::new(),
            bord: Vec::new(),
            bord_oppose: Vec::new(),
            trace: TraceDuBord::default(),
            decalage: DECALAGE_DE_DEPART,
            objets: Vec::new(),
            effacements: Vec::new(),
            masques: Vec::new(),
            tampons: Vec::new(),
        }
    }
}

#[derive(Default)]
struct EtatDeLaPhoto {
    saisie: Saisie,
    pointage: Pointage,
    etape: Etape,
    /// La liste en cours telle qu'on l'a prise : Échap y revient.
    depart: Vec<Direction>,
    /// Rang de l'objet choisi.
    choisi: Option<usize>,
    /// Rang de l'effacement, du tampon et du masque que les clics allongent ; aucun : le prochain clic en commence un.
    effacement: Option<usize>,
    tampon: Option<usize>,
    masque: Option<usize>,
    /// L'aménagement dont `saisie.objets` est la copie dans le repère de la photo.
    amenagement: Option<u32>,
    repere: RepereDeVue,
    /// Origine que donnent les positions des photos, pour une vue rattachée : on recale autour d'elle.
    origine_calculee: Option<f64>,
    /// Position, cap et ligne de référence au dernier calcul.
    position: Option<LonLat>,
    cap: Option<f64>,
    reference: Vec<LonLat>,
    /// Décalage (m) du bord opposé cliqué au dernier calcul : une vue qui reprend l'aménagement y met son tracé.
    ecart_au_bord_oppose: Option<f64>,
    teintes: Teintes,
    teintes_de_depart: Teintes,
    cadrage: Option<CadrageDeVue>,
}

impl EtatDeLaPhoto {
    fn nouvelle(teintes: Teintes) -> Self {
        Self {
            teintes,
            teintes_de_depart: teintes,
            ..Self::default()
        }
    }

    /// Les choix restent dans leurs listes.
    fn borner_les_choix(&mut self) {
        let saisie = &self.saisie;
        self.choisi = self.choisi.filter(|&r| r < saisie.objets.len());
        self.effacement = self.effacement.filter(|&r| r < saisie.effacements.len());
        self.tampon = self.tampon.filter(|&r| r < saisie.tampons.len());
        self.masque = self.masque.filter(|&r| r < saisie.masques.len());
    }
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
    /// Les rebouchages de la photo affichée.
    retraits: retrait::Retraits,
    /// Ce que la souris saisit.
    prise: Prise,
    /// (photo, rang) du panneau au carrefour qui attend le clic de son pied ; le temps de la séance, hors annulation.
    pied_attendu: Option<(String, usize)>,
    affichage: Affichage,
    /// Panneau des réglages réduit à son en-tête.
    replie: bool,
    vignettes: vignettes::Vignettes,
    /// La fenêtre de choix d'un panneau, si elle est ouverte.
    catalogue: Option<catalogue::Catalogue>,
    pub export: export::Export,
    pub volet: volet::Volet,
    /// « Voir l'avant » est tenu : la photo d'origine.
    avant_tenu: bool,
    /// Bords et grille montrés à « Retoucher » et « Aménager » : le temps de la séance, cachés au départ.
    reperes_en_travail: bool,
    /// Dessins importés pendant la séance, jamais retirés : les panneaux les désignent par leur rang.
    importes: Arc<Vec<DessinImporte>>,
    import: Import,
    /// Saisies en cours des panneaux à texte du panneau choisi.
    brouillons: Vec<panneau_texte::Brouillon>,
    /// La partie d'un panneau à texte que l'on modifie.
    choix_du_texte: Option<panneau_texte::Choix>,
    /// Les aménagements, par identifiant croissant.
    amenagements: BTreeMap<u32, Amenagement>,
    prochain_amenagement: u32,
    annulation: Annulation,
    seance: Seance,
    /// Photo d'une autre vue à ouvrir, puis celle dont le cadrage est à rétablir.
    vue_demandee: Option<String>,
    cadrage_a_retablir: Option<String>,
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
        let precedente = self.affichee.take().map(|a| a.photo);
        self.affichee = affichee.map(|fiche| Affichee {
            photo: fiche.id.clone(),
            possible: possible(fiche),
            posee: posee
                .filter(|posee| posee.photo == fiche.id && posee.etat != EtatCalage::EnCours),
            soleil: signaux::soleil_de(fiche),
        });
        if precedente.as_deref() != affichee.map(|fiche| fiche.id.as_str()) {
            self.charger_la_vue();
        }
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
        let mut refait = false;
        match &mut self.calcul {
            Some(calcul) if calcul.entrees == entrees => {
                calcul.regler_le_controle(saisie.decalage, &saisie.bord_oppose);
            }
            _ => {
                let calcul = Calcul::nouveau(entrees, saisie.decalage, &saisie.bord_oppose);
                self.calcul = Some(calcul);
                refait = true;
            }
        }
        if refait {
            self.noter_la_reference(&calcul_photo);
        }
        self.noter_la_largeur(&calcul_photo);
        self.dresser(&calcul_photo);
    }

    /// Garde de quoi rattacher d'autres photos à celle-ci.
    fn noter_la_reference(&mut self, photo: &str) {
        let (Some(calcul), Some(etat)) = (&self.calcul, self.photos.get_mut(photo)) else {
            return;
        };
        let pose = calcul.entrees.pose;
        let reference = calcul.reference.as_ref().map_or_else(Vec::new, |r| {
            r.geographique(pose.position, PAS_DE_LA_REFERENCE_GARDEE)
        });
        let change = etat.position != Some(pose.position) || etat.reference != reference;
        etat.position = Some(pose.position);
        etat.cap = Some(pose.cap);
        etat.reference = reference;
        // Le relief arrive après le geste : la séance doit le savoir
        if change {
            self.annulation.noter_un_changement();
        }
    }

    /// Garde la largeur mesurée : le bord opposé change sans que le calcul soit refait.
    fn noter_la_largeur(&mut self, photo: &str) {
        let (Some(calcul), Some(etat)) = (&self.calcul, self.photos.get_mut(photo)) else {
            return;
        };
        let ecart = calcul.ecart_au_bord_oppose();
        if etat.ecart_au_bord_oppose != ecart {
            etat.ecart_au_bord_oppose = ecart;
            self.annulation.noter_un_changement();
        }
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
            allure: saisie.allure,
            traits: saisie.traits.clone(),
            bord: saisie.bord.clone(),
            trace: saisie.trace,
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

    /// Applique `geste` à la saisie de la photo affichée ; s'il change les objets, leur aménagement est réécrit.
    fn modifier(&mut self, geste: impl FnOnce(&mut EtatDeLaPhoto)) {
        let Some(photo) = self.affichee.as_ref().map(|a| a.photo.clone()) else {
            return;
        };
        self.modifier_sur(&photo, geste);
    }

    /// [`Self::modifier`] sur la photo `photo`, affichée ou non.
    fn modifier_sur(&mut self, photo: &str, geste: impl FnOnce(&mut EtatDeLaPhoto)) {
        let etat = self.toucher(photo);
        let avant = etat.saisie.objets.clone();
        geste(etat);
        if etat.saisie.objets != avant {
            self.reecrire_l_amenagement(photo);
        }
        self.annulation.noter_un_changement();
        self.actualiser();
    }

    pub fn choisir_le_pointage(&mut self, pointage: Pointage) {
        self.modifier(|etat| {
            etat.pointage = pointage;
            match pointage {
                Pointage::Traits | Pointage::Bord | Pointage::BordOppose => {
                    etat.etape = Etape::Caler;
                }
                Pointage::Effacements | Pointage::Tampons | Pointage::Masques => {
                    etat.etape = Etape::Retoucher;
                }
                Pointage::Objets => {}
            }
            etat.noter_le_depart();
        });
    }

    pub fn choisir_l_allure(&mut self, allure: Option<Allure>) {
        self.modifier(|etat| etat.saisie.allure = allure);
    }

    pub fn choisir_le_trace(&mut self, trace: TraceDuBord) {
        self.modifier(|etat| etat.saisie.trace = trace);
    }

    /// Le tracé de contrôle n'a pas été déplacé : il ne montre pas encore l'autre bord.
    pub fn trace_a_sa_place(&self) -> bool {
        self.saisie().decalage == DECALAGE_DE_DEPART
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

    /// La photo `photo` est affichée, posée, son relief lu et ses rebouchages finis.
    pub fn prete(&self, photo: &str) -> bool {
        self.affichee.as_ref().is_some_and(|a| a.photo == photo)
            && self.posee().is_some()
            && self.relief().is_some()
            && !self.calcul_en_attente()
    }

    /// L'outil est à l'étape « Présenter ».
    pub fn presente(&self) -> bool {
        self.active && self.etape() == Etape::Presenter
    }

    /// Consigne d'une ligne en haut de la photo.
    pub fn consigne(&self, possible: bool) -> String {
        if self.export.en_file() {
            return "Enregistrement des images… Échap pour annuler".to_owned();
        }
        if !possible {
            return "La simulation demande une photo à 360° qui a son cap".to_owned();
        }
        if self.posee().is_none() {
            return "Calage de la photo en cours…".to_owned();
        }
        if self.attend_le_pied().is_some() {
            return "Cliquez au sol l'endroit du pied du panneau · Échap".to_owned();
        }
        let saisie = self.saisie();
        let calage = self.calcul().and_then(|calcul| calcul.calage.as_ref());
        match self.pointage() {
            Pointage::Traits => match calage {
                Some(Ok(_)) => "Sol calé : ajoutez des traits, ou terminez (Entrée)".to_owned(),
                Some(Err(RefusCalage::PeriodeIndecise)) => {
                    "Cliquez le trait suivant, ou choisissez la ligne ressemblante dans le panneau"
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
                "Cliquez des points le long du bord de chaussée, du plus près au plus loin"
                    .to_owned()
            }
            Pointage::Bord => {
                "Ajoutez ou glissez des points au bord de chaussée · Entrée pour terminer"
                    .to_owned()
            }
            Pointage::BordOppose if saisie.bord_oppose.len() < 2 => {
                "Cliquez des points le long du bord d'en face".to_owned()
            }
            Pointage::BordOppose => {
                "Ajoutez ou glissez des points au bord d'en face · Entrée pour terminer".to_owned()
            }
            Pointage::Objets => self
                .consigne_sans_outil(saisie.objets.is_empty())
                .to_owned(),
            Pointage::Effacements if self.points_en_cours().len() < 2 => {
                "Cliquez au moins deux points le long de l'ancienne ligne".to_owned()
            }
            Pointage::Effacements => {
                "Ajoutez ou glissez des points · Entrée pour terminer".to_owned()
            }
            Pointage::Tampons if self.points_en_cours().len() < 3 => {
                "Entourez le panneau ou le mât à ôter : au moins trois points".to_owned()
            }
            Pointage::Tampons
                if self
                    .tampon_choisi()
                    .is_none_or(|r| saisie.tampons[r].source == SourceDuTampon::Auto) =>
            {
                "Ajoutez ou glissez des points · Entrée pour terminer".to_owned()
            }
            Pointage::Tampons => {
                "Ajoutez ou glissez des points, glissez la source en tirets · Entrée pour terminer"
                    .to_owned()
            }
            Pointage::Masques if self.points_en_cours().len() < 3 => {
                "Entourez ce qui doit rester devant le projet : au moins trois points".to_owned()
            }
            Pointage::Masques => "Ajoutez ou glissez des points · Entrée pour terminer".to_owned(),
        }
    }

    /// La consigne quand les clics n'ajoutent aucun point.
    fn consigne_sans_outil(&self, sans_objet: bool) -> &'static str {
        match self.etape() {
            Etape::Caler => "Reprenez une tâche dans le panneau, ou passez à la retouche",
            Etape::Retoucher => "Choisissez un outil dans le panneau",
            Etape::Presenter if self.volet_voulu() => "Glissez le volet pour comparer",
            Etape::Presenter => "Comparez avant et après, puis enregistrez les images",
            Etape::Amenager if self.objet_en_page().is_some() => {
                let rang = self.objet_en_page();
                let objet = rang.and_then(|rang| self.objets().get(rang));
                if objet.is_some_and(
                    |pose| matches!(pose.objet, Objet::Panneau(p) if p.carrefour.is_some()),
                ) {
                    "Glissez : bouton gauche, éloigner ou rapprocher · bouton droit, gauche ou droite · flèches · Suppr"
                } else if objet
                    .is_some_and(|pose| matches!(pose.objet, Objet::Panneau(_) | Objet::Marque(_)))
                {
                    "Glissez : bouton gauche, avancer ou reculer · bouton droit, écarter de la route · flèches · Suppr"
                } else {
                    "Glissez l'objet pour le déplacer · ← → au centimètre · Suppr"
                }
            }
            Etape::Amenager if sans_objet => {
                "Ajoutez une bande, une ligne, un motif ou un panneau de signalisation"
            }
            Etape::Amenager => "Cliquez un objet pour le régler, glissez-le pour le déplacer",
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
