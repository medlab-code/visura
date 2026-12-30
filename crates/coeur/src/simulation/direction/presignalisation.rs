// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Panneaux de présignalisation courante D43 (`d43.py`) : des registres superposés, chacun avec sa flèche.

use super::cartouche::cartouche;
use super::dimensions::{UNITES_PAR_MM, normaliser};
use super::fleches::{StyleFond, style};
use super::ligne::Ligne;
use super::trace::{assembler, borde, ecrire, plein, rect_arrondi};
use super::{Compose, Fleche, REGISTRES_MAX, Registre, composer_les_destinations};

/// Flèche tout droit, en multiples de Hc (relevée sur `D43a.svg`), dans 1,5 × 2.
const DROITE_EN_L_AIR: [[f64; 2]; 9] = [
    [0.50, 2.00],
    [0.50, 0.95],
    [0.00, 1.45],
    [0.00, 0.75],
    [0.75, 0.00],
    [1.50, 0.75],
    [1.50, 1.45],
    [1.00, 0.95],
    [1.00, 2.00],
];
/// Flèche oblique vers la droite, dans un carré de [`COTE_OBLIQUE`].
const OBLIQUE: [[f64; 2]; 9] = [
    [0.000, 1.238],
    [0.743, 0.496],
    [0.035, 0.496],
    [0.531, 0.000],
    [1.591, 0.000],
    [1.591, 1.059],
    [1.095, 1.555],
    [1.095, 0.848],
    [0.353, 1.591],
];
const COTE_OBLIQUE: f64 = 1.591;

/// Sommets et (largeur, hauteur) d'une flèche, en multiples de Hc.
fn forme(fleche: Fleche) -> ([[f64; 2]; 9], [f64; 2]) {
    let oblique = [COTE_OBLIQUE; 2];
    match fleche {
        Fleche::ToutDroit => (DROITE_EN_L_AIR, [1.50, 2.00]),
        Fleche::Droite => (DROITE_EN_L_AIR.map(|[u, v]| [2.00 - v, u]), [2.00, 1.50]),
        Fleche::Gauche => (DROITE_EN_L_AIR.map(|[u, v]| [v, 1.50 - u]), [2.00, 1.50]),
        Fleche::ObliqueDroite => (OBLIQUE, oblique),
        Fleche::ObliqueGauche => (OBLIQUE.map(|[u, v]| [COTE_OBLIQUE - u, v]), oblique),
    }
}

struct Mesure {
    style: StyleFond,
    fleche: Fleche,
    /// Hauteur des lettres, en unités SVG.
    hc: f64,
    lignes: Vec<Ligne>,
    hauteur: f64,
    largeur_minimale: f64,
}

impl Mesure {
    fn hauteur_du_texte(&self) -> f64 {
        let n = self.lignes.len() as f64;
        n * self.hc + (n - 1.0) * 0.50 * self.hc
    }
}

fn mesurer(registre: &Registre, hb: f64) -> Result<Mesure, String> {
    let style = style(registre.fond);
    let hc = style.hc(hb) * UNITES_PAR_MM;
    let lignes = composer_les_destinations(&registre.mentions, &style, hc)?;
    let [fw, fh] = forme(registre.fleche).1.map(|c| c * hc);
    let texte = lignes.iter().map(Ligne::largeur).fold(0.0, f64::max);
    let ep = 0.125 * hc;
    let mut mesure = Mesure {
        style,
        fleche: registre.fleche,
        hc,
        lignes,
        hauteur: 0.0,
        largeur_minimale: 2.0 * ep + 2.0 * 0.50 * hc + fw + 1.00 * hc + texte,
    };
    mesure.hauteur = 2.0 * ep + 2.0 * 0.50 * hc + mesure.hauteur_du_texte().max(fh);
    Ok(mesure)
}

pub fn composer(registres: &[Registre], route: Option<&str>, hb: f64) -> Result<Compose, String> {
    if registres.is_empty() {
        return Err("Au moins un registre est nécessaire.".into());
    }
    if registres.len() > REGISTRES_MAX {
        return Err(format!("{REGISTRES_MAX} registres au plus."));
    }
    let mut mesures = registres
        .iter()
        .map(|r| mesurer(r, hb))
        .collect::<Result<Vec<_>, _>>()?;

    let hc_max = mesures.iter().map(|m| m.hc).fold(0.0, f64::max);
    // Pas de cartouche E46 sur un D43 (IISR 5e partie, art. 99-4).
    let cartouche = cartouche(
        route,
        hc_max / UNITES_PAR_MM * 0.85,
        "D43",
        &["E41", "E42", "E43", "E44", "E45", "E47"],
    )?;
    let w = mesures
        .iter()
        .map(|m| m.largeur_minimale)
        .chain(cartouche.as_ref().map(|c| c.largeur))
        .fold(0.0, f64::max);
    let hauteurs: Vec<f64> = mesures.iter().map(|m| m.hauteur / UNITES_PAR_MM).collect();
    let (longueur, hauteurs) = normaliser(&hauteurs, |_| w / UNITES_PAR_MM, false);
    for (mesure, hauteur) in mesures.iter_mut().zip(hauteurs) {
        mesure.hauteur = hauteur * UNITES_PAR_MM;
    }

    let w = longueur * UNITES_PAR_MM;
    let mut elements = Vec::new();
    let mut y = 0.0;
    if let Some(cartouche) = &cartouche {
        y = cartouche.hauteur + 0.28 * hc_max;
        elements = cartouche.dessiner((w - cartouche.largeur) / 2.0, y);
    }
    let haut_du_cartouche = y;
    let mut places = Vec::new();
    for (rang, mesure) in mesures.iter().enumerate() {
        if rang > 0 {
            // Deux flèches de même direction se suivent de plus près.
            let serre = mesures[rang - 1].fleche == mesure.fleche;
            y += if serre { 0.38 } else { 0.65 } * hc_max;
        }
        dessiner(mesure, y, w, &mut elements);
        places.push((rang, [0.0, y, w, mesure.hauteur]));
        y += mesure.hauteur;
    }
    let mut compose = assembler(longueur, y / UNITES_PAR_MM, &elements);
    compose.cartouche = haut_du_cartouche / UNITES_PAR_MM / 1000.0;
    for (partie, rect) in places {
        compose.ajouter_une_zone(partie, rect);
    }
    Ok(compose)
}

/// Un registre de largeur `w`, son bord haut en `y`.
fn dessiner(mesure: &Mesure, y: f64, w: f64, elements: &mut Vec<String>) {
    let (hc, h) = (mesure.hc, mesure.hauteur);
    let ep = 0.125 * hc;
    let r = 0.34 * hc;
    let r_int = (r - ep).max(0.0);
    let cadre = rect_arrondi(0.0, y, w, h, [r; 4]);
    elements.push(borde(mesure.style.encre, &cadre));
    let fond = rect_arrondi(ep, y + ep, w - 2.0 * ep, h - 2.0 * ep, [r_int; 4]);
    elements.push(plein(mesure.style.fond, &fond));

    let marge = 0.50 * hc;
    let (points, [fw, fh]) = forme(mesure.fleche);
    let a_droite = !matches!(mesure.fleche, Fleche::Gauche | Fleche::ObliqueGauche);
    let x_fleche = if a_droite {
        w - ep - marge - fw * hc
    } else {
        ep + marge
    };
    let y_fleche = y + (h - fh * hc) / 2.0;
    let points: Vec<String> = points
        .iter()
        .enumerate()
        .map(|(i, [u, v])| {
            let commande = if i == 0 { 'M' } else { 'L' };
            format!(
                "{commande} {:.1},{:.1}",
                x_fleche + u * hc,
                y_fleche + v * hc
            )
        })
        .collect();
    elements.push(plein(mesure.style.encre, &(points.join(" ") + " Z")));

    let mut base = y + (h - mesure.hauteur_du_texte()) / 2.0 + hc;
    for ligne in &mesure.lignes {
        // Flèche à droite : texte aligné à gauche ; flèche à gauche : texte aligné à droite.
        let x = if a_droite {
            ep + marge
        } else {
            w - ep - marge - ligne.largeur()
        };
        elements.push(ecrire(ligne, x, base, mesure.style.encre));
        base += hc + 0.50 * hc;
    }
}
