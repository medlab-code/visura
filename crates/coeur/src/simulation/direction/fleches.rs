// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Panneaux de position à pointe de flèche D21a et D21b (`d21.py`, `mentions.py`).

use super::cartouche::{Cartouche, cartouche};
use super::dimensions::{UNITES_PAR_MM, gamme_superieure, normaliser};
use super::ligne::{Ligne, vectoriser};
use super::polices::Police;
use super::trace::{BLANC, BLEU, JAUNE, NOIR, VERT, assembler, borde, ecrire, plein};
use super::{Compose, Fond, LAMES_MAX, Lame, MENTIONS_MAX, Mention, Sens, facultative, saisie};

// Lame à pointe pleine, en multiples de sa hauteur (cf. `KD21a.svg`).
const EPAULE: f64 = 0.55; // recul de l'épaule depuis le bout de la lame
const SOMMET_EXT: f64 = 0.70; // avancée du sommet virtuel extérieur depuis l'épaule
const SOMMET_INT: f64 = 0.35; // avancée du sommet vif intérieur depuis l'épaule

pub(super) struct StyleFond {
    pub nom: &'static str,
    pub fond: &'static str,
    /// Couleur du listel et du texte.
    pub encre: &'static str,
    droite: Police,
    italique: Police,
    fonce: bool,
}

impl StyleFond {
    /// Hauteur Hc des lettres, en mm : une gamme de plus sur fond foncé (IISR 5e partie, art. 83).
    pub fn hc(&self, hb: f64) -> f64 {
        if self.fonce { gamme_superieure(hb) } else { hb }
    }

    pub fn police(&self, italique: bool) -> Police {
        if italique { self.italique } else { self.droite }
    }
}

pub(super) fn style(fond: Fond) -> StyleFond {
    let (nom, fond, fonce) = match fond {
        Fond::Bleu => ("bleu", BLEU, true),
        Fond::Vert => ("vert", VERT, true),
        Fond::Blanc => ("blanc", BLANC, false),
        Fond::Jaune => ("jaune", JAUNE, false),
    };
    StyleFond {
        nom,
        fond,
        encre: if fonce { BLANC } else { NOIR },
        droite: if fonce { Police::L2 } else { Police::L1 },
        italique: if fonce {
            Police::L4Fonce
        } else {
            Police::L4Clair
        },
        fonce,
    }
}

pub fn code(lames: &[Lame]) -> &'static str {
    let avec = lames
        .iter()
        .flat_map(|l| &l.mentions)
        .any(|m| m.distance.as_deref().is_some_and(|d| !d.trim().is_empty()));
    if avec { "D21a" } else { "D21b" }
}

/// Distance en kilomètres : un nombre, suivi au besoin de « km » ou « m ».
pub fn valeur_km(distance: &str) -> Option<f64> {
    let bas = distance.to_ascii_lowercase();
    let (nombre, diviseur) = if let Some(n) = bas.strip_suffix("km") {
        (n.trim_end(), 1.0)
    } else if let Some(n) = bas.strip_suffix('m') {
        (n.trim_end(), 1000.0)
    } else {
        (bas.as_str(), 1.0)
    };
    let (entier, decimales) = match nombre.split_once(['.', ',']) {
        Some((e, d)) => (e, Some(d)),
        None => (nombre, None),
    };
    let chiffres = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit());
    if !chiffres(entier) || decimales.is_some_and(|d| !chiffres(d)) {
        return None;
    }
    let valeur: f64 = nombre.replace(',', ".").parse().ok()?;
    Some(valeur / diviseur)
}

struct LigneDeLame {
    texte: Ligne,
    distance: Option<Ligne>,
}

struct LameMesuree {
    style: StyleFond,
    hc: f64,
    lignes: Vec<LigneDeLame>,
    hauteur: f64,
    h_bloc: f64,
    largeur_sans_pointe: f64,
}

/// Contrôle les distances : elles ne décroissent pas vers le bas (IISR 5e partie, art. 81-1 § C).
fn lire_distances<'a>(
    nom_fond: &str,
    mentions: &'a [Mention],
) -> Result<Vec<Option<&'a str>>, String> {
    let mut precedente: Option<(f64, &str)> = None;
    mentions
        .iter()
        .map(|mention| {
            let Some(distance) = facultative(mention.distance.as_deref(), "Distance")? else {
                return Ok(None);
            };
            let km = valeur_km(distance).ok_or_else(|| {
                format!("Distance non reconnue : « {distance} » (« 12 », « 2,5 » ou « 500 m »).")
            })?;
            if let Some((avant, texte)) = precedente
                && km > avant
            {
                return Err(format!(
                    "Fond {nom_fond} : les distances décroissent de haut en bas ({texte} puis {distance})."
                ));
            }
            precedente = Some((km, distance));
            Ok(Some(distance))
        })
        .collect()
}

fn mesurer(lame: &Lame, hb: f64) -> Result<LameMesuree, String> {
    if lame.mentions.is_empty() {
        return Err("Chaque lame porte au moins une mention.".into());
    }
    if lame.mentions.len() > MENTIONS_MAX {
        return Err(format!("{MENTIONS_MAX} mentions au plus par lame."));
    }
    let style = style(lame.fond);
    let hc = style.hc(hb) * UNITES_PAR_MM;
    let distances = lire_distances(style.nom, &lame.mentions)?;
    let lignes = lame
        .mentions
        .iter()
        .zip(distances)
        .map(|(mention, distance)| {
            let police = style.police(mention.italique);
            let texte = vectoriser(police, saisie(&mention.texte, "Destination")?, hc, true)?;
            let distance = distance
                .map(|d| vectoriser(police, d, hc, false))
                .transpose()?;
            Ok(LigneDeLame { texte, distance })
        })
        .collect::<Result<Vec<_>, String>>()?;

    let n = lignes.len() as f64;
    let h_bloc = n * hc + (n - 1.0) * 0.50 * hc;
    let w_texte = lignes.iter().map(|l| l.texte.largeur()).fold(0.0, f64::max);
    let w_distance = lignes
        .iter()
        .filter_map(|l| l.distance.as_ref().map(Ligne::largeur))
        .fold(0.0, f64::max);
    let blanc_distance = if w_distance > 0.0 { 2.00 * hc } else { 0.0 };
    let contenu = w_texte + blanc_distance + w_distance;
    Ok(LameMesuree {
        hauteur: 2.0 * 0.125 * hc + 2.0 * 0.55 * hc + h_bloc,
        h_bloc,
        largeur_sans_pointe: 0.125 * hc + 2.0 * 0.50 * hc + contenu,
        style,
        hc,
        lignes,
    })
}

pub fn composer(
    sens: Sens,
    lames: &[Lame],
    route: Option<&str>,
    hb: f64,
) -> Result<Compose, String> {
    if lames.is_empty() {
        return Err("Au moins une lame est nécessaire.".into());
    }
    if lames.len() > LAMES_MAX {
        return Err(format!("{LAMES_MAX} lames au plus."));
    }
    // Ordre réglementaire des couleurs, de haut en bas (IISR 5e partie, art. 81-1 § C).
    let mut triees: Vec<(usize, &Lame)> = lames.iter().enumerate().collect();
    triees.sort_by_key(|(_, l)| l.fond as u8);
    let (rangs, triees): (Vec<usize>, Vec<&Lame>) = triees.into_iter().unzip();
    let mut mesurees = triees
        .into_iter()
        .map(|l| mesurer(l, hb))
        .collect::<Result<Vec<_>, _>>()?;

    let hc_max = mesurees.iter().map(|l| l.hc).fold(0.0, f64::max);
    let cartouche = cartouche(
        route,
        hc_max / UNITES_PAR_MM * 0.85,
        "D21",
        &["E41", "E42", "E43", "E44", "E45", "E47"],
    )?;
    let w_cartouche = cartouche.as_ref().map(|c| c.largeur);

    let hauteurs: Vec<f64> = mesurees.iter().map(|l| l.hauteur / UNITES_PAR_MM).collect();
    let largeur_pour = |hauteurs: &[f64]| {
        let reculs = hauteurs.iter().map(|h| EPAULE * h * UNITES_PAR_MM);
        let cartouche = w_cartouche.map(|w| w + reculs.clone().fold(0.0, f64::max));
        mesurees
            .iter()
            .zip(reculs)
            .map(|(l, r)| l.largeur_sans_pointe + r)
            .chain(cartouche)
            .fold(0.0, f64::max)
            / UNITES_PAR_MM
    };
    let (longueur, hauteurs) = normaliser(&hauteurs, largeur_pour, true);
    for (lame, hauteur) in mesurees.iter_mut().zip(hauteurs) {
        lame.hauteur = hauteur * UNITES_PAR_MM;
    }

    // Longueur commune : talons et pointes alignés.
    let w = longueur * UNITES_PAR_MM;
    let mut elements = Vec::new();
    let mut y = 0.0;
    if let Some(cartouche) = &cartouche {
        elements = poser_cartouche(cartouche, sens, w, &mesurees);
        y = cartouche.hauteur + 0.28 * hc_max;
    }
    let haut_du_cartouche = y;
    let mut places = Vec::new();
    for (rang, (partie, lame)) in rangs.into_iter().zip(&mesurees).enumerate() {
        if rang > 0 {
            y += 0.35 * hc_max;
        }
        dessiner(lame, sens, y, w, &mut elements);
        places.push((partie, [0.0, y, w, lame.hauteur]));
        y += lame.hauteur;
    }
    let mut compose = assembler(longueur, y / UNITES_PAR_MM, &elements);
    compose.cartouche = haut_du_cartouche / UNITES_PAR_MM / 1000.0;
    for (partie, rect) in places {
        compose.ajouter_une_zone(partie, rect);
    }
    Ok(compose)
}

/// Cartouche centré sur la partie rectangulaire commune à toutes les lames.
fn poser_cartouche(
    cartouche: &Cartouche,
    sens: Sens,
    w: f64,
    lames: &[LameMesuree],
) -> Vec<String> {
    let recul = EPAULE * lames.iter().map(|l| l.hauteur).fold(0.0, f64::max);
    let centre = (w - recul) / 2.0;
    let centre = match sens {
        Sens::Droite => centre,
        Sens::Gauche => recul + centre,
    };
    cartouche.dessiner(centre - cartouche.largeur / 2.0)
}

fn dessiner(lame: &LameMesuree, sens: Sens, y: f64, w: f64, elements: &mut Vec<String>) {
    let (hc, h) = (lame.hc, lame.hauteur);
    let ep = 0.125 * hc;
    let [exterieur, interieur] = contours(y, w, h, sens, 0.34 * hc, ep);
    elements.push(borde(lame.style.encre, &exterieur));
    elements.push(plein(lame.style.fond, &interieur));

    let marge = 0.50 * hc;
    let recul = EPAULE * h;
    let mut y_ligne = y + (h - lame.h_bloc) / 2.0;
    for ligne in &lame.lignes {
        let w_distance = ligne.distance.as_ref().map_or(0.0, Ligne::largeur);
        // Pointe à gauche : distance côté pointe, mentions alignées à droite contre le talon.
        let (x_texte, fin_distance) = match sens {
            Sens::Droite => (ep + marge, w - recul - 0.50 * hc),
            Sens::Gauche => (
                w - ep - marge - ligne.texte.largeur(),
                recul + 0.50 * hc + w_distance,
            ),
        };
        let base = y_ligne + hc;
        elements.push(ecrire(&ligne.texte, x_texte, base, lame.style.encre));
        if let Some(distance) = &ligne.distance {
            let x = fin_distance - distance.largeur();
            elements.push(ecrire(distance, x, base, lame.style.encre));
        }
        y_ligne += hc + 0.50 * hc;
    }
}

/// Contour extérieur (listel) et fond intérieur d'une lame.
fn contours(y0: f64, w: f64, h: f64, sens: Sens, r_talon: f64, ep: f64) -> [String; 2] {
    let cy = y0 + h / 2.0;
    let yb = y0 + h;
    let x_sh = w - EPAULE * h; // épaule, commune aux deux contours
    let lg = SOMMET_EXT.hypot(0.50);
    let (ux, uy) = (SOMMET_EXT / lg, 0.50 / lg);
    let x_som = x_sh + SOMMET_EXT * h;
    let theta = 0.50_f64.atan2(SOMMET_EXT);
    let r_p = 0.208 * h;
    let d_p = r_p / theta.tan(); // longueur de tangence depuis le sommet
    let r_sh = 0.08 * h;
    let d_sh = r_sh * (theta / 2.0).tan();

    let mx = |x: f64| {
        let x = match sens {
            Sens::Droite => x,
            Sens::Gauche => w - x,
        };
        format!("{x:.1}")
    };
    let sweep = u8::from(sens == Sens::Droite);
    let arc = |r: f64, ex: f64, ey: f64| {
        if r <= 0.1 {
            format!("L {},{ey:.1}", mx(ex))
        } else {
            format!("A {r:.1},{r:.1} 0 0 {sweep} {},{ey:.1}", mx(ex))
        }
    };
    let talon = |x_g: f64, y_h: f64, y_bas: f64, r: f64| {
        [
            format!("L {},{y_bas:.1}", mx(x_g + r)),
            arc(r, x_g, y_bas - r),
            format!("L {},{:.1}", mx(x_g), y_h + r),
            arc(r, x_g + r, y_h),
            "Z".into(),
        ]
    };

    let mut exterieur = vec![
        format!("M {},{y0:.1}", mx(r_talon)),
        format!("L {},{y0:.1}", mx(x_sh - d_sh)),
        arc(r_sh, x_sh + d_sh * ux, y0 + d_sh * uy),
        format!("L {},{:.1}", mx(x_som - d_p * ux), cy - d_p * uy),
        arc(r_p, x_som - d_p * ux, cy + d_p * uy),
        format!("L {},{:.1}", mx(x_sh + d_sh * ux), yb - d_sh * uy),
        arc(r_sh, x_sh - d_sh, yb),
    ];
    exterieur.extend(talon(0.0, y0, yb, r_talon));
    let r_int = (r_talon - ep).max(0.0);
    let mut interieur = vec![
        format!("M {},{:.1}", mx(ep + r_int), y0 + ep),
        format!("L {},{:.1}", mx(x_sh), y0 + ep),
        format!("L {},{cy:.1}", mx(x_sh + SOMMET_INT * h)),
        format!("L {},{:.1}", mx(x_sh), yb - ep),
    ];
    interieur.extend(talon(ep, y0 + ep, yb - ep, r_int));
    [exterieur.join(" "), interieur.join(" ")]
}
