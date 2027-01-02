// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

use super::*;
use crate::profil::essais::{Cas, largeur_approchee};
use coeur::profil::{AnalyseFine, CoursEau, Eau, Franchissement, TraverseeEau};

const TAILLE: (f32, f32) = (1100.0, 360.0);

fn composee(cas: &Cas) -> Scene {
    composer(&cas.sujet(), TAILLE, &largeur_approchee).expect("assez de place")
}

#[test]
fn la_fleche_d_accotement_passe_sous_les_avertissements_d_un_graphique_etroit() {
    let mut cas = Cas::en_remblai();
    cas.regler(Poignee::Accotement(Cote::Droit), 5.0);
    cas.carrefour = Some(Carrefour {
        distance: 10.0,
        voies: vec!["D70".to_owned()],
    });
    let sujet = Sujet {
        abords_de_pont: true,
        ..cas.sujet()
    };
    let scene = composer(&sujet, (280.0, 330.0), &largeur_approchee).expect("assez de place");
    let bas = scene
        .formes
        .iter()
        .filter_map(|forme| match forme {
            Forme::Encadre(boite, Encre::Vigilance) => Some(boite.bas),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(bas.len() == 2 && bas[0] < bas[1], "deux rangées : {bas:?}");
    let pointes: Vec<_> = scene
        .formes
        .iter()
        .filter_map(|forme| match forme {
            Forme::Triangle(points, Encre::Accotement) => Some(points),
            _ => None,
        })
        .flatten()
        .collect();
    assert!(!pointes.is_empty(), "flèche dessinée");
    assert!(pointes.iter().all(|(_, y)| *y > bas[1]), "{pointes:?}");
}

/// Plus haut : le relief sous un ouvrage demande un grand profil en long.
fn composee_haute(cas: &Cas) -> Scene {
    composer(&cas.sujet(), (1100.0, 720.0), &largeur_approchee).expect("assez de place")
}

fn contient(scene: &Scene, debut: &str) -> bool {
    scene
        .textes
        .iter()
        .any(|t| t.ligne.texte.starts_with(debut))
}

fn composee_avec_nuage(cas: &Cas, nuage: &AnalyseFine) -> Scene {
    let sujet = Sujet {
        nuage: Some(nuage),
        ..cas.sujet()
    };
    composer(&sujet, TAILLE, &largeur_approchee).expect("assez de place")
}

fn nuage_en_remblai(vegetation: Vec<(f64, f64)>) -> AnalyseFine {
    AnalyseFine {
        points_sol: 100,
        reference: 100.0,
        lignes: Vec::new(),
        herbe: Vec::new(),
        separateur: None,
        vegetation,
        eau: Vec::new(),
    }
}

#[test]
fn la_canopee_coupee_en_haut_est_nommee() {
    let cas = Cas::en_remblai();
    // Une canopée à 10 m au-dessus de la plateforme, de part et d'autre de la route.
    let nuage = nuage_en_remblai(vec![(-8.0, 260.0), (8.0, 260.0)]);
    let scene = composee_avec_nuage(&cas, &nuage);
    assert!(scene.canopee, "la canopée est dite à la légende");
    let nommee: Vec<&Texte> = scene
        .textes
        .iter()
        .filter(|t| t.ligne.texte.starts_with("canopée +"))
        .collect();
    assert_eq!(nommee.len(), 2, "un texte par côté");
    for texte in nommee {
        // Posé en haut du cadre, à la place du site, il n'en sort pas.
        assert!(texte.place.0 >= scene.cadre.boite.gauche + 40.0);
        assert!(texte.place.0 <= scene.cadre.boite.droite - 40.0);
        assert!(texte.place.1 >= scene.cadre.boite.haut);
    }
}

#[test]
fn la_canopee_dans_le_cadre_n_est_pas_nommee() {
    let cas = Cas::en_remblai();
    let nuage = nuage_en_remblai(vec![(-8.0, 250.2), (8.0, 250.2)]);
    let scene = composee_avec_nuage(&cas, &nuage);
    assert!(!scene.canopee);
    assert!(!contient(&scene, "canopée"));
}

#[test]
fn la_cle_et_le_long_ont_leurs_formes_a_part() {
    let scene = composee_haute(&Cas::en_remblai());
    assert!(
        !scene.formes_du_long.is_empty(),
        "le profil en long est dessiné"
    );
    assert!(!scene.formes_de_la_cle.is_empty(), "la clé est dessinée");
    // La clé est sous le cadre : coupé à lui, son échantillon disparaîtrait.
    for forme in &scene.formes_de_la_cle {
        let Forme::Trait { points, .. } = forme else {
            continue;
        };
        assert!(points.iter().all(|&(_, y)| y >= scene.cadre.boite.bas));
    }
}

#[test]
fn le_graphique_dit_tout_ce_que_le_profil_contient() {
    let scene = composee(&Cas::en_remblai());
    for debut in [
        "chute ",
        "talus ",
        "plateforme ",
        "bord",
        "caméra",
        "Mesure LiDAR HD",
        "hauteurs à ±0,2 m",
        "← gauche",
        "droite →",
        "distance à la caméra",
        "terrain de la photo",
        "travers à ±5 et 10 m",
    ] {
        assert!(contient(&scene, debut), "« {debut} » manque");
    }
}

/// La caméra est dessinée à sa hauteur de prise de vue, à l'échelle, même sans position vérifiée :
/// plus de repli « axe » posé à 8 px au-dessus de la plateforme.
#[test]
fn la_camera_est_a_sa_hauteur_meme_sans_position_verifiee() {
    let cas = Cas::en_remblai();
    let sujet = Sujet {
        origine: Origine::Axe,
        ..cas.sujet()
    };
    let scene = composer(&sujet, TAILLE, &largeur_approchee).expect("assez de place");
    assert!(
        contient(&scene, "caméra"),
        "le point porte l'étiquette « caméra »"
    );
    assert!(!contient(&scene, "axe"), "plus de mention « axe »");
    let zero = sujet.etendue.zero;
    let attendu = scene.cadre.point((0.0, zero + sujet.hauteur_camera)).1;
    assert!(
        scene.formes.iter().any(|f| matches!(
            f,
            Forme::Disque {
                centre,
                encre: Encre::Camera,
                ..
            } if (centre.1 - attendu).abs() < 0.5
        )),
        "le point bleu est à la hauteur de la caméra, à l'échelle"
    );
}

#[test]
fn l_echelle_est_la_meme_en_distance_et_en_hauteur() {
    let cadre = composee(&Cas::en_remblai()).cadre;
    let (a, b) = (cadre.point((0.0, 100.0)), cadre.point((1.0, 101.0)));
    assert!(((b.0 - a.0) - (a.1 - b.1)).abs() < 1e-3);
    assert!((cadre.abscisse(cadre.x(3.25)) - 3.25).abs() < 1e-4);
}

#[test]
fn masquer_un_element_le_retire_sans_deplacer_le_graphique() {
    let mut cas = Cas::en_remblai();
    let complet = composee(&cas);
    for element in Element::TOUS {
        cas.preferences.montrer(element, false);
    }
    cas.preferences.coupes_voisines = [false; 2];
    cas.recalculer();
    let epure = composee(&cas);
    assert_eq!(epure.cadre.echelle, complet.cadre.echelle);
    assert_eq!(epure.cadre.debut, complet.cadre.debut);
    for debut in ["chute ", "talus ", "plateforme ", "bord", "caméra"] {
        assert!(!contient(&epure, debut), "« {debut} » reste");
    }
}

#[test]
fn le_pont_montre_le_fond_franchi_sous_son_tablier() {
    let scene = composee_haute(&Cas::sur_un_pont());
    // Le fond brut sous le tablier, en remplissage plus clair, et son nom
    assert!(scene.formes_du_long.iter().any(|f| matches!(
        f,
        Forme::Surface {
            encre: Encre::FondPont,
            ..
        }
    )));
    assert!(contient(&scene, "terrain naturel (LiDAR)"));
    assert!(contient(&scene, "pont"));
    // Masqué : plus de fond dessous ; le marqueur part avec les ouvrages
    let mut cas = Cas::sur_un_pont();
    cas.preferences.montrer(Element::Fond, false);
    assert!(
        composee_haute(&cas)
            .formes_du_long
            .iter()
            .all(|f| !matches!(
                f,
                Forme::Surface {
                    encre: Encre::FondPont,
                    ..
                }
            ))
    );
    cas.preferences.montrer(Element::Ouvrages, false);
    assert!(!contient(&composee_haute(&cas), "pont"));
}

/// L'altitude RTK du sol sous la caméra (photo posée dessus) mesure le tablier : la légende le dit.
#[test]
fn la_legende_dit_d_ou_vient_le_tablier() {
    let dit = |cas: &Cas, source: &str| {
        crate::profil::legende::lecture(&cas.sujet(), false)
            .iter()
            .any(|ligne| ligne.contains(source))
    };
    let mut cas = Cas::sur_le_tablier();
    cas.releve.tablier_rtk = Some(250.0);
    cas.recalculer();
    assert!(dit(&cas, "altitude RTK de la photo"));
    // Sans le point RTK, le tablier vient de la droite des culées
    cas.releve.tablier_rtk = None;
    cas.recalculer();
    assert!(dit(&cas, "droite entre les culées"));
}

#[test]
fn le_creux_comble_est_un_tiret_au_dessus_du_profil() {
    let scene = composee_haute(&Cas::sur_un_creux());
    assert!(contient(&scene, "creux comblé"));
    assert!(scene.formes.iter().any(|f| matches!(
        f,
        Forme::Trait {
            encre: Encre::Texte,
            tirets: Some(_),
            ..
        }
    )));
}

#[test]
fn le_tablier_previent_que_chutes_et_devers_ne_sont_pas_mesures() {
    let scene = composee_haute(&Cas::sur_le_tablier());
    assert!(scene.textes.iter().any(|t| {
        t.ligne
            .texte
            .contains("Sur le tablier : chutes de bord et dévers non mesurés")
    }));
    // Pont plus loin sur la route : pas d'avertissement.
    assert!(
        !composee_haute(&Cas::sur_un_pont())
            .textes
            .iter()
            .any(|t| t.ligne.texte.contains("Sur le tablier"))
    );
}

/// Tablier lu dans le nuage : bords mesurés, dévers écrit, et l'avertissement ne parle plus que des chutes.
#[test]
fn le_tablier_du_nuage_montre_ses_bords_et_son_devers() {
    let mut cas = Cas::sur_le_tablier();
    let points = crate::profil::essais::points_du_tablier(&cas.releve);
    assert!(cas.releve.poser_le_tablier(&points));
    cas.recalculer();
    let scene = composee_haute(&cas);
    let ecrit = |mots: &str| scene.textes.iter().any(|t| t.ligne.texte.contains(mots));
    for attendu in [
        "Sur le tablier : chutes de bord non mesurées",
        "lu sur le tablier",
        "dévers",
    ] {
        assert!(ecrit(attendu), "{attendu}");
    }
    assert!(!ecrit("largeur type"));
}

/// Sur un tablier, la plateforme est celle du pont : les accotements n'ont pas de sens, ni trait, ni
/// étiquette, ni clé de lecture.
#[test]
fn sur_un_tablier_les_accotements_quittent_le_graphique() {
    assert!(!contient(
        &composee_haute(&Cas::sur_le_tablier()),
        "accotement"
    ));
    // Hors tablier, ils reviennent
    assert!(contient(&composee_haute(&Cas::en_remblai()), "accotement"));
}

/// Sur un tablier, la hauteur de chute est cotée du tablier au fond dessous, au point le plus bas du fond
/// sous la plateforme : un trait vertical fléché aux deux bouts, et son étiquette.
#[test]
fn le_tablier_cote_sa_hauteur_de_chute() {
    // La cotation : trait de 2 points d'épaisseur, sans tiret, sans côté de bord
    let cotation = |f: &Forme| {
        matches!(
            f,
            Forme::Trait {
                encre: Encre::Chute,
                tirets: None,
                resultat: None,
                epaisseur: 2.0,
                ..
            }
        )
    };
    let scene = composee_haute(&Cas::sur_le_tablier());
    assert!(contient(&scene, "chute"), "la cotation du tablier");
    assert!(scene.formes.iter().any(cotation));
    // Hors tablier, la seule chute dessinée est celle d'un bord : pas de cotation
    assert!(
        !composee_haute(&Cas::en_remblai())
            .formes
            .iter()
            .any(cotation)
    );
}

/// Photo posée sur un pont dont le MNT lit le fond franchi : la plateforme se pose à l'altitude du tablier,
/// au-dessus du terrain dessous, et le graphique la prend comme hauteur 0.
#[test]
fn la_plateforme_se_pose_sur_le_tablier_au_dessus_du_fond() {
    let cas = Cas::sur_le_tablier();
    let sujet = cas.sujet();
    let photo = sujet.photo().expect("travers de la photo");
    let tablier = photo.tablier.expect("plateforme posée sur le tablier");
    assert!(
        photo.altitude(0.0).expect("fond lu") < tablier - 0.5,
        "le fond franchi descend sous le tablier"
    );
    assert_eq!(sujet.etendue.zero, tablier);
    // Dessinée à plat, à la hauteur du tablier
    let scene = composee_haute(&cas);
    assert!(scene.formes.iter().any(|f| matches!(
        f,
        Forme::Trait {
            encre: Encre::Plateforme,
            ..
        }
    )));
    for forme in &scene.formes {
        // La bande du profil en long suit le tablier incliné ; la plateforme du travers, elle, est à plat
        if let Forme::Trait {
            points,
            epaisseur: 5.5,
            encre: Encre::Plateforme,
            ..
        } = forme
        {
            assert!(
                points.iter().all(|p| (p.1 - points[0].1).abs() < 1.0),
                "plateforme à plat au tablier"
            );
        }
    }
}

/// Le profil en long pose la plateforme du tablier sur son trait du sol (3 points au-dessus), pas en dessous.
#[test]
fn le_long_pose_la_plateforme_sur_le_tablier() {
    let cas = Cas::sur_le_tablier();
    let long =
        en_long::composer(&cas.sujet(), 1100.0, 500.0, &largeur_approchee).expect("assez de place");
    let sol = long
        .formes
        .iter()
        .filter_map(|f| match f {
            Forme::Trait {
                points,
                epaisseur: 2.5,
                encre: Encre::Sol,
                ..
            } => Some(points),
            _ => None,
        })
        .next()
        .expect("trait du sol");
    let bandes: Vec<&Vec<Point>> = long
        .formes
        .iter()
        .filter_map(|f| match f {
            Forme::Trait {
                points,
                epaisseur: 6.0,
                encre: Encre::Plateforme,
                ..
            } => Some(points),
            _ => None,
        })
        .collect();
    assert!(!bandes.is_empty(), "plateforme du tablier dessinée en long");
    for bande in &bandes {
        for &(x, y) in bande.iter() {
            // Altitude écran du sol à ce x, interpolée entre ses deux points qui l'encadrent
            let Some((p, q)) = sol.iter().zip(sol.iter().skip(1)).find(|(_, q)| q.0 >= x) else {
                panic!("x hors du trait du sol");
            };
            let sy = p.1 + (q.1 - p.1) * (x - p.0) / (q.0 - p.0);
            assert!(
                (sy - y - 3.0).abs() <= 0.6,
                "la plateforme doit être posée 3 points au-dessus du tablier"
            );
        }
    }
}

/// Le fond franchi tient dans le cadre du long, sans recouvrir la terre des abords, et l'eau reste au creux.
#[test]
fn le_long_montre_tout_le_fond_franchi() {
    let mut cas = Cas::sur_le_tablier();
    let ouvrages = &mut cas.calcule.profil.en_long.as_mut().expect("long").ouvrages;
    ouvrages[0].fond = Some(coeur::profil::Fond::Eau);
    let long =
        en_long::composer(&cas.sujet(), 1100.0, 250.0, &largeur_approchee).expect("assez de place");
    let etendue = |ligne: &[Point]| (ligne[0].0, ligne[ligne.len() - 1].0);
    let surfaces = |voulue: Encre| -> Vec<(f32, f32)> {
        let formes = long.formes.iter();
        formes
            .filter_map(|f| match f {
                Forme::Surface { ligne, bas, encre } if *encre == voulue => {
                    assert!(ligne.iter().all(|p| p.1 <= *bas), "le fond sort du cadre");
                    Some(etendue(ligne))
                }
                _ => None,
            })
            .collect()
    };
    let (terre, berges, eau) = (
        surfaces(Encre::Terre),
        surfaces(Encre::FondPont),
        surfaces(Encre::FondPontEau),
    );
    assert_eq!((terre.len(), berges.len(), eau.len()), (2, 2, 1));
    assert!(terre[0].1 <= berges[0].0 && berges[1].1 <= terre[1].0);
    assert!(berges[0].1 <= eau[0].0 && eau[0].1 <= berges[1].0);
}

#[test]
fn l_eau_du_fond_s_arrete_aux_berges() {
    let fond = [
        (-4.0, 99.0),
        (-2.0, 97.1),
        (0.0, 97.0),
        (2.0, 97.2),
        (4.0, 98.0),
        (6.0, 97.1),
    ];
    assert_eq!(en_long::creux_en_eau(&fond), 1..4);
    assert_eq!(en_long::creux_en_eau(&[]), 0..0);
}

#[test]
fn une_descente_s_ecrit_sans_signe_moins() {
    let mut cas = Cas::en_remblai();
    let long = cas.calcule.profil.en_long.as_mut().expect("long");
    (long.pente, long.cassure) = (-1.8, None);
    let sujet = cas.sujet();
    let long = sujet.profil.en_long.as_ref().expect("long");
    assert_eq!(
        en_long::titre(long, &sujet),
        "Profil en long : descente de 1,8 %"
    );
}

/// Les traits de bord s'arrêtent sur le tablier, non sur le fond franchi.
#[test]
fn les_bords_s_arretent_au_tablier() {
    let cas = Cas::sur_le_tablier();
    let scene = composee(&cas);
    let tablier = cas
        .sujet()
        .photo()
        .and_then(|c| c.tablier)
        .expect("tablier");
    let y = scene.cadre.point((0.0, tablier)).1;
    let haut = scene.cadre.boite.haut - 6.0;
    let pieds: Vec<f32> = scene
        .formes
        .iter()
        .filter_map(|f| match f {
            Forme::Trait { points, .. } if points.len() == 2 && points[0].1 == haut => {
                Some(points[1].1)
            }
            _ => None,
        })
        .collect();
    assert_eq!(pieds.len(), 2);
    assert!(
        pieds.iter().all(|pied| (pied - y).abs() < 6.0),
        "{pieds:?} contre {y}"
    );
}

/// Le tablier d'un grand pont dépasse la grille (±50 m) : la plateforme y est coupée, elle ne déborde pas
/// des côtés du graphique.
#[test]
fn la_plateforme_du_long_ne_deborde_pas_du_graphique() {
    let cas = Cas::sur_un_grand_pont();
    let long =
        en_long::composer(&cas.sujet(), 1100.0, 500.0, &largeur_approchee).expect("assez de place");
    let bandes: Vec<&Vec<Point>> = long
        .formes
        .iter()
        .filter_map(|f| match f {
            Forme::Trait {
                points,
                epaisseur: 6.0,
                encre: Encre::Plateforme,
                ..
            } => Some(points),
            _ => None,
        })
        .collect();
    assert!(!bandes.is_empty(), "plateforme du grand pont dessinée");
    let (bord_gauche, bord_droite) = (en_long::MARGE_GAUCHE, 1100.0 - en_long::MARGE_DROITE);
    for bande in &bandes {
        for &(x, _) in bande.iter() {
            assert!(
                x >= bord_gauche - 0.5 && x <= bord_droite + 0.5,
                "la plateforme déborde du graphique"
            );
        }
    }
}

#[test]
fn les_etiquettes_ne_se_recouvrent_pas() {
    let scene = composee(&Cas::en_remblai());
    let boites: Vec<Boite> = scene
        .textes
        .iter()
        .map(|t| {
            let largeur = largeur_approchee(&t.ligne.texte, t.ligne.police);
            let boite = Boite::du_texte(t.place, t.align, largeur, 1);
            // Deux lignes d'une même étiquette se touchent.
            Boite {
                haut: boite.haut + 1.0,
                bas: boite.bas - 1.0,
                ..boite
            }
        })
        .collect();
    for (i, a) in boites.iter().enumerate() {
        for (j, b) in boites.iter().enumerate().skip(i + 1) {
            assert!(
                !a.touche(b),
                "« {} » sur « {} »",
                scene.textes[i].ligne.texte,
                scene.textes[j].ligne.texte
            );
        }
    }
}

/// Pont nommé dans la BD TOPO : son nom est posé au-dessus du tablier du travers, et il remplace le mot
/// « pont » au profil en long.
#[test]
fn le_nom_du_pont_se_dessine() {
    let cas = Cas::sur_le_pont_nomme();
    let scene = composee(&cas);
    // Au travers : au-dessus du tablier
    let tablier = cas
        .sujet()
        .photo()
        .expect("travers de la photo")
        .tablier
        .expect("posée sur le tablier");
    let y_tablier = scene.cadre.point((0.0, tablier)).1;
    let places: Vec<Point> = scene
        .textes
        .iter()
        .filter(|t| t.ligne.texte == "pont de la Vouge")
        .filter(|t| t.place.1 < scene.cadre.boite.bas)
        .map(|t| t.place)
        .collect();
    assert!(!places.is_empty(), "nom du pont affiché au travers");
    for place in places {
        assert!(
            place.1 - 8.0 <= y_tablier + 1.5,
            "le nom du pont est posé au-dessus du tablier"
        );
    }
    // Au profil en long : le nom remplace le mot « pont »
    assert!(
        scene
            .textes
            .iter()
            .any(|t| t.ligne.texte == "pont de la Vouge")
    );
    assert!(!scene.textes.iter().any(|t| t.ligne.texte == "pont"));
}

/// Eau du fond sous un tablier : son nom reste sous le tablier, il s'écarte sur les côtés au lieu de se coller
/// au-dessous.
#[test]
fn l_eau_sous_un_tablier_ne_monte_pas_au_dessus() {
    let mut cas = Cas::sur_le_tablier();
    cas.calcule.profil.eau = Eau {
        cours: vec![CoursEau {
            x: -5.0,
            nom: Some("le ruisseau".to_owned()),
            nature: "Ruisseau".to_owned(),
        }],
        traverses: vec![TraverseeEau {
            de: -8.0,
            a: -2.0,
            nom: Some("la mare".to_owned()),
            nature: "Plan d'eau".to_owned(),
        }],
        franchissements: vec![],
    };
    let scene = composee_haute(&cas);
    let tablier = cas
        .sujet()
        .photo()
        .expect("travers de la photo")
        .tablier
        .expect("posée sur le tablier");
    let y_tablier = scene.cadre.point((0.0, tablier)).1;
    for texte in &scene.textes {
        if ["la mare", "le ruisseau"].contains(&texte.ligne.texte.as_str()) {
            // Le haut d'un texte d'une ligne est 8 points au-dessus de sa place (son milieu de hauteur).
            assert!(
                texte.place.1 - 8.0 >= y_tablier - 6.0 - 0.5,
                "« {} » monte au-dessus du tablier",
                texte.ligne.texte
            );
        }
    }
}

#[test]
fn l_eau_de_la_bd_topo_se_dessine() {
    let mut cas = Cas::en_remblai();
    assert!(!contient(&composee(&cas), "la Vouge"));
    cas.calcule.profil.eau = Eau {
        cours: vec![CoursEau {
            x: 3.0,
            nom: Some("la Vouge".to_owned()),
            nature: "Ruisseau".to_owned(),
        }],
        traverses: vec![TraverseeEau {
            de: 6.0,
            a: 8.0,
            nom: Some("l'étang".to_owned()),
            nature: "Plan d'eau".to_owned(),
        }],
        franchissements: vec![Franchissement {
            le_long: 15.0,
            nom: Some("la Vouge".to_owned()),
            nature: "Ruisseau".to_owned(),
        }],
    };
    let scene = composee(&cas);
    assert!(contient(&scene, "la Vouge"));
    // Le nom de l'eau traversée est posé au-dessus de sa bande
    assert!(contient(&scene, "l'étang"));
    // La clé de lecture parle de l'eau
    assert!(contient(&scene, "eau"));
    // Un plan d'eau plus large que la vue : sa bande ne doit pas déborder du graphique
    cas.calcule.profil.eau.traverses.push(TraverseeEau {
        de: -60.0,
        a: 60.0,
        nom: None,
        nature: "Plan d'eau".to_owned(),
    });
    let scene = composee(&cas);
    let bandes: Vec<&Vec<Point>> = scene
        .formes
        .iter()
        .filter_map(|forme| match forme {
            Forme::Trait {
                points,
                epaisseur: 5.0,
                encre: Encre::Eau,
                ..
            } => Some(points),
            _ => None,
        })
        .collect();
    assert!(!bandes.is_empty());
    let cadre = &scene.cadre;
    let (gauche, droite) = (
        cadre.x(cas.calcule.etendue.gauche),
        cadre.x(cas.calcule.etendue.droite),
    );
    for bande in &bandes {
        assert!(bande.len() >= 2);
        // L'eau est plate : toute la bande est à la même hauteur.
        let ys: Vec<f32> = bande.iter().map(|p| p.1).collect();
        assert!(
            ys.iter().all(|y| (y - ys[0]).abs() < 1e-3),
            "la bande grimpe : {ys:?}"
        );
        // Rien hors du graphique.
        assert!(bande.iter().all(|p| p.0 >= gauche && p.0 <= droite));
    }
    // Sur [6, 8], le terrain descend le long du talus et ne revient au fond qu'à 7,5 m : la bande
    // s'interrompt à la pente au lieu de la couvrir.
    let bande = bandes
        .iter()
        .find(|b| b[0].0 >= cadre.x(6.0) && b[0].0 <= cadre.x(8.0))
        .expect("bande du plan d'eau sur le talus");
    assert!(bande[0].0 >= cadre.x(7.4));
    // Le nom du cours d'eau est relié à son triangle par un connecteur bleu : trait fin, puis point à son ancre.
    let (x, _) = cadre.point((3.0, 0.0));
    assert!(scene.formes.iter().any(|forme| match forme {
        Forme::Trait {
            points,
            epaisseur: 1.0,
            encre: Encre::Eau,
            ..
        } => points.last().is_some_and(|&(px, _)| (px - x).abs() < 1.0),
        _ => false,
    }));
    assert!(scene.formes.iter().any(|forme| matches!(
        forme,
        Forme::Disque {
            encre: Encre::Eau,
            ..
        }
    )));
    // Sur le profil en long, le cours d'eau franchi porte un triangle bleu et son nom en bleu léger
    assert!(
        scene
            .formes
            .iter()
            .any(|forme| matches!(forme, Forme::Triangle(_, Encre::Eau)))
    );
    assert!(scene.textes.iter().any(|t| t.ligne.texte == "la Vouge"
        && t.ligne.police == Police::LEGERE
        && t.ligne.encre == Encre::EauTexte));
    // La légende aussi, avec les distances
    let lecture = crate::profil::legende::lecture(&cas.sujet(), false);
    assert!(lecture.iter().any(|ligne| ligne.starts_with(
        "Bleu : eau de la BD TOPO (la Vouge à 3,0 m à droite, l'étang de 6,0 à 8,0 m à droite"
    )));
    assert!(
        lecture
            .iter()
            .any(|ligne| ligne.contains("Triangle bleu : cours d'eau que la route franchit"))
    );
    // Masquée, l'eau ne se dessine plus
    cas.preferences.montrer(Element::Eau, false);
    assert!(!contient(&composee(&cas), "la Vouge"));
    assert!(!contient(&composee(&cas), "l'étang"));
    let lecture = crate::profil::legende::lecture(&cas.sujet(), false);
    assert!(!lecture.iter().any(|ligne| ligne.contains("Triangle bleu")));
}

#[test]
fn un_carrefour_proche_est_signale() {
    let mut cas = Cas::en_remblai();
    assert!(!contient(&composee(&cas), "⚠"));
    cas.carrefour = Some(Carrefour {
        distance: 8.0,
        voies: vec!["D16".to_owned()],
    });
    assert!(contient(&composee(&cas), "⚠ Carrefour"));
}

#[test]
fn les_avertissements_restent_dans_un_graphique_etroit() {
    let mut cas = Cas::en_remblai();
    cas.carrefour = Some(Carrefour {
        distance: 8.0,
        voies: vec!["D16".to_owned()],
    });
    let sujet = Sujet {
        abords_de_pont: true,
        ..cas.sujet()
    };
    for largeur in [280.0, 460.0, 1100.0] {
        let scene = composer(&sujet, (largeur, 360.0), &largeur_approchee).expect("assez de place");
        let boites: Vec<Boite> = scene
            .formes
            .iter()
            .filter_map(|forme| match forme {
                Forme::Encadre(boite, Encre::Vigilance) => Some(*boite),
                _ => None,
            })
            .collect();
        assert_eq!(boites.len(), 2);
        assert!(boites.iter().all(|b| b.gauche >= MARGE_GAUCHE), "{largeur}");
        assert_eq!(boites[0].haut == boites[1].haut, largeur > 400.0);
        assert_eq!(contient(&scene, "⚠ Carrefour :"), largeur > 1000.0);
    }
}

/// À la plus petite taille de la fenêtre, aucun texte du graphique n'en recouvre un autre.
#[test]
fn les_etiquettes_ne_se_recouvrent_pas_dans_un_petit_graphique() {
    let mut cas = Cas::en_remblai();
    cas.regler(Poignee::Accotement(Cote::Droit), 5.0);
    cas.regler(Poignee::Accotement(Cote::Gauche), -5.0);
    cas.carrefour = Some(Carrefour {
        distance: 8.0,
        voies: vec!["D16".to_owned()],
    });
    let sujet = Sujet {
        abords_de_pont: true,
        ..cas.sujet()
    };
    for taille in [(420.0, 260.0), (480.0, 300.0), (560.0, 330.0)] {
        let scene = composer(&sujet, taille, &largeur_approchee).expect("assez de place");
        let cadre = scene.cadre.boite;
        let boites: Vec<(&str, Boite)> = scene
            .textes
            .iter()
            .filter(|t| t.place.1 > cadre.haut && t.place.1 < cadre.bas)
            .map(|t| {
                let largeur = largeur_approchee(&t.ligne.texte, t.ligne.police);
                // Deux lignes d'une même étiquette se touchent : hauteur de boîte réduite
                let boite = Boite::du_texte(t.place, t.align, largeur, 1);
                let boite = Boite {
                    haut: boite.haut + 2.0,
                    bas: boite.bas - 2.0,
                    ..boite
                };
                (t.ligne.texte.as_str(), boite)
            })
            .collect();
        for (rang, (texte, boite)) in boites.iter().enumerate() {
            for (autre, sa_boite) in &boites[rang + 1..] {
                assert!(!boite.touche(sa_boite), "{taille:?} : {texte} sur {autre}");
            }
        }
    }
}

#[test]
fn sans_place_rien_n_est_dessine() {
    let cas = Cas::en_remblai();
    for taille in [(100.0, 360.0), (1100.0, 90.0), (0.0, 0.0)] {
        assert_eq!(composer(&cas.sujet(), taille, &largeur_approchee), None);
    }
}

#[test]
fn le_devers_dit_son_sens_et_ne_s_invente_pas() {
    assert_eq!(
        nom_du_devers(Devers::Unique(2.6)).as_deref(),
        Some("dévers 3 % →")
    );
    assert_eq!(
        nom_du_devers(Devers::Toit(2.0)).as_deref(),
        Some("toit 2 %")
    );
    let moities = Devers::ParMoitie {
        gauche: -2.0,
        droite: 0.2,
    };
    assert_eq!(
        nom_du_devers(moities).as_deref(),
        Some("dévers ← 2 % | moins de 1 %")
    );
    assert_eq!(nom_du_devers(Devers::Indetermine), None);
}

/// Image exportée : le profil en long y est toujours, et le travers n'a pas de grand vide au-dessus de lui.
#[test]
fn l_image_exportee_a_la_hauteur_de_ses_graphiques() {
    for mut cas in [Cas::en_remblai(), Cas::sur_le_tablier()] {
        for zone in [10.0, 25.0] {
            cas.preferences.zone = zone;
            cas.recalculer();
            let sujet = cas.sujet();
            let hauteur = hauteur_a_exporter(&sujet, 760.0, &largeur_approchee, true);
            let scene =
                composer(&sujet, (760.0, hauteur), &largeur_approchee).expect("scène composée");
            assert!(!scene.formes_du_long.is_empty(), "zone de {zone} m");
            let haut = sujet.etendue.haut.max(sujet.hauteur_camera);
            let vide = scene.cadre.y(sujet.etendue.zero + haut) - scene.cadre.boite.haut;
            assert!(vide <= 130.0, "zone de {zone} m : {vide} points de vide");
        }
    }
}

/// Le nom du ruisseau, long, passe au-dessus du carrefour dont il couperait le pointillé, sans laisser de vide.
#[test]
fn les_noms_du_long_s_etagent_sans_rangee_vide() {
    let mut cas = Cas::sur_le_tablier();
    let profil = &mut cas.calcule.profil;
    profil.en_long.as_mut().expect("long").reperes = vec![coeur::profil::Repere {
        distance: 15.0,
        voies: vec!["D70".to_owned()],
        voie: None,
        genre: coeur::profil::GenreRepere::Carrefour,
    }];
    profil.eau.franchissements = vec![Franchissement {
        le_long: 2.0,
        nom: Some("Ruisseau de Commarin".to_owned()),
        nature: "Ruisseau".to_owned(),
    }];
    let long = en_long::composer(&cas.sujet(), 760.0, 400.0, &largeur_approchee).expect("long");
    let hauteur = |debut: &str| {
        let texte = long
            .textes
            .iter()
            .find(|t| t.ligne.texte.starts_with(debut));
        texte.expect(debut).place.1
    };
    let (pont, eau) = (hauteur("pont"), hauteur("Ruisseau"));
    let carrefour = hauteur("carrefour");
    assert!(pont < eau && eau < carrefour, "{pont}, {eau}, {carrefour}");
    assert!(carrefour - pont < 30.0, "une rangée chacun");
}

/// Sur un pont, la pointe du triangle bleu est au bas du fond franchi, pas sur le tablier ; fond masqué, elle reste
/// sur la route.
#[test]
fn le_triangle_du_cours_d_eau_descend_sous_le_tablier() {
    let mut cas = Cas::sur_le_tablier();
    cas.calcule.profil.eau.franchissements = vec![Franchissement {
        le_long: 2.0,
        nom: None,
        nature: "Ruisseau".to_owned(),
    }];
    let ordonnees = |cas: &Cas| {
        let long = en_long::composer(&cas.sujet(), 760.0, 400.0, &largeur_approchee).expect("long");
        let pointe = long.formes.iter().find_map(|forme| match forme {
            Forme::Triangle(points, Encre::Eau) => Some(points[2].1),
            _ => None,
        });
        let tablier = long.formes.iter().find_map(|forme| match forme {
            Forme::Trait {
                points,
                encre: Encre::Plateforme,
                ..
            } => Some(points[0].1),
            _ => None,
        });
        (pointe.expect("triangle"), tablier.expect("tablier"))
    };
    let (pointe, tablier) = ordonnees(&cas);
    assert!(pointe > tablier + 50.0, "{pointe} contre {tablier}");
    cas.preferences.montrer(Element::Fond, false);
    let (pointe, tablier) = ordonnees(&cas);
    assert!((pointe - tablier).abs() < 5.0, "{pointe} contre {tablier}");
}

#[test]
fn l_etiquette_de_pente_evite_le_cours_d_eau_et_la_camera() {
    let mut cas = Cas::en_remblai();
    cas.calcule.profil.eau.franchissements = vec![Franchissement {
        le_long: 2.0,
        nom: None,
        nature: "Ruisseau".to_owned(),
    }];
    let long = en_long::composer(&cas.sujet(), 760.0, 400.0, &largeur_approchee).expect("long");
    let triangle = long.formes.iter().find_map(|forme| match forme {
        Forme::Triangle(points, Encre::Eau) => Some(points[2].0),
        _ => None,
    });
    let pente = long
        .textes
        .iter()
        .find(|t| t.ligne.encre == Encre::Pente && t.align == Align::Milieu)
        .expect("étiquette de pente");
    let demi = largeur_approchee(&pente.ligne.texte, pente.ligne.police) / 2.0;
    let ecart = (pente.place.0 - triangle.expect("triangle")).abs();
    assert!(ecart > demi + 6.0, "{ecart} pour {demi}");
}

#[test]
fn les_voies_du_carrefour_sont_en_clair_et_d_une_seule_encre() {
    let mut cas = Cas::en_remblai();
    let long = cas.calcule.profil.en_long.as_mut().expect("long");
    long.reperes = vec![coeur::profil::Repere {
        distance: 15.0,
        voies: vec!["IMP DE L'ABREUVOIR".to_owned(), "D70".to_owned()],
        voie: None,
        genre: coeur::profil::GenreRepere::Carrefour,
    }];
    // Graphique étroit : le nom se coupe
    let long = en_long::composer(&cas.sujet(), 420.0, 300.0, &largeur_approchee).expect("long");
    let debut = long
        .textes
        .iter()
        .position(|t| t.ligne.texte.starts_with("carrefour"))
        .expect("carrefour nommé");
    let x = long.textes[debut].place.0;
    let nom: Vec<&Texte> = long.textes[debut..]
        .iter()
        .take_while(|t| t.place.0 == x)
        .collect();
    let mots: Vec<&str> = nom.iter().map(|t| t.ligne.texte.as_str()).collect();
    assert!(mots.len() > 1);
    assert_eq!(
        mots.join(" "),
        "carrefour avec l'impasse de l'Abreuvoir, la D70"
    );
    assert!(nom.iter().all(|t| t.ligne.encre == Encre::Texte));
}

#[test]
fn le_profil_en_long_occupe_au_moins_vingt_cinq_pour_cent_de_la_hauteur() {
    let cas = Cas::en_remblai();
    for (largeur, hauteur) in [(760.0_f32, 460.0_f32), (1100.0, 800.0)] {
        let scene =
            composer(&cas.sujet(), (largeur, hauteur), &largeur_approchee).expect("scène composée");
        let hauteur_long = scene.boite_du_long.bas - scene.boite_du_long.haut;
        assert!(
            hauteur_long >= hauteur * 0.25 - 1.0,
            "pour {hauteur} pt : obtenu {hauteur_long}"
        );
    }
}

#[test]
fn le_profil_en_long_recupere_la_place_libre_en_haut_du_travers() {
    let cas = Cas::en_remblai();
    let base = cas.sujet();
    let mut profil = base.profil.clone();
    // Fort relief en long (~10 m) sur une fenêtre haute : le travers laisse de la place libre en haut.
    let mut long = profil.en_long.clone().expect("profil en long");
    long.points = vec![(-50.0, 0.0), (0.0, 5.0), (50.0, 10.0)];
    long.pente = 10.0;
    long.cassure = None;
    profil.en_long = Some(long);
    let mut sujet = base;
    sujet.profil = &profil;
    let scene = composer(&sujet, (1000.0, 700.0), &largeur_approchee).expect("scène composée");
    let hauteur_long = scene.boite_du_long.bas - scene.boite_du_long.haut;
    assert!(
        hauteur_long > 700.0 * 0.25 + 10.0,
        "devrait dépasser 25 % (175 pt) grâce à la place libre : {hauteur_long}"
    );
    // Même sans profil en long, le travers sur une telle hauteur est déjà borné par la largeur :
    // vérifier que son échelle n'a pas été réduite.
    let sans_long =
        composer_travers(&sujet, (1000.0, 700.0), &largeur_approchee).expect("scène sans long");
    assert!(
        (scene.cadre.echelle - sans_long.cadre.echelle).abs() < 1e-6,
        "l'échelle du travers ne doit pas diminuer : {} vs {}",
        scene.cadre.echelle,
        sans_long.cadre.echelle
    );
}

#[test]
fn les_hauteurs_du_long_ne_se_chevauchent_pas_dans_une_bande_basse() {
    let cas = Cas::en_remblai();
    let place = (60..400)
        .map(|place| place as f32)
        .find(|&place| en_long::composer(&cas.sujet(), 500.0, place, &largeur_approchee).is_some())
        .expect("place minimale");
    let long = en_long::composer(&cas.sujet(), 500.0, place, &largeur_approchee)
        .expect("profil en long composé");
    let hauteurs: Vec<f32> = long
        .textes
        .iter()
        .filter(|t| t.align == Align::Fin && t.place.0 < en_long::MARGE_GAUCHE)
        .map(|t| t.place.1)
        .collect();
    assert!(!hauteurs.is_empty(), "le 0 reste chiffré");
    for paire in hauteurs.windows(2) {
        assert!((paire[0] - paire[1]).abs() >= 12.0, "{hauteurs:?}");
    }
}

#[test]
fn les_etiquettes_du_long_ne_debordent_pas_du_graphique() {
    let cas = Cas::en_remblai();
    let base = cas.sujet();
    let mut profil = base.profil.clone();
    let mut long = profil.en_long.clone().expect("profil en long");
    long.points = vec![(-50.0, 0.0), (0.0, 4.0), (50.0, 8.0)];
    long.pente = 8.0;
    long.ouvrages = vec![coeur::profil::Ouvrage {
        de: -20.0,
        a: 20.0,
        genre: coeur::profil::GenreOuvrage::Pont,
        nom: Some("Viaduc de la rivière très long nom".to_owned()),
        relief: vec![(-20.0, 0.0), (0.0, -2.0), (20.0, 0.0)],
        fond: Some(coeur::profil::Fond::Eau),
        tablier: None,
    }];
    long.reperes = vec![coeur::profil::Repere {
        distance: 48.0,
        genre: coeur::profil::GenreRepere::Carrefour,
        voie: None,
        voies: vec!["Chemin rural très long du Moulin".to_owned()],
    }];
    profil.en_long = Some(long);
    let mut sujet = base;
    sujet.profil = &profil;
    let largeur = 760.0;
    let long = en_long::composer(&sujet, largeur, 260.0, &largeur_approchee)
        .expect("profil en long composé");
    let bord_gauche = en_long::MARGE_GAUCHE;
    let bord_droite = largeur - en_long::MARGE_DROITE;

    // Titre plus gros que Police::FORTE (13 pt)
    let titre = long
        .textes
        .iter()
        .find(|t| t.ligne.texte.starts_with("Profil en long"))
        .expect("titre présent");
    assert!(
        titre.ligne.police.taille > Police::FORTE.taille,
        "titre trop petit : {}",
        titre.ligne.police.taille
    );

    // Aucun texte de repère, de pente ou de titre ne déborde des bords du graphique
    for t in &long.textes {
        let l = largeur_approchee(&t.ligne.texte, t.ligne.police);
        let (de, a) = match t.align {
            Align::Debut => (t.place.0, t.place.0 + l),
            Align::Milieu => (t.place.0 - l / 2.0, t.place.0 + l / 2.0),
            Align::Fin => (t.place.0 - l, t.place.0),
        };
        // Les graduations verticales à gauche de MARGE_GAUCHE et les graduations horizontales d'axe
        // (« −50 m » / « +50 m » centrées sur les bords du cadre) restent dans la largeur totale.
        if (t.align == Align::Fin && (t.place.0 - (bord_gauche - 6.0)).abs() < 0.1)
            || (t.align == Align::Milieu
                && t.ligne.police == Police::LEGERE
                && t.ligne.texte.ends_with(" m"))
        {
            assert!(
                de >= 0.0 && a <= largeur,
                "graduation hors largeur : '{}' [{de}..{a}]",
                t.ligne.texte
            );
            continue;
        }
        assert!(
            de >= bord_gauche - 2.0 && a <= bord_droite + 2.0,
            "texte hors cadre : '{}' [{de}..{a}] vs [{bord_gauche}..{bord_droite}]",
            t.ligne.texte
        );
        assert!(
            t.place.1 >= 0.0 && t.place.1 <= long.hauteur,
            "texte hors hauteur : '{}' y={}",
            t.ligne.texte,
            t.place.1
        );
    }
}

#[test]
fn vegetation_lissee_supporte_vide_et_nan() {
    assert!(vegetation_lissee(&[]).is_empty());
    let brute = [(0.0, f64::NAN), (1.0, 2.0), (0.5, 3.0)];
    assert_eq!(vegetation_lissee(&brute).len(), 3);
}
