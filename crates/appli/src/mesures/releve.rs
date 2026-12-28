// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Relevé d'objets : un objet visé au pied sur deux photos devient un point de la couche SIG.
//!
//! La visée est celle de la mesure de hauteur ([`Mesures`], sans sommet) : mêmes calculs, même vue partagée. Dès que les
//! visées se croisent, l'objet est placé dans la couche. Il reste celui du pointage en cours jusqu'au clic suivant dans la
//! photo : on peut le viser encore depuis une autre photo, et ses champs se remplissent dans l'onglet « SIG ».

use std::sync::Arc;
use std::time::{Duration, Instant};

use coeur::hauteur::Direction;
use coeur::releve::{EcartAltitude, ErreurPose, PoseAuSol, ecart_d_altitude, poser_au_sol};
use coeur::sig::Valeur;
use coeur::triangulation::ErreurTriangulation;
use eframe::egui::Context;
use geo::geodesie::LonLat;
use interface::tache::Tache;
use services::ClientWeb;
use services::lieu::{Lieu, decrire_lieu, texte_pr};
use services::panoramax::{Photo, distance_m};

use crate::horloge;
use crate::mesures::lectures::lire_sol_au_point;
use crate::mesures::mesure_hauteur::{
    Mesures, SessionHauteur, hauteur_camera, hauteur_camera_connue, viser_photo,
};
use crate::mesures::preparation::Preparations;
use crate::sig::SessionSig;
use crate::sig::objets_du_releve::{
    DEPLACEMENT_MAX_M, EtatCouche, ObjetReleve, Placement, VueDeLObjet,
};

/// Erreur de la hauteur de caméra (m), connue ou supposée, pour un objet placé depuis une seule photo (valeurs de départ, à
/// ajuster à l'essai).
const ERREUR_HAUTEUR_CONNUE: f64 = 0.05;
const ERREUR_HAUTEUR_SUPPOSEE: f64 = 0.30;
/// Durée pendant laquelle un objet s'affine encore une fois le suivant commencé : ses lectures (position GPS vérifiée,
/// inclinaison, sol) arrivent en quelques secondes (valeur de départ, à ajuster à l'essai).
const DUREE_DE_SUIVI: Duration = Duration::from_secs(60);
/// Attente avant de relire ce qu'un service n'a pas donné, doublée à chaque échec, et nombre de relances (10 min en tout).
const ATTENTE_RELANCE: Duration = Duration::from_secs(10);
const RELANCES_MAX: u32 = 6;

/// Les outils qui pointent dans la photo : un seul à la fois.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutilPhoto {
    Hauteur,
    Largeur,
    Releve,
    Simulation,
}

/// Place trouvée pour l'objet, et ce qui la qualifie.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub position: LonLat,
    /// Altitude du pied (m), si les visées la donnent.
    pub altitude: Option<f64>,
    /// Rayon d'incertitude sur la carte (m).
    pub incertitude: Option<f64>,
    /// Identifiants des photos visées.
    pub photos: Vec<String>,
    /// Date de la première photo.
    date: Option<String>,
}

impl Place {
    /// Colonnes que le relevé remplit seul, avec leurs valeurs. `sol_lu` : l'altitude du sol, plus sûre que celle des visées,
    /// est déjà dans la couche.
    fn valeurs(&self, sol_lu: bool) -> Vec<(&'static str, Valeur)> {
        let mut valeurs = vec![
            ("nb_visees", Valeur::Nombre(self.photos.len() as f64)),
            ("photos", Valeur::Texte(self.photos.join(";"))),
        ];
        let altitude = self.altitude.filter(|_| !sol_lu);
        let nombres = [("incert_m", self.incertitude), ("z_ngf", altitude)];
        for (colonne, nombre) in nombres {
            if let Some(nombre) = nombre {
                valeurs.push((colonne, au_centieme(nombre)));
            }
        }
        if let Some(date) = self.date.as_deref().and_then(|date| date.get(..10)) {
            valeurs.push(("date_photo", Valeur::Texte(date.to_owned())));
        }
        valeurs
    }
}

fn au_centieme(nombre: f64) -> Valeur {
    Valeur::Nombre((nombre * 100.0).round() / 100.0)
}

/// Objet de la couche placé par le pointage en cours.
struct ObjetPlace {
    id: ObjetReleve,
    /// Il est dans la couche : faux une fois annulé ou supprimé.
    present: bool,
    /// Dernière place écrite dans la couche.
    place: Place,
    /// Position où ce qui l'entoure a été lu, ou est en cours de lecture ; `None` : à lire.
    lu_a: Option<LonLat>,
    /// L'altitude du sol à sa place a été lue.
    sol_lu: bool,
}

impl ObjetPlace {
    /// L'objet est là où le relevé l'a mis : faux s'il a été supprimé, ou rendu à une place antérieure.
    fn est_en_place(&self, sig: &SessionSig) -> bool {
        sig.a_l_objet_en(self.id, self.place.position)
    }

    /// Tient l'objet à jour dans la couche, sans geste à annuler, à mesure que les lectures des photos arrivent.
    fn affiner(
        &mut self,
        pointage: &Mesures,
        place: Option<Place>,
        preparations: &Preparations,
        sig: &mut SessionSig,
    ) {
        if let Some(place) = place
            && place != self.place
        {
            sig.affiner_du_releve(self.id, place.position, &place.valeurs(self.sol_lu));
            self.place = place;
        }
        let Some(mesure) = pointage.courante() else {
            return;
        };
        for visee in &mesure.saisie.visees {
            let vue = VueDeLObjet {
                photo: &visee.fiche,
                direction: visee.direction,
                hauteur_camera: hauteur_camera(preparations, &visee.fiche),
                calage: preparations.calage(),
            };
            sig.dessiner_au_pied_vise(self.id, &vue);
        }
    }

    /// Lecture à faire autour de l'objet : il vient d'être placé, ou son calage l'a nettement déplacé depuis la dernière.
    fn lecture_a_faire(&mut self, pointage: &Mesures) -> Option<Lecture> {
        let position = self.place.position;
        let lu_ici = |lu| distance_m(lu, position) <= DEPLACEMENT_MAX_M;
        if !self.present || self.lu_a.is_some_and(lu_ici) {
            return None;
        }
        self.lu_a = Some(position);
        let visees = pointage.courante().map(|mesure| &mesure.saisie.visees);
        let premiere = visees.and_then(|visees| visees.first());
        Some(Lecture {
            objet: self.id,
            position,
            sequence: premiere.and_then(|visee| visee.fiche.sequence.clone()),
            sol_lu: false,
            etape: EtapeLecture::ALancer,
            relances: 0,
        })
    }
}

/// Objet placé avant celui en cours : ses visées, tant que des lectures peuvent l'affiner.
struct Precedent {
    pointage: Mesures,
    objet: ObjetPlace,
    depuis_une_photo: bool,
    depuis: Instant,
}

/// Ce qui se lit autour d'un objet placé.
#[derive(Default)]
struct AutourDeLObjet {
    altitude: Option<f64>,
    lieu: Lieu,
    /// Tous les services ont répondu ; ce qui manque n'existe pas.
    complet: bool,
}

/// Numéros, dans l'historique, d'une visée et du placement qu'elle a produit.
#[derive(PartialEq, Eq)]
struct GestesLies {
    visee: u64,
    placement: u64,
}

struct Lecture {
    objet: ObjetReleve,
    position: LonLat,
    /// Séquence de la première photo visée, pour départager les routes d'un croisement.
    sequence: Option<String>,
    /// L'altitude du sol a été lue.
    sol_lu: bool,
    etape: EtapeLecture,
    relances: u32,
}

enum EtapeLecture {
    ALancer,
    EnCours(Tache<AutourDeLObjet>),
    /// Un service n'a pas répondu : à relire à cet instant.
    ARelancer(Instant),
}

impl Lecture {
    /// Fait avancer la lecture et remplit l'objet de ce qui est lu ; faux quand elle est finie ou abandonnée.
    fn avancer(
        &mut self,
        contexte: &Context,
        sig: &mut SessionSig,
        lancer: &impl Fn(&Self) -> Tache<AutourDeLObjet>,
    ) -> bool {
        let tache = match &mut self.etape {
            EtapeLecture::EnCours(tache) => tache,
            EtapeLecture::ALancer => {
                self.etape = EtapeLecture::EnCours(lancer(self));
                return true;
            }
            EtapeLecture::ARelancer(instant) => {
                let attente = instant.saturating_duration_since(Instant::now());
                if !attente.is_zero() {
                    contexte.request_repaint_after(attente);
                    return true;
                }
                if !sig.a_l_objet(self.objet) {
                    return false;
                }
                self.relances += 1;
                self.etape = EtapeLecture::EnCours(lancer(self));
                return true;
            }
        };
        let autour = match tache.relever() {
            Some(autour) => autour,
            None if tache.en_cours() => return true,
            None => AutourDeLObjet::default(),
        };
        self.sol_lu |= autour.altitude.is_some();
        sig.completer_du_releve(self.objet, self.position, &valeurs_autour(&autour));
        if autour.complet || self.relances == RELANCES_MAX {
            return false;
        }
        let attente = ATTENTE_RELANCE * 2_u32.pow(self.relances);
        self.etape = EtapeLecture::ARelancer(Instant::now() + attente);
        contexte.request_repaint_after(attente);
        true
    }
}

/// Le relevé d'objets : le pointage de l'objet en cours et l'objet de la couche qu'il a placé.
#[derive(Default)]
pub struct Releve {
    /// Visées de l'objet en cours ; actif quand l'outil l'est.
    pub pointage: Mesures,
    objet: Option<ObjetPlace>,
    /// Une visée vient d'être faite : l'objet est à placer dès que sa place est connue.
    a_placer: bool,
    /// L'objet est à placer d'après sa seule première visée.
    depuis_une_photo: bool,
    /// Une visée de plus est demandée : nombre de visées déjà faites, à garder.
    visees_a_completer: Option<usize>,
    /// Gestes faits par le relevé dans la couche, chacun avec celui de la visée qui l'a produit : ils s'annulent ensemble.
    gestes: Vec<GestesLies>,
    lectures: Vec<Lecture>,
    precedents: Vec<Precedent>,
}

impl Releve {
    pub fn actif(&self) -> bool {
        self.pointage.active()
    }

    /// Quitte le pointage en cours : le prochain clic vise un autre objet.
    fn commencer(&mut self, actif: bool) {
        let pointage = std::mem::take(&mut self.pointage);
        let depuis_une_photo = std::mem::take(&mut self.depuis_une_photo);
        if let Some(objet) = self.objet.take().filter(|objet| objet.present) {
            self.precedents.push(Precedent {
                pointage,
                objet,
                depuis_une_photo,
                depuis: Instant::now(),
            });
        }
        self.pointage.definir_active(actif);
        self.a_placer = false;
        self.visees_a_completer = None;
    }

    /// Visées de l'objet en cours et des objets qui s'affinent encore.
    pub fn pointages(&self) -> impl Iterator<Item = &Mesures> {
        let precedents = self.precedents.iter().map(|precedent| &precedent.pointage);
        std::iter::once(&self.pointage).chain(precedents)
    }

    pub fn pointages_mut(&mut self) -> impl Iterator<Item = &mut Mesures> {
        let precedents = self.precedents.iter_mut();
        std::iter::once(&mut self.pointage).chain(precedents.map(|p| &mut p.pointage))
    }

    /// Positions des photos visées, où la couche a besoin de l'altitude du sol.
    pub fn positions_des_photos(&self) -> Vec<LonLat> {
        self.pointages()
            .filter_map(Mesures::courante)
            .flat_map(|mesure| &mesure.saisie.visees)
            .map(|visee| visee.fiche.position)
            .collect()
    }

    /// Affine les objets précédents encore dans la couche.
    fn affiner_les_precedents(&mut self, preparations: &Preparations, sig: &mut SessionSig) {
        self.precedents.retain_mut(|precedent| {
            let suivi =
                precedent.depuis.elapsed() < DUREE_DE_SUIVI && precedent.objet.est_en_place(sig);
            if suivi {
                let pointage = &precedent.pointage;
                let place = place_des_visees(pointage, precedent.depuis_une_photo, preparations);
                precedent.objet.affiner(pointage, place, preparations, sig);
            }
            suivi
        });
    }

    /// L'objet du pointage est dans la couche.
    pub fn objet(&self) -> Option<ObjetReleve> {
        let objet = self.objet.as_ref()?;
        objet.present.then_some(objet.id)
    }

    /// Des visées sont attendues : l'objet n'est pas placé, ou une visée de plus est demandée.
    fn attend_une_visee(&self) -> bool {
        self.actif() && (self.objet().is_none() || self.visees_a_completer.is_some())
    }

    /// Les gestes `visee`, du pointage, et `placement`, de la couche, n'en font qu'un : la visée a placé l'objet.
    pub fn sont_lies(&self, visee: Option<u64>, placement: Option<u64>) -> bool {
        let (Some(visee), Some(placement)) = (visee, placement) else {
            return false;
        };
        self.gestes.contains(&GestesLies { visee, placement })
    }

    /// La lecture du lieu ou de l'altitude de l'objet en cours n'est pas finie.
    pub fn lecture_en_cours(&self) -> bool {
        let objet = self.objet();
        self.lectures
            .iter()
            .any(|lecture| Some(lecture.objet) == objet)
    }

    fn relever_les_lectures(
        &mut self,
        contexte: &Context,
        sig: &mut SessionSig,
        lancer: impl Fn(&Lecture) -> Tache<AutourDeLObjet>,
    ) {
        let precedents = self.precedents.iter_mut().map(|p| &mut p.objet);
        let mut objets: Vec<_> = self.objet.iter_mut().chain(precedents).collect();
        self.lectures.retain_mut(|lecture| {
            let a_suivre = lecture.avancer(contexte, sig, &lancer);
            for objet in objets.iter_mut().filter(|o| o.id == lecture.objet) {
                objet.sol_lu |= lecture.sol_lu;
            }
            a_suivre
        });
    }

    /// Demande ce qui se lit autour des objets, à la prochaine image ; une lecture à une ancienne place est abandonnée. Vrai
    /// s'il y a de quoi lire.
    fn demander_les_lectures(&mut self) -> bool {
        let courant = self.objet.iter_mut().map(|objet| (objet, &self.pointage));
        let precedents = self.precedents.iter_mut();
        let precedents = precedents.map(|p| (&mut p.objet, &p.pointage));
        let nouvelles: Vec<Lecture> = courant
            .chain(precedents)
            .filter_map(|(objet, pointage)| objet.lecture_a_faire(pointage))
            .collect();
        let a_lire = !nouvelles.is_empty();
        self.lectures
            .retain(|ancienne| nouvelles.iter().all(|n| n.objet != ancienne.objet));
        self.lectures.extend(nouvelles);
        a_lire
    }

    /// Suit le sort de l'objet placé : supprimé de la couche, il emporte son pointage.
    fn suivre_l_objet(&mut self, sig: &SessionSig) {
        let Some(objet) = &mut self.objet else {
            return;
        };
        let present = sig.a_l_objet(objet.id);
        if present && !objet.present {
            // Ce qui a été lu pendant son absence ne lui a pas été donné.
            objet.lu_a = None;
        }
        objet.present = present;
        let refusee = self.suivre_la_visee_de_plus(present);
        let supprime = !present
            && !self.a_placer
            && self.pointage.courante().is_some_and(|m| !m.est_vide())
            && (self.depuis_une_photo || refusee || triangule(&self.pointage));
        if supprime {
            self.commencer(true);
        }
    }

    /// Tient à jour la demande d'une visée de plus, que « Annuler » ou la suppression de l'objet ont pu périmer. Vrai si une
    /// visée est faite, sans avoir encore replacé l'objet.
    fn suivre_la_visee_de_plus(&mut self, objet_present: bool) -> bool {
        let Some(gardees) = self.visees_a_completer else {
            return false;
        };
        let mesure = self.pointage.courante();
        let faites = mesure.map_or(0, |mesure| mesure.saisie.visees.len());
        let en_attente = faites > gardees;
        if !en_attente || !objet_present {
            self.a_placer = false;
            self.visees_a_completer = objet_present.then_some(faites);
        }
        en_attente
    }

    /// Une visée vient d'être posée : l'objet est à placer. S'il l'est déjà d'après une seule photo, cela suffit toujours
    /// tant que la nouvelle visée n'est pas acceptée.
    fn noter_la_visee(&mut self) {
        self.a_placer = true;
        if self.objet().is_none() {
            self.depuis_une_photo = false;
        }
    }
}

fn pose_depuis_une_photo(
    pointage: &Mesures,
    preparations: &Preparations,
) -> Option<Result<PoseAuSol, ErreurPose>> {
    let visee = pointage.courante()?.saisie.visees.first()?;
    let hauteur = hauteur_camera(preparations, &visee.fiche);
    let erreur = match hauteur_camera_connue(preparations, &visee.fiche) {
        Some(_) => ERREUR_HAUTEUR_CONNUE,
        None => ERREUR_HAUTEUR_SUPPOSEE,
    };
    let visee = viser_photo(&visee.fiche, visee.direction, preparations);
    Some(poser_au_sol(&visee, hauteur, erreur))
}

/// Place que donnent les visées d'un objet ; une seule suffit si `depuis_une_photo`.
fn place_des_visees(
    pointage: &Mesures,
    depuis_une_photo: bool,
    preparations: &Preparations,
) -> Option<Place> {
    let mesure = pointage.courante()?;
    let visees = &mesure.saisie.visees;
    let (position, altitude, incertitude) = match &mesure.calcul.triangulation {
        Ok(t) => (t.position, t.altitude, t.incertitude),
        Err(ErreurTriangulation::MoinsDeDeuxVisees) if depuis_une_photo => {
            let pose = pose_depuis_une_photo(pointage, preparations)?.ok()?;
            (pose.position, None, Some(pose.incertitude))
        }
        Err(_) => return None,
    };
    Some(Place {
        position,
        altitude,
        incertitude,
        photos: visees.iter().map(|v| v.fiche.id.clone()).collect(),
        date: visees.first()?.fiche.date.clone(),
    })
}

fn triangule(pointage: &Mesures) -> bool {
    pointage
        .courante()
        .is_some_and(|mesure| mesure.calcul.triangulation.is_ok())
}

/// Colonnes à remplir d'après ce qui a été lu autour de l'objet. Ce qu'une lecture complète n'a pas trouvé est à vider : la
/// valeur d'une ancienne place n'y a plus de sens.
fn valeurs_autour(autour: &AutourDeLObjet) -> Vec<(&'static str, Valeur)> {
    let lieu = &autour.lieu;
    let pr = lieu
        .pr
        .map(|(numero, distance)| texte_pr(numero, distance).replacen("PR ", "", 1));
    let route = [("voie", lieu.voie.clone()), ("pr", pr)];
    let textes = route
        .into_iter()
        .filter(|_| !lieu.voie_incertaine)
        .chain([("commune", lieu.commune.clone())])
        .filter_map(|(colonne, texte)| match texte {
            Some(texte) => Some((colonne, Valeur::Texte(texte))),
            None => autour.complet.then_some((colonne, Valeur::Nulle)),
        });
    let altitude = autour.altitude.map(|z| ("z_ngf", au_centieme(z)));
    textes.chain(altitude).collect()
}

/// « 2026-12-24 ».
fn date_du_jour() -> String {
    let [annee, mois, jour, ..] = horloge::maintenant();
    format!("{annee}-{mois:02}-{jour:02}")
}

/// « Relevé du 24-12-2026 » : sans barre oblique, car ce nom devient celui du fichier.
fn nom_de_la_couche() -> String {
    let [annee, mois, jour, ..] = horloge::maintenant();
    format!("Relevé du {jour:02}-{mois:02}-{annee}")
}

impl SessionHauteur {
    // -- Outil ---------------------------------------------------------------------------------------------------

    /// Lance un outil de la photo, ou les arrête tous.
    pub fn choisir_l_outil(&mut self, outil: Option<OutilPhoto>) {
        self.mesures
            .definir_largeur_active(outil == Some(OutilPhoto::Largeur));
        self.mesures
            .definir_active(outil == Some(OutilPhoto::Hauteur));
        self.releve.commencer(outil == Some(OutilPhoto::Releve));
        self.simulation
            .definir_active(outil == Some(OutilPhoto::Simulation));
    }

    pub fn outil(&self) -> Option<OutilPhoto> {
        if self.releve.actif() {
            Some(OutilPhoto::Releve)
        } else if self.mesures.active() {
            Some(OutilPhoto::Hauteur)
        } else if self.mesures.largeur_active() {
            Some(OutilPhoto::Largeur)
        } else {
            self.simulation.active().then_some(OutilPhoto::Simulation)
        }
    }

    /// Un autre outil lancé sans passer par [`Self::choisir_l_outil`] (liste des mesures) arrête la simulation.
    pub fn exclure_la_simulation(&mut self) {
        if self.simulation.active() && self.outil() != Some(OutilPhoto::Simulation) {
            self.simulation.definir_active(false);
        }
    }

    /// Lance l'outil, ou l'arrête s'il est en cours.
    pub fn basculer_l_outil(&mut self, outil: OutilPhoto) {
        self.choisir_l_outil((self.outil() != Some(outil)).then_some(outil));
    }

    // -- Visées --------------------------------------------------------------------------------------------------

    /// Les visées de l'outil actif : celles du relevé, sinon celles des mesures de hauteur.
    pub fn pointage(&self) -> &Mesures {
        if self.releve.actif() {
            &self.releve.pointage
        } else {
            &self.mesures
        }
    }

    pub fn pointage_mut(&mut self) -> &mut Mesures {
        if self.releve.actif() {
            &mut self.releve.pointage
        } else {
            &mut self.mesures
        }
    }

    /// Les visées à montrer et à compléter ; aucune sans outil actif, ou quand l'objet du relevé est placé.
    pub fn pointage_en_cours(&self) -> Option<&Mesures> {
        let pointage = self.pointage();
        let en_cours =
            pointage.active() && (!self.releve.actif() || self.releve.attend_une_visee());
        en_cours.then_some(pointage)
    }

    /// Une visée de plus est demandée pour l'objet du relevé, déjà placé.
    pub fn visee_de_plus_demandee(&self) -> bool {
        self.releve.visees_a_completer.is_some()
    }

    /// Nombre de visées que la photo de droite ne remplace pas.
    pub fn visees_gardees(&self) -> usize {
        self.releve.visees_a_completer.unwrap_or(1)
    }

    /// Un clic dans la photo `photo` y viserait un pied.
    pub fn viserait_dans(&self, photo: &str) -> bool {
        self.pointage().active()
            && self
                .pointage_en_cours()
                .and_then(Mesures::courante)
                .and_then(|mesure| mesure.visee(photo))
                .is_none()
    }

    /// Vise le pied dans la photo affichée ; une fois l'objet du relevé placé, c'est le pied du suivant, sauf si une visée de
    /// plus est demandée. Vrai si la visée est posée.
    pub fn viser(&mut self, fiche: &Photo, direction: Direction) -> bool {
        if self.visee_de_plus_demandee() {
            return self.viser_une_autre_photo(fiche, direction);
        }
        if self.releve.actif() && self.pointage_en_cours().is_none() {
            self.releve.commencer(true);
        }
        let posee = self.pointage_mut().poser_visee(fiche, direction);
        if self.releve.actif() && posee {
            self.releve.noter_la_visee();
        }
        posee
    }

    /// Vise le pied dans une autre photo que celles des visées gardées, comme la photo de droite de la vue partagée. Vrai si
    /// la visée est posée.
    pub fn viser_une_autre_photo(&mut self, fiche: &Photo, direction: Direction) -> bool {
        let gardees = self.visees_gardees();
        let posee = self
            .pointage_mut()
            .poser_visee_de_droite(fiche, direction, gardees);
        self.actualiser();
        if self.releve.actif() && posee {
            self.releve.noter_la_visee();
        }
        posee
    }

    /// Vue partagée fermée par l'utilisateur : les visées refusées sont retirées, l'objet déjà placé reste où il est.
    pub fn renoncer_a_la_seconde_photo(&mut self) {
        let gardees = self.visees_gardees();
        self.pointage_mut().retirer_les_visees_refusees(gardees);
        self.releve.visees_a_completer = None;
        if self.releve.objet().is_some() {
            self.releve.a_placer = false;
        }
    }

    /// L'utilisateur en a fini avec l'objet placé : le prochain clic en vise un autre.
    pub fn valider_l_objet(&mut self) {
        if self.releve.objet().is_some() {
            self.renoncer_a_la_seconde_photo();
            self.releve.commencer(true);
        }
    }

    /// Demande une visée de plus pour l'objet placé ; rend la photo à afficher pour cela, celle de la première visée.
    pub fn demander_une_visee_de_plus(&mut self) -> Option<String> {
        self.releve.objet()?;
        let visees = &self.releve.pointage.courante()?.saisie.visees;
        let premiere = visees.first()?.fiche.id.clone();
        self.releve.visees_a_completer = Some(visees.len());
        Some(premiere)
    }

    /// Refait les résultats des visées et des mesures si un geste ou une lecture l'a demandé.
    pub fn actualiser(&mut self) {
        self.mesures.actualiser(&self.preparations);
        for pointage in self.releve.pointages_mut() {
            pointage.actualiser(&self.preparations);
        }
    }

    // -- Place de l'objet ----------------------------------------------------------------------------------------

    /// Place de l'objet d'après sa seule première visée, sur un sol supposé plat ; `None` hors du relevé.
    pub fn place_depuis_une_photo(&self) -> Option<Result<PoseAuSol, ErreurPose>> {
        let pointage = Some(&self.releve.pointage).filter(|pointage| pointage.active())?;
        pose_depuis_une_photo(pointage, &self.preparations)
    }

    /// Place l'objet d'après sa seule première visée.
    pub fn placer_depuis_une_photo(&mut self) {
        self.releve.pointage.retirer_les_visees_refusees(1);
        self.releve.depuis_une_photo = true;
        self.releve.a_placer = true;
    }

    /// Place de l'objet en cours, si ses visées la donnent.
    pub fn place_de_l_objet(&self) -> Option<Place> {
        place_des_visees(
            &self.releve.pointage,
            self.releve.depuis_une_photo,
            &self.preparations,
        )
    }

    /// Écart d'altitude entre les visées de l'objet : trop grand, elles ne visent pas le même pied.
    pub fn ecart_d_altitude(&self) -> Option<EcartAltitude> {
        let mesure = self.releve.pointage.courante()?;
        let t = mesure.calcul.triangulation.as_ref().ok()?;
        let visees: Vec<_> = mesure
            .saisie
            .visees
            .iter()
            .map(|v| viser_photo(&v.fiche, v.direction, &self.preparations))
            .collect();
        ecart_d_altitude(&visees, t.position, t.incertitude_relative)
    }

    // -- Couche SIG ----------------------------------------------------------------------------------------------

    /// L'objet attend que l'utilisateur dise s'il va dans la couche chargée ou dans une nouvelle. Pendant la préparation de
    /// fiches PDF, qui se servent de la couche, la question attend.
    pub fn attend_le_choix_de_la_couche(&self, sig: &SessionSig) -> bool {
        self.releve.actif()
            && self.releve.a_placer
            && !sig.gestes_bloques()
            && sig.etat_pour_le_releve() == EtatCouche::AChoisir
            && self.place_de_l_objet().is_some()
    }

    /// Choix de la couche refusé : la dernière visée est retirée.
    pub fn renoncer_a_placer(&mut self) {
        if !std::mem::take(&mut self.releve.depuis_une_photo) {
            self.releve.pointage.annuler();
        }
    }

    /// À chaque image : place l'objet dans la couche dès que ses visées le permettent, puis l'y tient à jour.
    pub fn suivre_le_releve(
        &mut self,
        contexte: &Context,
        client: &Arc<ClientWeb>,
        sig: &mut SessionSig,
    ) {
        let lancer = |lecture: &Lecture| lire_autour(contexte, client, lecture);
        self.releve.relever_les_lectures(contexte, sig, lancer);
        self.tenir_la_couche_a_jour(sig);
        if self.releve.demander_les_lectures() {
            contexte.request_repaint();
        }
    }

    /// Place l'objet dans la couche ou l'y affine.
    fn tenir_la_couche_a_jour(&mut self, sig: &mut SessionSig) {
        if sig.gestes_bloques() {
            return;
        }
        self.releve.affiner_les_precedents(&self.preparations, sig);
        if !self.releve.actif() {
            return;
        }
        self.releve.suivre_l_objet(sig);
        let place = self.place_de_l_objet();
        if !self.releve.a_placer {
            if let Some(objet) = self.releve.objet.as_mut().filter(|objet| objet.present) {
                objet.affiner(&self.releve.pointage, place, &self.preparations, sig);
            }
            return;
        }
        let Some(place) = place else {
            return;
        };
        match sig.etat_pour_le_releve() {
            EtatCouche::AChoisir => return,
            EtatCouche::Absente => sig.creer_la_couche_du_releve(nom_de_la_couche()),
            EtatCouche::Prete => {}
        }
        self.placer(place, sig);
    }

    /// Ajoute l'objet à la couche, ou l'y déplace après une visée de plus : un geste annulable.
    fn placer(&mut self, place: Place, sig: &mut SessionSig) {
        let connu = self.releve.objet.as_ref().filter(|objet| objet.present);
        let sol_lu = connu.is_some_and(|objet| objet.sol_lu);
        let mut valeurs = place.valeurs(sol_lu);
        valeurs.push(("date_mesure", Valeur::Texte(date_du_jour())));
        let Some(Placement { objet: id, geste }) =
            sig.placer_du_releve(self.releve.objet(), place.position, &valeurs)
        else {
            return;
        };
        if let Some(visee) = self.releve.pointage.dernier_geste() {
            self.releve.gestes.push(GestesLies {
                visee,
                placement: geste,
            });
        }
        self.releve.a_placer = false;
        self.releve.visees_a_completer = None;
        self.releve.objet = Some(ObjetPlace {
            id,
            present: true,
            place,
            lu_a: None,
            sol_lu,
        });
    }
}

/// Lit la voie, le PR, la commune et l'altitude du sol à la place de l'objet.
fn lire_autour(
    contexte: &Context,
    client: &Arc<ClientWeb>,
    lecture: &Lecture,
) -> Tache<AutourDeLObjet> {
    let client = Arc::clone(client);
    let position = lecture.position;
    let sequence = lecture.sequence.clone();
    Tache::lancer(contexte, move || {
        let sol = lire_sol_au_point(&client, position);
        let LonLat { lon, lat } = position;
        let lieu = decrire_lieu(&client, lon, lat, None, sequence.as_deref());
        AutourDeLObjet {
            complet: sol.is_ok() && lieu.as_ref().is_ok_and(|lieu| lieu.complet),
            altitude: sol.ok().flatten().map(|sol| sol.sol.altitude),
            lieu: lieu.unwrap_or_default(),
        }
    })
}

#[cfg(test)]
mod tests {
    use coeur::precision::{Resultat, Terrain};
    use coeur::repere::{PointLocal, vers_geographique, vers_local};
    use coeur::sol_vehicule::SourceSol;

    use super::*;
    use crate::historique;
    use crate::mesures::panneau_releve;
    use crate::photo::essais::fiche_a_360;
    use crate::sig::essais;
    use crate::sig::objets_du_releve::ChampsDuReleve;

    const ORIGINE: LonLat = LonLat {
        lon: 4.8,
        lat: 47.0,
    };

    /// Lieu à `est` m à droite et `nord` m devant l'origine.
    fn lieu(est: f64, nord: f64) -> LonLat {
        vers_geographique(PointLocal { est, nord }, ORIGINE)
    }

    /// Photo de la route, `nord` m plus loin que l'origine.
    fn photo(id: &str, nord: f64) -> Photo {
        Photo {
            id: id.to_owned(),
            position: lieu(0.0, nord),
            sequence: Some("s".to_owned()),
            date: Some("2025-06-11T06:06:10+00:00".to_owned()),
            ..fiche_a_360(Some(0.0))
        }
    }

    /// Direction du pied d'un objet au sol, vu d'une caméra à 2 m.
    fn vers(objet: LonLat, photo: &Photo) -> Direction {
        let local = vers_local(objet, photo.position);
        let distance = local.est.hypot(local.nord);
        Direction {
            cap: local.est.atan2(local.nord).to_degrees(),
            elevation: -2.0_f64.atan2(distance).to_degrees(),
        }
    }

    struct Banc {
        hauteur: SessionHauteur,
        sig: SessionSig,
    }

    impl Banc {
        fn nouveau(sig: SessionSig) -> Self {
            let mut hauteur = SessionHauteur::default();
            hauteur.choisir_l_outil(Some(OutilPhoto::Releve));
            Self { hauteur, sig }
        }

        fn avancer(&mut self) {
            self.hauteur.actualiser();
            self.hauteur.tenir_la_couche_a_jour(&mut self.sig);
            self.hauteur.releve.demander_les_lectures();
        }

        /// Fait toutes les lectures demandées, qui rendent `autour` ; une lecture à relancer attend.
        fn lire(&mut self, autour: fn() -> AutourDeLObjet) {
            let contexte = Context::default();
            let lancer = |_: &Lecture| Tache::lancer(&contexte, autour);
            let limite = Instant::now() + Duration::from_secs(5);
            loop {
                let releve = &mut self.hauteur.releve;
                releve.relever_les_lectures(&contexte, &mut self.sig, lancer);
                let attend = |l: &Lecture| matches!(l.etape, EtapeLecture::ARelancer(_));
                if releve.lectures.iter().all(attend) {
                    break;
                }
                assert!(Instant::now() < limite, "lecture sans fin");
                std::thread::sleep(Duration::from_millis(2));
            }
        }

        fn relancer_la_lecture(&mut self) {
            let lecture = &mut self.hauteur.releve.lectures[0];
            let EtapeLecture::ARelancer(instant) = &mut lecture.etape else {
                panic!("à relancer");
            };
            assert!(*instant > Instant::now() + Duration::from_secs(5));
            *instant = Instant::now();
        }

        /// La position GPS et la hauteur de caméra de la séquence sont vérifiées après coup.
        fn verifier_la_sequence(&mut self, hauteur_camera: f64) {
            let verifiee = Resultat {
                precision: Some(0.1),
                terrain: Terrain::Connu(SourceSol::LidarHd),
                motif: String::new(),
                nombre_photos: 20,
                dispersion: Some(0.05),
                hauteur_camera: Some(hauteur_camera),
                provisoire: false,
            };
            self.hauteur.preparations.donner_position("s", verifiee);
            self.hauteur.marquer_a_recalculer();
            self.avancer();
        }

        fn saisir(&mut self, index: usize, colonne: &str, texte: &str) {
            let couche = self.sig.couche_mut().unwrap();
            couche.poser_attribut(index, colonne, Valeur::Texte(texte.to_owned()));
        }

        fn viser(&mut self, objet: LonLat, photo: &Photo) {
            self.hauteur.viser(photo, vers(objet, photo));
            self.avancer();
        }

        fn viser_a_droite(&mut self, objet: LonLat, photo: &Photo) {
            self.hauteur
                .viser_une_autre_photo(photo, vers(objet, photo));
            self.avancer();
        }

        /// Objet visé depuis les photos à 0 et 10 m.
        fn relever(&mut self, objet: LonLat) {
            self.viser(objet, &photo("a", 0.0));
            self.viser_a_droite(objet, &photo("b", 10.0));
        }

        fn annuler(&mut self) {
            historique::annuler(&mut self.hauteur, &mut self.sig);
            self.avancer();
        }

        fn refaire(&mut self) {
            historique::refaire(&mut self.hauteur, &mut self.sig);
            self.avancer();
        }

        fn ecart_m(&self, index: usize, objet: LonLat) -> f64 {
            let place = self.sig.couche().unwrap().couche.objets[index]
                .premier_sommet()
                .unwrap();
            let local = vers_local(place.lon_lat(), objet);
            local.est.hypot(local.nord)
        }

        fn valeur(&self, index: usize, colonne: &str) -> Valeur {
            self.sig.couche().unwrap().couche.objets[index].attributs[colonne].clone()
        }

        fn nombre_de_visees(&self) -> usize {
            let mesure = self.hauteur.releve.pointage.courante();
            mesure.map_or(0, |mesure| mesure.saisie.visees.len())
        }
    }

    #[test]
    fn deux_visees_placent_l_objet_dans_une_couche_neuve() {
        let mut banc = Banc::nouveau(SessionSig::default());
        let objet = lieu(6.0, 12.0);
        banc.viser(objet, &photo("a", 0.0));
        assert!(banc.sig.couche().is_none(), "une seule visée");
        banc.viser_a_droite(objet, &photo("b", 10.0));
        assert_eq!(banc.sig.nombre_objets(), 1);
        assert!(banc.ecart_m(0, objet) < 0.05);
        assert_eq!(banc.valeur(0, "nb_visees"), Valeur::Nombre(2.0));
        assert_eq!(banc.valeur(0, "photos"), Valeur::Texte("a;b".to_owned()));
        assert_eq!(
            banc.valeur(0, "date_photo"),
            Valeur::Texte("2025-06-11".to_owned())
        );
        assert_eq!(banc.valeur(0, "type"), Valeur::Nulle);
        assert!(banc.hauteur.pointage_en_cours().is_none(), "objet placé");
    }

    #[test]
    fn le_clic_suivant_releve_un_autre_objet() {
        let mut banc = Banc::nouveau(SessionSig::default());
        banc.relever(lieu(6.0, 12.0));
        banc.relever(lieu(-5.0, 15.0));
        assert_eq!(banc.sig.nombre_objets(), 2);
        assert!(banc.ecart_m(0, lieu(6.0, 12.0)) < 0.05);
        assert!(banc.ecart_m(1, lieu(-5.0, 15.0)) < 0.05);
    }

    #[test]
    fn annuler_retire_l_objet_avec_la_visee_qui_l_a_place() {
        let mut banc = Banc::nouveau(SessionSig::default());
        banc.relever(lieu(6.0, 12.0));
        banc.annuler();
        assert_eq!((banc.sig.nombre_objets(), banc.nombre_de_visees()), (0, 1));
        assert!(
            banc.hauteur.pointage_en_cours().is_some(),
            "à viser de nouveau"
        );
        banc.refaire();
        assert_eq!((banc.sig.nombre_objets(), banc.nombre_de_visees()), (1, 2));
        banc.annuler();
        banc.annuler();
        assert_eq!((banc.sig.nombre_objets(), banc.nombre_de_visees()), (0, 0));
        banc.relever(lieu(6.0, 12.0));
        assert_eq!(banc.sig.nombre_objets(), 1);
    }

    #[test]
    fn une_visee_de_plus_deplace_le_meme_objet() {
        let mut banc = Banc::nouveau(SessionSig::default());
        let objet = lieu(6.0, 12.0);
        banc.relever(objet);
        let a_afficher = banc.hauteur.demander_une_visee_de_plus();
        assert_eq!(a_afficher.as_deref(), Some("a"));
        assert!(banc.hauteur.pointage_en_cours().is_some());
        banc.viser_a_droite(objet, &photo("b", 10.0));
        assert_eq!(banc.nombre_de_visees(), 2, "photo déjà visée");
        // Troisième clic à 1 m à côté : la position en tient compte.
        banc.viser_a_droite(lieu(7.0, 12.0), &photo("c", 20.0));
        assert_eq!((banc.sig.nombre_objets(), banc.nombre_de_visees()), (1, 3));
        assert_eq!(banc.valeur(0, "nb_visees"), Valeur::Nombre(3.0));
        assert!(banc.ecart_m(0, objet) > 0.05);
        assert!(!banc.hauteur.visee_de_plus_demandee());
        banc.annuler();
        assert_eq!((banc.sig.nombre_objets(), banc.nombre_de_visees()), (1, 2));
        assert!(banc.ecart_m(0, objet) < 0.05);
    }

    #[test]
    fn renoncer_a_une_visee_de_plus_laisse_l_objet_en_place() {
        let mut banc = Banc::nouveau(SessionSig::default());
        let objet = lieu(6.0, 12.0);
        banc.relever(objet);
        banc.hauteur.demander_une_visee_de_plus();
        banc.hauteur.renoncer_a_la_seconde_photo();
        banc.avancer();
        assert!(banc.hauteur.pointage_en_cours().is_none());
        assert!(banc.ecart_m(0, objet) < 0.05);
        banc.annuler();
        assert_eq!(banc.sig.nombre_objets(), 0, "aucun geste de trop");
    }

    #[test]
    fn une_couche_neuve_reprend_les_champs_de_la_precedente() {
        let mut banc = Banc::nouveau(SessionSig::default());
        banc.relever(lieu(6.0, 12.0));
        assert!(banc.sig.ajouter_un_champ("Hauteur"));
        assert!(banc.sig.ajouter_un_champ("id"));
        banc.sig.champs_du_releve.reprendre("commentaire", false);
        // Séance suivante, sans couche chargée.
        let garde = banc.sig.champs_du_releve.en_json();
        let mut banc = Banc::nouveau(SessionSig::default());
        banc.sig.champs_du_releve = ChampsDuReleve::depuis_json(&garde);
        banc.relever(lieu(6.0, 12.0));
        let colonnes = &banc.sig.couche().unwrap().couche.colonnes;
        assert_eq!(colonnes[..4], ["type", "Hauteur", "id", "voie"]);
        assert_eq!(banc.valeur(0, "id"), Valeur::Nombre(1.0));
    }

    #[test]
    fn valider_garde_l_objet_et_attend_le_suivant() {
        let mut banc = Banc::nouveau(SessionSig::default());
        banc.hauteur.valider_l_objet();
        banc.relever(lieu(6.0, 12.0));
        banc.hauteur.demander_une_visee_de_plus();
        banc.hauteur.valider_l_objet();
        banc.avancer();
        assert_eq!((banc.sig.nombre_objets(), banc.nombre_de_visees()), (1, 0));
        assert_eq!(
            panneau_releve::consigne(&banc.hauteur),
            "Cliquez au pied de l'objet à relever"
        );
        banc.relever(lieu(-5.0, 15.0));
        assert_eq!(banc.sig.nombre_objets(), 2);
        banc.hauteur.valider_l_objet();
        banc.annuler();
        assert_eq!(banc.sig.nombre_objets(), 1, "annulable après validation");
    }

    #[test]
    fn une_couche_deja_chargee_ne_recoit_rien_sans_accord() {
        let mut banc = Banc::nouveau(essais::session(&[(4.8, 47.0)]));
        banc.relever(lieu(6.0, 12.0));
        assert!(banc.hauteur.attend_le_choix_de_la_couche(&banc.sig));
        assert_eq!(
            panneau_releve::consigne(&banc.hauteur),
            "Choisissez la couche où placer l'objet"
        );
        assert_eq!(banc.sig.nombre_objets(), 1);
        banc.hauteur.renoncer_a_placer();
        banc.avancer();
        assert!(!banc.hauteur.attend_le_choix_de_la_couche(&banc.sig));
        assert_eq!(banc.nombre_de_visees(), 1);
        banc.viser_a_droite(lieu(6.0, 12.0), &photo("b", 10.0));
        banc.sig.recevoir_le_releve();
        banc.avancer();
        assert_eq!(banc.sig.nombre_objets(), 2);
        banc.relever(lieu(-5.0, 15.0));
        assert_eq!(banc.sig.nombre_objets(), 3, "la question ne revient pas");
    }

    #[test]
    fn un_objet_supprime_n_est_pas_replace() {
        let mut banc = Banc::nouveau(SessionSig::default());
        banc.relever(lieu(6.0, 12.0));
        banc.sig.supprimer_objet(0);
        banc.avancer();
        banc.avancer();
        assert_eq!((banc.sig.nombre_objets(), banc.nombre_de_visees()), (0, 0));
    }

    #[test]
    fn un_objet_se_place_depuis_une_seule_photo_puis_se_precise() {
        let mut banc = Banc::nouveau(SessionSig::default());
        let objet = lieu(6.0, 8.0);
        banc.viser(objet, &photo("a", 0.0));
        banc.hauteur.placer_depuis_une_photo();
        banc.avancer();
        assert_eq!(banc.valeur(0, "nb_visees"), Valeur::Nombre(1.0));
        assert!(banc.ecart_m(0, objet) < 0.05);
        let incertitude = |banc: &Banc| banc.hauteur.place_de_l_objet().unwrap().incertitude;
        let seule = incertitude(&banc).unwrap();
        banc.hauteur.demander_une_visee_de_plus();
        banc.viser_a_droite(objet, &photo("b", 10.0));
        assert_eq!((banc.sig.nombre_objets(), banc.nombre_de_visees()), (1, 2));
        assert!(incertitude(&banc).unwrap() < seule);
        banc.annuler();
        assert_eq!(banc.sig.nombre_objets(), 1);
    }

    #[test]
    fn un_objet_s_affine_encore_quand_le_suivant_est_commence() {
        let mut banc = Banc::nouveau(SessionSig::default());
        banc.relever(lieu(6.0, 12.0));
        let avant = banc.valeur(0, "incert_m").en_nombre().unwrap();
        banc.viser(lieu(-5.0, 15.0), &photo("a", 0.0));
        banc.verifier_la_sequence(2.0);
        let apres = banc.valeur(0, "incert_m").en_nombre().unwrap();
        assert!(apres < avant / 2.0, "{avant} puis {apres} m");
        assert_eq!(banc.sig.nombre_objets(), 1);
    }

    #[test]
    fn l_objet_se_dessine_au_pied_vise_et_un_recalage_a_la_main_reste() {
        let mut banc = Banc::nouveau(SessionSig::default());
        let objet = lieu(6.0, 12.0);
        let decalage = |banc: &Banc, photo: &str| {
            let objet = &banc.sig.couche().unwrap().couche.objets[0];
            objet.recalages.get(photo).map(|recalage| recalage.decalage)
        };
        banc.relever(objet);
        assert_eq!(decalage(&banc, "a"), None, "altitudes à lire");
        // Le sol monte de 0,5 m de la photo à l'objet : sans recalage, il se dessinerait au-dessus du pied visé.
        for (position, altitude) in [(photo("a", 0.0).position, 200.0), (objet, 200.5)] {
            banc.sig.donner_l_altitude(position, altitude);
        }
        let place = banc.hauteur.place_de_l_objet().unwrap().position;
        banc.sig.donner_l_altitude(place, 200.5);
        banc.avancer();
        let [lacet, tangage] = decalage(&banc, "a").expect("recalé");
        assert!(lacet.abs() < 0.002, "{lacet}");
        let attendu = (1.5_f64 / 180.0_f64.sqrt()).atan() - (2.0_f64 / 180.0_f64.sqrt()).atan();
        assert!(
            (tangage - attendu).abs() < 0.002,
            "{tangage} au lieu de {attendu}"
        );
        assert_eq!(decalage(&banc, "b"), None, "altitude de cette photo à lire");
        let index = 0;
        let couche = banc.sig.couche_mut().unwrap();
        let recalage = couche.couche.objets[index].recalages.get_mut("a").unwrap();
        recalage.decalage = [0.1, 0.1];
        recalage.automatique = false;
        banc.avancer();
        assert_eq!(decalage(&banc, "a"), Some([0.1, 0.1]));
    }

    #[test]
    fn un_seul_outil_a_la_fois() {
        let mut hauteur = SessionHauteur::default();
        for outil in [
            OutilPhoto::Releve,
            OutilPhoto::Hauteur,
            OutilPhoto::Simulation,
            OutilPhoto::Largeur,
        ] {
            hauteur.basculer_l_outil(outil);
            assert_eq!(hauteur.outil(), Some(outil));
        }
        hauteur.basculer_l_outil(OutilPhoto::Largeur);
        assert_eq!(hauteur.outil(), None);
    }

    /// Lecture complète sur la D70, à Saulieu, à 312,46 m.
    fn sur_la_d70() -> AutourDeLObjet {
        AutourDeLObjet {
            altitude: Some(312.456),
            lieu: Lieu {
                voie: Some("D70".to_owned()),
                pr: Some((2, 652.0)),
                commune: Some("Saulieu".to_owned()),
                ..Lieu::default()
            },
            complet: true,
        }
    }

    fn texte(texte: &str) -> Valeur {
        Valeur::Texte(texte.to_owned())
    }

    #[test]
    fn une_lecture_sans_reponse_est_relancee_sans_ecraser_la_saisie() {
        let mut banc = Banc::nouveau(SessionSig::default());
        banc.relever(lieu(6.0, 12.0));
        banc.lire(AutourDeLObjet::default);
        banc.relancer_la_lecture();
        banc.saisir(0, "commune", "Dijon");
        banc.lire(sur_la_d70);
        assert_eq!(banc.valeur(0, "voie"), texte("D70"));
        assert_eq!(banc.valeur(0, "commune"), texte("Dijon"));
        assert!(banc.hauteur.releve.lectures.is_empty(), "lecture finie");
    }

    #[test]
    fn a_un_croisement_la_voie_attend_que_la_route_suivie_soit_lue() {
        let mut banc = Banc::nouveau(SessionSig::default());
        banc.relever(lieu(6.0, 12.0));
        banc.lire(|| AutourDeLObjet {
            lieu: Lieu {
                voie: Some("D26".to_owned()),
                pr: Some((8, 10.0)),
                commune: Some("Saulieu".to_owned()),
                voie_incertaine: true,
                ..Lieu::default()
            },
            ..AutourDeLObjet::default()
        });
        assert_eq!(banc.valeur(0, "voie"), Valeur::Nulle);
        assert_eq!(banc.valeur(0, "pr"), Valeur::Nulle);
        assert_eq!(banc.valeur(0, "commune"), texte("Saulieu"));
        banc.relancer_la_lecture();
        banc.lire(sur_la_d70);
        assert_eq!(banc.valeur(0, "voie"), texte("D70"));
    }

    #[test]
    fn une_valeur_corrigee_ou_effacee_a_la_main_reste_apres_une_visee_de_plus() {
        let mut banc = Banc::nouveau(SessionSig::default());
        let objet = lieu(6.0, 12.0);
        banc.relever(objet);
        banc.lire(sur_la_d70);
        banc.saisir(0, "voie", "D26");
        let couche = banc.sig.couche_mut().unwrap();
        couche.poser_attribut(0, "z_ngf", Valeur::Nombre(310.0));
        couche.poser_attribut(0, "pr", Valeur::Nulle);
        banc.hauteur.demander_une_visee_de_plus();
        banc.viser_a_droite(objet, &photo("c", 20.0));
        banc.lire(|| AutourDeLObjet {
            altitude: Some(305.0),
            lieu: Lieu {
                commune: Some("Rouvray".to_owned()),
                ..sur_la_d70().lieu
            },
            complet: true,
        });
        assert_eq!(banc.valeur(0, "nb_visees"), Valeur::Nombre(3.0));
        assert_eq!(banc.valeur(0, "voie"), texte("D26"));
        assert_eq!(banc.valeur(0, "z_ngf"), Valeur::Nombre(310.0));
        assert_eq!(banc.valeur(0, "pr"), Valeur::Nulle);
        assert_eq!(banc.valeur(0, "commune"), texte("Rouvray"), "non corrigée");
    }

    #[test]
    fn annuler_une_saisie_garde_ce_qui_a_ete_lu_depuis() {
        let mut banc = Banc::nouveau(SessionSig::default());
        banc.relever(lieu(6.0, 12.0));
        banc.saisir(0, "type", "panneau");
        banc.lire(sur_la_d70);
        let avant = banc.valeur(0, "incert_m");
        banc.verifier_la_sequence(2.0);
        let precise = banc.valeur(0, "incert_m");
        assert_ne!(precise, avant);
        banc.hauteur.valider_l_objet();
        for attendu in [Valeur::Nulle, texte("panneau")] {
            if attendu.est_vide() {
                banc.sig.annuler();
            } else {
                banc.sig.refaire();
            }
            assert_eq!(banc.valeur(0, "type"), attendu);
            assert_eq!(banc.valeur(0, "voie"), texte("D70"));
            assert_eq!(banc.valeur(0, "z_ngf"), Valeur::Nombre(312.46));
            assert_eq!(banc.valeur(0, "incert_m"), precise);
        }
    }

    #[test]
    fn annuler_une_saisie_garde_un_champ_ajoute_depuis() {
        let mut banc = Banc::nouveau(SessionSig::default());
        banc.relever(lieu(6.0, 12.0));
        banc.saisir(0, "type", "panneau");
        assert!(banc.sig.ajouter_un_champ("Hauteur"));
        assert!(banc.sig.ajouter_un_champ("id"));
        banc.annuler();
        assert_eq!(banc.valeur(0, "type"), Valeur::Nulle);
        assert_eq!(banc.valeur(0, "id"), Valeur::Nombre(1.0));
        let colonnes = &banc.sig.couche().unwrap().couche.colonnes;
        for champ in ["Hauteur", "id"] {
            assert!(colonnes.iter().any(|colonne| colonne == champ), "{champ}");
        }
    }

    #[test]
    fn un_objet_nettement_deplace_par_le_calage_est_relu_a_sa_place() {
        let mut banc = Banc::nouveau(SessionSig::default());
        banc.viser(lieu(6.0, 8.0), &photo("a", 0.0));
        banc.hauteur.placer_depuis_une_photo();
        banc.avancer();
        banc.lire(|| AutourDeLObjet {
            lieu: Lieu {
                voie: Some("D26".to_owned()),
                pr: Some((8, 10.0)),
                ..Lieu::default()
            },
            complet: true,
            ..AutourDeLObjet::default()
        });
        assert_eq!(banc.valeur(0, "voie"), texte("D26"));
        // La caméra était en fait à 3 m : l'objet est moitié plus loin.
        banc.verifier_la_sequence(3.0);
        assert!(banc.ecart_m(0, lieu(9.0, 12.0)) < 0.05);
        banc.lire(|| AutourDeLObjet {
            lieu: Lieu {
                pr: None,
                ..sur_la_d70().lieu
            },
            ..sur_la_d70()
        });
        assert_eq!(banc.valeur(0, "voie"), texte("D70"));
        assert_eq!(banc.valeur(0, "pr"), Valeur::Nulle, "de l'ancienne place");
        assert_eq!(banc.valeur(0, "z_ngf"), Valeur::Nombre(312.46));
    }

    #[test]
    fn l_altitude_du_sol_l_emporte_sur_celle_des_visees() {
        let mut banc = Banc::nouveau(SessionSig::default());
        let objet = lieu(6.0, 12.0);
        banc.relever(objet);
        let affiner = |banc: &mut Banc, altitude: f64| {
            let place = Place {
                altitude: Some(altitude),
                ..banc.hauteur.place_de_l_objet().unwrap()
            };
            let hauteur = &mut banc.hauteur;
            let placee = hauteur.releve.objet.as_mut().unwrap();
            placee.affiner(
                &hauteur.releve.pointage,
                Some(place),
                &hauteur.preparations,
                &mut banc.sig,
            );
        };
        affiner(&mut banc, 314.0);
        assert_eq!(
            banc.valeur(0, "z_ngf"),
            Valeur::Nombre(314.0),
            "faute de mieux"
        );
        banc.lire(sur_la_d70);
        assert_eq!(banc.valeur(0, "z_ngf"), Valeur::Nombre(312.46));
        affiner(&mut banc, 315.0);
        assert_eq!(banc.valeur(0, "z_ngf"), Valeur::Nombre(312.46));
    }

    #[test]
    fn la_visee_de_plus_peut_se_faire_dans_la_vue_principale() {
        let mut banc = Banc::nouveau(SessionSig::default());
        let objet = lieu(6.0, 12.0);
        banc.relever(objet);
        banc.hauteur.demander_une_visee_de_plus();
        banc.viser(objet, &photo("c", 20.0));
        assert_eq!(banc.valeur(0, "nb_visees"), Valeur::Nombre(3.0));
        assert!(!banc.hauteur.visee_de_plus_demandee());
        banc.relever(lieu(-5.0, 15.0));
        assert_eq!(
            banc.sig.nombre_objets(),
            2,
            "le clic suivant en vise un autre"
        );
        assert!(banc.ecart_m(0, objet) < 0.05);
    }

    /// Un pied visé de l'autre côté de la route : les deux visées ne se croisent pas.
    fn a_cote() -> LonLat {
        lieu(-6.0, 12.0)
    }

    #[test]
    fn annuler_l_objet_oublie_la_visee_de_plus_demandee() {
        let mut banc = Banc::nouveau(SessionSig::default());
        let objet = lieu(6.0, 12.0);
        banc.relever(objet);
        banc.hauteur.demander_une_visee_de_plus();
        banc.annuler();
        assert!(!banc.hauteur.visee_de_plus_demandee());
        banc.viser_a_droite(a_cote(), &photo("b", 10.0));
        assert_eq!((banc.sig.nombre_objets(), banc.nombre_de_visees()), (0, 2));
        banc.viser_a_droite(objet, &photo("c", 20.0));
        assert_eq!(banc.valeur(0, "photos"), texte("a;c"), "refusée remplacée");
    }

    #[test]
    fn une_visee_de_plus_refusee_puis_annulee_ne_replace_pas_l_objet() {
        let mut banc = Banc::nouveau(SessionSig::default());
        banc.relever(lieu(6.0, 12.0));
        let geste = banc.sig.dernier_geste();
        banc.hauteur.demander_une_visee_de_plus();
        banc.viser_a_droite(a_cote(), &photo("c", 20.0));
        assert_eq!(banc.nombre_de_visees(), 3);
        banc.annuler();
        assert_eq!(banc.nombre_de_visees(), 2);
        assert_eq!(banc.sig.dernier_geste(), geste, "aucun geste de trop");
    }

    #[test]
    fn une_visee_de_plus_abandonnee_laisse_l_objet_place_depuis_une_photo() {
        let mut banc = Banc::nouveau(SessionSig::default());
        let objet = lieu(6.0, 8.0);
        banc.viser(objet, &photo("a", 0.0));
        banc.hauteur.placer_depuis_une_photo();
        banc.avancer();
        banc.hauteur.demander_une_visee_de_plus();
        banc.viser_a_droite(a_cote(), &photo("b", 10.0));
        banc.hauteur.renoncer_a_la_seconde_photo();
        banc.avancer();
        assert!(
            banc.hauteur.place_de_l_objet().is_some(),
            "précision connue"
        );
        banc.verifier_la_sequence(3.0);
        assert!(banc.ecart_m(0, lieu(9.0, 12.0)) < 0.05, "s'affine toujours");
        banc.sig.supprimer_objet(0);
        banc.avancer();
        assert_eq!((banc.sig.nombre_objets(), banc.nombre_de_visees()), (0, 0));
    }

    #[test]
    fn un_objet_place_depuis_une_photo_puis_annule_n_est_pas_replace_d_office() {
        let mut banc = Banc::nouveau(SessionSig::default());
        let objet = lieu(6.0, 8.0);
        banc.viser(objet, &photo("a", 0.0));
        banc.hauteur.placer_depuis_une_photo();
        banc.avancer();
        banc.annuler();
        banc.viser(objet, &photo("a", 0.0));
        assert_eq!((banc.sig.nombre_objets(), banc.nombre_de_visees()), (0, 1));
    }

    #[test]
    fn une_autre_couche_ne_recoit_rien_de_l_objet_de_la_precedente() {
        let mut banc = Banc::nouveau(SessionSig::default());
        banc.relever(lieu(6.0, 12.0));
        banc.relever(lieu(-5.0, 15.0));
        // Un dossier ouvert entre-temps : sa couche a aussi des objets 0 et 1, et reçoit le relevé.
        banc.sig = essais::session(&[(4.9, 47.1), (4.9, 47.2)]);
        banc.sig.recevoir_le_releve();
        let ouverte = banc.sig.couche().unwrap().couche.clone();
        banc.avancer();
        banc.verifier_la_sequence(2.0);
        banc.lire(sur_la_d70);
        assert_eq!(banc.sig.couche().unwrap().couche, ouverte);
        assert_eq!(banc.nombre_de_visees(), 0, "pointage oublié");
    }

    #[test]
    fn le_choix_de_la_couche_attend_la_fin_des_fiches_pdf() {
        let mut banc = Banc::nouveau(essais::session(&[(4.8, 47.0)]));
        banc.relever(lieu(6.0, 12.0));
        banc.sig.bloquer_les_gestes(true);
        assert!(!banc.hauteur.attend_le_choix_de_la_couche(&banc.sig));
        banc.sig.bloquer_les_gestes(false);
        assert!(banc.hauteur.attend_le_choix_de_la_couche(&banc.sig));
    }

    #[test]
    fn la_visee_attend_avec_son_objet_la_fin_des_fiches_pdf() {
        let mut banc = Banc::nouveau(SessionSig::default());
        banc.relever(lieu(6.0, 12.0));
        banc.annuler();
        let etat = |banc: &Banc| (banc.sig.nombre_objets(), banc.nombre_de_visees());
        assert_eq!(etat(&banc), (0, 1));
        banc.sig.bloquer_les_gestes(true);
        assert!(!historique::peut_refaire(&banc.hauteur, &banc.sig));
        banc.refaire();
        assert_eq!(etat(&banc), (0, 1));
        banc.sig.bloquer_les_gestes(false);
        banc.refaire();
        assert_eq!(etat(&banc), (1, 2));
    }

    #[test]
    fn les_valeurs_lues_vont_au_bon_objet() {
        let mut banc = Banc::nouveau(SessionSig::default());
        let objet = lieu(6.0, 12.0);
        banc.relever(objet);
        let id = banc.hauteur.releve.objet().unwrap();
        let valeurs = valeurs_autour(&AutourDeLObjet {
            lieu: Lieu {
                commune: None,
                ..sur_la_d70().lieu
            },
            ..sur_la_d70()
        });
        banc.sig.completer_du_releve(id, lieu(60.0, 12.0), &valeurs);
        assert_eq!(banc.valeur(0, "voie"), Valeur::Nulle, "lue ailleurs");
        banc.sig.completer_du_releve(id, objet, &valeurs);
        assert_eq!(banc.valeur(0, "voie"), texte("D70"));
        assert_eq!(banc.valeur(0, "pr"), texte("2 +0652"));
        assert_eq!(banc.valeur(0, "z_ngf"), Valeur::Nombre(312.46));
        assert_eq!(banc.valeur(0, "commune"), Valeur::Nulle);
    }
}
