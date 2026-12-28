// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

use crate::inclinaison::{angles, redresser};
use crate::simulation::essais::{point, pose};
use crate::simulation::modeles::Modele;
use crate::simulation::objets::{Objet, Repetition};

use super::maillage::{DOS, FACE, MAT, OMBRE_DE_MAT};
use super::*;

/// Caméra à 2 m, de niveau, cap nord ; référence droite à 3 m à droite, milieu de chaussée dans l'axe.
struct Scene {
    sol: SolSimulation,
    reference: Reference,
}

impl Scene {
    fn nouvelle(avant: f64, droite: f64) -> Self {
        Self {
            sol: SolSimulation::nouveau(pose(0.0, avant, droite, 2.0), None),
            reference: Reference::nouvelle(&[point(3.0, 0.0), point(3.0, 60.0)], 0.0)
                .expect("référence"),
        }
    }

    fn demande<'a>(&'a self, objets: &'a [ObjetPose], soleil: Option<Soleil>) -> Demande<'a> {
        Demande {
            sol: &self.sol,
            reference: &self.reference,
            milieu: &|_| -3.0,
            objets,
            dimensions_importees: &[[2.0, 1.0]],
            soleil,
        }
    }

    fn mailler(&self, panneaux: &[Panneau], soleil: Option<Soleil>) -> ScenePanneaux {
        let objets: Vec<ObjetPose> = panneaux
            .iter()
            .map(|&p| ObjetPose {
                objet: Objet::Panneau(p),
                visible: true,
            })
            .collect();
        ScenePanneaux::nouvelle(&self.demande(&objets, soleil))
    }
}

/// Un C113 à `decalage` de la référence, à 10 m devant, sans rotation.
fn panneau(decalage: f64) -> Panneau {
    Panneau {
        decalage,
        abscisse: 10.0,
        rotation: 0.0,
        ..Panneau::default()
    }
}

fn sommets_de<'a>(scene: &'a ScenePanneaux, element: &Element) -> Vec<&'a SommetPanneau> {
    scene.indices[element.indices.start as usize..element.indices.end as usize]
        .iter()
        .map(|&i| &scene.sommets[i as usize])
        .collect()
}

#[test]
fn la_taille_angulaire_et_la_hauteur_sous_panneau() {
    let banc = Scene::nouvelle(0.0, 0.0);
    // Dans l'axe de la caméra, à 10 m
    let contour = &contours(&banc.demande(&[], None), &panneau(-3.0))[0];
    let elevation = |d: f64| (d - 2.0).atan2(9.95).to_degrees();
    let (bas, haut) = (contour[2].elevation, contour[3].elevation);
    assert!((bas - elevation(1.0)).abs() < 0.01, "{bas}");
    assert!((haut - elevation(1.701)).abs() < 0.01, "{haut}");
    let largeur = contour[4].cap - contour[3].cap;
    let attendue = 2.0 * (0.3505_f64 / 9.95).atan().to_degrees();
    assert!(
        (largeur.rem_euclid(360.0) - attendue).abs() < 0.01,
        "{largeur}"
    );
    let pied = direction_du_pied(&banc.demande(&[], None), &panneau(-3.0)).expect("pied");
    let p = banc.sol.point_a_hauteur(pied, 0.0).expect("sol");
    assert!(
        (p.est).abs() < 1e-3 && (p.nord - 10.0).abs() < 1e-3,
        "{p:?}"
    );
}

#[test]
fn la_face_suit_le_cote_et_le_retournement() {
    let banc = Scene::nouvelle(0.0, 0.0);
    for (decalage, retourne, nature) in [
        (2.0, false, FACE),
        (2.0, true, DOS),
        (-8.0, false, DOS),
        (-8.0, true, FACE),
    ] {
        let scene = banc.mailler(
            &[Panneau {
                retourne,
                ..panneau(decalage)
            }],
            None,
        );
        let dessin = scene.elements.iter().find(|e| e.dessin.is_some());
        let sommets = sommets_de(&scene, dessin.expect("dessin"));
        assert_eq!(sommets[0].nature, nature, "{decalage} {retourne}");
        assert_eq!(sommets[0].lumiere, 0.9);
        // Mât puis dessin vu de face, l'inverse vu de dos
        assert_eq!(scene.elements[0].dessin.is_none(), nature == FACE);
        assert!(scene.ombres.is_empty());
    }
}

#[test]
fn le_mat_est_vertical_malgre_une_pose_inclinee() {
    let banc = Scene::nouvelle(3.0, -2.0);
    let scene = banc.mailler(&[panneau(2.0)], None);
    let mat = sommets_de(&scene, &scene.elements[0]);
    assert!(mat.iter().all(|s| s.nature == MAT));
    let verticale = banc.sol.pose().verticale_vraie;
    let cap_vrai = |s: &SommetPanneau| {
        let [x, y, z] = s.direction.map(f64::from);
        let (cap, elevation) = angles([x, z, y]);
        redresser(verticale, cap, elevation).0
    };
    let gauche: Vec<f64> = mat
        .iter()
        .filter(|s| s.uv[0] < 0.0)
        .map(|s| cap_vrai(s))
        .collect();
    assert!(
        gauche.windows(2).all(|p| (p[0] - p[1]).abs() < 1e-3),
        "{gauche:?}"
    );
}

#[test]
fn l_ombre_du_mat_vaut_la_hauteur_sur_la_tangente() {
    let banc = Scene::nouvelle(0.0, 0.0);
    let soleil = Soleil {
        azimut: 120.0,
        hauteur: 35.0,
    };
    let scene = banc.mailler(&[panneau(2.0)], Some(soleil));
    let ombre = sommets_de(&scene, &scene.ombres[0]);
    assert!(ombre.iter().all(|s| s.nature == OMBRE_DE_MAT));
    // Repère de la photo de niveau, cap nord : x à l'est, z au nord. Le bout : un sommet de chaque bord du tube
    let bout = |bord: f32| {
        let sommet = ombre
            .iter()
            .find(|s| s.uv[0] * bord > 0.0 && (s.uv[1] - 1.0).abs() < 1e-6)
            .expect("bout");
        sommet.direction.map(f64::from)
    };
    let (a, b) = (bout(-1.0), bout(1.0));
    let (est, nord) = ((a[0] + b[0]) / 2.0, (a[2] + b[2]) / 2.0);
    let (dx, dy) = (est - 5.0, nord - 10.0);
    let longueur = 1.0 / soleil.hauteur.to_radians().tan();
    assert!((dx.hypot(dy) - longueur).abs() < 1e-3, "{dx} {dy}");
    let azimut = dx.atan2(dy).to_degrees().rem_euclid(360.0);
    assert!((azimut - 300.0).abs() < 0.1, "{azimut}");
    let bas = Soleil {
        hauteur: 2.0,
        ..soleil
    };
    assert!(banc.mailler(&[panneau(2.0)], Some(bas)).ombres.is_empty());
}

#[test]
fn les_exemplaires_vont_du_plus_loin_au_plus_proche() {
    let banc = Scene::nouvelle(0.0, 0.0);
    let proche = panneau(2.0);
    let loin = Panneau {
        abscisse: 40.0,
        ..panneau(2.0)
    };
    let scene = banc.mailler(&[proche, loin], None);
    let distance = |e: &Element| f64::from(sommets_de(&scene, e)[0].direction[2]);
    let distances: Vec<f64> = scene.elements.iter().map(distance).collect();
    assert_eq!(distances.len(), 4);
    assert!(distances[1] > 30.0 && distances[2] < 20.0, "{distances:?}");
}

#[test]
fn la_serie_s_arrete_au_bout_de_la_reference() {
    let banc = Scene::nouvelle(0.0, 0.0);
    let balise = Panneau {
        dessins: [Modele::par_code("J1").map(Dessin::Modele), None, None],
        repetition: Some(Repetition {
            nombre: 8,
            intervalle: 10.0,
        }),
        ..panneau(2.0)
    };
    // De 10 à 60 m par 10
    assert_eq!(contours(&banc.demande(&[], None), &balise).len(), 6);
    let scene = banc.mailler(&[balise], None);
    assert_eq!(scene.elements.len(), 6);
    assert!(scene.elements.iter().all(|e| e.dessin.is_some()));
    // Un pied au-delà de la référence est ramené à son bout
    let loin = Panneau {
        abscisse: 90.0,
        ..panneau(2.0)
    };
    let pied = direction_du_pied(&banc.demande(&[], None), &loin).expect("pied");
    let p = banc.sol.point_a_hauteur(pied, 0.0).expect("sol");
    assert!((p.nord - 60.0).abs() < 1e-3, "{p:?}");
}

#[test]
fn un_dessin_large_a_deux_mats() {
    let banc = Scene::nouvelle(0.0, 0.0);
    let large = Panneau {
        dessins: [Some(Dessin::Importe(0)), None, None],
        ..panneau(2.0)
    };
    let scene = banc.mailler(&[large], None);
    assert_eq!(
        scene.elements.iter().filter(|e| e.dessin.is_none()).count(),
        2
    );
    assert_eq!(contours(&banc.demande(&[], None), &large)[0].len(), 12);
    let inconnu = Panneau {
        dessins: [Some(Dessin::Importe(7)), None, None],
        ..panneau(2.0)
    };
    assert!(banc.mailler(&[inconnu], None).vide());
}
