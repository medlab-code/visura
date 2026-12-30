// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Essais de la façade [`super::retirer`].

use std::sync::atomic::AtomicBool;

use super::{Erreur, Reglages, morceaux, retirer};

/// Image de grain vert, reproductible.
fn herbe(l: usize, h: usize) -> Vec<u8> {
    (0..l * h)
        .flat_map(|i| {
            let n = ((i as u32).wrapping_mul(2_654_435_761) >> 24) as u8;
            [60 + n / 8, 110 + n / 4, 40 + n / 8]
        })
        .collect()
}

fn bloc(l: usize, h: usize, x: std::ops::Range<usize>, y: std::ops::Range<usize>) -> Vec<bool> {
    (0..l * h)
        .map(|i| x.contains(&(i % l)) && y.contains(&(i / l)))
        .collect()
}

fn avec(image: &[u8], masque: &[bool], couleur: [u8; 3]) -> Vec<u8> {
    let mut sortie = image.to_vec();
    for (pixel, m) in sortie.as_chunks_mut::<3>().0.iter_mut().zip(masque) {
        if *m {
            pixel.copy_from_slice(&couleur);
        }
    }
    sortie
}

fn remplir(
    l: usize,
    h: usize,
    image: &[u8],
    trou: &[bool],
    interdit: Option<&[bool]>,
    fils: usize,
) -> Result<Vec<u8>, Erreur> {
    retirer(
        l,
        h,
        image,
        trou,
        interdit,
        &Reglages {
            fils,
            ..Reglages::default()
        },
        &AtomicBool::new(false),
    )
}

/// Le trou est vert, le reste est intact.
fn verifier(image: &[u8], rempli: &[u8], trou: &[bool]) {
    for ((avant, apres), dedans) in image
        .as_chunks::<3>()
        .0
        .iter()
        .zip(rempli.as_chunks::<3>().0)
        .zip(trou)
    {
        if *dedans {
            assert!(
                apres[1] > apres[0] && apres[1] > apres[2],
                "pixel du trou non rempli d'herbe : {apres:?}"
            );
        } else {
            assert_eq!(avant, apres, "un pixel hors du trou a changé");
        }
    }
}

#[test]
fn deux_trous_remplis_et_reste_intact() {
    let (l, h) = (320, 160);
    let mut trou = bloc(l, h, 40..70, 40..90);
    trou.iter_mut()
        .zip(bloc(l, h, 220..260, 70..100))
        .for_each(|(a, b)| *a |= b);
    let image = avec(&herbe(l, h), &trou, [255, 0, 0]);
    assert_eq!(morceaux(l, h, &trou).len(), 2);
    verifier(
        &image,
        &remplir(l, h, &image, &trou, None, 0).unwrap(),
        &trou,
    );
}

#[test]
fn les_morceaux_proches_sont_reunis() {
    let (l, h) = (100, 40);
    let deux = |ecart: usize| {
        let mut trou = bloc(l, h, 10..20, 10..20);
        trou.iter_mut()
            .zip(bloc(l, h, 20 + ecart..30 + ecart, 10..20))
            .for_each(|(a, b)| *a |= b);
        morceaux(l, h, &trou).len()
    };
    assert_eq!(deux(14), 1);
    assert_eq!(deux(15), 2);
}

#[test]
fn meme_resultat_a_chaque_appel_et_quel_que_soit_le_nombre_de_fils() {
    // Assez grand pour que la recherche soit partagée entre fils (au moins 128 × 128 pixels dans la fenêtre).
    let (l, h) = (300, 260);
    let trou = bloc(l, h, 100..190, 80..170);
    let image = avec(&herbe(l, h), &trou, [255, 0, 0]);
    let un = remplir(l, h, &image, &trou, None, 1).unwrap();
    for fils in [1, 2, 3, 16] {
        assert!(
            remplir(l, h, &image, &trou, None, fils).unwrap() == un,
            "{fils} fils"
        );
    }
}

/// Une couleur interdite collée au trou ne doit pas y entrer, et reste en place.
#[test]
fn les_pixels_interdits_ne_sont_pas_copies() {
    let (l, h) = (200, 160);
    let trou = bloc(l, h, 70..110, 60..100);
    let interdit = bloc(l, h, 110..150, 40..120);
    let image = avec(
        &avec(&herbe(l, h), &interdit, [20, 30, 250]),
        &trou,
        [255, 0, 0],
    );
    let rempli = remplir(l, h, &image, &trou, Some(&interdit), 0).unwrap();
    verifier(&image, &rempli, &trou);
    for (pixel, dedans) in rempli.as_chunks::<3>().0.iter().zip(&trou) {
        assert!(
            !*dedans || pixel[2] < 100,
            "du bleu interdit dans le trou : {pixel:?}"
        );
    }
}

#[test]
fn trou_entoure_d_interdit_cherche_plus_loin() {
    let (l, h) = (400, 120);
    let trou = bloc(l, h, 20..40, 50..70);
    let interdit: Vec<bool> = bloc(l, h, 0..200, 0..h)
        .iter()
        .zip(&trou)
        .map(|(i, t)| *i && !t)
        .collect();
    let image = avec(
        &avec(&herbe(l, h), &interdit, [20, 30, 250]),
        &trou,
        [255, 0, 0],
    );
    verifier(
        &image,
        &remplir(l, h, &image, &trou, Some(&interdit), 0).unwrap(),
        &trou,
    );
}

#[test]
fn annulation() {
    let (l, h) = (64, 64);
    let trou = bloc(l, h, 20..40, 20..40);
    let arret = AtomicBool::new(true);
    assert_eq!(
        retirer(
            l,
            h,
            &herbe(l, h),
            &trou,
            None,
            &Reglages::default(),
            &arret
        ),
        Err(Erreur::Annule)
    );
}

#[test]
fn tailles_incoherentes() {
    let image = herbe(4, 4);
    for (l, h, trou, interdit) in [
        (5, 4, 16, None),
        (4, 4, 15, None),
        (4, 4, 16, Some(3)),
        (usize::MAX, 3, 16, None),
    ] {
        let interdit: Option<Vec<bool>> = interdit.map(|n| vec![false; n]);
        let erreur = remplir(l, h, &image, &vec![true; trou], interdit.as_deref(), 0).unwrap_err();
        assert!(matches!(erreur, Erreur::Tailles { .. }), "{erreur}");
        assert!(erreur.to_string().contains("tailles incohérentes"));
    }
}

#[test]
fn trou_vide_ou_total() {
    let image = herbe(16, 16);
    assert_eq!(
        remplir(16, 16, &image, &[false; 256], None, 0).unwrap(),
        image
    );
    assert_eq!(remplir(0, 0, &[], &[], None, 0).unwrap(), Vec::<u8>::new());
    assert_eq!(
        remplir(usize::MAX, 0, &[], &[], None, 0).unwrap(),
        Vec::<u8>::new()
    );
    assert_eq!(
        remplir(16, 16, &image, &[true; 256], None, 0),
        Err(Erreur::RienACopier)
    );
    let moitie = bloc(16, 16, 0..8, 0..16);
    let autre: Vec<bool> = moitie.iter().map(|m| !m).collect();
    assert_eq!(
        remplir(16, 16, &image, &moitie, Some(&autre), 0),
        Err(Erreur::RienACopier)
    );
}

#[test]
fn bords_et_images_minuscules() {
    for (l, h) in [(1, 2), (2, 1), (5, 5), (1, 300), (300, 1), (7, 7), (40, 30)] {
        // Tout sauf le dernier pixel, puis le premier seul, puis le pourtour.
        let presque: Vec<bool> = (0..l * h).map(|i| i + 1 != l * h).collect();
        let coin: Vec<bool> = (0..l * h).map(|i| i == 0).collect();
        let tour: Vec<bool> = (0..l * h)
            .map(|i| i % l == 0 || i % l == l - 1 || i / l == 0 || i / l == h - 1)
            .collect();
        for trou in [presque, coin, tour] {
            if trou.iter().all(|t| *t) {
                continue;
            }
            let image = herbe(l, h);
            let rempli = remplir(l, h, &avec(&image, &trou, [255, 0, 0]), &trou, None, 0).unwrap();
            for ((pixel, avant), dedans) in rempli
                .as_chunks::<3>()
                .0
                .iter()
                .zip(image.as_chunks::<3>().0)
                .zip(&trou)
            {
                assert!(*dedans || pixel == avant, "{l}×{h} : hors du trou modifié");
                assert!(
                    !*dedans || pixel[1] > pixel[0],
                    "{l}×{h} : trou non rempli : {pixel:?}"
                );
            }
        }
    }
}

#[test]
fn ce_qui_est_interdit_ne_teinte_pas_le_raccord() {
    // Un trou contre un capot bleu clair, sur de l'enrobé gris : le remplissage reste gris
    let (l, h) = (160, 120);
    let trou = bloc(l, h, 60..100, 40..70);
    let capot = bloc(l, h, 40..120, 70..120);
    let gris: Vec<u8> = (0..l * h)
        .flat_map(|i| [110 + ((i as u32).wrapping_mul(2_654_435_761) >> 27) as u8; 3])
        .collect();
    let image = avec(&avec(&gris, &capot, [150, 190, 235]), &trou, [255, 0, 0]);
    let rempli = remplir(l, h, &image, &trou, Some(&capot), 1).unwrap();
    for (p, _) in rempli
        .as_chunks::<3>()
        .0
        .iter()
        .zip(&trou)
        .filter(|(_, t)| **t)
    {
        assert!(
            p[0].abs_diff(p[2]) < 8 && (95..165).contains(&p[0]),
            "{p:?}"
        );
    }
}
