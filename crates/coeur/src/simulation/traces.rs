// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Tracés de contrôle, stations, largeurs de chaussée et formes au sol des objets posés.
//! Les directions renvoyées sont celles de la photo (brutes, avant correction de l'inclinaison).

use crate::hauteur::Direction;
use crate::repere::PointLocal;
use crate::simulation::courbe::Courbe;
use crate::simulation::milieu::Milieu;
use crate::simulation::objets::{LARGEUR_LIGNE_DE_BANDE_U, Objet, largeur_de_ligne};
use crate::simulation::peinture::PROLONGEMENT_VERS_VEHICULE;
use crate::simulation::reference::{EcartAuBord, Reference};
use crate::simulation::sol::SolSimulation;

/// Pas (m) des points de la ligne tracée, et pas plus fin près de la caméra, sous [`PROCHE`].
const PAS: f64 = 0.5;
const PAS_PROCHE: f64 = 0.25;
const PROCHE: f64 = 15.0;
/// Écart (m) entre les traits transversaux près de la caméra, jusqu'à [`TRANSVERSAUX_PROCHES`].
const ECART_DES_TRANSVERSAUX_PROCHES: f64 = 5.0;
const TRANSVERSAUX_PROCHES: f64 = 30.0;
/// Écart (m) entre les traits transversaux au-delà de [`TRANSVERSAUX_PROCHES`].
const ECART_DES_TRANSVERSAUX: f64 = 10.0;
/// Distance (m) au-delà de laquelle ils s'espacent, et leur écart alors : choix de Visura, ils se toucheraient.
const TRANSVERSAUX_SERRES: f64 = 100.0;
const ECART_AU_LOIN: f64 = 50.0;
/// Distances (m) auxquelles la largeur est donnée avec son incertitude.
pub const DISTANCES_DES_LARGEURS: [f64; 4] = [10.0, 30.0, 60.0, 100.0];
/// Distance (m) devant la caméra où se mesure la largeur qu'une autre vue reprend.
const LARGEUR_REPRISE_A: f64 = 10.0;
/// Stations de chaque grand côté d'une marque : les deux bouts et trois entre eux, pour suivre un virage.
const STATIONS_D_UNE_MARQUE: u32 = 5;

/// Un point d'un tracé.
#[derive(Clone, Copy, Debug)]
pub struct Sommet {
    /// `None` : sous le véhicule.
    pub direction: Option<Direction>,
    /// Plus près que la distance fiable du sol.
    pub fiable: bool,
}

/// Trait en travers, entre la ligne de référence et le tracé de contrôle.
#[derive(Clone, Debug)]
pub struct Transversal {
    /// Distance (m) le long de la ligne depuis le droit de la caméra.
    pub distance: f64,
    /// De la ligne de référence au tracé de contrôle.
    pub sommets: Vec<Sommet>,
}

/// Largeur de chaussée (m) à une distance donnée, et son incertitude (m).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Largeur {
    pub metres: f64,
    pub incertitude: f64,
}

/// Ce qui dépend du tracé de contrôle : son décalage, ou le bord opposé cliqué.
#[derive(Clone, Debug, Default)]
pub struct Traces {
    pub decalage: f64,
    pub ligne: Vec<Sommet>,
    pub controle: Vec<Sommet>,
    pub transversaux: Vec<Transversal>,
    /// Largeur à chacune des [`DISTANCES_DES_LARGEURS`] ; `None` au-delà de la distance fiable, hors des bords
    /// cliqués, ou sans ligne de référence.
    pub largeurs: [Option<Largeur>; 4],
}

/// Contour au sol d'un objet posé (les panneaux dressés restent traités à part).
pub enum FormeAuSol {
    /// Une ligne ou un aplat : son axe et ses deux bords, station par station.
    Ligne(Vec<[Option<Direction>; 3]>),
    /// Une marque : son pourtour fermé.
    Marque(Vec<Option<Direction>>),
}

/// Abscisse de la courbe au droit de la caméra, et côté de la chaussée (−1 à gauche de la ligne, +1 à droite).
pub fn place_de_la_camera(reference: &Reference) -> (f64, f64) {
    let (droit, ecart) = reference.courbe().projeter(PointLocal {
        est: 0.0,
        nord: 0.0,
    });
    (droit, if ecart < 0.0 { -1.0 } else { 1.0 })
}

/// Abscisses des bouts de la ligne de référence, depuis le droit de la caméra.
pub fn etendue(reference: &Reference) -> (f64, f64) {
    let (droit, _) = place_de_la_camera(reference);
    (-droit, reference.courbe().longueur() - droit)
}

/// Décalage (m) du bord opposé cliqué, positif à droite, au plus près de [`LARGEUR_REPRISE_A`] devant la caméra.
pub fn ecart_au_bord_oppose(reference: &Reference, ecart: &EcartAuBord) -> Option<f64> {
    let (droit, _) = place_de_la_camera(reference);
    (0..=100)
        .map(f64::from)
        .flat_map(|k| [LARGEUR_REPRISE_A + k, LARGEUR_REPRISE_A - k])
        .find_map(|distance| ecart.a(droit + distance))
}

/// Abscisse (depuis le droit de la caméra) et décalage du point du sol vu dans cette direction.
pub fn place_vue(
    sol: &SolSimulation,
    reference: &Reference,
    direction: Direction,
) -> Option<(f64, f64)> {
    let point = sol.point_de_la_direction(direction)?;
    let (s, decalage) = reference.courbe().projeter(point);
    Some((s - place_de_la_camera(reference).0, decalage))
}

/// Abscisses des points de la ligne tracée, bouts compris ; `droit` : celle du droit de la caméra.
fn abscisses(longueur: f64, droit: f64) -> Vec<f64> {
    let mut s = 0.0;
    let mut toutes = Vec::new();
    while s < longueur {
        toutes.push(s);
        s += if (s - droit).abs() < PROCHE {
            PAS_PROCHE
        } else {
            PAS
        };
    }
    toutes.push(longueur);
    toutes
}

fn sommet(sol: &SolSimulation, distance_fiable: f64, p: PointLocal) -> Sommet {
    Sommet {
        direction: sol.direction_du_point(p),
        fiable: p.est.hypot(p.nord) <= distance_fiable,
    }
}

/// Stations de `debut` à `fin` (depuis le droit de la caméra), aux décalages demandés à chaque abscisse.
pub fn stations<const N: usize>(
    sol: &SolSimulation,
    reference: &Reference,
    distance_fiable: f64,
    debut: f64,
    fin: f64,
    decalages: impl Fn(f64) -> [f64; N],
) -> Vec<[Sommet; N]> {
    let courbe = reference.courbe();
    let (droit, _) = place_de_la_camera(reference);
    let (de, a) = (droit + debut, droit + fin);
    let entre = abscisses(courbe.longueur(), droit)
        .into_iter()
        .filter(|&s| s > de && s < a);
    std::iter::once(de)
        .chain(entre)
        .chain([a])
        .map(|s| decalages(s - droit).map(|d| sommet(sol, distance_fiable, courbe.point(s, d))))
        .collect()
}

/// Trace la ligne de référence, le tracé de contrôle, les traits transversaux et les largeurs fiables.
pub fn tracer(
    sol: &SolSimulation,
    reference: Option<&Reference>,
    bord_oppose: Option<&Courbe>,
    ecart: Option<&EcartAuBord>,
    distance_fiable: f64,
    decalage: f64,
) -> Traces {
    let mut traces = Traces {
        decalage,
        ..Traces::default()
    };
    let Some(reference) = reference else {
        return traces;
    };
    let courbe = reference.courbe();
    let (droit, _) = place_de_la_camera(reference);
    // Décalage du tracé de contrôle à une abscisse de la ligne ; `None` : bord opposé inconnu ici.
    let ecart_a = |s: f64| ecart.map_or(Some(decalage), |e| e.a(s));
    let stations_ligne = abscisses(courbe.longueur(), droit);
    let le_long = |c: &Courbe, d: f64| -> Vec<Sommet> {
        stations_ligne
            .iter()
            .map(|&s| sommet(sol, distance_fiable, c.point(s, d)))
            .collect()
    };
    traces.ligne = le_long(courbe, 0.0);
    traces.controle = match bord_oppose {
        Some(bord) => bord
            .decalee(0.0, PAS_PROCHE)
            .iter()
            .map(|&p| sommet(sol, distance_fiable, p))
            .collect(),
        None => le_long(courbe, decalage),
    };
    traces.transversaux = transversaux(sol, courbe, droit, distance_fiable, ecart_a);
    traces.largeurs = largeurs(sol, droit, distance_fiable, ecart_a);
    traces
}

/// Traits en travers, de la ligne de référence au tracé de contrôle, là où il est connu.
fn transversaux(
    sol: &SolSimulation,
    courbe: &Courbe,
    droit: f64,
    distance_fiable: f64,
    ecart_a: impl Fn(f64) -> Option<f64>,
) -> Vec<Transversal> {
    (1..)
        .map(|k| f64::from(k) * ECART_DES_TRANSVERSAUX_PROCHES)
        .take_while(|distance| droit + distance <= courbe.longueur())
        .filter(|distance| droit + distance >= 0.0)
        .filter(|distance| {
            *distance <= TRANSVERSAUX_PROCHES
                || (*distance <= TRANSVERSAUX_SERRES && distance % ECART_DES_TRANSVERSAUX == 0.0)
                || distance % ECART_AU_LOIN == 0.0
        })
        .filter_map(|distance| {
            let ecart = ecart_a(droit + distance)?;
            let pas = (ecart.abs() / PAS).ceil().max(1.0) as u32;
            let sommets = (0..=pas)
                .map(|i| {
                    let part = ecart * f64::from(i) / f64::from(pas);
                    sommet(sol, distance_fiable, courbe.point(droit + distance, part))
                })
                .collect();
            Some(Transversal { distance, sommets })
        })
        .collect()
}

fn largeurs(
    sol: &SolSimulation,
    droit: f64,
    distance_fiable: f64,
    ecart_a: impl Fn(f64) -> Option<f64>,
) -> [Option<Largeur>; 4] {
    DISTANCES_DES_LARGEURS.map(|distance| {
        let metres = ecart_a(droit + distance)?.abs();
        if distance > distance_fiable {
            return None;
        }
        let incertitude = sol.incertitude_largeur(metres, distance)?;
        Some(Largeur {
            metres,
            incertitude,
        })
    })
}

/// Décalage (m) à une abscisse.
type Axe<'a> = Box<dyn Fn(f64) -> f64 + 'a>;

/// Décalage à chaque abscisse et largeur (m) d'une bande (sa ligne), d'une ligne ou d'un aplat ; `None` pour une
/// marque ou un panneau.
fn axe_de_ligne<'a>(
    cote: f64,
    objet: &'a Objet,
    milieu: &'a Milieu,
    u_cm: f64,
) -> Option<(Axe<'a>, f64)> {
    match objet {
        Objet::Bande(bande) => {
            let largeur = largeur_de_ligne(LARGEUR_LIGNE_DE_BANDE_U, u_cm);
            let axe = cote * (bande.largeur + largeur / 2.0);
            Some((Box::new(move |_| axe), largeur))
        }
        Objet::Ligne(ligne) => Some((
            Box::new(move |x| milieu.decalage_de(ligne, x)),
            largeur_de_ligne(ligne.largeur_u, u_cm),
        )),
        Objet::Aplat(aplat) => Some((Box::new(move |_| aplat.decalage), aplat.largeur)),
        Objet::Marque(_) | Objet::Panneau(_) => None,
    }
}

fn directions<const N: usize>(stations: &[[Sommet; N]], colonne: usize) -> Vec<Option<Direction>> {
    stations.iter().map(|s| s[colonne].direction).collect()
}

/// Forme au sol de `objet`, u valant `u_cm` cm ; `None` hors des bouts de la référence ou pour un panneau.
pub fn forme_au_sol(
    sol: &SolSimulation,
    reference: &Reference,
    distance_fiable: f64,
    objet: &Objet,
    milieu: &Milieu,
    u_cm: f64,
) -> Option<FormeAuSol> {
    let (premier, dernier) = etendue(reference);
    let (debut, fin) = match objet {
        Objet::Bande(bande) => (bande.debut, bande.fin),
        Objet::Ligne(ligne) => (ligne.debut, ligne.fin),
        Objet::Aplat(aplat) => (aplat.debut, aplat.fin),
        Objet::Marque(marque) => {
            let (largeur, longueur) = marque.motif.dimensions();
            let demi = longueur / 2.0;
            let pas = longueur / f64::from(STATIONS_D_UNE_MARQUE - 1);
            let decalages = [-0.5, 0.5].map(|c| marque.decalage + c * largeur);
            let releves: Vec<[Sommet; 2]> = (0..STATIONS_D_UNE_MARQUE)
                .map(|k| marque.abscisse - demi + f64::from(k) * pas)
                .filter_map(|s| {
                    stations(sol, reference, distance_fiable, s, s, |_| decalages)
                        .into_iter()
                        .next()
                })
                .collect();
            let mut pourtour = directions(&releves, 0);
            pourtour.extend(directions(&releves, 1).into_iter().rev());
            return Some(FormeAuSol::Marque(pourtour));
        }
        Objet::Panneau(_) => return None,
    };
    let premier = premier.min(-PROLONGEMENT_VERS_VEHICULE);
    let (mut debut, mut fin) = (
        debut.map_or(premier, |d| d.max(premier)),
        fin.map_or(dernier, |f| f.min(dernier)),
    );
    if let Objet::Ligne(ligne) = objet {
        (debut, fin) = milieu.bornes(ligne, debut, fin);
    }
    let cote = place_de_la_camera(reference).1;
    let (axe, largeur) = axe_de_ligne(cote, objet, milieu, u_cm)?;
    if fin <= debut {
        return None;
    }
    let releves = stations(sol, reference, distance_fiable, debut, fin, |x| {
        let axe = axe(x);
        [axe, axe - largeur / 2.0, axe + largeur / 2.0]
    });
    Some(FormeAuSol::Ligne(
        releves
            .iter()
            .map(|s| s.map(|sommet| sommet.direction))
            .collect(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::essais::{point, pose};
    use crate::simulation::objets::{Aplat, BandeCyclable, Ligne, Marque, Panneau};
    use crate::simulation::redressement::TraceDuBord;

    fn scene(est_bord: f64) -> (SolSimulation, Reference) {
        let sol = SolSimulation::nouveau(pose(0.0, 0.0, 0.0, 1.8), None);
        let points = [point(est_bord, -5.0), point(est_bord, 50.0)];
        let reference =
            Reference::du_bord(&points, 0.0, TraceDuBord::Redresse, sol.hauteur_camera())
                .expect("référence");
        (sol, reference)
    }

    #[test]
    fn place_de_la_camera_et_etendue() {
        let (_, droite) = scene(2.0);
        let (droit, cote) = place_de_la_camera(&droite);
        assert!((droit - 5.0).abs() < 1e-9);
        assert_eq!(cote, -1.0);
        let (premier, dernier) = etendue(&droite);
        assert!((premier + 5.0).abs() < 1e-9);
        assert!((dernier - 50.0).abs() < 1e-9);

        let (_, gauche) = scene(-2.0);
        assert_eq!(place_de_la_camera(&gauche).1, 1.0);
    }

    #[test]
    fn tracer_produit_ligne_transversaux_et_largeurs_fiables() {
        let (sol, reference) = scene(2.0);
        let traces = tracer(&sol, Some(&reference), None, None, 25.0, -3.5);
        assert!(!traces.ligne.is_empty());
        assert_eq!(traces.ligne.len(), traces.controle.len());
        let distances: Vec<f64> = traces.transversaux.iter().map(|t| t.distance).collect();
        assert_eq!(
            distances,
            vec![5.0, 10.0, 15.0, 20.0, 25.0, 30.0, 40.0, 50.0]
        );
        let l10 = traces.largeurs[0].expect("largeur à 10 m");
        assert!((l10.metres - 3.5).abs() < 1e-9);
        assert!(l10.incertitude > 0.0);
        assert!(traces.largeurs[1].is_none());
        assert!(traces.largeurs[2].is_none());
        assert!(traces.largeurs[3].is_none());
    }

    #[test]
    fn forme_au_sol_couvre_objets_au_sol_et_ignore_panneau() {
        let (sol, reference) = scene(2.0);
        let milieu = Milieu::nouveau(&reference, None, -3.5, &[], 5.0);
        let distance_fiable = sol.distance_fiable();
        for objet in [
            Objet::Bande(BandeCyclable::default()),
            Objet::Ligne(Ligne::default()),
            Objet::Aplat(Aplat::default()),
        ] {
            match forme_au_sol(&sol, &reference, distance_fiable, &objet, &milieu, 5.0) {
                Some(FormeAuSol::Ligne(s)) => assert!(!s.is_empty()),
                _ => panic!("FormeAuSol::Ligne attendue"),
            }
        }
        match forme_au_sol(
            &sol,
            &reference,
            distance_fiable,
            &Objet::Marque(Marque::default()),
            &milieu,
            5.0,
        ) {
            Some(FormeAuSol::Marque(p)) => assert_eq!(p.len(), 10),
            _ => panic!("FormeAuSol::Marque attendue"),
        }
        assert!(
            forme_au_sol(
                &sol,
                &reference,
                distance_fiable,
                &Objet::Panneau(Panneau::default()),
                &milieu,
                5.0,
            )
            .is_none()
        );
    }
}
