// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

use crate::inclinaison::{angles, redresser};
use crate::repere::{vers_geographique, vers_local};
use crate::simulation::essais::{PHOTO, point, pose};
use crate::simulation::modeles::Modele;
use crate::simulation::objets::{Objet, Repetition};

use super::maillage::{DOS, FACE, MAT, MAT_CARRE, MAT_RECT, OMBRE_DE_MAT};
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
            reference: Some(&self.reference),
            position: PHOTO,
            milieu: &|_| -3.0,
            objets,
            dimensions_importees: &[[2.0, 1.0]],
            cartouches_importes: &[0.0],
            supports_importes: &[],
            soleil,
        }
    }

    fn mailler(&self, panneaux: &[Panneau], soleil: Option<Soleil>) -> ScenePanneaux {
        let objets: Vec<ObjetPose> = panneaux
            .iter()
            .map(|&p| ObjetPose {
                objet: Objet::Panneau(p),
                visible: true,
                gardees: Default::default(),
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
    assert!(mat.iter().all(|s| s.nature == MAT_RECT));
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
}

#[test]
fn les_exemplaires_hors_de_la_reference_sont_omis() {
    let banc = Scene::nouvelle(0.0, 0.0);
    let pied = |abscisse| {
        let panneau = Panneau {
            abscisse,
            ..panneau(2.0)
        };
        direction_du_pied(&banc.demande(&[], None), &panneau)
            .map(|d| banc.sol.point_a_hauteur(d, 0.0).expect("sol").nord)
    };
    assert_eq!(pied(90.0), None);
    assert!(pied(60.02).is_some_and(|nord| (nord - 60.02).abs() < 1e-3));
    // Le premier exemplaire derrière le bout, les suivants dans la ligne
    let serie = Panneau {
        abscisse: -40.0,
        repetition: Some(Repetition {
            nombre: 8,
            intervalle: 10.0,
        }),
        ..panneau(2.0)
    };
    let dedans = serie
        .abscisses()
        .filter(|&a| (0.0..=60.0).contains(&a))
        .count();
    assert_eq!(contours(&banc.demande(&[], None), &serie).len(), dedans);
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

#[test]
fn un_panneau_penche_a_droite_de_qui_le_regarde_sans_quitter_son_pied() {
    let banc = Scene::nouvelle(0.0, 0.0);
    // À droite de face, à gauche de dos, et droit devant : « à droite » reste la droite de l'image
    for (decalage, retourne) in [(2.0, false), (-8.0, false), (-3.0, true)] {
        let droit = Panneau {
            retourne,
            ..panneau(decalage)
        };
        let penche = Panneau {
            inclinaison: 5.0,
            ..droit
        };
        let demande = banc.demande(&[], None);
        assert_eq!(
            direction_du_pied(&demande, &droit),
            direction_du_pied(&demande, &penche)
        );
        let haut = |p: &Panneau| {
            let contour = contours(&demande, p).remove(0);
            let sommet = contour
                .iter()
                .map(|d| d.elevation)
                .fold(f64::NEG_INFINITY, f64::max);
            let hauts: Vec<f64> = contour
                .iter()
                .filter(|d| d.elevation > sommet - 1.0)
                .map(|d| (d.cap + 180.0).rem_euclid(360.0))
                .collect();
            hauts.iter().sum::<f64>() / hauts.len() as f64
        };
        let ecart = haut(&penche) - haut(&droit);
        assert!((0.5..1.5).contains(&ecart), "{decalage} : {ecart}");
        let maillage = |p| banc.mailler(&[p], None).sommets;
        assert_ne!(maillage(droit), maillage(penche));
    }
}

/// Un panneau au carrefour à `est` m à droite et `nord` m devant, face à la caméra.
fn au_carrefour(est: f64, nord: f64) -> Panneau {
    Panneau {
        carrefour: Some(AuCarrefour::face_a(
            vers_geographique(point(est, nord), PHOTO),
            PHOTO,
        )),
        ..Panneau::default()
    }
}

/// (distance, azimut en degrés) du pied d'un panneau au carrefour.
fn place_au_carrefour(panneau: &Panneau) -> (f64, f64) {
    let p = vers_local(panneau.carrefour.expect("au carrefour").pied, PHOTO);
    (p.est.hypot(p.nord), p.est.atan2(p.nord).to_degrees())
}

#[test]
fn au_carrefour_le_panneau_fait_face_puis_se_tourne() {
    let banc = Scene::nouvelle(0.0, 0.0);
    let mut panneau = au_carrefour(-5.0, 10.0);
    let natures = |p: &Panneau| -> Vec<f32> {
        let scene = banc.mailler(&[*p], None);
        scene.sommets.iter().map(|s| s.nature).collect()
    };
    let carrefour = panneau.carrefour.expect("au carrefour");
    assert!(carrefour.tourne(PHOTO).abs() < 1e-9);
    assert!(natures(&panneau).contains(&FACE) && !natures(&panneau).contains(&DOS));
    panneau
        .carrefour
        .as_mut()
        .expect("là")
        .tourner(PHOTO, 180.0);
    let tourne = panneau.carrefour.expect("là").tourne(PHOTO);
    assert!((tourne - 180.0).abs() < 1e-9, "{tourne}");
    assert!(natures(&panneau).contains(&DOS) && !natures(&panneau).contains(&FACE));
}

#[test]
fn deplacer_et_pousser_gardent_l_angle_dont_il_est_tourne() {
    let mut carrefour = au_carrefour(3.0, 10.0).carrefour.expect("au carrefour");
    carrefour.tourner(PHOTO, 30.0);
    let loin = carrefour.deplacer(PHOTO, 40.0, -70.0);
    assert!((loin.tourne(PHOTO) - 30.0).abs() < 1e-6);
    assert!((loin.distance(PHOTO) - 40.0).abs() < 1e-6);
    // La distance reste dans ses bornes
    assert!((carrefour.deplacer(PHOTO, 500.0, 0.0).distance(PHOTO) - 100.0).abs() < 1e-6);
    let pousse = carrefour.pousser(PHOTO, 0.5, 1.0);
    assert!((pousse.tourne(PHOTO) - 30.0).abs() < 1e-6);
    let avant = carrefour.distance(PHOTO);
    assert!((pousse.distance(PHOTO) - avant - 1.0).abs() < 1e-6);
    // Vers la droite : l'azimut croît
    let azimut = |c: AuCarrefour| {
        place_au_carrefour(&Panneau {
            carrefour: Some(c),
            ..Panneau::default()
        })
        .1
    };
    let ecart = azimut(pousse) - azimut(carrefour);
    assert!((ecart - (0.5 / avant).to_degrees()).abs() < 1e-6, "{ecart}");
}

#[test]
fn sans_reference_seul_le_panneau_au_carrefour_se_dresse() {
    let banc = Scene::nouvelle(0.0, 0.0);
    let demande = Demande {
        reference: None,
        ..banc.demande(&[], None)
    };
    assert_eq!(contours(&demande, &au_carrefour(-5.0, 10.0)).len(), 1);
    assert!(direction_du_pied(&demande, &au_carrefour(-5.0, 10.0)).is_some());
    assert!(contours(&demande, &panneau(2.0)).is_empty());
    assert!(direction_du_pied(&demande, &panneau(2.0)).is_none());
    // La série est ignorée au carrefour ; trop loin, rien
    let serie = Panneau {
        repetition: Some(Repetition {
            nombre: 4,
            intervalle: 5.0,
        }),
        ..au_carrefour(-5.0, 10.0)
    };
    assert_eq!(contours(&demande, &serie).len(), 1);
    assert!(contours(&demande, &au_carrefour(0.0, 120.0)).is_empty());
}

#[test]
fn au_carrefour_le_glissement_en_long_change_la_distance_et_en_travers_l_azimut() {
    let banc = Scene::nouvelle(0.0, 0.0);
    let demande = banc.demande(&[], None);
    let depart = au_carrefour(-4.0, 10.0);
    let (distance, azimut) = place_au_carrefour(&depart);
    let glisse = |but: &Panneau, glissement| {
        let visee = direction_du_pied(&demande, but).expect("visible");
        glisser_le_pied(&demande, &depart, visee, glissement, [0.0, 0.0]).expect("glissé")
    };
    let deplace = |d: f64, a: f64| Panneau {
        carrefour: depart.carrefour.map(|c| c.deplacer(PHOTO, d, a)),
        ..depart
    };
    for voulue in [2.2, 30.0] {
        let fin = glisse(&deplace(voulue, azimut), Glissement::EnLong);
        let (d, a) = place_au_carrefour(&fin);
        assert!(
            (d - voulue).abs() < 0.01 && (a - azimut).abs() < 1e-6,
            "{d} {a}"
        );
    }
    let fin = glisse(&deplace(distance, azimut + 25.0), Glissement::EnTravers);
    let (d, a) = place_au_carrefour(&fin);
    assert!(
        (d - distance).abs() < 1e-6 && (a - azimut - 25.0).abs() < 0.01,
        "{d} {a}"
    );
}

#[test]
fn deux_mats_s_arretent_sous_le_cartouche_un_seul_le_porte() {
    let banc = Scene::nouvelle(0.0, 0.0);
    let importe = Panneau {
        dessins: [Some(Dessin::Importe(0)), None, None],
        ..panneau(2.0)
    };
    let haut = |taille: [f64; 2], cartouche: f64| {
        let demande = Demande {
            dimensions_importees: &[taille],
            cartouches_importes: &[cartouche],
            ..banc.demande(&[], None)
        };
        exemplaires(&demande, &importe)[0].haut_des_mats()
    };
    assert!((haut([2.0, 1.0], 0.0) - haut([2.0, 1.0], 0.3) - 0.3).abs() < 1e-9);
    assert_eq!(haut([1.0, 1.0], 0.0), haut([1.0, 1.0], 0.3));
}

#[test]
fn panneau_simple_a_mat_rectangulaire_et_directionnel_a_mats_ronds() {
    let banc = Scene::nouvelle(0.0, 0.0);
    // Soleil à droite (azimut 90°, hauteur 45°)
    let soleil_droite = Soleil {
        azimut: 90.0,
        hauteur: 45.0,
    };
    let simple = Panneau {
        rotation: 20.0,
        ..panneau(2.0)
    };
    let scene_simple = banc.mailler(&[simple], Some(soleil_droite));
    let mat_simple = sommets_de(&scene_simple, &scene_simple.elements[0]);
    assert!(mat_simple.iter().all(|s| s.nature == MAT_RECT));
    assert!(
        mat_simple[0].repere_mat[0] > 0.5,
        "soleil à droite attendu : {:?}",
        mat_simple[0].repere_mat
    );
    assert!(
        mat_simple[0].repere_mat[2].abs() > 0.1,
        "biais non nul attendu : {:?}",
        mat_simple[0].repere_mat
    );
    assert!(mat_simple[0].bornes_mat[0] > 0.5);
    assert!(mat_simple[0].bornes_mat[1] > mat_simple[0].bornes_mat[0]);

    // Sans soleil : direction solaire nulle
    let sans_soleil = banc.mailler(&[simple], None);
    let mat_couvert = sommets_de(&sans_soleil, &sans_soleil.elements[0]);
    assert_eq!(mat_couvert[0].repere_mat[0], 0.0);
    assert_eq!(mat_couvert[0].repere_mat[1], 0.0);

    // Panneau importé (directionnel) : mâts ronds
    let importe = Panneau {
        dessins: [Some(Dessin::Importe(0)), None, None],
        ..panneau(2.0)
    };
    let demande = Demande {
        dimensions_importees: &[[2.0, 0.8]],
        cartouches_importes: &[0.0],
        ..banc.demande(&[], Some(soleil_droite))
    };
    let objets = [ObjetPose {
        objet: Objet::Panneau(importe),
        visible: true,
        gardees: Default::default(),
    }];
    let scene_dir = ScenePanneaux::nouvelle(&Demande {
        objets: &objets,
        ..demande
    });
    let mats_dir: Vec<_> = scene_dir
        .elements
        .iter()
        .filter(|e| e.dessin.is_none())
        .collect();
    assert_eq!(mats_dir.len(), 2);
    for m in mats_dir {
        let s = sommets_de(&scene_dir, m);
        assert!(s.iter().all(|p| p.nature == MAT));
        assert_eq!(s[0].repere_mat[2], 0.0);
    }
}

#[test]
fn choix_du_nombre_et_de_la_section_de_mat() {
    use crate::simulation::objets::{NombreDeMats, SectionDeMat};

    let banc = Scene::nouvelle(0.0, 0.0);
    // Deux mâts forcés sur un panneau simple étroit (C113)
    let deux_mats = Panneau {
        nombre_de_mats: NombreDeMats::Deux,
        ..panneau(2.0)
    };
    let scene_deux = banc.mailler(&[deux_mats], None);
    let nb = scene_deux
        .elements
        .iter()
        .filter(|e| e.dessin.is_none())
        .count();
    assert_eq!(nb, 2);

    // Un seul mât forcé sur un panneau large de 2,0 m
    let un_mat = Panneau {
        dessins: [Some(Dessin::Importe(0)), None, None],
        nombre_de_mats: NombreDeMats::Un,
        ..panneau(2.0)
    };
    let objets = [ObjetPose {
        objet: Objet::Panneau(un_mat),
        visible: true,
        gardees: Default::default(),
    }];
    let scene_un = ScenePanneaux::nouvelle(&Demande {
        dimensions_importees: &[[2.0, 0.8]],
        cartouches_importes: &[0.0],
        objets: &objets,
        ..banc.demande(&[], None)
    });
    assert_eq!(
        scene_un
            .elements
            .iter()
            .filter(|e| e.dessin.is_none())
            .count(),
        1
    );

    // Mât rond Ø 76 mm exactement 76 / 60,3 plus large qu'un mât rond Ø 60,3 mm
    let largeur_mat = |section| {
        let p = Panneau {
            section_de_mat: section,
            ..panneau(2.0)
        };
        let scene = banc.mailler(&[p], None);
        let s = sommets_de(&scene, &scene.elements[0]);
        assert!(s.iter().all(|v| v.nature == MAT));
        let xs: Vec<f32> = s.iter().map(|v| v.direction[0]).collect();
        let min = xs.iter().copied().fold(f32::INFINITY, f32::min);
        let max = xs.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        max - min
    };
    let l60 = largeur_mat(SectionDeMat::Rond60);
    let l76 = largeur_mat(SectionDeMat::Rond76);
    assert!(
        (l76 / l60 - 76.0 / 60.3).abs() < 1e-3,
        "rapport attendu 76/60,3, obtenu {l76} / {l60}"
    );

    // Mât carré 80 × 80 vu de face : même largeur que 80 × 40, et nature MAT_CARRE
    let largeur_de_face = |section| {
        let p = Panneau {
            decalage: -3.0,
            rotation: 0.0,
            section_de_mat: section,
            ..panneau(0.0)
        };
        let scene = banc.mailler(&[p], None);
        let s = sommets_de(&scene, &scene.elements[0]);
        let xs: Vec<f32> = s.iter().map(|v| v.direction[0]).collect();
        let min = xs.iter().copied().fold(f32::INFINITY, f32::min);
        let max = xs.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        (max - min, s[0].nature)
    };
    let (l_rect_face, n_rect) = largeur_de_face(SectionDeMat::Rectangulaire40x80);
    let (l_carre_face, n_carre) = largeur_de_face(SectionDeMat::Carre80x80);
    assert_eq!(n_rect, MAT_RECT);
    assert_eq!(n_carre, MAT_CARRE);
    assert!(
        (l_rect_face - l_carre_face).abs() < 1e-4,
        "largeur de face attendue identique : {l_rect_face} vs {l_carre_face}"
    );

    // SD2 et SD3 : sections officielles (Ø 114 / Ø 76 = 1,5)
    let largeur_importe = |taille: [f64; 2], section| {
        let p = Panneau {
            dessins: [Some(Dessin::Importe(0)), None, None],
            section_de_mat: section,
            decalage: -3.0,
            rotation: 0.0,
            nombre_de_mats: NombreDeMats::Un,
            ..panneau(0.0)
        };
        let objets = [ObjetPose {
            objet: Objet::Panneau(p),
            visible: true,
            gardees: Default::default(),
        }];
        let scene = ScenePanneaux::nouvelle(&Demande {
            dimensions_importees: &[taille],
            cartouches_importes: &[0.0],
            objets: &objets,
            ..banc.demande(&[], None)
        });
        let mat = scene
            .elements
            .iter()
            .find(|e| e.dessin.is_none())
            .expect("mat");
        let s = sommets_de(&scene, mat);
        let xs: Vec<f32> = s.iter().map(|v| v.direction[0]).collect();
        xs.iter().copied().fold(f32::NEG_INFINITY, f32::max)
            - xs.iter().copied().fold(f32::INFINITY, f32::min)
    };
    let l_sd2_76 = largeur_importe([2.0, 0.8], SectionDeMat::Rond76);
    let l_sd3_114 = largeur_importe([3.0, 1.0], SectionDeMat::Rond114);
    assert!(
        (l_sd3_114 / l_sd2_76 - 114.0 / 76.0).abs() < 1e-3,
        "rapport attendu 114/76, obtenu {l_sd3_114} / {l_sd2_76}"
    );

    // Alias JSON : un ancien fichier avec "Rond80" se relit en Rond76
    let ancien_rond: SectionDeMat = serde_json::from_str("\"Rond80\"").expect("alias");
    assert_eq!(ancien_rond, SectionDeMat::Rond76);

    // Rétrocompatibilité JSON : un panneau sans ces champs désérialise en Auto
    let mut valeur = serde_json::to_value(Panneau::default()).expect("json");
    assert!(valeur.get("nombre_de_mats").is_none());
    assert!(valeur.get("section_de_mat").is_none());
    let relu: Panneau = serde_json::from_value(valeur).expect("relu");
    assert_eq!(relu.nombre_de_mats, NombreDeMats::Auto);
    assert_eq!(relu.section_de_mat, SectionDeMat::Auto);
    valeur = serde_json::json!({
        "dessins": [null, null, null],
        "gamme": "Normale",
        "decalage": 2.0,
        "abscisse": 10.0,
        "pied": 0.0,
        "hauteur": 1.0,
        "rotation": 0.0,
        "retourne": false,
        "repetition": null
    });
    let ancien: Panneau = serde_json::from_value(valeur).expect("ancien");
    assert_eq!(ancien.nombre_de_mats, NombreDeMats::Auto);
    assert_eq!(ancien.section_de_mat, SectionDeMat::Auto);
    assert_eq!(ancien.echelle, 1.0);
}

#[test]
fn l_echelle_redimensionne_l_ensemble_sans_changer_le_nombre_de_mats() {
    let banc = Scene::nouvelle(0.0, 0.0);
    // Panneau de 1,20 m : reste à 1 mât même à +20 % (1,44 m > 1,30 m)
    let base = Panneau {
        dessins: [Some(Dessin::Importe(0)), None, None],
        echelle: 1.0,
        ..panneau(2.0)
    };
    let agrandi = Panneau {
        echelle: 1.2,
        ..base
    };
    let mesurer = |p: Panneau| {
        let objets = [ObjetPose {
            objet: Objet::Panneau(p),
            visible: true,
            gardees: Default::default(),
        }];
        let demande = Demande {
            dimensions_importees: &[[1.2, 0.6]],
            cartouches_importes: &[0.0],
            objets: &objets,
            ..banc.demande(&[], None)
        };
        let scene = ScenePanneaux::nouvelle(&demande);
        let mats: Vec<_> = scene
            .elements
            .iter()
            .filter(|e| e.dessin.is_none())
            .collect();
        assert_eq!(mats.len(), 1);
        let s = sommets_de(&scene, mats[0]);
        let xs: Vec<f32> = s.iter().map(|v| v.direction[0]).collect();
        let larg = xs.iter().copied().fold(f32::NEG_INFINITY, f32::max)
            - xs.iter().copied().fold(f32::INFINITY, f32::min);
        (s[0].bornes_mat[0], s[0].bornes_mat[1], larg)
    };
    let (bas0, haut0, larg0) = mesurer(base);
    let (bas1, haut1, larg1) = mesurer(agrandi);
    assert!((bas1 / bas0 - 1.2).abs() < 1e-3, "{bas1} / {bas0}");
    assert!((haut1 / haut0 - 1.2).abs() < 1e-3, "{haut1} / {haut0}");
    assert!((larg1 / larg0 - 1.2).abs() < 1e-3, "{larg1} / {larg0}");
}
