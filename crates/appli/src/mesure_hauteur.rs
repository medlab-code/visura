// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Mesure de hauteur : état saisi (visées du pied, pieds de mesure, sommet), gestes, annulation et résultats recalculés.
//!
//! Ce qui est saisi est petit et copiable ([`Saisie`]) : les visées du pied, leurs pieds de mesure facultatifs et le
//! sommet, en directions BRUTES de leur photo (cap absolu et élévation, avant redressement par l'inclinaison). Tout le
//! reste en découle : la triangulation du pied, la hauteur, la verticale vraie du pied sur chaque photo visée
//! ([`Calcul`]). Une inclinaison qui arrive change donc la hauteur sans toucher à ce que l'utilisateur a pointé.
//!
//! Le pied de mesure (curseur du pied) est distinct de la visée : il ne change ni la triangulation ni la distance, il
//! règle seulement d'où part la hauteur sur cette photo (haut d'un muret, bas d'un panneau). À défaut, c'est la visée.
//!
//! Aucune interface ici, sauf le lancement des tâches de lecture du sol au point.

use std::sync::Arc;
use std::time::{Duration, Instant};

use coeur::calage::{Calage, NON_CALEE};
use coeur::hauteur::{
    Direction, ErreurHauteur, Hauteur, direction_a_la_hauteur, distance_du_pied,
    hauteur_de_la_direction, mesurer,
};
use coeur::repere::{PointLocal, vers_geographique, vers_local};
use coeur::triangulation::{
    ErreurTriangulation, LECTURES_SOL_MAX, SolAuPoint, Triangulation, sol_a_lire,
    trianguler_avec_sol_lu,
};
use coeur::visee::{trace_dans_photo, viser};
use eframe::egui::Context;
use geo::geodesie::LonLat;
use interface::tache::Tache;
use interface::theme::nombre;
use services::ClientWeb;
use services::panoramax::Photo;

use crate::carte::DessinCarte;
use crate::lectures::lire_sol_au_point;
use crate::preparation::{Preparations, photo_visee};

/// Début de la verticale tracée : sous le pied (m).
pub const DROITE_BAS: f64 = -2.0;
/// Fin de la verticale tracée (m).
pub const DROITE_HAUT: f64 = 12.0;
/// Pas des points de la verticale (m).
pub const DROITE_PAS: f64 = 0.1;
/// Hauteur où le curseur du sommet attend tant qu'il n'est pas posé (m).
pub const SOMMET_ATTENTE: f64 = 2.0;
/// Bornes de la hauteur du sommet (m).
pub const SOMMET_MIN: f64 = 0.05;
pub const SOMMET_MAX: f64 = 12.0;
/// Le pied se règle de −2 à +2 m, et reste au moins à cet écart sous le sommet (m).
pub const PIED_MAX: f64 = 2.0;
pub const ECART_PIED_SOMMET: f64 = 0.05;
/// Inclinaison maximale de la droite de mesure, à droite comme à gauche (degrés).
pub const AXE_MAX: f64 = 45.0;
/// En deçà, la droite est tenue pour verticale (degrés) : l'affichage ne distingue plus 0,0° de cette inclinaison.
const AXE_NEGLIGEABLE: f64 = 0.05;
/// Hauteur de caméra supposée quand elle n'est pas vérifiée (`DEFAULT_CAMERA_HEIGHT` de `web-measures`, m).
const HAUTEUR_CAMERA_DEFAUT: f64 = 1.9;
/// Portée (m) du pied supposé au sol plat, pour orienter la vue seulement.
const PORTEE_VUE_MIN: f64 = 2.0;
const PORTEE_VUE_MAX: f64 = 60.0;
/// Traces d'une visée dans les autres photos : nombre de points, en progression géométrique, et distances à la caméra (m)
/// quand celle du pied ne s'estime pas (visée au-dessus de l'horizon).
const TRACE_POINTS: usize = 40;
const TRACE_DISTANCE_MIN: f64 = 1.0;
const TRACE_DISTANCE_MAX: f64 = 100.0;
/// La trace va de la distance du pied au sol plat divisée par ce facteur à cette distance multipliée par lui : pour une
/// caméra à 1,9 m, le pied peut être de 0,25 m au-dessus à 0,28 m au-dessous du sol sous la voiture ; au-delà, il est dans
/// le prolongement du trait.
const TRACE_MARGE: f64 = 1.15;
/// Délai d'affichage d'une photo avant de lancer ses lectures : on ne prépare pas les photos qu'on ne fait que traverser.
const ATTENTE_PREPARATION: Duration = Duration::from_millis(700);
/// Un échec réseau est relancé par un nouvel appel : redessiner au bout de ce délai.
const RELANCE_LECTURES: Duration = Duration::from_secs(10);
/// Longueur (m) du trait de la carte pour une visée sans point triangulé.
const PORTEE_TRAIT_CARTE: f64 = 40.0;
/// Nombre de gestes gardés pour l'annulation.
const HISTORIQUE_MAX: usize = 200;

/// La droite de mesure est-elle inclinée (plus que [`AXE_NEGLIGEABLE`]) ?
pub fn est_inclinee(axe: f64) -> bool {
    axe.abs() >= AXE_NEGLIGEABLE
}

/// Visée du pied depuis une photo : la fiche (gardée pour les lectures), la direction brute pointée et, s'il a été
/// réglé, le pied de mesure (direction brute, sur la même droite), et l'inclinaison de la droite de mesure sur cette
/// photo (degrés, 0 = verticale, positif vers la droite).
#[derive(Clone, Debug, PartialEq)]
pub struct VisePhoto {
    pub fiche: Photo,
    pub direction: Direction,
    pub pied: Option<Direction>,
    pub axe: f64,
}

impl VisePhoto {
    /// Direction brute d'où part la hauteur : le pied réglé, sinon la visée.
    pub fn pied_de_mesure(&self) -> Direction {
        self.pied.unwrap_or(self.direction)
    }
}

/// Sommet : direction brute pointée dans une des photos visées.
#[derive(Clone, Debug, PartialEq)]
pub struct Sommet {
    pub photo: String,
    pub direction: Direction,
}

/// Ce que l'utilisateur a saisi pour une mesure.
#[derive(Clone, Debug, PartialEq)]
pub struct Saisie {
    pub nom: String,
    pub visees: Vec<VisePhoto>,
    pub sommet: Option<Sommet>,
}

/// Droite de mesure du pied vue d'une photo visée : la verticale vraie du pied, ou une droite inclinée autour de lui.
#[derive(Clone, Debug, PartialEq)]
pub struct Verticale {
    pub photo: String,
    /// Direction vraie (redressée) du pied de mesure.
    pub pied: Direction,
    /// Distance horizontale de la photo au pied (m), le long du cap du pied de mesure.
    pub distance: f64,
    /// Inclinaison de la droite autour du pied (degrés, 0 = verticale, positif vers la droite vue de la photo).
    pub axe: f64,
}

/// Résultats d'une saisie.
pub struct Calcul {
    pub triangulation: Result<Triangulation, ErreurTriangulation>,
    /// Une verticale par photo visée ; vide sans triangulation.
    pub verticales: Vec<Verticale>,
    /// `None` : pas de sommet, ou pas de triangulation.
    pub hauteur: Option<Result<Hauteur, ErreurHauteur>>,
}

impl Calcul {
    pub fn verticale(&self, photo: &str) -> Option<&Verticale> {
        self.verticales.iter().find(|v| v.photo == photo)
    }
}

/// Une mesure : sa saisie, ses résultats et la lecture du sol au point.
pub struct Mesure {
    pub saisie: Saisie,
    pub calcul: Calcul,
    sol_lu: Option<SolAuPoint>,
    /// Lectures du sol lancées pour le jeu de visées actuel.
    lectures_sol: usize,
    lecture: Option<Tache<Result<Option<SolAuPoint>, String>>>,
}

impl Mesure {
    fn nouvelle(saisie: Saisie) -> Self {
        Self {
            saisie,
            calcul: Calcul {
                triangulation: Err(ErreurTriangulation::MoinsDeDeuxVisees),
                verticales: Vec::new(),
                hauteur: None,
            },
            sol_lu: None,
            lectures_sol: 0,
            lecture: None,
        }
    }

    pub fn est_vide(&self) -> bool {
        self.saisie.visees.is_empty()
    }

    pub fn visee(&self, photo: &str) -> Option<&VisePhoto> {
        self.saisie.visees.iter().find(|v| v.fiche.id == photo)
    }

    /// Photo à ouvrir pour voir la mesure : celle du sommet, sinon la première visée.
    pub fn photo_a_ouvrir(&self) -> Option<&str> {
        match &self.saisie.sommet {
            Some(sommet) => Some(&sommet.photo),
            None => self.saisie.visees.first().map(|v| v.fiche.id.as_str()),
        }
    }

    /// Texte de résultat de la liste : hauteur et incertitude, motif du refus, ou ce qu'il reste à faire.
    pub fn resume(&self) -> String {
        match &self.calcul.hauteur {
            Some(Ok(h)) => match h.incertitude {
                Some(u) => format!("{} m ± {} m", nombre(h.valeur, 2), nombre(u, 2)),
                None => format!("{} m (incertitude non calculable)", nombre(h.valeur, 2)),
            },
            Some(Err(erreur)) => erreur.to_string(),
            None => match (&self.calcul.triangulation, self.saisie.visees.len()) {
                (_, 0) => "aucune visée".to_owned(),
                (_, 1) => "1 visée : passez à une autre photo".to_owned(),
                (Err(erreur), _) => erreur.to_string(),
                (Ok(_), _) => "sommet à poser".to_owned(),
            },
        }
    }

    /// Hauteur (m) du curseur du sommet sur la verticale du pied, et si le sommet est posé. Le sommet posé est lu sur
    /// la verticale de sa propre photo, puis reporté à la même hauteur sur les autres.
    pub fn hauteur_du_sommet(&self, calage: &Calage) -> (f64, bool) {
        let Some(sommet) = &self.saisie.sommet else {
            return (SOMMET_ATTENTE, false);
        };
        let hauteur = self
            .calcul
            .verticale(&sommet.photo)
            .map(|v| hauteur_de(calage, v, sommet.direction));
        (hauteur.unwrap_or(SOMMET_ATTENTE), hauteur.is_some())
    }

    /// Inclinaison (degrés) de la droite qui compte pour le résultat : celle de la photo du sommet s'il est posé,
    /// sinon celle de la photo `affichee`.
    pub fn axe_qui_compte(&self, affichee: &str) -> f64 {
        let photo = self.saisie.sommet.as_ref().map_or(affichee, |s| &s.photo);
        self.visee(photo).map_or(0.0, |v| v.axe)
    }
}

/// Direction brute du point de la droite `v` situé à la longueur `h` (m) du pied de mesure.
pub fn direction_brute_a(calage: &Calage, v: &Verticale, h: f64) -> Direction {
    let vraie = direction_a_la_hauteur(v.pied, v.distance, v.axe, h);
    let (cap, elevation) = calage.incliner(&v.photo, vraie.cap, vraie.elevation);
    Direction { cap, elevation }
}

/// Longueur (m) depuis le pied de mesure, le long de la droite `v`, d'une direction brute de la photo de `v`.
fn hauteur_de(calage: &Calage, v: &Verticale, brute: Direction) -> f64 {
    hauteur_de_la_direction(v.pied, v.distance, v.axe, redresse(calage, &v.photo, brute))
}

/// Hauteur (m) dont il faut monter sur la verticale `v` pour avancer d'un pixel de l'image HD (largeur `largeur_hd`
/// pixels pour 360°), mesurée à la hauteur du pied.
pub fn metres_par_pixel_hd(calage: &Calage, v: &Verticale, largeur_hd: f64) -> f64 {
    let (a, b) = (
        direction_brute_a(calage, v, 0.0),
        direction_brute_a(calage, v, DROITE_PAS),
    );
    let (ea, eb) = (a.elevation.to_radians(), b.elevation.to_radians());
    let ecart_cap = (b.cap - a.cap).to_radians();
    let cosinus = ea.sin() * eb.sin() + ea.cos() * eb.cos() * ecart_cap.cos();
    let radians_par_metre = cosinus.clamp(-1.0, 1.0).acos() / DROITE_PAS;
    std::f64::consts::TAU / largeur_hd / radians_par_metre
}

fn redresse(calage: &Calage, photo: &str, brute: Direction) -> Direction {
    let (cap, elevation) = calage.redresser(photo, brute.cap, brute.elevation);
    Direction { cap, elevation }
}

/// Copie de l'état saisi, pour l'annulation.
struct Instantane {
    saisies: Vec<Saisie>,
    courante: Option<usize>,
}

/// Les mesures de hauteur de la session.
#[derive(Default)]
pub struct Mesures {
    mesures: Vec<Mesure>,
    courante: Option<usize>,
    active: bool,
    historique: Vec<Instantane>,
    a_recalculer: bool,
}

impl Mesures {
    pub fn active(&self) -> bool {
        self.active
    }

    pub fn definir_active(&mut self, active: bool) {
        self.active = active;
    }

    pub fn liste(&self) -> &[Mesure] {
        &self.mesures
    }

    pub fn indice_courante(&self) -> Option<usize> {
        self.courante
    }

    pub fn courante(&self) -> Option<&Mesure> {
        self.mesures.get(self.courante?)
    }

    /// Il y a quelque chose à montrer : une mesure, ou la mesure est active.
    pub fn visible(&self) -> bool {
        self.active || !self.mesures.is_empty()
    }

    /// Les résultats sont à refaire (par exemple une inclinaison est arrivée).
    pub fn marquer_a_recalculer(&mut self) {
        self.a_recalculer = true;
    }

    // -- Gestes --------------------------------------------------------------------------------------------------

    /// Pose la visée du pied de la photo `fiche`, dans la direction brute `direction`. Une visée par photo : tant que
    /// le sommet n'est pas posé, une nouvelle visée remplace celle de la photo (et efface son pied de mesure et remet sa
    /// droite à la verticale) ;
    /// ensuite, elle est sans effet (le pied se règle par son curseur). Vrai si la visée a été posée.
    pub fn poser_visee(&mut self, fiche: &Photo, direction: Direction) -> bool {
        if let Some(mesure) = self.courante()
            && mesure.saisie.sommet.is_some()
            && mesure.visee(&fiche.id).is_some()
        {
            return false;
        }
        self.memoriser();
        let indice = self.indice_ou_creer_courante();
        let mesure = &mut self.mesures[indice];
        match mesure
            .saisie
            .visees
            .iter_mut()
            .find(|v| v.fiche.id == fiche.id)
        {
            Some(visee) => {
                visee.direction = direction;
                visee.pied = None;
                visee.axe = 0.0;
            }
            None => mesure.saisie.visees.push(VisePhoto {
                fiche: fiche.clone(),
                direction,
                pied: None,
                axe: 0.0,
            }),
        }
        mesure.lectures_sol = 0;
        self.a_recalculer = true;
        true
    }

    /// Place le sommet à `hauteur` m sur la verticale du pied vue de `photo` (bornée de 0,05 à 12 m). Le sommet
    /// appartient dès lors à cette photo. Faux si la photo n'a pas de verticale.
    pub fn poser_sommet(&mut self, calage: &Calage, photo: &str, hauteur: f64) -> bool {
        let Some(indice) = self.courante else {
            return false;
        };
        let Some(verticale) = self.mesures[indice].calcul.verticale(photo) else {
            return false;
        };
        let direction = direction_brute_a(calage, verticale, hauteur.clamp(SOMMET_MIN, SOMMET_MAX));
        self.memoriser();
        self.mesures[indice].saisie.sommet = Some(Sommet {
            photo: photo.to_owned(),
            direction,
        });
        self.a_recalculer = true;
        true
    }

    /// Règle le pied de mesure de la photo `photo` à `hauteur` m (bornée de −2 à +2 m et au moins 0,05 m sous le
    /// sommet) de la verticale actuelle. La visée ne change pas, donc ni le point triangulé ni la distance : seul le
    /// départ de la hauteur bouge, et le sommet reste en place dans l'image. Faux si la photo n'a pas de verticale.
    pub fn regler_pied(&mut self, calage: &Calage, photo: &str, hauteur: f64) -> bool {
        let Some(indice) = self.courante else {
            return false;
        };
        let mesure = &self.mesures[indice];
        let Some(verticale) = mesure.calcul.verticale(photo) else {
            return false;
        };
        let (sommet, pose) = mesure.hauteur_du_sommet(calage);
        let haut = if pose {
            PIED_MAX.min(sommet - ECART_PIED_SOMMET)
        } else {
            PIED_MAX
        };
        let pied = direction_brute_a(calage, verticale, hauteur.clamp(-PIED_MAX, haut));
        self.memoriser();
        if let Some(visee) = self.mesures[indice]
            .saisie
            .visees
            .iter_mut()
            .find(|v| v.fiche.id == photo)
        {
            visee.pied = Some(pied);
        }
        self.a_recalculer = true;
        true
    }

    /// Incline à `axe` degrés (bornés à ±[`AXE_MAX`]) la droite de mesure de la photo `photo`, autour du pied de
    /// mesure. Si le sommet posé appartient à cette photo, il reste à la même longueur sur la nouvelle droite : la
    /// valeur ne change pas en pivotant. `nouveau_geste` : mémorise l'état pour Ctrl+Z (faux pour la suite d'un même
    /// glisser, qui se défait d'un coup). Faux si la photo n'a pas de droite.
    pub fn incliner_droite(
        &mut self,
        calage: &Calage,
        photo: &str,
        axe: f64,
        nouveau_geste: bool,
    ) -> bool {
        let Some(indice) = self.courante else {
            return false;
        };
        let mesure = &self.mesures[indice];
        let (Some(verticale), Some(visee)) = (mesure.calcul.verticale(photo), mesure.visee(photo))
        else {
            return false;
        };
        let axe = axe.clamp(-AXE_MAX, AXE_MAX);
        // La droite d'avant, telle que le sommet posé l'a lue (la visée porte l'axe le plus récent).
        let avant = Verticale {
            axe: visee.axe,
            ..verticale.clone()
        };
        let apres = Verticale {
            axe,
            ..avant.clone()
        };
        let sommet = mesure
            .saisie
            .sommet
            .as_ref()
            .filter(|s| s.photo == photo)
            .map(|s| hauteur_de(calage, &avant, s.direction));
        if nouveau_geste {
            self.memoriser();
        }
        let saisie = &mut self.mesures[indice].saisie;
        if let Some(visee) = saisie.visees.iter_mut().find(|v| v.fiche.id == photo) {
            visee.axe = axe;
        }
        if let (Some(sommet), Some(longueur)) = (saisie.sommet.as_mut(), sommet) {
            sommet.direction = direction_brute_a(calage, &apres, longueur);
        }
        self.a_recalculer = true;
        true
    }

    /// Garde la mesure en cours et en commence une autre. Faux si la mesure en cours est vide.
    pub fn nouvelle_mesure(&mut self) -> bool {
        if self.courante().is_none_or(Mesure::est_vide) {
            return false;
        }
        self.memoriser();
        self.ajouter_mesure();
        true
    }

    /// Supprime la mesure d'indice `indice`.
    pub fn supprimer(&mut self, indice: usize) {
        if indice >= self.mesures.len() {
            return;
        }
        self.memoriser();
        self.mesures.remove(indice);
        self.courante = match self.courante {
            _ if self.mesures.is_empty() => None,
            Some(c) if c > indice => Some(c - 1),
            Some(c) => Some(c.min(self.mesures.len() - 1)),
            None => None,
        };
    }

    /// Rend la mesure d'indice `indice` courante (ce n'est pas un geste à défaire).
    pub fn choisir(&mut self, indice: usize) {
        if indice < self.mesures.len() {
            self.courante = Some(indice);
        }
    }

    pub fn peut_annuler(&self) -> bool {
        !self.historique.is_empty()
    }

    /// Défait le dernier geste.
    pub fn annuler(&mut self) {
        let Some(avant) = self.historique.pop() else {
            return;
        };
        self.mesures = avant.saisies.into_iter().map(Mesure::nouvelle).collect();
        self.courante = avant.courante;
        self.a_recalculer = true;
    }

    fn memoriser(&mut self) {
        if self.historique.len() == HISTORIQUE_MAX {
            self.historique.remove(0);
        }
        self.historique.push(Instantane {
            saisies: self.mesures.iter().map(|m| m.saisie.clone()).collect(),
            courante: self.courante,
        });
    }

    fn indice_ou_creer_courante(&mut self) -> usize {
        match self.courante {
            Some(indice) => indice,
            None => self.ajouter_mesure(),
        }
    }

    /// Ajoute une mesure vide, nommée « Hauteur n » (n : suite du plus grand numéro), et la rend courante.
    fn ajouter_mesure(&mut self) -> usize {
        let numero = self
            .mesures
            .iter()
            .filter_map(|m| m.saisie.nom.strip_prefix("Hauteur ")?.parse::<usize>().ok())
            .max()
            .unwrap_or(0)
            + 1;
        self.mesures.push(Mesure::nouvelle(Saisie {
            nom: format!("Hauteur {numero}"),
            visees: Vec::new(),
            sommet: None,
        }));
        self.courante = Some(self.mesures.len() - 1);
        self.mesures.len() - 1
    }

    // -- Résultats -----------------------------------------------------------------------------------------------

    /// Refait les résultats de toutes les mesures si un geste ou une lecture l'a demandé.
    pub fn actualiser(&mut self, preparations: &Preparations) {
        if !std::mem::take(&mut self.a_recalculer) {
            return;
        }
        for mesure in &mut self.mesures {
            let sol_lu = mesure.sol_lu.filter(|_| !preparations.sur_un_pont());
            mesure.calcul = calculer(&mesure.saisie, preparations, sol_lu.as_ref());
        }
    }

    // -- Lecture du sol au point ---------------------------------------------------------------------------------

    /// Lance, pour chaque mesure qui en a besoin, la lecture de l'altitude du sol au point trouvé : au plus
    /// [`LECTURES_SOL_MAX`] pour un même jeu de visées, jamais sur un pont, une à la fois.
    pub fn lancer_lectures_sol(
        &mut self,
        contexte: &Context,
        client: &Arc<ClientWeb>,
        sur_un_pont: bool,
    ) {
        if sur_un_pont {
            return;
        }
        for mesure in &mut self.mesures {
            if mesure.lecture.is_some() || mesure.lectures_sol >= LECTURES_SOL_MAX {
                continue;
            }
            let Ok(triangulation) = &mesure.calcul.triangulation else {
                continue;
            };
            if let Some(point) = sol_a_lire(triangulation, mesure.sol_lu.as_ref()) {
                let client = Arc::clone(client);
                mesure.lectures_sol += 1;
                mesure.lecture = Some(Tache::lancer(contexte, move || {
                    lire_sol_au_point(&client, point)
                }));
            }
        }
    }

    /// Prend les lectures du sol arrivées. Le sol lu garde sa position : s'il n'est plus près du point (les visées ont
    /// changé entre-temps), la triangulation l'écarte. Un échec laisse le calcul sans nouveau sol. Vrai si un résultat
    /// est arrivé : les résultats sont alors à refaire.
    pub fn relever_lectures_sol(&mut self) -> bool {
        let mut arrive = false;
        for mesure in &mut self.mesures {
            let Some(resultat) = mesure.lecture.as_mut().and_then(Tache::relever) else {
                continue;
            };
            mesure.lecture = None;
            arrive = true;
            if let Ok(Some(sol)) = resultat {
                mesure.sol_lu = Some(sol);
            }
        }
        self.a_recalculer |= arrive;
        arrive
    }

    // -- Carte ---------------------------------------------------------------------------------------------------

    /// Dessins de la carte : un trait de chaque photo visée de la mesure courante au pied (ou, sans point triangulé,
    /// sur une portée de 40 m), et un point avec la hauteur au pied de chaque mesure.
    pub fn dessins_carte(&self, calage: &Calage) -> Vec<DessinCarte> {
        let mut dessins = Vec::new();
        if let Some(mesure) = self.courante() {
            for visee in &mesure.saisie.visees {
                let vers = match &mesure.calcul.triangulation {
                    Ok(t) => t.position,
                    Err(_) => {
                        let cap = redresse(calage, &visee.fiche.id, visee.direction)
                            .cap
                            .to_radians();
                        vers_geographique(
                            PointLocal {
                                est: PORTEE_TRAIT_CARTE * cap.sin(),
                                nord: PORTEE_TRAIT_CARTE * cap.cos(),
                            },
                            visee.fiche.position,
                        )
                    }
                };
                dessins.push(DessinCarte::Trait {
                    de: visee.fiche.position,
                    vers,
                });
            }
        }
        for mesure in &self.mesures {
            if let (Ok(t), Some(Ok(h))) = (&mesure.calcul.triangulation, &mesure.calcul.hauteur) {
                dessins.push(DessinCarte::Point {
                    position: t.position,
                    texte: format!("{} m", nombre(h.valeur, 2)),
                });
            }
        }
        dessins
    }

    // -- Dessin --------------------------------------------------------------------------------------------------

    /// Traces, vues de `fiche`, des visées de la mesure courante : directions brutes de `fiche` des points de chaque
    /// visée autour du pied estimé (`distances_de_la_trace`). Vide si `fiche` porte déjà une visée de la mesure (une croix suffit).
    pub fn traces_dans(&self, preparations: &Preparations, fiche: &Photo) -> Vec<Vec<Direction>> {
        let Some(mesure) = self.courante().filter(|m| m.visee(&fiche.id).is_none()) else {
            return Vec::new();
        };
        let calage = preparations.calage();
        let viser_depuis = |photo: &Photo, direction: Direction| {
            viser(
                &photo_visee(photo),
                direction.cap,
                direction.elevation,
                calage,
                preparations.precision(photo),
            )
        };
        let altitude = viser_depuis(
            fiche,
            Direction {
                cap: 0.0,
                elevation: 0.0,
            },
        )
        .altitude;
        mesure
            .saisie
            .visees
            .iter()
            .map(|v| {
                let visee = viser_depuis(&v.fiche, v.direction);
                let distances = distances_de_la_trace(v, preparations);
                trace_dans_photo(&visee, fiche.position, altitude, &distances)
                    .into_iter()
                    .map(|(cap, elevation)| {
                        let (cap, elevation) = calage.incliner(&fiche.id, cap, elevation);
                        Direction { cap, elevation }
                    })
                    .collect()
            })
            .collect()
    }

    // -- Vue ---------------------------------------------------------------------------------------------------

    /// Direction brute, vue de la photo `arrivee`, où tourner la vue pour voir l'objet de la mesure courante : le point
    /// triangulé s'il existe, sinon le pied supposé au sol plat d'après la première visée. Le sol plat et la hauteur de
    /// caméra (vérifiée, sinon 1,9 m) ne servent qu'à orienter la vue.
    pub fn regard_vers_objet(
        &self,
        preparations: &Preparations,
        arrivee: &Photo,
    ) -> Option<Direction> {
        let mesure = self.courante()?;
        let objet = match &mesure.calcul.triangulation {
            Ok(triangulation) => triangulation.position,
            Err(_) => objet_au_sol_plat(mesure, preparations)?,
        };
        let local = vers_local(objet, arrivee.position);
        let distance = local.est.hypot(local.nord).max(PORTEE_VUE_MIN);
        let hauteur_camera = hauteur_camera(preparations, arrivee);
        let (cap, elevation) = preparations.calage().incliner(
            &arrivee.id,
            local.est.atan2(local.nord).to_degrees(),
            -hauteur_camera.atan2(distance).to_degrees(),
        );
        Some(Direction { cap, elevation })
    }
}

/// Les mesures et les lectures de la session, avec ce qu'il faut pour les faire avancer à chaque image.
#[derive(Default)]
pub struct SessionHauteur {
    pub mesures: Mesures,
    pub preparations: Preparations,
    /// Photo affichée et depuis quand.
    affichee: Option<(String, Instant)>,
    /// Dernière photo pour laquelle la vue a été orientée (ou ignorée).
    orientee: Option<String>,
}

impl SessionHauteur {
    /// À chaque image : relève les lectures arrivées, refait les résultats si besoin, et, seulement quand la mesure est
    /// active, lance les lectures de la photo affichée (après 0,7 s d'affichage) et des photos qui portent une visée.
    pub fn avancer(
        &mut self,
        contexte: &Context,
        client: &Arc<ClientWeb>,
        affichee: Option<&Photo>,
    ) {
        let change = self.preparations.relever() | self.mesures.relever_lectures_sol();
        if change {
            self.mesures.marquer_a_recalculer();
        }
        self.mesures.actualiser(&self.preparations);
        if !self.mesures.active() {
            return;
        }
        if let Some(fiche) = affichee {
            self.preparer_l_affichee(contexte, client, fiche);
        }
        for mesure in self.mesures.liste() {
            for visee in &mesure.saisie.visees {
                self.preparations.preparer(contexte, client, &visee.fiche);
            }
        }
        self.mesures
            .lancer_lectures_sol(contexte, client, self.preparations.sur_un_pont());
    }

    fn preparer_l_affichee(&mut self, contexte: &Context, client: &Arc<ClientWeb>, fiche: &Photo) {
        let depuis = match &self.affichee {
            Some((id, depuis)) if *id == fiche.id => *depuis,
            _ => {
                let maintenant = Instant::now();
                self.affichee = Some((fiche.id.clone(), maintenant));
                maintenant
            }
        };
        let ecoule = depuis.elapsed();
        if ecoule < ATTENTE_PREPARATION {
            contexte.request_repaint_after(ATTENTE_PREPARATION - ecoule);
            return;
        }
        self.preparations.preparer(contexte, client, fiche);
        if self.preparations.erreur(&fiche.id).is_some() {
            contexte.request_repaint_after(RELANCE_LECTURES);
        }
    }

    /// Direction brute où tourner la vue à l'arrivée sur `fiche`, une seule fois par arrivée et seulement pendant la
    /// mesure : la visée de la photo si elle en porte une, sinon l'objet (point triangulé ou pied supposé).
    pub fn regard_a_l_arrivee(&mut self, fiche: &Photo) -> Option<Direction> {
        if self.orientee.as_deref() == Some(&fiche.id) {
            return None;
        }
        self.orientee = Some(fiche.id.clone());
        if !self.mesures.active() {
            return None;
        }
        match self.mesures.courante()?.visee(&fiche.id) {
            Some(visee) => Some(visee.direction),
            None => self.mesures.regard_vers_objet(&self.preparations, fiche),
        }
    }
}

fn hauteur_camera(preparations: &Preparations, photo: &Photo) -> f64 {
    preparations
        .precision(photo)
        .and_then(|r| r.hauteur_camera)
        .unwrap_or(HAUTEUR_CAMERA_DEFAUT)
}

/// Distance (m) du pied visé, supposé sur un sol plat ; `None` si la visée est au-dessus de l'horizon.
fn distance_au_sol_plat(visee: &VisePhoto, preparations: &Preparations) -> Option<f64> {
    let vraie = redresse(preparations.calage(), &visee.fiche.id, visee.direction);
    let sous_l_horizon = (-vraie.elevation).to_radians();
    (sous_l_horizon > 0.0)
        .then(|| hauteur_camera(preparations, &visee.fiche) / sous_l_horizon.tan())
}

/// Distances (m) à la caméra des points de la trace d'une visée : la zone où le pied peut se trouver.
fn distances_de_la_trace(visee: &VisePhoto, preparations: &Preparations) -> Vec<f64> {
    let (debut, fin) = distance_au_sol_plat(visee, preparations)
        .map_or((TRACE_DISTANCE_MIN, TRACE_DISTANCE_MAX), |d| {
            (d / TRACE_MARGE, d * TRACE_MARGE)
        });
    let rapport = (fin / debut).ln() / (TRACE_POINTS - 1) as f64;
    (0..TRACE_POINTS)
        .map(|i| debut * (rapport * i as f64).exp())
        .collect()
}

/// Pied supposé sur un sol plat, d'après la première visée de la mesure.
fn objet_au_sol_plat(mesure: &Mesure, preparations: &Preparations) -> Option<LonLat> {
    let visee = mesure.saisie.visees.first()?;
    let vraie = redresse(preparations.calage(), &visee.fiche.id, visee.direction);
    let distance = distance_au_sol_plat(visee, preparations)
        .unwrap_or(PORTEE_VUE_MAX)
        .clamp(PORTEE_VUE_MIN, PORTEE_VUE_MAX);
    let cap = vraie.cap.to_radians();
    Some(vers_geographique(
        PointLocal {
            est: distance * cap.sin(),
            nord: distance * cap.cos(),
        },
        visee.fiche.position,
    ))
}

/// Triangulation du pied (depuis les visées d'origine), droites des pieds de mesure et hauteur d'une saisie.
fn calculer(saisie: &Saisie, preparations: &Preparations, sol_lu: Option<&SolAuPoint>) -> Calcul {
    let calage = preparations.calage();
    let visees: Vec<_> = saisie
        .visees
        .iter()
        .map(|v| {
            viser(
                &photo_visee(&v.fiche),
                v.direction.cap,
                v.direction.elevation,
                calage,
                preparations.precision(&v.fiche),
            )
        })
        .collect();
    let triangulation = trianguler_avec_sol_lu(&visees, true, sol_lu);
    let Ok(t) = &triangulation else {
        return Calcul {
            triangulation,
            verticales: Vec::new(),
            hauteur: None,
        };
    };
    let verticales: Vec<Verticale> = saisie
        .visees
        .iter()
        .map(|v| {
            let pied = redresse(calage, &v.fiche.id, v.pied_de_mesure());
            Verticale {
                photo: v.fiche.id.clone(),
                pied,
                distance: distance_du_pied(v.fiche.position, pied.cap, t.position),
                axe: v.axe,
            }
        })
        .collect();
    let hauteur = saisie.sommet.as_ref().and_then(|sommet| {
        let visee = saisie.visees.iter().find(|v| v.fiche.id == sommet.photo)?;
        let verticale = verticales.iter().find(|v| v.photo == sommet.photo)?;
        let sigma = calage
            .inclinaison(&sommet.photo)
            .map_or(NON_CALEE, |i| i.sigma);
        Some(mesurer(
            visee.fiche.position,
            verticale.pied,
            redresse(calage, &sommet.photo, sommet.direction),
            t.position,
            t.incertitude,
            sigma,
            verticale.axe,
        ))
    });
    Calcul {
        triangulation,
        verticales,
        hauteur,
    }
}

#[cfg(test)]
mod tests {
    use coeur::inclinaison::verticale_depuis_composantes;
    use coeur::precision::{Resultat, Terrain};
    use coeur::sol_vehicule::SourceSol;
    use coeur::triangulation::Methode;
    use coeur::verticales::Verticales;

    use super::*;
    use crate::photo::essais::fiche_a_360;

    const ORIGINE: LonLat = LonLat {
        lon: 5.0415,
        lat: 47.322,
    };
    const CAMERA: f64 = 2.0;
    /// Objet de 4 m dont le pied est à (est, nord) = (6, 25) de l'origine.
    const PIED: (f64, f64) = (6.0, 25.0);
    const HAUTEUR: f64 = 4.0;
    /// Écart de 1 mm toléré : les photos n'ont pas le même repère local.
    const TOLERANCE: f64 = 1e-3;

    fn lieu(est: f64, nord: f64) -> LonLat {
        vers_geographique(PointLocal { est, nord }, ORIGINE)
    }

    /// Photo à 360° à (est, nord), de cap 0 : une direction brute y vaut une direction vraie.
    fn photo(id: &str, est: f64, nord: f64) -> Photo {
        Photo {
            id: id.to_owned(),
            position: lieu(est, nord),
            ..fiche_a_360(Some(0.0))
        }
    }

    /// Direction brute, depuis `depuis`, du point de l'objet (pied en `pied`) à `altitude` m (caméra à 2 m).
    fn viser_point(depuis: &Photo, pied: (f64, f64), altitude: f64) -> Direction {
        let local = vers_local(lieu(pied.0, pied.1), depuis.position);
        Direction {
            cap: local.est.atan2(local.nord).to_degrees().rem_euclid(360.0),
            elevation: (altitude - CAMERA)
                .atan2(local.est.hypot(local.nord))
                .to_degrees(),
        }
    }

    fn viser_objet(depuis: &Photo, altitude: f64) -> Direction {
        viser_point(depuis, PIED, altitude)
    }

    fn photos() -> [Photo; 3] {
        [
            photo("a", 0.0, 0.0),
            photo("b", 14.0, 6.0),
            photo("c", -10.0, 12.0),
        ]
    }

    /// Deux photos visées, sommet posé depuis la première : la hauteur de l'objet.
    fn mesures_avec_sommet() -> (Mesures, Preparations, [Photo; 3]) {
        let [a, b, c] = photos();
        let preparations = Preparations::default();
        let mut mesures = Mesures::default();
        mesures.poser_visee(&a, viser_objet(&a, 0.0));
        mesures.poser_visee(&b, viser_objet(&b, 0.0));
        mesures.actualiser(&preparations);
        mesures.poser_sommet(preparations.calage(), "a", HAUTEUR);
        mesures.actualiser(&preparations);
        (mesures, preparations, [a, b, c])
    }

    fn valeur(mesures: &Mesures) -> f64 {
        mesures
            .courante()
            .and_then(|m| m.calcul.hauteur.clone())
            .expect("hauteur calculée")
            .expect("hauteur acceptée")
            .valeur
    }

    fn point_et_distances(mesures: &Mesures) -> (LonLat, Vec<f64>, Vec<f64>) {
        let calcul = &mesures.courante().unwrap().calcul;
        let t = calcul.triangulation.as_ref().expect("triangulé");
        let distances = calcul.verticales.iter().map(|v| v.distance).collect();
        (t.position, t.distances.clone(), distances)
    }

    #[test]
    fn deux_visees_et_un_sommet_donnent_la_hauteur_a_un_millimetre() {
        let (mesures, _, _) = mesures_avec_sommet();
        assert!(
            (valeur(&mesures) - HAUTEUR).abs() < TOLERANCE,
            "{}",
            valeur(&mesures)
        );
    }

    #[test]
    fn trois_photos_donnent_la_meme_hauteur() {
        let (mut mesures, preparations, [_, _, c]) = mesures_avec_sommet();
        mesures.poser_visee(&c, viser_objet(&c, 0.0));
        mesures.actualiser(&preparations);
        assert_eq!(mesures.courante().unwrap().saisie.visees.len(), 3);
        assert!(
            (valeur(&mesures) - HAUTEUR).abs() < TOLERANCE,
            "{}",
            valeur(&mesures)
        );
    }

    #[test]
    fn le_sommet_pose_depuis_une_autre_photo_donne_la_meme_hauteur() {
        let (mut mesures, preparations, _) = mesures_avec_sommet();
        mesures.poser_sommet(preparations.calage(), "b", HAUTEUR);
        mesures.actualiser(&preparations);
        let courante = mesures.courante().unwrap();
        assert_eq!(courante.saisie.sommet.as_ref().unwrap().photo, "b");
        assert!(
            (valeur(&mesures) - HAUTEUR).abs() < 0.01,
            "{}",
            valeur(&mesures)
        );
    }

    #[test]
    fn le_sommet_est_borne() {
        let (mut mesures, preparations, _) = mesures_avec_sommet();
        let calage = preparations.calage();
        mesures.poser_sommet(calage, "a", 50.0);
        mesures.actualiser(&preparations);
        let (haut, pose) = mesures.courante().unwrap().hauteur_du_sommet(calage);
        assert!(pose && (haut - SOMMET_MAX).abs() < 1e-6, "{haut}");
        mesures.poser_sommet(calage, "a", -3.0);
        mesures.actualiser(&preparations);
        let (bas, _) = mesures.courante().unwrap().hauteur_du_sommet(calage);
        assert!((bas - SOMMET_MIN).abs() < 1e-6, "{bas}");
    }

    #[test]
    fn regler_le_pied_ne_change_ni_la_visee_ni_le_point_ni_la_distance() {
        let (mut mesures, preparations, _) = mesures_avec_sommet();
        let avant = point_et_distances(&mesures);
        let saisie = mesures.courante().unwrap().saisie.clone();
        mesures.regler_pied(preparations.calage(), "a", 0.5);
        mesures.actualiser(&preparations);
        let apres = mesures.courante().unwrap();
        // Visées et sommet intacts ; seul le pied de mesure de « a » est posé.
        assert_eq!(apres.saisie.sommet, saisie.sommet);
        for (v, v0) in apres.saisie.visees.iter().zip(&saisie.visees) {
            assert_eq!(v.direction, v0.direction);
        }
        assert!(apres.visee("a").unwrap().pied.is_some());
        assert!(apres.visee("b").unwrap().pied.is_none());
        // Point triangulé et distances de triangulation identiques ; la distance de « a » ne varie que de la
        // dérive du cap du pied (aucune ici : même verticale).
        let apres = point_et_distances(&mesures);
        assert_eq!(apres.0, avant.0);
        assert_eq!(apres.1, avant.1);
        assert!((apres.2[0] - avant.2[0]).abs() < 1e-6);
        assert!((apres.2[1] - avant.2[1]).abs() < 1e-9);
    }

    /// Objet de 4 m à 12 m de la photo de visée, pied remonté de 10 cm : 3,90 m.
    #[test]
    fn un_pied_remonte_de_10_cm_donne_3_90_m_pour_un_objet_de_4_m_a_12_m() {
        let a = photo("a", 0.0, 0.0);
        let b = photo("b", 8.0, 0.0);
        let pied = (0.0, 12.0);
        let preparations = Preparations::default();
        let calage = preparations.calage();
        let mut mesures = Mesures::default();
        mesures.poser_visee(&a, viser_point(&a, pied, 0.0));
        mesures.poser_visee(&b, viser_point(&b, pied, 0.0));
        mesures.actualiser(&preparations);
        mesures.poser_sommet(calage, "a", 4.0);
        mesures.actualiser(&preparations);
        assert!(
            (valeur(&mesures) - 4.0).abs() < TOLERANCE,
            "{}",
            valeur(&mesures)
        );
        mesures.regler_pied(calage, "a", 0.1);
        mesures.actualiser(&preparations);
        assert!(
            (valeur(&mesures) - 3.9).abs() < TOLERANCE,
            "{}",
            valeur(&mesures)
        );
    }

    /// Photos aux positions précises et visées presque alignées (croisement de 10°), donc triangulation en 3D.
    #[test]
    fn regler_le_pied_ne_change_pas_la_triangulation_en_3d() {
        let a = Photo {
            sequence: Some("seq".to_owned()),
            altitude_ellipsoidale: Some(250.0),
            precision_declaree: Some(0.05),
            ..photo("a", 0.0, 0.0)
        };
        let b = Photo {
            position: lieu(4.0, 10.0),
            id: "b".to_owned(),
            ..a.clone()
        };
        let pied = (3.0, 30.0);
        let mut preparations = Preparations::default();
        preparations.donner_position(
            "seq",
            Resultat {
                precision: Some(0.05),
                terrain: Terrain::Connu(SourceSol::LidarHd),
                motif: "essai".to_owned(),
                nombre_photos: 10,
                dispersion: Some(0.02),
                hauteur_camera: Some(CAMERA),
                provisoire: false,
            },
        );
        let calage = preparations.calage();
        let mut mesures = Mesures::default();
        mesures.poser_visee(&a, viser_point(&a, pied, 0.0));
        mesures.poser_visee(&b, viser_point(&b, pied, 0.0));
        mesures.actualiser(&preparations);
        let t = mesures
            .courante()
            .unwrap()
            .calcul
            .triangulation
            .as_ref()
            .expect("triangulé");
        assert_eq!(t.methode, Methode::Espace, "angle {}", t.angle);
        mesures.poser_sommet(calage, "a", 4.0);
        mesures.actualiser(&preparations);
        let avant = point_et_distances(&mesures);
        mesures.regler_pied(calage, "a", 0.3);
        mesures.regler_pied(calage, "b", -0.2);
        mesures.actualiser(&preparations);
        let apres = point_et_distances(&mesures);
        assert_eq!(apres.0, avant.0);
        assert_eq!(apres.1, avant.1);
    }

    #[test]
    fn le_sommet_reste_dans_l_image_quand_le_pied_bouge() {
        let (mut mesures, preparations, _) = mesures_avec_sommet();
        let avant = mesures.courante().unwrap().saisie.sommet.clone();
        mesures.regler_pied(preparations.calage(), "a", 0.5);
        mesures.actualiser(&preparations);
        assert_eq!(mesures.courante().unwrap().saisie.sommet, avant);
        let h = valeur(&mesures);
        assert!((h - (HAUTEUR - 0.5)).abs() < 0.02, "{h}");
    }

    #[test]
    fn le_pied_reste_au_moins_5_cm_sous_le_sommet() {
        let (mut mesures, preparations, _) = mesures_avec_sommet();
        let calage = preparations.calage();
        mesures.poser_sommet(calage, "a", 1.0);
        mesures.actualiser(&preparations);
        mesures.regler_pied(calage, "a", 1.8);
        mesures.actualiser(&preparations);
        // Le pied monte à 0,95 m : le sommet (à 1 m) reste 5 cm au-dessus de lui.
        let (sommet, _) = mesures.courante().unwrap().hauteur_du_sommet(calage);
        assert!((sommet - ECART_PIED_SOMMET).abs() < 1e-3, "{sommet}");
        // Vers le bas, la borne est −2 m de la verticale actuelle : le pied passe de 0,95 à −1,05 m.
        mesures.regler_pied(calage, "a", -9.0);
        mesures.actualiser(&preparations);
        let (sommet, _) = mesures.courante().unwrap().hauteur_du_sommet(calage);
        assert!((sommet - 2.05).abs() < 0.01, "{sommet}");
    }

    #[test]
    fn une_visee_par_photo_et_remplacement_avant_le_sommet() {
        let [a, b, _] = photos();
        let mut mesures = Mesures::default();
        assert!(mesures.poser_visee(&a, viser_objet(&a, 0.0)));
        let autre = Direction {
            cap: 10.0,
            elevation: -5.0,
        };
        assert!(mesures.poser_visee(&a, autre));
        let courante = mesures.courante().unwrap();
        assert_eq!(courante.saisie.visees.len(), 1);
        assert_eq!(courante.visee("a").unwrap().direction, autre);
        assert!(mesures.poser_visee(&b, viser_objet(&b, 0.0)));
        assert_eq!(mesures.courante().unwrap().saisie.visees.len(), 2);
    }

    #[test]
    fn remplacer_la_visee_efface_le_pied_de_mesure() {
        let [a, b, _] = photos();
        let preparations = Preparations::default();
        let mut mesures = Mesures::default();
        mesures.poser_visee(&a, viser_objet(&a, 0.0));
        mesures.poser_visee(&b, viser_objet(&b, 0.0));
        mesures.actualiser(&preparations);
        mesures.regler_pied(preparations.calage(), "a", 0.4);
        assert!(
            mesures
                .courante()
                .unwrap()
                .visee("a")
                .unwrap()
                .pied
                .is_some()
        );
        mesures.poser_visee(&a, viser_objet(&a, 0.1));
        assert!(
            mesures
                .courante()
                .unwrap()
                .visee("a")
                .unwrap()
                .pied
                .is_none()
        );
    }

    #[test]
    fn un_clic_sur_une_photo_visee_est_sans_effet_apres_le_sommet() {
        let (mut mesures, _, [a, _, _]) = mesures_avec_sommet();
        let avant = mesures.courante().unwrap().saisie.clone();
        let historique = mesures.historique.len();
        let ailleurs = Direction {
            cap: 1.0,
            elevation: -1.0,
        };
        assert!(!mesures.poser_visee(&a, ailleurs));
        assert_eq!(mesures.courante().unwrap().saisie, avant);
        assert_eq!(
            mesures.historique.len(),
            historique,
            "pas de geste à défaire"
        );
    }

    #[test]
    fn une_nouvelle_visee_sur_une_autre_photo_s_ajoute_apres_le_sommet() {
        let (mut mesures, preparations, [_, _, c]) = mesures_avec_sommet();
        assert!(mesures.poser_visee(&c, viser_objet(&c, 0.0)));
        mesures.actualiser(&preparations);
        assert_eq!(mesures.courante().unwrap().saisie.visees.len(), 3);
        assert!(mesures.courante().unwrap().saisie.sommet.is_some());
    }

    #[test]
    fn annuler_defait_chaque_type_de_geste() {
        let [a, b, _] = photos();
        let preparations = Preparations::default();
        let calage = preparations.calage();
        let mut mesures = Mesures::default();
        assert!(!mesures.peut_annuler());
        // Visée posée, puis remplacée.
        let pose = viser_objet(&a, 0.0);
        mesures.poser_visee(&a, pose);
        mesures.poser_visee(
            &a,
            Direction {
                cap: 3.0,
                elevation: -3.0,
            },
        );
        mesures.annuler();
        assert_eq!(
            mesures.courante().unwrap().visee("a").unwrap().direction,
            pose
        );
        mesures.annuler();
        assert!(mesures.liste().is_empty());
        // Sommet et pied.
        mesures.poser_visee(&a, pose);
        mesures.poser_visee(&b, viser_objet(&b, 0.0));
        mesures.actualiser(&preparations);
        let deux_visees = mesures.courante().unwrap().saisie.clone();
        mesures.poser_sommet(calage, "a", 3.0);
        mesures.annuler();
        assert_eq!(mesures.courante().unwrap().saisie, deux_visees);
        mesures.actualiser(&preparations);
        mesures.regler_pied(calage, "a", 0.4);
        assert_ne!(mesures.courante().unwrap().saisie, deux_visees);
        mesures.annuler();
        assert_eq!(mesures.courante().unwrap().saisie, deux_visees);
        // Nouvelle mesure, puis suppression.
        assert!(mesures.nouvelle_mesure());
        assert_eq!(mesures.liste().len(), 2);
        mesures.annuler();
        assert_eq!(mesures.liste().len(), 1);
        mesures.supprimer(0);
        assert!(mesures.liste().is_empty());
        mesures.annuler();
        assert_eq!(mesures.courante().unwrap().saisie, deux_visees);
    }

    #[test]
    fn les_mesures_se_nomment_hauteur_n_et_la_nouvelle_est_refusee_si_la_courante_est_vide() {
        let [a, _, _] = photos();
        let mut mesures = Mesures::default();
        assert!(!mesures.nouvelle_mesure());
        mesures.poser_visee(&a, viser_objet(&a, 0.0));
        assert_eq!(mesures.courante().unwrap().saisie.nom, "Hauteur 1");
        assert!(mesures.nouvelle_mesure());
        assert_eq!(mesures.courante().unwrap().saisie.nom, "Hauteur 2");
        assert!(!mesures.nouvelle_mesure(), "la nouvelle est encore vide");
        mesures.poser_visee(&a, viser_objet(&a, 0.0));
        assert!(mesures.nouvelle_mesure());
        assert_eq!(mesures.courante().unwrap().saisie.nom, "Hauteur 3");
    }

    #[test]
    fn supprimer_ajuste_la_mesure_courante() {
        let [a, _, _] = photos();
        let mut mesures = Mesures::default();
        for _ in 0..3 {
            mesures.poser_visee(&a, viser_objet(&a, 0.0));
            mesures.nouvelle_mesure();
        }
        // « Hauteur 4 » est vide et courante (indice 3).
        mesures.supprimer(0);
        assert_eq!(mesures.indice_courante(), Some(2));
        mesures.supprimer(2);
        assert_eq!(mesures.indice_courante(), Some(1));
        mesures.choisir(0);
        assert_eq!(mesures.courante().unwrap().saisie.nom, "Hauteur 2");
    }

    #[test]
    fn le_resultat_se_recalcule_quand_une_inclinaison_arrive() {
        let (mut mesures, mut preparations, _) = mesures_avec_sommet();
        let sans_calage = valeur(&mesures);
        let verticales = Verticales {
            verticale_vraie: verticale_depuis_composantes(3.0, 0.0, 0.0),
            inclinaison: 3.0,
            vers_cap: 0.0,
            dispersion: 0.1,
            nombre_segments: 80,
            sigma: 0.2,
            aretes: 12,
            plus_grand_vide: 90.0,
            sigma_tangage: 0.1,
            sigma_roulis: 0.1,
            raison_fragile: None,
        };
        preparations.donner_verticales("a", 0.0, verticales);
        mesures.marquer_a_recalculer();
        mesures.actualiser(&preparations);
        let avec_calage = valeur(&mesures);
        assert!(
            (avec_calage - sans_calage).abs() > 0.01,
            "{sans_calage} {avec_calage}"
        );
        // Le sommet est resté tel que pointé dans l'image.
        assert!(mesures.courante().unwrap().saisie.sommet.is_some());
    }

    #[test]
    fn une_seule_visee_ne_donne_pas_de_hauteur() {
        let [a, _, _] = photos();
        let preparations = Preparations::default();
        let mut mesures = Mesures::default();
        mesures.poser_visee(&a, viser_objet(&a, 0.0));
        mesures.actualiser(&preparations);
        let mesure = mesures.courante().unwrap();
        assert!(mesure.calcul.verticales.is_empty());
        assert_eq!(mesure.resume(), "1 visée : passez à une autre photo");
        assert!(!mesures.poser_sommet(preparations.calage(), "a", 2.0));
    }

    #[test]
    fn la_trace_d_une_visee_passe_par_l_objet_vu_d_une_autre_photo() {
        let [a, _, c] = photos();
        let preparations = Preparations::default();
        let mut mesures = Mesures::default();
        mesures.poser_visee(&a, viser_objet(&a, 0.0));
        let traces = mesures.traces_dans(&preparations, &c);
        assert_eq!(traces.len(), 1);
        let objet = viser_objet(&c, 0.0);
        // La trace (40 points) enjambe le cap de l'objet : deux points consécutifs l'encadrent.
        let encadre = traces[0]
            .windows(2)
            .any(|p| (p[0].cap - objet.cap) * (p[1].cap - objet.cap) <= 0.0);
        assert!(encadre, "{objet:?} {:?}", traces[0]);
        // Une photo qui porte déjà une visée n'a pas de trace.
        assert!(mesures.traces_dans(&preparations, &a).is_empty());
    }

    #[test]
    fn la_trace_se_limite_a_la_zone_du_pied() {
        let [a, _, _] = photos();
        let preparations = Preparations::default();
        let bornes = |altitude| {
            let visee = VisePhoto {
                direction: viser_objet(&a, altitude),
                fiche: a.clone(),
                pied: None,
                axe: 0.0,
            };
            let distances = distances_de_la_trace(&visee, &preparations);
            (distances[0], distances[TRACE_POINTS - 1])
        };
        let pied = PIED.0.hypot(PIED.1);
        let (debut, fin) = bornes(0.0);
        assert!(debut > 0.8 * pied && debut < pied, "{debut}");
        assert!(fin > pied && fin < 1.15 * pied, "{fin}");
        // Visée au-dessus de l'horizon : le pied ne s'estime pas, la trace reste entière.
        let (debut, fin) = bornes(CAMERA + 1.0);
        assert!((debut - TRACE_DISTANCE_MIN).abs() < 1e-9);
        assert!((fin - TRACE_DISTANCE_MAX).abs() < 1e-9);
    }

    #[test]
    fn un_cran_de_molette_vaut_un_pixel_de_la_photo_hd() {
        let (mesures, preparations, _) = mesures_avec_sommet();
        let calage = preparations.calage();
        let verticale = mesures.courante().unwrap().calcul.verticale("a").unwrap();
        let metres = metres_par_pixel_hd(calage, verticale, 5760.0);
        // Au pied, d(élévation)/dh = cos²(e) / d.
        let e = verticale.pied.elevation.to_radians();
        let attendu = std::f64::consts::TAU / 5760.0 * verticale.distance / e.cos().powi(2);
        assert!((metres / attendu - 1.0).abs() < 0.01, "{metres} {attendu}");
    }

    #[test]
    fn le_resume_donne_la_hauteur_et_son_incertitude() {
        let (mesures, _, _) = mesures_avec_sommet();
        let texte = mesures.courante().unwrap().resume();
        assert!(texte.starts_with("4,00 m"), "{texte}");
    }

    #[test]
    fn la_vue_se_tourne_vers_le_point_triangule_puis_vers_le_pied_suppose() {
        let (mut mesures, preparations, _) = mesures_avec_sommet();
        let arrivee = photo("d", 3.0, 4.0);
        let vers = mesures
            .regard_vers_objet(&preparations, &arrivee)
            .expect("point triangulé");
        let attendu = viser_objet(&arrivee, 0.0);
        assert!((vers.cap - attendu.cap).abs() < 0.1, "{vers:?} {attendu:?}");
        assert!(vers.elevation < 0.0);
        // Une seule visée : le pied est supposé au sol plat, sur la visée.
        mesures.supprimer(0);
        let [a, _, _] = photos();
        mesures.poser_visee(&a, viser_objet(&a, 0.0));
        mesures.actualiser(&preparations);
        let vers = mesures
            .regard_vers_objet(&preparations, &arrivee)
            .expect("pied supposé");
        assert!((vers.cap - attendu.cap).abs() < 3.0, "{vers:?} {attendu:?}");
        // Sans visée, rien à regarder.
        mesures.supprimer(0);
        assert!(mesures.regard_vers_objet(&preparations, &arrivee).is_none());
    }

    // -- Droite inclinée -------------------------------------------------------------------------------------------

    fn axe_de(mesures: &Mesures, photo: &str) -> f64 {
        mesures.courante().unwrap().visee(photo).unwrap().axe
    }

    /// Direction brute, depuis `depuis`, du sommet d'un objet de `longueur` m penché de `axe`° vers la droite vue de
    /// `depuis` (pied en `PIED`), par géométrie directe : indépendante des fonctions de la droite.
    fn viser_objet_penche(depuis: &Photo, longueur: f64, axe: f64) -> Direction {
        let pied = vers_local(lieu(PIED.0, PIED.1), depuis.position);
        let norme = pied.est.hypot(pied.nord);
        let (droite_est, droite_nord) = (pied.nord / norme, -pied.est / norme);
        let lateral = longueur * axe.to_radians().sin();
        let (est, nord) = (
            pied.est + lateral * droite_est,
            pied.nord + lateral * droite_nord,
        );
        Direction {
            cap: est.atan2(nord).to_degrees().rem_euclid(360.0),
            elevation: (longueur * axe.to_radians().cos() - CAMERA)
                .atan2(est.hypot(nord))
                .to_degrees(),
        }
    }

    /// Deux photos visées, droite de « a » inclinée de `axe`°, sommet de « a » posé sur un objet de 4 m penché de même.
    fn mesures_avec_objet_penche(axe: f64) -> (Mesures, Preparations) {
        let [a, b, _] = photos();
        let preparations = Preparations::default();
        let mut mesures = Mesures::default();
        mesures.poser_visee(&a, viser_objet(&a, 0.0));
        mesures.poser_visee(&b, viser_objet(&b, 0.0));
        mesures.actualiser(&preparations);
        mesures.incliner_droite(preparations.calage(), "a", axe, true);
        mesures.mesures[0].saisie.sommet = Some(Sommet {
            photo: "a".to_owned(),
            direction: viser_objet_penche(&a, HAUTEUR, axe),
        });
        mesures.marquer_a_recalculer();
        mesures.actualiser(&preparations);
        (mesures, preparations)
    }

    #[test]
    fn un_objet_penche_se_mesure_le_long_de_la_droite_inclinee() {
        for axe in [-10.0, 10.0] {
            let (mesures, preparations) = mesures_avec_objet_penche(axe);
            assert!(
                (valeur(&mesures) - HAUTEUR).abs() < 0.01,
                "axe {axe} : {}",
                valeur(&mesures)
            );
            let (longueur, pose) = mesures
                .courante()
                .unwrap()
                .hauteur_du_sommet(preparations.calage());
            assert!(pose && (longueur - HAUTEUR).abs() < 0.01, "{longueur}");
        }
    }

    #[test]
    fn pivoter_garde_la_longueur() {
        let (mut mesures, preparations, _) = mesures_avec_sommet();
        let calage = preparations.calage();
        for axe in [20.0, -30.0, 0.0] {
            assert!(mesures.incliner_droite(calage, "a", axe, true));
            mesures.actualiser(&preparations);
            assert!((valeur(&mesures) - HAUTEUR).abs() < 0.01, "axe {axe}");
            let (longueur, _) = mesures.courante().unwrap().hauteur_du_sommet(calage);
            assert!((longueur - HAUTEUR).abs() < 1e-6, "axe {axe} : {longueur}");
            assert_eq!(axe_de(&mesures, "a"), axe);
        }
    }

    #[test]
    fn l_inclinaison_est_bornee_a_45_degres() {
        let (mut mesures, preparations, _) = mesures_avec_sommet();
        mesures.incliner_droite(preparations.calage(), "a", 80.0, true);
        assert_eq!(axe_de(&mesures, "a"), AXE_MAX);
        mesures.incliner_droite(preparations.calage(), "a", -80.0, true);
        assert_eq!(axe_de(&mesures, "a"), -AXE_MAX);
    }

    #[test]
    fn un_seul_annuler_defait_tout_un_glisser() {
        let (mut mesures, preparations, _) = mesures_avec_sommet();
        let calage = preparations.calage();
        let avant = mesures.courante().unwrap().saisie.clone();
        let historique = mesures.historique.len();
        for (axe, nouveau) in [(4.0, true), (9.0, false), (15.0, false), (21.0, false)] {
            mesures.incliner_droite(calage, "a", axe, nouveau);
            mesures.actualiser(&preparations);
        }
        assert_eq!(mesures.historique.len(), historique + 1);
        mesures.annuler();
        mesures.actualiser(&preparations);
        assert_eq!(mesures.courante().unwrap().saisie, avant);
        assert_eq!(axe_de(&mesures, "a"), 0.0);
    }

    #[test]
    fn pivoter_ne_change_ni_le_point_ni_les_distances_ni_les_autres_photos() {
        let (mut mesures, preparations, _) = mesures_avec_sommet();
        let avant = point_et_distances(&mesures);
        let visee_b = mesures.courante().unwrap().visee("b").unwrap().clone();
        mesures.incliner_droite(preparations.calage(), "a", 25.0, true);
        mesures.actualiser(&preparations);
        assert_eq!(point_et_distances(&mesures), avant);
        assert_eq!(mesures.courante().unwrap().visee("b").unwrap(), &visee_b);
        assert_eq!(
            mesures
                .courante()
                .unwrap()
                .calcul
                .verticale("b")
                .unwrap()
                .axe,
            0.0
        );
    }

    #[test]
    fn pivoter_ne_touche_pas_une_autre_mesure_de_la_meme_photo() {
        let (mut mesures, preparations, [a, b, _]) = mesures_avec_sommet();
        let premiere = mesures.courante().unwrap().saisie.clone();
        assert!(mesures.nouvelle_mesure());
        let autre_pied = (-3.0, 20.0);
        mesures.poser_visee(&a, viser_point(&a, autre_pied, 0.0));
        mesures.poser_visee(&b, viser_point(&b, autre_pied, 0.0));
        mesures.actualiser(&preparations);
        assert!(mesures.incliner_droite(preparations.calage(), "a", 12.0, true));
        assert_eq!(mesures.liste()[0].saisie, premiere);
        assert_eq!(mesures.liste()[1].visee("a").unwrap().axe, 12.0);
    }

    #[test]
    fn sans_droite_sur_la_photo_il_n_y_a_rien_a_incliner() {
        let (mut mesures, preparations, _) = mesures_avec_sommet();
        let avant = mesures.courante().unwrap().saisie.clone();
        let historique = mesures.historique.len();
        assert!(!mesures.incliner_droite(preparations.calage(), "c", 10.0, true));
        assert_eq!(mesures.courante().unwrap().saisie, avant);
        assert_eq!(mesures.historique.len(), historique);
        assert!(!Mesures::default().incliner_droite(preparations.calage(), "a", 10.0, true));
    }

    /// Un pied remonté de 50 cm sur la droite inclinée raccourcit la longueur de 50 cm, et non la hauteur.
    #[test]
    fn regler_le_pied_apres_avoir_incline_raccourcit_la_longueur_le_long_de_la_droite() {
        let (mut mesures, preparations) = mesures_avec_objet_penche(15.0);
        mesures.regler_pied(preparations.calage(), "a", 0.5);
        mesures.actualiser(&preparations);
        let h = valeur(&mesures);
        assert!((h - (HAUTEUR - 0.5)).abs() < 0.02, "{h}");
    }

    #[test]
    fn une_visee_remplacee_remet_la_droite_a_la_verticale() {
        let [a, b, _] = photos();
        let preparations = Preparations::default();
        let mut mesures = Mesures::default();
        mesures.poser_visee(&a, viser_objet(&a, 0.0));
        mesures.poser_visee(&b, viser_objet(&b, 0.0));
        mesures.actualiser(&preparations);
        mesures.incliner_droite(preparations.calage(), "a", 20.0, true);
        mesures.incliner_droite(preparations.calage(), "b", -8.0, true);
        mesures.poser_visee(&a, viser_objet(&a, 0.1));
        assert_eq!(axe_de(&mesures, "a"), 0.0);
        assert_eq!(axe_de(&mesures, "b"), -8.0);
    }

    #[test]
    fn l_axe_qui_compte_est_celui_de_la_photo_du_sommet_sinon_de_la_photo_affichee() {
        let [a, b, _] = photos();
        let preparations = Preparations::default();
        let mut mesures = Mesures::default();
        mesures.poser_visee(&a, viser_objet(&a, 0.0));
        mesures.poser_visee(&b, viser_objet(&b, 0.0));
        mesures.actualiser(&preparations);
        let calage = preparations.calage();
        mesures.incliner_droite(calage, "a", 7.0, true);
        mesures.incliner_droite(calage, "b", -3.0, true);
        // Sans sommet : celui de la photo affichée.
        let mesure = mesures.courante().unwrap();
        assert_eq!(mesure.axe_qui_compte("a"), 7.0);
        assert_eq!(mesure.axe_qui_compte("b"), -3.0);
        // Sommet posé depuis « a » : celui de « a », quelle que soit la photo affichée.
        mesures.poser_sommet(calage, "a", HAUTEUR);
        assert_eq!(mesures.courante().unwrap().axe_qui_compte("b"), 7.0);
    }
}
