// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Essais hors écran des panneaux (`panneaux.wgsl`), sautés sans adaptateur graphique.

use coeur::simulation::objets::{Dessin, Panneau};
use coeur::simulation::panneau::{Demande, ScenePanneaux, contours};
use coeur::simulation::soleil::Soleil;

use super::*;

/// Un C113 à 1,5 m à droite de la caméra et 8 m devant.
fn panneau() -> Panneau {
    Panneau {
        decalage: -1.5,
        abscisse: 8.0,
        rotation: 0.0,
        ..Panneau::default()
    }
}

fn avec_la_demande<T>(
    route: &Route,
    panneau: Panneau,
    soleil: Option<Soleil>,
    avec: impl FnOnce(&Demande) -> T,
) -> T {
    let objets = [ObjetPose {
        objet: Objet::Panneau(panneau),
        visible: true,
        gardees: Default::default(),
    }];
    avec(&Demande {
        sol: &route.sol,
        reference: Some(&route.reference),
        position: route.pose.position,
        milieu: &|_| -BORD - 1.0,
        objets: &objets,
        dimensions_importees: &[],
        cartouches_importes: &[],
        supports_importes: &[],
        soleil,
    })
}

fn pose(route: &Route, panneau: Panneau, soleil: Option<Soleil>) -> SimulationAPoser {
    let scene = avec_la_demande(route, panneau, soleil, ScenePanneaux::nouvelle);
    SimulationAPoser {
        panneaux: Some(Arc::new(scene)),
        ..couches(None, None, None)
    }
}

/// Places à l'écran du bas et du haut de la face, à son milieu.
fn milieu_de_la_face(route: &Route, panneau: Panneau) -> Pos2 {
    let contour = avec_la_demande(route, panneau, None, |d| {
        let Some(Objet::Panneau(p)) = d.objets.first().map(|o| o.objet) else {
            panic!("panneau");
        };
        contours(d, &p).remove(0)
    });
    let [largeur, hauteur] = PETITE.map(|n| n as f32);
    let vue = parametres(PETITE);
    let cadre = Cadre {
        cap_mesure: route.pose.cap,
        vue: vue.vue,
        zone: Rect::from_min_size(Pos2::ZERO, vec2(largeur, hauteur)),
        rapport: vue.rapport,
    };
    // Coins de la face : rangs 2 à 5 du contour
    let coins: Vec<Pos2> = contour[2..6]
        .iter()
        .map(|&d| cadre.vers_ecran(d).expect("à l'écran"))
        .collect();
    let somme = coins.iter().fold(vec2(0.0, 0.0), |s, p| s + p.to_vec2());
    (somme / 4.0).to_pos2()
}

fn rang(place: Pos2) -> usize {
    place.y as usize * PETITE[0] as usize + place.x as usize
}

#[test]
fn un_panneau_change_la_photo_a_sa_place_et_un_masque_la_rend() {
    let route = Route::nouvelle();
    let photo = route.panorama(|_, _, x, y| grain(x, y));
    let Some(mut banc) = Banc::nouveau(photo, PETITE) else {
        return;
    };
    let nue = banc.dessiner(None);
    let pixels = banc.dessiner(Some(pose(&route, panneau(), None)));
    let face = milieu_de_la_face(&route, panneau());
    assert_ne!(pixels[rang(face)], nue[rang(face)]);
    // Loin du support : la photo, au bit près
    let loin = Pos2::new(PETITE[0] as f32 - face.x, face.y);
    assert_eq!(pixels[rang(loin)], nue[rang(loin)]);
    let changes = pixels.iter().zip(&nue).filter(|(a, b)| a != b).count();
    assert!(changes < pixels.len() / 8, "{changes}");
    assert!(banc.dessiner(None) == nue, "la photo d'origine revient");

    let contour = [(-4.0, -4.0), (4.0, -4.0), (4.0, 4.0), (-4.0, 4.0)];
    let coins = contour.map(|(dx, dy)| {
        let cadre = Cadre {
            cap_mesure: route.pose.cap,
            vue: parametres(PETITE).vue,
            zone: Rect::from_min_size(Pos2::ZERO, vec2(PETITE[0] as f32, PETITE[1] as f32)),
            rapport: parametres(PETITE).rapport,
        };
        cadre.depuis_ecran(face + vec2(dx, dy))
    });
    let masque = Masque {
        points: coins.to_vec(),
        visible: true,
    };
    let masquee = banc.dessiner(Some(SimulationAPoser {
        masques: Some(Arc::new(Masquage::nouveau(&[masque], route.pose.cap))),
        ..pose(&route, panneau(), None)
    }));
    assert_eq!(masquee[rang(face)], nue[rang(face)]);
}

#[test]
fn l_ombre_assombrit_le_sol_selon_sa_force() {
    let route = Route::nouvelle();
    let Some(mut banc) = Banc::nouveau(route.panorama(|_, _, _, _| [ENROBE; 3]), PETITE) else {
        return;
    };
    // Soleil derrière le panneau, à 45° : l'ombre du bas de la face tombe 1 à 1,7 m devant son pied
    let soleil = Soleil {
        azimut: route.pose.cap,
        hauteur: 45.0,
    };
    let avant = banc.dessiner(None);
    let ombree = |banc: &mut Banc, force| {
        banc.dessiner(Some(SimulationAPoser {
            force_des_ombres: force,
            ..pose(&route, panneau(), Some(soleil))
        }))
    };
    let pixels = ombree(&mut banc, 0.5);
    let place = route.a_l_ecran(&parametres(PETITE), 6.7, 1.5);
    assert_eq!(avant[rang(place)][0], ENROBE);
    let sombre = pixels[rang(place)][0];
    assert!(sombre < ENROBE - 30, "{sombre}");
    let claire = ombree(&mut banc, 0.2)[rang(place)][0];
    assert!(claire > sombre + 15 && claire < ENROBE, "{claire} {sombre}");
}

#[test]
fn un_dessin_importe_et_un_dos_se_dessinent_en_opengl() {
    let route = Route::nouvelle();
    let Some(peripherique) = peripherique_gl() else {
        println!("aucun adaptateur OpenGL : essai de rendu non exécuté");
        return;
    };
    let photo = route.panorama(|_, _, _, _| [ENROBE; 3]);
    let mut banc = Banc::sur(peripherique, photo, PETITE).expect("banc");
    let face = milieu_de_la_face(&route, panneau());
    let devant = banc.dessiner(Some(pose(&route, panneau(), None)));
    let retourne = Panneau {
        retourne: true,
        ..panneau()
    };
    let dos = banc.dessiner(Some(pose(&route, retourne, None)));
    // Le fond bleu du C113, puis le gris de son dos
    let [r, _, b, _] = devant[rang(face + vec2(0.0, -6.0))];
    assert!(b > r + 40, "{r} {b}");
    let [r, v, b, _] = dos[rang(face + vec2(8.0, 0.0))];
    assert!(r.abs_diff(b) < 20 && v > 110, "{r} {v} {b}");
    let inconnu = Panneau {
        dessins: [Some(Dessin::Importe(3)), None, None],
        ..panneau()
    };
    let nue = banc.dessiner(None);
    assert!(banc.dessiner(Some(pose(&route, inconnu, None))) == nue);
}

#[test]
#[ignore = "écrit une image à regarder"]
fn planche_des_panneaux() {
    use coeur::simulation::modeles::Modele;
    use coeur::simulation::objets::Repetition;

    let route = Route::nouvelle();
    let taille = [1600, 900];
    let photo = route.panorama(|devant, droite, x, y| {
        if !(BORD - BORD_OPPOSE..=BORD).contains(&droite) {
            [110, 120, 80]
        } else if devant.rem_euclid(10.0) < 0.2 {
            [200; 3]
        } else {
            grain(x, y)
        }
    });
    let Some(mut banc) = Banc::nouveau(photo, taille) else {
        return;
    };
    let dessin = |code: &str| Modele::par_code(code).map(Dessin::Modele);
    let sur = |codes: [&str; 3], decalage, devant: f64| {
        Objet::Panneau(Panneau {
            dessins: codes.map(dessin),
            decalage,
            abscisse: devant,
            ..Panneau::default()
        })
    };
    let mut serie = sur(["J1", "", ""], 0.5, 16.0);
    if let Objet::Panneau(p) = &mut serie {
        p.repetition = Some(Repetition {
            nombre: 6,
            intervalle: 8.0,
        });
    }
    let objets = [
        sur(["AB3a", "", ""], 1.5, 8.0),
        sur(["B14 70", "M3a droite", "M3b gauche"], 1.5, 13.0),
        sur(["C113", "M9z RAPPEL", ""], -7.5, 9.0),
        sur(["J4 droite", "", ""], -7.5, 18.0),
        sur(["AB4", "", ""], -8.0, 13.0),
        serie,
    ]
    .map(|objet| ObjetPose {
        objet,
        visible: true,
        gardees: Default::default(),
    });
    let scene = ScenePanneaux::nouvelle(&Demande {
        sol: &route.sol,
        reference: Some(&route.reference),
        position: route.pose.position,
        milieu: &|_| -BORD_OPPOSE / 2.0,
        objets: &objets,
        dimensions_importees: &[],
        cartouches_importes: &[],
        supports_importes: &[],
        soleil: Some(Soleil {
            azimut: route.pose.cap + 130.0,
            hauteur: 35.0,
        }),
    });
    let pose = SimulationAPoser {
        panneaux: Some(Arc::new(scene)),
        ..couches(None, Some(route.poser(&[continue_devant(3.0)])), None)
    };
    let pixels: Vec<Color32> = banc
        .dessiner(Some(pose))
        .iter()
        .map(|&[r, v, b, _]| Color32::from_rgb(r, v, b))
        .collect();
    let planche = ColorImage::new(taille.map(|n| n as usize), pixels);
    crate::planche::ecrire(&planche, "panneaux");
}
