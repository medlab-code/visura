// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Eau de la BD TOPO : sur le travers de la photo, cours d'eau croisés (triangle bleu nommé) et traversées de plans
//! d'eau ou surfaces d'eau (bande bleue sur le terrain) ; sur le profil en long, cours d'eau franchis par la route.
//!
//! Porté de `web-measures` (`py/web_chutes.py::_water_across` et `_point_in_rings`, croisement de `py/web_ponts.py`).

use crate::repere::PointLocal;

use super::Route;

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
    /// Toponyme de la surface ou du cours d'eau qui la traverse (« Canal de Bourgogne »), sinon rien.
    pub nom: Option<String>,
    /// Nature de la BD TOPO (« Plan d'eau »…).
    pub nature: String,
}

/// Cours d'eau que la route franchit, à `le_long` mètres devant la photo (négatif derrière), sur le profil en long.
#[derive(Clone, Debug, PartialEq)]
pub struct Franchissement {
    pub le_long: f64,
    /// Toponyme de la BD TOPO, sinon le graphique écrit « cours d'eau ».
    pub nom: Option<String>,
    /// Nature de la BD TOPO (« Ruisseau », « Canal »…).
    pub nature: String,
}

/// Eau de la BD TOPO sur le travers de la photo.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Eau {
    pub cours: Vec<CoursEau>,
    pub traverses: Vec<TraverseeEau>,
    /// Cours d'eau que la route franchit, pour le profil en long.
    pub franchissements: Vec<Franchissement>,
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
    /// Toponyme de la surface (« Canal de Bourgogne »), sinon rien.
    pub nom: Option<String>,
    pub nature: String,
    pub niveau: i32,
    pub fictif: bool,
}

/// Eau sur le travers : `droite` est le vecteur unitaire vers la droite de la photo, l'origine du repère local est la
/// photo. Souterrains et tronçons fictifs écartés ; une surface qui recouvre un bout du travers (plan d'eau plus large
/// que la portée) est fermée à ce bout. S'y ajoutent les cours d'eau que la route franchit à ±50 m, pour le profil
/// en long.
pub fn calculer(droite: PointLocal, route: &Route, lue: &Lue) -> Eau {
    let bout = |signe: f64| PointLocal {
        est: signe * PORTEE * droite.est,
        nord: signe * PORTEE * droite.nord,
    };
    let (a, b) = (bout(-1.0), bout(1.0));
    let mut eau = Eau {
        franchissements: franchissements(route, lue),
        ..Eau::default()
    };
    for ligne in lue.lignes.iter().filter(|l| garde(l.niveau, l.fictif)) {
        let mut xs = croisements(&a, &b, droite, &ligne.ligne);
        xs.dedup(); // un sommet posé sur le travers appartient à deux segments
        for x in xs {
            eau.cours.push(CoursEau {
                x,
                nom: ligne.nom.clone(),
                nature: ligne.nature.clone(),
            });
        }
    }
    for surface in lue.surfaces.iter().filter(|s| garde(s.niveau, s.fictif)) {
        for (de, a) in etendues_en_eau(&a, &b, droite, &surface.anneaux) {
            eau.traverses.push(TraverseeEau {
                de,
                a,
                nom: nom_de_la_surface(surface, &lue.lignes),
                nature: surface.nature.clone(),
            });
        }
    }
    eau
}

/// Parties du travers `a`–`b` dans la surface : (début, fin), en mètres vers la droite. Chaque tronçon entre deux rives est
/// contrôlé en son milieu : une rive touchée par un sommet, comptée deux fois ou pas franchie, ne décale pas les suivants.
fn etendues_en_eau(
    a: &PointLocal,
    b: &PointLocal,
    droite: PointLocal,
    anneaux: &[Vec<PointLocal>],
) -> Vec<(f64, f64)> {
    let rives = anneaux.iter().flat_map(|r| croisements(a, b, droite, r));
    let mut limites: Vec<f64> = rives.chain([-PORTEE, PORTEE]).collect();
    limites.sort_by(f64::total_cmp);
    limites.dedup();
    let mut etendues: Vec<(f64, f64)> = Vec::new();
    for paire in limites.windows(2) {
        let (debut, fin) = (paire[0], paire[1]);
        let milieu = (debut + fin) / 2.0;
        let milieu = PointLocal {
            est: milieu * droite.est,
            nord: milieu * droite.nord,
        };
        if !dans_les_anneaux(&milieu, anneaux) {
            continue;
        }
        match etendues.last_mut() {
            Some(derniere) if derniere.1 == debut => derniere.1 = fin,
            _ => etendues.push((debut, fin)),
        }
    }
    etendues
}

/// Objet d'eau à garder : ni souterrain ni fictif (tronçon à travers un lac).
pub(super) fn garde(niveau: i32, fictif: bool) -> bool {
    niveau >= 0 && !fictif
}

/// Nom d'une surface d'eau traversée : son toponyme, sinon celui d'un cours d'eau de même nature qui la touche
/// (le tronçon qui passe sous le pont est fictif mais porte le vrai nom du cours d'eau).
fn nom_de_la_surface(surface: &SurfaceEau, lignes: &[LigneEau]) -> Option<String> {
    if surface.nom.is_some() {
        return surface.nom.clone();
    }
    lignes
        .iter()
        .filter(|l| l.nom.is_some() && l.nature == surface.nature)
        .find(|l| en_contact(&l.ligne, &surface.anneaux))
        .and_then(|l| l.nom.clone())
}

/// Une ligne touche une surface : un de ses sommets dedans, ou un de ses segments qui en coupe le bord.
fn en_contact(ligne: &[PointLocal], anneaux: &[Vec<PointLocal>]) -> bool {
    ligne.iter().any(|p| dans_les_anneaux(p, anneaux))
        || ligne.windows(2).any(|w| {
            anneaux.iter().any(|anneau| {
                anneau
                    .windows(2)
                    .any(|e| croisement(&w[0], &w[1], AXE_EST, &e[0], &e[1]).is_some())
            })
        })
}

/// Axe de projection neutre pour tester un croisement de segments.
const AXE_EST: PointLocal = PointLocal {
    est: 1.0,
    nord: 0.0,
};

/// Portée du profil en long, de part et d'autre de la photo (m).
const PORTEE_EN_LONG: f64 = 50.0;

/// Cours d'eau que la route franchit : croisements des lignes d'eau avec l'axe de la route, à ±50 m de la photo.
/// Un sommet de ligne d'eau posé sur l'axe peut compter deux fois : les croisements presque confondus d'un même
/// cours d'eau sont fondus.
pub fn franchissements(route: &Route, lue: &Lue) -> Vec<Franchissement> {
    let mut franchissements: Vec<Franchissement> = Vec::new();
    // Position en arc du début de chaque fenêtre de l'axe
    let axe = &route.ligne;
    let mut debuts = Vec::with_capacity(axe.len());
    let mut somme = 0.0;
    debuts.push(0.0);
    for w in axe.windows(2) {
        somme += (w[1].est - w[0].est).hypot(w[1].nord - w[0].nord);
        debuts.push(somme);
    }
    for ligne in lue.lignes.iter().filter(|l| garde(l.niveau, l.fictif)) {
        for (k, w) in axe.windows(2).enumerate() {
            for t in croisements_sur_l_axe(w[0], w[1], &ligne.ligne) {
                let s = debuts[k] + t * (debuts[k + 1] - debuts[k]);
                if (s - route.abscisse).abs() <= PORTEE_EN_LONG {
                    franchissements.push(Franchissement {
                        le_long: arrondi(s - route.abscisse),
                        nom: ligne.nom.clone(),
                        nature: ligne.nature.clone(),
                    });
                }
            }
        }
    }
    franchissements.sort_by(|a, b| a.le_long.total_cmp(&b.le_long));
    franchissements.dedup_by(|a, b| {
        a.nom == b.nom && a.nature == b.nature && (a.le_long - b.le_long).abs() < 1.0
    });
    franchissements
}

/// Position `t` sur le segment d'axe `a`–`b` de chaque croisement avec la ligne d'eau `pts`.
fn croisements_sur_l_axe(a: PointLocal, b: PointLocal, pts: &[PointLocal]) -> Vec<f64> {
    let mut ts = Vec::new();
    for w in pts.windows(2) {
        let (c, d) = (&w[0], &w[1]);
        let den = (b.est - a.est) * (d.nord - c.nord) - (b.nord - a.nord) * (d.est - c.est);
        if den == 0.0 {
            continue;
        }
        let t = ((c.est - a.est) * (d.nord - c.nord) - (c.nord - a.nord) * (d.est - c.est)) / den;
        let u = ((c.est - a.est) * (b.nord - a.nord) - (c.nord - a.nord) * (b.est - a.est)) / den;
        const EPS: f64 = 1e-9;
        if (-EPS..=1.0 + EPS).contains(&t) && (-EPS..=1.0 + EPS).contains(&u) {
            ts.push(t);
        }
    }
    ts
}

/// Abscisses (m vers la droite) où le segment photo `a`–`b` coupe une ligne ou un anneau.
fn croisements(a: &PointLocal, b: &PointLocal, droite: PointLocal, pts: &[PointLocal]) -> Vec<f64> {
    pts.windows(2)
        .filter_map(|w| croisement(a, b, droite, &w[0], &w[1]))
        .collect()
}

/// Abscisse du point où les segments `a`–`b` et `c`–`d` se coupent ou se touchent (sommet commun : la BD TOPO en met
/// un au croisement de deux niveaux), ou rien (pas de contact, ou parallèles).
pub(super) fn croisement(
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
pub(super) fn dans_les_anneaux(p: &PointLocal, anneaux: &[Vec<PointLocal>]) -> bool {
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
    use crate::profil::Troncon;

    fn droite() -> PointLocal {
        PointLocal {
            est: 1.0,
            nord: 0.0,
        }
    }

    /// Route droite d'axe nord passant par la photo (abscisse 0).
    fn route_nord() -> Route {
        Route::de_la_photo(
            &[Troncon {
                ligne: vec![point(0.0, -100.0), point(0.0, 100.0)],
                nom: Some("D16".to_owned()),
                rue: None,
                nature: "Route à 1 chaussée".to_owned(),
                importance: "4".to_owned(),
                niveau: 0,
                carrossable: true,
            }],
            Some(0.0),
        )
        .expect("route droite")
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
            nom: None,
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
            &route_nord(),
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
        assert!(eau.franchissements.is_empty());
    }

    #[test]
    fn souterrain_et_fictif_ecartes() {
        let eau = calculer(
            droite(),
            &route_nord(),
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
            &route_nord(),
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
                nom: None,
                nature: "Plan d'eau".to_owned()
            }]
        );
        assert!(eau.cours.is_empty());
    }

    #[test]
    fn la_traversee_prend_le_nom_du_cours_d_eau_qui_la_traverse() {
        // Le tronçon qui passe sous le pont est fictif (écarté du profil) mais il touche sa surface
        // et porte son nom.
        let mut riviere = plan_d_eau(5.0, 20.0, 0);
        riviere.nature = "Ecoulement naturel".to_owned();
        let mut troncon = ligne(vec![point(10.0, -50.0), point(10.0, 50.0)], 0, true);
        troncon.nature = "Ecoulement naturel".to_owned();
        let eau = calculer(
            droite(),
            &route_nord(),
            &Lue {
                lignes: vec![troncon],
                surfaces: vec![riviere],
            },
        );
        assert!(eau.cours.is_empty());
        assert_eq!(eau.traverses.len(), 1);
        assert_eq!(eau.traverses[0].nom.as_deref(), Some("la Vouge"));
    }

    #[test]
    fn la_traversee_sans_cours_d_eau_de_meme_nature_reste_sans_nom() {
        // Le ruisseau qui passe dessus n'est pas de la nature du plan d'eau : pas de nom emprunté
        let mut plan = plan_d_eau(5.0, 20.0, 0);
        plan.nature = "Plan d'eau".to_owned();
        let eau = calculer(
            droite(),
            &route_nord(),
            &Lue {
                lignes: vec![ligne(vec![point(10.0, -50.0), point(10.0, 50.0)], 0, true)],
                surfaces: vec![plan],
            },
        );
        assert_eq!(eau.traverses.len(), 1);
        assert_eq!(eau.traverses[0].nom, None);
    }

    #[test]
    fn un_plan_d_eau_plus_large_que_la_portee_se_ferme_au_bout() {
        let eau = calculer(
            droite(),
            &route_nord(),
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
                nom: None,
                nature: "Plan d'eau".to_owned()
            }]
        );
        let eau = calculer(
            droite(),
            &route_nord(),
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
            &route_nord(),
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

    /// Le travers passe par un sommet de la rive et par un sommet du ruisseau : chacun ne compte qu'une fois.
    #[test]
    fn un_sommet_pose_sur_le_travers_ne_compte_pas_double() {
        let mut etang = plan_d_eau(5.0, 20.0, 0);
        etang.anneaux = vec![vec![
            point(5.0, 0.0),
            point(20.0, -5.0),
            point(20.0, 5.0),
            point(5.0, 0.0),
        ]];
        let ruisseau = vec![point(-8.0, -20.0), point(-8.0, 0.0), point(-8.0, 20.0)];
        let eau = calculer(
            droite(),
            &route_nord(),
            &Lue {
                lignes: vec![ligne(ruisseau, 0, false)],
                surfaces: vec![etang],
            },
        );
        let etendues: Vec<(f64, f64)> = eau.traverses.iter().map(|t| (t.de, t.a)).collect();
        assert_eq!(etendues, [(5.0, 20.0)]);
        assert_eq!(eau.cours.len(), 1);
    }

    #[test]
    fn rien_sans_contact() {
        // Ligne parallèle au travers (et hors de la portée en long), plan d'eau loin à droite : rien
        let eau = calculer(
            droite(),
            &route_nord(),
            &Lue {
                lignes: vec![ligne(vec![point(-50.0, 60.0), point(50.0, 60.0)], 0, false)],
                surfaces: vec![plan_d_eau(50.0, 70.0, 0)],
            },
        );
        assert!(eau.cours.is_empty());
        assert!(eau.traverses.is_empty());
        assert!(eau.franchissements.is_empty());
    }

    #[test]
    fn la_route_franchit_un_cours_d_eau_au_long() {
        // Rivière d'est en ouest, coupant l'axe (nord) à 18,6 m devant la photo : elle ne croise pas le travers
        let eau = calculer(
            droite(),
            &route_nord(),
            &Lue {
                lignes: vec![ligne(vec![point(-50.0, 18.6), point(50.0, 18.6)], 0, false)],
                surfaces: vec![],
            },
        );
        assert!(eau.cours.is_empty());
        assert!(eau.traverses.is_empty());
        assert_eq!(
            eau.franchissements,
            vec![Franchissement {
                le_long: 18.6,
                nom: Some("la Vouge".to_owned()),
                nature: "Ruisseau".to_owned(),
            }]
        );
    }

    #[test]
    fn franchissement_derriere_la_photo() {
        // Rivière à 13,6 m derrière la photo : le_long négatif
        let eau = calculer(
            droite(),
            &route_nord(),
            &Lue {
                lignes: vec![ligne(
                    vec![point(-50.0, -13.6), point(50.0, -13.6)],
                    0,
                    false,
                )],
                surfaces: vec![],
            },
        );
        assert_eq!(eau.franchissements.len(), 1);
        assert_eq!(eau.franchissements[0].le_long, -13.6);
    }

    #[test]
    fn franchissement_hors_portee_ecarte() {
        // Rivière à 50,1 m devant la photo : hors de la portée en long
        let eau = calculer(
            droite(),
            &route_nord(),
            &Lue {
                lignes: vec![ligne(vec![point(-50.0, 50.1), point(50.0, 50.1)], 0, false)],
                surfaces: vec![],
            },
        );
        assert!(eau.franchissements.is_empty());
    }

    #[test]
    fn les_sommets_partages_ne_doublent_pas_le_franchissement() {
        // Deux tronçons d'une même rivière qui se touchent sur l'axe : la BD TOPO met un sommet au croisement
        let eau = calculer(
            droite(),
            &route_nord(),
            &Lue {
                lignes: vec![ligne(
                    vec![point(-50.0, 18.6), point(0.0, 18.6), point(50.0, 18.6)],
                    0,
                    false,
                )],
                surfaces: vec![],
            },
        );
        assert_eq!(eau.franchissements.len(), 1);
        assert_eq!(eau.franchissements[0].le_long, 18.6);
    }
}
