// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Essais sur des photos de synthèse : un fond connu et des taches, lus par direction.

use super::*;

const GRIS: [f32; 3] = [0.5; 3];
const TACHE: [f32; 3] = [0.9, 0.1, 0.1];

/// Écart de cap ramené entre −180° et 180°.
fn autour(cap: f64, centre: f64) -> f64 {
    (cap - centre + 180.0).rem_euclid(360.0) - 180.0
}

fn dans(d: Direction, (cap, elevation): (f64, f64), rayon: f64) -> bool {
    autour(d.cap, cap).hypot(d.elevation - elevation) < rayon
}

/// Carré de 3° de côté autour de (`cap`, 0).
fn carre(cap: f64) -> Tampon {
    let coins = [(-1.5, -1.5), (1.5, -1.5), (1.5, 1.5), (-1.5, 1.5)];
    Tampon {
        points: coins
            .map(|(c, elevation)| Direction {
                cap: (cap + c).rem_euclid(360.0),
                elevation,
            })
            .to_vec(),
        ..Tampon::default()
    }
}

/// Fond uni et une tache en (`cap`, 0).
fn tachee(cap: f64) -> impl Fn(Direction) -> Option<[f32; 3]> {
    move |d| {
        Some(if dans(d, (cap, 0.0), 1.0) {
            TACHE
        } else {
            GRIS
        })
    }
}

/// Plus grand écart entre ce que montre le maillage, dans sa part opaque, et `attendu`.
fn ecart_au_fond(
    tamponne: &Tamponne,
    lire: &Lecture<'_>,
    attendu: impl Fn(Direction) -> [f32; 3],
) -> f32 {
    let opaques = tamponne
        .maillage
        .sommets
        .iter()
        .filter(|s| s.opacite == 1.0);
    let ecarts = opaques.map(|s| {
        let vers = |v: [f32; 3]| direction_de(v.map(f64::from), 0.0);
        let copie = lire(vers(s.source)).expect("source lisible");
        let voulu = attendu(vers(s.direction));
        (0..3)
            .map(|i| (copie[i] + s.correction[i] - voulu[i]).abs())
            .fold(0.0, f32::max)
    });
    ecarts.fold(0.0, f32::max)
}

#[test]
fn une_tache_sur_un_fond_uni_disparait() {
    let lire = tachee(20.0);
    let tamponne = tamponner(&carre(20.0), 0.0, &lire);
    let [cap, elevation] = tamponne.decalage.expect("source");
    assert!(cap.abs() >= 3.0 && elevation.abs() <= 1.0, "{cap}");
    assert!(!tamponne.maillage.indices.is_empty() && !tamponne.sans_source);
    assert!(ecart_au_fond(&tamponne, &lire, |_| GRIS) < 1e-6);
}

#[test]
fn la_correction_rend_un_degrade() {
    let fond = |d: Direction| {
        let v = (0.5 + 0.012 * autour(d.cap, 0.0) + 0.01 * d.elevation) as f32;
        [v, v * 0.9, 0.7]
    };
    let lire = move |d: Direction| {
        Some(if dans(d, (0.0, 0.0), 1.0) {
            TACHE
        } else {
            fond(d)
        })
    };
    // La source est plus claire de 0,096 : sans correction, le carré se verrait
    let tampon = Tampon {
        source: SourceDuTampon::Decalage {
            cap: 8.0,
            elevation: 0.0,
        },
        ..carre(0.0)
    };
    let tamponne = tamponner(&tampon, 0.0, &lire);
    let ecart = ecart_au_fond(&tamponne, &lire, fond);
    assert!(ecart < 0.01, "{ecart}");
}

#[test]
fn la_source_automatique_evite_un_second_objet() {
    // Des objets à droite et à gauche, au plus près
    let lire = |d: Direction| {
        let objet =
            dans(d, (0.0, 0.0), 1.0) || dans(d, (4.0, 0.0), 1.2) || dans(d, (-4.0, 0.0), 1.2);
        Some(if objet { TACHE } else { GRIS })
    };
    let tamponne = tamponner(&carre(0.0), 0.0, &lire);
    assert!(tamponne.decalage.is_some());
    assert!(ecart_au_fond(&tamponne, &lire, |_| GRIS) < 1e-6);
}

#[test]
fn un_contour_a_cheval_sur_l_arriere_de_la_photo_se_tamponne() {
    let lire = tachee(180.0);
    let tamponne = tamponner(&carre(180.0), 0.0, &lire);
    let [cap, _] = tamponne.decalage.expect("source");
    assert!(cap.abs() < 15.0, "{cap}");
    assert!(ecart_au_fond(&tamponne, &lire, |_| GRIS) < 1e-6);
}

#[test]
fn un_contour_incomplet_ou_plat_ne_donne_rien() {
    let lire = tachee(0.0);
    let avec = |points: Vec<Direction>| {
        let tampon = Tampon {
            points,
            ..Tampon::default()
        };
        tamponner(&tampon, 0.0, &lire)
    };
    let coins = carre(0.0).points;
    let alignes = [0.0, 1.0, 2.0].map(|cap| Direction {
        cap,
        elevation: 0.0,
    });
    for points in [
        Vec::new(),
        coins[..2].to_vec(),
        vec![coins[0]; 4],
        alignes.to_vec(),
    ] {
        assert_eq!(avec(points), Tamponne::default());
    }
}

#[test]
fn une_source_sous_le_vehicule_est_ecartee() {
    // Tout ce qui est à droite du carré est caché
    let lire = |d: Direction| (autour(d.cap, 0.0) < 2.5).then_some(GRIS);
    let tamponne = tamponner(&carre(0.0), 0.0, &lire);
    assert!(tamponne.decalage.expect("source")[0] < 0.0);
    // Rien que les abords immédiats : aucune source
    let lire = |d: Direction| (autour(d.cap, 0.0).abs() < 2.5).then_some(GRIS);
    let sans = tamponner(&carre(0.0), 0.0, &lire);
    assert!(sans.sans_source && sans.maillage.indices.is_empty() && sans.decalage.is_none());
    let impose = Tampon {
        source: SourceDuTampon::Decalage {
            cap: 6.0,
            elevation: 0.0,
        },
        ..carre(0.0)
    };
    assert!(tamponner(&impose, 0.0, &lire).source_genee);
}

#[test]
fn les_maillages_s_ajoutent_et_un_tampon_se_relit() {
    let un = tamponner(&carre(0.0), 0.0, &tachee(0.0)).maillage;
    let mut deux = un.clone();
    deux.ajouter(&un);
    assert_eq!(deux.indices.len(), 2 * un.indices.len());
    assert!(
        deux.indices
            .iter()
            .all(|&i| (i as usize) < deux.sommets.len())
    );
    let tampon = Tampon {
        source: SourceDuTampon::Decalage {
            cap: -3.0,
            elevation: 0.5,
        },
        ..carre(0.0)
    };
    let texte = serde_json::to_string(&tampon).expect("écriture");
    assert_eq!(serde_json::from_str::<Tampon>(&texte).ok(), Some(tampon));
}

#[test]
fn deux_objets_accoles_s_otent_chacun_sans_copier_l_autre() {
    // Un panneau et son mât, d'un contour chacun, et un troisième objet à la place que le panneau copierait d'abord
    let rectangle = |cap: f64, [demi, bas, haut]: [f64; 3]| Tampon {
        points: [(-demi, bas), (demi, bas), (demi, haut), (-demi, haut)]
            .map(|(c, elevation)| Direction {
                cap: (cap + c).rem_euclid(360.0),
                elevation,
            })
            .to_vec(),
        ..Tampon::default()
    };
    let tampons = [
        rectangle(0.0, [1.5, 0.0, 3.0]),
        rectangle(0.0, [0.4, -6.0, 0.0]),
        rectangle(3.4, [1.5, 0.0, 3.0]),
    ];
    let lire = |d: Direction| {
        let dans = |cap: f64, [demi, bas, haut]: [f64; 3]| {
            autour(d.cap, cap).abs() < demi && (bas..haut).contains(&d.elevation)
        };
        let objet =
            dans(0.0, [1.2, 0.0, 2.7]) || dans(0.0, [0.2, -5.8, 0.1]) || dans(3.4, [1.2, 0.2, 2.7]);
        Some(if objet { TACHE } else { GRIS })
    };
    for (rang, tampon) in tampons.iter().enumerate() {
        let autres = tampons.iter().enumerate().filter(|&(r, _)| r != rang);
        let autres = Contours::nouveaux(autres.map(|(_, t)| t), 0.0);
        let hors_des_autres = |d| lire(d).filter(|_| !autres.contiennent(d));
        let tamponne = tamponner(tampon, 0.0, &hors_des_autres);
        assert!(tamponne.decalage.is_some());
        assert!(
            ecart_au_fond(&tamponne, &lire, |_| GRIS) < 1e-6,
            "tampon {rang}"
        );
    }
}
