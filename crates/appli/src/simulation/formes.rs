// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Contour, dans la photo, d'un objet posé : ce qu'on saisit à la souris et ce qu'on entoure.

use std::sync::Arc;

use coeur::hauteur::Direction;
use coeur::simulation::milieu::Milieu;
use coeur::simulation::objets::{LARGEUR_LIGNE_DE_BANDE_U, Objet, largeur_de_ligne};
use coeur::simulation::peinture::PROLONGEMENT_VERS_VEHICULE;

use crate::simulation::calcul::{Calcul, Sommet};
use crate::simulation::signaux::{Importes, silhouettes};

/// Stations de chaque grand côté d'une marque : les deux bouts et trois entre eux, pour suivre un virage.
const STATIONS_D_UNE_MARQUE: u32 = 5;

pub enum Forme {
    /// Une ligne ou un aplat : son axe et ses deux bords, station par station.
    Ligne(Vec<[Option<Direction>; 3]>),
    /// Une marque : son pourtour fermé.
    Marque(Vec<Option<Direction>>),
    /// Un panneau : la silhouette de chaque exemplaire, fermée.
    Panneau(Vec<Vec<Direction>>),
}

/// Formes au sol gardées au plus : un objet qu'on glisse en ajoute une à chaque mouvement.
const FORMES_GARDEES: usize = 256;

/// Les formes au sol déjà calculées : la souris les relit à chaque image, alors qu'elles ne changent qu'avec l'objet, le
/// milieu de la chaussée ou u.
#[derive(Default)]
pub struct FormesAuSol {
    /// Ce dont toutes dépendent.
    selon: Option<(Milieu, f64)>,
    faites: Vec<(Objet, Arc<Forme>)>,
}

/// Décalage (m) à une abscisse.
type Axe<'a> = Box<dyn Fn(f64) -> f64 + 'a>;

/// Décalage à chaque abscisse et largeur (m) d'une bande (sa ligne), d'une ligne ou d'un aplat ; `None` pour une
/// marque ou un panneau.
fn axe_de_ligne<'a>(
    calcul: &Calcul,
    objet: &'a Objet,
    milieu: &'a Milieu,
    u_cm: f64,
) -> Option<(Axe<'a>, f64)> {
    match objet {
        Objet::Bande(bande) => {
            let largeur = largeur_de_ligne(LARGEUR_LIGNE_DE_BANDE_U, u_cm);
            let axe = calcul.cote() * (bande.largeur + largeur / 2.0);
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

/// Forme de `objet`, u valant `u_cm` cm ; `None` sans ligne de référence ou hors de ses bouts, sauf pour un panneau au
/// carrefour, qui s'en passe.
pub fn forme(
    calcul: &Calcul,
    objet: &Objet,
    milieu: Option<&Milieu>,
    u_cm: f64,
    importes: Importes,
) -> Option<Arc<Forme>> {
    if let Objet::Panneau(panneau) = objet {
        let formes = silhouettes(calcul, milieu, importes, panneau);
        return (!formes.is_empty()).then(|| Arc::new(Forme::Panneau(formes)));
    }
    let milieu = milieu?;
    let mut gardees = calcul.formes.borrow_mut();
    let a_jour = |(m, u): &(Milieu, f64)| m == milieu && *u == u_cm;
    if !gardees.selon.as_ref().is_some_and(a_jour) || gardees.faites.len() >= FORMES_GARDEES {
        *gardees = FormesAuSol {
            selon: Some((milieu.clone(), u_cm)),
            faites: Vec::new(),
        };
    }
    if let Some((_, faite)) = gardees.faites.iter().find(|(o, _)| o == objet) {
        return Some(Arc::clone(faite));
    }
    let faite = Arc::new(forme_au_sol(calcul, objet, milieu, u_cm)?);
    gardees.faites.push((*objet, Arc::clone(&faite)));
    Some(faite)
}

fn forme_au_sol(calcul: &Calcul, objet: &Objet, milieu: &Milieu, u_cm: f64) -> Option<Forme> {
    let (premier, dernier) = calcul.etendue()?;
    let (debut, fin) = match objet {
        Objet::Bande(bande) => (bande.debut, bande.fin),
        Objet::Ligne(ligne) => (ligne.debut, ligne.fin),
        Objet::Aplat(aplat) => (aplat.debut, aplat.fin),
        Objet::Marque(marque) => {
            let (largeur, longueur) = marque.motif.dimensions();
            let demi = longueur / 2.0;
            let pas = longueur / f64::from(STATIONS_D_UNE_MARQUE - 1);
            let decalages = [-0.5, 0.5].map(|c| marque.decalage + c * largeur);
            let stations: Vec<[Sommet; 2]> = (0..STATIONS_D_UNE_MARQUE)
                .map(|k| marque.abscisse - demi + f64::from(k) * pas)
                .filter_map(|s| calcul.stations(s, s, |_| decalages).into_iter().next())
                .collect();
            let mut pourtour = directions(&stations, 0);
            pourtour.extend(directions(&stations, 1).into_iter().rev());
            return Some(Forme::Marque(pourtour));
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
    let (axe, largeur) = axe_de_ligne(calcul, objet, milieu, u_cm)?;
    if fin <= debut {
        return None;
    }
    let stations = calcul.stations(debut, fin, |x| {
        let axe = axe(x);
        [axe, axe - largeur / 2.0, axe + largeur / 2.0]
    });
    Some(Forme::Ligne(
        stations
            .iter()
            .map(|s| s.map(|sommet| sommet.direction))
            .collect(),
    ))
}
