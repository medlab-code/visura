// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Contour, dans la photo, d'un objet posé : ce qu'on saisit à la souris et ce qu'on entoure.

use coeur::hauteur::Direction;
use coeur::simulation::milieu::Milieu;
use coeur::simulation::objets::{LARGEUR_LIGNE_DE_BANDE_U, Objet, largeur_de_ligne};

use crate::simulation::calcul::{Calcul, Sommet};
use crate::simulation::signaux::silhouettes;

/// Stations de chaque grand côté d'une marque : les deux bouts et trois entre eux, pour suivre un virage.
const STATIONS_D_UNE_MARQUE: u32 = 5;

pub enum Forme {
    /// Une ligne : son axe et ses deux bords, station par station.
    Ligne(Vec<[Option<Direction>; 3]>),
    /// Une marque : son pourtour fermé.
    Marque(Vec<Option<Direction>>),
    /// Un panneau : la silhouette de chaque exemplaire, fermée.
    Panneau(Vec<Vec<Direction>>),
}

/// Décalage (m) à une abscisse.
type Axe<'a> = Box<dyn Fn(f64) -> f64 + 'a>;

/// Décalage à chaque abscisse et largeur (m) de la ligne d'une bande ou d'une ligne ; `None` pour une marque.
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
        Objet::Marque(_) | Objet::Panneau(_) => None,
    }
}

fn directions<const N: usize>(stations: &[[Sommet; N]], colonne: usize) -> Vec<Option<Direction>> {
    stations.iter().map(|s| s[colonne].direction).collect()
}

/// Forme de `objet`, u valant `u_cm` cm ; `None` sans ligne de référence ou hors de ses bouts. `importees` : les
/// dimensions des dessins importés.
pub fn forme(
    calcul: &Calcul,
    objet: &Objet,
    milieu: &Milieu,
    u_cm: f64,
    importees: &[[f64; 2]],
) -> Option<Forme> {
    let (premier, dernier) = calcul.etendue()?;
    let (debut, fin) = match objet {
        Objet::Bande(bande) => (bande.debut, bande.fin),
        Objet::Ligne(ligne) => (ligne.debut, ligne.fin),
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
        Objet::Panneau(panneau) => {
            let formes = silhouettes(calcul, milieu, importees, panneau);
            return (!formes.is_empty()).then_some(Forme::Panneau(formes));
        }
    };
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
