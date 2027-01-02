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
pub use coeur::hauteur::{hauteur_du_pied_permise, hauteur_permise};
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
mod tests;
