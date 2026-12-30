// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Refus, saisies quelconques et règles de texte. L'équivalence avec le générateur est vérifiée par
//! `tests/direction.rs`.

use super::texte::{decouper_exposants, decouper_sur_sous, normaliser, retirer_traits_union};
use super::*;

fn agglomeration(nom: &str, commune: Option<&str>, route: Option<&str>, h: f64) -> PanneauCompose {
    PanneauCompose::Agglomeration {
        sortie: false,
        nom: nom.into(),
        commune: commune.map(Into::into),
        route: route.map(Into::into),
        hauteur: h,
    }
}

fn destinations(texte: &str) -> Vec<Destination> {
    vec![Destination {
        texte: texte.into(),
        italique: texte.len().is_multiple_of(2),
    }]
}

fn carrefour(giratoire: bool, angles: &[f64], fonds: &[Fond], texte: &str) -> PanneauCompose {
    PanneauCompose::Carrefour {
        giratoire,
        branches: angles
            .iter()
            .map(|&angle| Branche {
                angle,
                blocs: fonds
                    .iter()
                    .map(|&fond| Bloc {
                        fond,
                        mentions: destinations(texte),
                    })
                    .collect(),
            })
            .collect(),
        distance: "150 m".into(),
        hauteur: 100.0,
    }
}

/// Les six types de panneaux portant `texte` dans chacun de leurs champs.
fn saisies(texte: &str) -> [PanneauCompose; 6] {
    let champ = || Some(texte.to_string());
    [
        agglomeration(texte, Some(&format!("de {texte}")), Some(texte), 100.0),
        PanneauCompose::LieuDit {
            texte: texte.into(),
            hauteur: 100.0,
        },
        PanneauCompose::Fleches {
            sens: Sens::Gauche,
            lames: vec![Lame {
                fond: Fond::Bleu,
                mentions: vec![Mention {
                    texte: texte.into(),
                    italique: texte.len().is_multiple_of(2),
                    distance: champ().filter(|t| t.len().is_multiple_of(3)),
                }],
            }],
            route: champ().filter(|t| t.len().is_multiple_of(5)),
            hauteur: 100.0,
        },
        PanneauCompose::Hameaux {
            panneaux: vec![Hameau {
                sens: Sens::Droite,
                mentions: vec![MentionHameau {
                    texte: texte.into(),
                    distance: None,
                }],
            }],
            hauteur: 62.5,
        },
        carrefour(texte.len().is_multiple_of(2), &[0.0], &[Fond::Vert], texte),
        PanneauCompose::Presignalisation {
            registres: vec![Registre {
                fond: Fond::Blanc,
                fleche: Fleche::Gauche,
                mentions: destinations(texte),
            }],
            route: champ().filter(|t| t.len().is_multiple_of(5)),
            hauteur: 100.0,
        },
    ]
}

#[test]
fn les_panneaux_par_defaut_se_composent() {
    let panneaux = [
        (PanneauCompose::default(), "EB10", "BOURG"),
        (PanneauCompose::lieu_dit(), "E31", "le Moulin"),
        (PanneauCompose::fleches(), "D21b", "BOURG"),
        (PanneauCompose::hameaux(), "D29b", "les Vignes"),
        (PanneauCompose::carrefour(), "D42a", "OUEST"),
        (PanneauCompose::giratoire(), "D42b", "OUEST"),
        (PanneauCompose::presignalisation(), "D43", "BOURG"),
    ];
    for (panneau, code, nom) in panneaux {
        let compose = panneau.composer().unwrap();
        assert!(compose.taille.iter().all(|&c| c > 0.1), "{code}");
        assert!(compose.svg.contains("<path "), "{code}");
        assert_eq!(panneau.code(), code);
        assert_eq!(panneau.nom_court(), nom);
        let relu = serde_json::to_string(&panneau).unwrap();
        assert_eq!(
            serde_json::from_str::<PanneauCompose>(&relu).unwrap(),
            panneau
        );
    }
}

#[test]
fn les_hauteurs_hors_serie_sont_refusees() {
    for hauteur in [f64::NAN, f64::INFINITY, -100.0, 0.0, 99.0, 1e300] {
        for mut panneau in saisies("BOURG") {
            match &mut panneau {
                PanneauCompose::Agglomeration { hauteur: h, .. }
                | PanneauCompose::LieuDit { hauteur: h, .. }
                | PanneauCompose::Fleches { hauteur: h, .. }
                | PanneauCompose::Hameaux { hauteur: h, .. }
                | PanneauCompose::Carrefour { hauteur: h, .. }
                | PanneauCompose::Presignalisation { hauteur: h, .. } => *h = hauteur,
            }
            assert!(panneau.composer().unwrap_err().contains("série"));
        }
    }
    for panneau in saisies("BOURG") {
        for &h in panneau.hauteurs_admises() {
            let mut p = panneau.clone();
            if let PanneauCompose::Agglomeration { hauteur, route, .. } = &mut p {
                (*hauteur, *route) = (h, None);
                assert!(p.composer().is_ok(), "{h}");
            }
        }
    }
}

#[test]
fn les_textes_impossibles_sont_refuses() {
    let tres_long = "A".repeat(100_000);
    for texte in [
        "",
        "   ",
        "\n\t",
        "😀",
        "BOURG {SU2}",
        "[A 6]",
        "^",
        &tres_long,
    ] {
        for panneau in saisies(texte) {
            let refus = panneau.composer();
            assert!(refus.is_err(), "{:?} {}", panneau.code(), texte.len());
            assert!(!panneau.nom_court().is_empty());
        }
    }
}

#[test]
fn les_ensembles_sont_bornes() {
    let vide = PanneauCompose::Fleches {
        sens: Sens::Droite,
        lames: Vec::new(),
        route: None,
        hauteur: 100.0,
    };
    assert!(vide.composer().is_err());
    assert_eq!(vide.nom_court(), "D21b");
    let lame = Lame {
        fond: Fond::Vert,
        mentions: vec![Mention {
            texte: "BOURG".into(),
            ..Mention::default()
        }],
    };
    for (lames, mentions) in [(LAMES_MAX + 1, 1), (1, MENTIONS_MAX + 1), (1, 0)] {
        let mut lame = lame.clone();
        lame.mentions = vec![lame.mentions[0].clone(); mentions];
        let panneau = PanneauCompose::Fleches {
            sens: Sens::Droite,
            lames: vec![lame; lames],
            route: None,
            hauteur: 100.0,
        };
        assert!(panneau.composer().is_err(), "{lames} {mentions}");
    }
    let lignes = PanneauCompose::LieuDit {
        texte: "a\n".repeat(LIGNES_MAX + 1),
        hauteur: 100.0,
    };
    assert!(lignes.composer().is_err());
}

#[test]
fn les_distances_sont_toutes_la_ou_aucune() {
    let mention = |distance: Option<&str>| MentionHameau {
        texte: "le Meix".into(),
        distance: distance.map(Into::into),
    };
    let panneau = PanneauCompose::Hameaux {
        panneaux: vec![Hameau {
            sens: Sens::Droite,
            mentions: vec![mention(Some("2")), mention(None)],
        }],
        hauteur: 62.5,
    };
    assert_eq!(panneau.code(), "D29");
    assert!(panneau.composer().unwrap_err().contains("aucune"));
}

#[test]
fn les_branches_sont_bornees_et_separees() {
    let refus = |angles: &[f64], fonds: &[Fond]| {
        carrefour(false, angles, fonds, "BOURG")
            .composer()
            .unwrap_err()
    };
    let blanc = [Fond::Blanc];
    assert!(refus(&[], &blanc).contains("Au moins"));
    assert!(refus(&[-90.0, -45.0, 0.0, 45.0, 90.0, 135.0], &blanc).contains("au plus"));
    assert!(refus(&[0.0; 100_000], &blanc).contains("au plus"));
    for angle in [f64::NAN, f64::INFINITY, 136.0, -135.5] {
        assert!(refus(&[angle], &blanc).contains("angle"), "{angle}");
    }
    assert!(refus(&[0.0, 19.0], &blanc).contains("moins de 20"));
    assert!(refus(&[90.0, 90.0], &blanc).contains("moins de 20"));
    // Assez écartées, mais pas pour leurs noms
    assert!(refus(&[-20.0, 0.0, 20.0], &blanc).contains("chevauchent"));
    let giratoire = |angle| carrefour(true, &[0.0, angle], &blanc, "BOURG").composer();
    assert!(giratoire(-135.0).unwrap_err().contains("entrée"));
    assert!(giratoire(-110.0).is_ok() && giratoire(135.0).is_ok());
    assert!(refus(&[0.0], &[]).contains("couleurs"));
    assert!(refus(&[0.0], &[Fond::Blanc; 4]).contains("couleurs"));
    assert!(refus(&[0.0], &[Fond::Vert, Fond::Vert]).contains("Deux blocs vert"));
}

#[test]
fn les_destinations_et_les_registres_sont_bornes() {
    let registre = |mentions: usize| Registre {
        fond: Fond::Blanc,
        fleche: Fleche::ToutDroit,
        mentions: vec![destinations("BOURG")[0].clone(); mentions],
    };
    for (registres, mentions) in [
        (0, 1),
        (REGISTRES_MAX + 1, 1),
        (1, 0),
        (1, DESTINATIONS_MAX + 1),
        (100_000, 1),
        (1, 100_000),
    ] {
        let panneau = PanneauCompose::Presignalisation {
            registres: vec![registre(mentions); registres],
            route: None,
            hauteur: 100.0,
        };
        assert!(panneau.composer().is_err(), "{registres} {mentions}");
        assert!(!panneau.nom_court().is_empty());
    }
    let mut panneau = PanneauCompose::carrefour();
    if let PanneauCompose::Carrefour { branches, .. } = &mut panneau {
        branches[0].blocs[0].mentions =
            vec![destinations("BOURG")[0].clone(); DESTINATIONS_MAX + 1];
    }
    assert!(panneau.composer().is_err());
}

/// Tous les couples et triplets d'angles admis, tronc courbe compris : des dimensions finies ou un refus
/// pour des mentions qui se chevauchent, sans panique.
#[test]
fn tous_les_angles_donnent_un_schema() {
    let angles: Vec<f64> = (-27..=27).map(|i| f64::from(i) * 5.0).collect();
    for &a in &angles {
        for &b in angles.iter().filter(|&&b| b >= a + ECART_DES_BRANCHES) {
            for c in [a - 25.0, b + 25.0] {
                let branches: Vec<f64> = [a, b, c]
                    .into_iter()
                    .filter(|x| x.abs() <= ANGLE_MAX)
                    .collect();
                let compose = carrefour(false, &branches, &[Fond::Blanc], "BOURG").composer();
                match compose {
                    Ok(Compose { taille: [l, h], .. }) => {
                        assert!(l < 100.0 && h < 100.0, "{branches:?}");
                    }
                    Err(refus) => assert!(refus.contains("chevauchent"), "{branches:?} {refus}"),
                }
            }
        }
    }
}

/// Aucune saisie ne fait paniquer : tirages à graine fixe parmi les caractères que les règles de texte traitent.
#[test]
fn aucune_saisie_ne_fait_paniquer() {
    const ALPHABET: &str = "  --__^^//SsTtEeDdLlAaÉé’'12,.:km~|{[\n\u{a0}😀ß(";
    let lettres: Vec<char> = ALPHABET.chars().collect();
    let mut graine = 1_u64;
    let mut tirer = |n: usize| {
        graine = graine
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        (graine >> 33) as usize % n
    };
    for _ in 0..1500 {
        let longueur = tirer(14);
        let texte: String = (0..longueur)
            .map(|_| lettres[tirer(lettres.len())])
            .collect();
        for panneau in saisies(&texte) {
            let _ = panneau.composer();
            let _ = panneau.nom_court();
        }
    }
}

#[test]
fn les_regles_de_texte() {
    assert_eq!(retirer_traits_union("ARNAY-LE-DUC"), "ARNAY LE DUC");
    assert_eq!(
        retirer_traits_union("NUITS-SAINT-GEORGES"),
        "NUITS-SAINT-GEORGES"
    );
    assert_eq!(
        retirer_traits_union("S^TE-MARIE-SUR-OUCHE"),
        "S^TE MARIE SUR OUCHE"
    );
    assert_eq!(normaliser("Beaune 3 km", false), "BEAUNE 3 km");
    assert_eq!(normaliser("km d'Or", false), "KM D’OR");
    assert_eq!(decouper_exposants("S^T ÉLOI"), ["S", "T", " ÉLOI"]);
    assert_eq!(
        decouper_sur_sous("CHALON S/ SAÔNE"),
        ["CHALON ", "S/", " SAÔNE"]
    );
}

/// Les zones de la saisie, chacune dans le dessin.
fn zones(saisie: &PanneauCompose) -> Vec<Zone> {
    let zones = saisie.composer().expect("composé").zones;
    for zone in &zones {
        let [x, y, w, h] = zone.rect;
        assert!(x >= 0.0 && y >= 0.0 && w > 0.0 && h > 0.0, "{zone:?}");
        assert!(x + w <= 1.0 + 1e-9 && y + h <= 1.0 + 1e-9, "{zone:?}");
    }
    zones
}

/// Le milieu du premier rectangle de la partie, celui de son texte.
fn milieu(zones: &[Zone], partie: usize) -> [f64; 2] {
    let zone = zones.iter().find(|z| z.partie == partie).expect("zone");
    let [x, y, w, h] = zone.rect;
    [x + w / 2.0, y + h / 2.0]
}

#[test]
fn un_panneau_sans_parties_est_une_seule_zone() {
    for saisie in [PanneauCompose::agglomeration(), PanneauCompose::lieu_dit()] {
        let zones = zones(&saisie);
        assert_eq!(zones.len(), 1);
        assert_eq!((zones[0].partie, zones[0].rect), (0, [0.0, 0.0, 1.0, 1.0]));
    }
}

#[test]
fn chaque_branche_a_ses_zones_de_son_cote() {
    for saisie in [PanneauCompose::carrefour(), PanneauCompose::giratoire()] {
        let zones = zones(&saisie);
        // Gauche, tout droit, droite
        let [gauche, droit, droite] = [0, 1, 2].map(|i| milieu(&zones, i));
        assert!(gauche[0] < droit[0] && droit[0] < droite[0], "{zones:?}");
        assert!(droit[1] < gauche[1] && droit[1] < droite[1], "{zones:?}");
        // Le texte et la flèche ramènent à leur branche
        for zone in &zones {
            let [x, y, w, h] = zone.rect;
            let ici = partie_au_point(&zones, [x + w / 2.0, y + h / 2.0]);
            assert_eq!(ici, Some(zone.partie), "{zones:?}");
        }
        assert_eq!(zones.len(), 6);
    }
}

#[test]
fn les_registres_et_les_hameaux_s_empilent() {
    let mut hameaux = PanneauCompose::hameaux();
    if let PanneauCompose::Hameaux { panneaux, .. } = &mut hameaux {
        panneaux.push(panneaux[0].clone());
    }
    for saisie in [PanneauCompose::presignalisation(), hameaux] {
        let zones = zones(&saisie);
        assert_eq!(zones.len(), 2);
        assert!(milieu(&zones, 0)[1] < milieu(&zones, 1)[1], "{zones:?}");
    }
}

#[test]
fn les_lames_gardent_leur_rang_meme_rangees_par_couleur() {
    let mut saisie = PanneauCompose::fleches();
    if let PanneauCompose::Fleches { lames, .. } = &mut saisie {
        // La seconde lame, verte, passe au-dessus de la première, blanche
        lames.push(Lame {
            fond: Fond::Vert,
            ..lames[0].clone()
        });
    }
    let zones = zones(&saisie);
    assert_eq!(zones.len(), 2);
    assert!(milieu(&zones, 1)[1] < milieu(&zones, 0)[1], "{zones:?}");
    assert_eq!(partie_au_point(&zones, milieu(&zones, 0)), Some(0));
    assert_eq!(partie_au_point(&zones, [2.0, 2.0]), None);
}

#[test]
fn le_cartouche_dit_la_hauteur_qu_il_prend_en_haut() {
    for (route, avec) in [(None, false), (Some("D 974"), true)] {
        let panneau = agglomeration("BOURG", None, route, 100.0);
        let compose = panneau.composer().expect("dessin");
        assert_eq!(compose.cartouche > 0.0, avec, "{route:?}");
        assert!(compose.cartouche < compose.taille[1] / 2.0);
        assert_eq!(compose.svg.contains("#9c907b"), avec, "{route:?}");
        assert_eq!(compose.svg.contains("#cfc4ad"), avec, "{route:?}");
    }
}

#[test]
fn le_cartouche_d21_est_centre_sur_le_mat() {
    let x_support = |sens| {
        let mut saisie = PanneauCompose::fleches();
        let PanneauCompose::Fleches { route, sens: s, .. } = &mut saisie else {
            unreachable!()
        };
        *route = Some("D 970".to_owned());
        *s = sens;
        let compose = saisie.composer().expect("dessin");
        let svg = &compose.svg;
        // Premier tracé du support (#9c907b) : "M <x0>,<y0> H <x1> ..."
        let debut = svg.find("fill=\"#9c907b\"").expect("support");
        let d = svg[debut..].find(" d=\"M ").expect("chemin") + debut + 6;
        let x0: f64 = svg[d..]
            .split(|c: char| c.is_whitespace() || c == ',')
            .next()
            .expect("x0")
            .parse()
            .expect("nombre");
        let h = svg[d..].find(" H ").expect("H") + d + 3;
        let x1: f64 = svg[h..]
            .split(|c: char| c.is_whitespace() || c == '"')
            .next()
            .expect("x1")
            .parse()
            .expect("nombre");
        let viewbox = svg.find("viewBox=\"").expect("viewBox") + 9;
        let fin = viewbox + svg[viewbox..].find('"').expect("guillemet");
        let w: f64 = svg[viewbox..fin]
            .split(|c: char| c.is_whitespace() || c == ',')
            .nth(2)
            .expect("largeur")
            .parse()
            .expect("nombre");
        ((x0 + x1) / 2.0 - w / 2.0).abs()
    };
    assert!(x_support(Sens::Droite) < 1.0);
    assert!(x_support(Sens::Gauche) < 1.0);
}
