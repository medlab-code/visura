// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! La découpe du volet : la photo seule à gauche du trait, le projet à sa droite.

use super::*;

#[test]
fn a_gauche_du_volet_la_photo_seule_a_droite_le_projet() {
    let route = Route::nouvelle();
    let Some(mut banc) = Banc::nouveau(route.panorama(|_, _, _, _| [ENROBE; 3]), PETITE) else {
        return;
    };
    // Une ligne de chaque côté du milieu de l'image
    let lignes = route.poser(&[continue_devant(1.0), continue_devant(5.0)]);
    let avec = |volet| SimulationAPoser {
        volet,
        ..couches(None, Some(Arc::clone(&lignes)), None)
    };
    let nue = banc.dessiner(None);
    let entiere = banc.dessiner(Some(avec(None)));
    let coupee = banc.dessiner(Some(avec(Some(0.5))));
    let [largeur, _] = PETITE.map(|n| n as usize);
    let moitie = |image: &[[u8; 4]], droite: bool| -> Vec<[u8; 4]> {
        let lignes = image.chunks_exact(largeur);
        lignes
            .flat_map(|ligne| {
                let (g, d) = ligne.split_at(largeur / 2);
                if droite { d } else { g }.to_vec()
            })
            .collect()
    };
    for droite in [false, true] {
        assert!(moitie(&entiere, droite) != moitie(&nue, droite), "{droite}");
    }
    assert!(moitie(&coupee, false) == moitie(&nue, false));
    assert!(moitie(&coupee, true) == moitie(&entiere, true));
    // Le volet ôté, le projet revient partout
    assert!(banc.dessiner(Some(avec(None))) == entiere);
}
