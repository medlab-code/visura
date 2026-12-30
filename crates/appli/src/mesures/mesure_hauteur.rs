// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Mesure de hauteur : état saisi (visées du pied, pieds de mesure, sommets), gestes, annulation et résultats recalculés.
//!
//! Ce qui est saisi est petit et copiable ([`Saisie`]) : les visées du pied, leurs pieds de mesure facultatifs et les
//! sommets, en directions BRUTES de leur photo (cap absolu et élévation, avant redressement par l'inclinaison). Tout le
//! reste en découle : la triangulation du pied, la hauteur, la verticale vraie du pied sur chaque photo visée
//! ([`Calcul`]). Une inclinaison qui arrive change donc la hauteur sans toucher à ce que l'utilisateur a pointé.
//!
//! Le pied de mesure (curseur du pied) est distinct de la visée : il ne change ni la triangulation ni la distance, il
//! règle seulement d'où part la hauteur sur cette photo (haut d'un muret, bas d'un panneau). À défaut, c'est la visée.
//!
//! Aucune interface ici, sauf le lancement des tâches de lecture du sol au point.

use std::sync::Arc;
use std::time::{Duration, Instant};

use coeur::au_sol::HAUTEUR_CAMERA_SUPPOSEE;
use coeur::calage::{Calage, NON_CALEE};
use coeur::choix_photo::meilleure_photo_suivante;
use coeur::dessus::profils::{self, profil_de};
use coeur::hauteur::{
    Direction, ErreurHauteur, Hauteur, INCERTITUDE_RELATIVE_MAX, direction_a_la_hauteur,
    distance_du_pied, hauteur_de_la_direction, mesurer,
};
use coeur::precision::Terrain;
use coeur::repere::{PointLocal, vers_geographique, vers_local};
use coeur::triangulation::{
    ErreurTriangulation, LECTURES_SOL_MAX, SolAuPoint, Triangulation, Visee, sol_a_lire,
    trianguler_avec_sol_lu,
};
use coeur::visee::{trace_dans_photo, viser};
use eframe::egui::Context;
use geo::geodesie::LonLat;
use interface::tache::Tache;
use interface::theme::nombre;
use serde::{Deserialize, Serialize};
use services::ClientWeb;
use services::panoramax::Photo;

use crate::carte::DessinCarte;
use crate::historique::Historique;
use crate::mesures::lectures::lire_sol_au_point;
use crate::mesures::mesure_carte::MesureCarte;
use crate::mesures::mesure_largeur::{EtatLargeur, InstantaneLargeur};
use crate::mesures::preparation::{Preparations, photo_visee};
use crate::mesures::releve::Releve;
use crate::mesures::seance::Seance;
use crate::mesures::valeur_mesuree::ValeurMesuree;
use crate::profil::{Recalage, Recalages};
use crate::simulation::Simulation;

/// Début de la verticale tracée : sous le pied (m).
pub const DROITE_BAS: f64 = -2.0;
/// Fin de la verticale tracée (m).
pub const DROITE_HAUT: f64 = 12.0;
/// Pas des points de la verticale (m).
pub const DROITE_PAS: f64 = 0.1;
/// Hauteur où le premier curseur de sommet attend tant qu'il n'est pas posé (m).
pub const SOMMET_ATTENTE: f64 = 2.0;
/// Bornes de la hauteur d'un sommet (m).
pub const SOMMET_MIN: f64 = 0.05;
pub const SOMMET_MAX: f64 = 12.0;
/// Le pied se règle de −2 à +2 m.
pub const PIED_MAX: f64 = 2.0;
/// Écart minimal (m) entre deux curseurs voisins : le pied et le plus bas sommet, ou deux sommets.
pub const ECART_CURSEURS: f64 = 0.05;
/// Inclinaison maximale de la droite de mesure, à droite comme à gauche (degrés).
pub const AXE_MAX: f64 = 45.0;
/// En deçà, la droite est tenue pour verticale (degrés) : l'affichage ne distingue plus 0,0° de cette inclinaison.
const AXE_NEGLIGEABLE: f64 = 0.05;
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
pub const ATTENTE_PREPARATION: Duration = Duration::from_millis(700);
/// Un échec réseau est relancé par un nouvel appel : redessiner au bout de ce délai.
const RELANCE_LECTURES: Duration = Duration::from_secs(10);
/// Longueur (m) du trait de la carte pour une visée sans point triangulé.
const PORTEE_TRAIT_CARTE: f64 = 40.0;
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
    /// Visée neuve : sans pied de mesure, droite à la verticale.
    fn nouvelle(fiche: &Photo, direction: Direction) -> Self {
        Self {
            fiche: fiche.clone(),
            direction,
            pied: None,
            axe: 0.0,
        }
    }

    /// Direction brute d'où part la hauteur : le pied réglé, sinon la visée.
    pub fn pied_de_mesure(&self) -> Direction {
        self.pied.unwrap_or(self.direction)
    }
}

/// Sommet : direction brute pointée dans une des photos visées.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sommet {
    pub photo: String,
    pub direction: Direction,
}

/// Ce que l'utilisateur a saisi pour une mesure.
#[derive(Clone, Debug, PartialEq)]
pub struct Saisie {
    pub nom: String,
    pub visees: Vec<VisePhoto>,
    /// Sommets posés, dans l'ordre de pose : leur indice est celui qu'ont les curseurs ; l'indice `sommets.len()`
    /// désigne le curseur en attente.
    pub sommets: Vec<Sommet>,
    /// Un curseur de plus attend d'être posé (« Ajouter un sommet »).
    pub ajout: bool,
}

impl Saisie {
    /// Un curseur de sommet attend d'être posé : le premier sommet, ou un sommet ajouté.
    pub fn curseur_en_attente(&self) -> bool {
        self.sommets.is_empty() || self.ajout
    }

    /// Identifiants des photos visées.
    pub fn photos(&self) -> Vec<&str> {
        self.visees.iter().map(|v| v.fiche.id.as_str()).collect()
    }

    /// Une des photos visées est posée sur un pont : le sol lu au point serait celui d'en dessous.
    fn sur_un_pont(&self, calage: &Calage) -> bool {
        self.visees
            .iter()
            .any(|v| calage.est_sur_un_pont(&v.fiche.id))
    }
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

/// Hauteur d'un sommet posé.
pub struct SommetCalcule {
    /// Indice du sommet dans la saisie.
    pub indice: usize,
    pub hauteur: Result<Hauteur, ErreurHauteur>,
}

/// Résultats d'une saisie.
pub struct Calcul {
    pub triangulation: Result<Triangulation, ErreurTriangulation>,
    /// Une verticale par photo visée ; vide sans triangulation.
    pub verticales: Vec<Verticale>,
    /// Les sommets posés, du plus bas au plus haut ; vide sans triangulation.
    pub sommets: Vec<SommetCalcule>,
    /// `ecarts[i]` : écart entre `sommets[i]` et `sommets[i + 1]` ; `None` si l'une des deux hauteurs est refusée.
    pub ecarts: Vec<Option<Result<Hauteur, ErreurHauteur>>>,
}

impl Calcul {
    pub fn verticale(&self, photo: &str) -> Option<&Verticale> {
        self.verticales.iter().find(|v| v.photo == photo)
    }

    /// Valeurs (m) des hauteurs acceptées, du plus bas sommet au plus haut.
    pub fn hauteurs_acceptees(&self) -> Vec<f64> {
        self.sommets
            .iter()
            .filter_map(|s| s.hauteur.as_ref().ok().map(|h| h.valeur))
            .collect()
    }
}

/// Une ligne de détail d'une mesure à plusieurs sommets : un sommet, le curseur en attente ou un écart.
#[derive(Clone, Debug, PartialEq)]
pub struct Detail {
    pub nom: String,
    pub texte: String,
    /// Indice de saisie du sommet que la ligne permet de supprimer ; `None` pour un écart.
    pub sommet: Option<usize>,
}

fn valeur_de(hauteur: &Hauteur) -> ValeurMesuree {
    match hauteur.incertitude_affichee() {
        Some(incertitude) => ValeurMesuree::en_metres(hauteur.valeur, incertitude),
        None => ValeurMesuree::sans_incertitude(hauteur.valeur, "incertitude non calculable"),
    }
}

/// Texte d'un résultat : « 4,00 m ± 0,12 m », « 4,00 m (incertitude non calculable) » ou le motif du refus.
fn texte_du_resultat(resultat: &Result<Hauteur, ErreurHauteur>) -> String {
    match resultat {
        Ok(hauteur) => valeur_de(hauteur).texte(),
        Err(erreur) => erreur.to_string(),
    }
}

/// Hauteur (m) permise à un curseur de sommet visé à `h`, parmi les sommets posés de hauteurs `poses` (dans l'ordre de
/// la saisie). `indice < poses.len()` : un sommet posé, qui reste entre ses voisins, à [`ECART_CURSEURS`] d'eux ;
/// `indice == poses.len()` : le curseur en attente, qui peut passer par-dessus les autres mais pas se poser à moins de
/// [`ECART_CURSEURS`] d'un sommet posé. Toujours entre [`SOMMET_MIN`] et [`SOMMET_MAX`].
pub fn hauteur_permise(h: f64, indice: usize, poses: &[f64]) -> f64 {
    let h = h.clamp(SOMMET_MIN, SOMMET_MAX);
    match poses.get(indice) {
        Some(&actuelle) => entre_les_voisins(h, actuelle, indice, poses),
        None => loin_des_poses(h, poses),
    }
}

/// `h` ramenée entre le voisin du dessous et celui du dessus du sommet posé d'indice `indice` (à la hauteur
/// `actuelle`), chacun à [`ECART_CURSEURS`] ; l'intervalle vide laisse le sommet où il est.
fn entre_les_voisins(h: f64, actuelle: f64, indice: usize, poses: &[f64]) -> f64 {
    let autres = || {
        poses
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != indice)
            .map(|(_, p)| *p)
    };
    let bas = autres()
        .filter(|p| *p <= actuelle)
        .max_by(f64::total_cmp)
        .map_or(SOMMET_MIN, |p| (p + ECART_CURSEURS).max(SOMMET_MIN));
    let haut = autres()
        .filter(|p| *p > actuelle)
        .min_by(f64::total_cmp)
        .map_or(SOMMET_MAX, |p| (p - ECART_CURSEURS).min(SOMMET_MAX));
    if bas > haut {
        return actuelle;
    }
    h.clamp(bas, haut)
}

/// `h` si elle est à [`ECART_CURSEURS`] de tous les sommets posés, sinon la place permise la plus proche : chaque sommet
/// posé à ± [`ECART_CURSEURS`], dans les bornes, et libre de tous les autres.
fn loin_des_poses(h: f64, poses: &[f64]) -> f64 {
    // La tolérance évite de refuser une place à exactement 5 cm à cause de l'arrondi.
    let est_libre = |c: f64| {
        (SOMMET_MIN..=SOMMET_MAX).contains(&c)
            && poses.iter().all(|p| (c - p).abs() >= ECART_CURSEURS - 1e-9)
    };
    if est_libre(h) {
        return h;
    }
    poses
        .iter()
        .flat_map(|p| [p - ECART_CURSEURS, p + ECART_CURSEURS])
        .filter(|c| est_libre(*c))
        .min_by(|a, b| (a - h).abs().total_cmp(&(b - h).abs()))
        .unwrap_or(h)
}

/// `h` bornée de −[`PIED_MAX`] à +[`PIED_MAX`] et au moins [`ECART_CURSEURS`] sous le plus bas des `sommets` (m).
pub fn hauteur_du_pied_permise(h: f64, sommets: &[f64]) -> f64 {
    let plus_bas = sommets.iter().copied().min_by(f64::total_cmp);
    let haut = plus_bas.map_or(PIED_MAX, |s| PIED_MAX.min(s - ECART_CURSEURS));
    h.clamp(-PIED_MAX, haut.max(-PIED_MAX))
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
                sommets: Vec::new(),
                ecarts: Vec::new(),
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

    /// Photo à ouvrir pour voir la mesure : celle du premier sommet, sinon la première visée.
    pub fn photo_a_ouvrir(&self) -> Option<&str> {
        match self.saisie.sommets.first() {
            Some(sommet) => Some(&sommet.photo),
            None => self.saisie.visees.first().map(|v| v.fiche.id.as_str()),
        }
    }

    /// Hauteur du seul sommet posé ; `None` s'il n'y en a pas, s'il est refusé ou s'il y en a plusieurs.
    pub fn valeur(&self) -> Option<ValeurMesuree> {
        match self.calcul.sommets.as_slice() {
            [seul] => seul.hauteur.as_ref().ok().map(valeur_de),
            _ => None,
        }
    }

    /// Texte de résultat de la liste : hauteur et incertitude, motif du refus, ou ce qu'il reste à faire. À partir de
    /// deux sommets, leur nombre : le détail est dans [`Mesure::details`].
    pub fn resume(&self) -> String {
        let posees = self.saisie.sommets.len();
        if posees >= 2 {
            return format!("{posees} sommets");
        }
        match self.calcul.sommets.first() {
            Some(sommet) => texte_du_resultat(&sommet.hauteur),
            None => match (&self.calcul.triangulation, self.saisie.visees.len()) {
                (_, 0) => "aucune visée".to_owned(),
                (_, 1) => "1 visée : il en manque une".to_owned(),
                (Err(erreur), _) => erreur.to_string(),
                (Ok(_), _) => "sommet à poser".to_owned(),
            },
        }
    }

    /// Lignes de détail sous la mesure, vides s'il y a moins de deux curseurs de sommet (posés et en attente) : les
    /// sommets du plus bas au plus haut, le curseur en attente, puis l'écart entre chaque paire de sommets voisins.
    pub fn details(&self) -> Vec<Detail> {
        let en_attente = self.saisie.curseur_en_attente();
        if self.saisie.sommets.len() + usize::from(en_attente) < 2 {
            return Vec::new();
        }
        let mut details: Vec<Detail> = self
            .calcul
            .sommets
            .iter()
            .enumerate()
            .map(|(rang, sommet)| Detail {
                nom: format!("Sommet {}", rang + 1),
                texte: texte_du_resultat(&sommet.hauteur),
                sommet: Some(sommet.indice),
            })
            .collect();
        if en_attente {
            details.push(Detail {
                nom: "Nouveau sommet".to_owned(),
                texte: "à poser".to_owned(),
                sommet: Some(self.saisie.sommets.len()),
            });
        }
        let ecarts = self.calcul.ecarts.iter().enumerate();
        details.extend(ecarts.filter_map(|(i, ecart)| {
            Some(Detail {
                nom: format!("Écart {}–{}", i + 1, i + 2),
                texte: texte_du_resultat(ecart.as_ref()?),
                sommet: None,
            })
        }));
        details
    }

    /// Longueurs (m) des sommets posés depuis le pied de mesure, dans l'ordre de la saisie. Chaque sommet est lu sur
    /// la droite de sa propre photo, puis reporté à la même longueur sur les autres ; sans droite, il attend à
    /// [`SOMMET_ATTENTE`].
    pub fn longueurs_des_sommets(&self, calage: &Calage) -> Vec<f64> {
        self.saisie
            .sommets
            .iter()
            .map(|sommet| {
                self.calcul
                    .verticale(&sommet.photo)
                    .map_or(SOMMET_ATTENTE, |v| hauteur_de(calage, v, sommet.direction))
            })
            .collect()
    }

    /// Hauteur (m) du curseur en attente, `None` s'il n'y en a pas : [`SOMMET_ATTENTE`] tant qu'aucun sommet n'est
    /// posé ; pour un sommet ajouté, la moitié du plus bas sommet posé, ou la place permise la plus proche.
    pub fn hauteur_du_curseur_en_attente(&self, calage: &Calage) -> Option<f64> {
        let poses = self.longueurs_des_sommets(calage);
        let plus_bas = poses.iter().copied().min_by(f64::total_cmp);
        match plus_bas {
            None => Some(SOMMET_ATTENTE),
            Some(bas) if self.saisie.ajout => Some(hauteur_permise(bas / 2.0, poses.len(), &poses)),
            Some(_) => None,
        }
    }

    /// Inclinaison (degrés) de la droite qui compte pour le résultat : parmi les photos des sommets posés, la plus
    /// inclinée ; sans sommet, celle de la photo `affichee`.
    pub fn axe_qui_compte(&self, affichee: &str) -> f64 {
        self.saisie
            .sommets
            .iter()
            .filter_map(|sommet| self.visee(&sommet.photo))
            .map(|visee| visee.axe)
            .max_by(|a, b| a.abs().total_cmp(&b.abs()))
            .unwrap_or_else(|| self.visee(affichee).map_or(0.0, |v| v.axe))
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

/// Copie de l'état saisi, pour l'annulation et l'enregistrement, avec le sol lu de chaque mesure (pour ne pas le relire à
/// la restauration).
pub(super) struct Instantane {
    pub(super) saisies: Vec<(Saisie, Option<SolAuPoint>)>,
    pub(super) courante: Option<usize>,
    /// Mesures de la carte : elles s'annulent, se refont et s'effacent avec les hauteurs.
    pub(super) cartes: Vec<MesureCarte>,
    /// Largeurs et droite proposée : elles s'annulent, se refont et s'effacent avec les hauteurs.
    pub(super) largeur: InstantaneLargeur,
    /// Bords, accotements et talus des profils : ils s'annulent et se refont avec les mesures.
    pub(super) profils: Recalages,
}

/// Les mesures de hauteur de la session.
#[derive(Default)]
pub struct Mesures {
    mesures: Vec<Mesure>,
    courante: Option<usize>,
    active: bool,
    historique: Historique<Instantane>,
    a_recalculer: bool,
    /// Mesures terminées sur la carte (longueurs et surfaces), après les hauteurs dans la liste.
    cartes: Vec<MesureCarte>,
    /// Mesure de la carte survolée dans la liste, à mettre en évidence sur la carte.
    survol_carte: Option<usize>,
    /// Outil de largeur et ses mesures (`mesure_largeur`).
    pub(crate) largeur: EtatLargeur,
    /// Réglages des profils en travers, par photo.
    profils: Recalages,
    /// Geste de réglage d'un profil dont l'état d'avant est déjà dans l'historique.
    geste_du_profil: Option<u64>,
    /// Mesures non reprises ou non enregistrées : à dire dans l'onglet « Mesures ».
    pub avertissement: Option<String>,
}

impl Mesures {
    pub fn active(&self) -> bool {
        self.active
    }

    /// Lance ou arrête la mesure de hauteur ; la lancer arrête l'outil de largeur.
    pub fn definir_active(&mut self, active: bool) {
        self.active = active;
        if active {
            self.largeur.arreter();
        }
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

    /// Mesures de la carte, dans l'ordre où elles ont été faites.
    pub fn cartes(&self) -> &[MesureCarte] {
        &self.cartes
    }

    /// Nombre de mesures de la liste : hauteurs, largeurs et mesures de la carte.
    pub fn nombre_total(&self) -> usize {
        self.mesures.len() + self.largeur.nombre() + self.cartes.len()
    }

    /// Ajoute une mesure terminée sur la carte, nommée « Longueur n » ou « Surface n » (n : suite du plus grand numéro
    /// du même genre). Le geste s'annule.
    pub fn ajouter_carte(&mut self, mut mesure: MesureCarte) {
        let genre = mesure.resultat.genre();
        mesure.nom = prochain_nom(genre, self.cartes.iter().map(|m| m.nom.as_str()));
        self.memoriser();
        self.cartes.push(mesure);
    }

    /// Supprime la mesure de la carte d'indice `indice`. Le geste s'annule.
    pub fn supprimer_carte(&mut self, indice: usize) {
        if indice >= self.cartes.len() {
            return;
        }
        self.memoriser();
        self.cartes.remove(indice);
    }

    /// Renomme une mesure de hauteur (vide : rétablit un nom automatique « Hauteur n »). Le geste s'annule.
    pub fn renommer(&mut self, indice: usize, nouveau: &str) {
        let Some(actuelle) = self.mesures.get(indice) else {
            return;
        };
        let voulu = match nouveau.trim() {
            "" => prochain_nom(
                "Hauteur",
                self.mesures
                    .iter()
                    .enumerate()
                    .filter(|&(i, _)| i != indice)
                    .map(|(_, m)| m.saisie.nom.as_str()),
            ),
            texte => texte.to_owned(),
        };
        if voulu == actuelle.saisie.nom {
            return;
        }
        self.memoriser();
        self.mesures[indice].saisie.nom = voulu;
    }

    /// Renomme une mesure de la carte (vide : rétablit un nom automatique). Le geste s'annule.
    pub fn renommer_carte(&mut self, indice: usize, nouveau: &str) {
        let Some(actuelle) = self.cartes.get(indice) else {
            return;
        };
        let genre = actuelle.resultat.genre();
        let voulu = match nouveau.trim() {
            "" => prochain_nom(
                genre,
                self.cartes
                    .iter()
                    .enumerate()
                    .filter(|&(i, _)| i != indice)
                    .map(|(_, m)| m.nom.as_str()),
            ),
            texte => texte.to_owned(),
        };
        if voulu == actuelle.nom {
            return;
        }
        self.memoriser();
        self.cartes[indice].nom = voulu;
    }

    pub fn survol_carte(&self) -> Option<usize> {
        self.survol_carte
    }

    pub fn survoler_carte(&mut self, indice: Option<usize>) {
        self.survol_carte = indice;
    }

    /// Les résultats sont à refaire (par exemple une inclinaison est arrivée).
    pub fn marquer_a_recalculer(&mut self) {
        self.a_recalculer = true;
    }

    // -- Gestes --------------------------------------------------------------------------------------------------

    /// Pose la visée du pied de la photo `fiche`, dans la direction brute `direction`. Une visée par photo : tant
    /// qu'aucun sommet n'est posé, une nouvelle visée remplace celle de la photo (et efface son pied de mesure et remet sa
    /// droite à la verticale) ;
    /// ensuite, elle est sans effet (le pied se règle par son curseur). Vrai si la visée a été posée.
    pub fn poser_visee(&mut self, fiche: &Photo, direction: Direction) -> bool {
        if let Some(mesure) = self.courante()
            && !mesure.saisie.sommets.is_empty()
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
            None => mesure
                .saisie
                .visees
                .push(VisePhoto::nouvelle(fiche, direction)),
        }
        self.visees_changees(indice);
        true
    }

    /// Visée du pied depuis la photo de droite de la vue partagée : les `gardees` premières visées de la mesure courante
    /// restent et toutes les autres, dont une visée refusée sur une autre photo, sont remplacées par celle-ci, en un seul
    /// geste. Sans effet sans première visée, sur la photo d'une visée gardée, ou après un sommet. Vrai si la visée a été
    /// posée.
    pub fn poser_visee_de_droite(
        &mut self,
        fiche: &Photo,
        direction: Direction,
        gardees: usize,
    ) -> bool {
        let Some(indice) = self.courante else {
            return false;
        };
        let saisie = &self.mesures[indice].saisie;
        let deja_visee = saisie
            .visees
            .iter()
            .take(gardees)
            .any(|v| v.fiche.id == fiche.id);
        if saisie.visees.is_empty() || deja_visee || !saisie.sommets.is_empty() {
            return false;
        }
        self.memoriser();
        let visees = &mut self.mesures[indice].saisie.visees;
        visees.truncate(gardees);
        visees.push(VisePhoto::nouvelle(fiche, direction));
        self.visees_changees(indice);
        true
    }

    /// Vue partagée fermée sans avoir triangulé : la mesure courante ne garde que ses `gardees` premières visées. Une visée
    /// refusée, restée sur une photo qu'on ne voit plus, pourrait croiser par hasard la première une fois corrigée.
    /// Annulable ; sans effet s'il n'y a rien à retirer.
    pub fn retirer_les_visees_refusees(&mut self, gardees: usize) {
        let Some(indice) = self.courante else {
            return;
        };
        let mesure = &self.mesures[indice];
        if mesure.calcul.triangulation.is_ok() || mesure.saisie.visees.len() <= gardees {
            return;
        }
        self.memoriser();
        self.mesures[indice].saisie.visees.truncate(gardees);
        self.visees_changees(indice);
    }

    /// Les visées de la mesure `indice` ont changé : le sol est à relire et les résultats à refaire.
    fn visees_changees(&mut self, indice: usize) {
        self.mesures[indice].lectures_sol = 0;
        self.a_recalculer = true;
    }

    /// Place le sommet d'indice `indice` à `hauteur` m sur la verticale du pied vue de `photo`, à une place permise
    /// ([`hauteur_permise`]). `indice` d'un sommet posé : il est remplacé ; `indice` égal au nombre de sommets, avec un
    /// curseur en attente : le sommet s'ajoute. Le sommet appartient dès lors à cette photo. Faux, sans rien mémoriser,
    /// si la photo n'a pas de verticale ou si l'indice ne désigne aucun curseur.
    pub fn poser_sommet(
        &mut self,
        calage: &Calage,
        photo: &str,
        indice: usize,
        hauteur: f64,
    ) -> bool {
        let Some(courante) = self.courante else {
            return false;
        };
        let mesure = &self.mesures[courante];
        let Some(verticale) = mesure.calcul.verticale(photo) else {
            return false;
        };
        let posees = mesure.saisie.sommets.len();
        if indice > posees || (indice == posees && !mesure.saisie.curseur_en_attente()) {
            return false;
        }
        let permise = hauteur_permise(hauteur, indice, &mesure.longueurs_des_sommets(calage));
        let sommet = Sommet {
            photo: photo.to_owned(),
            direction: direction_brute_a(calage, verticale, permise),
        };
        self.memoriser();
        let saisie = &mut self.mesures[courante].saisie;
        if indice < posees {
            saisie.sommets[indice] = sommet;
        } else {
            saisie.sommets.push(sommet);
            saisie.ajout = false;
        }
        self.a_recalculer = true;
        true
    }

    /// Fait attendre un curseur de plus, à poser sur un autre point du même objet. Faux si aucun sommet n'est posé ou
    /// si un curseur attend déjà.
    pub fn ajouter_sommet(&mut self) -> bool {
        let Some(courante) = self.courante else {
            return false;
        };
        let saisie = &self.mesures[courante].saisie;
        if saisie.sommets.is_empty() || saisie.ajout {
            return false;
        }
        self.memoriser();
        self.mesures[courante].saisie.ajout = true;
        true
    }

    /// Retire le sommet d'indice `indice` de la mesure `mesure` (pas forcément la courante) ; l'indice du nombre de
    /// sommets, avec un curseur ajouté en attente, retire ce curseur. Faux si l'indice ne désigne rien.
    pub fn supprimer_sommet(&mut self, mesure: usize, indice: usize) -> bool {
        let Some(saisie) = self.mesures.get(mesure).map(|m| &m.saisie) else {
            return false;
        };
        let posees = saisie.sommets.len();
        let curseur_ajoute = indice == posees && saisie.ajout;
        if indice >= posees && !curseur_ajoute {
            return false;
        }
        self.memoriser();
        let saisie = &mut self.mesures[mesure].saisie;
        if curseur_ajoute {
            saisie.ajout = false;
        } else {
            saisie.sommets.remove(indice);
        }
        if saisie.sommets.is_empty() {
            saisie.ajout = false;
        }
        self.a_recalculer = true;
        true
    }

    /// Règle le pied de mesure de la photo `photo` à `hauteur` m (bornée de −2 à +2 m et au moins 0,05 m sous le plus
    /// bas sommet posé) de la verticale actuelle. La visée ne change pas, donc ni le point triangulé ni la distance :
    /// seul le départ de la hauteur bouge, et les sommets restent en place dans l'image. Faux si la photo n'a pas de
    /// verticale.
    pub fn regler_pied(&mut self, calage: &Calage, photo: &str, hauteur: f64) -> bool {
        let Some(indice) = self.courante else {
            return false;
        };
        let mesure = &self.mesures[indice];
        let Some(verticale) = mesure.calcul.verticale(photo) else {
            return false;
        };
        let permise = hauteur_du_pied_permise(hauteur, &mesure.longueurs_des_sommets(calage));
        let pied = direction_brute_a(calage, verticale, permise);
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
    /// mesure. Les sommets posés de cette photo restent à la même longueur sur la nouvelle droite : les valeurs ne
    /// changent pas en pivotant ; ceux des autres photos ne bougent pas. `nouveau_geste` : mémorise l'état pour Ctrl+Z
    /// (faux pour la suite d'un même glisser, qui se défait d'un coup). Faux si la photo n'a pas de droite.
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
        let longueurs: Vec<(usize, f64)> = mesure
            .saisie
            .sommets
            .iter()
            .enumerate()
            .filter(|(_, s)| s.photo == photo)
            .map(|(i, s)| (i, hauteur_de(calage, &avant, s.direction)))
            .collect();
        if nouveau_geste {
            self.memoriser();
        }
        let saisie = &mut self.mesures[indice].saisie;
        if let Some(visee) = saisie.visees.iter_mut().find(|v| v.fiche.id == photo) {
            visee.axe = axe;
        }
        for (i, longueur) in longueurs {
            saisie.sommets[i].direction = direction_brute_a(calage, &apres, longueur);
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

    /// Numéro du dernier geste, pour l'ordre avec la couche SIG (voir [`crate::historique`]).
    pub fn dernier_geste(&self) -> Option<u64> {
        self.historique.dernier_fait()
    }

    /// Numéro du geste que `refaire` rendrait.
    pub fn geste_a_refaire(&self) -> Option<u64> {
        self.historique.prochain_a_refaire()
    }

    /// Défait le dernier geste ; l'état quitté peut être rendu par `refaire`.
    pub fn annuler(&mut self) {
        let mut historique = std::mem::take(&mut self.historique);
        historique.annuler(|avant| self.echanger(avant));
        self.historique = historique;
    }

    /// Rend le dernier geste défait.
    pub fn refaire(&mut self) {
        let mut historique = std::mem::take(&mut self.historique);
        historique.refaire(|apres| self.echanger(apres));
        self.historique = historique;
    }

    /// Passe à l'état `instantane` et rend l'état quitté.
    fn echanger(&mut self, instantane: Instantane) -> Instantane {
        let quitte = self.instantane();
        self.restaurer(instantane);
        quitte
    }

    #[cfg(test)]
    pub fn peut_annuler(&self) -> bool {
        self.dernier_geste().is_some()
    }

    #[cfg(test)]
    pub fn peut_refaire(&self) -> bool {
        self.geste_a_refaire().is_some()
    }

    /// Il y a au moins une mesure à effacer.
    pub fn peut_tout_effacer(&self) -> bool {
        self.nombre_total() > 0
    }

    /// Supprime toutes les mesures, celles de la carte comprises ; l'effacement s'annule comme un geste.
    pub fn tout_effacer(&mut self) {
        if !self.peut_tout_effacer() {
            return;
        }
        self.memoriser();
        self.mesures.clear();
        self.cartes.clear();
        self.largeur.effacer();
        self.courante = None;
    }

    pub(super) fn instantane(&self) -> Instantane {
        Instantane {
            saisies: self
                .mesures
                .iter()
                .map(|m| (m.saisie.clone(), m.sol_lu))
                .collect(),
            courante: self.courante,
            cartes: self.cartes.clone(),
            largeur: self.largeur.instantane(),
            profils: self.profils.clone(),
        }
    }

    pub(super) fn restaurer(&mut self, instantane: Instantane) {
        self.mesures = instantane
            .saisies
            .into_iter()
            .map(|(saisie, sol_lu)| Mesure {
                sol_lu,
                ..Mesure::nouvelle(saisie)
            })
            .collect();
        self.courante = instantane.courante;
        self.cartes = instantane.cartes;
        self.largeur.restaurer(instantane.largeur);
        self.profils = instantane.profils;
        self.geste_du_profil = None;
        self.a_recalculer = true;
    }

    /// Enregistre l'état avant une modification ; une nouvelle modification ferme la piste du « Refaire ».
    pub(crate) fn memoriser(&mut self) {
        let avant = self.instantane();
        self.historique.retenir(avant);
        self.geste_du_profil = None;
    }

    pub fn recalages(&self) -> &Recalages {
        &self.profils
    }

    /// Règle le profil d'une photo ; les images d'un même `geste` s'annulent d'un coup.
    pub fn recaler_le_profil(&mut self, photo: &str, recalage: Recalage, geste: u64) {
        if self.profils.de(photo) == recalage {
            return;
        }
        if self.geste_du_profil != Some(geste) {
            self.memoriser();
            self.geste_du_profil = Some(geste);
        }
        self.profils.garder(photo, recalage);
    }

    fn indice_ou_creer_courante(&mut self) -> usize {
        match self.courante {
            Some(indice) => indice,
            None => self.ajouter_mesure(),
        }
    }

    /// Ajoute une mesure vide, nommée « Hauteur n » (n : suite du plus grand numéro), et la rend courante.
    fn ajouter_mesure(&mut self) -> usize {
        let nom = prochain_nom(
            "Hauteur",
            self.mesures.iter().map(|m| m.saisie.nom.as_str()),
        );
        self.mesures.push(Mesure::nouvelle(Saisie {
            nom,
            visees: Vec::new(),
            sommets: Vec::new(),
            ajout: false,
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
            let sur_un_pont = mesure.saisie.sur_un_pont(preparations.calage());
            let sol_lu = mesure.sol_lu.filter(|_| !sur_un_pont);
            mesure.calcul = calculer(&mesure.saisie, preparations, sol_lu.as_ref());
        }
    }

    // -- Lecture du sol au point ---------------------------------------------------------------------------------

    /// Lance, pour chaque mesure qui en a besoin, la lecture de l'altitude du sol au point trouvé : au plus
    /// [`LECTURES_SOL_MAX`] pour un même jeu de visées, une à la fois, jamais pour une mesure prise sur un pont.
    pub fn lancer_lectures_sol(
        &mut self,
        contexte: &Context,
        client: &Arc<ClientWeb>,
        calage: &Calage,
    ) {
        for mesure in &mut self.mesures {
            if mesure.lecture.is_some()
                || mesure.lectures_sol >= LECTURES_SOL_MAX
                || mesure.saisie.sur_un_pont(calage)
            {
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
            let Some(resultat) = mesure.lecture.as_mut().and_then(Tache::relever_l_issue) else {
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
    /// sur une portée de 40 m), et un point avec la hauteur (celle du plus haut sommet) au pied de chaque mesure.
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
            let hauteurs = mesure.calcul.hauteurs_acceptees();
            if let (Ok(t), Some(haute)) = (&mesure.calcul.triangulation, hauteurs.last()) {
                dessins.push(DessinCarte::Point {
                    position: t.position,
                    texte: format!("{} m", nombre(*haute, 2)),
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
        let viser_depuis =
            |photo: &Photo, direction: Direction| viser_photo(photo, direction, preparations);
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

    /// Photo, parmi `candidates`, d'où viser une fois de plus le pied de la mesure courante pour la meilleure précision ;
    /// `None` si aucune ne convient, ou si la première visée ne touche pas le sol : la distance du pied est inconnue.
    pub fn meilleure_photo_suivante<'a>(
        &self,
        preparations: &Preparations,
        candidates: &'a [Photo],
    ) -> Option<&'a Photo> {
        let mesure = self.courante()?;
        let visees = &mesure.saisie.visees;
        let pied = match &mesure.calcul.triangulation {
            Ok(triangulation) => triangulation.position,
            Err(_) => {
                distance_au_sol_plat(visees.first()?, preparations)?;
                objet_au_sol_plat(mesure, preparations)?
            }
        };
        let libres: Vec<&Photo> = candidates
            .iter()
            .filter(|photo| mesure.visee(&photo.id).is_none())
            .collect();
        let positions: Vec<LonLat> = libres.iter().map(|photo| photo.position).collect();
        let visees: Vec<Visee> = visees
            .iter()
            .map(|v| viser_photo(&v.fiche, v.direction, preparations))
            .collect();
        meilleure_photo_suivante(&visees, pied, &positions).map(|i| libres[i])
    }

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
    /// Relevé d'objets : ses visées sont à part, ses objets vont dans la couche SIG.
    pub releve: Releve,
    pub simulation: Simulation,
    /// Photo affichée et depuis quand.
    affichee: Option<(String, Instant)>,
    /// Dernière photo pour laquelle la vue a été orientée (ou ignorée).
    orientee: Option<String>,
    pub(super) seance: Seance,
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
        let change = self.preparations.relever()
            | self.mesures.relever_lectures_sol()
            | self.relever_le_sol_du_releve()
            | self.suivre_les_ponts();
        if change {
            self.marquer_a_recalculer();
        }
        self.actualiser();
        self.exclure_la_simulation();
        if let Some(fiche) = affichee.filter(|_| self.pointage().active()) {
            self.preparer_l_affichee(contexte, client, fiche);
        }
        let hauteurs = Some(&mut self.mesures).filter(|mesures| mesures.active());
        for pointage in hauteurs.into_iter().chain(self.releve.pointages_mut()) {
            for mesure in pointage.liste() {
                for visee in &mesure.saisie.visees {
                    self.preparations.preparer(contexte, client, &visee.fiche);
                }
            }
            pointage.lancer_lectures_sol(contexte, client, self.preparations.calage());
        }
    }

    fn relever_le_sol_du_releve(&mut self) -> bool {
        self.releve.pointages_mut().fold(false, |change, pointage| {
            pointage.relever_lectures_sol() | change
        })
    }

    /// Les résultats sont à refaire (par exemple une inclinaison est arrivée).
    pub fn marquer_a_recalculer(&mut self) {
        self.mesures.marquer_a_recalculer();
        for pointage in self.releve.pointages_mut() {
            pointage.marquer_a_recalculer();
        }
    }

    fn suivre_les_ponts(&mut self) -> bool {
        let mesures = self.mesures.liste().iter();
        let relevees = self.releve.pointages().flat_map(Mesures::liste);
        let photos = mesures.chain(relevees).map(|m| m.saisie.photos());
        self.preparations.suivre_les_photos_mesurees(photos)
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
        self.regard_sur(fiche)
    }

    /// Direction brute où regarder sur `fiche` pendant la mesure, sans rien retenir : voir [`Self::regard_a_l_arrivee`].
    pub fn regard_sur(&self, fiche: &Photo) -> Option<Direction> {
        let pointage = self.pointage_en_cours()?;
        match pointage.courante()?.visee(&fiche.id) {
            Some(visee) => Some(visee.direction),
            None => pointage.regard_vers_objet(&self.preparations, fiche),
        }
    }
}

/// Hauteur de la caméra au-dessus du sol (m) : profil de campagne en priorité, puis écart RTK − sol LiDAR,
/// sinon [`HAUTEUR_CAMERA_SUPPOSEE`] (2,0 m).
pub fn hauteur_camera(preparations: &Preparations, photo: &Photo) -> f64 {
    hauteur_camera_connue(preparations, photo).unwrap_or(HAUTEUR_CAMERA_SUPPOSEE)
}

/// Hauteur de la caméra donnée par un profil de campagne ou une mesure ; `None` s'il faut la supposer.
pub fn hauteur_camera_connue(preparations: &Preparations, photo: &Photo) -> Option<f64> {
    profils::hauteur_camera(
        &photo.fournisseurs,
        photo.sequence.as_deref(),
        photo.date.as_deref(),
        preparations
            .precision(photo)
            .and_then(|r| r.hauteur_camera_verifiee()),
    )
}

/// Construit la visée vers un point : si la photo a un profil de campagne et une position vérifiée, son altitude
/// au sol suit la hauteur du profil en priorité sur l'écart RTK − sol.
pub(super) fn viser_photo(
    photo: &Photo,
    direction: Direction,
    preparations: &Preparations,
) -> Visee {
    let precision = preparations.precision(photo);
    let mut visee = viser(
        &photo_visee(photo),
        direction.cap,
        direction.elevation,
        preparations.calage(),
        precision,
    );
    let verifiee = precision.is_some_and(|r| r.precise() && matches!(r.terrain, Terrain::Connu(_)));
    if verifiee
        && let Some(altitude) = visee.altitude
        && let Some(profil) = profil_de(
            &photo.fournisseurs,
            photo.sequence.as_deref(),
            photo.date.as_deref(),
        )
    {
        visee.altitude_sol = Some(altitude - profil.hauteur);
    }
    visee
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

/// Triangulation du pied (depuis les visées d'origine), droites des pieds de mesure, hauteurs des sommets et écarts
/// entre sommets voisins d'une saisie.
fn calculer(saisie: &Saisie, preparations: &Preparations, sol_lu: Option<&SolAuPoint>) -> Calcul {
    let calage = preparations.calage();
    let visees: Vec<_> = saisie
        .visees
        .iter()
        .map(|v| viser_photo(&v.fiche, v.direction, preparations))
        .collect();
    let triangulation = trianguler_avec_sol_lu(&visees, true, sol_lu);
    let Ok(t) = &triangulation else {
        return Calcul {
            triangulation,
            verticales: Vec::new(),
            sommets: Vec::new(),
            ecarts: Vec::new(),
        };
    };
    let verticales = verticales_des_visees(saisie, calage, t);
    let mesureur = Mesureur {
        saisie,
        calage,
        verticales: &verticales,
        triangulation: t,
    };
    let sommets = mesureur.sommets();
    let ecarts = sommets
        .windows(2)
        .map(|voisins| mesureur.ecart(&voisins[0], &voisins[1]))
        .collect();
    Calcul {
        triangulation,
        verticales,
        sommets,
        ecarts,
    }
}

/// Droite de mesure de chaque photo visée : la verticale vraie de son pied de mesure, à la distance triangulée.
fn verticales_des_visees(saisie: &Saisie, calage: &Calage, t: &Triangulation) -> Vec<Verticale> {
    saisie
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
        .collect()
}

/// Ce qu'il faut pour mesurer les sommets d'une saisie triangulée.
struct Mesureur<'a> {
    saisie: &'a Saisie,
    calage: &'a Calage,
    verticales: &'a [Verticale],
    triangulation: &'a Triangulation,
}

impl Mesureur<'_> {
    /// Hauteur de chaque sommet posé, du plus bas au plus haut (le tri porte sur la longueur le long de la droite).
    fn sommets(&self) -> Vec<SommetCalcule> {
        let mut avec_longueur: Vec<(f64, SommetCalcule)> = self
            .saisie
            .sommets
            .iter()
            .enumerate()
            .filter_map(|(indice, sommet)| {
                let verticale = self.verticales.iter().find(|v| v.photo == sommet.photo)?;
                let longueur = hauteur_de(self.calage, verticale, sommet.direction);
                let vraie = redresse(self.calage, &sommet.photo, sommet.direction);
                let hauteur = self.mesurer(&sommet.photo, verticale.pied, vraie)?;
                Some((longueur, SommetCalcule { indice, hauteur }))
            })
            .collect();
        avec_longueur.sort_by(|a, b| a.0.total_cmp(&b.0));
        avec_longueur
            .into_iter()
            .map(|(_, sommet)| sommet)
            .collect()
    }

    /// Hauteur de `sommet` au-dessus de `pied` (directions redressées vues de `photo`). `None` si la photo n'est
    /// pas visée.
    fn mesurer(
        &self,
        photo: &str,
        pied: Direction,
        sommet: Direction,
    ) -> Option<Result<Hauteur, ErreurHauteur>> {
        let visee = self.saisie.visees.iter().find(|v| v.fiche.id == photo)?;
        let verticale = self.verticales.iter().find(|v| v.photo == photo)?;
        let sigma = self
            .calage
            .inclinaison(photo)
            .map_or(NON_CALEE, |i| i.sigma);
        Some(mesurer(
            visee.fiche.position,
            pied,
            sommet,
            self.triangulation.position,
            self.triangulation.incertitude_relative,
            sigma,
            verticale.axe,
        ))
    }

    /// Écart entre deux sommets voisins ; `None` si l'un des deux est refusé. La valeur est toujours la différence des
    /// hauteurs ; seule l'incertitude dépend des photos des deux sommets.
    fn ecart(
        &self,
        bas: &SommetCalcule,
        haut: &SommetCalcule,
    ) -> Option<Result<Hauteur, ErreurHauteur>> {
        let (Ok(hauteur_bas), Ok(hauteur_haut)) = (&bas.hauteur, &haut.hauteur) else {
            return None;
        };
        let valeur = hauteur_haut.valeur - hauteur_bas.valeur;
        let (sommet_bas, sommet_haut) = (
            &self.saisie.sommets[bas.indice],
            &self.saisie.sommets[haut.indice],
        );
        let ecart = if sommet_bas.photo == sommet_haut.photo {
            self.ecart_sur_la_meme_photo(sommet_bas, sommet_haut, valeur)?
        } else {
            ecart_entre_photos(hauteur_bas, hauteur_haut, valeur)
        };
        Some(ecart)
    }

    /// Écart de deux sommets vus de la même photo : l'erreur de distance au pied est la même pour les deux, et elle
    /// s'annule en partie dans leur différence. Additionner les incertitudes des deux hauteurs annoncerait donc trop
    /// large : l'incertitude est celle de la mesure du haut en prenant le bas pour pied.
    fn ecart_sur_la_meme_photo(
        &self,
        bas: &Sommet,
        haut: &Sommet,
        valeur: f64,
    ) -> Option<Result<Hauteur, ErreurHauteur>> {
        let direction_bas = redresse(self.calage, &bas.photo, bas.direction);
        let direction_haut = redresse(self.calage, &haut.photo, haut.direction);
        let mesure = self.mesurer(&bas.photo, direction_bas, direction_haut)?;
        Some(mesure.map(|m| Hauteur { valeur, ..m }))
    }
}

/// Écart de deux sommets vus de photos différentes : leurs erreurs d'inclinaison sont indépendantes, les incertitudes
/// se composent donc en somme quadratique. Refusé s'il dépasse la limite relative des mesures de hauteur.
fn ecart_entre_photos(
    bas: &Hauteur,
    haut: &Hauteur,
    valeur: f64,
) -> Result<Hauteur, ErreurHauteur> {
    let incertitude = bas
        .incertitude
        .zip(haut.incertitude)
        .map(|(u_bas, u_haut)| u_bas.hypot(u_haut));
    if let Some(u) = incertitude
        && u > INCERTITUDE_RELATIVE_MAX * valeur
    {
        return Err(ErreurHauteur::TropImprecise {
            incertitude: u,
            valeur,
        });
    }
    Ok(Hauteur {
        valeur,
        incertitude,
        distance: haut.distance,
    })
}

/// Prochain nom numéroté « `genre` n » (n : suite du plus grand numéro existant pour ce genre).
pub(crate) fn prochain_nom<'a>(genre: &str, existants: impl Iterator<Item = &'a str>) -> String {
    let prefixe = format!("{genre} ");
    let numero = existants
        .filter_map(|nom| nom.strip_prefix(&prefixe)?.trim().parse::<usize>().ok())
        .max()
        .unwrap_or(0)
        + 1;
    format!("{prefixe}{numero}")
}

#[cfg(test)]
mod tests {
    use coeur::calage::PhotoCalage;
    use coeur::inclinaison::verticale_depuis_composantes;
    use coeur::precision::{Resultat, Terrain};
    use coeur::sol_vehicule::{SolVehicule, SourceSol};
    use coeur::triangulation::{AltitudeSol, Methode};
    use coeur::verticales::Verticales;

    use super::*;
    use crate::mesures::mesure_carte::Resultat as ResultatCarte;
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
        mesures.poser_sommet(preparations.calage(), "a", 0, HAUTEUR);
        mesures.actualiser(&preparations);
        (mesures, preparations, [a, b, c])
    }

    fn valeur(mesures: &Mesures) -> f64 {
        mesures
            .courante()
            .and_then(|m| m.calcul.sommets.last())
            .expect("hauteur calculée")
            .hauteur
            .clone()
            .expect("hauteur acceptée")
            .valeur
    }

    /// Longueur (m) du seul sommet posé de la mesure courante.
    fn longueur_du_sommet(mesures: &Mesures, calage: &Calage) -> f64 {
        let longueurs = mesures.courante().unwrap().longueurs_des_sommets(calage);
        assert_eq!(longueurs.len(), 1);
        longueurs[0]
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

    /// Objet de 4 m à 5 m de la rue, vu de deux photos GoPro de la même séquence (GPS à 4 m, comme Panoramax l'annonce)
    /// placées à `nords` m de lui le long de la rue ; sommet posé depuis la seconde, la plus proche.
    fn hauteur_avec_un_gps_ordinaire(nords: [f64; 2]) -> Result<Hauteur, ErreurHauteur> {
        let pied = (5.0, 0.0);
        let preparations = Preparations::default();
        let mut mesures = Mesures::default();
        for (id, nord) in ["a", "b"].into_iter().zip(nords) {
            let fiche = Photo {
                sequence: Some("gopro".to_owned()),
                precision_horizontale: Some(4.0),
                ..photo(id, 0.0, nord)
            };
            mesures.poser_visee(&fiche, viser_point(&fiche, pied, 0.0));
        }
        mesures.actualiser(&preparations);
        assert!(mesures.poser_sommet(preparations.calage(), "b", 0, 4.0));
        mesures.actualiser(&preparations);
        mesures.courante().unwrap().calcul.sommets[0]
            .hauteur
            .clone()
    }

    #[test]
    fn le_decalage_gps_commun_a_la_sequence_ne_compte_pas_dans_une_hauteur() {
        for (nords, incertitude_max) in [([-14.0, -6.0], 1.5), ([-14.0, 6.0], 0.7)] {
            let hauteur = hauteur_avec_un_gps_ordinaire(nords).expect("hauteur acceptée");
            assert!((hauteur.valeur - 4.0).abs() < TOLERANCE);
            let u = hauteur.incertitude.unwrap();
            assert!(u < incertitude_max, "{nords:?} : ±{u} m");
        }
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
        mesures.poser_sommet(preparations.calage(), "b", 0, HAUTEUR);
        mesures.actualiser(&preparations);
        let courante = mesures.courante().unwrap();
        assert_eq!(courante.saisie.sommets.len(), 1);
        assert_eq!(courante.saisie.sommets[0].photo, "b");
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
        mesures.poser_sommet(calage, "a", 0, 50.0);
        mesures.actualiser(&preparations);
        let haut = longueur_du_sommet(&mesures, calage);
        assert!((haut - SOMMET_MAX).abs() < 1e-6, "{haut}");
        mesures.poser_sommet(calage, "a", 0, -3.0);
        mesures.actualiser(&preparations);
        let bas = longueur_du_sommet(&mesures, calage);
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
        assert_eq!(apres.saisie.sommets, saisie.sommets);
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
        mesures.poser_sommet(calage, "a", 0, 4.0);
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
        mesures.poser_sommet(calage, "a", 0, 4.0);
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
        let avant = mesures.courante().unwrap().saisie.sommets.clone();
        mesures.regler_pied(preparations.calage(), "a", 0.5);
        mesures.actualiser(&preparations);
        assert_eq!(mesures.courante().unwrap().saisie.sommets, avant);
        let h = valeur(&mesures);
        assert!((h - (HAUTEUR - 0.5)).abs() < 0.02, "{h}");
    }

    #[test]
    fn le_pied_reste_au_moins_5_cm_sous_le_sommet() {
        let (mut mesures, preparations, _) = mesures_avec_sommet();
        let calage = preparations.calage();
        mesures.poser_sommet(calage, "a", 0, 1.0);
        mesures.actualiser(&preparations);
        mesures.regler_pied(calage, "a", 1.8);
        mesures.actualiser(&preparations);
        // Le pied monte à 0,95 m : le sommet (à 1 m) reste 5 cm au-dessus de lui.
        let sommet = longueur_du_sommet(&mesures, calage);
        assert!((sommet - ECART_CURSEURS).abs() < 1e-3, "{sommet}");
        // Vers le bas, la borne est −2 m de la verticale actuelle : le pied passe de 0,95 à −1,05 m.
        mesures.regler_pied(calage, "a", -9.0);
        mesures.actualiser(&preparations);
        let sommet = longueur_du_sommet(&mesures, calage);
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
    fn la_visee_de_droite_remplace_une_visee_refusee_en_un_seul_geste() {
        let [a, b, c] = photos();
        let preparations = Preparations::default();
        let mut mesures = Mesures::default();
        assert!(!mesures.poser_visee_de_droite(&b, viser_objet(&b, 0.0), 1));
        mesures.poser_visee(&a, viser_objet(&a, 0.0));
        assert!(!mesures.poser_visee_de_droite(&a, viser_objet(&a, 0.0), 1));
        // Une visée parallèle à la première : refusée par la triangulation.
        mesures.poser_visee_de_droite(&b, viser_objet(&a, 0.0), 1);
        mesures.actualiser(&preparations);
        assert!(mesures.courante().unwrap().calcul.triangulation.is_err());
        let avant = mesures.courante().unwrap().saisie.clone();
        let gestes = mesures.historique.nombre();
        assert!(mesures.poser_visee_de_droite(&c, viser_objet(&c, 0.0), 1));
        mesures.actualiser(&preparations);
        let courante = mesures.courante().unwrap();
        let photos: Vec<_> = courante
            .saisie
            .visees
            .iter()
            .map(|v| v.fiche.id.as_str())
            .collect();
        assert_eq!(photos, ["a", "c"]);
        assert!(courante.calcul.triangulation.is_ok());
        assert_eq!(mesures.historique.nombre(), gestes + 1);
        mesures.annuler();
        assert_eq!(mesures.courante().unwrap().saisie, avant);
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
        let historique = mesures.historique.nombre();
        let ailleurs = Direction {
            cap: 1.0,
            elevation: -1.0,
        };
        assert!(!mesures.poser_visee(&a, ailleurs));
        assert_eq!(mesures.courante().unwrap().saisie, avant);
        assert_eq!(
            mesures.historique.nombre(),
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
        assert_eq!(mesures.courante().unwrap().saisie.sommets.len(), 1);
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
        mesures.poser_sommet(calage, "a", 0, 3.0);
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
    fn annuler_et_refaire_gardent_le_sol_lu_des_mesures() {
        let [a, _, _] = photos();
        let mut mesures = Mesures::default();
        mesures.poser_visee(&a, viser_objet(&a, 0.0));
        let sol = SolAuPoint {
            position: lieu(6.0, 25.0),
            sol: AltitudeSol::lidar(250.0),
        };
        mesures.mesures[0].sol_lu = Some(sol);
        mesures.nouvelle_mesure();
        mesures.annuler();
        assert_eq!(mesures.mesures[0].sol_lu, Some(sol));
        mesures.refaire();
        assert_eq!(mesures.mesures[0].sol_lu, Some(sol));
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
        assert_eq!(mesures.courante().unwrap().saisie.sommets.len(), 1);
    }

    /// Photo de la séquence « seq » au cap 0, roulant sur un sol LiDAR HD de pente `pente` ; `avec_verticales` : calée par
    /// ses verticales, qui montrent une caméra penchée de 1° de plus que le sol.
    fn calage_de_la_sequence(pente: f64, avec_verticales: bool) -> PhotoCalage {
        PhotoCalage {
            sequence: Some("seq".to_owned()),
            cap: 0.0,
            verticales: avec_verticales.then(|| Verticales {
                verticale_vraie: verticale_depuis_composantes(pente + 1.0, 0.0, 0.0),
                inclinaison: pente + 1.0,
                vers_cap: 0.0,
                dispersion: 0.1,
                nombre_segments: 80,
                sigma: 0.12,
                aretes: 12,
                plus_grand_vide: 90.0,
                sigma_tangage: 0.1,
                sigma_roulis: 0.1,
                raison_fragile: None,
            }),
            verticales_elargies: None,
            sol: Some(SolVehicule {
                pente,
                devers: 0.0,
                source: SourceSol::LidarHd,
            }),
            relief: None,
        }
    }

    /// Hauteur mesurée hors d'un pont sur deux photos calées par le LiDAR : elle ne change pas quand on affiche ensuite
    /// une photo posée sur un tablier, ni quand on coche « Sur un pont » pour une autre mesure.
    #[test]
    fn une_hauteur_ne_depend_pas_du_pont_de_la_photo_affichee() {
        let contexte = Context::default();
        let client = Arc::new(ClientWeb::new(crate::APPLICATION, None));
        let (mesures, mut preparations, [a, b, c]) = mesures_avec_sommet();
        for (id, pente) in [("p0", 2.0), ("p1", -1.0), ("p2", 4.0), ("p3", 0.0)] {
            preparations.donner_calage(id, calage_de_la_sequence(pente, true));
        }
        for id in ["a", "b"] {
            preparations.donner_calage(id, calage_de_la_sequence(3.0, false));
        }
        let mut session = SessionHauteur {
            mesures,
            preparations,
            ..SessionHauteur::default()
        };
        let valeur_apres = |session: &mut SessionHauteur| {
            session.mesures.marquer_a_recalculer();
            session.avancer(&contexte, &client, None);
            valeur(&session.mesures)
        };
        session
            .preparations
            .poser_sur_un_pont_automatique("a", Some(false));
        let hors_du_pont = valeur_apres(&mut session);

        session
            .preparations
            .poser_sur_un_pont_automatique("ailleurs", Some(true));
        assert!(session.preparations.sur_un_pont("ailleurs"));
        assert_eq!(valeur_apres(&mut session), hors_du_pont);

        session
            .preparations
            .poser_sur_un_pont_automatique("ailleurs", Some(false));
        session.mesures.nouvelle_mesure();
        session.preparations.definir_sur_un_pont(true, &[&c.id]);
        session.mesures.poser_visee(&c, viser_objet(&c, 0.0));
        session.mesures.choisir(0);
        assert_eq!(valeur_apres(&mut session), hors_du_pont);
        assert!(session.preparations.sur_un_pont(&c.id));

        // Le cas compte bien : cochée pour cette mesure, la case écarte le LiDAR et change la valeur.
        session
            .preparations
            .definir_sur_un_pont(true, &[&a.id, &b.id]);
        let sur_le_pont = valeur_apres(&mut session);
        assert!(
            (sur_le_pont - hors_du_pont).abs() > 0.01,
            "{hors_du_pont} {sur_le_pont}"
        );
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
        assert_eq!(mesure.resume(), "1 visée : il en manque une");
        assert!(!mesures.poser_sommet(preparations.calage(), "a", 0, 2.0));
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
        mesures.mesures[0].saisie.sommets = vec![Sommet {
            photo: "a".to_owned(),
            direction: viser_objet_penche(&a, HAUTEUR, axe),
        }];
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
            let longueur = longueur_du_sommet(&mesures, preparations.calage());
            assert!((longueur - HAUTEUR).abs() < 0.01, "{longueur}");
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
            let longueur = longueur_du_sommet(&mesures, calage);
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
        let historique = mesures.historique.nombre();
        for (axe, nouveau) in [(4.0, true), (9.0, false), (15.0, false), (21.0, false)] {
            mesures.incliner_droite(calage, "a", axe, nouveau);
            mesures.actualiser(&preparations);
        }
        assert_eq!(mesures.historique.nombre(), historique + 1);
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
        let historique = mesures.historique.nombre();
        assert!(!mesures.incliner_droite(preparations.calage(), "c", 10.0, true));
        assert_eq!(mesures.courante().unwrap().saisie, avant);
        assert_eq!(mesures.historique.nombre(), historique);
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
        mesures.poser_sommet(calage, "a", 0, HAUTEUR);
        assert_eq!(mesures.courante().unwrap().axe_qui_compte("b"), 7.0);
    }

    // -- Plusieurs sommets -----------------------------------------------------------------------------------------

    const BAS: f64 = 1.5;

    /// Mesure à deux photos dont « a » porte un sommet à 4 m, puis un second sommet à `BAS` m posé depuis `photo`.
    fn mesures_avec_deux_sommets(photo: &str) -> (Mesures, Preparations) {
        let (mut mesures, preparations, _) = mesures_avec_sommet();
        assert!(mesures.ajouter_sommet());
        assert!(mesures.poser_sommet(preparations.calage(), photo, 1, BAS));
        mesures.actualiser(&preparations);
        (mesures, preparations)
    }

    type Ecarts = [Option<Result<Hauteur, ErreurHauteur>>];

    fn resultats(mesures: &Mesures) -> (&[SommetCalcule], &Ecarts) {
        let calcul = &mesures.courante().unwrap().calcul;
        (&calcul.sommets, &calcul.ecarts)
    }

    fn ecart_accepte(mesures: &Mesures) -> Hauteur {
        let (_, ecarts) = resultats(mesures);
        ecarts[0]
            .clone()
            .expect("écart calculé")
            .expect("écart accepté")
    }

    fn hauteur_acceptee(sommet: &SommetCalcule) -> Hauteur {
        sommet.hauteur.clone().expect("hauteur acceptée")
    }

    #[test]
    fn deux_sommets_de_la_meme_photo_donnent_les_hauteurs_et_l_ecart_a_un_millimetre() {
        let (mesures, _) = mesures_avec_deux_sommets("a");
        let (sommets, ecarts) = resultats(&mesures);
        assert_eq!(sommets.len(), 2);
        assert_eq!(ecarts.len(), 1);
        let (bas, haut) = (hauteur_acceptee(&sommets[0]), hauteur_acceptee(&sommets[1]));
        assert!((bas.valeur - BAS).abs() < TOLERANCE, "{}", bas.valeur);
        assert!((haut.valeur - HAUTEUR).abs() < TOLERANCE, "{}", haut.valeur);
        let ecart = ecart_accepte(&mesures);
        assert!(
            (ecart.valeur - (HAUTEUR - BAS)).abs() < TOLERANCE,
            "{}",
            ecart.valeur
        );
    }

    /// Les deux sommets partagent l'erreur de distance : l'écart est plus précis que la somme quadratique.
    #[test]
    fn l_incertitude_de_l_ecart_de_la_meme_photo_est_celle_d_un_mesurer_avec_le_bas_comme_pied() {
        let (mesures, preparations) = mesures_avec_deux_sommets("a");
        let (sommets, _) = resultats(&mesures);
        let ecart = ecart_accepte(&mesures);
        let (bas, haut) = (hauteur_acceptee(&sommets[0]), hauteur_acceptee(&sommets[1]));
        let incertitude = ecart.incertitude.expect("incertitude de l'écart");
        let quadratique = bas.incertitude.unwrap().hypot(haut.incertitude.unwrap());
        assert!(incertitude < quadratique, "{incertitude} {quadratique}");
        // Même calcul, fait directement.
        let mesure = mesures.courante().unwrap();
        let calage = preparations.calage();
        let t = mesure.calcul.triangulation.as_ref().unwrap();
        let direction = |i: usize| redresse(calage, "a", mesure.saisie.sommets[i].direction);
        let sigma = calage.inclinaison("a").map_or(NON_CALEE, |i| i.sigma);
        let direct = mesurer(
            mesure.visee("a").unwrap().fiche.position,
            direction(1),
            direction(0),
            t.position,
            t.incertitude_relative,
            sigma,
            0.0,
        )
        .expect("mesure directe");
        assert_eq!(Some(incertitude), direct.incertitude);
    }

    #[test]
    fn sur_une_droite_inclinee_l_ecart_est_la_difference_des_longueurs() {
        let (mut mesures, preparations) = mesures_avec_objet_penche(10.0);
        let calage = preparations.calage();
        assert!(mesures.ajouter_sommet());
        assert!(mesures.poser_sommet(calage, "a", 1, BAS));
        mesures.actualiser(&preparations);
        let longueurs = mesures.courante().unwrap().longueurs_des_sommets(calage);
        let ecart = ecart_accepte(&mesures);
        assert!(
            (ecart.valeur - (longueurs[0] - longueurs[1])).abs() < 0.01,
            "{} {longueurs:?}",
            ecart.valeur
        );
        assert!((ecart.valeur - (HAUTEUR - BAS)).abs() < 0.01);
    }

    #[test]
    fn deux_sommets_de_photos_differentes_composent_leurs_incertitudes_en_quadrature() {
        let (mesures, _) = mesures_avec_deux_sommets("b");
        let (sommets, _) = resultats(&mesures);
        let (bas, haut) = (hauteur_acceptee(&sommets[0]), hauteur_acceptee(&sommets[1]));
        let ecart = ecart_accepte(&mesures);
        assert!((ecart.valeur - (haut.valeur - bas.valeur)).abs() < 1e-12);
        let attendu = bas.incertitude.unwrap().hypot(haut.incertitude.unwrap());
        assert_eq!(ecart.incertitude, Some(attendu));
        assert!((ecart.valeur - (HAUTEUR - BAS)).abs() < 0.01);
    }

    #[test]
    fn un_ecart_de_photos_differentes_trop_imprecis_est_refuse() {
        let bas = Hauteur {
            valeur: 1.0,
            incertitude: Some(0.5),
            distance: 10.0,
        };
        let haut = Hauteur {
            valeur: 1.2,
            incertitude: Some(0.5),
            distance: 10.0,
        };
        let valeur = 0.2;
        assert!(matches!(
            ecart_entre_photos(&bas, &haut, valeur),
            Err(ErreurHauteur::TropImprecise { .. })
        ));
        let sans = Hauteur {
            incertitude: None,
            ..haut
        };
        let accepte =
            ecart_entre_photos(&bas, &sans, valeur).expect("sans incertitude, pas de refus");
        assert_eq!(accepte.incertitude, None);
    }

    #[test]
    fn les_sommets_se_numerotent_du_bas_vers_le_haut_quel_que_soit_l_ordre_de_pose() {
        // Le haut est posé d'abord, le bas ensuite.
        let (mesures, _) = mesures_avec_deux_sommets("a");
        let details = mesures.courante().unwrap().details();
        let sommets: Vec<_> = details.iter().map(|d| (d.nom.as_str(), d.sommet)).collect();
        assert_eq!(
            sommets,
            [
                ("Sommet 1", Some(1)),
                ("Sommet 2", Some(0)),
                ("Écart 1–2", None)
            ]
        );
        // Le bas est posé d'abord, puis le curseur en attente passe au-dessus.
        let (mut mesures, preparations, _) = mesures_avec_sommet();
        let calage = preparations.calage();
        assert!(mesures.poser_sommet(calage, "a", 0, BAS));
        assert!(mesures.ajouter_sommet());
        mesures.actualiser(&preparations);
        assert!(mesures.poser_sommet(calage, "a", 1, HAUTEUR));
        mesures.actualiser(&preparations);
        let (calcules, _) = resultats(&mesures);
        let indices: Vec<_> = calcules.iter().map(|s| s.indice).collect();
        assert_eq!(indices, [0, 1]);
        assert!(hauteur_acceptee(&calcules[0]).valeur < hauteur_acceptee(&calcules[1]).valeur);
    }

    #[test]
    fn la_hauteur_permise_garde_les_sommets_poses_entre_leurs_voisins() {
        let poses = [1.0, 3.0, 2.0];
        // Sommet du milieu (2 m, indice 2) : entre 1,05 et 2,95.
        assert!((hauteur_permise(9.0, 2, &poses) - 2.95).abs() < 1e-12);
        assert!((hauteur_permise(0.0, 2, &poses) - 1.05).abs() < 1e-12);
        assert_eq!(hauteur_permise(2.4, 2, &poses), 2.4);
        // Le plus bas : entre le minimum et le voisin du dessus ; le plus haut : jusqu'au maximum.
        assert_eq!(hauteur_permise(-5.0, 0, &poses), SOMMET_MIN);
        assert!((hauteur_permise(9.0, 0, &poses) - 1.95).abs() < 1e-12);
        assert_eq!(hauteur_permise(99.0, 1, &poses), SOMMET_MAX);
        // Un seul sommet : seules les bornes comptent.
        assert_eq!(hauteur_permise(50.0, 0, &[4.0]), SOMMET_MAX);
        assert_eq!(hauteur_permise(-3.0, 0, &[4.0]), SOMMET_MIN);
    }

    #[test]
    fn un_intervalle_vide_laisse_le_sommet_en_place_sans_panique() {
        // Ses voisins sont à 9 cm l'un de l'autre : il n'y a plus de place entre eux pour lui.
        let poses = [1.0, 1.06, 1.09];
        assert_eq!(hauteur_permise(1.5, 1, &poses), 1.06);
        assert_eq!(hauteur_permise(0.2, 1, &poses), 1.06);
    }

    #[test]
    fn le_curseur_en_attente_passe_par_dessus_mais_pas_a_moins_de_5_cm_d_un_sommet_pose() {
        let poses = [1.0, 3.0];
        // Libre : où l'on veut, au-dessus comme au-dessous.
        assert_eq!(hauteur_permise(5.0, 2, &poses), 5.0);
        assert_eq!(hauteur_permise(0.5, 2, &poses), 0.5);
        // Trop près d'un sommet : la place permise la plus proche, de son côté.
        assert!((hauteur_permise(1.02, 2, &poses) - 1.05).abs() < 1e-12);
        assert!((hauteur_permise(0.98, 2, &poses) - 0.95).abs() < 1e-12);
        assert!((hauteur_permise(3.01, 2, &poses) - 3.05).abs() < 1e-12);
        // Entre deux sommets serrés : la place libre la plus proche, hors de l'intervalle.
        let serres = [1.0, 1.08];
        assert!((hauteur_permise(1.05, 2, &serres) - 1.13).abs() < 1e-12);
        assert!((hauteur_permise(1.03, 2, &serres) - 0.95).abs() < 1e-12);
        // Bornes : en bas, la seule place libre est au-dessus du sommet.
        assert!((hauteur_permise(0.0, 2, &[0.05]) - 0.1).abs() < 1e-12);
        assert_eq!(hauteur_permise(99.0, 2, &poses), SOMMET_MAX);
    }

    #[test]
    fn le_curseur_ajoute_attend_a_mi_hauteur_du_plus_bas_sommet() {
        let (mut mesures, preparations, _) = mesures_avec_sommet();
        let calage = preparations.calage();
        let mesure = |m: &Mesures| m.courante().unwrap().hauteur_du_curseur_en_attente(calage);
        // Le premier sommet est posé : plus de curseur en attente, jusqu'à l'ajout.
        assert_eq!(mesure(&mesures), None);
        assert!(mesures.ajouter_sommet());
        let attente = mesure(&mesures).expect("curseur en attente");
        assert!((attente - HAUTEUR / 2.0).abs() < 1e-6, "{attente}");
        // Sans sommet posé, il attend à 2 m.
        let mut vide = Mesures::default();
        let [a, b, _] = photos();
        vide.poser_visee(&a, viser_objet(&a, 0.0));
        vide.poser_visee(&b, viser_objet(&b, 0.0));
        assert_eq!(mesure(&vide), Some(SOMMET_ATTENTE));
    }

    #[test]
    fn le_curseur_en_attente_au_dessous_d_un_sommet_bas_reste_permis() {
        let (mut mesures, preparations, _) = mesures_avec_sommet();
        let calage = preparations.calage();
        mesures.poser_sommet(calage, "a", 0, 0.06);
        mesures.ajouter_sommet();
        let attente = mesures
            .courante()
            .unwrap()
            .hauteur_du_curseur_en_attente(calage)
            .unwrap();
        // La moitié (0,03 m) est sous le minimum et trop près du sommet : la place libre est au-dessus.
        assert!((attente - 0.11).abs() < 1e-6, "{attente}");
    }

    #[test]
    fn ajouter_un_sommet_demande_un_sommet_pose_et_un_seul_curseur_en_attente() {
        let [a, b, _] = photos();
        let preparations = Preparations::default();
        let mut mesures = Mesures::default();
        assert!(!mesures.ajouter_sommet(), "pas de mesure");
        mesures.poser_visee(&a, viser_objet(&a, 0.0));
        mesures.poser_visee(&b, viser_objet(&b, 0.0));
        mesures.actualiser(&preparations);
        assert!(!mesures.ajouter_sommet(), "aucun sommet posé");
        assert!(mesures.poser_sommet(preparations.calage(), "a", 0, HAUTEUR));
        let historique = mesures.historique.nombre();
        assert!(mesures.ajouter_sommet());
        assert!(mesures.courante().unwrap().saisie.ajout);
        assert_eq!(mesures.historique.nombre(), historique + 1);
        assert!(!mesures.ajouter_sommet(), "un curseur attend déjà");
        assert_eq!(
            mesures.historique.nombre(),
            historique + 1,
            "rien de mémorisé"
        );
    }

    #[test]
    fn poser_un_sommet_remplace_ajoute_ou_refuse_selon_l_indice() {
        let (mut mesures, preparations, _) = mesures_avec_sommet();
        let calage = preparations.calage();
        let historique = mesures.historique.nombre();
        // Sans curseur en attente, l'indice du nombre de sommets ne désigne rien ; un indice au-delà non plus.
        assert!(!mesures.poser_sommet(calage, "a", 1, 2.0));
        assert!(!mesures.poser_sommet(calage, "a", 7, 2.0));
        assert!(!mesures.poser_sommet(calage, "c", 0, 2.0), "pas de droite");
        assert_eq!(mesures.historique.nombre(), historique);
        assert_eq!(mesures.courante().unwrap().saisie.sommets.len(), 1);
        // Remplacer le sommet posé.
        assert!(mesures.poser_sommet(calage, "a", 0, 3.0));
        assert_eq!(mesures.courante().unwrap().saisie.sommets.len(), 1);
        // Ajouter : le curseur en attente est consommé.
        mesures.ajouter_sommet();
        assert!(mesures.poser_sommet(calage, "a", 1, 1.0));
        let saisie = &mesures.courante().unwrap().saisie;
        assert_eq!(saisie.sommets.len(), 2);
        assert!(!saisie.ajout);
    }

    #[test]
    fn un_sommet_pose_ne_croise_pas_ses_voisins() {
        let (mut mesures, preparations) = mesures_avec_deux_sommets("a");
        let calage = preparations.calage();
        // Le sommet bas (indice 1, à 1,5 m) monte au plus à 5 cm sous le haut (indice 0, à 4 m).
        assert!(mesures.poser_sommet(calage, "a", 1, 9.0));
        let longueurs = mesures.courante().unwrap().longueurs_des_sommets(calage);
        assert!((longueurs[0] - HAUTEUR).abs() < 1e-6);
        assert!(
            (longueurs[1] - (HAUTEUR - ECART_CURSEURS)).abs() < 1e-6,
            "{longueurs:?}"
        );
    }

    #[test]
    fn supprimer_un_sommet_le_retire_et_s_annule() {
        let (mut mesures, preparations) = mesures_avec_deux_sommets("a");
        let avant = mesures.courante().unwrap().saisie.clone();
        let courante = mesures.indice_courante();
        assert!(mesures.supprimer_sommet(0, 1));
        mesures.actualiser(&preparations);
        let mesure = mesures.courante().unwrap();
        assert_eq!(mesure.saisie.sommets, avant.sommets[..1]);
        assert_eq!(mesure.calcul.sommets.len(), 1);
        assert!(mesure.calcul.ecarts.is_empty());
        assert!(
            mesure.details().is_empty(),
            "un seul sommet : pas de détail"
        );
        assert_eq!(mesures.indice_courante(), courante);
        mesures.annuler();
        assert_eq!(mesures.courante().unwrap().saisie, avant);
        // Un indice qui ne désigne rien, ou une mesure absente.
        let historique = mesures.historique.nombre();
        assert!(!mesures.supprimer_sommet(0, 2));
        assert!(!mesures.supprimer_sommet(5, 0));
        assert_eq!(mesures.historique.nombre(), historique);
    }

    #[test]
    fn supprimer_le_curseur_en_attente_ou_le_dernier_sommet_efface_l_ajout() {
        let (mut mesures, _, _) = mesures_avec_sommet();
        mesures.ajouter_sommet();
        assert!(mesures.supprimer_sommet(0, 1), "le curseur en attente");
        let saisie = &mesures.courante().unwrap().saisie;
        assert_eq!((saisie.sommets.len(), saisie.ajout), (1, false));
        // Le dernier sommet, avec un curseur en attente : l'ajout redevient faux (le premier curseur attend).
        mesures.ajouter_sommet();
        assert!(mesures.supprimer_sommet(0, 0));
        let saisie = &mesures.courante().unwrap().saisie;
        assert_eq!((saisie.sommets.len(), saisie.ajout), (0, false));
        assert!(saisie.curseur_en_attente());
        assert!(!mesures.supprimer_sommet(0, 0), "rien à retirer");
    }

    #[test]
    fn le_pied_est_commun_a_tous_les_sommets() {
        let (mut mesures, preparations) = mesures_avec_deux_sommets("a");
        let calage = preparations.calage();
        assert!(mesures.regler_pied(calage, "a", 0.5));
        mesures.actualiser(&preparations);
        let (sommets, _) = resultats(&mesures);
        assert!((hauteur_acceptee(&sommets[0]).valeur - (BAS - 0.5)).abs() < 0.02);
        assert!((hauteur_acceptee(&sommets[1]).valeur - (HAUTEUR - 0.5)).abs() < 0.02);
        // Le pied monte au plus à 5 cm sous le plus bas : 1,45 m, donc le bas est à 0,05 m.
        assert!(mesures.regler_pied(calage, "a", 1.9));
        mesures.actualiser(&preparations);
        let longueurs = mesures.courante().unwrap().longueurs_des_sommets(calage);
        let bas = longueurs.iter().copied().fold(f64::INFINITY, f64::min);
        assert!((bas - ECART_CURSEURS).abs() < 1e-3, "{longueurs:?}");
    }

    #[test]
    fn pivoter_garde_les_longueurs_de_tous_les_sommets_de_la_photo_et_laisse_les_autres() {
        let (mut mesures, preparations) = mesures_avec_deux_sommets("a");
        let calage = preparations.calage();
        mesures.ajouter_sommet();
        assert!(mesures.poser_sommet(calage, "b", 2, 2.5));
        let avant = mesures.courante().unwrap().saisie.sommets.clone();
        let longueurs = mesures.courante().unwrap().longueurs_des_sommets(calage);
        for axe in [20.0, -30.0] {
            assert!(mesures.incliner_droite(calage, "a", axe, true));
            mesures.actualiser(&preparations);
            let apres = mesures.courante().unwrap().longueurs_des_sommets(calage);
            for (i, (avant, apres)) in longueurs.iter().zip(&apres).enumerate() {
                assert!((avant - apres).abs() < 1e-6, "axe {axe}, sommet {i}");
            }
            assert_eq!(
                mesures.courante().unwrap().saisie.sommets[2],
                avant[2],
                "le sommet de « b » ne bouge pas"
            );
        }
    }

    #[test]
    fn les_details_disent_les_sommets_le_curseur_en_attente_et_les_ecarts() {
        let (mut mesures, preparations, _) = mesures_avec_sommet();
        // Un seul curseur : rien à détailler, et le résumé est la valeur du sommet.
        assert!(mesures.courante().unwrap().details().is_empty());
        assert!(mesures.courante().unwrap().resume().starts_with("4,00 m"));
        // Un sommet posé et un curseur en attente : pas d'écart, le résumé garde la valeur du sommet posé.
        mesures.ajouter_sommet();
        let mesure = mesures.courante().unwrap();
        let details = mesure.details();
        assert_eq!(details.len(), 2);
        assert_eq!(details[0].nom, "Sommet 1");
        assert!(
            details[0].texte.starts_with("4,00 m"),
            "{}",
            details[0].texte
        );
        assert_eq!(details[0].sommet, Some(0));
        assert_eq!(
            details[1],
            Detail {
                nom: "Nouveau sommet".to_owned(),
                texte: "à poser".to_owned(),
                sommet: Some(1),
            }
        );
        assert!(mesure.resume().starts_with("4,00 m"), "{}", mesure.resume());
        // Deux sommets posés : le résumé en donne le nombre, le détail l'écart.
        mesures.poser_sommet(preparations.calage(), "a", 1, BAS);
        mesures.actualiser(&preparations);
        let mesure = mesures.courante().unwrap();
        assert_eq!(mesure.resume(), "2 sommets");
        let details = mesure.details();
        assert_eq!(details.len(), 3);
        assert!(
            details[0].texte.starts_with("1,50 m"),
            "{}",
            details[0].texte
        );
        assert!(
            details[1].texte.starts_with("4,00 m"),
            "{}",
            details[1].texte
        );
        assert_eq!(details[2].nom, "Écart 1–2");
        assert!(
            details[2].texte.starts_with("2,50 m"),
            "{}",
            details[2].texte
        );
        assert_eq!(details[2].sommet, None);
    }

    #[test]
    fn un_ecart_dont_un_sommet_est_refuse_n_a_pas_de_ligne() {
        let (mut mesures, _) = mesures_avec_deux_sommets("a");
        let mesure = &mut mesures.mesures[0];
        mesure.calcul.sommets[0].hauteur = Err(ErreurHauteur::SommetSousLePied);
        mesure.calcul.ecarts[0] = None;
        let details = mesure.details();
        let noms: Vec<_> = details.iter().map(|d| d.nom.as_str()).collect();
        assert_eq!(noms, ["Sommet 1", "Sommet 2"]);
        assert_eq!(
            details[0].texte,
            ErreurHauteur::SommetSousLePied.to_string()
        );
    }

    #[test]
    fn annuler_defait_l_ajout_la_pose_et_la_suppression_d_un_sommet() {
        let (mut mesures, preparations, _) = mesures_avec_sommet();
        let calage = preparations.calage();
        let un_sommet = mesures.courante().unwrap().saisie.clone();
        mesures.ajouter_sommet();
        let en_attente = mesures.courante().unwrap().saisie.clone();
        mesures.poser_sommet(calage, "a", 1, BAS);
        let deux = mesures.courante().unwrap().saisie.clone();
        mesures.supprimer_sommet(0, 0);
        mesures.annuler();
        assert_eq!(mesures.courante().unwrap().saisie, deux);
        mesures.annuler();
        assert_eq!(mesures.courante().unwrap().saisie, en_attente);
        mesures.annuler();
        assert_eq!(mesures.courante().unwrap().saisie, un_sommet);
    }

    #[test]
    fn l_axe_qui_compte_est_le_plus_incline_des_photos_des_sommets() {
        let (mut mesures, preparations) = mesures_avec_deux_sommets("b");
        let calage = preparations.calage();
        mesures.incliner_droite(calage, "a", 4.0, true);
        mesures.incliner_droite(calage, "b", -9.0, true);
        let mesure = mesures.courante().unwrap();
        assert_eq!(mesure.axe_qui_compte("a"), -9.0);
        // Sans sommet posé, c'est la photo affichée.
        mesures.supprimer_sommet(0, 1);
        mesures.supprimer_sommet(0, 0);
        assert_eq!(mesures.courante().unwrap().axe_qui_compte("a"), 4.0);
    }

    #[test]
    fn la_photo_a_ouvrir_est_celle_du_premier_sommet_de_la_saisie() {
        let (mesures, _) = mesures_avec_deux_sommets("b");
        assert_eq!(mesures.courante().unwrap().photo_a_ouvrir(), Some("a"));
    }

    #[test]
    fn la_carte_donne_la_hauteur_du_plus_haut_sommet() {
        let (mesures, preparations) = mesures_avec_deux_sommets("a");
        let dessins = mesures.dessins_carte(preparations.calage());
        let textes: Vec<_> = dessins
            .iter()
            .filter_map(|d| match d {
                DessinCarte::Point { texte, .. } => Some(texte.as_str()),
                DessinCarte::Trait { .. } => None,
            })
            .collect();
        assert_eq!(textes, ["4,00 m"]);
    }

    #[test]
    fn un_geste_sur_le_profil_s_annule_d_un_coup() {
        let regle = |bord: f64| {
            let mut recalage = Recalage::default();
            recalage.bords.droit = Some(bord);
            recalage
        };
        let mut mesures = Mesures::default();
        mesures.recaler_le_profil("a", Recalage::default(), 1);
        assert!(!mesures.peut_annuler(), "rien n'a changé");
        mesures.recaler_le_profil("a", regle(3.1), 1);
        mesures.recaler_le_profil("a", regle(3.2), 1);
        mesures.recaler_le_profil("a", regle(4.0), 2);
        mesures.annuler();
        assert_eq!(mesures.recalages().de("a"), regle(3.2));
        mesures.annuler();
        assert!(mesures.recalages().de("a").est_automatique());
        assert!(!mesures.peut_annuler());
        mesures.refaire();
        assert_eq!(mesures.recalages().de("a"), regle(3.2));
    }

    #[test]
    fn annuler_puis_refaire_rend_l_etat() {
        let [a, b, _] = photos();
        let mut mesures = Mesures::default();
        mesures.poser_visee(&a, viser_objet(&a, 0.0));
        mesures.poser_visee(&b, viser_objet(&b, 0.0));
        let complet = mesures.courante().unwrap().saisie.clone();
        assert!(!mesures.peut_refaire());
        mesures.annuler();
        assert!(mesures.peut_refaire());
        assert_eq!(mesures.courante().unwrap().saisie.visees.len(), 1);
        mesures.refaire();
        assert_eq!(mesures.courante().unwrap().saisie, complet);
        assert!(!mesures.peut_refaire());
        assert!(mesures.peut_annuler());
    }

    #[test]
    fn une_modification_apres_annuler_vide_refaire() {
        let [a, b, _] = photos();
        let mut mesures = Mesures::default();
        mesures.poser_visee(&a, viser_objet(&a, 0.0));
        mesures.annuler();
        assert!(mesures.peut_refaire());
        mesures.poser_visee(&b, viser_objet(&b, 0.0));
        assert!(!mesures.peut_refaire());
    }

    #[test]
    fn tout_effacer_s_annule() {
        let [a, _, _] = photos();
        let mut mesures = Mesures::default();
        assert!(!mesures.peut_tout_effacer());
        mesures.poser_visee(&a, viser_objet(&a, 0.0));
        let avant = mesures.courante().unwrap().saisie.clone();
        assert!(mesures.peut_tout_effacer());
        mesures.tout_effacer();
        assert!(mesures.liste().is_empty());
        assert!(!mesures.peut_tout_effacer());
        mesures.annuler();
        assert_eq!(mesures.courante().unwrap().saisie, avant);
        mesures.refaire();
        assert!(mesures.liste().is_empty());
    }

    fn longueur_de_la_carte() -> MesureCarte {
        MesureCarte {
            nom: String::new(),
            points: Vec::new(),
            resultat: ResultatCarte::Longueur {
                metres: 4.0,
                incertitude: None,
            },
            photo: None,
        }
    }

    fn surface_de_la_carte() -> MesureCarte {
        MesureCarte {
            resultat: ResultatCarte::Surface {
                aire: 6.0,
                perimetre: 12.0,
            },
            ..longueur_de_la_carte()
        }
    }

    #[test]
    fn les_mesures_de_la_carte_sont_nommees_et_comptees_avec_les_hauteurs() {
        let mut mesures = Mesures::default();
        mesures.ajouter_carte(longueur_de_la_carte());
        mesures.ajouter_carte(surface_de_la_carte());
        mesures.ajouter_carte(longueur_de_la_carte());
        let noms: Vec<_> = mesures.cartes().iter().map(|m| m.nom.as_str()).collect();
        assert_eq!(noms, ["Longueur 1", "Surface 1", "Longueur 2"]);
        assert_eq!(mesures.nombre_total(), 3);
        mesures.supprimer_carte(0);
        mesures.ajouter_carte(longueur_de_la_carte());
        assert_eq!(mesures.cartes().last().unwrap().nom, "Longueur 3");
        assert_eq!(mesures.nombre_total(), 3);
    }

    #[test]
    fn tout_effacer_efface_aussi_les_mesures_de_la_carte_et_reste_actif_pour_elles_seules() {
        let mut mesures = Mesures::default();
        assert!(!mesures.peut_tout_effacer());
        mesures.ajouter_carte(longueur_de_la_carte());
        assert!(mesures.liste().is_empty());
        assert!(mesures.peut_tout_effacer());
        mesures.tout_effacer();
        assert_eq!(mesures.nombre_total(), 0);
        assert!(!mesures.peut_tout_effacer());
    }

    #[test]
    fn annuler_et_refaire_rendent_les_mesures_de_la_carte() {
        let [a, _, _] = photos();
        let mut mesures = Mesures::default();
        mesures.poser_visee(&a, viser_objet(&a, 0.0));
        mesures.ajouter_carte(surface_de_la_carte());
        mesures.tout_effacer();
        assert_eq!(mesures.nombre_total(), 0);
        // L'effacement s'annule : hauteur et mesure de la carte reviennent ensemble
        mesures.annuler();
        assert_eq!(mesures.liste().len(), 1);
        assert_eq!(mesures.cartes().len(), 1);
        // Annuler encore défait l'ajout de la mesure de la carte
        mesures.annuler();
        assert!(mesures.cartes().is_empty());
        assert_eq!(mesures.liste().len(), 1);
        mesures.refaire();
        assert_eq!(mesures.cartes().len(), 1);
        mesures.supprimer_carte(0);
        mesures.annuler();
        assert_eq!(mesures.cartes().len(), 1);
    }

    #[test]
    fn hauteur_camera_privilegie_le_profil_puis_rtk_puis_deux_metres() {
        use coeur::precision::{Resultat, Terrain};
        use coeur::sol_vehicule::SourceSol;

        let mut a = Photo {
            sequence: Some("seq".to_owned()),
            ..photo("a", 0.0, 0.0)
        };
        let prep_sans = Preparations::default();
        assert_eq!(hauteur_camera(&prep_sans, &a), HAUTEUR_CAMERA_SUPPOSEE);

        let mut prep_rtk = Preparations::default();
        prep_rtk.donner_position(
            "seq",
            Resultat {
                precision: Some(0.05),
                terrain: Terrain::Connu(SourceSol::LidarHd),
                nombre_photos: 5,
                dispersion: Some(0.02),
                hauteur_camera: Some(2.3),
                motif: String::new(),
                provisoire: false,
            },
        );
        assert_eq!(hauteur_camera(&prep_rtk, &a), 2.3);

        // Position non vérifiée : l'altitude GPS peut être fausse de plusieurs mètres, la hauteur aussi
        let mut prep_non_verifiee = Preparations::default();
        prep_non_verifiee.donner_position(
            "seq",
            Resultat {
                precision: None,
                hauteur_camera: Some(5.4),
                ..prep_rtk.precision(&a).expect("position").clone()
            },
        );
        assert_eq!(
            hauteur_camera(&prep_non_verifiee, &a),
            HAUTEUR_CAMERA_SUPPOSEE
        );
        assert_eq!(hauteur_camera_connue(&prep_non_verifiee, &a), None);

        let profil = &coeur::dessus::profils::profils()[0];
        a.fournisseurs = vec![profil.producteur.clone()];
        a.date = Some(profil.premier_jour.clone());
        a.sequence = profil.sequences.first().cloned();
        assert_eq!(hauteur_camera(&prep_rtk, &a), profil.hauteur);
    }

    #[test]
    fn renommer_hauteur_et_carte_s_annule_et_retablit_le_nom_auto_si_vide() {
        let mut mesures = Mesures::default();
        mesures.nouvelle_mesure();
        mesures.ajouter_mesure();
        assert_eq!(mesures.liste()[0].saisie.nom, "Hauteur 1");

        mesures.renommer(0, "  Panneau bourg  ");
        assert_eq!(mesures.liste()[0].saisie.nom, "Panneau bourg");
        mesures.annuler();
        assert_eq!(mesures.liste()[0].saisie.nom, "Hauteur 1");
        mesures.refaire();
        assert_eq!(mesures.liste()[0].saisie.nom, "Panneau bourg");

        mesures.renommer(0, "   ");
        assert_eq!(mesures.liste()[0].saisie.nom, "Hauteur 1");

        mesures.ajouter_carte(MesureCarte {
            nom: String::new(),
            points: Vec::new(),
            resultat: crate::mesures::mesure_carte::Resultat::Surface {
                aire: 4.0,
                perimetre: 8.0,
            },
            photo: None,
        });
        assert_eq!(mesures.cartes()[0].nom, "Surface 1");
        mesures.renommer_carte(0, "Îlot");
        assert_eq!(mesures.cartes()[0].nom, "Îlot");
        mesures.annuler();
        assert_eq!(mesures.cartes()[0].nom, "Surface 1");
    }
}
