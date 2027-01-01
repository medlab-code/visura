// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

use super::*;
use crate::simulation::effacement::{Effacement, Gomme, Terrain, effacer};
use crate::simulation::essais::{point, pose};
use crate::simulation::reference::Reference;
use crate::simulation::trous::contour_en_places;

const IMAGE: [usize; 2] = [3600, 1800];

fn objet(cap: f64, elevation: f64, cote: f64) -> Trou {
    let coins = [(0.0, 0.0), (cote, 0.0), (cote, -cote), (0.0, -cote)];
    let points = coins.map(|(c, e)| Direction {
        cap: cap + c,
        elevation: elevation + e,
    });
    Trou::Objet(contour_en_places(&points, 0.0))
}

/// Gris au grain léger, avec un carré rouge là où est le trou.
fn pixels(demande: &Demande, rouge: &Trou) -> (Fenetre, Vec<u8>) {
    let fenetre = demande.fenetre().expect("fenêtre");
    let mut dedans = vec![false; fenetre.largeur * fenetre.hauteur];
    let vide = vec![false; dedans.len()];
    let rvb = vec![0; 3 * dedans.len()];
    let vue = Vue {
        largeur: fenetre.largeur,
        rvb: &rvb,
        interdit: &vide,
    };
    marquer(
        [&mut dedans, &mut vide.clone(), &mut vide.clone()],
        &vue,
        fenetre,
        rouge,
    );
    let rvb = dedans
        .iter()
        .enumerate()
        .flat_map(|(i, &t)| {
            let grain = ((i as u32).wrapping_mul(2_654_435_761) >> 28) as u8;
            if t { [220, 20, 20] } else { [100 + grain; 3] }
        })
        .collect();
    (fenetre, rvb)
}

#[test]
fn un_objet_a_cheval_sur_la_couture_est_rebouche() {
    let trou = objet(179.0, -10.0, 2.0);
    let demande = Demande {
        image: IMAGE,
        trous: vec![trou.clone()],
        interdits: Vec::new(),
        vehicule: None,
    };
    let (fenetre, rvb) = pixels(&demande, &trou);
    let piece = reboucher(&demande, fenetre, &rvb, &AtomicBool::new(false)).expect("pièce");
    let niveau = &piece.niveaux[0];
    assert!(piece.fenetre.largeur < 60 && piece.pixels[0] > 300);
    assert!(piece.fenetre.colonne(0) > 3500, "à gauche de la couture");
    for p in niveau.rgba.as_chunks::<4>().0.iter().filter(|p| p[3] > 0) {
        assert!(p[0].abs_diff(p[1]) < 8, "plus de rouge : {p:?}");
    }
    assert!(niveau.rgba.as_chunks::<4>().0.iter().any(|p| p[3] == 64));
    assert!(piece.niveaux.len() > 3);
}

#[test]
fn deux_trous_de_part_et_d_autre_de_la_couture_tiennent_dans_une_fenetre_etroite() {
    let trous = [objet(178.0, -10.0, 1.0), objet(-179.5, -10.0, 1.0)];
    for ordre in [[0, 1], [1, 0]] {
        let demande = Demande {
            image: IMAGE,
            trous: ordre.map(|k| trous[k].clone()).to_vec(),
            interdits: Vec::new(),
            vehicule: None,
        };
        let (fenetre, mut rvb) = pixels(&demande, &trous[0]);
        assert!(fenetre.largeur < 600, "{}", fenetre.largeur);
        let (_, autre) = pixels(&demande, &trous[1]);
        for (p, a) in rvb
            .as_chunks_mut::<3>()
            .0
            .iter_mut()
            .zip(autre.as_chunks::<3>().0)
        {
            if a[0] == 220 {
                *p = *a;
            }
        }
        let rouges = rvb
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|p| p[0] == 220)
            .count();
        let piece = reboucher(&demande, fenetre, &rvb, &AtomicBool::new(false)).expect("pièce");
        let opaques: Vec<_> = piece.niveaux[0]
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[3] == 255)
            .collect();
        assert!(piece.pixels.iter().all(|&n| n > 50), "{:?}", piece.pixels);
        assert_eq!(opaques.len(), rouges);
        assert!(
            opaques.iter().all(|p| p[0].abs_diff(p[1]) < 8),
            "plus de rouge"
        );
    }
}

#[test]
fn le_vehicule_n_est_ni_copie_ni_rebouche() {
    let trou = objet(0.0, -38.0, 4.0);
    let demande = Demande {
        image: IMAGE,
        trous: vec![trou.clone()],
        interdits: Vec::new(),
        vehicule: Some([-40.0; COLONNES]),
    };
    let (fenetre, mut rvb) = pixels(&demande, &trou);
    for (i, p) in rvb.as_chunks_mut::<3>().0.iter_mut().enumerate() {
        let place = fenetre.place_du_pixel(i % fenetre.largeur, i / fenetre.largeur);
        if sous_le_vehicule(&[-40.0; COLONNES], place, 0.0) {
            *p = [150, 190, 235];
        }
    }
    let piece = reboucher(&demande, fenetre, &rvb, &AtomicBool::new(false)).expect("pièce");
    let niveau = &piece.niveaux[0];
    for (i, p) in niveau.rgba.as_chunks::<4>().0.iter().enumerate() {
        let place = piece
            .fenetre
            .place_du_pixel(i % niveau.largeur, i / niveau.largeur);
        if p[3] == 255 {
            assert!(!sous_le_vehicule(&[-40.0; COLONNES], place, 0.0));
            assert!(p[2].abs_diff(p[0]) < 8, "teinté par le véhicule : {p:?}");
        }
    }
}

#[test]
fn les_trous_proches_se_groupent_par_dessus_la_couture_aussi() {
    let trous = [
        objet(10.0, -10.0, 2.0),
        objet(100.0, -10.0, 2.0),
        objet(14.0, -10.0, 2.0),
        objet(178.0, -10.0, 1.0),
        objet(-179.5, -10.0, 1.0),
    ];
    assert_eq!(groupes(&trous, IMAGE), [vec![0, 2], vec![1], vec![3, 4]]);
}

#[test]
fn un_calcul_annule_ne_rend_rien() {
    let trou = objet(0.0, -10.0, 2.0);
    let demande = Demande {
        image: IMAGE,
        trous: vec![trou.clone()],
        interdits: Vec::new(),
        vehicule: None,
    };
    let (fenetre, rvb) = pixels(&demande, &trou);
    let annule = reboucher(&demande, fenetre, &rvb, &AtomicBool::new(true));
    assert_eq!(annule.unwrap_err(), Erreur::Annule);
}

#[test]
fn une_ligne_effacee_de_deux_clics_dont_un_lointain_va_jusqu_a_lui() {
    let sol = SolSimulation::nouveau(pose(0.0, 0.0, 0.0, 2.0), None);
    let reference = Reference::du_bord(
        &[point(3.0, -10.0), point(3.0, 80.0)],
        0.0,
        Default::default(),
        2.0,
    )
    .expect("référence");
    let points: Vec<Direction> = [5.0, 500.0]
        .map(|n| sol.direction_du_point(point(0.0, n)).expect("direction"))
        .into();
    let effacement = Effacement {
        points: points.clone(),
        ..Effacement::default()
    };
    let terrain = Terrain {
        sol: &sol,
        reference: &reference,
        ecart: None,
        distance_fiable: 20.0,
        texel: 0.003,
        lire: &|_| Some([0.4; 3]),
    };
    let compte = effacer(&terrain, &effacement, &mut Gomme::default());
    assert_eq!((compte.lointains.len(), compte.hors_du_sol), (1, 0));
    let trous = trous_de_la_bande(&sol, &compte.bords, &compte.lointains, false);
    let [Trou::Ligne { bords, .. }] = trous.as_slice() else {
        panic!("{trous:?}");
    };
    let (_, attendu) = trous::place(sol.vecteur_photo(point(0.0, 500.0)));
    let [g, d] = [0, 1].map(|c| bords[c][bords[c].len() - 1]);
    assert!(((g[0] + d[0]) / 2.0 - 0.5).abs() < 1e-3, "{g:?} {d:?}");
    assert!(
        ((g[1] + d[1]) / 2.0 - attendu).abs() < 1e-6,
        "{g:?} {attendu}"
    );
    assert!(d[0] > g[0], "la demi-largeur est gardée");
}

#[test]
fn le_lointain_prolonge_les_ombres_en_travers_sans_lire_le_vehicule() {
    let (largeur, hauteur) = (20, 6);
    let clarte = |y: usize| if (2..4).contains(&y) { 60 } else { 180 };
    let mut rvb: Vec<u8> = (0..largeur * hauteur)
        .flat_map(|i| [clarte(i / largeur); 3])
        .collect();
    let (mut loin, mut bloque) = (
        vec![false; largeur * hauteur],
        vec![false; largeur * hauteur],
    );
    for y in 0..hauteur {
        for x in 8..12 {
            loin[y * largeur + x] = true;
            rvb[3 * (y * largeur + x)..][..3].copy_from_slice(&[255; 3]);
        }
    }
    // À droite de la dernière ligne, le véhicule
    for x in 12..largeur {
        let i = (hauteur - 1) * largeur + x;
        bloque[i] = true;
        rvb[3 * i..][..3].copy_from_slice(&[0, 0, 255]);
    }
    raccorder_le_lointain(&mut rvb, largeur, &loin, &bloque);
    for y in 0..hauteur {
        for x in 8..12 {
            assert_eq!(rvb[3 * (y * largeur + x)..][..3], [clarte(y); 3], "{x} {y}");
        }
    }
}
