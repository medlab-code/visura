// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Tracés SVG et document au 1:5 (`trace.py`), avec les couleurs de l'annexe des panneaux (`constantes.py`).

use super::Compose;
use super::dimensions::UNITES_PAR_MM;
use super::ligne::Ligne;

pub const BLANC: &str = "#fefefe";
pub const NOIR: &str = "#000000";
pub const CONTOUR: &str = "#1b1918";
pub const BLEU: &str = "#006ab3";
pub const VERT: &str = "#009035";
pub const JAUNE: &str = "#ffec00";
pub const ROUGE: &str = "#ff0000";
pub const CYAN: &str = "#0099cc";

/// Surface sans filet.
pub fn plein(couleur: &str, d: &str) -> String {
    format!(r#"  <path fill="{couleur}" stroke="none" d="{d}" />"#)
}

/// Surface bordée du filet sombre qui détache le panneau du ciel.
pub fn borde(couleur: &str, d: &str) -> String {
    format!(r#"  <path fill="{couleur}" stroke="{CONTOUR}" stroke-width="10" d="{d}" />"#)
}

/// Tracé d'une ligne, sa ligne de base en `base` et son origine en `x`.
pub fn pose(d: &str, x: f64, base: f64, couleur: &str) -> String {
    format!(
        r#"  <path fill="{couleur}" stroke="none" transform="translate({x:.1},{base:.1})" d="{d}" />"#
    )
}

/// Ligne de texte, bord gauche du dessin en `x`.
pub fn ecrire(ligne: &Ligne, x: f64, base: f64, couleur: &str) -> String {
    pose(&ligne.d, x - ligne.xmin, base, couleur)
}

/// Rectangle à rayons par coin : haut gauche, haut droit, bas droit, bas gauche.
pub fn rect_arrondi(x: f64, y: f64, w: f64, h: f64, rayons: [f64; 4]) -> String {
    let maxi = (w / 2.0).min(h / 2.0);
    let [hg, hd, bd, bg] = rayons.map(|r| r.min(maxi).max(0.0));
    let arc = |r: f64, ex: f64, ey: f64| format!("A {r:.1},{r:.1} 0 0 1 {ex:.1},{ey:.1}");
    let mut parties = vec![
        format!("M {:.1},{y:.1}", x + hg),
        format!("H {:.1}", x + w - hd),
    ];
    if hd > 0.0 {
        parties.push(arc(hd, x + w, y + hd));
    }
    parties.push(format!("V {:.1}", y + h - bd));
    if bd > 0.0 {
        parties.push(arc(bd, x + w - bd, y + h));
    }
    parties.push(format!("H {:.1}", x + bg));
    if bg > 0.0 {
        parties.push(arc(bg, x, y + h - bg));
    }
    parties.push(format!("V {:.1}", y + hg));
    if hg > 0.0 {
        parties.push(arc(hg, x + hg, y));
    }
    parties.push("Z".into());
    parties.join(" ")
}

/// Barre rouge de sortie, du coin bas gauche au coin haut droit, arrondie comme le cadre qu'elle traverse.
pub fn barre_de_sortie([x, y, w, h]: [f64; 4], b: f64, r: f64) -> String {
    format!(
        concat!(
            r#"  <path fill="{rouge}" stroke="none" transform="translate({x:.1},{y:.1})" "#,
            r#"d="M 0,{g:.1} L {wb:.1},0 H {wr:.1} A {r:.1},{r:.1} 0 0 1 {w:.1},{r:.1} V {b:.1} "#,
            r#"L {b:.1},{h:.1} H {r:.1} A {r:.1},{r:.1} 0 0 1 0,{hr:.1} Z" />"#
        ),
        rouge = ROUGE,
        x = x,
        y = y,
        g = h - b,
        wb = w - b,
        wr = w - r,
        r = r,
        w = w,
        b = b,
        h = h,
        hr = h - r,
    )
}

/// Document au 1:5 d'un dessin de `larg` × `haut` millimètres réels.
pub fn assembler(larg: f64, haut: f64, elements: &[String]) -> Compose {
    let entete = format!(
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" version="1.1" width="{:.2}mm" height="{:.2}mm" "#,
            r#"viewBox="0 0 {:.1} {:.1}" preserveAspectRatio="xMidYMid" fill-rule="evenodd" "#,
            r#"stroke-width="10" stroke-linejoin="round">"#
        ),
        larg / 5.0,
        haut / 5.0,
        larg * UNITES_PAR_MM,
        haut * UNITES_PAR_MM,
    );
    let svg = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n{entete}\n{}\n</svg>\n",
        elements.join("\n")
    );
    Compose {
        svg,
        taille: [larg / 1000.0, haut / 1000.0],
        zones: Vec::new(),
        cartouche: 0.0,
    }
}
