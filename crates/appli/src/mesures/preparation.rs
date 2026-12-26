// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Préparation des photos à la mesure, en tâche de fond : inclinaison de l'image HD (verticales), sol sous le véhicule
//! et devant lui, vérification de la position GPS. Les résultats alimentent le calage (`coeur::calage`) et les
//! précisions des photos, gardés toute la session.
//!
//! Une photo se prépare une seule fois, sur appel de [`Preparations::preparer`] : trois tâches parallèles (image, sol,
//! position). Une tâche n'est pas abandonnée quand on change de photo : une visée déjà faite sur la photo a besoin de son
//! résultat. [`Preparations::relever`] prend les résultats arrivés.
//!
//! Position vérifiée : comme `PrecisionChecker` de `web-measures`, le résultat d'une séquence vaut pour toute la
//! séquence (clé : identifiant entier de la séquence, 200 séquences au plus, la plus ancienne oubliée d'abord). Un
//! résultat provisoire (service injoignable) n'est jamais gardé pour la séquence. Une photo sans séquence est vérifiée
//! seule. Une séquence déjà en cours de vérification pour une autre photo n'est pas relancée : la photo attend, et
//! profite du résultat quand il arrive (ou le relance s'il était provisoire).
//!
//! Un échec dû au réseau est relancé par un nouvel appel de `preparer` au bout de [`ATTENTE_RELANCE`], jamais plus tôt ;
//! une tâche qui a paniqué, ou une image sans arêtes, n'est pas relancée.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant};

use coeur::calage::{Calage, PhotoCalage};
use coeur::precision::Resultat;
use coeur::relief::Diagnostic;
use coeur::sol_vehicule::SolVehicule;
use coeur::verticales::Estimation;
use coeur::visee::PhotoVisee;
use eframe::egui::Context;
use interface::tache::Tache;
use serde::{Deserialize, Serialize};
use services::ClientWeb;
use services::panoramax::Photo;

use crate::mesures::lectures::{
    est_a_360, est_reprise, lire_inclinaison_image, lire_sol, verifier_position,
};

/// Délai minimal avant de relancer une lecture échouée à cause du réseau.
const ATTENTE_RELANCE: Duration = Duration::from_secs(10);
/// Séquences dont la position vérifiée est gardée (200 comme `PrecisionChecker`).
const SEQUENCES_GARDEES_MAX: usize = 200;
const MOTIF_INTERROMPUE: &str = "lecture interrompue";

/// Pente et dévers sous le véhicule (s'ils sont lisibles), et diagnostic du relief devant lui.
type SolLu = (Option<SolVehicule>, Diagnostic);

/// Où en est une lecture.
enum Etape<T> {
    /// Pas lancée.
    Libre,
    EnCours(Tache<Result<T, String>>),
    /// Terminée, résultat rangé.
    Faite,
    Echouee {
        raison: String,
        relancable: bool,
        le: Instant,
    },
}

/// Ce que donne le relevé d'une [`Etape`].
enum Releve<T> {
    Rien,
    Arrive(T),
    Echec,
}

impl<T: Send + 'static> Etape<T> {
    fn echec_definitif(raison: String) -> Self {
        Self::Echouee {
            raison,
            relancable: false,
            le: Instant::now(),
        }
    }

    fn en_cours(&self) -> bool {
        matches!(self, Self::EnCours(_))
    }

    /// À lancer : jamais lancée, ou échouée à cause du réseau depuis au moins `delai`.
    fn a_lancer(&self, delai: Duration) -> bool {
        match self {
            Self::Libre => true,
            Self::Echouee {
                relancable: true,
                le,
                ..
            } => le.elapsed() >= delai,
            _ => false,
        }
    }

    fn lancer(
        &mut self,
        contexte: &Context,
        calcul: impl FnOnce() -> Result<T, String> + Send + 'static,
    ) {
        *self = Self::EnCours(Tache::lancer(contexte, calcul));
    }

    fn raison(&self) -> Option<&str> {
        match self {
            Self::Echouee { raison, .. } => Some(raison),
            _ => None,
        }
    }

    /// Résultat arrivé. Une tâche finie sans résultat (panique) est un échec définitif.
    fn relever(&mut self) -> Releve<T> {
        let Self::EnCours(tache) = self else {
            return Releve::Rien;
        };
        let sortie = match tache.relever() {
            Some(Ok(valeur)) => Ok(valeur),
            Some(Err(raison)) => Err((raison, true)),
            None if tache.en_cours() => return Releve::Rien,
            None => Err((MOTIF_INTERROMPUE.to_owned(), false)),
        };
        match sortie {
            Ok(valeur) => {
                *self = Self::Faite;
                Releve::Arrive(valeur)
            }
            Err((raison, relancable)) => {
                *self = Self::Echouee {
                    raison,
                    relancable,
                    le: Instant::now(),
                };
                Releve::Echec
            }
        }
    }
}

/// Lectures d'une photo.
struct Preparation {
    sequence: Option<String>,
    /// Cap de mesure de la photo (degrés).
    cap: f64,
    image: Etape<Estimation>,
    sol: Etape<SolLu>,
    position: Etape<Resultat>,
    /// Dernière vérification de la position de cette photo : provisoire, ou sans séquence pour la garder.
    resultat: Option<Resultat>,
}

/// Une [`Etape`] telle qu'on l'enregistre : une lecture en cours ou à relancer est à refaire.
#[derive(Serialize, Deserialize)]
enum EtapeGardee {
    ALire,
    Faite,
    Refusee(String),
}

impl EtapeGardee {
    fn de<T>(etape: &Etape<T>) -> Self {
        match etape {
            Etape::Faite => Self::Faite,
            Etape::Echouee {
                raison,
                relancable: false,
                ..
            } if raison != MOTIF_INTERROMPUE => Self::Refusee(raison.clone()),
            _ => Self::ALire,
        }
    }

    fn reprendre<T: Send + 'static>(self) -> Etape<T> {
        match self {
            Self::ALire => Etape::Libre,
            Self::Faite => Etape::Faite,
            Self::Refusee(raison) => Etape::echec_definitif(raison),
        }
    }
}

/// Lectures d'une photo, telles qu'on les enregistre.
#[derive(Serialize, Deserialize)]
struct PreparationGardee {
    id: String,
    sequence: Option<String>,
    cap: f64,
    image: EtapeGardee,
    sol: EtapeGardee,
    position: EtapeGardee,
    resultat: Option<Resultat>,
    calage: Option<PhotoCalage>,
}

/// Ce qui cale les photos mesurées, à enregistrer avec les mesures : elles se recalculent alors à l'identique, sans
/// réseau.
#[derive(Default, Serialize, Deserialize)]
pub struct LecturesGardees {
    photos: Vec<PreparationGardee>,
    sequences: Vec<(String, Resultat)>,
    ponts_detectes: BTreeMap<String, bool>,
    ponts_a_la_main: BTreeMap<String, bool>,
}

/// Photos préparées de la session : calage, positions vérifiées et lectures en cours.
pub struct Preparations {
    calage: Calage,
    photos: HashMap<String, Preparation>,
    /// Position vérifiée des séquences, de la plus ancienne à la plus récente.
    sequences: Vec<(String, Resultat)>,
    delai_relance: Duration,
    /// Case « Sur un pont » cochée à la main (panneau hauteur). `calage.sur_un_pont` porte l'état effectif :
    /// cette case, ou la détection du profil en travers (`sur_un_pont_automatique`).
    sur_un_pont_manuel: bool,
    /// La photo affichée est posée sur un tablier, d'après le profil en travers : posée à chaque image,
    /// elle sort toute seule en quittant le pont.
    sur_un_pont_automatique: bool,
    /// Photos dont une lecture a tranché : posées sur un tablier, ou non.
    ponts_detectes: BTreeMap<String, bool>,
    /// Case « Sur un pont » des photos qui portent ou ont porté une mesure, retenue avec la première visée.
    ponts_a_la_main: BTreeMap<String, bool>,
}

impl Default for Preparations {
    fn default() -> Self {
        Self {
            calage: Calage::default(),
            photos: HashMap::new(),
            sequences: Vec::new(),
            delai_relance: ATTENTE_RELANCE,
            sur_un_pont_manuel: false,
            sur_un_pont_automatique: false,
            ponts_detectes: BTreeMap::new(),
            ponts_a_la_main: BTreeMap::new(),
        }
    }
}

impl Preparations {
    /// Lance les lectures de la photo qui n'ont pas été faites : sans effet si elles sont faites ou en cours, si la photo
    /// n'est pas à 360° ou n'a pas de cap. À rappeler pour la photo affichée et pour celles qui portent des visées : une
    /// lecture échouée à cause du réseau y est relancée après [`ATTENTE_RELANCE`], une photo qui attendait la vérification
    /// de sa séquence y est lancée si elle est restée sans résultat.
    pub fn preparer(&mut self, contexte: &Context, client: &Arc<ClientWeb>, photo: &Photo) {
        let (c_image, c_sol, c_position) = (client.clone(), client.clone(), client.clone());
        self.preparer_avec(
            contexte,
            photo,
            move |photo| lire_inclinaison_image(&c_image, &photo),
            move |photo| lire_sol(&c_sol, &photo),
            move |photo| Ok(verifier_position(&c_position, &photo)),
        );
    }

    /// [`Preparations::preparer`] avec les trois lectures, pour les essais sans réseau.
    fn preparer_avec(
        &mut self,
        contexte: &Context,
        photo: &Photo,
        lire_image: impl FnOnce(Photo) -> Result<Estimation, String> + Send + 'static,
        lire_sol: impl FnOnce(Photo) -> Result<SolLu, String> + Send + 'static,
        lire_position: impl FnOnce(Photo) -> Result<Resultat, String> + Send + 'static,
    ) {
        let Some(cap) = photo.cap_de_mesure().filter(|_| est_a_360(photo)) else {
            return;
        };
        let delai = self.delai_relance;
        let sequence_connue = self.position_de_la_sequence(photo).is_some();
        let sequence_en_cours = self.sequence_en_cours_pour_une_autre(photo);
        let preparation = self
            .photos
            .entry(photo.id.clone())
            .or_insert_with(|| Preparation {
                sequence: photo.sequence.clone(),
                cap,
                image: Etape::Libre,
                sol: Etape::Libre,
                position: Etape::Libre,
                resultat: None,
            });
        if preparation.image.a_lancer(delai) {
            if photo.url_hd.is_some() || est_reprise(photo) {
                let photo = photo.clone();
                preparation
                    .image
                    .lancer(contexte, move || lire_image(photo));
            } else {
                preparation.image = Etape::echec_definitif("photo sans image HD".to_owned());
            }
        }
        if preparation.sol.a_lancer(delai) {
            let photo = photo.clone();
            preparation.sol.lancer(contexte, move || lire_sol(photo));
        }
        if preparation.position.a_lancer(delai) {
            if sequence_connue {
                preparation.position = Etape::Faite;
            } else if !sequence_en_cours {
                let photo = photo.clone();
                preparation
                    .position
                    .lancer(contexte, move || lire_position(photo));
            }
        }
    }

    /// Position vérifiée de la séquence de la photo, si elle est gardée.
    fn position_de_la_sequence(&self, photo: &Photo) -> Option<&Resultat> {
        let sequence = photo.sequence.as_deref()?;
        self.sequences
            .iter()
            .find(|(s, _)| s == sequence)
            .map(|(_, resultat)| resultat)
    }

    /// La séquence de la photo est-elle en cours de vérification pour une autre photo ?
    fn sequence_en_cours_pour_une_autre(&self, photo: &Photo) -> bool {
        photo.sequence.is_some()
            && self.photos.iter().any(|(id, p)| {
                *id != photo.id && p.sequence == photo.sequence && p.position.en_cours()
            })
    }

    /// Prend les résultats arrivés et met à jour le calage. Vrai si quelque chose a changé : l'appelant recalcule alors
    /// ses mesures.
    pub fn relever(&mut self) -> bool {
        let mut change = false;
        for (id, photo) in &mut self.photos {
            if let Releve::Arrive(estimation) = photo.image.relever() {
                change |= ranger_image(&mut self.calage, id, photo, estimation);
            }
            if let Releve::Arrive((sol, relief)) = photo.sol.relever() {
                let entree = entree(&mut self.calage, id, &photo.sequence, photo.cap);
                entree.sol = sol;
                entree.relief = Some(relief);
                change = true;
            }
            if let Releve::Arrive(resultat) = photo.position.relever() {
                ranger_position(&mut self.sequences, photo, resultat);
                change = true;
            }
        }
        change
    }

    /// Les lectures dont dépendent les mesures des photos `mesurees` : les leurs, et celles des autres photos de leurs
    /// séquences, qui servent au modèle du LiDAR sauf sur un pont.
    pub fn garder(&self, mesurees: &[&Photo]) -> LecturesGardees {
        let de_la_sequence = |sequence: &Option<String>| {
            sequence.is_some() && mesurees.iter().any(|photo| photo.sequence == *sequence)
        };
        let mesuree = |id: &str| mesurees.iter().any(|photo| photo.id == id);
        let gardee = |id: &str, photo: &Preparation| mesuree(id) || de_la_sequence(&photo.sequence);
        let ponts = |etats: &BTreeMap<String, bool>| {
            etats
                .iter()
                .filter(|(id, _)| {
                    mesuree(id) || self.photos.get(*id).is_some_and(|photo| gardee(id, photo))
                })
                .map(|(id, etat)| (id.clone(), *etat))
                .collect()
        };
        let mut photos: Vec<PreparationGardee> = self
            .photos
            .iter()
            .filter(|(id, photo)| gardee(id, photo))
            .map(|(id, photo)| PreparationGardee {
                id: id.clone(),
                sequence: photo.sequence.clone(),
                cap: photo.cap,
                image: EtapeGardee::de(&photo.image),
                sol: EtapeGardee::de(&photo.sol),
                position: EtapeGardee::de(&photo.position),
                resultat: photo.resultat.clone(),
                calage: self.calage.photos.get(id).cloned(),
            })
            .collect();
        // L'ordre d'une table de hachage change à chaque lancement : le fichier, lui, ne doit changer qu'avec son contenu.
        photos.sort_by(|a, b| a.id.cmp(&b.id));
        LecturesGardees {
            photos,
            sequences: self
                .sequences
                .iter()
                .filter(|(sequence, _)| de_la_sequence(&Some(sequence.clone())))
                .cloned()
                .collect(),
            ponts_detectes: ponts(&self.ponts_detectes),
            ponts_a_la_main: ponts(&self.ponts_a_la_main),
        }
    }

    /// Préparations d'une séance reprise : ce qui a été lu ne l'est plus, le reste le sera à la prochaine mesure.
    pub fn reprendre(gardees: LecturesGardees) -> Self {
        let mut preparations = Self {
            sequences: gardees.sequences,
            ponts_detectes: gardees.ponts_detectes,
            ponts_a_la_main: gardees.ponts_a_la_main,
            ..Self::default()
        };
        for photo in gardees.photos {
            if let Some(calage) = photo.calage {
                preparations.calage.photos.insert(photo.id.clone(), calage);
            }
            preparations.photos.insert(
                photo.id,
                Preparation {
                    sequence: photo.sequence,
                    cap: photo.cap,
                    image: photo.image.reprendre(),
                    sol: photo.sol.reprendre(),
                    position: photo.position.reprendre(),
                    resultat: photo.resultat,
                },
            );
        }
        preparations
    }

    /// Ajoute ce qui cale les photos d'un dossier de travail, pour que ses mesures se recalculent sans réseau. Rien de ce
    /// qui cale une photo mesurée ici (`mesurees`) n'est remplacé : ni son propre calage, ni celui des photos déjà lues de
    /// sa séquence. Une photo de plus dans cette séquence s'ajoute au modèle du LiDAR, comme lorsqu'on la visite.
    pub fn completer(&mut self, dossier: Self, mesurees: &[&Photo]) {
        let mesuree = |id: &str| mesurees.iter().any(|photo| photo.id == id);
        let de_leur_sequence = |sequence: &Option<String>| {
            sequence.is_some() && mesurees.iter().any(|photo| photo.sequence == *sequence)
        };
        for (id, calage) in dossier.calage.photos {
            let connue = self.calage.photos.contains_key(&id);
            if !mesuree(&id) && !(connue && de_leur_sequence(&calage.sequence)) {
                self.calage.photos.insert(id, calage);
            }
        }
        for (id, photo) in dossier.photos {
            let connue = self.photos.contains_key(&id);
            if !mesuree(&id) && !(connue && de_leur_sequence(&photo.sequence)) {
                self.photos.insert(id, photo);
            }
        }
        for (sequence, resultat) in dossier.sequences {
            if self.sequences.iter().all(|(connue, _)| *connue != sequence) {
                self.sequences.push((sequence, resultat));
            }
        }
        // Une mesure effacée depuis laisse l'état de sa photo : il ne vaut pas pour celles du dossier.
        let nouvelle = |(id, _): &(String, bool)| !mesuree(id);
        self.ponts_detectes
            .extend(dossier.ponts_detectes.into_iter().filter(nouvelle));
        self.ponts_a_la_main
            .extend(dossier.ponts_a_la_main.into_iter().filter(nouvelle));
    }

    /// Essais : range les verticales d'une photo, comme si la lecture de son image était arrivée.
    #[cfg(test)]
    pub fn donner_verticales(
        &mut self,
        id: &str,
        cap: f64,
        verticales: coeur::verticales::Verticales,
    ) {
        entree(&mut self.calage, id, &None, cap).verticales = Some(verticales);
    }

    /// Essais : range tout ce qui cale une photo.
    #[cfg(test)]
    pub fn donner_calage(&mut self, id: &str, photo: PhotoCalage) {
        self.calage.photos.insert(id.to_owned(), photo);
    }

    /// Essais : photo de la séquence `sequence` dont toutes les lectures sont faites.
    #[cfg(test)]
    pub fn donner_lectures(&mut self, id: &str, sequence: &str, calage: PhotoCalage) {
        let preparation = Preparation {
            sequence: Some(sequence.to_owned()),
            cap: calage.cap,
            image: Etape::Faite,
            sol: Etape::Faite,
            position: Etape::Faite,
            resultat: None,
        };
        self.photos.insert(id.to_owned(), preparation);
        self.donner_calage(id, calage);
    }

    /// Essais : une lecture de la photo serait lancée par [`Preparations::preparer`].
    #[cfg(test)]
    pub fn reste_a_lire(&self, id: &str) -> bool {
        self.photos.get(id).is_none_or(|photo| {
            photo.image.a_lancer(Duration::ZERO)
                || photo.sol.a_lancer(Duration::ZERO)
                || photo.position.a_lancer(Duration::ZERO)
        })
    }

    /// Essais : range la position vérifiée d'une séquence.
    #[cfg(test)]
    pub fn donner_position(&mut self, sequence: &str, resultat: Resultat) {
        self.sequences.push((sequence.to_owned(), resultat));
    }

    pub fn calage(&self) -> &Calage {
        &self.calage
    }

    /// Sur un pont, la case du panneau hauteur ou la détection du profil : le LiDAR décrit alors le sol sous
    /// l'ouvrage, jamais retenu pour l'inclinaison. L'appelant recalcule ses mesures après un changement.
    ///
    /// `photo` : la photo affichée, ou une photo qui porte une mesure (elle a alors son propre état).
    pub fn sur_un_pont(&self, photo: &str) -> bool {
        self.calage.est_sur_un_pont(photo)
    }

    /// La photo est posée sur un tablier sans que la case le dise, d'après la détection (profil en travers, ou vue du
    /// dessus) : décocher la case n'aurait pas d'effet.
    pub fn sur_un_pont_automatique(&self, photo: &str) -> bool {
        let detectee = self.ponts_detectes.get(photo) == Some(&true);
        let cochee = self
            .ponts_a_la_main
            .get(photo)
            .copied()
            .unwrap_or(self.sur_un_pont_manuel);
        detectee || (self.sur_un_pont(photo) && !cochee)
    }

    /// Case « Sur un pont » du panneau hauteur : même effet que la détection du profil, retenue pour les prochaines
    /// mesures tant qu'on ne la décoche pas. `photos` : la photo affichée et celles de la mesure en cours ; les autres
    /// mesures gardent leur état.
    pub fn definir_sur_un_pont(&mut self, sur_un_pont: bool, photos: &[&str]) {
        self.sur_un_pont_manuel = sur_un_pont;
        for photo in photos {
            if let Some(cochee) = self.ponts_a_la_main.get_mut(*photo) {
                *cochee = sur_un_pont;
            }
        }
        self.retenir_sur_un_pont();
    }

    /// Donne leur propre état aux photos des mesures (`mesures` : les photos de chacune), pour qu'un résultat ne dépende
    /// pas de la photo affichée : la case telle qu'elle était à la première visée, ou la détection. Une photo pour
    /// laquelle rien n'a tranché (celle de droite de la vue partagée n'est jamais détectée) suit les autres photos de sa
    /// mesure. Une photo sans mesure, reconnue sur un tablier, garde aussi cet état : elle ne sert pas à caler les autres.
    /// Vrai si un état a changé : l'appelant recalcule alors ses mesures.
    pub fn suivre_les_photos_mesurees<'a>(
        &mut self,
        mesures: impl Iterator<Item = Vec<&'a str>>,
    ) -> bool {
        let mut par_les_autres = BTreeSet::new();
        for photos in mesures {
            let detectee = photos
                .iter()
                .any(|photo| self.ponts_detectes.get(*photo) == Some(&true));
            for photo in photos {
                if !self.ponts_a_la_main.contains_key(photo) {
                    self.ponts_a_la_main
                        .insert(photo.to_owned(), self.sur_un_pont_manuel);
                }
                if detectee {
                    par_les_autres.insert(photo);
                }
            }
        }
        let reconnues = self
            .ponts_detectes
            .iter()
            .filter(|(_, sur_un_pont)| **sur_un_pont);
        let mut ponts: BTreeMap<String, bool> =
            reconnues.map(|(photo, _)| (photo.clone(), true)).collect();
        ponts.extend(self.ponts_a_la_main.iter().map(|(photo, &cochee)| {
            let detectee = self
                .ponts_detectes
                .get(photo)
                .copied()
                .unwrap_or_else(|| par_les_autres.contains(photo.as_str()));
            (photo.clone(), cochee || detectee)
        }));
        let change = self.calage.ponts_par_photo != ponts;
        self.calage.ponts_par_photo = ponts;
        change
    }

    /// Pose la détection du tablier sous la photo affichée : `None` tant que rien ne le sait, l'état reste alors
    /// ce qu'il est — un pont reste retenu jusqu'à ce qu'une lecture tranche, sans basculer entre deux photos du
    /// même pont. Rend vrai si l'état effectif a changé, pour que l'appelant recalcule ses mesures.
    pub fn poser_sur_un_pont_automatique(
        &mut self,
        photo: &str,
        sur_un_pont: Option<bool>,
    ) -> bool {
        let Some(sur_un_pont) = sur_un_pont else {
            return false;
        };
        if self.ponts_detectes.get(photo) != Some(&sur_un_pont) {
            self.ponts_detectes.insert(photo.to_owned(), sur_un_pont);
        }
        let change = self.sur_un_pont_automatique != sur_un_pont;
        self.sur_un_pont_automatique = sur_un_pont;
        self.retenir_sur_un_pont();
        change
    }

    /// La case et la détection mènent au même état : le calage ne retient jamais le LiDAR d'un ouvrage.
    fn retenir_sur_un_pont(&mut self) {
        self.calage.sur_un_pont = self.sur_un_pont_manuel || self.sur_un_pont_automatique;
    }

    /// Position vérifiée de la photo : celle de sa séquence, sinon la sienne. `None` : pas encore connue.
    pub fn precision(&self, photo: &Photo) -> Option<&Resultat> {
        self.position_de_la_sequence(photo)
            .or_else(|| self.photos.get(&photo.id)?.resultat.as_ref())
    }

    /// Garde pour sa séquence une position vérifiée ailleurs (profil en travers) ; provisoire, elle reste à refaire.
    pub fn retenir_la_position(&mut self, photo: &Photo, resultat: &Resultat) {
        if let Some(sequence) = &photo.sequence
            && !resultat.provisoire
        {
            garder_la_sequence(&mut self.sequences, sequence, resultat.clone());
        }
    }

    /// Une lecture de la photo est-elle en cours ?
    pub fn en_cours(&self, id: &str) -> bool {
        self.photos
            .get(id)
            .is_some_and(|p| p.image.en_cours() || p.sol.en_cours() || p.position.en_cours())
    }

    /// Pourquoi une lecture de la photo a échoué (la photo reste alors non calée, ou sans position vérifiée).
    pub fn erreur(&self, id: &str) -> Option<&str> {
        let photo = self.photos.get(id)?;
        [
            photo.image.raison(),
            photo.sol.raison(),
            photo.position.raison(),
        ]
        .into_iter()
        .flatten()
        .next()
    }
}

/// Entrée du calage pour la photo, créée à la première lecture.
fn entree<'a>(
    calage: &'a mut Calage,
    id: &str,
    sequence: &Option<String>,
    cap: f64,
) -> &'a mut PhotoCalage {
    calage
        .photos
        .entry(id.to_owned())
        .or_insert_with(|| PhotoCalage {
            sequence: sequence.clone(),
            cap,
            verticales: None,
            verticales_elargies: None,
            sol: None,
            relief: None,
        })
}

/// Range les verticales de l'image dans le calage ; vrai si le calage a changé. Une image refusée garde sa raison, sans
/// relance.
fn ranger_image(
    calage: &mut Calage,
    id: &str,
    photo: &mut Preparation,
    estimation: Estimation,
) -> bool {
    match estimation {
        Estimation::Trouvees(verticales) => {
            entree(calage, id, &photo.sequence, photo.cap).verticales = Some(verticales);
            true
        }
        Estimation::Echec { raison, elargies } => {
            photo.image = Etape::echec_definitif(raison.to_string());
            let change = elargies.is_some();
            if elargies.is_some() {
                entree(calage, id, &photo.sequence, photo.cap).verticales_elargies = elargies;
            }
            change
        }
    }
}

/// Range la position vérifiée : gardée pour la séquence, sauf si elle est provisoire (à refaire après un délai).
fn ranger_position(
    sequences: &mut Vec<(String, Resultat)>,
    photo: &mut Preparation,
    resultat: Resultat,
) {
    if resultat.provisoire {
        photo.position = Etape::Echouee {
            raison: resultat.motif.clone(),
            relancable: true,
            le: Instant::now(),
        };
    } else if let Some(sequence) = &photo.sequence {
        garder_la_sequence(sequences, sequence, resultat.clone());
    }
    photo.resultat = Some(resultat);
}

fn garder_la_sequence(sequences: &mut Vec<(String, Resultat)>, sequence: &str, resultat: Resultat) {
    if let Some(deja) = sequences.iter_mut().find(|(s, _)| s == sequence) {
        deja.1 = resultat;
        return;
    }
    if sequences.len() >= SEQUENCES_GARDEES_MAX {
        sequences.remove(0);
    }
    sequences.push((sequence.to_owned(), resultat));
}

/// Ce que la fiche de la photo apporte à une visée : précision déclarée par l'EXIF, sinon précision horizontale de
/// Panoramax si elle est positive.
pub fn photo_visee(photo: &Photo) -> PhotoVisee {
    PhotoVisee {
        id: photo.id.clone(),
        sequence: photo.sequence.clone(),
        position: photo.position,
        precision_declaree: photo
            .precision_declaree
            .or(photo.precision_horizontale.filter(|&p| p > 0.0)),
        gps_de_releve: photo.correction_differentielle && photo.precision_declaree.is_none(),
        cap_precis: photo.cap_precis.is_some(),
        altitude_ellipsoidale: photo.altitude_ellipsoidale,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;

    use coeur::precision::Terrain;
    use coeur::relief;
    use coeur::sol_vehicule::SourceSol;
    use coeur::verticales::RaisonEchec;

    use super::*;
    use crate::photo::essais::{fiche, fiche_a_360};

    fn photo(id: &str, sequence: Option<&str>) -> Photo {
        Photo {
            id: id.to_owned(),
            sequence: sequence.map(str::to_owned),
            ..fiche_a_360(Some(90.0))
        }
    }

    fn verifiee(provisoire: bool) -> Resultat {
        Resultat {
            precision: Some(0.1),
            terrain: Terrain::Connu(SourceSol::LidarHd),
            motif: "position vérifiée".to_owned(),
            nombre_photos: 20,
            dispersion: Some(0.02),
            hauteur_camera: Some(2.0),
            provisoire,
        }
    }

    fn sol_plat() -> SolLu {
        (
            Some(SolVehicule {
                pente: 1.0,
                devers: 0.0,
                source: SourceSol::LidarHd,
            }),
            relief::diagnostiquer(90.0, &[]),
        )
    }

    fn echec_image() -> Estimation {
        Estimation::Echec {
            raison: RaisonEchec::PeuDAretes,
            elargies: None,
        }
    }

    /// Compteurs d'appels des trois lectures.
    #[derive(Default)]
    struct Appels {
        image: Arc<AtomicUsize>,
        sol: Arc<AtomicUsize>,
        position: Arc<AtomicUsize>,
    }

    impl Appels {
        fn nombres(&self) -> [usize; 3] {
            [&self.image, &self.sol, &self.position].map(|n| n.load(Ordering::SeqCst))
        }
    }

    /// Prépare `photo` avec des lectures qui comptent leurs appels et rendent ce que donnent les fermetures.
    fn preparer(
        preparations: &mut Preparations,
        appels: &Appels,
        photo: &Photo,
        image: Result<Estimation, String>,
        sol: Result<SolLu, String>,
        position: Result<Resultat, String>,
    ) {
        let (n_image, n_sol, n_position) = (
            appels.image.clone(),
            appels.sol.clone(),
            appels.position.clone(),
        );
        preparations.preparer_avec(
            &Context::default(),
            photo,
            move |_| {
                n_image.fetch_add(1, Ordering::SeqCst);
                image
            },
            move |_| {
                n_sol.fetch_add(1, Ordering::SeqCst);
                sol
            },
            move |_| {
                n_position.fetch_add(1, Ordering::SeqCst);
                position
            },
        );
    }

    /// Relève jusqu'à la fin des lectures de la photo ; vrai si quelque chose a changé.
    fn attendre(preparations: &mut Preparations, id: &str) -> bool {
        let limite = Instant::now() + Duration::from_secs(5);
        let mut change = false;
        while preparations.en_cours(id) && Instant::now() < limite {
            change |= preparations.relever();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!preparations.en_cours(id), "lectures trop longues");
        change
    }

    #[test]
    fn photo_non_panoramique_ou_sans_cap_laissee() {
        let mut preparations = Preparations::default();
        let appels = Appels::default();
        let classique = Photo {
            id: "classique".to_owned(),
            ..fiche(
                services::panoramax::Projection::Plane {
                    champ_horizontal: None,
                },
                Some(10.0),
            )
        };
        let sans_cap = Photo {
            cap: None,
            ..photo("sans-cap", None)
        };
        for p in [&classique, &sans_cap] {
            preparer(
                &mut preparations,
                &appels,
                p,
                Ok(echec_image()),
                Ok(sol_plat()),
                Ok(verifiee(false)),
            );
            assert!(!preparations.en_cours(&p.id));
        }
        assert_eq!(appels.nombres(), [0, 0, 0]);
    }

    #[test]
    fn lectures_lancees_une_seule_fois_et_rangees() {
        let mut preparations = Preparations::default();
        let appels = Appels::default();
        let p = photo("a", Some("seq"));
        for _ in 0..3 {
            preparer(
                &mut preparations,
                &appels,
                &p,
                Ok(echec_image()),
                Ok(sol_plat()),
                Ok(verifiee(false)),
            );
        }
        assert!(preparations.en_cours("a"));
        assert!(attendre(&mut preparations, "a"));
        preparer(
            &mut preparations,
            &appels,
            &p,
            Ok(echec_image()),
            Ok(sol_plat()),
            Ok(verifiee(false)),
        );
        assert!(!preparations.en_cours("a"));
        assert_eq!(appels.nombres(), [1, 1, 1]);
        let entree = &preparations.calage().photos["a"];
        assert_eq!(entree.sequence.as_deref(), Some("seq"));
        assert_eq!(entree.cap, 90.0);
        assert_eq!(entree.sol.unwrap().pente, 1.0);
        assert!(entree.relief.is_some());
        assert!(preparations.precision(&p).unwrap().precise());
        // L'image sans arêtes : raison gardée, pas de relance
        assert_eq!(
            preparations.erreur("a"),
            Some("pas assez d'arêtes verticales dans la photo")
        );
        assert!(!preparations.relever());
    }

    #[test]
    fn echec_du_reseau_relance_apres_le_delai() {
        let mut preparations = Preparations::default();
        let appels = Appels::default();
        let p = photo("a", None);
        let lancer = |preparations: &mut Preparations| {
            preparer(
                preparations,
                &appels,
                &p,
                Err("pas de réseau".to_owned()),
                Ok(sol_plat()),
                Ok(verifiee(false)),
            );
        };
        lancer(&mut preparations);
        attendre(&mut preparations, "a");
        assert_eq!(preparations.erreur("a"), Some("pas de réseau"));
        // Pas de relance à chaque image : le délai de 10 s n'est pas écoulé
        lancer(&mut preparations);
        assert!(!preparations.en_cours("a"));
        assert_eq!(appels.nombres(), [1, 1, 1]);
        // Délai écoulé : seule la lecture échouée est relancée
        preparations.delai_relance = Duration::ZERO;
        lancer(&mut preparations);
        assert!(preparations.en_cours("a"));
        attendre(&mut preparations, "a");
        assert_eq!(appels.nombres(), [2, 1, 1]);
    }

    #[test]
    fn tache_paniquee_comptee_comme_un_echec_sans_relance() {
        let mut preparations = Preparations {
            delai_relance: Duration::ZERO,
            ..Preparations::default()
        };
        let p = photo("a", None);
        preparations.preparer_avec(
            &Context::default(),
            &p,
            |_| panic!("essai : panique voulue de la tâche"),
            |_| Ok(sol_plat()),
            |_| Ok(verifiee(false)),
        );
        attendre(&mut preparations, "a");
        assert_eq!(preparations.erreur("a"), Some(MOTIF_INTERROMPUE));
        let appels = Appels::default();
        preparer(
            &mut preparations,
            &appels,
            &p,
            Ok(echec_image()),
            Ok(sol_plat()),
            Ok(verifiee(false)),
        );
        assert_eq!(
            appels.nombres(),
            [0, 0, 0],
            "ni l'image, ni le reste relancés"
        );
    }

    fn calage_de(sequence: &str, cap: f64) -> PhotoCalage {
        PhotoCalage {
            sequence: Some(sequence.to_owned()),
            cap,
            verticales: None,
            verticales_elargies: None,
            sol: None,
            relief: None,
        }
    }

    /// Les photos d'une séquence calent ensemble celles qui y sont mesurées.
    #[test]
    fn un_dossier_ne_change_pas_les_photos_deja_lues_d_une_sequence_mesuree_ici() {
        let preparations = |cap: f64, photos: &[(&str, &str)]| {
            let mut preparations = Preparations::default();
            for (id, sequence) in photos {
                preparations.donner_lectures(id, sequence, calage_de(sequence, cap));
            }
            preparations
        };
        let mut ici = preparations(1.0, &[("mesuree", "s"), ("voisine", "s"), ("autre", "t")]);
        let dossier = preparations(
            2.0,
            &[
                ("mesuree", "s"),
                ("voisine", "s"),
                ("autre", "t"),
                ("nouvelle", "s"),
            ],
        );
        ici.completer(dossier, &[&photo("mesuree", Some("s"))]);
        for (id, cap) in [
            ("mesuree", 1.0),
            ("voisine", 1.0),
            ("autre", 2.0),
            ("nouvelle", 2.0),
        ] {
            assert_eq!(ici.calage.photos[id].cap, cap, "calage de {id}");
            assert_eq!(ici.photos[id].cap, cap, "lectures de {id}");
        }
    }

    #[test]
    fn l_etat_de_pont_d_une_mesure_effacee_cede_a_celui_du_dossier() {
        let mut ici = Preparations::default();
        ici.definir_sur_un_pont(true, &[]);
        ici.suivre_les_photos_mesurees([vec!["effacee", "gardee"]].into_iter());
        let mut dossier = Preparations::default();
        dossier.suivre_les_photos_mesurees([vec!["effacee", "gardee"]].into_iter());

        ici.completer(dossier, &[&photo("gardee", None)]);
        ici.suivre_les_photos_mesurees([vec!["effacee"], vec!["gardee"]].into_iter());
        assert!(!ici.sur_un_pont("effacee"));
        assert!(ici.sur_un_pont("gardee"));
    }

    #[test]
    fn sequence_verifiee_une_fois_pour_toutes_ses_photos() {
        let mut preparations = Preparations::default();
        let appels = Appels::default();
        let (a, b) = (photo("a", Some("seq")), photo("b", Some("seq")));
        // La vérification de `a` attend un signal : `b` ne la relance pas
        let (feu_vert, attente) = mpsc::channel::<()>();
        preparations.preparer_avec(
            &Context::default(),
            &a,
            |_| Ok(echec_image()),
            |_| Ok(sol_plat()),
            move |_| {
                attente.recv().expect("signal");
                Ok(verifiee(false))
            },
        );
        preparer(
            &mut preparations,
            &appels,
            &b,
            Ok(echec_image()),
            Ok(sol_plat()),
            Ok(verifiee(false)),
        );
        attendre(&mut preparations, "b"); // son image et son sol, pas sa position
        assert_eq!(appels.nombres(), [1, 1, 0]);
        assert!(preparations.precision(&b).is_none());
        feu_vert.send(()).expect("fil vivant");
        attendre(&mut preparations, "a");
        attendre(&mut preparations, "b");
        // `b` profite du résultat de la séquence, sans vérification propre
        preparer(
            &mut preparations,
            &appels,
            &b,
            Ok(echec_image()),
            Ok(sol_plat()),
            Ok(verifiee(false)),
        );
        assert_eq!(appels.nombres(), [1, 1, 0]);
        assert!(preparations.precision(&b).unwrap().precise());
        assert!(!preparations.en_cours("b"));
    }

    #[test]
    fn resultat_provisoire_jamais_garde_pour_la_sequence() {
        let mut preparations = Preparations {
            delai_relance: Duration::ZERO,
            ..Preparations::default()
        };
        let appels = Appels::default();
        let (a, b) = (photo("a", Some("seq")), photo("b", Some("seq")));
        preparer(
            &mut preparations,
            &appels,
            &a,
            Ok(echec_image()),
            Ok(sol_plat()),
            Ok(verifiee(true)),
        );
        attendre(&mut preparations, "a");
        // Visible pour `a` en attendant, mais pas gardé pour la séquence ; `b` lance sa propre vérification
        assert!(preparations.precision(&a).unwrap().provisoire);
        assert!(preparations.precision(&b).is_none());
        preparer(
            &mut preparations,
            &appels,
            &b,
            Ok(echec_image()),
            Ok(sol_plat()),
            Ok(verifiee(false)),
        );
        attendre(&mut preparations, "b");
        assert!(!preparations.precision(&b).unwrap().provisoire);
        // La séquence est vérifiée : `a` en profite et n'est plus relancée
        assert!(!preparations.precision(&a).unwrap().provisoire);
        preparer(
            &mut preparations,
            &appels,
            &a,
            Ok(echec_image()),
            Ok(sol_plat()),
            Ok(verifiee(false)),
        );
        assert_eq!(appels.nombres()[2], 2);
    }

    #[test]
    fn photo_sans_sequence_verifiee_seule() {
        let mut preparations = Preparations::default();
        let appels = Appels::default();
        let (a, b) = (photo("a", None), photo("b", None));
        for p in [&a, &b] {
            preparer(
                &mut preparations,
                &appels,
                p,
                Ok(echec_image()),
                Ok(sol_plat()),
                Ok(verifiee(false)),
            );
        }
        attendre(&mut preparations, "a");
        attendre(&mut preparations, "b");
        assert_eq!(appels.nombres()[2], 2);
        assert!(preparations.sequences.is_empty());
        assert!(preparations.precision(&a).is_some() && preparations.precision(&b).is_some());
    }

    #[test]
    fn sequences_gardees_en_nombre_limite() {
        let mut sequences = Vec::new();
        for i in 0..SEQUENCES_GARDEES_MAX + 5 {
            garder_la_sequence(&mut sequences, &format!("s{i}"), verifiee(false));
        }
        assert_eq!(sequences.len(), SEQUENCES_GARDEES_MAX);
        assert_eq!(sequences[0].0, "s5");
        garder_la_sequence(&mut sequences, "s5", verifiee(false));
        assert_eq!(sequences.len(), SEQUENCES_GARDEES_MAX);
    }

    #[test]
    fn pont_et_precision_visee() {
        let mut preparations = Preparations::default();
        assert!(!preparations.sur_un_pont("a"));
        preparations.definir_sur_un_pont(true, &[]);
        assert!(preparations.calage().sur_un_pont);
        let p = Photo {
            precision_horizontale: Some(2.0),
            cap_precis: Some(91.25),
            ..photo("a", None)
        };
        let v = photo_visee(&p);
        assert_eq!(v.precision_declaree, Some(2.0));
        assert!(v.cap_precis);
        let declaree = Photo {
            precision_declaree: Some(0.05),
            ..p.clone()
        };
        assert_eq!(photo_visee(&declaree).precision_declaree, Some(0.05));
        // GPS de relevé : corrigé, sans précision propre dans l'EXIF.
        assert!(!v.gps_de_releve);
        let corrigee = |photo: &Photo| {
            photo_visee(&Photo {
                correction_differentielle: true,
                ..photo.clone()
            })
        };
        assert!(corrigee(&p).gps_de_releve);
        assert!(!corrigee(&declaree).gps_de_releve);
        let nulle = Photo {
            precision_horizontale: Some(0.0),
            cap_precis: None,
            ..p
        };
        let v = photo_visee(&nulle);
        assert_eq!(v.precision_declaree, None);
        assert!(!v.cap_precis);
    }

    /// La détection du tablier (photo affichée sur un pont) vaut la case « Sur un pont », sans la toucher ;
    /// en quittant le pont, l'état retombe sauf si la case est cochée. Rien de connu (`None`) ne change rien.
    #[test]
    fn la_detection_du_profil_vaut_la_case_sur_un_pont() {
        let mut preparations = Preparations::default();
        assert!(!preparations.sur_un_pont("a"));
        assert!(!preparations.sur_un_pont_automatique("a"));
        assert!(
            !preparations.poser_sur_un_pont_automatique("a", None),
            "rien de connu : pas de changement"
        );
        assert!(
            preparations.poser_sur_un_pont_automatique("a", Some(true)),
            "première détection : changement"
        );
        assert!(preparations.sur_un_pont("a"));
        assert!(preparations.calage().sur_un_pont);
        assert!(
            !preparations.poser_sur_un_pont_automatique("a", Some(true)),
            "détection inchangée : pas de recalcul à demander"
        );
        // Détection en cours pour la photo suivante : le pont reste retenu, sans basculer
        assert!(!preparations.poser_sur_un_pont_automatique("a", None));
        assert!(preparations.sur_un_pont("a"));
        // En quittant le pont, la détection s'efface toute seule
        assert!(preparations.poser_sur_un_pont_automatique("a", Some(false)));
        assert!(!preparations.sur_un_pont("a"));
        // La case cochée à la main tient même sans détection, et l'état suit les deux à la fois
        preparations.definir_sur_un_pont(true, &[]);
        assert!(preparations.sur_un_pont("a"));
        assert!(!preparations.sur_un_pont_automatique("a"));
        preparations.poser_sur_un_pont_automatique("a", Some(true));
        preparations.definir_sur_un_pont(false, &[]);
        assert!(
            preparations.sur_un_pont("a"),
            "la détection tient seule, la case décochée ne l'emporte pas"
        );
        preparations.poser_sur_un_pont_automatique("a", Some(false));
        assert!(!preparations.sur_un_pont("a"));
    }

    /// La case cochée ensuite pour une autre mesure ne touche pas la photo « a », qui porte la sienne ; la case cochée
    /// pour « a » ne touche pas l'autre mesure.
    #[test]
    fn la_case_sur_un_pont_ne_vaut_que_pour_la_mesure_en_cours() {
        let mut preparations = Preparations::default();
        let mesures = || [vec!["a", "b"], vec!["c", "d"]].into_iter();
        preparations.suivre_les_photos_mesurees(mesures().take(1));
        preparations.definir_sur_un_pont(true, &["c"]);
        assert!(preparations.suivre_les_photos_mesurees(mesures()));
        let etats = |p: &Preparations| ["a", "b", "c", "d"].map(|id| p.sur_un_pont(id));
        assert_eq!(etats(&preparations), [false, false, true, true]);
        assert!(
            !preparations.suivre_les_photos_mesurees(mesures()),
            "rien de neuf : pas de recalcul"
        );
        preparations.definir_sur_un_pont(false, &["c", "d"]);
        preparations.definir_sur_un_pont(true, &["a", "b"]);
        preparations.suivre_les_photos_mesurees(mesures());
        assert_eq!(etats(&preparations), [true, true, false, false]);
        assert!(!preparations.sur_un_pont_automatique("a"));
    }

    /// Vue partagée : la photo de droite, jamais affichée seule, suit celle de gauche, détectée sur le tablier ; une
    /// lecture qui tranche pour elle l'emporte.
    #[test]
    fn une_photo_mesuree_sans_detection_suit_les_autres_photos_de_sa_mesure() {
        let mut preparations = Preparations::default();
        let mesures = || std::iter::once(vec!["gauche", "droite"]);
        preparations.poser_sur_un_pont_automatique("gauche", Some(true));
        preparations.suivre_les_photos_mesurees(mesures());
        assert!(preparations.sur_un_pont("droite"));
        assert!(preparations.sur_un_pont_automatique("droite"));
        preparations.poser_sur_un_pont_automatique("droite", Some(false));
        preparations.suivre_les_photos_mesurees(mesures());
        assert!(!preparations.sur_un_pont("droite"));
        assert!(preparations.sur_un_pont("gauche"));
    }

    /// Une photo de pont seulement regardée ne cale pas les autres photos de sa séquence, dossier rouvert compris.
    #[test]
    fn une_photo_de_pont_sans_mesure_garde_son_etat() {
        let mut preparations = Preparations::default();
        for id in ["mesuree", "pont"] {
            preparations.donner_lectures(id, "s", calage_de("s", 0.0));
        }
        let mesures = || std::iter::once(vec!["mesuree"]);
        preparations.poser_sur_un_pont_automatique("pont", Some(true));
        preparations.suivre_les_photos_mesurees(mesures());
        preparations.poser_sur_un_pont_automatique("mesuree", Some(false));
        preparations.suivre_les_photos_mesurees(mesures());
        let ponts = |p: &Preparations| p.calage().ponts_par_photo.clone();
        let attendus = BTreeMap::from([("mesuree".to_owned(), false), ("pont".to_owned(), true)]);
        assert_eq!(ponts(&preparations), attendus);

        let gardees = preparations.garder(&[&photo("mesuree", Some("s"))]);
        let mut reprises = Preparations::reprendre(gardees);
        reprises.suivre_les_photos_mesurees(mesures());
        assert_eq!(ponts(&reprises), attendus);
    }

    /// Essai réel : photo à 360° imajbox de Côte-d'Or (position RTK, séquence imajbox). Lecture par lecture avec leur
    /// durée, puis la préparation complète par `Preparations`, dont le calage doit donner la même inclinaison.
    ///
    /// Lancer (réseau : image HD d'environ 5 Mo, services Panoramax et altimétrie IGN) :
    /// `cargo test --release -p appli preparation_reelle -- --ignored --nocapture`
    #[test]
    #[ignore = "réseau : télécharge une photo HD à 360° (Panoramax) et lit l'altimétrie IGN"]
    fn preparation_reelle_photo_imajbox() {
        use services::panoramax::photo_par_id;
        use services::{Application, ClientWeb};

        use crate::mesures::lectures::{lire_inclinaison_image, lire_sol, verifier_position};

        let client = Arc::new(ClientWeb::new(
            Application {
                dossier_cache: "visura-essai",
                agent: "Visura-essai",
            },
            None,
        ));
        let photo = photo_par_id(&client, "507b4204-ff1f-411b-93ed-63c88df9e513").expect("photo");
        println!(
            "photo {} : séquence {:?}, cap {:?}, précision déclarée {:?}, différentielle {}",
            photo.id,
            photo.sequence,
            photo.cap_de_mesure(),
            photo.precision_declaree,
            photo.correction_differentielle
        );
        let debut = Instant::now();
        let estimation = lire_inclinaison_image(&client, &photo).expect("image");
        println!("image : {:.1} s", debut.elapsed().as_secs_f64());
        match &estimation {
            Estimation::Trouvees(v) => println!(
                "  verticales : {:.2}° vers {:.0}°, sigma {:.2}°, {} segments, {} arêtes, fragile {:?}",
                v.inclinaison, v.vers_cap, v.sigma, v.nombre_segments, v.aretes, v.raison_fragile
            ),
            Estimation::Echec { raison, elargies } => {
                println!("  échec : {raison} ; élargies {}", elargies.is_some());
            }
        }
        let debut = Instant::now();
        let (sol, diagnostic) = lire_sol(&client, &photo).expect("sol");
        println!("sol : {:.1} s", debut.elapsed().as_secs_f64());
        println!("  sol sous le véhicule : {sol:?}");
        println!("  relief : {diagnostic:?}");
        let debut = Instant::now();
        let position = verifier_position(&client, &photo);
        println!("position : {:.1} s", debut.elapsed().as_secs_f64());
        println!("  {position:?}");

        // Préparation complète, en tâches de fond
        let mut preparations = Preparations::default();
        let debut = Instant::now();
        preparations.preparer(&Context::default(), &client, &photo);
        while preparations.en_cours(&photo.id) && debut.elapsed() < Duration::from_secs(120) {
            preparations.relever();
            std::thread::sleep(Duration::from_millis(50));
        }
        preparations.relever();
        println!(
            "préparation complète : {:.1} s",
            debut.elapsed().as_secs_f64()
        );
        println!("  erreur : {:?}", preparations.erreur(&photo.id));
        let inclinaison = preparations.calage().inclinaison(&photo.id);
        if let Some(i) = inclinaison {
            println!(
                "  inclinaison {:.2}° vers {:.0}°, sigma {:.2}°, source {}",
                i.inclinaison,
                i.vers_cap,
                i.sigma,
                i.source.nom()
            );
        } else {
            println!("  photo non calée");
        }
        let verifiee = preparations.precision(&photo);
        println!(
            "  position vérifiée : {:?}",
            verifiee.map(|r| (r.precision, r.motif.as_str()))
        );
        assert_eq!(verifiee, Some(&position));
        if let Estimation::Trouvees(v) = estimation {
            let i = inclinaison.expect("calée");
            assert_eq!(i.verticale_vraie, v.verticale_vraie);
        }
    }
}
