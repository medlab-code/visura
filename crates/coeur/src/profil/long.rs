// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Profil en long de la route : pente moyenne, pente la plus forte et cassure de pente, repères (fins de route et
//! carrefours).
//!
//! Porté de `web-measures` (`py/web_chutes.py::_long_profile` pour le calcul, `src/profil-long.js::cassure` pour la
//! cassure, calculée côté page sur le site). Les ponts, creux comblés et tunnels viendront au lot P5.

use crate::repere::PointLocal;

use super::eau::Lue;
use super::ouvrages::{self, Ouvrage};
use super::route::Route;

/// Terrain examiné de part et d'autre de la photo (m).
pub const PORTEE: f64 = 50.0;
/// Distance entre deux points de terrain du profil en long (m).
pub const PAS: f64 = 2.0;
/// Fenêtre de la pente la plus forte (m).
const FENETRE: f64 = 10.0;
/// Deux carrefours de la même voie plus proches que cela (m) : un seul repère (îlot séparateur).
const JONCTION_PROCHE: f64 = 30.0;
/// Points de terrain au moins, pour une pente.
const POINTS_MIN: usize = 5;

// Seuils de la cassure (valeurs du site, « provisoires » selon son auteur).
/// Écart de pente (points de %) entre les deux parties : au moins.
pub const CASSURE_MIN_PCT: f64 = 2.0;
/// Longueur (m) de chaque partie : au moins.
pub const CASSURE_MIN_LONG: f64 = 20.0;
/// Au moins cette part de la longueur totale du profil.
const CASSURE_MIN_PART: f64 = 0.25;
/// Écart à deux droites au plus cette part de celui d'une seule droite.
const CASSURE_GAIN: f64 = 0.5;
/// Écart de chaque partie au plus cette part de la hauteur apportée par la cassure.
const CASSURE_DROIT: f64 = 0.25;
/// Écart de pente au moins ce nombre de fois l'incertitude des deux pentes.
const CASSURE_SIGMAS: f64 = 3.0;

/// Ce qui a été suivi pour le profil en long.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Suivi {
    /// L'axe BD TOPO prolongé, à la même distance de l'axe que l'origine.
    AxeBdTopo,
}

impl Suivi {
    /// Ce qui est écrit sous le graphique.
    pub fn texte(self) -> &'static str {
        match self {
            Self::AxeBdTopo => "l'axe BD TOPO de la route",
        }
    }
}

/// Genre d'un repère du profil en long.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GenreRepere {
    /// La route s'arrête là.
    Fin,
    Carrefour,
}

/// Repère posé au-dessus du graphique : fin de route ou carrefour, relié par un pointillé au terrain.
#[derive(Clone, Debug, PartialEq)]
pub struct Repere {
    /// Distance devant la photo (m).
    pub distance: f64,
    pub genre: GenreRepere,
    /// Nom de la route suivie (pour « fin de la D16 »).
    pub voie: Option<String>,
    /// Voies nommées qui se raccordent là.
    pub voies: Vec<String>,
}

/// Une partie du profil : droite des moindres carrés sur ses points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Partie {
    pub de: f64,
    pub a: f64,
    /// Pente en %, montée positive dans le sens de la photo.
    pub pente: f64,
    /// Altitude ajustée aux deux bouts.
    pub z0: f64,
    pub z1: f64,
    /// Écart quadratique moyen (m).
    pub rms: f64,
}

/// Découpage du profil en une ou deux droites.
#[derive(Clone, Debug, PartialEq)]
pub struct Cassure {
    /// Deux profils nets se dessinent.
    pub nette: bool,
    pub parties: Vec<Partie>,
}

/// Profil en long calculé.
#[derive(Clone, Debug, PartialEq)]
pub struct EnLong {
    /// Terrain le long de la route : (distance devant la photo, altitude), en mètres. Sur un pont, l'altitude du
    /// tablier (le fond franchi est gardé dans l'ouvrage) ; dans un creux comblé ou un tunnel, la droite posée.
    pub points: Vec<(f64, f64)>,
    /// Pente moyenne en %, montée positive dans le sens de la photo.
    pub pente: f64,
    /// Pente la plus forte sur [`FENETRE`] m : (pente en %, de, à).
    pub la_plus_forte: Option<(f64, f64, f64)>,
    pub cassure: Option<Cassure>,
    /// Fins de route et carrefours, du plus proche derrière au plus loin devant.
    pub reperes: Vec<Repere>,
    /// Ponts, creux comblés et tunnels traversés par la route.
    pub ouvrages: Vec<Ouvrage>,
    pub suivi: Suivi,
}

/// Distances des points à lire en long, de [`PORTEE`] derrière la photo à [`PORTEE`] devant, au pas [`PAS`],
/// tant que la route y est ; plus, hors de cette fenêtre, le terrain des culées des ponts (le tablier s'y raccorde).
pub fn distances(route: &Route) -> Vec<f64> {
    let n = (PORTEE / PAS) as usize;
    (0..=2 * n)
        .map(|k| k as f64 * PAS - PORTEE)
        .filter(|&d| route.atteint(d))
        .collect()
}

/// Points de terrain à lire en long, à la même distance de l'axe que l'origine des travers ; avec leur distance
/// devant la photo, dont les lectures en plus des ponts (les culées, hors de la fenêtre).
pub fn points_a_lire(route: &Route, decalage: f64) -> Vec<(f64, PointLocal)> {
    let mut distances = distances(route);
    distances.extend(ouvrages::lectures_en_plus(route, &distances));
    distances
        .into_iter()
        .map(|d| {
            let (axe_ici, droite) = route.repere(d);
            (
                d,
                PointLocal {
                    est: axe_ici.est - decalage * droite.est,
                    nord: axe_ici.nord - decalage * droite.nord,
                },
            )
        })
        .collect()
}

/// Profil en long d'après le terrain lu ; `None` sans assez de points. Les ponts de la BD TOPO y sont remplacés par
/// leur tablier, les creux sans pont comblés, les tunnels par la droite de leurs têtes (`ouvrages::corriger`) ; la
/// pente et la cassure sont calculées sur le profil corrigé. `rtk` : altitude du sol sous la caméra quand la photo
/// est posée sur un tablier (position vérifiée précise) : il pose le tablier du pont couvrant la photo.
pub fn calculer(
    route: &Route,
    altitudes: &[(f64, Option<f64>)],
    nom_de_la_route: Option<&str>,
    lue: &Lue,
    rtk: Option<f64>,
) -> Option<EnLong> {
    let mut lus: Vec<(f64, f64)> = altitudes
        .iter()
        .filter_map(|(d, z)| Some((*d, (*z)?)))
        .collect();
    lus.sort_by(|a, b| a.0.total_cmp(&b.0));
    let grille = distances(route);
    let sur_la_grille = |d: f64| grille.iter().any(|&g| (g - d).abs() < 1e-6);
    let fenetre: Vec<(f64, f64)> = lus
        .iter()
        .filter(|(d, _)| sur_la_grille(*d))
        .copied()
        .collect();
    let extra: Vec<(f64, f64)> = lus
        .iter()
        .filter(|(d, _)| !sur_la_grille(*d))
        .copied()
        .collect();
    let (points, ouvrages) = ouvrages::corriger(route, &fenetre, &extra, lue, rtk);
    let reperes = reperes(route, nom_de_la_route, &points);
    let pente = pente_moyenne(&points)?;
    Some(EnLong {
        pente,
        la_plus_forte: la_plus_forte(&points),
        cassure: cassure(&points),
        reperes,
        ouvrages,
        points,
        suivi: Suivi::AxeBdTopo,
    })
}

/// Fins de route et carrefours dans la portée, sans doublon, les carrefours d'un même îlot réunis.
fn reperes(route: &Route, nom: Option<&str>, points: &[(f64, f64)]) -> Vec<Repere> {
    // Les fins d'abord : à moins d'un mètre d'une fin, un carrefour n'est pas posé (ordre du site)
    let mut reperes: Vec<Repere> = Vec::new();
    let poser =
        |distance: f64, voies: Vec<String>, genre: GenreRepere, reperes: &mut Vec<Repere>| {
            if reperes
                .iter()
                .all(|autre| (autre.distance - distance).abs() > 1.0)
            {
                let mut voies = voies;
                voies.sort();
                reperes.push(Repere {
                    distance,
                    genre,
                    voie: nom.map(str::to_owned),
                    voies,
                });
            }
        };
    for fin in &route.fins {
        poser(
            fin.distance,
            fin.voies.clone(),
            GenreRepere::Fin,
            &mut reperes,
        );
    }
    for carrefour in &route.carrefours {
        poser(
            carrefour.distance,
            carrefour.voies.clone(),
            GenreRepere::Carrefour,
            &mut reperes,
        );
    }
    reperes.sort_by(|a, b| a.distance.total_cmp(&b.distance));
    // Îlot séparateur : deux carrefours de la même voie proches deviennent un seul repère au milieu
    let mut reunis: Vec<Repere> = Vec::with_capacity(reperes.len());
    for repere in reperes {
        match reunis.last_mut() {
            Some(dernier)
                if dernier.genre == GenreRepere::Carrefour
                    && repere.genre == GenreRepere::Carrefour
                    && dernier.voies.iter().any(|voie| repere.voies.contains(voie))
                    && repere.distance - dernier.distance <= JONCTION_PROCHE =>
            {
                dernier.distance = (dernier.distance + repere.distance) / 2.0;
                for voie in repere.voies {
                    if !dernier.voies.contains(&voie) {
                        dernier.voies.push(voie);
                    }
                }
                dernier.voies.sort();
            }
            _ => reunis.push(repere),
        }
    }
    // Un repère loin du terrain lu ne se dessine pas
    let (premier, dernier) = match (points.first(), points.last()) {
        (Some(&(de, _)), Some(&(a, _))) => (de - 1.0, a + 1.0),
        _ => return Vec::new(),
    };
    reunis
        .into_iter()
        .filter(|r| (premier..=dernier).contains(&r.distance))
        .collect()
}

/// Pente moyenne (moindres carrés), en % ; `None` sans assez de points.
fn pente_moyenne(points: &[(f64, f64)]) -> Option<f64> {
    Some(100.0 * ajuster(points)?.pente)
}

/// Pente la plus forte sur [`FENETRE`] m : (%, de, à). À pente égale, la première fenêtre, comme le site.
fn la_plus_forte(points: &[(f64, f64)]) -> Option<(f64, f64, f64)> {
    points
        .iter()
        .enumerate()
        .flat_map(|(k, &(de, z_de))| {
            points[k + 1..]
                .iter()
                .filter(move |&&(a, _)| (a - de - FENETRE).abs() < 1e-6)
                .map(move |&(a, z_a)| ((z_a - z_de) / (a - de), de, a))
        })
        .fold(
            None::<(f64, f64, f64)>,
            |meilleure, candidate| match meilleure {
                Some(m) if m.0.abs() >= candidate.0.abs() => Some(m),
                _ => Some(candidate),
            },
        )
        .map(|(pente, de, a)| (100.0 * pente, de, a))
}

/// Droite des moindres carrés de points [(d, z)].
struct Ajustement {
    pente: f64,
    /// Altitude ajustée à la distance 0.
    z0: f64,
    /// Somme des carrés des écarts.
    sse: f64,
    /// Écart quadratique moyen.
    rms: f64,
    /// Incertitude de la pente (issue des résidus).
    sigma: f64,
}

impl Ajustement {
    fn altitude(&self, d: f64) -> f64 {
        self.z0 + self.pente * d
    }

    /// Une partie du profil, ajustée sur ses points.
    fn partie(&self, de: f64, a: f64) -> Partie {
        Partie {
            de,
            a,
            pente: 100.0 * self.pente,
            z0: self.altitude(de),
            z1: self.altitude(a),
            rms: self.rms,
        }
    }
}

/// `None` sans assez de points ou sans étendue.
fn ajuster(points: &[(f64, f64)]) -> Option<Ajustement> {
    let n = points.len();
    if n < POINTS_MIN {
        return None;
    }
    let milieu = points.iter().map(|&(d, _)| d).sum::<f64>() / n as f64;
    let milieu_altitude = points.iter().map(|&(_, z)| z).sum::<f64>() / n as f64;
    let sxx = points
        .iter()
        .map(|&(d, _)| (d - milieu).powi(2))
        .sum::<f64>();
    if sxx <= 0.0 {
        return None;
    }
    let pente = points
        .iter()
        .map(|&(d, z)| (d - milieu) * (z - milieu_altitude))
        .sum::<f64>()
        / sxx;
    let sse = points
        .iter()
        .map(|&(d, z)| (z - milieu_altitude - pente * (d - milieu)).powi(2))
        .sum::<f64>();
    let rms = (sse / n as f64).sqrt();
    let sigma = (sse / n as f64 / sxx).sqrt();
    Some(Ajustement {
        pente,
        z0: milieu_altitude - pente * milieu,
        sse,
        rms,
        sigma,
    })
}

/// Découpage du profil en une ou deux droites : la coupure la plus nette, sur un point mesuré commun aux deux
/// parties. Porté de `src/profil-long.js::cassure` : mêmes seuils, mêmes conditions, dans le même ordre.
fn cassure(points: &[(f64, f64)]) -> Option<Cassure> {
    if points.len() < 6 {
        return None;
    }
    let ajuste = |points: &[(f64, f64)]| -> Option<(Ajustement, f64, f64)> {
        let ajustement = ajuster(points)?;
        let (de, a) = (points[0].0, points[points.len() - 1].0);
        (a > de).then_some((ajustement, de, a))
    };
    let (entier, de_entier, a_entier) = ajuste(points)?;
    let long_min = CASSURE_MIN_LONG.max(CASSURE_MIN_PART * (a_entier - de_entier));
    let mut meilleure: Option<(f64, Ajustement, f64, f64, Ajustement, f64, f64)> = None;
    for k in 2..points.len() - 2 {
        let (gauche, droite) = (&points[..=k], &points[k..]);
        let (Some((aj_gauche, de_gauche, a_gauche)), Some((aj_droite, de_droite, a_droite))) =
            (ajuste(gauche), ajuste(droite))
        else {
            continue;
        };
        if a_gauche - de_gauche < long_min || a_droite - de_droite < long_min {
            continue;
        }
        let somme = aj_gauche.sse + aj_droite.sse;
        let garde = match &meilleure {
            Some((m, ..)) => somme < *m,
            None => true,
        };
        if garde {
            meilleure = Some((
                somme, aj_gauche, de_gauche, a_gauche, aj_droite, de_droite, a_droite,
            ));
        }
    }
    if let Some((_, aj_gauche, de_gauche, a_gauche, aj_droite, de_droite, a_droite)) = meilleure {
        let partie_gauche = aj_gauche.partie(de_gauche, a_gauche);
        let partie_droite = aj_droite.partie(de_droite, a_droite);
        let saut = (partie_droite.pente - partie_gauche.pente).abs() / 100.0;
        let hauteur = saut * (a_gauche - de_gauche).min(a_droite - de_droite);
        let rms_deux = ((aj_gauche.sse + aj_droite.sse) / points.len() as f64).sqrt();
        let nette = 100.0 * saut >= CASSURE_MIN_PCT
            && rms_deux <= CASSURE_GAIN * entier.rms
            && partie_gauche.rms.max(partie_droite.rms) <= CASSURE_DROIT * hauteur
            && saut >= CASSURE_SIGMAS * (aj_gauche.sigma.powi(2) + aj_droite.sigma.powi(2)).sqrt();
        if nette {
            return Some(Cassure {
                nette: true,
                parties: vec![partie_gauche, partie_droite],
            });
        }
    }
    Some(Cassure {
        nette: false,
        parties: vec![entier.partie(de_entier, a_entier)],
    })
}

#[cfg(test)]
mod tests;
