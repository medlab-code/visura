// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Cartouches de numéro de route E41 à E45 et E47, posés au-dessus d'un panneau (`cartouches.py`). Le E46 (rocade)
//! n'est pas porté.

use super::dimensions::UNITES_PAR_MM;
use super::facultative;
use super::ligne::vectoriser;
use super::polices::Police;
use super::trace::{
    BLANC, CONTOUR, CYAN, JAUNE, NOIR, ROUGE, VERT, borde, plein, pose, rect_arrondi,
};

/// Couleurs du petit support galvanisé reliant le cartouche au panneau du dessous.
const SUPPORT_BORD: &str = "#787d82";
const SUPPORT_CENTRE: &str = "#969ba0";
/// Largeur maximale (mm) du support vertical de liaison, alignée sur un mât de 40 mm.
const LARGEUR_SUPPORT_MM: f64 = 40.0;

struct Style {
    code: &'static str,
    fond: &'static str,
    texte: &'static str,
    listel: Option<&'static str>,
    police: Police,
}

/// Style du cartouche, déduit de la lettre du numéro (« D 974 » → E43).
fn style(numero: &str) -> Option<Style> {
    let initiale = numero.chars().next()?.to_ascii_uppercase();
    let (code, fond, texte, police) = match initiale {
        'E' => ("E41", VERT, BLANC, Police::L2),
        'A' | 'N' | 'T' => ("E42", ROUGE, BLANC, Police::L2),
        'D' => ("E43", JAUNE, NOIR, Police::L1),
        'C' | 'V' | 'R' => ("E44", BLANC, NOIR, Police::L1),
        'F' => ("E45", VERT, BLANC, Police::L2),
        'M' => ("E47", CYAN, BLANC, Police::L2),
        _ => return None,
    };
    Some(Style {
        code,
        fond,
        texte,
        listel: (code == "E44").then_some(CONTOUR),
        police,
    })
}

/// Cartouche mesuré, prêt à être posé.
pub struct Cartouche {
    style: Style,
    hc: f64,
    pub largeur: f64,
    pub hauteur: f64,
    largeur_texte: f64,
    /// (tracé, décalage de l'origine dans le texte)
    jetons: Vec<(String, f64)>,
}

/// Mesure le cartouche de `route` pour une hauteur Hc en mm ; aucun si le champ est blanc. `admis` : codes acceptés
/// sur le panneau `panneau`.
pub fn cartouche(
    route: Option<&str>,
    hc: f64,
    panneau: &str,
    admis: &[&str],
) -> Result<Option<Cartouche>, String> {
    let Some(numero) = facultative(route, "Route")? else {
        return Ok(None);
    };
    let style = style(numero).ok_or_else(|| {
        "Numéro de route non reconnu : il commence par A, C, D, E, F, M, N, R, T ou V.".to_string()
    })?;
    if !admis.contains(&style.code) {
        return Err(format!(
            "Cartouche {} non admis sur un {panneau} (IISR 5e partie, art. 99-2).",
            style.code
        ));
    }
    let h_texte = hc * UNITES_PAR_MM;
    let mut largeur_texte = 0.0;
    let mut jetons = Vec::new();
    for (rang, jeton) in numero.split_whitespace().enumerate() {
        let ligne = vectoriser(style.police, jeton, h_texte, false)?;
        if rang > 0 {
            largeur_texte += 0.45 * h_texte;
        }
        let largeur = ligne.largeur();
        jetons.push((ligne.d, largeur_texte - ligne.xmin));
        largeur_texte += largeur;
    }
    let hc = hc * UNITES_PAR_MM;
    Ok(Some(Cartouche {
        style,
        hc,
        largeur: (3.10 * hc).max(largeur_texte + 2.0 * 0.35 * hc),
        hauteur: 1.60 * hc,
        largeur_texte,
        jetons,
    }))
}

impl Cartouche {
    /// Éléments SVG, coin haut gauche en (`x`, 0), avec un petit support vertical galvanisé jusqu'à `y_panneau`.
    pub fn dessiner(&self, x: f64, y_panneau: f64) -> Vec<String> {
        let (w, h, hc) = (self.largeur, self.hauteur, self.hc);
        let rayon = 0.25 * hc;
        let fond = rect_arrondi(x, 0.0, w, h, [rayon, rayon, 0.0, 0.0]);
        let mut elements = Vec::new();
        if y_panneau > h {
            let largeur = (LARGEUR_SUPPORT_MM * UNITES_PAR_MM).min(0.28 * w);
            let y0 = h - 2.0 * UNITES_PAR_MM;
            let y1 = y_panneau + 4.0 * UNITES_PAR_MM;
            let x_s = x + (w - largeur) / 2.0;
            elements.push(plein(
                SUPPORT_BORD,
                &rect_arrondi(x_s, y0, largeur, y1 - y0, [0.0; 4]),
            ));
            let centre = 0.62 * largeur;
            elements.push(plein(
                SUPPORT_CENTRE,
                &rect_arrondi(x + (w - centre) / 2.0, y0, centre, y1 - y0, [0.0; 4]),
            ));
        }
        if let Some(listel) = self.style.listel {
            let ep = (0.03 * hc).max(16.0);
            let r = (rayon - ep).max(0.0);
            let interieur = rect_arrondi(x + ep, ep, w - 2.0 * ep, h - 2.0 * ep, [r, r, 0.0, 0.0]);
            elements.push(plein(listel, &fond));
            elements.push(plein(self.style.fond, &interieur));
        } else {
            elements.push(borde(self.style.fond, &fond));
        }
        // Centrage optique horizontal sur la boîte du texte et vertical sur la capitale.
        let depart = x + (w - self.largeur_texte) / 2.0;
        let base = (h + hc) / 2.0;
        elements.extend(
            self.jetons
                .iter()
                .map(|(d, dx)| pose(d, depart + dx, base, self.style.texte)),
        );
        elements
    }
}
