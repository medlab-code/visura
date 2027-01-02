// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Contour, dans la photo, d'un objet posé : ce qu'on saisit à la souris et ce qu'on entoure.

use std::sync::Arc;

use coeur::hauteur::Direction;
use coeur::simulation::milieu::Milieu;
use coeur::simulation::objets::Objet;
use coeur::simulation::traces::{FormeAuSol, forme_au_sol as calculer_forme_au_sol};

use crate::simulation::calcul::Calcul;
use crate::simulation::signaux::{Importes, silhouettes};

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
    let reference = calcul.reference.as_ref()?;
    match calculer_forme_au_sol(
        &calcul.sol,
        reference,
        calcul.distance_fiable,
        objet,
        milieu,
        u_cm,
    )? {
        FormeAuSol::Ligne(stations) => Some(Forme::Ligne(stations)),
        FormeAuSol::Marque(pourtour) => Some(Forme::Marque(pourtour)),
    }
}
