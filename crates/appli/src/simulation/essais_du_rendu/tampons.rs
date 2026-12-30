// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Essais hors écran du tampon (`tampon.wgsl`) : un panneau sur son mât, devant une haie et un ciel, sur une route de
//! synthèse.

use std::sync::atomic::AtomicBool;

use coeur::simulation::effacement::Copie;
use coeur::simulation::rebouchage::{Demande, Piece, Trou, reboucher};
use coeur::simulation::tampon::{Tampon, Tamponnage, tamponner};

use super::*;
use crate::simulation::source::lecteur_des_directions;

/// Le mât et le centre du panneau, en degrés depuis le cap de la photo et au-dessus de l'horizon.
const MAT: [(f64, f64); 2] = [(-7.3, -6.7), (-8.0, 1.0)];
const CENTRE_DU_PANNEAU: (f64, f64) = (-7.0, 3.0);
/// Le contour cliqué : le panneau et le mât.
const CONTOUR: [(f64, f64); 8] = [
    (-8.8, 4.8),
    (-5.2, 4.8),
    (-5.2, 1.2),
    (-6.4, 1.2),
    (-6.4, -8.6),
    (-7.6, -8.6),
    (-7.6, 1.2),
    (-8.8, 1.2),
];

/// Nombre sans suite apparente de 0 à 1, pour chaque case d'une grille.
fn hasard(x: i64, y: i64) -> f64 {
    let mut h = (x.wrapping_mul(374_761_393) ^ y.wrapping_mul(668_265_263)) as u64;
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    f64::from((h >> 8) as u32 & 0xffff) / 65_535.0
}

/// Bruit lisse de maille `maille`, de 0 à 1.
fn bruit(x: f64, y: f64, maille: f64) -> f64 {
    let (x, y) = (x / maille, y / maille);
    let (i, j) = (x.floor() as i64, y.floor() as i64);
    let (u, v) = (x - x.floor(), y - y.floor());
    let bas = hasard(i, j) * (1.0 - u) + hasard(i + 1, j) * u;
    let haut = hasard(i, j + 1) * (1.0 - u) + hasard(i + 1, j + 1) * u;
    bas * (1.0 - v) + haut * v
}

/// Le fond sans le panneau : un ciel en dégradé, une haie, un accotement et la route. `lacet` et `elevation` en degrés.
fn fond(lacet: f64, elevation: f64) -> [f64; 3] {
    let cime = 2.0 + 1.4 * bruit(lacet, 0.0, 2.5) + 0.5 * bruit(lacet, 7.0, 0.6);
    if elevation > cime {
        let t = (elevation / 40.0).min(1.0);
        let nuage = 25.0 * (bruit(lacet, elevation, 6.0) - 0.5);
        [
            185.0 - 90.0 * t + nuage,
            205.0 - 60.0 * t + nuage,
            230.0 - 15.0 * t + nuage,
        ]
    } else if elevation > -2.5 {
        let feuilles = 55.0 * (bruit(lacet, elevation, 0.45) - 0.5);
        let touffes = 35.0 * (bruit(lacet, elevation, 1.8) - 0.5);
        let v = feuilles + touffes + 3.0 * elevation;
        [62.0 + 0.7 * v, 88.0 + v, 45.0 + 0.5 * v]
    } else {
        let grain = 30.0 * (bruit(lacet, elevation, 0.25) - 0.5);
        let t = (bruit(lacet, elevation, 3.0) - 0.5) * 20.0;
        let droite = lacet * 0.35 + elevation;
        if droite > -3.0 {
            [118.0 + grain + t, 112.0 + grain + t, 70.0 + grain]
        } else {
            [105.0 + grain + t; 3]
        }
    }
}

fn dans([(x0, x1), (y0, y1)]: [(f64, f64); 2], lacet: f64, elevation: f64) -> bool {
    (x0..x1).contains(&lacet) && (y0..y1).contains(&elevation)
}

/// Le fond, le mât et le panneau rond à couronne rouge.
fn scene(lacet: f64, elevation: f64) -> [u8; 3] {
    let rayon = (lacet - CENTRE_DU_PANNEAU.0).hypot(elevation - CENTRE_DU_PANNEAU.1);
    let couleur = if rayon < 1.15 {
        [235.0, 235.0, 230.0]
    } else if rayon < 1.5 {
        [190.0, 30.0, 35.0]
    } else if dans(MAT, lacet, elevation) {
        [150.0, 155.0, 160.0]
    } else {
        fond(lacet, elevation)
    };
    couleur.map(|c| c.clamp(0.0, 255.0) as u8)
}

fn photo(couleur: impl Fn(f64, f64) -> [u8; 3]) -> Arc<Image> {
    image(2048, 1024, |x, y| {
        let lacet = (f64::from(x) + 0.5) / 2048.0 * 360.0 - 180.0;
        let elevation = 90.0 - (f64::from(y) + 0.5) / 1024.0 * 180.0;
        couleur(lacet, elevation)
    })
}

fn tampon(cap: f64) -> Tampon {
    Tampon {
        points: CONTOUR
            .map(|(lacet, elevation)| Direction {
                cap: (cap + lacet).rem_euclid(360.0),
                elevation,
            })
            .to_vec(),
        ..Tampon::default()
    }
}

fn tamponnage(route: &Route, photo: &Image) -> Arc<Tamponnage> {
    let cap = route.pose.cap;
    let lire = lecteur_des_directions(Some(photo), cap, Contour::Ellipse);
    let tamponne = tamponner(&tampon(cap), cap, &lire);
    assert!(tamponne.decalage.is_some());
    Arc::new(tamponne.maillage)
}

fn avec(tamponnage: Arc<Tamponnage>) -> SimulationAPoser {
    SimulationAPoser {
        tampons: Some(tamponnage),
        ..couches(None, None, None)
    }
}

/// Vue de face, un peu agrandie sur le panneau.
fn vue(taille: [u32; 2]) -> Parametres {
    let mut vue = parametres(taille);
    vue.vue.lacet = (-7.0_f64).to_radians();
    vue.vue.tangage = (-1.5_f64).to_radians();
    vue.vue.champ_vertical = 24.0_f64.to_radians();
    vue
}

/// Plus grand et moyen écarts (0 à 255) entre deux images dans le carré de l'objet.
fn ecarts(a: &[[u8; 4]], b: &[[u8; 4]], masque: &[bool]) -> (u8, f64) {
    let ecarts: Vec<u8> = a
        .iter()
        .zip(b)
        .zip(masque)
        .filter(|&(_, &dedans)| dedans)
        .map(|((a, b), _)| (0..3).map(|i| a[i].abs_diff(b[i])).max().unwrap_or(0))
        .collect();
    let somme: f64 = ecarts.iter().map(|&e| f64::from(e)).sum();
    (
        ecarts.iter().copied().max().unwrap_or(0),
        somme / ecarts.len() as f64,
    )
}

fn en_couleurs(pixels: &[[u8; 4]]) -> Vec<Color32> {
    pixels
        .iter()
        .map(|&[r, v, b, _]| Color32::from_rgb(r, v, b))
        .collect()
}

#[test]
fn le_panneau_et_son_mat_disparaissent_devant_un_ciel_uni() {
    let route = Route::nouvelle();
    let uni = |lacet: f64, elevation: f64| {
        let avec_panneau = scene(lacet, elevation);
        let objet = avec_panneau != fond(lacet, elevation).map(|c| c.clamp(0.0, 255.0) as u8);
        if objet { avec_panneau } else { [120, 140, 160] }
    };
    let image = photo(uni);
    let Some(mut banc) = Banc::nouveau(Arc::clone(&image), PETITE) else {
        return;
    };
    let nue = banc.dessiner(None);
    let otee = banc.dessiner(Some(avec(tamponnage(&route, &image))));
    let attendu = [120, 140, 160, 255];
    assert!(nue.iter().any(|p| p[0] > 180));
    let restes = otee
        .iter()
        .filter(|p| (0..3).any(|i| p[i].abs_diff(attendu[i]) > 3))
        .count();
    assert_eq!(restes, 0);
}

#[test]
fn un_effacement_pose_sur_la_zone_tamponnee_ne_ramene_pas_l_objet() {
    let route = Route::nouvelle();
    // Une borne claire sur la chaussée à 8 m, là où l'effacement de la ligne droit devant va copier son enrobé
    let avec_borne = route.panorama(|devant, droite, _, _| {
        if (devant - 8.0).abs() < 0.3 && (droite - 0.8).abs() < 0.15 {
            [230; 3]
        } else {
            [ENROBE; 3]
        }
    });
    let Some(mut banc) = Banc::nouveau(Arc::clone(&avec_borne), PETITE) else {
        return;
    };
    let cap = route.pose.cap;
    let coins = [(7.3, 0.5), (7.3, 1.1), (8.7, 1.1), (8.7, 0.5)];
    let borne = Tampon {
        points: coins
            .map(|(devant, droite)| {
                let p = point(cap, devant, droite);
                route.sol.direction_du_point(p).expect("direction")
            })
            .to_vec(),
        ..Tampon::default()
    };
    let lire = lecteur_des_directions(Some(&avec_borne), cap, Contour::Ellipse);
    let tamponne = tamponner(&borne, cap, &lire);
    let pose = SimulationAPoser {
        tampons: Some(Arc::new(tamponne.maillage)),
        // Calculé sur la photo d'origine, il passe sur la borne ôtée
        effacements: Some(gomme_copiee(&route, &avec_borne, Copie::Decalage(0.8))),
        ..couches(None, None, None)
    };
    let pixels = banc.dessiner(Some(pose));
    let vue = parametres(PETITE);
    for devant in [7.8, 8.0, 8.2] {
        let reste = rouge(&pixels, route.a_l_ecran(&vue, devant, 0.0));
        assert!(reste.abs_diff(ENROBE) <= 5, "{devant} : {reste}");
    }
}

#[test]
fn le_tampon_se_dessine_en_opengl_et_dans_l_export() {
    let route = Route::nouvelle();
    let image = photo(scene);
    for peripherique in [peripherique_ou_arret(), peripherique_gl()]
        .into_iter()
        .flatten()
    {
        let mut banc = Banc::sur(peripherique, Arc::clone(&image), PETITE).expect("banc");
        let pose = avec(tamponnage(&route, &image));
        let nue = banc.dessiner(None);
        let (device, queue) = &banc.peripherique;
        let [avant, apres] = banc
            .rendu
            .rendre_pour_export(device, queue, PETITE, &pose)
            .expect("export");
        let [avant, apres] = [avant, apres].map(|t| lire(&banc.peripherique, &t));
        assert!(avant != apres);
        let otee = banc.dessiner(Some(pose));
        assert!(otee != nue);
        assert!(banc.dessiner(None) == nue, "la photo d'origine revient");
    }
}

/// La pièce qui rebouche le panneau et son mât, calculée sur les pixels de la scène.
fn piece(couleur: impl Fn(f64, f64) -> [u8; 3]) -> Arc<Piece> {
    let demande = Demande {
        image: [2048, 1024],
        trous: vec![Trou::Objet(
            CONTOUR
                .map(|(lacet, elevation)| [lacet / 360.0 + 0.5, 0.5 - elevation / 180.0])
                .to_vec(),
        )],
        interdits: Vec::new(),
        vehicule: None,
    };
    let fenetre = demande.fenetre().expect("un trou");
    let mut rvb = Vec::with_capacity(3 * fenetre.largeur * fenetre.hauteur);
    for y in 0..fenetre.hauteur {
        for x in 0..fenetre.largeur {
            let [u, v] = fenetre.place_du_pixel(x, y);
            rvb.extend(couleur((u - 0.5) * 360.0, (0.5 - v) * 180.0));
        }
    }
    Arc::new(reboucher(&demande, fenetre, &rvb, &AtomicBool::new(false)).expect("pièce"))
}

#[test]
fn la_piece_ote_l_objet_en_vulkan_en_opengl_et_dans_l_export() {
    let uni = |lacet: f64, elevation: f64| {
        let avec_panneau = scene(lacet, elevation);
        let objet = avec_panneau != fond(lacet, elevation).map(|c| c.clamp(0.0, 255.0) as u8);
        if objet { avec_panneau } else { [120, 140, 160] }
    };
    let image = photo(uni);
    let calculee = piece(uni);
    let pose = || SimulationAPoser {
        pieces: vec![Arc::clone(&calculee)],
        ..couches(None, None, None)
    };
    for peripherique in [peripherique_ou_arret(), peripherique_gl()]
        .into_iter()
        .flatten()
    {
        let mut banc = Banc::sur(peripherique, Arc::clone(&image), PETITE).expect("banc");
        let nue = banc.dessiner(None);
        assert!(nue.iter().any(|p| p[0] > 180));
        let otee = banc.dessiner(Some(pose()));
        let restes = otee
            .iter()
            .filter(|p| (0..3).any(|i| p[i].abs_diff([120, 140, 160][i]) > 3))
            .count();
        assert_eq!(restes, 0);
        let (device, queue) = &banc.peripherique;
        let [avant, apres] = banc
            .rendu
            .rendre_pour_export(device, queue, PETITE, &pose())
            .expect("export");
        let [avant, apres] = [avant, apres].map(|t| lire(&banc.peripherique, &t));
        assert!(avant != apres);
        assert!(banc.dessiner(None) == nue, "la photo d'origine revient");
    }
}

#[test]
#[ignore = "écrit une image à regarder"]
fn planche_du_tampon() {
    let route = Route::nouvelle();
    let taille = [960, 720];
    let image = photo(scene);
    let Some(mut banc) = Banc::nouveau(Arc::clone(&image), taille) else {
        return;
    };
    let cap = route.pose.cap;
    let lire = lecteur_des_directions(Some(&image), cap, Contour::Ellipse);
    let debut = std::time::Instant::now();
    let tamponne = tamponner(&tampon(cap), cap, &lire);
    println!(
        "recherche et maillage : {:?}, décalage {:?}, {} sommets",
        debut.elapsed(),
        tamponne.decalage,
        tamponne.maillage.sommets.len()
    );
    let montrer = |banc: &mut Banc, pose| {
        let (device, queue) = &banc.peripherique;
        banc.rendu.definir_la_simulation(device, queue, pose);
        let vue = vue(taille);
        banc.rendu
            .preparer_principale(device, queue, Vec::new(), &vue, &SANS_TABLE, taille);
        lire_image(device, queue, taille, |passe| banc.rendu.recopier(passe))
    };
    let avant = montrer(&mut banc, None);
    let apres = montrer(&mut banc, Some(avec(Arc::new(tamponne.maillage))));
    // Le même point de vue sur la photo sans panneau : ce qu'on voudrait voir
    let Some(mut vrai) = Banc::nouveau(
        photo(|l, e| fond(l, e).map(|c| c.clamp(0.0, 255.0) as u8)),
        taille,
    ) else {
        return;
    };
    let voulu = montrer(&mut vrai, None);
    let change: Vec<bool> = avant.iter().zip(&apres).map(|(a, b)| a != b).collect();
    println!(
        "écarts au fond vrai, dans la zone retouchée (max, moyen) : {:?}",
        ecarts(&apres, &voulu, &change)
    );
    let [a, b, c] = [avant, apres, voulu].map(|p| en_couleurs(&p));
    let [l, h] = taille.map(|n| n as usize);
    let mut ensemble = Vec::with_capacity(3 * l * h);
    for y in 0..h {
        for image in [&a, &b, &c] {
            ensemble.extend_from_slice(&image[y * l..(y + 1) * l]);
        }
    }
    let planche = ColorImage::new([3 * l, h], ensemble);
    crate::planche::ecrire(&planche, "tampon");
}
