// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Une ligne de texte vectorisée (`texte.py`, `vectoriser_ligne`).

use std::fmt::Write;

use super::dimensions::{UNITES_PAR_MM, gamme_inferieure};
use super::polices::{Lettre, Police, Segment};
use super::texte::{
    decouper_exposants, decouper_sur_sous, normaliser, retirer_traits_union, separer_petits_mots,
};

/// Blanc de part et d'autre d'un petit mot, en hauteur de capitale.
const ESPACE_PETIT_MOT: f64 = 0.55;
/// Blanc entre un exposant et le mot suivant, en hauteur de capitale (« Sᵀ ÉLOI »).
const ESPACE_EXPOSANT: f64 = 0.43;

/// Ligne composée : tracé SVG (ligne de base en y = 0) et étendue horizontale du dessin.
pub struct Ligne {
    pub d: String,
    pub xmin: f64,
    xmax: f64,
}

impl Ligne {
    pub fn largeur(&self) -> f64 {
        self.xmax - self.xmin
    }
}

/// Lettre placée sur la ligne, en unités SVG.
struct Place {
    lettre: Lettre,
    origine: [f64; 2],
    echelle: f64,
}

/// Lettres déjà placées d'une ligne et abscisse de la suivante.
struct Composition {
    police: Police,
    places: Vec<Place>,
    x: f64,
}

impl Composition {
    fn segments(&self, places: &[Place]) -> Vec<Segment> {
        let mut segments = Vec::new();
        for p in places {
            self.police
                .contour(p.lettre.glyphe, p.origine, p.echelle, &mut segments);
        }
        segments
    }

    /// Abscisses extrêmes du dessin des lettres ; nulles si rien n'est dessiné.
    fn etendue(&self, places: &[Place]) -> [f64; 2] {
        etendue(&self.segments(places)).unwrap_or([0.0, 0.0])
    }

    /// Avance jusqu'à laisser `blanc` entre le dessin déjà placé et celui de `lettres`.
    fn ecarter(&mut self, lettres: &[Lettre], echelle: f64, blanc: f64) {
        if self.places.is_empty() {
            return;
        }
        let suite: Vec<Place> = lettres
            .iter()
            .map(|&lettre| Place {
                lettre,
                origine: [lettre.x * echelle, 0.0],
                echelle,
            })
            .collect();
        self.x = self.etendue(&self.places)[1] + blanc - self.etendue(&suite)[0];
    }

    fn placer(&mut self, lettres: &[Lettre], echelle: f64, base: f64) {
        for &lettre in lettres {
            let origine = [self.x + lettre.x * echelle, base - lettre.y * echelle];
            self.places.push(Place {
                lettre,
                origine,
                echelle,
            });
        }
        self.x += lettres.iter().map(|l| l.avance).sum::<f64>() * echelle;
    }
}

/// Vectorise une ligne de hauteur de capitale `h` (unités SVG). `reduire` : en L1 et L2, articles et prépositions
/// intérieurs réduits de deux gammes ; les mots entre soulignés le sont dans toutes les polices.
pub fn vectoriser(police: Police, texte: &str, h: f64, reduire: bool) -> Result<Ligne, String> {
    let droite = reduire && !police.italique();
    let mut texte = normaliser(texte, police.italique());
    if droite {
        texte = retirer_traits_union(&texte);
    }
    if texte.trim().is_empty() {
        return Err("Le texte est vide.".into());
    }
    let capitale = police.hauteur_capitale();
    // Exposant et petit mot : deux gammes de moins (IISR 5e partie, art. 81-1 § A.b) ; exposant aligné par le haut.
    let h_reduit = gamme_inferieure(gamme_inferieure(h / UNITES_PAR_MM)) * UNITES_PAR_MM;

    let mut ligne = Composition {
        police,
        places: Vec::new(),
        x: 0.0,
    };
    for (rang, mut passage) in decouper_exposants(&texte).into_iter().enumerate() {
        let exposant = rang % 2 == 1;
        let echelle = if exposant { h_reduit } else { h } / capitale;
        let base = if exposant { h_reduit - h } else { 0.0 };

        if droite
            && rang > 0
            && !exposant
            && passage.starts_with(char::is_whitespace)
            && !passage.trim().is_empty()
            && !ligne.places.is_empty()
        {
            passage = passage.trim_start();
            let initiale: String = passage.chars().take(1).collect();
            let lettres = police.mettre_en_forme(&initiale)?;
            ligne.ecarter(&lettres, echelle, ESPACE_EXPOSANT * h);
        }

        let segments = if police == Police::L2 {
            decouper_sur_sous(passage)
        } else if passage.is_empty() {
            Vec::new()
        } else {
            vec![passage]
        };
        for segment in segments {
            if police == Police::L2 && segment.eq_ignore_ascii_case("S/") {
                ligne.placer(&[police.glyphe_nomme("sur_symbol")?], echelle, base);
            } else if police == Police::L2 && segment.eq_ignore_ascii_case("/S") {
                ligne.placer(&[police.glyphe_nomme("sous_symbol")?], echelle, base);
            } else if reduire && !exposant {
                for morceau in separer_petits_mots(segment, !police.italique()) {
                    let echelle = if morceau.petit {
                        h_reduit / capitale
                    } else {
                        echelle
                    };
                    let lettres = police.mettre_en_forme(morceau.texte)?;
                    if morceau.blanc_reduit {
                        ligne.ecarter(&lettres, echelle, ESPACE_PETIT_MOT * h);
                    }
                    ligne.placer(&lettres, echelle, base);
                }
            } else {
                ligne.placer(&police.mettre_en_forme(segment)?, echelle, base);
            }
        }
    }

    let segments = ligne.segments(&ligne.places);
    let [xmin, xmax] = etendue(&segments).ok_or("Ce texte ne dessine aucune lettre.")?;
    Ok(Ligne {
        d: trace_svg(&segments),
        xmin,
        xmax,
    })
}

/// Abscisses extrêmes d'un contour, courbes comprises.
fn etendue(segments: &[Segment]) -> Option<[f64; 2]> {
    let mut bornes: Option<[f64; 2]> = None;
    let mut etendre = |x: f64| {
        let b = bornes.get_or_insert([x, x]);
        *b = [b[0].min(x), b[1].max(x)];
    };
    let mut depart = 0.0;
    for segment in segments {
        match *segment {
            Segment::Aller(p) | Segment::Droite(p) => {
                etendre(p[0]);
                depart = p[0];
            }
            Segment::Quadratique(c, p) => {
                let (a, b) = (depart - c[0], depart - 2.0 * c[0] + p[0]);
                let t = a / b;
                if t > 0.0 && t < 1.0 {
                    let u = 1.0 - t;
                    etendre(u * u * depart + 2.0 * u * t * c[0] + t * t * p[0]);
                }
                etendre(p[0]);
                depart = p[0];
            }
            Segment::Cubique(c1, c2, p) => {
                // Les polices TrueType n'en ont pas : les points de contrôle bornent le tracé.
                etendre(c1[0]);
                etendre(c2[0]);
                etendre(p[0]);
                depart = p[0];
            }
            Segment::Fermer => {}
        }
    }
    bornes
}

fn trace_svg(segments: &[Segment]) -> String {
    let mut d = String::new();
    for segment in segments {
        // L'écriture dans une chaîne ne peut pas échouer.
        let _ = match *segment {
            Segment::Aller(p) => write!(d, "M{:.2} {:.2}", p[0], p[1]),
            Segment::Droite(p) => write!(d, "L{:.2} {:.2}", p[0], p[1]),
            Segment::Quadratique(c, p) => {
                write!(d, "Q{:.2} {:.2} {:.2} {:.2}", c[0], c[1], p[0], p[1])
            }
            Segment::Cubique(a, b, p) => write!(
                d,
                "C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}",
                a[0], a[1], b[0], b[1], p[0], p[1]
            ),
            Segment::Fermer => write!(d, "Z"),
        };
    }
    d
}
