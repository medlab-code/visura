// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Panneaux à texte : mêmes dessins que le générateur de `ressources-iisr` (cas de `tests/references/direction.json`,
//! écrits par `tools/cas-direction.py`).

mod commun;

use std::f64::consts::FRAC_PI_2;

use coeur::simulation::direction::PanneauCompose;
use commun::*;
use serde_json::Value;

/// Écart admis sur chaque bord d'une boîte, en unités SVG : 0,5 unité vaut 0,025 mm réel. L'aire signée admet le même
/// déplacement moyen du contour, soit cet écart fois le demi-périmètre de la boîte, deux fois.
const TOLERANCE: f64 = 0.5;
/// Écart admis sur la taille réelle, en mm.
const TOLERANCE_TAILLE: f64 = 0.05;

#[test]
fn les_panneaux_sont_ceux_du_generateur() {
    let fichier = lire_cas(include_str!("references/direction.json"));
    let cas = fichier["cas"].as_array().unwrap();
    assert!(cas.len() >= 80);
    let (mut pire_bord, mut pire_aire) = (0.0_f64, 0.0_f64);
    for attendu in cas {
        let saisie: PanneauCompose = serde_json::from_value(attendu["saisie"].clone()).unwrap();
        let nom = attendu["saisie"].to_string();
        let resultat = saisie.composer();
        if attendu.get("erreur").is_some() {
            assert!(resultat.is_err(), "refus attendu : {nom}");
            continue;
        }
        let compose = resultat.unwrap_or_else(|e| panic!("{nom} : {e}"));
        for i in 0..2 {
            let ecart = compose.taille[i] * 1000.0 - nombre(&attendu["taille"][i]);
            assert!(
                ecart.abs() <= TOLERANCE_TAILLE,
                "taille de {nom} : {ecart} mm"
            );
        }
        let elements = lire_elements(&compose.svg);
        let references = attendu["elements"].as_array().unwrap();
        assert_eq!(elements.len(), references.len(), "éléments de {nom}");
        // Sur D21, le cartouche est centré sur le mât dans Visura (f82ad4d) : on vérifie y0, y1 et sa largeur.
        let cartouche_d21 = matches!(saisie, PanneauCompose::Fleches { route: Some(_), .. });
        for (rang, (element, reference)) in elements.iter().zip(references).enumerate() {
            let ici = format!("élément {rang} de {nom}");
            assert_eq!(Value::from(element.couleur.as_str()), reference[0], "{ici}");
            assert_eq!(element.filet, reference[1] == 1, "{ici}");
            let dans_cartouche =
                cartouche_d21 && element.boite[3] <= compose.cartouche * 20_000.0 + TOLERANCE;
            if dans_cartouche {
                for i in [1, 3] {
                    let ecart = (element.boite[i] - nombre(&reference[2 + i])).abs();
                    pire_bord = pire_bord.max(ecart);
                    assert!(ecart <= TOLERANCE, "{ici} : bord {i} à {ecart}");
                }
                let largeur = element.boite[2] - element.boite[0];
                let ref_largeur = nombre(&reference[4]) - nombre(&reference[2]);
                let ecart = (largeur - ref_largeur).abs();
                pire_bord = pire_bord.max(ecart);
                assert!(ecart <= TOLERANCE, "{ici} : largeur à {ecart}");
            } else {
                for i in 0..4 {
                    let ecart = (element.boite[i] - nombre(&reference[2 + i])).abs();
                    pire_bord = pire_bord.max(ecart);
                    assert!(ecart <= TOLERANCE, "{ici} : bord {i} à {ecart}");
                }
            }
            let [x0, y0, x1, y1] = element.boite;
            let ecart = (element.aire - nombre(&reference[6])).abs() / (2.0 * (x1 - x0 + y1 - y0));
            pire_aire = pire_aire.max(ecart);
            assert!(ecart <= TOLERANCE, "{ici} : aire à {ecart} unité");
        }
    }
    println!("écarts maximaux : boîtes {pire_bord:.4}, aires {pire_aire:.4} unité SVG");
}

struct Element {
    couleur: String,
    filet: bool,
    boite: [f64; 4],
    aire: f64,
}

fn attribut<'a>(ligne: &'a str, nom: &str) -> Option<&'a str> {
    let debut = ligne.find(&format!(" {nom}=\""))? + nom.len() + 3;
    ligne[debut..].split('"').next()
}

fn lire_elements(svg: &str) -> Vec<Element> {
    svg.lines()
        .filter(|l| l.trim_start().starts_with("<path "))
        // Support vertical de liaison du cartouche : ajout propre à Visura, absent des références `ressources-iisr`.
        .filter(|l| !matches!(attribut(l, "fill"), Some("#a89970" | "#d6c89c")))
        .map(|ligne| {
            let decalage = attribut(ligne, "transform").map_or([0.0, 0.0], |t| {
                let (x, y) = t
                    .trim_start_matches("translate(")
                    .trim_end_matches(')')
                    .split_once(',')
                    .unwrap();
                [x.parse().unwrap(), y.parse().unwrap()]
            });
            let mut mesure = Mesure::default();
            mesure.trace(attribut(ligne, "d").unwrap(), decalage);
            Element {
                couleur: attribut(ligne, "fill").unwrap().into(),
                filet: attribut(ligne, "stroke").unwrap() != "none",
                boite: mesure.boite.unwrap(),
                aire: mesure.aire,
            }
        })
        .collect()
}

/// Boîte englobante et aire signée d'un tracé, chaque segment ramené à une courbe de Bézier cubique.
#[derive(Default)]
struct Mesure {
    boite: Option<[f64; 4]>,
    aire: f64,
}

type Point = [f64; 2];

impl Mesure {
    fn point(&mut self, [x, y]: Point) {
        let b = self.boite.get_or_insert([x, y, x, y]);
        *b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
    }

    fn cubique(&mut self, p: [Point; 4]) {
        let en = |t: f64, i: usize| {
            let u = 1.0 - t;
            u * u * u * p[0][i]
                + 3.0 * u * u * t * p[1][i]
                + 3.0 * u * t * t * p[2][i]
                + t * t * t * p[3][i]
        };
        self.point(p[0]);
        self.point(p[3]);
        // Extrema : racines de la dérivée, un polynôme du second degré par axe.
        for i in 0..2 {
            let [d0, d1, d2] = [0, 1, 2].map(|k| p[k + 1][i] - p[k][i]);
            let (a, b, c) = (d0 - 2.0 * d1 + d2, 2.0 * (d1 - d0), d0);
            let racines = if a.abs() < 1e-9 {
                [-c / b, f64::NAN]
            } else {
                let r = (b * b - 4.0 * a * c).sqrt();
                [(-b + r) / (2.0 * a), (-b - r) / (2.0 * a)]
            };
            for t in racines {
                if t > 0.0 && t < 1.0 {
                    self.point([en(t, 0), en(t, 1)]);
                }
            }
        }
        // Aire de Green, exacte par la quadrature de Gauss à trois points (intégrande de degré 5).
        let demi = 0.15_f64.sqrt();
        for (t, poids) in [(0.5 - demi, 5.0), (0.5, 8.0), (0.5 + demi, 5.0)] {
            let derivee = |i: usize| {
                let u = 1.0 - t;
                3.0 * u * u * (p[1][i] - p[0][i])
                    + 6.0 * u * t * (p[2][i] - p[1][i])
                    + 3.0 * t * t * (p[3][i] - p[2][i])
            };
            self.aire += poids / 18.0 * 0.5 * (en(t, 0) * derivee(1) - en(t, 1) * derivee(0));
        }
    }

    fn droite(&mut self, a: Point, b: Point) {
        self.cubique([a, entre(a, b, 1.0 / 3.0), entre(a, b, 2.0 / 3.0), b]);
    }

    /// Arc de cercle SVG, coupé en quarts au plus, comme le fait `fontTools`.
    fn arc(&mut self, a: Point, r: f64, [grand, sens]: [bool; 2], b: Point) {
        let milieu = entre(a, b, 0.5);
        let corde = (b[0] - a[0]).hypot(b[1] - a[1]);
        let r = r.max(corde / 2.0);
        let fleche = (r * r - corde * corde / 4.0).max(0.0).sqrt();
        // Le centre d'un grand arc est de l'autre côté de la corde.
        let s = if sens != grand { 1.0 } else { -1.0 };
        let centre = [
            milieu[0] - s * fleche * (b[1] - a[1]) / corde,
            milieu[1] + s * fleche * (b[0] - a[0]) / corde,
        ];
        let angle = |p: Point| (p[1] - centre[1]).atan2(p[0] - centre[0]);
        let debut = angle(a);
        let mut total = angle(b) - debut;
        if sens && total < 0.0 {
            total += 4.0 * FRAC_PI_2;
        } else if !sens && total > 0.0 {
            total -= 4.0 * FRAC_PI_2;
        }
        let n = (total.abs() / FRAC_PI_2 - 1e-6).ceil().max(1.0);
        let pas = total / n;
        let k = 4.0 / 3.0 * (pas / 4.0).tan() * r;
        for i in 0..n as usize {
            let (t0, t1) = (debut + pas * i as f64, debut + pas * (i + 1) as f64);
            let sur = |t: f64| [centre[0] + r * t.cos(), centre[1] + r * t.sin()];
            let (p0, p3) = (sur(t0), sur(t1));
            self.cubique([
                p0,
                [p0[0] - k * t0.sin(), p0[1] + k * t0.cos()],
                [p3[0] + k * t1.sin(), p3[1] - k * t1.cos()],
                p3,
            ]);
        }
    }

    /// Commandes absolues M, L, H, V, Q, C, A et Z, les seules écrites par les deux générateurs.
    fn trace(&mut self, d: &str, [dx, dy]: Point) {
        // Chaque lettre isolée par des blancs : les tracés des glyphes les collent aux nombres.
        let d: String = d
            .chars()
            .map(|c| match c {
                ',' => " ".into(),
                c if c.is_ascii_alphabetic() => format!(" {c} "),
                c => c.to_string(),
            })
            .collect();
        let mut mots = d.split_ascii_whitespace();
        let (mut ici, mut depart) = ([0.0, 0.0], [0.0, 0.0]);
        while let Some(commande) = mots.next() {
            let mut n = || -> f64 { mots.next().unwrap().parse().unwrap() };
            match commande {
                "M" => {
                    ici = [n() + dx, n() + dy];
                    depart = ici;
                }
                "L" | "H" | "V" => {
                    let fin = match commande {
                        "L" => [n() + dx, n() + dy],
                        "H" => [n() + dx, ici[1]],
                        _ => [ici[0], n() + dy],
                    };
                    self.droite(ici, fin);
                    ici = fin;
                }
                "Q" => {
                    let c = [n() + dx, n() + dy];
                    let fin = [n() + dx, n() + dy];
                    self.cubique([ici, entre(ici, c, 2.0 / 3.0), entre(fin, c, 2.0 / 3.0), fin]);
                    ici = fin;
                }
                "C" => {
                    let a = [n() + dx, n() + dy];
                    let b = [n() + dx, n() + dy];
                    let fin = [n() + dx, n() + dy];
                    self.cubique([ici, a, b, fin]);
                    ici = fin;
                }
                "A" => {
                    let r = n();
                    let (_, _) = (n(), n());
                    let grand = n() == 1.0;
                    let sens = n() == 1.0;
                    let fin = [n() + dx, n() + dy];
                    self.arc(ici, r, [grand, sens], fin);
                    ici = fin;
                }
                "Z" => {
                    if (ici[0] - depart[0]).hypot(ici[1] - depart[1]) > 1e-9 {
                        self.droite(ici, depart);
                    }
                    ici = depart;
                }
                autre => panic!("commande inattendue : {autre}"),
            }
        }
    }
}

fn entre(a: Point, b: Point, t: f64) -> Point {
    [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])]
}
