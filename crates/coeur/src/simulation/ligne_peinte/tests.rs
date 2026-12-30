// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

use super::*;

const L: usize = 120;
const H: usize = 200;

/// Une route verticale grise au grain léger, avec de l'herbe à droite, une ligne discontinue peinte entre les
/// colonnes 56 et 64 et une fissure sombre en travers.
fn route(clarte: u8) -> Vec<u8> {
    (0..L * H)
        .flat_map(|i| {
            let (x, y) = (i % L, i / L);
            let grain = ((i as u32).wrapping_mul(2_654_435_761) >> 28) as u8;
            if (60..63).contains(&y) {
                [50; 3]
            } else if (56..64).contains(&x) && y % 80 < 40 {
                [clarte; 3]
            } else if x > 90 {
                [90 + grain, 140 + grain, 60 + grain]
            } else {
                [110 + grain; 3]
            }
        })
        .collect()
}

/// Bande de 24 pixels centrée sur la ligne.
fn bords() -> [Vec<[f64; 2]>; 2] {
    [48.0, 72.0].map(|x| (0..=20).map(|k| [x, f64::from(k) * 10.0]).collect())
}

fn trou(rvb: &[u8], toute_la_bande: bool) -> Vec<bool> {
    let interdit = vec![false; L * H];
    let vue = Vue {
        largeur: L,
        rvb,
        interdit: &interdit,
    };
    let mut trou = vec![false; L * H];
    trou_de_la_ligne(
        &mut trou,
        &mut vec![false; L * H],
        &mut vec![false; L * H],
        &vue,
        &bords(),
        4,
        toute_la_bande,
    );
    trou
}

#[test]
fn les_tirets_sont_pris_pas_les_vides_ni_la_fissure() {
    let trou = trou(&route(200), false);
    let a = |x: usize, y: usize| trou[y * L + x];
    assert!(a(60, 20) && a(53, 20) && a(66, 20), "tiret et son halo");
    assert!(a(60, 180), "tiret suivant");
    assert!(!a(60, 68) && !a(60, 140), "vides");
    assert!(!a(60, 61) && !a(75, 61), "fissure sombre");
    assert!(!a(45, 20) && !a(95, 20), "enrobé et herbe");
}

#[test]
fn une_peinture_usee_est_prise_et_le_grain_ne_l_est_pas() {
    assert!(trou(&route(150), false)[20 * L + 60]);
    assert!(!trou(&route(120), false).contains(&true));
}

#[test]
fn toute_la_bande_prend_tout() {
    let trou = trou(&route(200), true);
    assert!(trou[68 * L + 60] && trou[68 * L + 49] && !trou[68 * L + 40]);
}

fn peindre(
    rvb: &mut [u8],
    colonnes: std::ops::Range<usize>,
    lignes: std::ops::Range<usize>,
    c: [u8; 3],
) {
    for y in lignes {
        for x in colonnes.clone() {
            rvb[3 * (y * L + x)..][..3].copy_from_slice(&c);
        }
    }
}

#[test]
fn une_reprise_rose_entre_les_tirets_n_est_pas_prise() {
    let mut rvb = route(230);
    // Plus claire que l'enrobé de 40, fissurée
    peindre(&mut rvb, 54..66, 40..60, [170, 145, 135]);
    peindre(&mut rvb, 59..61, 40..60, [60; 3]);
    let trou = trou(&rvb, false);
    assert!(trou[20 * L + 60]);
    assert!(!trou[50 * L + 56] && !trou[50 * L + 60]);
}

#[test]
fn la_moitie_a_l_ombre_est_prise_aussi() {
    let mut rvb = route(220);
    rvb[3 * L * 100..].iter_mut().for_each(|v| *v /= 2);
    let trou = trou(&rvb, false);
    assert!(trou[20 * L + 60] && trou[180 * L + 60]);
}

/// Le trou avec un contour du véhicule à la ligne 130, le capot ne commençant qu'à la ligne 185.
fn trou_sous_le_vehicule(capot: [u8; 3]) -> [Vec<bool>; 2] {
    let mut rvb = route(230);
    peindre(&mut rvb, 56..64, 80..200, [230; 3]);
    peindre(&mut rvb, 0..L, 185..200, capot);
    let interdit: Vec<bool> = (0..L * H).map(|i| i / L >= 130).collect();
    let vue = Vue {
        largeur: L,
        rvb: &rvb,
        interdit: &interdit,
    };
    let mut trou = vec![false; L * H];
    let mut route = vec![false; L * H];
    trou_de_la_ligne(
        &mut trou,
        &mut route,
        &mut vec![false; L * H],
        &vue,
        &bords(),
        4,
        false,
    );
    [trou, route]
}

#[test]
fn la_ligne_est_prise_sous_le_contour_jusqu_au_capot() {
    let [trou, route] = trou_sous_le_vehicule([150, 190, 235]);
    assert!(
        route[150 * L + 70] && !route[190 * L + 60],
        "le capot n'est pas de la route"
    );
    assert!(trou[150 * L + 60] && trou[183 * L + 60]);
    assert!(!trou[(185 * L)..].contains(&true), "le capot");
    assert!(!trou[150 * L + 75], "l'enrobé sous le contour");
}

#[test]
fn rien_sous_le_contour_d_un_vehicule_blanc() {
    let mut rvb = route(230);
    peindre(&mut rvb, 56..64, 80..200, [230; 3]);
    peindre(&mut rvb, 0..L, 130..200, [228; 3]);
    let interdit: Vec<bool> = (0..L * H).map(|i| i / L >= 130).collect();
    let vue = Vue {
        largeur: L,
        rvb: &rvb,
        interdit: &interdit,
    };
    let mut trou = vec![false; L * H];
    trou_de_la_ligne(
        &mut trou,
        &mut vec![false; L * H],
        &mut vec![false; L * H],
        &vue,
        &bords(),
        4,
        false,
    );
    assert!(trou[100 * L + 60]);
    assert!(!trou[(130 * L)..].contains(&true));
}

#[test]
fn une_bande_etroite_est_prise_entiere() {
    // Sans peinture : 6 pixels de large
    let rvb = route(120);
    let interdit: Vec<bool> = (0..L * H).map(|i| i / L >= 130).collect();
    let vue = Vue {
        largeur: L,
        rvb: &rvb,
        interdit: &interdit,
    };
    let bords = [27.0, 33.0].map(|x| (0..=20).map(|k| [x, f64::from(k) * 10.0]).collect());
    let mut trou = vec![false; L * H];
    trou_de_la_ligne(
        &mut trou,
        &mut vec![false; L * H],
        &mut vec![false; L * H],
        &vue,
        &bords,
        5,
        false,
    );
    let a = |x: usize, y: usize| trou[y * L + x];
    assert!(a(27, 68) && a(32, 68) && a(25, 68) && a(34, 68));
    assert!(!a(24, 68) && !a(35, 68), "2 pixels de plus au plus");
    assert!(!a(30, 150), "le véhicule");
}

#[test]
fn une_ombre_en_travers_n_eleve_pas_le_seuil_et_n_est_pas_prise() {
    // Trois fois plus sombre : l'enrobé au soleil à son bord n'est pas de la peinture
    let mut rvb = route(165);
    rvb[3 * L * 44..3 * L * 76].iter_mut().for_each(|v| *v /= 3);
    let trou = trou(&rvb, false);
    assert!(trou[20 * L + 60] && trou[100 * L + 60] && trou[180 * L + 60]);
    for y in 45..75 {
        assert!(!trou[y * L + 68], "ligne {y}");
    }
}

#[test]
fn un_tiret_d_un_pixel_est_pris_au_loin() {
    let mut rvb = route(118);
    peindre(&mut rvb, 58..61, 20..21, [170; 3]);
    let interdit = vec![false; L * H];
    let vue = Vue {
        largeur: L,
        rvb: &rvb,
        interdit: &interdit,
    };
    // Trois mètres (douze stations) tiennent dans trois pixels
    let bords = [48.0, 72.0].map(|x| {
        (0..=60)
            .map(|k| [x, 10.0 + f64::from(k) * 0.25])
            .collect::<Vec<_>>()
    });
    let mut masques = [(); 3].map(|()| vec![false; L * H]);
    let [trou, route, loin] = &mut masques;
    trou_de_la_ligne(trou, route, loin, &vue, &bords, 5, false);
    assert!(trou[20 * L + 59] && loin[20 * L + 59]);
    assert!(!trou[20 * L + 52] && !trou[12 * L + 59], "le reste demeure");
}
