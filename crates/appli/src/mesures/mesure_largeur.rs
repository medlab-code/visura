// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Mesure en largeur (conception : `docs/LARGEUR.md`) : état saisi, gestes, annulation et résultats. Aucun dessin ici.
//!
//! Ce qui est saisi d'une largeur est petit : la photo du dernier réglage, la droite au sol (centre géographique et cap de
//! la route à cet endroit), la direction brute de chaque bord dans cette photo et les décalages en mètres qui en
//! découlent. Une pose ou un relief qui change relit les bords dans la photo affichée (`decalage_du_bord`), sans geste
//! d'annulation. Les largeurs sont tenues par [`Mesures`] : elles s'annulent, se refont et s'effacent avec les hauteurs
//! et les mesures de la carte.
//!
//! Sans largeur en cours, une droite est proposée devant la photo affichée avec les bords de départ du site
//! (`initialEdges`, `src/largeur.js`, sans le profil en travers du terrain). Elle n'entre dans la liste qu'au premier
//! bord déplacé.

use std::sync::Arc;

use coeur::dessus::cadre::{axe_de_la_route, voisines_de_la_vue};
use coeur::dessus::pose::PoseDessus;
use coeur::dessus::terrain::Grille;
use coeur::hauteur::Direction;
use coeur::largeur::{
    DEMI_LONGUEUR, DISTANCE_DE_DEPART, Droite, ECART_MIN_ENTRE_BORDS, PhotoPosee,
    bornes_de_la_distance, cap_de_la_route, directions_du_segment, ecart_a_la_suivante,
};
use coeur::repere::{PointLocal, vers_local};
use geo::geodesie::LonLat;
use interface::theme::nombre;
use services::panoramax::Photo;

use crate::dessus::vue_dessus::{EtatCalage, PhotoCalee};
use crate::mesures::mesure_hauteur::Mesures;
use crate::mesures::valeur_mesuree::ValeurMesuree;

/// Largeur (m) de la route proposée au départ.
const LARGEUR_DE_DEPART: f64 = 6.0;
/// Bords de départ (m) : 65 % à gauche de l'axe de la caméra, 35 % à droite.
const BORD_GAUCHE_DE_DEPART: f64 = -LARGEUR_DE_DEPART * 0.65;
const BORD_DROIT_DE_DEPART: f64 = LARGEUR_DE_DEPART * 0.35;
/// Pas (m) des points de la droite tracée.
pub const PAS_DE_LA_DROITE: f64 = 0.1;
/// En deçà, la droite est tenue pour perpendiculaire à la route (degrés) : l'affichage ne distingue plus 0,0° de cette
/// rotation. Choix de Visura, comme `AXE_NEGLIGEABLE` de la hauteur.
pub const ROTATION_NEGLIGEABLE: f64 = 0.05;
/// Nombre de points qui tracent une largeur faite entre ses deux bords : choix de Visura (la droite est droite sur le
/// sol, ce tracé suit seulement la perspective).
const POINTS_D_UNE_LARGEUR_FAITE: usize = 24;

/// Un des deux bords de la largeur : le gauche est le moins avancé dans le sens des décalages (le plus à gauche).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bord {
    Gauche,
    Droit,
}

impl Bord {
    pub const TOUS: [Bord; 2] = [Bord::Gauche, Bord::Droit];

    fn rang(self) -> usize {
        match self {
            Bord::Gauche => 0,
            Bord::Droit => 1,
        }
    }
}

/// Une largeur mesurée.
#[derive(Clone, Debug)]
pub struct Largeur {
    /// « Largeur 2 ».
    pub nom: String,
    /// Photo du dernier réglage : les directions des bords sont les siennes.
    pub fiche: Photo,
    pub droite: Droite,
    /// Directions brutes des bords gauche et droit dans `fiche` : celles des poignées sur la droite, pas celles du
    /// pointeur, qui peut être un peu à côté de la droite.
    pub directions: [Direction; 2],
    /// Décalages (m) des bords gauche et droit le long de la droite : la valeur est leur écart.
    pub decalages: [f64; 2],
    /// Incertitude (m, deux écarts-types) de la largeur dans `fiche`.
    pub incertitude: f64,
    /// La photo était calée (inclinaison de la route, des verticales ou des raccords) au dernier calcul.
    pub calee: bool,
    /// Pose et relief de `fiche` qui ont servi : s'ils changent, les bords sont relus.
    pub pose: PoseDessus,
    pub maillage: Option<Arc<Grille>>,
}

impl Largeur {
    /// Le relief qui a servi n'est plus là : largeur reprise de la séance précédente, pas encore relue sur sa photo.
    fn sans_son_relief(&self) -> bool {
        self.maillage.is_none() && self.pose.sol_plat.is_none()
    }

    /// Directions du trait entre les deux bords, dans la photo du dernier réglage.
    fn trait_sur_la_photo(&self) -> Vec<Direction> {
        let [gauche, droit] = self.decalages;
        if self.sans_son_relief() {
            let [debut, fin] = self.directions;
            return directions_du_segment(debut, fin, POINTS_D_UNE_LARGEUR_FAITE);
        }
        let vue = PhotoPosee::nouvelle(&self.pose, self.maillage.as_deref());
        (0..=POINTS_D_UNE_LARGEUR_FAITE)
            .map(|i| {
                let t = i as f64 / POINTS_D_UNE_LARGEUR_FAITE as f64;
                vue.direction_du_decalage(&self.droite, gauche + t * (droit - gauche))
            })
            .collect()
    }

    /// La largeur (m) entre les deux bords.
    pub fn valeur(&self) -> f64 {
        self.decalages[1] - self.decalages[0]
    }

    /// « 6,42 m ± 0,38 m » : texte de la liste et du panneau.
    pub fn resume(&self) -> ValeurMesuree {
        ValeurMesuree::en_metres(self.valeur(), self.incertitude)
    }

    /// « 6,42 m » : étiquette de la photo et de la carte (l'incertitude reste dans le panneau et la liste).
    pub fn etiquette(&self) -> String {
        format!("{} m", nombre(self.valeur(), 2))
    }

    /// Extrémités (m) de la droite aux deux bords, sur la carte.
    pub fn bords_sur_la_carte(&self) -> [LonLat; 2] {
        self.decalages.map(|decalage| self.droite.point(decalage))
    }
}

/// Droite proposée devant la photo affichée tant qu'aucun bord n'a été déplacé : elle n'est pas dans la liste.
#[derive(Clone, Debug, PartialEq)]
struct Proposee {
    /// Photo devant laquelle elle est proposée : une autre photo affichée en reçoit une nouvelle.
    photo: String,
    droite: Droite,
    decalages: [f64; 2],
}

/// La photo affichée à cette image : sa fiche, sa pose (si la scène en a une) et l'accélération latérale du véhicule.
struct Affichee {
    fiche: Photo,
    posee: Option<PhotoCalee>,
    acceleration: f64,
}

impl Affichee {
    /// La photo posée, si son calage n'est plus en cours.
    fn prete(&self) -> Option<&PhotoCalee> {
        self.posee
            .as_ref()
            .filter(|posee| posee.etat != EtatCalage::EnCours && posee.photo == self.fiche.id)
    }

    /// Axe de la route à la photo (degrés) ; `None` sans cap.
    fn axe(&self) -> Option<f64> {
        axe_de_la_photo(&self.fiche)
    }

    /// Distance (m), le long de l'axe de la route, de la caméra au centre de la droite.
    fn distance(&self, droite: &Droite) -> Option<f64> {
        let (sin, cos) = self.axe()?.to_radians().sin_cos();
        let local = vers_local(droite.centre, self.fiche.position);
        Some(local.est * sin + local.nord * cos)
    }

    /// Cap de la route (degrés) au centre de la droite, vue de cette photo.
    fn cap_de_la_route(&self, droite: &Droite) -> Option<f64> {
        let distance = self.distance(droite)?.max(0.0);
        Some(cap_de_la_route(
            self.axe()?,
            suivante_en_local(&self.fiche),
            distance,
        ))
    }

    /// Distance (m) de la caméra au centre de la droite permise : butées de [`bornes_de_la_distance`].
    fn bornes(&self) -> std::ops::RangeInclusive<f64> {
        bornes_de_la_distance(ecart_a_la_suivante(suivante_en_local(&self.fiche)))
    }
}

/// Axe de la route à la photo `fiche` (degrés), dans le sens de la vue ; `None` si elle n'a pas de cap.
fn axe_de_la_photo(fiche: &Photo) -> Option<f64> {
    let [derriere, devant] = voisines_de(fiche);
    Some(axe_de_la_route(
        fiche.position,
        derriere,
        devant,
        fiche.cap_de_mesure()?,
    ))
}

/// Photos voisines [derrière, devant] la vue.
fn voisines_de(fiche: &Photo) -> [Option<LonLat>; 2] {
    let [precedente, suivante] =
        [&fiche.precedente, &fiche.suivante].map(|v| v.as_ref().map(|v| v.position));
    match fiche.cap_de_mesure() {
        Some(cap) => voisines_de_la_vue(fiche.position, precedente, suivante, cap),
        None => [precedente, suivante],
    }
}

/// Position de la photo voisine devant la vue, en mètres depuis la photo.
fn suivante_en_local(fiche: &Photo) -> Option<PointLocal> {
    let [_, devant] = voisines_de(fiche);
    devant.map(|voisine| vers_local(voisine, fiche.position))
}

/// Droite proposée devant la photo `fiche`, avec les bords de départ ; `None` sans cap.
fn proposition(fiche: &Photo) -> Option<Proposee> {
    Some(Proposee {
        photo: fiche.id.clone(),
        droite: Droite::devant_la_photo(
            fiche.position,
            axe_de_la_photo(fiche)?,
            suivante_en_local(fiche),
            DISTANCE_DE_DEPART,
        ),
        decalages: [BORD_GAUCHE_DE_DEPART, BORD_DROIT_DE_DEPART],
    })
}

/// Même relief : même maillage (pointeur), ou aucun des deux.
fn meme_relief(a: &Option<Arc<Grille>>, b: &Option<Arc<Grille>>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        _ => false,
    }
}

/// Décalages ramenés dans la droite, le bord `bord` à `decalage`, sans que les bords se croisent : au moins
/// [`ECART_MIN_ENTRE_BORDS`] entre eux (l'autre bord ne bouge pas).
fn decalages_permis(bord: Bord, decalage: f64, decalages: [f64; 2]) -> [f64; 2] {
    let decalage = decalage.clamp(-DEMI_LONGUEUR, DEMI_LONGUEUR);
    match bord {
        Bord::Gauche => [
            decalage.min(decalages[1] - ECART_MIN_ENTRE_BORDS),
            decalages[1],
        ],
        Bord::Droit => [
            decalages[0],
            decalage.max(decalages[0] + ECART_MIN_ENTRE_BORDS),
        ],
    }
}

/// Ce qu'un geste change : la droite et les décalages des bords.
struct Modification {
    droite: Droite,
    decalages: [f64; 2],
    /// Le geste déplace un bord : la largeur entre dans la liste.
    entre_dans_la_liste: bool,
}

/// L'état de l'outil de largeur, tenu par [`Mesures`].
#[derive(Default)]
pub struct EtatLargeur {
    active: bool,
    liste: Vec<Largeur>,
    /// Largeur en cours de réglage, dans la liste ; `None` : la droite proposée l'est.
    courante: Option<usize>,
    proposee: Option<Proposee>,
    affichee: Option<Affichee>,
}

/// Copie de l'état saisi, pour l'annulation et l'enregistrement.
#[derive(Clone)]
pub struct InstantaneLargeur {
    pub(super) liste: Vec<Largeur>,
    courante: Option<usize>,
    proposee: Option<Proposee>,
}

impl InstantaneLargeur {
    /// Des largeurs seules : aucune en cours de réglage, pas de droite proposée.
    pub(super) fn reprise(liste: Vec<Largeur>) -> Self {
        Self {
            liste,
            courante: None,
            proposee: None,
        }
    }
}

impl EtatLargeur {
    pub fn instantane(&self) -> InstantaneLargeur {
        InstantaneLargeur {
            liste: self.liste.clone(),
            courante: self.courante,
            proposee: self.proposee.clone(),
        }
    }

    pub fn restaurer(&mut self, instantane: InstantaneLargeur) {
        self.liste = instantane.liste;
        self.courante = instantane.courante;
        self.proposee = instantane.proposee;
        // L'état rendu peut dater d'une autre photo : sa droite serait hors de vue.
        if let Some(affichee) = self.affichee.take() {
            self.liberer_la_largeur_d_une_autre_photo(&affichee.fiche.id);
            self.affichee = Some(affichee);
        }
    }

    /// Libère la largeur courante si elle n'a pas été réglée sur la photo `photo` ; elle reste dans la liste.
    fn liberer_la_largeur_d_une_autre_photo(&mut self, photo: &str) {
        self.courante = self.courante.filter(|&i| {
            self.liste
                .get(i)
                .is_some_and(|largeur| largeur.fiche.id == photo)
        });
    }

    /// Vide la liste et la droite proposée (l'outil en proposera une autre devant la photo affichée).
    pub fn effacer(&mut self) {
        self.liste.clear();
        self.courante = None;
        self.proposee = None;
    }

    pub fn nombre(&self) -> usize {
        self.liste.len()
    }

    /// Arrête l'outil (la mesure de hauteur vient de se lancer).
    pub fn arreter(&mut self) {
        self.active = false;
    }

    /// Droite et décalages en cours de réglage : ceux de la largeur courante, sinon ceux de la droite proposée.
    fn en_cours(&self) -> Option<(Droite, [f64; 2])> {
        match self.courante.and_then(|i| self.liste.get(i)) {
            Some(largeur) => Some((largeur.droite, largeur.decalages)),
            None => self.proposee.as_ref().map(|p| (p.droite, p.decalages)),
        }
    }

    /// Photo affichée et sa pose, si le calage n'est plus en cours.
    fn prete(&self) -> Option<(&Affichee, &PhotoCalee)> {
        let affichee = self.affichee.as_ref()?;
        Some((affichee, affichee.prete()?))
    }

    fn photo_posee(posee: &PhotoCalee) -> PhotoPosee<'_> {
        PhotoPosee::nouvelle(&posee.pose, posee.maillage.as_deref())
    }

    /// Suit la photo affichée à cette image : la retient, libère la largeur courante si on passe sur une autre photo
    /// (pour proposer une nouvelle droite devant elle tout en gardant la mesure faite dans la liste ; même outil arrêté,
    /// sinon il resterait, une fois relancé, sur une droite hors de vue), et relit les largeurs de cette photo dont la
    /// pose ou le relief ont changé.
    fn suivre(&mut self, fiche: &Photo, posee: Option<PhotoCalee>, acceleration: f64) {
        let photo_changee = self
            .affichee
            .as_ref()
            .is_none_or(|a| a.fiche.id != fiche.id);
        let fiche_changee = self.affichee.as_ref().is_none_or(|a| a.fiche != *fiche);
        let fiche_retenue = match self.affichee.take() {
            Some(a) if !fiche_changee => a.fiche,
            _ => fiche.clone(),
        };
        self.affichee = Some(Affichee {
            fiche: fiche_retenue,
            posee,
            acceleration,
        });
        if photo_changee {
            self.liberer_la_largeur_d_une_autre_photo(&fiche.id);
        }
        let a_jour = self.proposee.as_ref().is_some_and(|p| p.photo == fiche.id);
        if self.active && self.courante.is_none() && !a_jour {
            self.proposee = proposition(fiche);
        }
        self.relire_les_largeurs_de_la_photo();
    }

    /// Relit les bords des largeurs de la photo affichée dont la pose ou le relief ont changé depuis le dernier calcul.
    fn relire_les_largeurs_de_la_photo(&mut self) {
        let Some(affichee) = &self.affichee else {
            return;
        };
        let Some(posee) = affichee.prete() else {
            return;
        };
        let photo = Self::photo_posee(posee);
        for largeur in &mut self.liste {
            let a_jour = largeur.fiche.id == posee.photo
                && largeur.pose == posee.pose
                && meme_relief(&largeur.maillage, &posee.maillage);
            if largeur.fiche.id != posee.photo || a_jour {
                continue;
            }
            let relu = Bord::TOUS.map(|bord| {
                let direction = largeur.directions[bord.rang()];
                photo
                    .decalage_du_bord(&largeur.droite, direction)
                    .unwrap_or_else(|| photo.decalage_de_la_direction(&largeur.droite, direction))
            });
            largeur.decalages = decalages_permis(Bord::Droit, relu[1], [relu[0], relu[1]]);
            largeur.incertitude = photo.incertitude_de_la_largeur(
                &largeur.droite,
                largeur.decalages[0],
                largeur.decalages[1],
                affichee.acceleration,
            );
            largeur.calee = posee.etat == EtatCalage::Calee;
            largeur.pose = posee.pose;
            largeur.maillage = posee.maillage.clone();
        }
    }

    /// Prochain numéro de « Largeur n » : la suite du plus grand.
    fn prochain_nom(&self) -> String {
        crate::mesures::mesure_hauteur::prochain_nom(
            "Largeur",
            self.liste.iter().map(|l| l.nom.as_str()),
        )
    }

    /// Applique le geste, depuis la photo affichée : la largeur courante est rattachée à cette photo (directions des deux
    /// bords relues là où ils y sont dessinés), ou la droite proposée suit, ou une largeur entre dans la liste.
    fn appliquer(&mut self, modification: Modification) {
        let Some((affichee, posee)) = self.prete() else {
            return;
        };
        let photo = Self::photo_posee(posee);
        let Modification {
            droite,
            decalages,
            entre_dans_la_liste,
        } = modification;
        let directions = decalages.map(|decalage| photo.direction_du_decalage(&droite, decalage));
        let nom = match self.courante.and_then(|i| self.liste.get(i)) {
            Some(largeur) => largeur.nom.clone(),
            None => self.prochain_nom(),
        };
        let largeur = Largeur {
            nom,
            fiche: affichee.fiche.clone(),
            droite,
            directions,
            decalages,
            incertitude: photo.incertitude_de_la_largeur(
                &droite,
                decalages[0],
                decalages[1],
                affichee.acceleration,
            ),
            calee: posee.etat == EtatCalage::Calee,
            pose: posee.pose,
            maillage: posee.maillage.clone(),
        };
        match self.courante {
            Some(i) if i < self.liste.len() => self.liste[i] = largeur,
            _ if entre_dans_la_liste => {
                self.liste.push(largeur);
                self.courante = Some(self.liste.len() - 1);
                self.proposee = None;
            }
            _ => {
                self.proposee = Some(Proposee {
                    photo: largeur.fiche.id,
                    droite,
                    decalages,
                });
            }
        }
    }

    // -- Gestes : ce qu'ils changent, sans encore l'appliquer ------------------------------------------------------

    /// Le bord `bord` amené là où le pointeur le montre (direction brute `direction` de la photo affichée) : le point de
    /// la droite le plus proche, plus `ecart` m, les bords restant l'un devant l'autre.
    fn bord_regle(&self, bord: Bord, direction: Direction, ecart: f64) -> Option<Modification> {
        let ((droite, decalages), (_, posee)) = (self.en_cours()?, self.prete()?);
        let lu = Self::photo_posee(posee).decalage_de_la_direction(&droite, direction);
        Some(Modification {
            droite,
            decalages: decalages_permis(bord, lu + ecart, decalages),
            entre_dans_la_liste: true,
        })
    }

    /// Le bord `bord` décalé de `metres` le long de la droite (positif vers les décalages croissants).
    fn bord_decale(&self, bord: Bord, metres: f64) -> Option<Modification> {
        let ((droite, decalages), _) = (self.en_cours()?, self.prete()?);
        Some(Modification {
            droite,
            decalages: decalages_permis(bord, decalages[bord.rang()] + metres, decalages),
            entre_dans_la_liste: true,
        })
    }

    /// La droite `depart` glissée en profondeur : son point à `decalage` m passe sous le pointeur (`direction`) alors qu'il
    /// était sous `saisie` à la prise. La distance reste dans les butées, la rotation par rapport à la route est gardée
    /// (le cap de la route change avec la distance, en virage).
    fn droite_glissee(
        &self,
        depart: Droite,
        decalage: f64,
        (saisie, direction): (Direction, Direction),
    ) -> Option<Modification> {
        let ((_, decalages), (affichee, posee)) = (self.en_cours()?, self.prete()?);
        let photo = Self::photo_posee(posee);
        let avance = photo.avance_vers_la_direction(&depart, decalage, direction)?
            - photo.avance_vers_la_direction(&depart, decalage, saisie)?;
        let rotation = depart.rotation(affichee.cap_de_la_route(&depart)?);
        let avance = avance_permise(affichee, &depart, avance)?;
        let avancee = depart.avancee(avance);
        let droite = avancee.tournee_a(rotation, affichee.cap_de_la_route(&avancee)?, 0.0);
        Some(Modification {
            droite,
            decalages,
            entre_dans_la_liste: false,
        })
    }

    /// La droite tournée pour que sa rotation par rapport à la route, ici, soit `voulue` degrés (bornée à ±45°).
    fn droite_tournee(&self, voulue: f64) -> Option<Modification> {
        let ((droite, decalages), (affichee, _)) = (self.en_cours()?, self.prete()?);
        Some(Modification {
            droite: droite.tournee_a(voulue, affichee.cap_de_la_route(&droite)?, 0.0),
            decalages,
            entre_dans_la_liste: false,
        })
    }
}

/// `avance` (m) le long du cap de `droite`, ramenée pour que sa distance à la caméra reste dans les butées.
fn avance_permise(affichee: &Affichee, droite: &Droite, avance: f64) -> Option<f64> {
    Some(coeur::largeur::avance_permise(
        affichee.distance(droite)?,
        droite.cap,
        affichee.axe()?,
        affichee.bornes(),
        avance,
    ))
}

/// Ce que l'outil montre de la droite en cours dans la photo affichée.
#[derive(Clone)]
pub struct Apercu {
    /// Photo (UUID entier) pour laquelle l'aperçu est calculé.
    pub photo: String,
    /// Directions brutes de la droite de −12 à +12 m, par pas de [`PAS_DE_LA_DROITE`].
    pub droite: Vec<Direction>,
    pub decalages: [f64; 2],
    /// Droite verte (photo calée) ou rouge.
    pub calee: bool,
    /// Largeur (m) si la mesure est dans la liste ; `None` pour la droite proposée.
    pub valeur: Option<f64>,
    /// Longueur (m) d'un pixel de l'image HD le long de la droite, à chaque bord : le pas d'un cran de molette.
    pub metres_par_cran: [f64; 2],
}

/// Une largeur faite, vue de sa photo, discrète.
pub struct Fixe {
    /// Directions brutes de la droite entre les deux bords.
    pub directions: Vec<Direction>,
    pub etiquette: String,
    pub calee: bool,
}

/// Distances de la droite en cours à la photo affichée.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bilan {
    /// Distance (m) de chaque bord à l'axe du véhicule (de la photo affichée), positive à sa droite.
    pub bords: [f64; 2],
    /// Distance (m) de la droite devant la photo, le long de l'axe de la route.
    pub distance: f64,
    /// Rotation (degrés) par rapport à la perpendiculaire à la route, positive dans le sens trigonométrique.
    pub rotation: f64,
}

/// Prise de la droite par le pointeur : la droite à ce moment et le décalage (m) du point saisi.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Prise {
    pub droite: Droite,
    pub decalage: f64,
}

/// Ce que le panneau décrit : la pose et la fiche de la largeur courante, sinon de la photo affichée.
pub struct Description<'a> {
    pub pose: &'a PoseDessus,
    pub fiche: &'a Photo,
    pub calee: bool,
}

impl Mesures {
    // -- État de l'outil -------------------------------------------------------------------------------------------

    pub fn largeur_active(&self) -> bool {
        self.largeur.active
    }

    /// Lance ou arrête l'outil de largeur ; le lancer arrête la mesure de hauteur.
    pub fn definir_largeur_active(&mut self, active: bool) {
        if active {
            self.definir_active(false);
        }
        self.largeur.active = active;
    }

    /// Un des deux outils (hauteur, largeur) est actif.
    pub fn outil_de_photo_actif(&self) -> bool {
        self.active() || self.largeur_active()
    }

    pub fn largeurs(&self) -> &[Largeur] {
        &self.largeur.liste
    }

    pub fn largeur_courante(&self) -> Option<&Largeur> {
        self.largeur.liste.get(self.largeur.courante?)
    }

    pub fn indice_largeur_courante(&self) -> Option<usize> {
        self.largeur.courante
    }

    /// Une droite est en cours de réglage (la proposée, ou celle d'une largeur) : l'outil l'attend.
    #[cfg(test)]
    pub fn droite_en_cours(&self) -> Option<Droite> {
        self.largeur.en_cours().map(|(droite, _)| droite)
    }

    // -- Suivi de la photo affichée --------------------------------------------------------------------------------

    /// À appeler à chaque image avec la photo affichée, sa pose et l'accélération latérale au passage de la photo (voir
    /// `Visura::acceleration_de_la_photo`) : propose une droite, relit les largeurs de la photo dont la pose a changé.
    pub fn suivre_la_photo(&mut self, fiche: &Photo, posee: Option<PhotoCalee>, acceleration: f64) {
        self.largeur.suivre(fiche, posee, acceleration);
    }

    /// Plus de photo affichée : la largeur qu'on y réglait est libérée, et reste dans la liste. Appelé à chaque image
    /// sans photo : une largeur choisie ensuite dans la liste reste courante.
    pub fn oublier_la_photo(&mut self) {
        if self.largeur.affichee.take().is_some() {
            self.largeur.courante = None;
        }
    }

    /// Le calage de la photo affichée n'est pas fini (ou pas commencé) : ni droite ni valeur à montrer. À n'interroger
    /// que pour une photo à 360° munie de son cap, seule à avoir un calage.
    pub fn calage_en_cours(&self) -> bool {
        self.largeur.prete().is_none()
    }

    // -- Gestes ----------------------------------------------------------------------------------------------------

    /// Ouvre un geste : l'état d'avant est gardé pour l'annulation, une seule fois par geste.
    fn commencer_un_geste(&mut self, nouveau_geste: bool) {
        if nouveau_geste {
            self.memoriser();
        }
    }

    fn appliquer_un_geste(&mut self, modification: Option<Modification>, nouveau: bool) -> bool {
        let Some(modification) = modification else {
            return false;
        };
        self.commencer_un_geste(nouveau);
        self.largeur.appliquer(modification);
        true
    }

    /// Règle le bord `bord` là où le pointeur le montre (direction brute `direction` de la photo affichée). La largeur
    /// entre dans la liste au premier bord déplacé ; depuis une autre photo, elle est rattachée à la photo affichée.
    /// `ecart` : celui du bord au pointeur ([`Mesures::ecart_au_pointeur`]), gardé pendant le glisser. `nouveau_geste` :
    /// premier appel d'un glisser (un geste, une annulation). Faux sans droite ou sans calage fini.
    pub fn regler_bord(
        &mut self,
        bord: Bord,
        (direction, ecart): (Direction, f64),
        nouveau_geste: bool,
    ) -> bool {
        let modification = self.largeur.bord_regle(bord, direction, ecart);
        self.appliquer_un_geste(modification, nouveau_geste)
    }

    /// Écart (m, le long de la droite) du bord `bord` au point que montre le pointeur (`direction`).
    pub fn ecart_au_pointeur(&self, bord: Bord, direction: Direction) -> Option<f64> {
        let ((droite, decalages), (_, posee)) = (self.largeur.en_cours()?, self.largeur.prete()?);
        let lu = EtatLargeur::photo_posee(posee).decalage_de_la_direction(&droite, direction);
        Some(decalages[bord.rang()] - lu)
    }

    /// Décale le bord `bord` de `metres` le long de la droite (la molette).
    pub fn decaler_bord(&mut self, bord: Bord, metres: f64, nouveau_geste: bool) -> bool {
        let modification = self.largeur.bord_decale(bord, metres);
        self.appliquer_un_geste(modification, nouveau_geste)
    }

    /// Ce que le pointeur saisit sur la droite en cours quand il montre `direction` : la droite et le décalage du point le
    /// plus proche, pour la glisser en profondeur.
    pub fn saisir_la_droite(&self, direction: Direction) -> Option<Prise> {
        let ((droite, _), (_, posee)) = (self.largeur.en_cours()?, self.largeur.prete()?);
        let decalage = EtatLargeur::photo_posee(posee).decalage_de_la_direction(&droite, direction);
        Some(Prise { droite, decalage })
    }

    /// Glisse la droite en profondeur : son point saisi (`prise`) passe sous le pointeur (`direction`) alors qu'il était
    /// sous `saisie`. Les décalages des bords sont gardés en mètres, leurs directions recalculées.
    pub fn glisser_la_droite(
        &mut self,
        prise: Prise,
        (saisie, direction): (Direction, Direction),
        nouveau_geste: bool,
    ) -> bool {
        let modification =
            self.largeur
                .droite_glissee(prise.droite, prise.decalage, (saisie, direction));
        self.appliquer_un_geste(modification, nouveau_geste)
    }

    /// Rotation (degrés) de la droite en cours par rapport à la perpendiculaire à la route, ici.
    pub fn rotation_de_la_droite(&self) -> Option<f64> {
        let (droite, _) = self.largeur.en_cours()?;
        let affichee = self.largeur.affichee.as_ref()?;
        Some(droite.rotation(affichee.cap_de_la_route(&droite)?))
    }

    /// Tourne la droite pour que sa rotation par rapport à la route soit `voulue` degrés, bornée à ±45° : la valeur est
    /// absolue, le cumul d'un glisser est donc borné lui aussi.
    pub fn tourner_la_droite(&mut self, voulue: f64, nouveau_geste: bool) -> bool {
        let modification = self.largeur.droite_tournee(voulue);
        self.appliquer_un_geste(modification, nouveau_geste)
    }

    /// Remet la droite perpendiculaire à la route. Faux si elle l'est déjà.
    pub fn remettre_perpendiculaire(&mut self) -> bool {
        if self
            .rotation_de_la_droite()
            .is_none_or(|rotation| rotation.abs() < ROTATION_NEGLIGEABLE)
        {
            return false;
        }
        self.tourner_la_droite(0.0, true)
    }

    // -- Liste -----------------------------------------------------------------------------------------------------

    /// Garde la largeur en cours et propose une nouvelle droite devant la photo affichée. Faux s'il n'y a pas de largeur en
    /// cours dans la liste, ou pas de photo avec un cap.
    pub fn nouvelle_largeur(&mut self) -> bool {
        let proposee = self
            .largeur
            .affichee
            .as_ref()
            .and_then(|a| proposition(&a.fiche));
        let (Some(_), Some(proposee)) = (self.largeur.courante, proposee) else {
            return false;
        };
        self.memoriser();
        self.largeur.courante = None;
        self.largeur.proposee = Some(proposee);
        true
    }

    /// Rend la largeur d'indice `indice` courante (ce n'est pas un geste à défaire). La droite proposée est abandonnée.
    pub fn choisir_largeur(&mut self, indice: usize) {
        if indice < self.largeur.liste.len() {
            self.largeur.courante = Some(indice);
            self.largeur.proposee = None;
        }
    }

    /// Supprime la largeur d'indice `indice`. Le geste s'annule.
    pub fn supprimer_largeur(&mut self, indice: usize) {
        if indice >= self.largeur.liste.len() {
            return;
        }
        self.memoriser();
        self.largeur.liste.remove(indice);
        self.largeur.courante = match self.largeur.courante {
            Some(c) if c == indice => None,
            Some(c) if c > indice => Some(c - 1),
            autre => autre,
        };
    }

    /// Renomme la largeur d'indice `indice` (vide : rétablit « Largeur n »). Le geste s'annule.
    pub fn renommer_largeur(&mut self, indice: usize, nouveau: &str) {
        let Some(actuelle) = self.largeur.liste.get(indice) else {
            return;
        };
        let voulu = match nouveau.trim() {
            "" => crate::mesures::mesure_hauteur::prochain_nom(
                "Largeur",
                self.largeur
                    .liste
                    .iter()
                    .enumerate()
                    .filter(|&(i, _)| i != indice)
                    .map(|(_, l)| l.nom.as_str()),
            ),
            texte => texte.to_owned(),
        };
        if voulu == actuelle.nom {
            return;
        }
        self.memoriser();
        self.largeur.liste[indice].nom = voulu;
    }

    // -- Ce que l'interface montre ---------------------------------------------------------------------------------

    /// La droite que montre [`Mesures::apercu`].
    pub fn droite_affichee(&self) -> Option<Droite> {
        self.largeur.prete().filter(|_| self.largeur.active)?;
        self.largeur.en_cours().map(|(droite, _)| droite)
    }

    /// La droite en cours vue de la photo affichée : l'outil est actif, la photo posée et une droite en cours. `largeur_hd` :
    /// pixels de l'image HD pour 360°.
    pub fn apercu(&self, largeur_hd: f64) -> Option<Apercu> {
        if !self.largeur.active {
            return None;
        }
        let ((droite, decalages), (_, posee)) = (self.largeur.en_cours()?, self.largeur.prete()?);
        let photo = EtatLargeur::photo_posee(posee);
        let pas = (2.0 * DEMI_LONGUEUR / PAS_DE_LA_DROITE).round() as usize;
        Some(Apercu {
            photo: posee.photo.clone(),
            droite: (0..=pas)
                .map(|i| {
                    let decalage = -DEMI_LONGUEUR + i as f64 * PAS_DE_LA_DROITE;
                    photo.direction_du_decalage(&droite, decalage)
                })
                .collect(),
            decalages,
            calee: posee.etat == EtatCalage::Calee,
            valeur: self.largeur_courante().map(Largeur::valeur),
            metres_par_cran: decalages.map(|d| photo.metres_par_pixel_hd(&droite, d, largeur_hd)),
        })
    }

    /// Largeurs faites vues de la photo `photo` : toutes celles dont c'est la photo du dernier réglage, sauf la droite en
    /// cours quand l'outil est actif (l'aperçu la montre). Tracées d'après la pose gardée avec elles.
    pub fn fixes_sur(&self, photo: &str) -> Vec<Fixe> {
        let en_cours = self.largeur.courante.filter(|_| self.largeur.active);
        self.largeur
            .liste
            .iter()
            .enumerate()
            .filter(|(i, largeur)| Some(*i) != en_cours && largeur.fiche.id == photo)
            .map(|(_, largeur)| Fixe {
                directions: largeur.trait_sur_la_photo(),
                etiquette: largeur.etiquette(),
                calee: largeur.calee,
            })
            .collect()
    }

    /// Distances de la droite en cours à la photo affichée ; `None` sans droite ou sans cap.
    pub fn bilan(&self) -> Option<Bilan> {
        let ((droite, decalages), affichee) =
            (self.largeur.en_cours()?, self.largeur.affichee.as_ref()?);
        let (sin, cos) = affichee.axe()?.to_radians().sin_cos();
        let lateral = |decalage: f64| {
            let local = vers_local(droite.point(decalage), affichee.fiche.position);
            local.est * cos - local.nord * sin
        };
        Some(Bilan {
            bords: decalages.map(lateral),
            distance: affichee.distance(&droite)?,
            rotation: droite.rotation(affichee.cap_de_la_route(&droite)?),
        })
    }

    /// De quoi décrire la pose du panneau : celle de la largeur courante, sinon celle de la photo affichée.
    pub fn description(&self) -> Option<Description<'_>> {
        if let Some(largeur) = self.largeur_courante() {
            return Some(Description {
                pose: &largeur.pose,
                fiche: &largeur.fiche,
                calee: largeur.calee,
            });
        }
        let affichee = self.largeur.affichee.as_ref()?;
        let posee = affichee.prete()?;
        Some(Description {
            pose: &posee.pose,
            fiche: &affichee.fiche,
            calee: posee.etat == EtatCalage::Calee,
        })
    }

    /// Droite en cours sur toute sa longueur, pour la carte : ses extrémités et sa couleur (verte si calée) ; l'outil doit
    /// être actif.
    pub fn droite_de_la_carte(&self) -> Option<DroiteDeLaCarte> {
        if !self.largeur.active {
            return None;
        }
        let (droite, decalages) = self.largeur.en_cours()?;
        let posee = self.largeur.affichee.as_ref()?.prete();
        Some(DroiteDeLaCarte {
            bords: decalages.map(|d| droite.point(d)),
            calee: posee.is_some_and(|p| p.etat == EtatCalage::Calee),
            proposee: self.largeur.courante.is_none(),
        })
    }
}

/// La droite en cours sur la carte.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DroiteDeLaCarte {
    /// Places des deux poignées.
    pub bords: [geo::geodesie::LonLat; 2],
    pub calee: bool,
    /// Pas encore dans la liste des largeurs.
    pub proposee: bool,
}

/// Photos, poses et mesures d'essai, communes aux tests de la largeur.
#[cfg(test)]
pub(crate) mod essais {
    use coeur::dessus::contour::Contour;
    use coeur::dessus::pose::{OrigineHauteur, OrigineInclinaison, OrigineSigmaSol, SIGMA_ROUTE};
    use geo::geodesie::LonLat;

    use super::*;
    use crate::photo::essais::fiche_a_360;

    const NIVEAU: f64 = 300.0;

    pub(crate) fn position() -> LonLat {
        LonLat {
            lon: 5.04,
            lat: 47.32,
        }
    }

    /// Fiche d'identifiant `id`, au nord de `nord` m de la position de départ, de cap 0°, sans suivante.
    pub(crate) fn fiche(id: &str, nord: f64) -> Photo {
        Photo {
            id: id.to_owned(),
            position: vers_geographique_local(nord),
            ..fiche_a_360(Some(0.0))
        }
    }

    pub(crate) fn vers_geographique_local(nord: f64) -> LonLat {
        coeur::repere::vers_geographique(PointLocal { est: 0.0, nord }, position())
    }

    pub(crate) fn pose_de(fiche: &Photo, hauteur: f64) -> PoseDessus {
        PoseDessus {
            position: fiche.position,
            cap: 0.0,
            hauteur,
            origine_hauteur: OrigineHauteur::Profil,
            hauteur_sigma: 0.04,
            verticale_vraie: [0.0, 0.0, 1.0],
            sigma_inclinaison: SIGMA_ROUTE,
            origine_inclinaison: OrigineInclinaison::Route,
            sol_plat: None,
            niveau_sol: Some(NIVEAU),
            sigma_sol: 0.02,
            origine_sigma_sol: OrigineSigmaSol::LidarHd,
        }
    }

    pub(crate) fn posee(fiche: &Photo, hauteur: f64, etat: EtatCalage) -> PhotoCalee {
        PhotoCalee {
            photo: fiche.id.clone(),
            pose: pose_de(fiche, hauteur),
            maillage: None,
            etat,
            contour: Contour::Ellipse,
        }
    }

    /// Mesures dont l'outil de largeur est actif, sur la photo « a » calée.
    pub(crate) fn mesures_sur(fiche: &Photo) -> Mesures {
        let mut mesures = Mesures::default();
        mesures.definir_largeur_active(true);
        mesures.suivre_la_photo(fiche, Some(posee(fiche, 2.0, EtatCalage::Calee)), 0.0);
        mesures
    }
}

#[cfg(test)]
mod tests {
    use services::panoramax::Voisine;

    use super::essais::{fiche, mesures_sur, pose_de, posee, vers_geographique_local};
    use super::*;

    /// Direction brute du point de la droite en cours à `decalage` m, vu de la photo affichée.
    fn direction_a(mesures: &Mesures, decalage: f64) -> Direction {
        let droite = mesures.droite_en_cours().expect("une droite");
        let posee = mesures
            .largeur
            .affichee
            .as_ref()
            .and_then(|a| a.posee.as_ref())
            .expect("photo posée");
        PhotoPosee::nouvelle(&posee.pose, posee.maillage.as_deref())
            .direction_du_decalage(&droite, decalage)
    }

    fn decalages(mesures: &Mesures) -> [f64; 2] {
        mesures.largeur.en_cours().expect("une droite").1
    }

    fn proche(a: f64, b: f64, tolerance: f64, message: &str) {
        assert!((a - b).abs() <= tolerance, "{message} : {a} contre {b}");
    }

    #[test]
    fn une_droite_est_proposee_devant_la_photo_avec_les_bords_de_depart() {
        let a = fiche("a", 0.0);
        let mesures = mesures_sur(&a);
        assert!(mesures.largeurs().is_empty(), "rien dans la liste");
        assert_eq!(mesures.nombre_total(), 0);
        let droite = mesures.droite_en_cours().expect("droite proposée");
        let devant = vers_local(droite.centre, a.position);
        proche(devant.nord, DISTANCE_DE_DEPART, 1e-6, "5 m devant");
        proche(devant.est, 0.0, 1e-6, "sur l'axe");
        let [gauche, droit] = decalages(&mesures);
        proche(gauche, BORD_GAUCHE_DE_DEPART, 1e-9, "bord gauche");
        proche(droit, BORD_DROIT_DE_DEPART, 1e-9, "bord droit");
        // Sans valeur tant qu'aucun bord n'a bougé
        assert!(mesures.apercu(5760.0).expect("aperçu").valeur.is_none());
    }

    #[test]
    fn la_droite_n_est_pas_proposee_outil_arrete_ni_sans_cap() {
        let a = fiche("a", 0.0);
        let mut mesures = Mesures::default();
        mesures.suivre_la_photo(&a, Some(posee(&a, 2.0, EtatCalage::Calee)), 0.0);
        assert!(mesures.droite_en_cours().is_none());
        let mut sans_cap = Mesures::default();
        sans_cap.definir_largeur_active(true);
        let b = Photo {
            cap: None,
            ..fiche("b", 0.0)
        };
        sans_cap.suivre_la_photo(&b, None, 0.0);
        assert!(sans_cap.droite_en_cours().is_none());
    }

    #[test]
    fn la_droite_proposee_glisse_et_tourne_sans_entrer_dans_la_liste() {
        let a = fiche("a", 0.0);
        let mut mesures = mesures_sur(&a);
        let avant = mesures.droite_en_cours().expect("droite");
        let prise = mesures
            .saisir_la_droite(direction_a(&mesures, 0.0))
            .expect("prise");
        let saisie = direction_a(&mesures, 0.0);
        let plus_loin = PhotoPosee::nouvelle(&pose_de(&a, 2.0), None)
            .direction_du_decalage(&avant.avancee(2.0), 0.0);
        assert!(mesures.glisser_la_droite(prise, (saisie, plus_loin), true));
        let apres = mesures.droite_en_cours().expect("droite");
        let (avant_local, apres_local) = (
            vers_local(avant.centre, a.position),
            vers_local(apres.centre, a.position),
        );
        proche(apres_local.nord - avant_local.nord, 2.0, 2e-3, "avancée");
        assert!(mesures.tourner_la_droite(10.0, true));
        proche(
            mesures.rotation_de_la_droite().expect("rotation"),
            10.0,
            1e-6,
            "rotation",
        );
        assert!(mesures.largeurs().is_empty(), "toujours pas dans la liste");
        assert_eq!(mesures.nombre_total(), 0);
    }

    #[test]
    fn la_largeur_entre_dans_la_liste_au_premier_bord_deplace_en_un_geste() {
        let a = fiche("a", 0.0);
        let mut mesures = mesures_sur(&a);
        let direction = direction_a(&mesures, -4.0);
        assert!(mesures.regler_bord(Bord::Gauche, (direction, 0.0), true));
        assert_eq!(mesures.largeurs().len(), 1);
        assert_eq!(mesures.largeurs()[0].nom, "Largeur 1");
        assert_eq!(mesures.nombre_total(), 1);
        let largeur = mesures.largeur_courante().expect("courante");
        proche(largeur.decalages[0], -4.0, 2e-3, "bord gauche");
        proche(
            largeur.decalages[1],
            BORD_DROIT_DE_DEPART,
            1e-9,
            "bord droit inchangé",
        );
        assert!(largeur.calee);
        assert!(largeur.incertitude > 0.0);
        // Un glisser : les appels suivants ne s'ajoutent pas à l'historique, et un seul annuler défait tout.
        let direction = direction_a(&mesures, -4.5);
        assert!(mesures.regler_bord(Bord::Gauche, (direction, 0.0), false));
        let direction = direction_a(&mesures, -5.0);
        assert!(mesures.regler_bord(Bord::Gauche, (direction, 0.0), false));
        proche(
            mesures.largeurs()[0].decalages[0],
            -5.0,
            2e-3,
            "après le glisser",
        );
        mesures.annuler();
        assert!(mesures.largeurs().is_empty(), "tout le glisser est défait");
        assert!(
            mesures.droite_en_cours().is_some(),
            "la droite est de nouveau proposée"
        );
        assert!(!mesures.peut_annuler());
        mesures.refaire();
        assert_eq!(mesures.largeurs().len(), 1);
        proche(mesures.largeurs()[0].decalages[0], -5.0, 2e-3, "refait");
    }

    #[test]
    fn les_bords_ne_se_croisent_pas_et_restent_dans_la_droite() {
        let a = fiche("a", 0.0);
        let mut mesures = mesures_sur(&a);
        // Le bord gauche poussé au-delà du droit s'arrête à 10 cm de lui.
        let direction = direction_a(&mesures, 6.0);
        mesures.regler_bord(Bord::Gauche, (direction, 0.0), true);
        let [gauche, droit] = mesures.largeurs()[0].decalages;
        proche(droit, BORD_DROIT_DE_DEPART, 1e-9, "droit inchangé");
        proche(gauche, droit - ECART_MIN_ENTRE_BORDS, 1e-9, "gauche arrêté");
        // Le droit poussé en deçà du gauche s'arrête de même.
        let direction = direction_a(&mesures, -9.0);
        mesures.regler_bord(Bord::Droit, (direction, 0.0), true);
        let [gauche, droit] = mesures.largeurs()[0].decalages;
        proche(droit, gauche + ECART_MIN_ENTRE_BORDS, 1e-9, "droit arrêté");
        // Par la molette : plus loin que ±12 m, il s'arrête au bout de la droite.
        mesures.decaler_bord(Bord::Droit, 100.0, true);
        proche(
            mesures.largeurs()[0].decalages[1],
            DEMI_LONGUEUR,
            1e-9,
            "bout",
        );
        mesures.decaler_bord(Bord::Gauche, -100.0, true);
        proche(
            mesures.largeurs()[0].decalages[0],
            -DEMI_LONGUEUR,
            1e-9,
            "bout gauche",
        );
    }

    #[test]
    fn la_molette_decale_le_bord_et_garde_l_autre() {
        let a = fiche("a", 0.0);
        let mut mesures = mesures_sur(&a);
        assert!(mesures.decaler_bord(Bord::Droit, 0.25, true));
        let [gauche, droit] = mesures.largeurs()[0].decalages;
        proche(gauche, BORD_GAUCHE_DE_DEPART, 1e-9, "gauche");
        proche(droit, BORD_DROIT_DE_DEPART + 0.25, 1e-9, "droit");
    }

    #[test]
    fn le_cumul_de_la_rotation_est_borne_a_45_degres() {
        let a = fiche("a", 0.0);
        let mut mesures = mesures_sur(&a);
        for voulue in [20.0, 40.0, 80.0, 200.0] {
            mesures.tourner_la_droite(voulue, false);
        }
        proche(
            mesures.rotation_de_la_droite().expect("rotation"),
            45.0,
            1e-6,
            "borne haute",
        );
        mesures.tourner_la_droite(-300.0, false);
        proche(
            mesures.rotation_de_la_droite().expect("rotation"),
            -45.0,
            1e-6,
            "borne basse",
        );
        assert!(mesures.remettre_perpendiculaire());
        proche(
            mesures.rotation_de_la_droite().expect("rotation"),
            0.0,
            1e-6,
            "remise",
        );
        assert!(!mesures.remettre_perpendiculaire(), "déjà perpendiculaire");
    }

    #[test]
    fn la_profondeur_reste_dans_les_butees() {
        let a = fiche("a", 0.0);
        let mut mesures = mesures_sur(&a);
        let depart = mesures.droite_en_cours().expect("droite");
        let prise = Prise {
            droite: depart,
            decalage: 0.0,
        };
        let saisie = direction_a(&mesures, 0.0);
        // Un pointeur bien au-delà : la droite s'arrête à 11 m (sans suivante), puis à 4,5 m en arrière.
        let loin = PhotoPosee::nouvelle(&pose_de(&a, 2.0), None)
            .direction_du_decalage(&depart.avancee(8.0), 0.0);
        mesures.glisser_la_droite(prise, (saisie, loin), true);
        let droite = mesures.droite_en_cours().expect("droite");
        proche(
            vers_local(droite.centre, a.position).nord,
            11.0,
            1e-6,
            "butée haute",
        );
        let pres = PhotoPosee::nouvelle(&pose_de(&a, 2.0), None)
            .direction_du_decalage(&depart.avancee(-3.0), 0.0);
        mesures.glisser_la_droite(prise, (saisie, pres), false);
        let bilan = mesures.bilan().expect("bilan");
        assert!(bilan.distance >= 4.5 - 1e-6, "{}", bilan.distance);
    }

    #[test]
    fn pas_de_geste_tant_que_le_calage_est_en_cours() {
        let a = fiche("a", 0.0);
        let mut mesures = Mesures::default();
        mesures.definir_largeur_active(true);
        mesures.suivre_la_photo(&a, Some(posee(&a, 2.0, EtatCalage::EnCours)), 0.0);
        assert!(mesures.calage_en_cours());
        let direction = Direction {
            cap: 0.0,
            elevation: -20.0,
        };
        assert!(!mesures.regler_bord(Bord::Gauche, (direction, 0.0), true));
        assert!(!mesures.tourner_la_droite(10.0, true));
        assert!(mesures.apercu(5760.0).is_none());
        assert!(!mesures.peut_annuler(), "aucun geste enregistré");
        mesures.suivre_la_photo(&a, None, 0.0);
        assert!(mesures.calage_en_cours(), "sans scène : en cours aussi");
    }

    #[test]
    fn une_autre_photo_garde_la_droite_au_sol_et_rattache_la_mesure_au_reglage() {
        let a = fiche("a", 0.0);
        let mut mesures = mesures_sur(&a);
        let direction = direction_a(&mesures, -4.0);
        mesures.regler_bord(Bord::Gauche, (direction, 0.0), true);
        let avant = mesures.largeurs()[0].clone();
        // Photo « b » 3 m plus loin : la droite reste à sa place au sol.
        let b = fiche("b", 3.0);
        mesures.suivre_la_photo(&b, Some(posee(&b, 2.0, EtatCalage::Calee)), 0.0);
        mesures.choisir_largeur(0);
        assert_eq!(mesures.largeurs()[0].fiche.id, "a", "pas encore rattachée");
        assert_eq!(mesures.droite_en_cours(), Some(avant.droite));
        let distance_depuis_b = mesures.bilan().expect("bilan").distance;
        proche(distance_depuis_b, 2.0, 1e-3, "5 m depuis a, 2 m depuis b");
        // Règle le bord droit depuis « b » : la mesure passe à « b », le bord gauche garde son décalage.
        let direction = direction_a(&mesures, 2.5);
        mesures.regler_bord(Bord::Droit, (direction, 0.0), true);
        let apres = &mesures.largeurs()[0];
        assert_eq!(apres.fiche.id, "b");
        assert_eq!(mesures.largeurs().len(), 1);
        proche(apres.decalages[0], avant.decalages[0], 1e-9, "gauche gardé");
        proche(apres.decalages[1], 2.5, 2e-3, "droit réglé");
        assert_eq!(apres.droite, avant.droite);
        // Ses directions sont celles de « b », les deux bords relus là où ils y sont dessinés.
        let attendu = PhotoPosee::nouvelle(&pose_de(&b, 2.0), None)
            .direction_du_decalage(&apres.droite, apres.decalages[0]);
        proche(apres.directions[0].cap, attendu.cap, 1e-9, "cap du gauche");
        proche(
            apres.directions[0].elevation,
            attendu.elevation,
            1e-9,
            "élévation du gauche",
        );
        // Un seul annuler rend la mesure à « a ».
        mesures.annuler();
        assert_eq!(mesures.largeurs()[0].fiche.id, "a");
    }

    #[test]
    fn une_pose_qui_change_fait_relire_les_bords_sans_geste_d_annulation() {
        let a = fiche("a", 0.0);
        let mut mesures = mesures_sur(&a);
        let direction = direction_a(&mesures, -4.0);
        mesures.regler_bord(Bord::Gauche, (direction, 0.0), true);
        let direction = direction_a(&mesures, 2.0);
        mesures.regler_bord(Bord::Droit, (direction, 0.0), true);
        let avant = mesures.largeurs()[0].clone();
        mesures.annuler();
        mesures.refaire();
        let annulations = mesures.peut_annuler();
        // La caméra se révèle plus haute de 6 cm : les bords gardés par leur place dans l'image changent de décalage.
        mesures.suivre_la_photo(&a, Some(posee(&a, 2.06, EtatCalage::Calee)), 0.0);
        let apres = &mesures.largeurs()[0];
        assert_eq!(apres.pose.hauteur, 2.06);
        assert!(
            (apres.decalages[1] - avant.decalages[1]).abs() > 1e-4,
            "{:?} contre {:?}",
            apres.decalages,
            avant.decalages
        );
        assert_eq!(
            apres.directions, avant.directions,
            "les directions pointées ne bougent pas"
        );
        assert_eq!(
            mesures.peut_annuler(),
            annulations,
            "pas de geste d'annulation"
        );
        // Même pose à l'image suivante : rien n'est relu.
        let relue = apres.decalages;
        mesures.suivre_la_photo(&a, Some(posee(&a, 2.06, EtatCalage::Calee)), 0.0);
        assert_eq!(mesures.largeurs()[0].decalages, relue);
        // Pose non calée : la largeur n'est plus calée.
        mesures.suivre_la_photo(&a, Some(posee(&a, 2.1, EtatCalage::NonCalee)), 0.0);
        assert!(!mesures.largeurs()[0].calee);
    }

    #[test]
    fn un_pointeur_a_cote_de_la_droite_ne_fausse_pas_la_relecture() {
        let a = fiche("a", 0.0);
        let mut mesures = mesures_sur(&a);
        // Le pointeur est 2° sous la droite : la poignée, elle, reste sur la droite.
        let mut pointeur = direction_a(&mesures, -4.0);
        pointeur.elevation -= 2.0;
        mesures.regler_bord(Bord::Gauche, (pointeur, 0.0), true);
        let avant = mesures.largeurs()[0].decalages;
        // Relecture avec une hauteur de caméra presque identique : le bord ne bouge presque pas.
        let presque = posee(&a, 2.0001, EtatCalage::Calee);
        mesures.suivre_la_photo(&a, Some(presque), 0.0);
        let apres = mesures.largeurs()[0].decalages;
        proche(apres[0], avant[0], 2e-3, "bord gauche");
        proche(apres[1], avant[1], 2e-3, "bord droit");
    }

    #[test]
    fn la_droite_proposee_suit_la_photo_affichee_et_une_largeur_reste_au_sol() {
        let (a, b) = (fiche("a", 0.0), fiche("b", 10.0));
        let devant = |mesures: &Mesures, photo: &Photo| {
            vers_local(
                mesures.droite_en_cours().expect("droite").centre,
                photo.position,
            )
            .nord
        };
        let mut mesures = mesures_sur(&a);
        let aller = |mesures: &mut Mesures, photo: &Photo| {
            mesures.suivre_la_photo(photo, Some(posee(photo, 2.0, EtatCalage::Calee)), 0.0);
        };
        aller(&mut mesures, &b);
        proche(devant(&mesures, &b), DISTANCE_DE_DEPART, 1e-6, "devant b");
        mesures.decaler_bord(Bord::Droit, 0.5, true);
        aller(&mut mesures, &a);
        // En changeant de photo, la largeur de « b » reste enregistrée au sol (15 m devant « a ») et « a » reçoit une nouvelle droite.
        proche(
            vers_local(mesures.largeurs()[0].droite.centre, a.position).nord,
            15.0,
            1e-3,
            "la largeur reste au sol",
        );
        proche(devant(&mesures, &a), DISTANCE_DE_DEPART, 1e-6, "devant a");
        // En reprenant la largeur dans la liste puis en revenant sur « b », elle redevient la largeur en cours.
        mesures.choisir_largeur(0);
        aller(&mut mesures, &b);
        assert!(mesures.largeur_courante().is_some());
        // Annulée depuis « b » : la droite proposée revient devant « b ».
        mesures.annuler();
        aller(&mut mesures, &b);
        proche(
            devant(&mesures, &b),
            DISTANCE_DE_DEPART,
            1e-6,
            "devant b après annulation",
        );
    }

    #[test]
    fn une_photo_non_affichee_garde_son_resultat() {
        let a = fiche("a", 0.0);
        let mut mesures = mesures_sur(&a);
        let direction = direction_a(&mesures, -4.0);
        mesures.regler_bord(Bord::Gauche, (direction, 0.0), true);
        let avant = mesures.largeurs()[0].decalages;
        let b = fiche("b", 3.0);
        mesures.suivre_la_photo(&b, Some(posee(&b, 2.3, EtatCalage::NonCalee)), 0.0);
        assert_eq!(mesures.largeurs()[0].decalages, avant);
        // Pendant que le calage de « a » est en cours, rien n'est relu non plus.
        mesures.suivre_la_photo(&a, Some(posee(&a, 2.3, EtatCalage::EnCours)), 0.0);
        assert_eq!(mesures.largeurs()[0].decalages, avant);
    }

    #[test]
    fn nouvelle_largeur_garde_la_mesure_et_propose_une_droite_devant_la_photo() {
        let a = fiche("a", 0.0);
        let mut mesures = mesures_sur(&a);
        assert!(
            !mesures.nouvelle_largeur(),
            "rien à garder : la droite proposée seule"
        );
        let direction = direction_a(&mesures, -4.0);
        mesures.regler_bord(Bord::Gauche, (direction, 0.0), true);
        let premiere = mesures.largeurs()[0].droite;
        assert!(mesures.nouvelle_largeur());
        assert_eq!(mesures.largeurs().len(), 1, "la première reste");
        assert!(mesures.largeur_courante().is_none());
        let proposee = mesures.droite_en_cours().expect("nouvelle droite");
        assert_eq!(proposee, premiere);
        let direction = direction_a(&mesures, 1.0);
        mesures.regler_bord(Bord::Droit, (direction, 0.0), true);
        assert_eq!(mesures.largeurs().len(), 2);
        assert_eq!(mesures.largeurs()[1].nom, "Largeur 2");
        // Annuler défait la seconde largeur, puis « Nouvelle largeur ».
        mesures.annuler();
        assert_eq!(mesures.largeurs().len(), 1);
        mesures.annuler();
        assert!(
            mesures.largeur_courante().is_some(),
            "la première est de nouveau en cours"
        );
    }

    #[test]
    fn changer_de_photo_propose_une_nouvelle_largeur_et_garde_la_precedente() {
        let a = fiche("a", 0.0);
        let mut mesures = mesures_sur(&a);
        let direction = direction_a(&mesures, -4.0);
        mesures.regler_bord(Bord::Gauche, (direction, 0.0), true);
        let premiere = mesures.largeurs()[0].droite;
        let b = fiche("b", 10.0);
        mesures.suivre_la_photo(&b, Some(posee(&b, 2.0, EtatCalage::Calee)), 0.0);
        assert_eq!(mesures.largeurs().len(), 1, "la première reste");
        assert!(mesures.largeur_courante().is_none());
        let proposee = mesures.droite_en_cours().expect("nouvelle droite");
        assert_ne!(proposee, premiere);
        proche(
            vers_local(proposee.centre, b.position).nord,
            DISTANCE_DE_DEPART,
            1e-6,
            "devant « b »",
        );
        let direction = direction_a(&mesures, 1.0);
        mesures.regler_bord(Bord::Droit, (direction, 0.0), true);
        assert_eq!(mesures.largeurs().len(), 2);
        assert_eq!(mesures.largeurs()[1].nom, "Largeur 2");
    }

    #[test]
    fn changer_de_photo_outil_arrete_libere_aussi_la_largeur() {
        let (a, b) = (fiche("a", 0.0), fiche("b", 500.0));
        // Photo changée directement, ou fermée avant d'en ouvrir une autre.
        for fermer_avant in [false, true] {
            let mut mesures = mesures_sur(&a);
            mesures.decaler_bord(Bord::Droit, 0.5, true);
            mesures.definir_largeur_active(false);
            if fermer_avant {
                mesures.oublier_la_photo();
            }
            mesures.suivre_la_photo(&b, Some(posee(&b, 2.0, EtatCalage::Calee)), 0.0);
            mesures.definir_largeur_active(true);
            mesures.suivre_la_photo(&b, Some(posee(&b, 2.0, EtatCalage::Calee)), 0.0);
            assert_eq!(mesures.largeurs().len(), 1, "la première reste");
            assert!(mesures.largeur_courante().is_none());
            let proposee = mesures.droite_en_cours().expect("nouvelle droite");
            proche(
                vers_local(proposee.centre, b.position).nord,
                DISTANCE_DE_DEPART,
                1e-6,
                "devant « b »",
            );
        }
    }

    #[test]
    fn annuler_apres_un_changement_de_photo_laisse_une_droite_devant_la_photo_affichee() {
        let (a, b) = (fiche("a", 0.0), fiche("b", 500.0));
        // Annulé sur « b », ou sans photo avant d'ouvrir « b ».
        for sans_photo in [false, true] {
            let mut mesures = mesures_sur(&a);
            mesures.decaler_bord(Bord::Droit, 0.5, true);
            mesures.decaler_bord(Bord::Droit, 0.5, true);
            if sans_photo {
                mesures.oublier_la_photo();
            } else {
                mesures.suivre_la_photo(&b, Some(posee(&b, 2.0, EtatCalage::Calee)), 0.0);
            }
            mesures.annuler();
            mesures.suivre_la_photo(&b, Some(posee(&b, 2.0, EtatCalage::Calee)), 0.0);
            proche(
                mesures.largeurs()[0].decalages[1],
                BORD_DROIT_DE_DEPART + 0.5,
                1e-9,
                "second geste défait",
            );
            assert!(mesures.largeur_courante().is_none());
            let proposee = mesures.droite_en_cours().expect("nouvelle droite");
            proche(
                vers_local(proposee.centre, b.position).nord,
                DISTANCE_DE_DEPART,
                1e-6,
                "devant « b »",
            );
        }
    }

    #[test]
    fn arreter_puis_relancer_l_outil_sur_la_meme_photo_garde_la_largeur_en_cours() {
        let a = fiche("a", 0.0);
        let mut mesures = mesures_sur(&a);
        mesures.decaler_bord(Bord::Droit, 0.5, true);
        mesures.definir_largeur_active(false);
        mesures.suivre_la_photo(&a, Some(posee(&a, 2.0, EtatCalage::Calee)), 0.0);
        mesures.definir_largeur_active(true);
        mesures.suivre_la_photo(&a, Some(posee(&a, 2.0, EtatCalage::Calee)), 0.0);
        assert_eq!(mesures.indice_largeur_courante(), Some(0));
    }

    #[test]
    fn fermer_la_photo_libere_la_largeur_et_la_photo_suivante_en_propose_une() {
        let a = fiche("a", 0.0);
        let mut mesures = mesures_sur(&a);
        let direction = direction_a(&mesures, -4.0);
        mesures.regler_bord(Bord::Gauche, (direction, 0.0), true);
        let premiere = mesures.largeurs()[0].droite;
        mesures.oublier_la_photo();
        assert!(mesures.largeur_courante().is_none());
        let b = fiche("b", 10.0);
        mesures.suivre_la_photo(&b, Some(posee(&b, 2.0, EtatCalage::Calee)), 0.0);
        let direction = direction_a(&mesures, 1.0);
        mesures.regler_bord(Bord::Droit, (direction, 0.0), true);
        assert_eq!(mesures.largeurs().len(), 2);
        assert_eq!(mesures.largeurs()[0].droite, premiere, "la première reste");
        // Sans photo, une largeur reprise dans la liste reste courante d'une image à l'autre.
        mesures.oublier_la_photo();
        mesures.choisir_largeur(0);
        mesures.oublier_la_photo();
        assert_eq!(mesures.indice_largeur_courante(), Some(0));
    }

    #[test]
    fn choisir_une_largeur_la_reprend_et_supprimer_s_annule() {
        let a = fiche("a", 0.0);
        let mut mesures = mesures_sur(&a);
        let direction = direction_a(&mesures, -4.0);
        mesures.regler_bord(Bord::Gauche, (direction, 0.0), true);
        mesures.nouvelle_largeur();
        let direction = direction_a(&mesures, 2.0);
        mesures.regler_bord(Bord::Droit, (direction, 0.0), true);
        assert_eq!(mesures.indice_largeur_courante(), Some(1));
        mesures.choisir_largeur(0);
        assert_eq!(mesures.indice_largeur_courante(), Some(0));
        mesures.supprimer_largeur(0);
        assert_eq!(mesures.largeurs().len(), 1);
        assert_eq!(mesures.largeurs()[0].nom, "Largeur 2");
        assert_eq!(mesures.indice_largeur_courante(), None);
        assert!(mesures.droite_en_cours().is_none() || mesures.largeur_courante().is_none());
        mesures.annuler();
        assert_eq!(mesures.largeurs().len(), 2);
        assert_eq!(mesures.largeurs()[0].nom, "Largeur 1");
    }

    #[test]
    fn tout_effacer_et_le_total_comptent_les_largeurs() {
        let a = fiche("a", 0.0);
        let mut mesures = mesures_sur(&a);
        let direction = direction_a(&mesures, -4.0);
        mesures.regler_bord(Bord::Gauche, (direction, 0.0), true);
        assert_eq!(mesures.nombre_total(), 1);
        assert!(mesures.peut_tout_effacer());
        mesures.tout_effacer();
        assert_eq!(mesures.nombre_total(), 0);
        assert!(mesures.largeurs().is_empty());
        mesures.annuler();
        assert_eq!(mesures.largeurs().len(), 1);
        mesures.refaire();
        assert!(mesures.largeurs().is_empty());
    }

    #[test]
    fn la_largeur_et_la_hauteur_s_excluent() {
        let mut mesures = Mesures::default();
        mesures.definir_active(true);
        assert!(mesures.active());
        mesures.definir_largeur_active(true);
        assert!(mesures.largeur_active());
        assert!(!mesures.active(), "lancer la largeur arrête la hauteur");
        mesures.definir_active(true);
        assert!(mesures.active());
        assert!(
            !mesures.largeur_active(),
            "lancer la hauteur arrête la largeur"
        );
        assert!(mesures.outil_de_photo_actif());
    }

    #[test]
    fn le_resume_et_l_etiquette_disent_la_valeur_et_l_incertitude() {
        let a = fiche("a", 0.0);
        let mut mesures = mesures_sur(&a);
        let direction = direction_a(&mesures, -4.0);
        mesures.regler_bord(Bord::Gauche, (direction, 0.0), true);
        let largeur = &mesures.largeurs()[0];
        let valeur = largeur.valeur();
        assert!(largeur.etiquette().ends_with(" m"));
        assert!(!largeur.etiquette().contains('±'));
        assert_eq!(
            largeur.resume().texte(),
            format!(
                "{} m ± {} m",
                nombre(valeur, 2),
                nombre(largeur.incertitude, 2)
            )
        );
    }

    #[test]
    fn le_bilan_donne_les_distances_a_l_axe_du_vehicule() {
        let a = fiche("a", 0.0);
        let mesures = mesures_sur(&a);
        let bilan = mesures.bilan().expect("bilan");
        proche(bilan.bords[0], BORD_GAUCHE_DE_DEPART, 1e-4, "bord gauche");
        proche(bilan.bords[1], BORD_DROIT_DE_DEPART, 1e-4, "bord droit");
        proche(bilan.distance, DISTANCE_DE_DEPART, 1e-4, "distance");
        proche(bilan.rotation, 0.0, 1e-6, "rotation");
    }

    #[test]
    fn l_etat_du_voisin_suivante_donne_les_butees_de_la_distance() {
        let mut a = fiche("a", 0.0);
        a.suivante = Some(Voisine {
            id: "s".to_owned(),
            position: vers_geographique_local(10.0),
        });
        let mut mesures = mesures_sur(&a);
        let depart = mesures.droite_en_cours().expect("droite");
        let prise = Prise {
            droite: depart,
            decalage: 0.0,
        };
        let saisie = direction_a(&mesures, 0.0);
        let loin = PhotoPosee::nouvelle(&pose_de(&a, 2.0), None)
            .direction_du_decalage(&depart.avancee(10.0), 0.0);
        mesures.glisser_la_droite(prise, (saisie, loin), true);
        // 10 m à la suivante + 1 m de recouvrement + 4,5 m : 15,5 m au plus.
        let distance = mesures.bilan().expect("bilan").distance;
        assert!(distance > 11.0 && distance <= 15.5 + 1e-6, "{distance}");
    }

    /// Caméra tournée vers l'arrière du véhicule (Marseille, 2025) : la droite se propose devant la vue, pas dans son dos.
    #[test]
    fn la_droite_est_devant_la_vue_quand_la_camera_regarde_en_arriere() {
        let mut a = fiche("a", 0.0);
        let voisine = |nord| {
            Some(Voisine {
                id: "v".to_owned(),
                position: vers_geographique_local(nord),
            })
        };
        (a.precedente, a.suivante) = (voisine(5.0), voisine(-5.0));
        let droite = mesures_sur(&a).droite_en_cours().expect("droite");
        let centre = vers_local(droite.centre, a.position);
        assert!(centre.nord > 4.0 && centre.est.abs() < 0.01, "{centre:?}");
        assert!(vers_local(droite.point(-3.0), a.position).est < -2.9);
    }

    #[test]
    fn renommer_une_largeur_s_annule_et_se_refait() {
        let a = fiche("a", 0.0);
        let mut mesures = mesures_sur(&a);
        let direction = direction_a(&mesures, -4.0);
        assert!(mesures.regler_bord(Bord::Gauche, (direction, 0.0), true));
        assert_eq!(mesures.largeurs()[0].nom, "Largeur 1");
        mesures.renommer_largeur(0, "Chaussée D974");
        assert_eq!(mesures.largeurs()[0].nom, "Chaussée D974");
        mesures.annuler();
        assert_eq!(mesures.largeurs()[0].nom, "Largeur 1");
        mesures.refaire();
        assert_eq!(mesures.largeurs()[0].nom, "Chaussée D974");
        mesures.renommer_largeur(0, "");
        assert_eq!(mesures.largeurs()[0].nom, "Largeur 1");
    }
}
