// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Panneaux de hameaux, fermes et lieux-dits D29a (avec distance) et D29b (`d29.py`) : rectangle blanc dont la pointe
//! de flèche est dessinée par deux coins noirs. Proportions relevées sur l'annexe 8 de l'IISR (5e partie).

use super::dimensions::UNITES_PAR_MM;
use super::ligne::{Ligne, vectoriser};
use super::polices::Police;
use super::trace::{BLANC, NOIR, assembler, borde, ecrire, rect_arrondi};
use super::{Compose, Hameau, Sens, facultative, saisie};

pub const HAUTEURS: [f64; 3] = [62.5, 100.0, 125.0];

// En multiples de la hauteur H du panneau.
const PROFONDEUR_POINTE: f64 = 0.6;
const RAYON: f64 = 0.08; // celui des Dc29, plus rond que sur l'annexe (choix de l'auteur)
const ECART_PANNEAUX: f64 = 0.12;
// En multiples de Hc.
const MARGE: f64 = 0.5; // du talon au texte
const ECART_POINTE: f64 = 0.3; // entre le texte et les coins noirs
const ECART_DISTANCE: f64 = 1.0; // blanc minimal entre mention et distance
const INTERLIGNE: f64 = 0.5;
const MARGE_VERTICALE: f64 = 0.3;
const DECIMALE: f64 = 0.75; // virgule et décimales réduites
const ECART_VIRGULE: f64 = 0.1;

pub fn code(panneaux: &[Hameau]) -> &'static str {
    let avec = |d: &Option<String>| d.as_deref().is_some_and(|d| !d.trim().is_empty());
    let mentions = || panneaux.iter().flat_map(|p| &p.mentions);
    if mentions().all(|m| !avec(&m.distance)) {
        "D29b"
    } else if mentions().all(|m| avec(&m.distance)) {
        "D29a"
    } else {
        "D29"
    }
}

/// Distance sans unité : partie entière, puis virgule et décimales réduites.
struct Distance {
    entier: Ligne,
    decimales: Option<Ligne>,
}

fn lire_distance(distance: &str, hc: f64) -> Result<Distance, String> {
    let (entier, decimales) = match distance.split_once(['.', ',']) {
        Some((e, d)) => (e, Some(d)),
        None => (distance, None),
    };
    let chiffres = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit());
    if !chiffres(entier) || decimales.is_some_and(|d| !chiffres(d)) {
        return Err(format!(
            "Distance non reconnue : « {distance} » (un nombre sans unité : « 12 », « 2,5 »)."
        ));
    }
    Ok(Distance {
        entier: vectoriser(Police::L4Clair, entier, hc, false)?,
        decimales: decimales
            .map(|d| vectoriser(Police::L4Clair, &format!(",{d}"), DECIMALE * hc, false))
            .transpose()?,
    })
}

struct Mesuree {
    texte: Ligne,
    saisie: String,
    distance: Option<Distance>,
}

fn mesurer(panneau: &Hameau, hc: f64) -> Result<Vec<Mesuree>, String> {
    if !(1..=2).contains(&panneau.mentions.len()) {
        return Err("Une ou deux mentions par panneau.".into());
    }
    panneau
        .mentions
        .iter()
        .map(|mention| {
            let texte = saisie(&mention.texte, "Destination")?;
            let distance = facultative(mention.distance.as_deref(), "Distance")?;
            Ok(Mesuree {
                texte: vectoriser(Police::L4Clair, texte, hc, true)?,
                saisie: texte.into(),
                distance: distance.map(|d| lire_distance(d, hc)).transpose()?,
            })
        })
        .collect()
}

pub fn composer(panneaux: &[Hameau], hb: f64) -> Result<Compose, String> {
    if !(1..=4).contains(&panneaux.len()) {
        return Err("De 1 à 4 panneaux par ensemble.".into());
    }
    if code(panneaux) == "D29" {
        return Err("Donner une distance à toutes les mentions (D29a) ou à aucune (D29b).".into());
    }
    let hc = hb * UNITES_PAR_MM; // fond clair : Hc = Hb
    let infos = panneaux
        .iter()
        .map(|p| mesurer(p, hc))
        .collect::<Result<Vec<_>, _>>()?;

    // Longueurs admises par hauteur (tableau des D29, IISR 1re partie, art. 5-3 § 2).
    let nb_lignes = infos.iter().map(Vec::len).max().unwrap_or(1) as f64;
    let (haut, longueurs): (f64, &[f64]) = if nb_lignes == 1.0 && hb == HAUTEURS[0] {
        (120.0, &[400.0, 600.0, 800.0, 1000.0, 1200.0])
    } else {
        (250.0, &[800.0, 1000.0, 1200.0])
    };
    let h = haut * UNITES_PAR_MM;
    if (nb_lignes + INTERLIGNE * (nb_lignes - 1.0)) * hc + 2.0 * MARGE_VERTICALE * hc > h {
        return Err(format!(
            "{nb_lignes} mentions ne tiennent pas dans {haut} mm de haut : réduire la hauteur des lettres ou mettre une mention par panneau."
        ));
    }

    // Colonne des distances commune à l'ensemble.
    let distances = || infos.iter().flatten().filter_map(|l| l.distance.as_ref());
    let w_entier = distances().map(|d| d.entier.largeur()).fold(0.0, f64::max);
    let w_distance = w_entier
        + distances()
            .filter_map(|d| d.decimales.as_ref())
            .map(|d| ECART_VIRGULE * hc + d.largeur())
            .fold(0.0, f64::max);
    let colonne = if w_distance > 0.0 {
        ECART_DISTANCE * hc + w_distance
    } else {
        0.0
    };
    let reserve = PROFONDEUR_POINTE * h + ECART_POINTE * hc; // du bord à pointe au contenu
    let plus_longue = infos
        .iter()
        .flatten()
        .max_by(|a, b| a.texte.largeur().total_cmp(&b.texte.largeur()));
    let (largeur, nom) = plus_longue.map_or((0.0, ""), |l| (l.texte.largeur(), &l.saisie));
    let besoin = MARGE * hc + largeur + colonne + reserve;
    let longueur = longueurs
        .iter()
        .copied()
        .find(|v| v * UNITES_PAR_MM >= besoin - 0.01)
        .ok_or_else(|| {
            format!(
                "« {nom} » est trop long : il faudrait {:.0} mm, et un panneau de {haut} mm de haut en a {} au plus.",
                besoin / UNITES_PAR_MM,
                longueurs[longueurs.len() - 1]
            )
        })?;
    let w = longueur * UNITES_PAR_MM;

    let mut elements = Vec::new();
    let mut y = 0.0;
    let mut places = Vec::new();
    for (rang, (panneau, lignes)) in panneaux.iter().zip(&infos).enumerate() {
        if rang > 0 {
            y += ECART_PANNEAUX * h;
        }
        let gauche = panneau.sens == Sens::Gauche;
        let cadre = rect_arrondi(0.0, y, w, h, [RAYON * h; 4]);
        elements.push(borde(NOIR, &cadre));
        elements.push(borde(BLANC, &contour_pointe(y, w, h, gauche)));
        let n = lignes.len() as f64;
        let haut_texte = y + (h - (n + INTERLIGNE * (n - 1.0)) * hc) / 2.0;
        for (i, ligne) in lignes.iter().enumerate() {
            let base = haut_texte + (1.0 + (1.0 + INTERLIGNE) * i as f64) * hc;
            // À gauche : composition en miroir, textes non retournés.
            let x = if gauche {
                w - MARGE * hc - ligne.texte.largeur()
            } else {
                MARGE * hc
            };
            elements.push(ecrire(&ligne.texte, x, base, NOIR));
            if let Some(distance) = &ligne.distance {
                let colonne = if gauche {
                    reserve
                } else {
                    w - reserve - w_distance
                };
                // Les parties entières sont alignées à droite sur la virgule.
                let virgule = colonne + w_entier;
                let x = virgule - distance.entier.largeur();
                elements.push(ecrire(&distance.entier, x, base, NOIR));
                if let Some(decimales) = &distance.decimales {
                    let x = virgule + ECART_VIRGULE * hc;
                    elements.push(ecrire(decimales, x, base, NOIR));
                }
            }
        }
        places.push((rang, [0.0, y, w, h]));
        y += h;
    }
    let mut compose = assembler(longueur, y / UNITES_PAR_MM, &elements);
    for (partie, rect) in places {
        compose.ajouter_une_zone(partie, rect);
    }
    Ok(compose)
}

/// Fond blanc : coins arrondis côté talon, pointe au sommet adouci de l'autre (`dc.py`, `contour_pointe`).
fn contour_pointe(y: f64, w: f64, h: f64, gauche: bool) -> String {
    let r = RAYON * h;
    let base = w - PROFONDEUR_POINTE * h; // début des obliques
    let tangente = w - 0.053 * h; // raccord des obliques et de l'arrondi du sommet
    let mx = |x: f64| format!("{:.1}", if gauche { w - x } else { x });
    let sens = u8::from(!gauche);
    format!(
        "M {},{y:.1} L {},{y:.1} L {},{:.1} Q {},{:.1} {},{:.1} L {},{:.1} L {},{:.1} \
         A {r:.1},{r:.1} 0 0 {sens} {},{:.1} L {},{:.1} A {r:.1},{r:.1} 0 0 {sens} {},{y:.1} Z",
        mx(r),
        mx(base),
        mx(tangente),
        y + 0.425 * h,
        mx(w + 0.003 * h),
        y + 0.5 * h,
        mx(tangente),
        y + 0.575 * h,
        mx(base),
        y + h,
        mx(r),
        y + h,
        mx(0.0),
        y + h - r,
        mx(0.0),
        y + r,
        mx(r),
    )
}
