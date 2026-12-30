// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

use std::time::{Duration, Instant};

use coeur::simulation::trous::contour_en_places;

use super::*;
use crate::photo::rendu_photo::Image;

fn element(rang: usize, cap: f64) -> Element {
    let points: Vec<Direction> = [(0.0, 0.0), (3.0, 0.0), (3.0, -3.0), (0.0, -3.0)]
        .map(|(c, e)| Direction {
            cap: cap + c,
            elevation: -10.0 + e,
        })
        .to_vec();
    Element {
        genre: Genre::Objet,
        rang,
        trous: vec![Trou::Objet(contour_en_places(&points, 0.0))],
        points,
    }
}

fn sources() -> Sources {
    Sources {
        sd: Arc::new(Image {
            largeur: 720,
            hauteur: 360,
            rgba: vec![128; 4 * 720 * 360],
        }),
        grille: None,
        lire: Arc::new(|_| Err("pas de réseau".to_owned())),
    }
}

const SANS_RIEN: Autour = Autour {
    interdits: Vec::new(),
    vehicule: None,
};

fn avancer(retraits: &mut Retraits, elements: &[Element], libre: bool) {
    let contexte = Context::default();
    let sources = sources();
    retraits.avancer(&contexte, "a", elements, &SANS_RIEN, Some(&sources), libre);
}

/// Avance jusqu'à ce que plus rien ne manque.
fn finir(retraits: &mut Retraits, elements: &[Element]) {
    let limite = Instant::now() + Duration::from_secs(20);
    loop {
        avancer(retraits, elements, true);
        if !retraits.en_attente() {
            return;
        }
        assert!(Instant::now() < limite, "calcul sans fin");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn les_trous_proches_font_un_calcul_les_eloignes_deux() {
    let elements = [element(0, 0.0), element(1, 5.0), element(2, 90.0)];
    let voulus = demandes("a", &elements, &SANS_RIEN, [3600, 1800]);
    assert_eq!(voulus.len(), 2);
    assert_eq!(voulus[0].1, [0, 1]);
    assert_eq!(voulus[1].1, [2]);
    assert!(voulus[1].0.demande.interdits.is_empty(), "trop loin");
}

#[test]
fn la_cle_suit_ce_dont_le_calcul_depend() {
    let une = |e: &Element, image| demandes("a", std::slice::from_ref(e), &SANS_RIEN, image);
    let ici = une(&element(0, 0.0), [3600, 1800]);
    assert!(
        ici[0].0 == une(&element(3, 0.0), [3600, 1800])[0].0,
        "pas du rang"
    );
    assert!(ici[0].0 != une(&element(0, 0.1), [3600, 1800])[0].0);
    assert!(ici[0].0 != une(&element(0, 0.0), [720, 360])[0].0);
}

#[test]
fn la_piece_d_avant_reste_pendant_le_recalcul_et_s_en_va_avec_son_element() {
    let mut retraits = Retraits::default();
    let seul = [element(0, 0.0)];
    avancer(&mut retraits, &seul, true);
    assert_eq!(
        retraits.avancement(Genre::Objet, 0),
        Some(&Avancement::Calcul)
    );
    assert!(retraits.pieces().is_empty() && retraits.en_attente());
    finir(&mut retraits, &seul);
    let premiere = retraits.pieces();
    assert_eq!(premiere.len(), 1);
    assert!(matches!(
        retraits.avancement(Genre::Objet, 0),
        Some(Avancement::Pret(n)) if *n > 0
    ));
    // Un second objet proche : le groupe se recalcule, la première pièce reste en attendant
    let deux = [element(0, 0.0), element(1, 5.0)];
    avancer(&mut retraits, &deux, false);
    assert!(retraits.travail.is_none(), "rien pendant un glissement");
    assert!(Arc::ptr_eq(&retraits.pieces()[0], &premiere[0]));
    finir(&mut retraits, &deux);
    assert!(!Arc::ptr_eq(&retraits.pieces()[0], &premiere[0]));
    // Retour en arrière : la pièce gardée ressert sans calcul
    avancer(&mut retraits, &seul, true);
    assert!(retraits.travail.is_none());
    assert!(Arc::ptr_eq(&retraits.pieces()[0], &premiere[0]));
    avancer(&mut retraits, &[], true);
    assert!(retraits.pieces().is_empty() && !retraits.en_attente());
}

#[test]
fn un_calcul_qui_ne_sert_plus_est_annule_et_sa_reponse_ignoree() {
    let mut retraits = Retraits::default();
    avancer(&mut retraits, &[element(0, 0.0)], true);
    let annuler = Arc::clone(&retraits.travail.as_ref().expect("lancé").annuler);
    retraits.quitter();
    assert!(annuler.load(Ordering::Relaxed));
    finir(&mut retraits, &[element(0, 40.0)]);
    assert_eq!(retraits.faits.len(), 1, "l'ancien n'est pas gardé");
}

#[test]
fn un_echec_se_dit_et_ne_se_relance_pas() {
    let mut retraits = Retraits::default();
    // Tout le panorama sous le véhicule : rien à copier
    let autour = Autour {
        interdits: Vec::new(),
        vehicule: Some([89.0; COLONNES]),
    };
    let elements = [element(0, 0.0)];
    let sources = sources();
    let limite = Instant::now() + Duration::from_secs(20);
    loop {
        let contexte = Context::default();
        retraits.avancer(&contexte, "a", &elements, &autour, Some(&sources), true);
        if !retraits.en_attente() || Instant::now() > limite {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    // Sous le véhicule, il n'y a plus de trou non plus : la pièce est vide, sans échec
    assert_eq!(
        retraits.avancement(Genre::Objet, 0),
        Some(&Avancement::Pret(0))
    );
    assert!(retraits.pieces().is_empty());
}
