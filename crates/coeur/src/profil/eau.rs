// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Eau de la BD TOPO sur le travers de la photo : cours d'eau croisés (triangle bleu nommé) et traversées de plans
//! d'eau ou surfaces d'eau (bande bleue sur le terrain).
//!
//! Porté de `web-measures` (`py/web_chutes.py::_water_across` et `_point_in_rings`, croisement de `py/web_ponts.py`).

use crate::repere::PointLocal;

/// Portée du travers où l'eau est cherchée, de part et d'autre de la photo (m).
pub const PORTEE: f64 = 45.0;

/// Cours d'eau qui croise le travers, à `x` mètres à droite de la photo (négatif à gauche).
#[derive(Clone, Debug, PartialEq)]
pub struct CoursEau {
    pub x: f64,
    /// Toponyme de la BD TOPO, sinon le graphique écrit « cours d'eau ».
    pub nom: Option<String>,
    /// Nature de la BD TOPO (« Ruisseau », « Canal »…).
    pub nature: String,
}

/// Partie de surface d'eau traversée, de `de` à `a` mètres à droite de la photo.
#[derive(Clone, Debug, PartialEq)]
pub struct TraverseeEau {
    pub de: f64,
    pub a: f64,
    /// Nature de la BD TOPO (« Plan d'eau »…).
    pub nature: String,
}

/// Eau de la BD TOPO sur le travers de la photo.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Eau {
    pub cours: Vec<CoursEau>,
    pub traverses: Vec<TraverseeEau>,
}

/// Cours d'eau ou surface d'eau lue, en mètres locaux autour de la photo.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Lue {
    pub lignes: Vec<LigneEau>,
    pub surfaces: Vec<SurfaceEau>,
}

/// Cours d'eau lu, en mètres locaux.
#[derive(Clone, Debug, PartialEq)]
pub struct LigneEau {
    pub ligne: Vec<PointLocal>,
    pub nom: Option<String>,
    pub nature: String,
    /// Position par rapport au sol : négatif en souterrain.
    pub niveau: i32,
    /// Tronçon fictif (à travers un lac).
    pub fictif: bool,
}

/// Surface d'eau lue, en mètres locaux : le premier anneau contourne la surface, les suivants sont des trous.
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceEau {
    pub anneaux: Vec<Vec<PointLocal>>,
    pub nature: String,
    pub niveau: i32,
    pub fictif: bool,
}

/// Eau sur le travers : `droite` est le vecteur unitaire vers la droite de la photo, l'origine du repère local est la
/// photo. Souterrains et tronçons fictifs écartés ; une surface qui recouvre un bout du travers (plan d'eau plus large
/// que la portée) est fermée à ce bout.
pub fn calculer(droite: PointLocal, lue: &Lue) -> Eau {
    let bout = |signe: f64| PointLocal {
        est: signe * PORTEE * droite.est,
        nord: signe * PORTEE * droite.nord,
    };
    let (a, b) = (bout(-1.0), bout(1.0));
    let mut eau = Eau::default();
    for ligne in lue.lignes.iter().filter(|l| garde(l.niveau, l.fictif)) {
        for x in croisements(&a, &b, droite, &ligne.ligne) {
            eau.cours.push(CoursEau {
                x,
                nom: ligne.nom.clone(),
                nature: ligne.nature.clone(),
            });
        }
    }
    for surface in lue.surfaces.iter().filter(|s| garde(s.niveau, s.fictif)) {
        let mut xs: Vec<f64> = surface
            .anneaux
            .iter()
            .flat_map(|anneau| croisements(&a, &b, droite, anneau))
            .collect();
        xs.sort_by(f64::total_cmp);
        if dans_les_anneaux(&a, &surface.anneaux) {
            xs.insert(0, -PORTEE);
        }
        if dans_les_anneaux(&b, &surface.anneaux) {
            xs.push(PORTEE);
        }
        for paire in xs.chunks(2) {
            if let [de, a] = paire {
                eau.traverses.push(TraverseeEau {
                    de: *de,
                    a: *a,
                    nature: surface.nature.clone(),
                });
            }
        }
    }
    eau
}

/// Objet d'eau à garder : ni souterrain ni fictif (tronçon à travers un lac).
fn garde(niveau: i32, fictif: bool) -> bool {
    niveau >= 0 && !fictif
}

/// Abscisses (m vers la droite) où le segment photo `a`–`b` coupe une ligne ou un anneau.
fn croisements(a: &PointLocal, b: &PointLocal, droite: PointLocal, pts: &[PointLocal]) -> Vec<f64> {
    pts.windows(2)
        .filter_map(|w| croisement(a, b, droite, &w[0], &w[1]))
        .collect()
}

/// Abscisse du point où les segments `a`–`b` et `c`–`d` se coupent ou se touchent (sommet commun : la BD TOPO en met
/// un au croisement de deux niveaux), ou rien (pas de contact, ou parallèles).
fn croisement(
    a: &PointLocal,
    b: &PointLocal,
    droite: PointLocal,
    c: &PointLocal,
    d: &PointLocal,
) -> Option<f64> {
    let den = (b.est - a.est) * (d.nord - c.nord) - (b.nord - a.nord) * (d.est - c.est);
    if den == 0.0 {
        return None;
    }
    let t = ((c.est - a.est) * (d.nord - c.nord) - (c.nord - a.nord) * (d.est - c.est)) / den;
    let u = ((c.est - a.est) * (b.nord - a.nord) - (c.nord - a.nord) * (b.est - a.est)) / den;
    const EPS: f64 = 1e-9;
    if !(-EPS..=1.0 + EPS).contains(&t) || !(-EPS..=1.0 + EPS).contains(&u) {
        return None;
    }
    Some(arrondi(
        (a.est + t * (b.est - a.est)) * droite.est + (a.nord + t * (b.nord - a.nord)) * droite.nord,
    ))
}

/// Au décimètre, comme le site.
fn arrondi(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

/// Appartenance d'un point à une surface décrite par ses anneaux (règle pair-impair).
fn dans_les_anneaux(p: &PointLocal, anneaux: &[Vec<PointLocal>]) -> bool {
    let mut impair = false;
    for pts in anneaux {
        for w in pts.windows(2) {
            let (c, d) = (&w[0], &w[1]);
            if (c.nord > p.nord) != (d.nord > p.nord)
                && p.est < c.est + (p.nord - c.nord) / (d.nord - c.nord) * (d.est - c.est)
            {
                impair = !impair;
            }
        }
    }
    impair
}

#[cfg(test)]
mod tests {
    use super::*;

    fn droite() -> PointLocal {
        PointLocal {
            est: 1.0,
            nord: 0.0,
        }
    }

    fn point(est: f64, nord: f64) -> PointLocal {
        PointLocal { est, nord }
    }

    fn ligne(ligne: Vec<PointLocal>, niveau: i32, fictif: bool) -> LigneEau {
        LigneEau {
            ligne,
            nom: Some("la Vouge".to_owned()),
            nature: "Ruisseau".to_owned(),
            niveau,
            fictif,
        }
    }

    fn surface(anneaux: Vec<Vec<PointLocal>>, niveau: i32) -> SurfaceEau {
        SurfaceEau {
            anneaux,
            nature: "Plan d'eau".to_owned(),
            niveau,
            fictif: false,
        }
    }

    /// Rectangle de l'eau, de `de` à `a` en est, de `-5` à `5` en nord.
    fn plan_d_eau(de: f64, a: f64, niveau: i32) -> SurfaceEau {
        surface(
            vec![vec![
                point(de, -5.0),
                point(a, -5.0),
                point(a, 5.0),
                point(de, 5.0),
                point(de, -5.0),
            ]],
            niveau,
        )
    }

    #[test]
    fn un_cours_d_eau_croise_le_travers() {
        let eau = calculer(
            droite(),
            &Lue {
                lignes: vec![ligne(vec![point(10.0, -50.0), point(10.0, 50.0)], 0, false)],
                surfaces: vec![],
            },
        );
        assert_eq!(
            eau.cours,
            vec![CoursEau {
                x: 10.0,
                nom: Some("la Vouge".to_owned()),
                nature: "Ruisseau".to_owned()
            }]
        );
        assert!(eau.traverses.is_empty());
    }

    #[test]
    fn souterrain_et_fictif_ecartes() {
        let eau = calculer(
            droite(),
            &Lue {
                lignes: vec![
                    ligne(vec![point(10.0, -50.0), point(10.0, 50.0)], -1, false),
                    ligne(vec![point(20.0, -50.0), point(20.0, 50.0)], 0, true),
                ],
                surfaces: vec![],
            },
        );
        assert!(eau.cours.is_empty());
    }

    #[test]
    fn un_plan_d_eau_est_traverse() {
        let eau = calculer(
            droite(),
            &Lue {
                lignes: vec![],
                surfaces: vec![plan_d_eau(5.0, 20.0, 0)],
            },
        );
        assert_eq!(
            eau.traverses,
            vec![TraverseeEau {
                de: 5.0,
                a: 20.0,
                nature: "Plan d'eau".to_owned()
            }]
        );
        assert!(eau.cours.is_empty());
    }

    #[test]
    fn un_plan_d_eau_plus_large_que_la_portee_se_ferme_au_bout() {
        let eau = calculer(
            droite(),
            &Lue {
                lignes: vec![],
                surfaces: vec![plan_d_eau(40.0, 60.0, 0)],
            },
        );
        assert_eq!(
            eau.traverses,
            vec![TraverseeEau {
                de: 40.0,
                a: PORTEE,
                nature: "Plan d'eau".to_owned()
            }]
        );
        let eau = calculer(
            droite(),
            &Lue {
                lignes: vec![],
                surfaces: vec![plan_d_eau(-60.0, -40.0, 0)],
            },
        );
        assert_eq!(eau.traverses[0].de, -PORTEE);
        assert_eq!(eau.traverses[0].a, -40.0);
    }

    #[test]
    fn surface_souterrain_et_traversee_unique_sur_un_trou() {
        // Deux anneaux : le trou n'est pas de l'eau, la traversée se coupe en deux
        let eaux = surface(
            vec![
                vec![
                    point(0.0, -5.0),
                    point(30.0, -5.0),
                    point(30.0, 5.0),
                    point(0.0, 5.0),
                    point(0.0, -5.0),
                ],
                vec![
                    point(10.0, -5.0),
                    point(20.0, -5.0),
                    point(20.0, 5.0),
                    point(10.0, 5.0),
                    point(10.0, -5.0),
                ],
            ],
            0,
        );
        let eau = calculer(
            droite(),
            &Lue {
                lignes: vec![],
                surfaces: vec![eaux],
            },
        );
        assert_eq!(eau.traverses.len(), 2);
        assert_eq!(eau.traverses[0].de, 0.0);
        assert_eq!(eau.traverses[0].a, 10.0);
        assert_eq!(eau.traverses[1].de, 20.0);
        assert_eq!(eau.traverses[1].a, 30.0);
    }

    #[test]
    fn rien_sans_contact() {
        // Ligne parallèle au travers, plan d'eau loin à droite : rien
        let eau = calculer(
            droite(),
            &Lue {
                lignes: vec![ligne(vec![point(-50.0, 10.0), point(50.0, 10.0)], 0, false)],
                surfaces: vec![plan_d_eau(50.0, 70.0, 0)],
            },
        );
        assert!(eau.cours.is_empty());
        assert!(eau.traverses.is_empty());
    }
}
