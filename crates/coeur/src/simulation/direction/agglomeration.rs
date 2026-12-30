// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Panneaux d'entrée EB10 et de sortie EB20 d'agglomération (`eb.py`).

use super::cartouche::cartouche;
use super::dimensions::{UNITES_PAR_MM, gamme_inferieure, normaliser};
use super::ligne::{Ligne, vectoriser};
use super::polices::Police;
use super::trace::{
    BLANC, NOIR, ROUGE, assembler, barre_de_sortie, borde, ecrire, plein, rect_arrondi,
};
use super::{Compose, facultative, saisie};

/// Prépositions admises devant la commune, les plus longues d'abord.
const PREPOSITIONS: [&str; 8] = ["de la ", "de l’", "de l'", "des ", "du ", "de ", "d’", "d'"];

/// (préposition, nom) d'une commune saisie avec sa préposition en minuscules.
fn lire_commune(commune: &str) -> Result<(&str, &str), String> {
    PREPOSITIONS
        .iter()
        .find_map(|p| {
            let nom = commune.strip_prefix(p)?;
            let valide = !nom.contains('\n') && nom.starts_with(|c: char| !c.is_whitespace());
            valide.then(|| (commune[..p.len()].trim(), nom))
        })
        .ok_or_else(|| {
            concat!(
                "La commune s'écrit avec sa préposition en minuscules : ",
                "« de SAINT-AUBIN », « d'ARCEAU »…"
            )
            .into()
        })
}

pub fn composer(
    sortie: bool,
    nom: &str,
    commune: Option<&str>,
    route: Option<&str>,
    hb: f64,
) -> Result<Compose, String> {
    let nom = saisie(nom, "Nom")?;
    let commune = facultative(commune, "Commune")?;
    let code = if sortie { "EB20" } else { "EB10" };
    // Fond clair : Hc = Hb.
    let hc = hb * UNITES_PAR_MM;
    let petit = gamme_inferieure(gamme_inferieure(hb)) * UNITES_PAR_MM;
    let cartouche = cartouche(route, hb, code, &["E42", "E43", "E44", "E47"])?;

    // Lignes : (écart au-dessus, hauteur, ligne) ; proportions relevées sur `EB10.svg`.
    let mut lignes: Vec<(f64, f64, Ligne)> =
        vec![(0.0, hc, vectoriser(Police::L1, nom, hc, false)?)];
    if let Some(commune) = commune {
        let (preposition, nom_commune) = lire_commune(commune)?;
        let rattachement = format!("commune {preposition}");
        let rattachement = vectoriser(Police::L4Clair, &rattachement, petit, false)?;
        lignes.push((0.36 * hc, petit, rattachement));
        let nom_commune = vectoriser(Police::L1, nom_commune, petit, false)?;
        lignes.push((0.31 * hc, petit, nom_commune));
    }

    // Cadre : liseré blanc et bordure rouge (EB10) ou listel noir jusqu'au bord (EB20).
    let (lisere, bord, marge_v, marge_l) = if sortie {
        (0.0, 0.16 * hc, 0.42 * hc, 0.80 * hc)
    } else {
        (0.126 * hc, 0.333 * hc, 0.48 * hc, 0.48 * hc)
    };
    let cadre = lisere + bord;
    let h_texte: f64 = lignes.iter().map(|l| l.0 + l.1).sum();
    let largeur_texte = lignes.iter().map(|l| l.2.largeur()).fold(0.0, f64::max);
    let w = largeur_texte + 2.0 * (marge_l + cadre);
    let h = h_texte + 2.0 * (marge_v + cadre);
    let (longueur, hauteurs) = normaliser(&[h / UNITES_PAR_MM], |_| w / UNITES_PAR_MM, false);
    let (w, h) = (longueur * UNITES_PAR_MM, hauteurs[0] * UNITES_PAR_MM);

    let mut elements = Vec::new();
    let (mut x_p, mut y_p, mut w_total) = (0.0, 0.0, w);
    if let Some(cartouche) = cartouche {
        w_total = w.max(cartouche.largeur);
        x_p = (w_total - w) / 2.0;
        y_p = cartouche.hauteur + 0.02 * hc;
        elements = cartouche.dessiner(w_total / 2.0 - cartouche.largeur / 2.0, y_p);
    }

    let rect = |retrait: f64, rayon: f64| {
        let [x, y] = [x_p + retrait, y_p + retrait];
        rect_arrondi(x, y, w - 2.0 * retrait, h - 2.0 * retrait, [rayon; 4])
    };
    if sortie {
        elements.push(borde(NOIR, &rect(0.0, 0.44 * hc)));
        elements.push(plein(BLANC, &rect(cadre, 0.28 * hc)));
    } else {
        elements.push(borde(BLANC, &rect(0.0, 0.40 * hc)));
        elements.push(plein(ROUGE, &rect(lisere, 0.28 * hc)));
        elements.push(plein(BLANC, &rect(cadre, 0.0)));
    }
    let mut y = y_p + (h - h_texte) / 2.0;
    for (ecart, hauteur, ligne) in &lignes {
        y += ecart + hauteur;
        elements.push(ecrire(ligne, x_p + (w - ligne.largeur()) / 2.0, y, NOIR));
    }
    if sortie {
        let interieur = [x_p + cadre, y_p + cadre, w - 2.0 * cadre, h - 2.0 * cadre];
        elements.push(barre_de_sortie(interieur, 0.28 * hc, 0.28 * hc));
    }
    let mut compose = assembler(
        w_total / UNITES_PAR_MM,
        (y_p + h) / UNITES_PAR_MM,
        &elements,
    )
    .une_seule_partie();
    compose.cartouche = y_p / UNITES_PAR_MM / 1000.0;
    Ok(compose)
}
