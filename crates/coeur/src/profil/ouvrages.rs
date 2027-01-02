// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Ouvrages du profil en long : ponts de la BD TOPO remplacés par leur tablier, creux comblés (pont absent de la
//! BD TOPO), tunnels ; et ce que le LiDAR donne sous un pont (fond franchi ou surface de l'eau).
//!
//! Porté de `web-measures` (`py/web_chutes.py::_long_profile`, `_bridge_spans`, `_deck`, `_bridged`, `_bottom_under`).
//! Écarts avec le site : le fond regarde l'eau déjà lue autour de la photo (`Lue`), sans seconde requête BD TOPO ; le
//! tablier ne connaît du « rtk » du site que l'altitude du sol sous la photo elle-même (une séquence vérifiée précise
//! n'en apporte qu'une) ; et une culée qui plonge sous la route prolongée est remontée à ce prolongement (le MNT au
//! bord d'un ouvrage peut lire le talus ou l'arrière du tablier au lieu de la route, et faire plonger le tablier).

use crate::repere::PointLocal;

use super::eau::{self, Lue};
use super::route::Route;

/// Marge de part et d'autre d'un pont où le terrain est lu (la culée) : le tablier s'y raccorde.
const MARGE: f64 = 3.0;
/// Longueur d'approche (m) dont la pente prolonge le tablier quand une culée est illisible.
const APPROCHE: f64 = 20.0;
/// Ponts réunis jusqu'à cette distance (m) : tronçons d'un même pont, ou ponts trop proches pour que la culée de l'un, lue à
/// [`MARGE`] m, ne tombe pas sur le fond franchi par l'autre.
const RACCORD: f64 = 2.0 * MARGE;
/// Écart latéral au plus (m) entre la route et un toponyme « Pont » pour qu'il nomme le pont : le toponyme est posé
/// sur la route qui porte, la marge couvre un grand carrefour voisin.
const PORTEE_NOM_DE_PONT: f64 = 40.0;
/// Une route ne plonge pas de plus de DIP_PENTE (20 %) d'un point au suivant : le terrain qui le fait est sous un pont.
const DIP_PENTE: f64 = 0.2;
/// Écart (m) sous le tablier à partir duquel le MNT lit le fond franchi et non le tablier (le bruit du MNT est de
/// l'ordre du décimètre) : c'est lui qui décide si la plateforme du travers se pose sur le tablier.
pub const FOND_SOUS: f64 = 0.5;
/// Tablier : enveloppe haute du terrain par des cordes de DIP_PORTEE m au plus (le fond d'un creux plus large n'est pas
/// un pont) ; gardée là où elle passe à plus de DIP_TOL m du terrain.
const DIP_PORTEE: f64 = 40.0;
const DIP_TOL: f64 = 0.1;

/// Le terrain le long de la route : (distance devant la photo, altitude).
type Points = Vec<(f64, f64)>;

/// Genre d'un ouvrage du profil en long.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Genre {
    /// Pont de la BD TOPO : le profil est son tablier.
    Pont,
    /// Creux du terrain sous la route, comblé par une droite : sans doute un pont absent de la BD TOPO.
    Creux,
    /// Tunnel : route tracée de bout en bout, droite d'une tête à l'autre.
    Tunnel,
}

/// D'où vient l'altitude du tablier d'un pont.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Points classés pont du nuage LiDAR HD : mesurée.
    Nuage,
    /// Altitude du sol sous la caméra d'une photo de la séquence posée dessus, position vérifiée précise : mesurée,
    /// non déduite du terrain.
    Rtk,
    /// Droite entre les deux culées lues.
    Droite,
    /// Une seule culée lue : pente de l'approche prolongée sur le pont.
    Pente,
}

/// Altitudes mesurées d'un tablier.
#[derive(Clone, Debug, PartialEq)]
pub struct Appuis {
    pub source: Source,
    /// (distance devant la photo, altitude), par distance croissante.
    pub points: Vec<(f64, f64)>,
}

/// Écart (m) au plus entre une altitude mesurée et la droite des culées : 1,7 m au plus sur les ponts essayés (long pont
/// bombé). Au-delà, c'est un autre pont, passant au-dessus ou au-dessous.
const ECART_AUX_CULEES: f64 = 3.0;

/// Ce que le LiDAR donne sous un pont.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fond {
    /// Une eau de la BD TOPO passe dessous : le LiDAR y voit la surface de l'eau.
    Eau,
    Sec,
}

/// Ouvrage le long de la route, de `de` à `a` mètres devant la photo.
#[derive(Clone, Debug, PartialEq)]
pub struct Ouvrage {
    pub de: f64,
    pub a: f64,
    pub genre: Genre,
    /// Nom du pont dans la BD TOPO (toponyme de nature « Pont »), s'il y en a un.
    pub nom: Option<String>,
    /// La plateforme du pont (source et altitude à chaque distance) ; `None` pour un creux ou un tunnel.
    pub tablier: Option<Tablier>,
    /// Terrain brut sous un pont (le fond franchi), gardé pour le dessin.
    pub relief: Vec<(f64, f64)>,
    /// Ce que le LiDAR donne sous un pont à tablier.
    pub fond: Option<Fond>,
}

impl Ouvrage {
    /// Étendue du pont le long de la route : celle de la BD TOPO, élargie au creux qu'il enjambe si elle est plus courte.
    pub fn portee(&self) -> (f64, f64) {
        let creux = self.relief.iter().filter(|&&(d, z)| {
            let tablier = self.tablier.as_ref();
            tablier.is_some_and(|t| z < t.niveau(d) - FOND_SOUS)
        });
        creux.fold((self.de, self.a), |(de, a), &(d, _)| (de.min(d), a.max(d)))
    }

    /// Fond franchi sous le pont : le terrain lu dans sa [`portee`](Self::portee).
    pub fn fond_franchi(&self) -> Vec<(f64, f64)> {
        let (de, a) = self.portee();
        let dedans = |&&(d, _): &&(f64, f64)| de <= d && d <= a;
        self.relief.iter().filter(dedans).copied().collect()
    }

    /// Vrai quand le MNT lit ici le fond franchi (un point plonge de [`FOND_SOUS`] m sous le tablier) : la plateforme
    /// des travers couverts se pose alors sur le tablier, au-dessus du terrain. Faux quand le MNT lit le tablier
    /// lui-même : les travers restent mesurés sur le relief, sans plateforme en l'air.
    pub fn fond_lu(&self) -> bool {
        let Some(tablier) = &self.tablier else {
            return false;
        };
        self.relief
            .iter()
            .any(|&(d, z)| z < tablier.niveau(d) - FOND_SOUS)
    }
}

/// Un tablier, posé de `de` à `a` (bords compris, culées à [`MARGE`] m hors du pont) : son altitude à la distance `d`.
#[derive(Clone, Debug, PartialEq)]
pub struct Tablier {
    pub de: f64,
    pub a: f64,
    pub source: Source,
    /// Points d'appui (distance, altitude) : les culées, raccordées en ligne ; prolongé à plat au-delà.
    ancres: Vec<(f64, f64)>,
    /// Pente de l'approche prolongée, pour la source [`Source::Pente`].
    pente: Option<f64>,
}

impl Tablier {
    /// Altitude du tablier à la distance `d` (linéaire entre les ancres, à plat au-delà).
    pub fn niveau(&self, d: f64) -> f64 {
        if let Some(pente) = self.pente {
            let (end, z0) = self.ancres[0];
            return z0 + pente * (d - end);
        }
        let ancres = &self.ancres;
        if d <= ancres[0].0 {
            return ancres[0].1;
        }
        for paire in ancres.windows(2) {
            let [(d0, z0), (d1, z1)] = paire else {
                continue;
            };
            if d <= *d1 {
                if (d1 - d0).abs() <= 1e-12 {
                    return *z0;
                }
                return z0 + (z1 - z0) * (d - d0) / (d1 - d0);
            }
        }
        ancres[ancres.len() - 1].1
    }
}

/// Étendues des ponts de la route [(de, à, nom BD TOPO), d croissant] : tronçons en pont réunis quand ils se touchent ;
/// le nom est celui du toponyme « Pont » posé sur le pont entier, sinon `None`.
pub fn portees_des_ponts(route: &Route) -> Vec<(f64, f64, Option<String>)> {
    let mut reunis: Vec<(f64, f64)> = Vec::new();
    for (lo, hi) in portees(route, |niveau| niveau > 0) {
        match reunis.last_mut() {
            Some(dernier) if lo <= dernier.1 + RACCORD => dernier.1 = dernier.1.max(hi),
            _ => reunis.push((lo, hi)),
        }
    }
    reunis
        .into_iter()
        .map(|(de, a)| (de, a, nom_du_pont(route, de, a)))
        .collect()
}

/// Étendues [(de, à), d croissant] des tronçons d'ouvrage dont le niveau convient, un à un.
fn portees(route: &Route, convient: impl Fn(i32) -> bool) -> Vec<(f64, f64)> {
    let mut portees: Vec<(f64, f64)> = route
        .ouvrages
        .iter()
        .filter(|(niveau, _, _)| convient(*niveau))
        .map(|(_, debut, fin)| {
            let (s0, _) = projeter_de(route, *debut);
            let (s1, _) = projeter_de(route, *fin);
            (s0.min(s1), s0.max(s1))
        })
        .collect();
    portees.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    portees
}

/// Nom du pont posé sur la portée [de, a] : le toponyme « Pont » projeté sur la route dans la portée, au plus près
/// latéralement ; le toponyme est posé sur la route qui porte le pont.
fn nom_du_pont(route: &Route, de: f64, a: f64) -> Option<String> {
    let mut meilleur: Option<(f64, String)> = None;
    for (position, nom) in &route.noms_de_ponts {
        let (s, ecart) = projeter_de(route, *position);
        if ecart > PORTEE_NOM_DE_PONT || s < de || s > a {
            continue;
        }
        if meilleur.as_ref().is_none_or(|(deja, _)| ecart < *deja) {
            meilleur = Some((ecart, nom.clone()));
        }
    }
    meilleur.map(|(_, nom)| nom)
}

/// Spans des tunnels de la route [(de, à), d croissant], sans rassemblement (le site les rend un à un).
pub fn portees_des_tunnels(route: &Route) -> Vec<(f64, f64)> {
    portees(route, |niveau| niveau < 0)
}

/// Distances du terrain à lire en plus de la fenêtre, pour les ponts qui y entrent : à [`MARGE`] m hors de chaque bout
/// et, de là, tous les 10 m sur [`APPROCHE`] m (pente de l'approche si le bout est illisible), hors de ce que la
/// fenêtre lit déjà ; 24 au plus, comme le site.
pub fn lectures_en_plus(route: &Route, fenetre: &[f64]) -> Vec<f64> {
    let (couvert, couvert_a) = match (fenetre.first(), fenetre.last()) {
        (Some(&de), Some(&a)) => (de, a),
        _ => return Vec::new(),
    };
    let mut out: Vec<f64> = Vec::new();
    for (lo, hi, _) in portees_des_ponts(route) {
        if lo > super::long::PORTEE || hi < -super::long::PORTEE {
            continue;
        }
        for (bout, sens) in [(lo - MARGE, -1.0), (hi + MARGE, 1.0)] {
            for k in 0..=(APPROCHE / 10.0) as usize {
                let d = arrondi_cm(bout + sens * 10.0 * k as f64);
                if (couvert..=couvert_a).contains(&d) || out.contains(&d) {
                    continue;
                }
                out.push(d);
            }
        }
        if out.len() >= 24 {
            break;
        }
    }
    out.truncate(24);
    out
}

fn arrondi_cm(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

fn projeter_de(route: &Route, p: PointLocal) -> (f64, f64) {
    let (d, s) = super::route::projeter(&route.ligne, p);
    (s - route.abscisse, d)
}

/// Altitude du terrain à la distance `d` : lue à part pour les ponts (`extra`, à 1 cm près), sinon interpolée entre
/// deux points voisins de la fenêtre — et seulement sur un pas court, pour ne pas franchir un trou de lecture.
pub fn terrain_a(d: f64, points: &[(f64, f64)], extra: &[(f64, f64)]) -> Option<f64> {
    if let Some(&(_, z)) = extra.iter().find(|&&(e, _)| (e - d).abs() < 5e-3) {
        return Some(z);
    }
    for paire in points.windows(2) {
        let (d0, z0) = paire[0];
        let (d1, z1) = paire[1];
        if d0 <= d && d <= d1 {
            return (0.0 < d1 - d0 && d1 - d0 <= 2.0 * super::long::PAS + 1e-6)
                .then(|| z0 + (z1 - z0) * (d - d0) / (d1 - d0));
        }
    }
    None
}

/// Début (m) de l'approche lue pour juger une culée : au-delà des abords de l'ouvrage, que le MNT y perturbe.
const CULEE_DEBUT: f64 = 4.0;
/// Écart (m) au-dessous du prolongement de la route à partir duquel la lecture d'une culée est remplacée par lui.
const CULEE_TOL: f64 = 0.5;

/// La culée au bout d'un pont (`bout`, à [`MARGE`] m hors du pont ; `apres` : bout droit, approche vers les distances
/// croissantes) : la lecture du terrain au bout, sauf si elle est plus basse de plus de [`CULEE_TOL`] que le
/// prolongement de la route lue de [`CULEE_DEBUT`] à [`APPROCHE`] m du bout — alors ce prolongement. Une lecture au
/// seul bout peut tomber sur le talus ou l'arrière du tablier au lieu de la route : le tablier se raccorde à la
/// route, qui ne peut être plus basse que sa propre prolongation ; à l'envers (route qui descend), la lecture du bout
/// est la bonne et reste.
fn culee_au_bout(
    bout: f64,
    apres: bool,
    points: &[(f64, f64)],
    extra: &[(f64, f64)],
) -> Option<f64> {
    let z = terrain_a(bout, points, extra)?;
    let sens = if apres { 1.0 } else { -1.0 };
    let approche: Vec<(f64, f64)> = points
        .iter()
        .chain(extra.iter())
        .filter(|&&(d, _)| (CULEE_DEBUT..=APPROCHE).contains(&(sens * (d - bout))))
        .copied()
        .collect();
    if approche.len() < 3 {
        return Some(z);
    }
    let (prolonge, _) = ajustes(&approche, bout);
    Some(if z < prolonge - CULEE_TOL {
        prolonge
    } else {
        z
    })
}

/// Droite des moindres carrés des points : son altitude à la distance `d` et sa pente (m par m).
fn ajustes(points: &[(f64, f64)], d: f64) -> (f64, f64) {
    if points.is_empty() {
        return (0.0, 0.0);
    }
    let n = points.len() as f64;
    let md = points.iter().map(|&(x, _)| x).sum::<f64>() / n;
    let mz = points.iter().map(|&(_, z)| z).sum::<f64>() / n;
    let sxx: f64 = points.iter().map(|&(x, _)| (x - md) * (x - md)).sum();
    if sxx <= 1e-12 {
        return (mz, 0.0);
    }
    let pente = points
        .iter()
        .map(|&(x, z)| (x - md) * (z - mz))
        .sum::<f64>()
        / sxx;
    (mz + pente * (d - md), pente)
}

/// Tablier du pont (lo, hi) : altitudes mesurées sur lui (`appuis`, jointes aux culées),
/// ou droite entre les deux culées, ou pente de l'approche prolongée ; `None` sans aucun bout lisible.
pub fn tablier(
    lo: f64,
    hi: f64,
    points: &[(f64, f64)],
    extra: &[(f64, f64)],
    appuis: Option<&Appuis>,
) -> Option<Tablier> {
    let za = culee_au_bout(lo - MARGE, false, points, extra);
    let zb = culee_au_bout(hi + MARGE, true, points, extra);
    let culees: Vec<(f64, f64)> = [za.map(|z| (lo - MARGE, z)), zb.map(|z| (hi + MARGE, z))]
        .into_iter()
        .flatten()
        .collect();
    if let Some(appuis) = appuis {
        let mut ancres: Vec<(f64, f64)> = appuis
            .points
            .iter()
            .filter(|&&(d, _)| lo <= d && d <= hi)
            .filter(|&&(d, z)| match culees[..] {
                [(d0, z0), (d1, z1)] => {
                    (z - z0 - (z1 - z0) * (d - d0) / (d1 - d0)).abs() <= ECART_AUX_CULEES
                }
                _ => true,
            })
            .copied()
            .collect();
        if !ancres.is_empty() {
            ancres.extend(&culees);
            ancres.sort_by(|a, b| a.0.total_cmp(&b.0));
            return Some(Tablier {
                de: lo - MARGE,
                a: hi + MARGE,
                source: appuis.source,
                ancres,
                pente: None,
            });
        }
    }
    if let (Some(za), Some(zb)) = (za, zb) {
        return Some(Tablier {
            de: lo - MARGE,
            a: hi + MARGE,
            source: Source::Droite,
            ancres: vec![(lo - MARGE, za), (hi + MARGE, zb)],
            pente: None,
        });
    }
    for (end, z0, way) in [(lo - MARGE, za, 1.0), (hi + MARGE, zb, -1.0)] {
        let Some(z0) = z0 else { continue };
        let proche: Vec<(f64, f64)> = points
            .iter()
            .chain(extra.iter())
            .filter(|&&(d, _)| 0.0 <= -way * (d - end) && -way * (d - end) <= APPROCHE)
            .copied()
            .collect();
        if proche.len() < 3 {
            continue;
        }
        let (_, pente) = ajustes(&proche, end);
        return Some(Tablier {
            de: lo - MARGE,
            a: hi + MARGE,
            source: Source::Pente,
            ancres: vec![(end, z0)],
            pente: Some(pente),
        });
    }
    None
}

/// Ouvrages du profil en long : ponts de la BD TOPO (tablier à la place du fond franchi, le relief gardé à part),
/// creux comblés, tunnels. Rend (points corrigés, ouvrages). `points` : la fenêtre du profil (d croissant) ; `extra` :
/// lectures à part aux culées ; `lue` : l'eau autour de la photo, pour le fond sous les ponts.
pub fn corriger(
    route: &Route,
    points: &[(f64, f64)],
    extra: &[(f64, f64)],
    lue: &Lue,
    appuis: Option<&Appuis>,
) -> (Vec<(f64, f64)>, Vec<Ouvrage>) {
    if points.is_empty() {
        return (points.to_vec(), Vec::new());
    }
    let (premier, dernier) = (points[0].0, points[points.len() - 1].0);
    let mut points = points.to_vec();
    let mut ouvrages: Vec<Ouvrage> = Vec::new();
    let mut sans_tablier: Vec<(f64, f64, Option<String>)> = Vec::new();
    // Ponts de la BD TOPO : le tablier remplace le fond franchi, le relief brut est gardé pour le dessin
    for (lo, hi, nom) in portees_des_ponts(route) {
        if hi < premier || lo > dernier {
            continue;
        }
        let Some(t) = tablier(lo, hi, &points, extra, appuis) else {
            sans_tablier.push((lo, hi, nom));
            continue;
        };
        let relief: Vec<(f64, f64)> = points
            .iter()
            .filter(|&(d, _)| t.de <= *d && *d <= t.a)
            .copied()
            .collect();
        for (d, z) in points.iter_mut() {
            if t.de <= *d && *d <= t.a {
                *z = t.niveau(*d);
            }
        }
        ouvrages.push(Ouvrage {
            de: arrondi(lo),
            a: arrondi(hi),
            genre: Genre::Pont,
            nom,
            tablier: Some(t),
            relief,
            fond: Some(fond_sous(route, lue, lo, hi)),
        });
    }
    // Creux sans pont BD TOPO (ou dont le tablier n'a pas pu être posé) : terrain remplacé par la droite d'une culée
    // à l'autre
    let (points_corriges, creux) = creux_combles(points, &sans_tablier);
    points = points_corriges;
    for (lo, hi) in creux {
        let pont = sans_tablier
            .iter()
            .find(|(b0, b1, _)| *b0 <= hi && *b1 >= lo);
        ouvrages.push(Ouvrage {
            de: arrondi(lo),
            a: arrondi(hi),
            genre: if pont.is_some() {
                Genre::Pont
            } else {
                Genre::Creux
            },
            nom: pont.and_then(|(_, _, nom)| nom.clone()),
            tablier: None,
            relief: Vec::new(),
            fond: None,
        });
    }
    // Tunnels de la route : le terrain y donne le dessus, remplacé par la droite d'une tête à l'autre
    for (lo, hi) in portees_des_tunnels(route) {
        if hi < premier || lo > dernier {
            continue;
        }
        let avant: Vec<(f64, f64)> = points
            .iter()
            .filter(|(d, _)| *d <= lo + 1e-6)
            .copied()
            .collect();
        let apres: Vec<(f64, f64)> = points
            .iter()
            .filter(|(d, _)| *d >= hi - 1e-6)
            .copied()
            .collect();
        match (avant.last(), apres.first()) {
            (Some(&(d0, z0)), Some(&(d1, z1))) => {
                for (d, z) in points.iter_mut() {
                    if d0 < *d && *d < d1 {
                        *z = z0 + (z1 - z0) * (*d - d0) / (d1 - d0);
                    }
                }
            }
            // Tunnel au bout du profil, une seule tête : pas de terrain dessus
            _ => points.retain(|(d, _)| !(lo < *d && *d < hi)),
        }
        ouvrages.push(Ouvrage {
            de: arrondi(lo),
            a: arrondi(hi),
            genre: Genre::Tunnel,
            nom: None,
            tablier: None,
            relief: Vec::new(),
            fond: None,
        });
    }
    ouvrages.sort_by(|a, b| a.de.total_cmp(&b.de));
    (points, ouvrages)
}

/// Profil sans ses creux (le MNT n'a pas les ponts : il donne le fond franchi) : enveloppe haute du terrain par des
/// cordes de [`DIP_PORTEE`] m au plus, creux comblés là où elle passe à plus de [`DIP_TOL`] m au-dessus, gardés s'ils
/// recouvrent un pont sans tablier ou une plongée de plus de [`DIP_PENTE`]. Rend (profil, creux [(de, à)]).
fn creux_combles(
    mut points: Points,
    ponts: &[(f64, f64, Option<String>)],
) -> (Points, Vec<(f64, f64)>) {
    let mut creux: Vec<(f64, f64)> = Vec::new();
    if points.len() < 3 {
        return (points, creux);
    }
    // Plus haute corde au-dessus de chaque point : (altitude, (rang du bord gauche, rang du bord droit))
    let mut haut: Vec<(f64, Option<(usize, usize)>)> =
        points.iter().map(|&(_, z)| (z, None)).collect();
    for i in 0..points.len() {
        let (da, za) = points[i];
        for j in i + 2..points.len() {
            let (db, _) = points[j];
            if db - da > DIP_PORTEE {
                break;
            }
            if (db - da).abs() <= 1e-12 {
                continue;
            }
            let zb = points[j].1;
            for k in i + 1..j {
                let z = za + (zb - za) * (points[k].0 - da) / (db - da);
                if z > haut[k].0 {
                    haut[k] = (z, Some((i, j)));
                }
            }
        }
    }
    fn sur_la_corde(points: &[(f64, f64)], m: usize, a: usize, b: usize) -> bool {
        let ecart = points[b].0 - points[a].0;
        if ecart.abs() <= 1e-12 {
            return true;
        }
        let interp =
            points[a].1 + (points[b].1 - points[a].1) * (points[m].0 - points[a].0) / ecart;
        points[m].1 >= interp - DIP_TOL
    }
    fn plonge(points: &[(f64, f64)], a: usize, b: usize) -> bool {
        (points[b].1 - points[a].1).abs() > DIP_PENTE * (points[b].0 - points[a].0)
    }
    let mut montee = vec![0.0; points.len()];
    for k in 0..points.len() {
        montee[k] = haut[k].0 - points[k].1;
    }
    let mut k = 1;
    while k < points.len() - 1 {
        if montee[k] <= DIP_TOL {
            k += 1;
            continue;
        }
        let coeur = k;
        while k < points.len() - 1 && montee[k] > DIP_TOL {
            k += 1;
        }
        // Creux : la corde la plus haute au-dessus de son point le plus profond, d'une culée (appui) à l'autre
        let Some(creux_profond) = (coeur..k).max_by(|&m, &n| montee[m].total_cmp(&montee[n]))
        else {
            continue;
        };
        let Some((mut a, mut b)) = haut[creux_profond].1 else {
            continue;
        };
        // Appuis rapprochés tant que le point suivant est sur la corde : la route, pas encore le creux
        while a + 1 < creux_profond && sur_la_corde(&points, a + 1, a, b) {
            a += 1;
        }
        while b - 1 > creux_profond && sur_la_corde(&points, b - 1, a, b) {
            b -= 1;
        }
        let (lo, hi) = (points[a].0, points[b].0);
        if ponts.iter().any(|(b0, b1, _)| *b0 <= hi && *b1 >= lo)
            || (a..b).any(|m| plonge(&points, m, m + 1))
        {
            let (da, za) = points[a];
            let (db, zb) = points[b];
            for (d, z) in points.iter_mut().take(b).skip(a + 1) {
                *z = za + (zb - za) * (*d - da) / (db - da);
            }
            for montee_k in montee.iter_mut().take(b).skip(a) {
                *montee_k = 0.0;
            }
            creux.push((lo, hi));
            k = k.max(b);
        }
    }
    // Plongée de plus de DIP_PENTE qui reste : droite du bord jusqu'où le terrain revient au niveau de la route,
    // dans les deux sens (un creux ouvert au bout du profil y est coupé)
    for a_rebours in [false, true] {
        if a_rebours {
            points = points.iter().rev().map(|&(d, z)| (-d, z)).collect();
            creux = creux.iter().map(|&(lo, hi)| (-hi, -lo)).collect();
        }
        let mut k = 0;
        while k + 1 < points.len() {
            let (da, za) = points[k];
            let (db, zb) = points[k + 1];
            if za - zb <= DIP_PENTE * (db - da) {
                k += 1;
                continue;
            }
            let Some(mut j) =
                (k + 2..points.len()).find(|&j| points[j].1 >= za - DIP_PENTE * (points[j].0 - da))
            else {
                points.truncate(k + 1);
                break;
            };
            while j + 1 < points.len()
                && points[j + 1].1 - points[j].1 > DIP_PENTE * (points[j + 1].0 - points[j].0)
            {
                j += 1;
            }
            let (d1, z1) = points[j];
            for (d, z) in points.iter_mut().take(j).skip(k + 1) {
                *z = za + (z1 - za) * (*d - da) / (d1 - da);
            }
            creux.push((da, d1));
            k = j;
        }
        if a_rebours {
            points = points.iter().rev().map(|&(d, z)| (-d, z)).collect();
            creux = creux.iter().map(|&(lo, hi)| (-hi, -lo)).collect();
        }
    }
    (points, creux)
}

/// Ce que le LiDAR donne sous le pont (lo, hi) de la route : de l'eau si un cours d'eau ou une surface d'eau de la
/// BD TOPO (ni souterraine ni fictive) croise la route dessus, sinon du terrain sec.
fn fond_sous(route: &Route, lue: &Lue, lo: f64, hi: f64) -> Fond {
    let steps = (((hi - lo) / 2.0).ceil() as usize).max(1);
    let route_ici: Vec<PointLocal> = (0..=steps)
        .map(|k| {
            let (axe, _) = route.repere(lo + (hi - lo) * k as f64 / steps as f64);
            axe
        })
        .collect();
    for ligne in lue.lignes.iter().filter(|l| eau::garde(l.niveau, l.fictif)) {
        for a in route_ici.windows(2) {
            for b in ligne.ligne.windows(2) {
                if eau::croisement(&a[0], &a[1], AXE_EST, &b[0], &b[1]).is_some() {
                    return Fond::Eau;
                }
            }
        }
    }
    for surface in lue
        .surfaces
        .iter()
        .filter(|s| eau::garde(s.niveau, s.fictif))
    {
        for a in route_ici.windows(2) {
            for anneau in &surface.anneaux {
                for b in anneau.windows(2) {
                    if eau::croisement(&a[0], &a[1], AXE_EST, &b[0], &b[1]).is_some() {
                        return Fond::Eau;
                    }
                }
            }
        }
        if route_ici
            .iter()
            .any(|p| eau::dans_les_anneaux(p, &surface.anneaux))
        {
            return Fond::Eau;
        }
    }
    Fond::Sec
}

/// Au dixième de mètre, comme le site.
fn arrondi(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

const AXE_EST: PointLocal = PointLocal {
    est: 1.0,
    nord: 0.0,
};

#[cfg(test)]
mod tests {
    use super::super::long;
    use super::super::route::Troncon;
    use super::*;
    use crate::repere::PointLocal;

    fn ligne(points: &[(f64, f64)]) -> Vec<PointLocal> {
        points
            .iter()
            .map(|&(est, nord)| PointLocal { est, nord })
            .collect()
    }

    fn troncon(nom: Option<&str>, points: &[(f64, f64)]) -> Troncon {
        Troncon {
            ligne: ligne(points),
            nom: nom.map(str::to_owned),
            rue: None,
            nature: "Route à 1 chaussée".to_owned(),
            importance: "4".to_owned(),
            niveau: 0,
            carrossable: true,
        }
    }

    /// Le pont s'arrête à son étendue dans la BD TOPO, sauf si le creux est plus large ; ses abords n'en sont pas.
    #[test]
    fn la_portee_suit_la_bd_topo_ou_le_creux_s_il_deborde() {
        let pont = |creux: std::ops::RangeInclusive<i32>| Ouvrage {
            de: -5.0,
            a: 5.0,
            genre: Genre::Pont,
            nom: None,
            tablier: Some(Tablier {
                de: -8.0,
                a: 8.0,
                source: Source::Nuage,
                ancres: vec![(-8.0, 100.0), (8.0, 100.0)],
                pente: None,
            }),
            relief: (-8..=8)
                .map(|d| (f64::from(d), if creux.contains(&d) { 97.0 } else { 100.0 }))
                .collect(),
            fond: Some(Fond::Eau),
        };
        assert_eq!(pont(-3..=3).portee(), (-5.0, 5.0));
        assert_eq!(pont(-3..=3).fond_franchi().len(), 11);
        assert_eq!(pont(-3..=7).portee(), (-5.0, 7.0));
    }

    fn pont(nom: &str, points: &[(f64, f64)]) -> Troncon {
        Troncon {
            niveau: 1,
            ..troncon(Some(nom), points)
        }
    }

    fn tunnel(nom: &str, points: &[(f64, f64)]) -> Troncon {
        Troncon {
            niveau: -1,
            ..troncon(Some(nom), points)
        }
    }

    /// Route nord-sud, photo à l'origine, cap au nord.
    fn route(troncons: &[Troncon]) -> Route {
        Route::de_la_photo(troncons, Some(0.0)).unwrap()
    }

    /// Le pont de 20 à 40 m, nommé par un toponyme « Pont » posé à `nord` sur la route (m).
    fn route_nommee(nord: f64, ecart: f64) -> Route {
        let troncons = [
            troncon(Some("D16"), &[(0.0, -10.0), (0.0, 20.0)]),
            pont("D16", &[(0.0, 20.0), (0.0, 40.0)]),
        ];
        let mut r = Route::de_la_photo(&troncons, Some(0.0)).unwrap();
        r.noms_de_ponts = vec![(
            PointLocal { est: ecart, nord },
            "pont de la Vouge".to_owned(),
        )];
        r
    }

    #[test]
    fn le_pont_est_nomme_par_le_toponyme_pose_sur_lui() {
        // Le toponyme posé au milieu du pont nomme l'ouvrage
        let r = route_nommee(30.0, 0.0);
        assert_eq!(
            portees_des_ponts(&r),
            vec![(20.0, 40.0, Some("pont de la Vouge".to_owned()))]
        );
        // Hors de la portée, ou loin latéralement : pas de nom
        let hors = route_nommee(0.0, 0.0);
        assert_eq!(portees_des_ponts(&hors)[0].2, None);
        let loin = route_nommee(30.0, 100.0);
        assert_eq!(portees_des_ponts(&loin)[0].2, None);
    }

    /// Le toponyme tombe dans l'intervalle entre deux tronçons du même pont.
    #[test]
    fn un_pont_en_deux_troncons_est_nomme_par_un_toponyme_pose_entre_eux() {
        let mut r = route(&[
            troncon(Some("D16"), &[(0.0, -10.0), (0.0, 20.0)]),
            pont("D16", &[(0.0, 20.0), (0.0, 30.0)]),
            pont("D16", &[(0.0, 31.5), (0.0, 40.0)]),
        ]);
        r.noms_de_ponts = vec![(
            PointLocal {
                est: 0.0,
                nord: 30.8,
            },
            "pont de la Vouge".to_owned(),
        )];
        assert_eq!(
            portees_des_ponts(&r),
            vec![(20.0, 40.0, Some("pont de la Vouge".to_owned()))]
        );
    }

    /// La fenêtre du profil en long (grille de 2 m bornée par la route), avec son terrain.
    fn fenetre(terrain: impl Fn(f64) -> f64, route: &Route) -> Vec<(f64, f64)> {
        long::distances(route)
            .into_iter()
            .map(|d| (d, terrain(d)))
            .collect()
    }

    fn a_plat(points: &[(f64, f64)], z: f64) -> bool {
        points.iter().all(|&(_, v)| (v - z).abs() < 1e-9)
    }

    #[test]
    fn les_troncons_en_ouvrage_sont_releves_le_long_de_la_route() {
        let r = route(&[
            troncon(Some("D16"), &[(0.0, -10.0), (0.0, 20.0)]),
            pont("D16", &[(0.0, 20.0), (0.0, 30.0)]),
            pont("D16", &[(0.0, 30.0), (0.0, 45.0)]),
            tunnel("D16", &[(0.0, -30.0), (0.0, -10.0)]),
        ]);
        assert_eq!(r.ouvrages.len(), 3);
        assert_eq!(portees_des_ponts(&r), vec![(20.0, 45.0, None)]);
        assert_eq!(portees_des_tunnels(&r), vec![(-30.0, -10.0)]);
        // Ponts séparés par un tronçon au sol de moins de RACCORD : un seul ouvrage
        let r = route(&[
            troncon(Some("D16"), &[(0.0, -10.0), (0.0, 20.0)]),
            pont("D16", &[(0.0, 20.0), (0.0, 30.0)]),
            troncon(Some("D16"), &[(0.0, 30.0), (0.0, 31.0)]),
            pont("D16", &[(0.0, 31.0), (0.0, 45.0)]),
        ]);
        assert_eq!(portees_des_ponts(&r), vec![(20.0, 45.0, None)]);
        // Séparés de plus de RACCORD : deux ponts
        let r = route(&[
            troncon(Some("D16"), &[(0.0, -10.0), (0.0, 20.0)]),
            pont("D16", &[(0.0, 20.0), (0.0, 30.0)]),
            troncon(Some("D16"), &[(0.0, 30.0), (0.0, 37.0)]),
            pont("D16", &[(0.0, 37.0), (0.0, 45.0)]),
        ]);
        assert_eq!(
            portees_des_ponts(&r),
            vec![(20.0, 30.0, None), (37.0, 45.0, None)]
        );
    }

    #[test]
    fn lectures_en_plus_lit_les_culees_puis_l_approche() {
        let r = route(&[
            troncon(Some("D16"), &[(0.0, -10.0), (0.0, 20.0)]),
            pont("D16", &[(0.0, 20.0), (0.0, 40.0)]),
        ]);
        // La culée gauche (17 m) est dans la fenêtre, la droite (43 m) est lue à part, puis l'approche
        assert_eq!(
            lectures_en_plus(&r, &long::distances(&r)),
            vec![43.0, 53.0, 63.0]
        );
    }

    #[test]
    fn terrain_a_interpole_sur_un_pas_court_et_refuse_les_trous() {
        let points = vec![(0.0, 100.0), (2.0, 100.0), (10.0, 90.0)];
        let extra = vec![(4.0, 95.0), (12.0, 88.0)];
        assert_eq!(terrain_a(4.0, &points, &extra), Some(95.0));
        assert_eq!(terrain_a(4.001, &points, &extra), Some(95.0));
        assert_eq!(terrain_a(1.0, &points, &extra), Some(100.0));
        // Trou de lecture de 8 m entre 2 et 10 : l'interpolation est refusée, même au point exact
        // d'après (le site n'interpole jamais), comme au-delà du dernier point
        assert_eq!(terrain_a(5.0, &points, &extra), None);
        assert_eq!(terrain_a(9.0, &points, &extra), None);
        assert_eq!(terrain_a(10.0, &points, &extra), None);
        assert_eq!(terrain_a(43.0, &points, &extra), None);
    }

    fn rtk(altitude: f64) -> Appuis {
        Appuis {
            source: Source::Rtk,
            points: vec![(0.0, altitude)],
        }
    }

    /// La photo est posée sur le pont : son altitude RTK (sol sous la caméra) pose le tablier, raccordée aux culées.
    #[test]
    fn tablier_pose_par_l_altitude_rtk_du_sol_sous_la_photo() {
        // Culées lues à 0.0 des deux côtés : la droite des culées passerait à plat
        let points: Vec<(f64, f64)> = (-12..=45).map(|k| (k as f64, 0.0)).collect();
        let t = tablier(-8.0, 8.0, &points, &[], Some(&rtk(0.5))).unwrap();
        assert_eq!(t.source, Source::Rtk);
        assert_eq!((t.de, t.a), (-11.0, 11.0));
        // L'altitude mesurée commande sous la photo, les culées la raccordent
        assert_eq!(t.niveau(0.0), 0.5);
        assert_eq!(t.niveau(-11.0), 0.0);
        // Sans point, ou posé hors du pont, on reste sur la droite des culées
        assert_eq!(
            tablier(-8.0, 8.0, &points, &[], None).unwrap().source,
            Source::Droite
        );
        assert_eq!(
            tablier(20.0, 40.0, &points, &[], Some(&rtk(0.5)))
                .unwrap()
                .source,
            Source::Droite
        );
    }

    #[test]
    fn tablier_droite_entre_les_culees_ou_pente_de_l_approche() {
        let points: Vec<(f64, f64)> = (-5..=20).map(|k| (k as f64 * 2.0, 100.0)).collect();
        // Les deux culées lues : droite entre elles, à plat au-delà
        let t = tablier(20.0, 40.0, &points, &[(43.0, 104.0)], None).unwrap();
        assert_eq!(t.source, Source::Droite);
        assert_eq!(t.niveau(17.0), 100.0);
        assert_eq!(t.niveau(30.0), 102.0);
        assert_eq!(t.niveau(43.0), 104.0);
        assert_eq!(t.niveau(50.0), 104.0);
        assert_eq!(t.niveau(10.0), 100.0);
        // Culée de droite illisible : pente de l'approche gauche prolongée sur le pont
        let pente: Vec<(f64, f64)> = (-5..=20)
            .map(|k| (k as f64 * 2.0, 100.0 + k as f64 * 2.0))
            .collect();
        let t = tablier(20.0, 40.0, &pente, &[], None).unwrap();
        assert_eq!(t.source, Source::Pente);
        assert_eq!(t.niveau(17.0), 117.0);
        assert_eq!(t.niveau(20.0), 120.0);
        assert_eq!(t.niveau(43.0), 143.0);
    }

    /// Route à plat à 100, talus lu à 90 le long des deux culées d'un pont de −20 à 20 (le MNT y est perturbé par
    /// l'ouvrage), fond franchi à 80 dessous.
    fn scene_talus() -> Vec<(f64, f64)> {
        (-20..=20)
            .map(|k| {
                let d = k as f64 * 2.0;
                let z = if d.abs() <= 20.0 {
                    80.0
                } else if d.abs() <= 24.0 {
                    90.0
                } else {
                    100.0
                };
                (d, z)
            })
            .collect()
    }

    /// La culée lue au seul bord du pont tomberait sur le talus : le tablier RTK se raccorde à la route, plus haut,
    /// prolongée depuis son approche (photo 8b2c8422-3467-4b43-bce8-067916b9487c : le tablier plongeait à droite).
    #[test]
    fn le_tablier_rtk_se_raccorde_a_la_route_et_pas_au_talus_de_la_culee() {
        let points = scene_talus();
        let t = tablier(-20.0, 20.0, &points, &[], Some(&rtk(100.0))).unwrap();
        assert_eq!(t.source, Source::Rtk);
        assert_eq!(t.ancres, vec![(-23.0, 100.0), (0.0, 100.0), (23.0, 100.0)]);
        assert_eq!(t.niveau(-23.0), 100.0);
        assert_eq!(t.niveau(23.0), 100.0);
    }

    /// Sans RTK, la droite entre les culées pose le tablier sur la route, pas sur le talus des bords.
    #[test]
    fn le_tablier_droit_se_pose_sur_la_route_et_pas_sur_le_talus_de_la_culee() {
        let points = scene_talus();
        let t = tablier(-20.0, 20.0, &points, &[], None).unwrap();
        assert_eq!(t.source, Source::Droite);
        assert_eq!(t.ancres, vec![(-23.0, 100.0), (23.0, 100.0)]);
        assert_eq!(t.niveau(0.0), 100.0);
    }

    #[test]
    fn corriger_pose_le_tablier_du_pont_et_garde_le_relief() {
        let r = route(&[
            troncon(Some("D16"), &[(0.0, -10.0), (0.0, 20.0)]),
            pont("D16", &[(0.0, 20.0), (0.0, 40.0)]),
        ]);
        // Le LiDAR donne le fond franchi, 10 m plus bas que les culées
        let terrain = |d: f64| {
            if (22.0..=38.0).contains(&d) {
                90.0
            } else {
                100.0
            }
        };
        let points = fenetre(terrain, &r);
        let extra = vec![(43.0, 100.0), (53.0, 100.0), (63.0, 100.0)];
        let (corrige, ouvrages) = corriger(&r, &points, &extra, &Lue::default(), None);
        assert!(a_plat(&corrige, 100.0));
        assert_eq!(
            ouvrages,
            vec![Ouvrage {
                nom: None,
                de: 20.0,
                a: 40.0,
                genre: Genre::Pont,
                tablier: Some(tablier(20.0, 40.0, &points, &extra, None).unwrap()),
                relief: (9..=20)
                    .map(|k| {
                        let d = k as f64 * 2.0;
                        (d, terrain(d))
                    })
                    .collect(),
                fond: Some(Fond::Sec),
            }]
        );
    }

    #[test]
    fn corriger_reconnait_l_eau_sous_le_pont() {
        let r = route(&[
            troncon(Some("D16"), &[(0.0, -10.0), (0.0, 20.0)]),
            pont("D16", &[(0.0, 20.0), (0.0, 40.0)]),
        ]);
        let terrain = |_d: f64| 100.0;
        let points = fenetre(terrain, &r);
        let extra = vec![(43.0, 100.0)];
        // Une rivière croise la route au milieu du pont
        let lue = Lue {
            lignes: vec![super::super::eau::LigneEau {
                ligne: vec![
                    PointLocal {
                        est: -50.0,
                        nord: 33.0,
                    },
                    PointLocal {
                        est: 50.0,
                        nord: 33.0,
                    },
                ],
                nom: Some("Ouche".to_owned()),
                nature: "Rivière".to_owned(),
                niveau: 0,
                fictif: false,
            }],
            surfaces: Vec::new(),
        };
        let (_, ouvrages) = corriger(&r, &points, &extra, &lue, None);
        assert_eq!(ouvrages[0].fond, Some(Fond::Eau));
        // Sans eau dessous : sec
        let (_, ouvrages) = corriger(&r, &points, &extra, &Lue::default(), None);
        assert_eq!(ouvrages[0].fond, Some(Fond::Sec));
    }

    #[test]
    fn corriger_comble_le_creux_sans_pont_de_la_bd_topo() {
        let r = route(&[troncon(Some("D16"), &[(0.0, -10.0), (0.0, 50.0)])]);
        let terrain = |d: f64| {
            if (10.0..=14.0).contains(&d) {
                80.0
            } else {
                100.0
            }
        };
        let points = fenetre(terrain, &r);
        let (corrige, ouvrages) = corriger(&r, &points, &[], &Lue::default(), None);
        assert!(a_plat(&corrige, 100.0));
        assert_eq!(
            ouvrages,
            vec![Ouvrage {
                nom: None,
                de: 8.0,
                a: 16.0,
                genre: Genre::Creux,
                tablier: None,
                relief: Vec::new(),
                fond: None,
            }]
        );
    }

    /// Deux ponts à 4 m l'un de l'autre : la culée de l'un tomberait sur le fond franchi par l'autre.
    #[test]
    fn deux_ponts_presque_bout_a_bout_gardent_un_tablier_droit() {
        let r = route(&[
            troncon(Some("D16"), &[(0.0, -60.0), (0.0, 10.0)]),
            pont("D16", &[(0.0, 10.0), (0.0, 20.0)]),
            troncon(Some("D16"), &[(0.0, 20.0), (0.0, 24.0)]),
            pont("D16", &[(0.0, 24.0), (0.0, 34.0)]),
            troncon(Some("D16"), &[(0.0, 34.0), (0.0, 100.0)]),
        ]);
        let points: Vec<(f64, f64)> = (-25..=30)
            .map(|k| f64::from(k) * 2.0)
            .map(|d| {
                let en_l_air = (11.0..19.0).contains(&d) || (23.0..33.0).contains(&d);
                (d, if en_l_air { 90.0 } else { 100.0 })
            })
            .collect();
        let (corrige, ouvrages) = corriger(&r, &points, &[], &Lue::default(), None);
        assert!(a_plat(&corrige, 100.0));
        for ouvrage in ouvrages {
            let tablier = ouvrage.tablier.as_ref().expect("tablier posé");
            for d in [ouvrage.de, ouvrage.a] {
                let niveau = tablier.niveau(d);
                assert!((niveau - 100.0).abs() < 0.1, "{niveau} à {d} m");
            }
        }
    }

    #[test]
    fn corriger_garde_le_pont_sans_tablier_comme_un_creux_comble() {
        let r = route_nommee(30.0, 0.0);
        // Fenêtre raccourcie (fins de route, lectures manquées) : les deux culées sont hors de lecture
        let points: Vec<(f64, f64)> = (10..=20)
            .map(|k| {
                let d = k as f64 * 2.0;
                (
                    d,
                    if (22.0..=38.0).contains(&d) {
                        80.0
                    } else {
                        100.0
                    },
                )
            })
            .collect();
        let (corrige, ouvrages) = corriger(&r, &points, &[], &Lue::default(), None);
        assert!(a_plat(&corrige, 100.0));
        // Le creux est comblé et l'ouvrage reste un pont (présent dans la BD TOPO), sans tablier posé
        assert_eq!(
            ouvrages,
            vec![Ouvrage {
                nom: Some("pont de la Vouge".to_owned()),
                de: 20.0,
                a: 40.0,
                genre: Genre::Pont,
                tablier: None,
                relief: Vec::new(),
                fond: None,
            }]
        );
    }

    #[test]
    fn corriger_remplace_le_tunnel_par_la_droite_de_ses_tetes() {
        let r = route(&[
            troncon(Some("D16"), &[(0.0, -10.0), (0.0, 10.0)]),
            tunnel("D16", &[(0.0, 10.0), (0.0, 30.0)]),
        ]);
        // Le LiDAR donne le dessus du tunnel : une faible bosse, que la droite des têtes efface
        let terrain = |d: f64| {
            if (14.0..=26.0).contains(&d) {
                100.05
            } else {
                100.0
            }
        };
        let points = fenetre(terrain, &r);
        let (corrige, ouvrages) = corriger(&r, &points, &[], &Lue::default(), None);
        assert!(a_plat(&corrige, 100.0));
        assert_eq!(
            ouvrages,
            vec![Ouvrage {
                nom: None,
                de: 10.0,
                a: 30.0,
                genre: Genre::Tunnel,
                tablier: None,
                relief: Vec::new(),
                fond: None,
            }]
        );
    }

    #[test]
    fn corriger_coupe_le_tunnel_dont_une_seule_tete_est_dans_la_fenetre() {
        let r = route(&[
            troncon(Some("D16"), &[(0.0, -10.0), (0.0, 20.0)]),
            tunnel("D16", &[(0.0, 20.0), (0.0, 80.0)]),
        ]);
        let points = fenetre(|_d: f64| 100.0, &r);
        let (corrige, ouvrages) = corriger(&r, &points, &[], &Lue::default(), None);
        // Pas de deuxième tête : pas de terrain dessus, les points du tunnel sont retirés
        assert_eq!(corrige.len(), 16);
        assert_eq!(corrige[corrige.len() - 1], (20.0, 100.0));
        assert_eq!(
            ouvrages,
            vec![Ouvrage {
                nom: None,
                de: 20.0,
                a: 80.0,
                genre: Genre::Tunnel,
                tablier: None,
                relief: Vec::new(),
                fond: None,
            }]
        );
    }

    #[test]
    fn calculer_pose_le_tablier_avant_les_pentes() {
        let r = route(&[
            troncon(Some("D16"), &[(0.0, -10.0), (0.0, 20.0)]),
            pont("D16", &[(0.0, 20.0), (0.0, 40.0)]),
        ]);
        let terrain = |d: f64| {
            if (22.0..=38.0).contains(&d) {
                90.0
            } else {
                100.0
            }
        };
        let grille = long::distances(&r);
        let mut distances = grille.clone();
        distances.extend(lectures_en_plus(&r, &grille));
        let altitudes: Vec<(f64, Option<f64>)> =
            distances.iter().map(|&d| (d, Some(terrain(d)))).collect();
        let en_long = long::calculer(&r, &altitudes, None, &Lue::default(), None).unwrap();
        assert_eq!(en_long.ouvrages.len(), 1);
        assert_eq!(en_long.ouvrages[0].genre, Genre::Pont);
        assert_eq!(
            en_long.ouvrages[0].tablier.as_ref().map(|t| t.source),
            Some(Source::Droite)
        );
        // La pente la plus forte est celle du tablier (à plat), pas celle du fond franchi
        assert!(a_plat(&en_long.points, 100.0));
        assert_eq!(en_long.la_plus_forte.map(|(p, _, _)| p), Some(0.0));
    }

    #[test]
    fn abscisses_confondues_sans_nan() {
        let tablier = Tablier {
            de: 10.0,
            a: 20.0,
            ancres: vec![(10.0, 100.0), (10.0, 105.0), (20.0, 102.0)],
            pente: None,
            source: Source::Droite,
        };
        assert!(tablier.niveau(10.0).is_finite());
        let (z, pente) = ajustes(&[(5.0, 100.0), (5.0, 102.0)], 5.0);
        assert!(z.is_finite() && pente == 0.0);
        assert_eq!(ajustes(&[], 0.0), (0.0, 0.0));
    }
}
