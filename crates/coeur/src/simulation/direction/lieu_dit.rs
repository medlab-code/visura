// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Panneau de localisation d'un lieu traversé E31, blanc sur fond noir (`localisation.py`, `generer_e30`).

use super::dimensions::{UNITES_PAR_MM, gamme_inferieure, normaliser};
use super::ligne::vectoriser;
use super::polices::Police;
use super::trace::{BLANC, NOIR, assembler, borde, ecrire, rect_arrondi};
use super::{Compose, LIGNES_MAX, TEXTE_MAX, saisie};

/// Coins, en multiples de Hc : ceux des EB10, plus ronds que sur les SVG du Cerema (choix de l'auteur).
const RAYON: f64 = 0.40;

/// Texte et hauteur de capitale (mm) d'une ligne : « ~~ » la met en second rang, « ~ » est sans effet ici (tout est en
/// italique).
fn lire_ligne(brut: &str, hb: f64) -> Result<(&str, f64), String> {
    let brut = saisie(brut, "Lieu-dit")?;
    let (texte, hauteur) = match brut.strip_prefix("~~") {
        Some(reste) => (reste, gamme_inferieure(hb)),
        None => (brut.strip_prefix('~').unwrap_or(brut), hb),
    };
    if a_une_distance(texte) {
        return Err("Un lieu-dit ne porte pas de distance.".into());
    }
    Ok((texte.trim(), hauteur))
}

/// « nom:12 » est une distance pour le générateur.
fn a_une_distance(texte: &str) -> bool {
    texte
        .rsplit_once(':')
        .is_some_and(|(_, distance)| super::fleches::valeur_km(distance.trim()).is_some())
}

pub fn composer(texte: &str, hb: f64) -> Result<Compose, String> {
    if texte.chars().nth(LIGNES_MAX * (TEXTE_MAX + 4)).is_some() {
        return Err("Lieu-dit : texte trop long.".into());
    }
    let brutes: Vec<&str> = texte.lines().filter(|l| !l.trim().is_empty()).collect();
    if brutes.is_empty() {
        return Err("Lieu-dit : le texte est vide.".into());
    }
    if brutes.len() > LIGNES_MAX {
        return Err(format!("Lieu-dit : {LIGNES_MAX} lignes au plus."));
    }

    // Exception de l'art. 99-1 de l'IISR (5e partie) : Hc = Hb malgré le fond foncé.
    let hc = hb * UNITES_PAR_MM;
    let marge = 0.38 * hc;
    let lignes = brutes
        .into_iter()
        .map(|brut| {
            let (texte, hauteur) = lire_ligne(brut, hb)?;
            let h = hauteur * UNITES_PAR_MM;
            Ok((vectoriser(Police::L4Fonce, texte, h, true)?, h))
        })
        .collect::<Result<Vec<_>, String>>()?;

    let h_bloc: f64 =
        lignes.iter().map(|l| l.1).sum::<f64>() + 0.50 * hc * (lignes.len() - 1) as f64;
    let w_texte = lignes.iter().map(|l| l.0.largeur()).fold(0.0, f64::max);
    let h_naturelle = h_bloc + 2.0 * marge;
    let w_naturelle = marge + w_texte + marge;
    let (longueur, hauteurs) = normaliser(
        &[h_naturelle / UNITES_PAR_MM],
        |_| w_naturelle / UNITES_PAR_MM,
        false,
    );
    let (w, h) = (longueur * UNITES_PAR_MM, hauteurs[0] * UNITES_PAR_MM);

    let fond = rect_arrondi(0.0, 0.0, w, h, [RAYON * hc; 4]);
    let mut elements = vec![borde(NOIR, &fond)];
    // L'espace ajouté par la normalisation est réparti : le contenu reste centré.
    let x_texte = marge + (w - w_naturelle) / 2.0;
    let mut y = marge + (h - h_naturelle) / 2.0;
    for (ligne, hauteur) in &lignes {
        let x = x_texte + (w_texte - ligne.largeur()) / 2.0;
        elements.push(ecrire(ligne, x, y + hauteur, BLANC));
        y += hauteur + 0.50 * hc;
    }
    Ok(assembler(w / UNITES_PAR_MM, h / UNITES_PAR_MM, &elements).une_seule_partie())
}
