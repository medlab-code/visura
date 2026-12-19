// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Points de terrain à lire en travers de la route, et terrain lu.
//!
//! Les cinq travers sont lus une seule fois, jusqu'à la plus grande distance de la réglette : changer la distance, les
//! coupes ou un bord ne demande plus rien au réseau.

use crate::repere::PointLocal;
use crate::sol_vehicule::SourceSol;

use super::Cote;
use super::bord::{BOMBEMENT_RECHERCHE, PREMIER_BORD};
use super::long;
use super::route::{AUTRE_CHAUSSEE_PORTEE, Route, droite_a, point_a, projeter, scalaire};

/// Travers lus, en mètres devant la photo.
pub const COUPES: [f64; 5] = [-10.0, -5.0, 0.0, 5.0, 10.0];
/// Plus grande distance examinée de part et d'autre du milieu de la chaussée (m).
pub const ZONE_MAX: f64 = 30.0;
/// Distance entre deux points de terrain (m) : la résolution du MNT LiDAR HD.
pub const PAS: f64 = 0.5;

/// Au-delà du bord type, la rupture de pente est encore cherchée sur cette longueur (m) ; plus loin derrière l'autre
/// chaussée, ces routes étant souvent plus larges que leur type.
const RECHERCHE: f64 = 3.0;
const RECHERCHE_AUTRE_CHAUSSEE: f64 = 6.0;
/// Terrain lu au moins au-delà du bord le plus éloigné (m).
pub(super) const ZONE_MIN: f64 = 1.0;
/// Chaussée assez large pour deux voies (m) : un sommet de bombement est possible près de l'axe.
const LARGEUR_DEUX_VOIES: f64 = 4.0;
/// Autre chaussée : distance entre axes, parallélisme (degrés), et axe bien en travers, pas au bout d'un tronçon (m).
const AUTRE_CHAUSSEE_MIN: f64 = 4.0;
const AUTRE_CHAUSSEE_ANGLE: f64 = 30.0;
const AUTRE_CHAUSSEE_EN_LONG: f64 = 2.0;

/// Point d'où partent les distances d'un travers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origine {
    /// Position de la photo, quand elle est vérifiée.
    Camera,
    /// Axe de la BD TOPO : une hypothèse.
    Axe,
}

/// Moitié d'un travers, de l'origine vers l'extérieur : un point tous les [`PAS`].
#[derive(Clone, Debug, PartialEq)]
pub struct DemiTravers {
    /// Distance devant la photo (m).
    pub le_long: f64,
    pub cote: Cote,
    pub origine: PointLocal,
    /// Vecteur unitaire vers l'extérieur.
    pub vers: PointLocal,
    /// Bord supposé d'après la largeur type (m depuis l'origine).
    pub bord_type: f64,
    /// Axe de l'autre chaussée, si la route en a une de ce côté (m depuis l'origine).
    pub autre_axe: Option<f64>,
    /// Séparateur de chaussée entre les deux chaussées types (début et fin, m depuis l'origine).
    pub(super) separateur_type: Option<(f64, f64)>,
    /// Le bord est cherché jusque-là (m depuis l'origine).
    pub(super) portee_bord: f64,
    /// Axe de la chaussée de la photo (m depuis l'origine, négatif de l'autre côté), `None` sur une voie unique.
    pub(super) axe: Option<f64>,
    nombre: usize,
}

impl DemiTravers {
    /// Point à `distance` mètres de l'origine.
    pub fn point(&self, distance: f64) -> PointLocal {
        PointLocal {
            est: self.origine.est + distance * self.vers.est,
            nord: self.origine.nord + distance * self.vers.nord,
        }
    }

    /// Nombre de points de terrain à lire.
    pub fn nombre(&self) -> usize {
        self.nombre
    }

    /// Distance maximale à laquelle le bord peut se trouver, un bombement prolongeant la recherche.
    fn bord_le_plus_loin(&self) -> f64 {
        let prolongement = self.axe.is_some_and(|axe| axe > 0.0);
        self.portee_bord
            + if prolongement {
                BOMBEMENT_RECHERCHE
            } else {
                0.0
            }
    }

    /// Nombre de points qui servent pour une distance examinée de `zone` mètres depuis le milieu de la chaussée.
    fn points_utiles(&self, zone: f64) -> usize {
        let loin = self.bord_le_plus_loin();
        let portee = (loin + ZONE_MIN).max(zone + loin / 2.0);
        (portee / PAS + 1e-6) as usize + 1
    }
}

/// Ce qu'il faut lire pour le profil en travers d'une photo.
#[derive(Clone, Debug, PartialEq)]
pub struct Lecture {
    pub origine: Origine,
    /// Axe de la chaussée de la photo, en mètres vers la droite de l'origine.
    pub axe: f64,
    pub travers: Vec<DemiTravers>,
    /// Points du terrain à lire le long de la route, pour le profil en long : (distance devant la photo, point).
    pub en_long: Vec<(f64, PointLocal)>,
}

impl Lecture {
    /// Travers de la route, la photo étant à l'origine du repère. Au-delà du bout de la route, pas de travers.
    pub fn preparer(route: &Route, origine: Origine) -> Self {
        let (axe_photo, droite) = route.repere(0.0);
        let axe = match origine {
            Origine::Camera => scalaire(axe_photo, droite),
            Origine::Axe => 0.0,
        };
        let travers = COUPES
            .into_iter()
            .filter(|&le_long| le_long == 0.0 || route.atteint(le_long))
            .flat_map(|le_long| {
                let repere = route.repere(le_long);
                Cote::TOUS.map(|cote| demi_travers(route, axe, le_long, cote, repere))
            })
            .collect();
        let distances = long::distances(route);
        let en_long = distances
            .iter()
            .copied()
            .zip(long::points_a_lire(route, axe))
            .collect();
        Self {
            origine,
            axe,
            travers,
            en_long,
        }
    }

    /// Points de terrain à lire, travers par travers puis en long.
    pub fn points(&self) -> Vec<PointLocal> {
        self.travers
            .iter()
            .flat_map(|t| (0..t.nombre).map(|k| t.point(k as f64 * PAS)))
            .chain(self.en_long.iter().map(|&(_, p)| p))
            .collect()
    }

    /// Altitudes de chaque travers dans la liste de toutes les altitudes lues.
    pub(super) fn par_travers<'a>(
        &'a self,
        altitudes: &'a [Option<f64>],
    ) -> impl Iterator<Item = (&'a DemiTravers, &'a [Option<f64>])> {
        let mut debut = 0;
        self.travers.iter().map(move |t| {
            let fin = debut + t.nombre;
            let lues = altitudes.get(debut..fin).unwrap_or_default();
            debut = fin;
            (t, lues)
        })
    }

    /// Altitudes le long de la route : (distance devant la photo, altitude), dans la queue des altitudes lues,
    /// après tous les travers.
    pub(super) fn altitudes_en_long<'a>(
        &'a self,
        altitudes: &'a [Option<f64>],
    ) -> impl Iterator<Item = (f64, Option<f64>)> + 'a {
        let debut = self.travers.iter().map(|t| t.nombre).sum::<usize>();
        let queue = altitudes.get(debut..).unwrap_or_default();
        self.en_long
            .iter()
            .map(|&(d, _)| d)
            .zip(queue.iter().copied())
    }
}

/// Altitudes lues sous les points d'une [`Lecture`], dans leur ordre.
#[derive(Clone, Debug, PartialEq)]
pub struct Terrain {
    pub lidar_hd: Vec<Option<f64>>,
    /// Lu seulement s'il manque un point en LiDAR HD.
    pub rge_alti: Option<Vec<Option<f64>>>,
}

impl Terrain {
    /// Une seule source pour des altitudes comparées entre elles : le LiDAR HD s'il est complet jusqu'à `zone`, sinon le
    /// RGE ALTI s'il l'est davantage. Un manque plus loin que la distance examinée ne fait pas changer de source.
    pub(super) fn choisir(
        &self,
        lecture: &Lecture,
        zone: f64,
        retenu: impl Fn(&DemiTravers) -> bool,
    ) -> Option<(SourceSol, &[Option<f64>])> {
        let connus = |altitudes: &[Option<f64>]| -> (usize, usize) {
            let mut compte = (0, 0);
            for (travers, lues) in lecture.par_travers(altitudes).filter(|(t, _)| retenu(t)) {
                let utiles = travers.points_utiles(zone).min(travers.nombre);
                compte.0 += lues.iter().take(utiles).flatten().count();
                compte.1 += utiles;
            }
            compte
        };
        let (lidar, demandes) = connus(&self.lidar_hd);
        if lidar < demandes
            && let Some(rge_alti) = &self.rge_alti
            && connus(rge_alti).0 > lidar
        {
            return Some((SourceSol::RgeAlti, rge_alti));
        }
        (lidar > 0).then_some((SourceSol::LidarHd, &self.lidar_hd))
    }
}

/// Altitude à `distance` mètres de l'origine, interpolée entre les deux points voisins.
pub(super) fn altitude_a(altitudes: &[Option<f64>], distance: f64) -> Option<f64> {
    if distance < 0.0 {
        return None;
    }
    let rang = distance / PAS;
    let k = (rang + 1e-9).floor();
    let avant = *altitudes.get(k as usize)?;
    let part = rang - k;
    if part <= 1e-9 {
        return avant;
    }
    let (avant, apres) = (avant?, (*altitudes.get(k as usize + 1)?)?);
    Some(avant + part * (apres - avant))
}

fn demi_travers(
    route: &Route,
    axe: f64,
    le_long: f64,
    cote: Cote,
    (axe_ici, droite): (PointLocal, PointLocal),
) -> DemiTravers {
    let signe = cote.signe();
    let demi_largeur = route.largeur_type / 2.0;
    let bord_chaussee = (demi_largeur + signe * axe).max(PREMIER_BORD);
    // Axe de l'autre chaussée de ce côté, et sa demi-largeur
    let autre = autre_chaussee_en_travers(route, axe_ici, droite)
        .filter(|(decalage, _)| decalage * signe > 0.0)
        .map(|(decalage, demi)| (signe * (decalage + axe), demi));
    let bord_type = autre.map_or(bord_chaussee, |(autre_axe, demi)| autre_axe + demi);
    let recherche = RECHERCHE + autre.map_or(0.0, |_| RECHERCHE_AUTRE_CHAUSSEE);
    let mut travers = DemiTravers {
        le_long,
        cote,
        origine: PointLocal {
            est: axe_ici.est - axe * droite.est,
            nord: axe_ici.nord - axe * droite.nord,
        },
        vers: PointLocal {
            est: signe * droite.est,
            nord: signe * droite.nord,
        },
        bord_type,
        autre_axe: autre.map(|(autre_axe, _)| autre_axe),
        separateur_type: autre
            .map(|(autre_axe, demi)| (bord_chaussee, autre_axe - demi))
            .filter(|(debut, fin)| fin > debut),
        portee_bord: bord_type + recherche,
        axe: (route.largeur_type >= LARGEUR_DEUX_VOIES).then_some(signe * axe),
        nombre: 0,
    };
    travers.nombre = travers.points_utiles(ZONE_MAX);
    travers
}

/// Chaussée parallèle la plus proche sur ce travers : décalage de son axe vers la droite et demi-largeur (m).
fn autre_chaussee_en_travers(
    route: &Route,
    axe: PointLocal,
    droite: PointLocal,
) -> Option<(f64, f64)> {
    let sens = PointLocal {
        est: -droite.nord,
        nord: droite.est,
    };
    route
        .autres_chaussees
        .iter()
        .filter_map(|autre| {
            let (_, s) = projeter(&autre.ligne, axe);
            let point = point_a(&autre.ligne, s);
            let ecart = PointLocal {
                est: point.est - axe.est,
                nord: point.nord - axe.nord,
            };
            // Parallèles : les deux droites ont le même angle entre elles que leurs axes
            let parallele = scalaire(droite_a(&autre.ligne, s), droite).abs()
                >= AUTRE_CHAUSSEE_ANGLE.to_radians().cos();
            let decalage = scalaire(ecart, droite);
            let en_travers = scalaire(ecart, sens).abs() <= AUTRE_CHAUSSEE_EN_LONG;
            let a_portee = (AUTRE_CHAUSSEE_MIN..=AUTRE_CHAUSSEE_PORTEE).contains(&decalage.abs());
            (parallele && en_travers && a_portee).then_some((decalage, autre.largeur / 2.0))
        })
        .min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))
}
