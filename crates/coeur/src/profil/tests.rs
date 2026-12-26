// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Profils sur des terrains synthétiques à réponse connue. Les cas repris du site sont ceux de
//! `tests/test_calculs_bords.py` ; s'y ajoutent les écarts voulus avec lui (`docs/PROFILS.md`, § 3).

use super::*;
use crate::repere::PointLocal;

/// Terrain z(x, y) : x vers la droite de la photo, y devant elle (m).
struct Scene<'a> {
    z: &'a dyn Fn(f64, f64) -> f64,
    /// Axe de la route (m vers la droite) et largeur type.
    axe: f64,
    largeur: f64,
    origine: Origine,
    /// Axe et largeur d'une autre chaussée.
    autre: Option<(f64, f64)>,
    /// La route s'arrête à cette distance devant la photo (m).
    fin: f64,
    /// La photo est posée sur un tablier : les travers couverts par un pont dont le MNT lit le fond se posent à
    /// l'altitude du tablier, chutes et dévers non mesurés.
    sur_un_pont: bool,
    /// Pont de la BD TOPO, de sa distance début à sa distance fin devant la photo (m).
    pont: Option<(f64, f64)>,
    /// Altitude NGF du sol sous la caméra (m), mesurée quand la photo est posée sur le tablier.
    rtk: Option<f64>,
    /// Dessus du tablier dans le nuage : son altitude en (x, y), `None` hors de lui.
    nuage: Option<&'a dyn Fn(f64, f64) -> Option<f64>>,
}

impl<'a> Scene<'a> {
    /// Route de 8 m, profil depuis l'axe.
    fn nouvelle(z: &'a dyn Fn(f64, f64) -> f64) -> Self {
        Self {
            z,
            axe: 0.0,
            largeur: 8.0,
            origine: Origine::Axe,
            autre: None,
            fin: 200.0,
            sur_un_pont: false,
            pont: None,
            rtk: None,
            nuage: None,
        }
    }

    /// Photo dans sa voie, à droite de l'axe : profil depuis la caméra.
    fn depuis_la_camera(z: &'a dyn Fn(f64, f64) -> f64, axe: f64, largeur: f64) -> Self {
        Self {
            axe,
            largeur,
            origine: Origine::Camera,
            ..Self::nouvelle(z)
        }
    }

    fn route(&self) -> Route {
        let ligne = |x: f64| {
            [-200.0, self.fin]
                .map(|nord| PointLocal { est: x, nord })
                .to_vec()
        };
        Route {
            nom: Some("D70".to_owned()),
            largeur_type: self.largeur,
            abords_de_pont: false,
            carrefours: Vec::new(),
            noms_de_ponts: Vec::new(),
            ligne: ligne(self.axe),
            abscisse: 200.0,
            ouvrages: self
                .pont
                .map(|(de, a)| {
                    vec![(
                        1,
                        PointLocal {
                            est: self.axe,
                            nord: de,
                        },
                        PointLocal {
                            est: self.axe,
                            nord: a,
                        },
                    )]
                })
                .unwrap_or_default(),
            autres_chaussees: self
                .autre
                .map(|(x, largeur)| route::AutreChaussee {
                    ligne: ligne(x),
                    largeur,
                })
                .into_iter()
                .collect(),
            fins: Vec::new(),
        }
    }

    fn lecture(&self) -> Lecture {
        Lecture::preparer(&self.route(), self.origine)
    }

    fn terrain(&self, lecture: &Lecture) -> Terrain {
        Terrain {
            lidar_hd: lecture
                .points()
                .iter()
                .map(|p| Some((self.z)(p.est, p.nord)))
                .collect(),
            rge_alti: None,
        }
    }

    fn calculer(&self, reglages: &Reglages) -> Profil {
        let route = self.route();
        let lecture = Lecture::preparer(&route, self.origine);
        let surface = self
            .nuage
            .and_then(|z| SurfaceDuTablier::lire(&lecture, &points_du_nuage(z)));
        calculer(
            &lecture,
            &self.terrain(&lecture),
            reglages,
            &route,
            &Lue::default(),
            self.sur_un_pont.then_some(PontSousLaPhoto {
                altitude_rtk: self.rtk,
                surface: surface.as_ref(),
            }),
        )
        .expect("terrain lu")
    }
}

/// Points classés pont, tous les 20 cm, à 30 m au plus de la photo.
fn points_du_nuage(z: &dyn Fn(f64, f64) -> Option<f64>) -> Vec<PointDuTablier> {
    let pas = |k: i32| f64::from(k) * 0.2 + 0.05;
    (-150..150)
        .flat_map(|i| (-150..150).map(move |j| (pas(i), pas(j))))
        .filter_map(|(est, nord)| Some((PointLocal { est, nord }, z(est, nord)?)))
        .collect()
}

fn jusqu_a(zone: f64) -> Reglages {
    Reglages {
        zone,
        ..Reglages::default()
    }
}

fn bords_regles(gauche: Option<f64>, droit: Option<f64>) -> Reglages {
    Reglages {
        bords: ParCote { gauche, droit },
        ..jusqu_a(14.0)
    }
}

fn bord(profil: &Profil, le_long: f64, cote: Cote) -> (f64, OrigineBord) {
    let bord = profil.demi(le_long, cote).expect("travers lu").bord;
    (bord.distance, bord.origine)
}

fn chute_a_droite(profil: &Profil) -> Chute {
    profil.cotes.droit.chute.expect("chute à droite")
}

fn talus_a_droite(profil: &Profil) -> Talus {
    profil.cotes.droit.talus.expect("talus à droite")
}

#[track_caller]
fn proche(obtenu: f64, attendu: f64, tolerance: f64) {
    assert!(
        (obtenu - attendu).abs() <= tolerance,
        "{obtenu} au lieu de {attendu} ± {tolerance}"
    );
}

/// Plat jusqu'à `bord` m de l'axe, puis talus de pente `pente` sur `hauteur` m, puis fond plat, des deux côtés.
fn talus_simple(bord: f64, pente: f64, hauteur: f64) -> impl Fn(f64, f64) -> f64 {
    move |x, _| -((x.abs() - bord).max(0.0) * pente).min(hauteur)
}

// ---------------------------------------------------------------------------------------------------------------
// Bords
// ---------------------------------------------------------------------------------------------------------------

#[test]
fn bord_a_la_rupture_de_pente() {
    for (position, attendu) in [(4.0, 4.0), (4.5, 4.5), (4.1, 4.0), (4.4, 4.0)] {
        let z = talus_simple(position, 0.5, 1.0);
        let profil = Scene::nouvelle(&z).calculer(&jusqu_a(14.0));
        assert_eq!(
            bord(&profil, 0.0, Cote::Droit),
            (attendu, OrigineBord::Relief)
        );
    }
}

#[test]
fn bordure_puis_talus() {
    let z = |x: f64, _| {
        if x.abs() <= 4.0 {
            0.0
        } else {
            -0.15 - ((x.abs() - 4.0) * 0.5).min(1.0)
        }
    };
    let profil = Scene::nouvelle(&z).calculer(&jusqu_a(14.0));
    assert_eq!(bord(&profil, 0.0, Cote::Droit).0, 4.0);
    proche(chute_a_droite(&profil).hauteur, 1.15, 1e-9);
}

/// Sous un pont dont le MNT lit le fond franchi, la plateforme des travers couverts se pose à l'altitude du tablier
/// déduite du profil en long : bords à la largeur type (sauf réglés à la main), chutes et dévers non mesurés. Les
/// travers hors du pont restent mesurés sur le relief.
#[test]
fn sur_un_tablier_la_plateforme_se_pose_sur_le_tablier() {
    // Talus simples des deux côtés, creusé de 10 m sous la portée du pont : le fond franchi
    let fond = talus_simple(4.0, 0.5, 1.0);
    let z = |x: f64, le_long: f64| {
        fond(x, le_long)
            - if (-6.0..=6.0).contains(&le_long) {
                10.0
            } else {
                0.0
            }
    };
    let scene = Scene {
        sur_un_pont: true,
        pont: Some((-8.0, 8.0)),
        ..Scene::nouvelle(&z)
    };
    let profil = scene.calculer(&jusqu_a(14.0));

    // Sur le pont (sous la photo et à ±5 m) : plateforme posée sur le tablier, à l'altitude des culées (0.0),
    // bords à la largeur type
    for le_long in [-5.0, 0.0, 5.0] {
        assert_eq!(
            profil
                .demi(le_long, Cote::Droit)
                .expect("travers lu")
                .tablier,
            Some(0.0),
            "le_long {le_long}"
        );
        for cote in Cote::TOUS {
            assert_eq!(
                bord(&profil, le_long, cote),
                (4.0, OrigineBord::LargeurType),
                "le_long {le_long}"
            );
        }
    }
    // Chutes, talus, arrêts et dévers décriraient le fond franchi, pas la route portée : rien
    for cote in Cote::TOUS {
        assert_eq!(*profil.cotes.du(cote), ResultatCote::default());
    }
    assert_eq!(profil.devers, None);
    assert_eq!(
        profil.largeur,
        Some(Largeur {
            valeur: 8.0,
            incertitude: None
        })
    );

    // À ±10 m, hors du pont : le travers reste mesuré sur le relief, sans plateforme
    for le_long in [-10.0, 10.0] {
        assert_eq!(
            profil
                .demi(le_long, Cote::Droit)
                .expect("travers lu")
                .tablier,
            None,
            "le_long {le_long}"
        );
        assert_eq!(
            bord(&profil, le_long, Cote::Droit),
            (4.0, OrigineBord::Relief)
        );
    }

    // Le bord réglé à la main reste lui, même posé sur le tablier
    let regle = Scene {
        sur_un_pont: true,
        pont: Some((-8.0, 8.0)),
        ..Scene::nouvelle(&z)
    }
    .calculer(&bords_regles(Some(3.0), Some(5.0)));
    assert_eq!(bord(&regle, 0.0, Cote::Gauche), (3.0, OrigineBord::Manuel));
    assert_eq!(bord(&regle, 0.0, Cote::Droit), (5.0, OrigineBord::Manuel));
}

/// Quand le MNT lit le tablier lui-même (pas de creux dessous), le pont ne change rien : travers normaux, bords lus
/// dans le relief, chutes et dévers mesurés.
#[test]
fn le_mnt_lit_le_tablier_travers_normaux() {
    let z = talus_simple(4.0, 0.5, 1.0);
    let profil = Scene {
        sur_un_pont: true,
        pont: Some((-8.0, 8.0)),
        ..Scene::nouvelle(&z)
    }
    .calculer(&jusqu_a(14.0));
    assert_eq!(
        profil.demi(0.0, Cote::Droit).expect("travers lu").tablier,
        None
    );
    assert_eq!(bord(&profil, 0.0, Cote::Droit), (4.0, OrigineBord::Relief));
    assert!(profil.cotes.droit.chute.is_some());
    assert!(profil.devers.is_some());
}

/// L'altitude RTK du sol sous la caméra (photo posée dessus) mesure le tablier : la plateforme se pose à cette
/// altitude mesurée, au lieu de la droite des culées.
#[test]
fn le_tablier_peut_etre_mesure_par_le_rtk() {
    let fond = talus_simple(4.0, 0.5, 1.0);
    let z = |x: f64, le_long: f64| {
        fond(x, le_long)
            - if (-6.0..=6.0).contains(&le_long) {
                10.0
            } else {
                0.0
            }
    };
    let profil = Scene {
        sur_un_pont: true,
        pont: Some((-8.0, 8.0)),
        rtk: Some(0.4),
        ..Scene::nouvelle(&z)
    }
    .calculer(&jusqu_a(14.0));
    let long = profil.en_long.as_ref().expect("profil en long");
    let tablier = long.ouvrages[0].tablier.as_ref().expect("tablier posé");
    assert_eq!(tablier.source, SourceTablier::Rtk);
    // Mesuré à 0.4 sous la photo, là où la droite des culées donnerait 0.0
    assert_eq!(tablier.niveau(0.0), 0.4);
    assert_eq!(
        profil.demi(0.0, Cote::Droit).expect("travers lu").tablier,
        Some(0.4)
    );
    for cote in Cote::TOUS {
        assert_eq!(*profil.cotes.du(cote), ResultatCote::default());
    }
}

#[test]
fn de_plain_pied_le_bord_est_une_hypothese() {
    let profil = Scene::nouvelle(&|_, _| 0.0).calculer(&Reglages::default());
    for cote in Cote::TOUS {
        assert_eq!(bord(&profil, 0.0, cote), (4.0, OrigineBord::LargeurType));
        assert_eq!(*profil.cotes.du(cote), ResultatCote::default());
    }
    assert_eq!(
        profil.largeur,
        Some(Largeur {
            valeur: 8.0,
            incertitude: None
        })
    );
}

/// Écart voulu : le site arrondissait au demi-mètre et dessinait une route de 5,5 m à 5,0 m.
#[test]
fn la_largeur_type_garde_sa_vraie_valeur() {
    for largeur in [3.5, 5.5, 6.0, 7.0] {
        let scene = Scene {
            largeur,
            ..Scene::nouvelle(&|_, _| 0.0)
        };
        let profil = scene.calculer(&Reglages::default());
        proche(profil.largeur.unwrap().valeur, largeur, 1e-12);
    }
}

#[test]
fn largeur_lue_dans_le_relief_a_deux_ecarts_types() {
    let z = talus_simple(3.5, 0.5, 1.0);
    let largeur = Scene::nouvelle(&z)
        .calculer(&Reglages::default())
        .largeur
        .unwrap();
    proche(largeur.valeur, 7.0, 1e-12);
    proche(largeur.incertitude.unwrap(), 0.41, 0.01);
}

#[test]
fn bord_isole_ramene_a_celui_des_voisins() {
    let z = |x: f64, y: f64| {
        let bord = if (2.5..7.5).contains(&y) { 8.0 } else { 4.0 };
        if x > bord { -0.5 } else { 0.0 }
    };
    let profil = Scene::nouvelle(&z).calculer(&Reglages::default());
    assert_eq!(bord(&profil, 5.0, Cote::Droit), (4.0, OrigineBord::Voisins));
    assert_eq!(bord(&profil, 0.0, Cote::Droit), (4.0, OrigineBord::Relief));
}

#[test]
fn travers_plat_parmi_des_marches() {
    let z = |x: f64, y: f64| {
        if x > 4.0 && !(2.5..7.5).contains(&y) {
            -0.3
        } else {
            0.0
        }
    };
    let profil = Scene::nouvelle(&z).calculer(&Reglages::default());
    assert_eq!(bord(&profil, 5.0, Cote::Droit), (4.0, OrigineBord::Voisins));
    assert_eq!(
        bord(&profil, 0.0, Cote::Gauche),
        (4.0, OrigineBord::LargeurType)
    );
}

/// Chaussée d'altitude `route(x)` jusqu'à `bord` m de l'axe, puis fossé de 1 m à 50 %, des deux côtés.
fn avec_fosse(route: impl Fn(f64) -> f64, axe: f64, bord: f64) -> impl Fn(f64, f64) -> f64 {
    move |x, _| {
        let ecart = (x - axe).abs();
        if ecart <= bord {
            return route(x);
        }
        route(axe + bord.copysign(x - axe)) - ((ecart - bord) * 0.5).min(1.0)
    }
}

/// Depuis la caméra, dans sa voie : le sommet du bombement ou le changement de dévers d'une voie à l'autre n'est pas le bord.
#[test]
fn bombement_franchi_depuis_la_camera() {
    let toit = avec_fosse(|x| -0.045 * (x + 1.75).abs(), -1.75, 3.75);
    let devers_par_voie = avec_fosse(
        |x| {
            if x > -1.75 {
                0.01 * x
            } else {
                -0.0175 + 0.095 * (x + 1.75)
            }
        },
        -1.75,
        3.75,
    );
    let plate = avec_fosse(|_| 0.0, -1.75, 3.75);
    let scenes: [&dyn Fn(f64, f64) -> f64; 3] = [&toit, &devers_par_voie, &plate];
    for z in scenes {
        let profil = Scene::depuis_la_camera(z, -1.75, 7.5).calculer(&jusqu_a(14.0));
        assert_eq!(bord(&profil, 0.0, Cote::Gauche), (5.5, OrigineBord::Relief));
        proche(profil.cotes.gauche.chute.unwrap().hauteur, 1.0, 0.05);
    }
    let etroite = avec_fosse(|x| -0.045 * (x + 1.5).abs(), -1.5, 2.5);
    let profil = Scene::depuis_la_camera(&etroite, -1.5, 5.0).calculer(&jusqu_a(14.0));
    assert_eq!(bord(&profil, 0.0, Cote::Gauche).0, 4.0);
}

/// Cas tiré de la D70 (photo 229abfcd-868c-4eca-bfc1-3979ca94d28f) : 12 m réels pour 5 m de largeur type, fossé en V.
#[test]
fn route_bien_plus_large_que_son_type() {
    let z = |x: f64, _| {
        let a = (x + 1.5).abs();
        if a <= 6.0 {
            -0.045 * a
        } else if a <= 6.75 {
            -0.27 - 0.6 * (a - 6.0) / 0.75
        } else {
            -0.27 - (0.6 - (a - 6.75) * 0.5).max(0.0)
        }
    };
    let profil = Scene::depuis_la_camera(&z, -1.5, 5.0).calculer(&jusqu_a(14.0));
    assert_eq!(bord(&profil, 0.0, Cote::Gauche).0, 7.5);
}

#[test]
fn voie_unique_la_rupture_pres_de_l_axe_est_le_bord() {
    let z = |x: f64, _| {
        let a = x.abs();
        if a <= 1.5 {
            0.0
        } else if a <= 3.0 {
            -0.1 * (a - 1.5)
        } else {
            -0.15 - ((a - 3.0) * 0.5).min(1.0)
        }
    };
    let profil = Scene::depuis_la_camera(&z, 0.0, 3.0).calculer(&jusqu_a(14.0));
    assert_eq!(bord(&profil, 0.0, Cote::Gauche).0, 1.5);
}

// ---------------------------------------------------------------------------------------------------------------
// Chaussées séparées
// ---------------------------------------------------------------------------------------------------------------

#[test]
fn separateur_et_bord_exterieur_de_l_autre_chaussee() {
    let au_dela = |x: f64| -0.5 * ((x - 5.5).abs() - 12.0).max(0.0);
    let separateur = |z: &dyn Fn(f64, f64) -> f64| {
        let scene = Scene {
            autre: Some((11.0, 7.0)),
            ..Scene::nouvelle(z)
        };
        let profil = scene.calculer(&jusqu_a(14.0));
        assert_eq!(profil.demi(0.0, Cote::Gauche).unwrap().separateur, None);
        assert_eq!(bord(&profil, 0.0, Cote::Droit).0, 17.5);
        profil.demi(0.0, Cote::Droit).unwrap().separateur.unwrap()
    };
    for hauteur in [0.2, -0.2] {
        let lu = separateur(&|x, _| {
            let dessus = if 4.0 < x && x < 7.0 { hauteur } else { 0.0 };
            dessus + au_dela(x)
        });
        assert_eq!(
            (lu.debut, lu.fin, lu.origine),
            (4.25, 6.75, OrigineSeparateur::Marches)
        );
    }
    // Glissières dos à dos : un pic d'un seul point
    let lu = separateur(&|x, _| if (x - 5.5).abs() < 0.1 { 0.1 } else { 0.0 } + au_dela(x));
    assert_eq!(lu.origine, OrigineSeparateur::Bosse);
    proche(lu.debut, 5.1, 1e-9);
    proche(lu.fin, 5.9, 1e-9);
    let plat = separateur(&|x, _| au_dela(x));
    assert_eq!(
        (plat.debut, plat.fin, plat.origine),
        (4.0, 7.5, OrigineSeparateur::LargeurType)
    );
}

// ---------------------------------------------------------------------------------------------------------------
// Chute et talus
// ---------------------------------------------------------------------------------------------------------------

#[test]
fn pente_du_talus_sans_le_plat_du_haut_ni_du_fond() {
    for (pente, hauteur) in [(0.5, 1.0), (0.2, 1.0), (1.0, 2.0), (0.5, 3.0)] {
        let z = talus_simple(4.0, pente, hauteur);
        let profil = Scene::nouvelle(&z).calculer(&jusqu_a(14.0));
        proche(chute_a_droite(&profil).hauteur, hauteur, 0.01);
        let talus = talus_a_droite(&profil);
        proche(talus.pente.valeur(), pente, 0.02);
        proche(talus.pente.hauteur(), hauteur, 0.05);
        assert_eq!(talus.parties, None);
    }
}

/// D70, photo 7af95369-e007-4f15-b189-a908a82a78c7, côté droit (MNT LiDAR HD, du bord à +24 m) : versant de 55 à 60 %, plus
/// raide vers le bas.
#[test]
fn talus_en_deux_parties() {
    let versant = [
        319.83, 319.83, 319.81, 319.77, 319.76, 319.74, 319.7, 319.65, 319.65, 319.54, 319.47,
        319.37, 319.36, 319.09, 319.09, 318.78, 318.4, 317.77, 317.44, 317.09, 317.09, 316.56,
        316.19, 315.88, 315.2, 315.2, 314.83, 314.55, 314.27, 313.97, 313.4, 313.4, 313.04, 312.5,
        312.23, 311.93, 311.29, 310.13, 310.13, 308.97, 309.02, 309.0, 309.02, 309.05, 309.0,
        309.0, 308.98, 308.96, 309.14,
    ];
    let z = |x: f64, _| {
        let rang = ((x - 4.0) / 0.5).round().max(0.0) as usize;
        versant[rang.min(versant.len() - 1)]
    };
    let profil = Scene::nouvelle(&z).calculer(&jusqu_a(30.0));
    let (chute, talus) = (chute_a_droite(&profil), talus_a_droite(&profil));
    proche(chute.hauteur, 10.9, 0.2);
    assert!(talus.pente.haut.distance < 4.0);
    proche(talus.pente.hauteur(), chute.hauteur, 0.6);
    proche(talus.pente.valeur(), 0.64, 0.04);
    let [haute, basse] = talus.parties.expect("deux parties");
    proche(haute.valeur(), 0.45, 0.1);
    assert!(basse.valeur() > 1.8 * haute.valeur());
    assert_eq!(haute.haut, talus.pente.haut);
    assert_eq!(haute.pied, basse.haut);
    assert_eq!(basse.pied, talus.pente.pied);
}

#[test]
fn le_bruit_ne_coupe_pas_un_talus_en_deux() {
    let bruit = [
        0.04, -0.05, 0.02, -0.03, 0.05, -0.02, 0.0, 0.03, -0.05, 0.04, -0.01, 0.02, -0.04, 0.05,
        -0.03, 0.01, 0.03, -0.02,
    ];
    let z = |x: f64, _| {
        if x <= 4.0 {
            0.0
        } else if x < 16.0 {
            -0.55 * (x - 4.0) + bruit[((x - 4.0) / 0.5) as usize % bruit.len()]
        } else {
            -6.6
        }
    };
    let talus = talus_a_droite(&Scene::nouvelle(&z).calculer(&jusqu_a(30.0)));
    proche(talus.pente.valeur(), 0.55, 0.05);
    assert_eq!(talus.parties, None);
}

#[test]
fn mur_sous_la_route() {
    let z = |x: f64, _| if x > 4.1 { -2.0 } else { 0.0 };
    let profil = Scene::nouvelle(&z).calculer(&jusqu_a(14.0));
    proche(chute_a_droite(&profil).hauteur, 2.0, 1e-9);
    assert_eq!(
        talus_a_droite(&profil).pente.nature(),
        NaturePente::ParoiVerticale
    );
}

#[test]
fn le_terrain_qui_remonte_arrete_la_lecture() {
    let z = |x: f64, _| {
        if x > 5.0 {
            ((x - 5.0) * 0.5).min(1.5)
        } else {
            0.0
        }
    };
    let profil = Scene::nouvelle(&z).calculer(&jusqu_a(14.0));
    assert_eq!(bord(&profil, 0.0, Cote::Droit).0, 5.0);
    assert_eq!(profil.cotes.droit.chute, None);
    assert_eq!(profil.cotes.droit.arret, Some(2.0));
    assert_eq!(profil.demi(0.0, Cote::Droit).unwrap().arret, Some(7.0));
}

#[test]
fn descente_jusqu_au_bout_de_la_distance_examinee() {
    let z = |x: f64, _| -(x - 4.0).max(0.0) * 0.3;
    for (zone, hauteur) in [(14.0, 3.0), (8.0, 1.2)] {
        let chute = chute_a_droite(&Scene::nouvelle(&z).calculer(&jusqu_a(zone)));
        assert!(chute.au_moins);
        proche(chute.hauteur, hauteur, 1e-9);
    }
}

#[test]
fn fosse_peu_profond_sans_chute() {
    let z = |x: f64, _| if 4.0 < x && x < 7.0 { -0.3 } else { 0.0 };
    let profil = Scene::nouvelle(&z).calculer(&jusqu_a(14.0));
    assert_eq!(bord(&profil, 0.0, Cote::Droit).1, OrigineBord::Relief);
    assert_eq!(
        (profil.cotes.droit.chute, profil.cotes.droit.talus),
        (None, None)
    );
}

// ---------------------------------------------------------------------------------------------------------------
// Réglages de l'utilisateur
// ---------------------------------------------------------------------------------------------------------------

/// Écart voulu : sur le site, la chute repartait du point lu le plus proche, tous les 0,5 m, et restait la même.
#[test]
fn la_chute_suit_le_bord_au_centimetre() {
    let z = |x: f64, _| -(x - 3.0).max(0.0) * 0.5;
    let scene = Scene {
        largeur: 6.0,
        ..Scene::nouvelle(&z)
    };
    let (lecture, gauche) = (scene.lecture(), 3.0);
    let terrain = scene.terrain(&lecture);
    for centimetres in 300..=400 {
        let droit = f64::from(centimetres) / 100.0;
        let reglages = Reglages {
            zone: 10.0,
            ..bords_regles(Some(gauche), Some(droit))
        };
        let profil = calculer(
            &lecture,
            &terrain,
            &reglages,
            &scene.route(),
            &Lue::default(),
            None,
        )
        .unwrap();
        assert_eq!(
            bord(&profil, 5.0, Cote::Droit),
            (droit, OrigineBord::Manuel)
        );
        let (chute, etendue) = (chute_a_droite(&profil), 10.0 - (gauche + droit) / 2.0);
        proche(chute.hauteur, 0.5 * etendue, 1e-9);
        proche(chute.distance, etendue, 1e-9);
        let talus = talus_a_droite(&profil).pente;
        proche(talus.valeur(), 0.5, 1e-9);
        proche(
            talus.haut.altitude,
            z(droit + talus.haut.distance, 0.0),
            1e-9,
        );
    }
}

#[test]
fn bords_automatiques_retrouves_sans_relire_le_terrain() {
    let z = talus_simple(6.0, 0.5, 3.0);
    let scene = Scene::nouvelle(&z);
    let lecture = scene.lecture();
    let terrain = scene.terrain(&lecture);
    let route = scene.route();
    let auto = |reglages: &Reglages| {
        calculer(&lecture, &terrain, reglages, &route, &Lue::default(), None).unwrap()
    };
    let avant = auto(&jusqu_a(17.0));
    let regle = auto(&Reglages {
        zone: 17.0,
        ..bords_regles(Some(5.0), Some(8.0))
    });
    assert!(chute_a_droite(&regle).hauteur < chute_a_droite(&avant).hauteur);
    assert_eq!(regle.largeur.unwrap().incertitude, None);
    assert_eq!(auto(&jusqu_a(17.0)), avant);
}

#[test]
fn talus_place_a_la_main() {
    let z = talus_simple(6.0, 0.5, 4.0);
    let scene = Scene::nouvelle(&z);
    let avec = |bord_droit, haut, pied| {
        scene.calculer(&Reglages {
            zone: 17.0,
            bords: ParCote {
                gauche: None,
                droit: bord_droit,
            },
            talus: ParCote {
                gauche: None,
                droit: Some(TalusManuel { haut, pied }),
            },
            ..Reglages::default()
        })
    };
    let auto = scene.calculer(&jusqu_a(17.0));
    let place = avec(None, 0.75, 2.25);
    let talus = talus_a_droite(&place);
    assert!(talus.manuel);
    proche(talus.pente.valeur(), 0.5, 1e-9);
    proche(talus.pente.hauteur(), 0.75, 1e-9);
    assert_eq!(place.cotes.droit.chute, auto.cotes.droit.chute);
    assert_eq!(place.cotes.gauche, auto.cotes.gauche);
    // Le talus suit le bord
    let deplace = talus_a_droite(&avec(Some(7.0), 0.75, 2.25)).pente;
    proche(deplace.haut.altitude, talus.pente.haut.altitude - 0.5, 1e-9);
    // Hors du terrain lu, ou pied plus haut que le haut : le talus calculé reste
    for (haut, pied) in [(1.0, 40.0), (2.0, 1.0)] {
        assert_eq!(
            talus_a_droite(&avec(None, haut, pied)),
            talus_a_droite(&auto)
        );
    }
}

#[test]
fn chute_placee_a_la_main() {
    let z = talus_simple(6.0, 0.5, 4.0);
    let scene = Scene::nouvelle(&z);
    let avec = |depart, arrivee| {
        scene.calculer(&Reglages {
            zone: 17.0,
            chute: ParCote {
                gauche: None,
                droit: Some(ChuteManuelle { depart, arrivee }),
            },
            ..Reglages::default()
        })
    };
    let auto = scene.calculer(&jusqu_a(17.0));
    let place = avec(0.75, 2.25);
    let chute = chute_a_droite(&place);
    assert!(chute.manuel);
    assert!(!chute.au_moins);
    proche(chute.depart, 0.75, 1e-9);
    proche(chute.distance, 2.25, 1e-9);
    proche(chute.hauteur, 0.75, 1e-9);
    assert_eq!(place.cotes.droit.talus, auto.cotes.droit.talus);
    assert_eq!(place.cotes.gauche, auto.cotes.gauche);
    // Arrivée avant ou au même niveau que le départ, ou hors du terrain lu : la chute calculée reste
    for (depart, arrivee) in [(2.0, 1.0), (1.0, 1.0), (8.5, 10.0), (1.0, 40.0)] {
        assert_eq!(
            chute_a_droite(&avec(depart, arrivee)),
            chute_a_droite(&auto)
        );
    }
}

#[test]
fn coupes_retirees_du_calcul() {
    // Coupes à ±10 m : dévers de 6 % et fossé de 2 m ; ailleurs 2 % et 1 m
    let z = |x: f64, y: f64| {
        let (devers, fosse) = if y.abs() >= 9.0 {
            (0.06, 2.0)
        } else {
            (0.02, 1.0)
        };
        if x.abs() <= 4.0 {
            -devers * x
        } else {
            -devers * 4.0_f64.copysign(x) - ((x.abs() - 4.0) * 0.5).min(fosse)
        }
    };
    let scene = Scene::nouvelle(&z);
    let toutes = scene.calculer(&jusqu_a(14.0));
    proche(chute_a_droite(&toutes).hauteur, 2.0, 0.05);
    assert_eq!(toutes.devers, Some(Devers::Indetermine));
    for (coupes, nombre) in [([false, true, true, true, false], 6), ([false; 5], 2)] {
        let profil = scene.calculer(&Reglages {
            coupes,
            ..jusqu_a(14.0)
        });
        assert_eq!(profil.travers.len(), nombre);
        proche(chute_a_droite(&profil).hauteur, 1.0, 0.05);
        let Some(Devers::Unique(pente)) = profil.devers else {
            panic!("dévers attendu");
        };
        proche(pente, 2.0, 0.1);
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Lecture du terrain
// ---------------------------------------------------------------------------------------------------------------

/// Écart voulu : au-delà du bout de la route, les travers se superposaient et comptaient plusieurs fois.
#[test]
fn pas_de_travers_au_dela_du_bout_de_la_route() {
    let scene = Scene {
        fin: 6.0,
        ..Scene::nouvelle(&|_, _| 0.0)
    };
    let devant: Vec<f64> = scene.lecture().travers.iter().map(|t| t.le_long).collect();
    assert_eq!(devant, [-10.0, -10.0, -5.0, -5.0, 0.0, 0.0, 5.0, 5.0]);
}

/// À hauteur égale, la chute est celle du travers le plus proche de la photo.
#[test]
fn chute_egale_partout_lue_sur_la_photo() {
    let z = talus_simple(4.0, 0.5, 1.0);
    let profil = Scene::nouvelle(&z).calculer(&jusqu_a(14.0));
    assert_eq!(chute_a_droite(&profil).le_long, 0.0);
    assert_eq!(talus_a_droite(&profil).le_long, 0.0);
}

#[test]
fn rge_alti_seulement_si_le_lidar_hd_manque_dans_la_distance_examinee() {
    let z = talus_simple(4.0, 0.5, 1.0);
    let scene = Scene::nouvelle(&z);
    let lecture = scene.lecture();
    let complet = scene.terrain(&lecture).lidar_hd;
    let manquant = lecture
        .points()
        .iter()
        .zip(&complet)
        .map(|(p, z)| z.filter(|_| p.est < 25.0))
        .collect();
    let terrain = Terrain {
        lidar_hd: manquant,
        rge_alti: Some(complet),
    };
    let route = scene.route();
    let calcul = |zone| {
        calculer(
            &lecture,
            &terrain,
            &jusqu_a(zone),
            &route,
            &Lue::default(),
            None,
        )
        .unwrap()
    };
    let proche_de_la_route = calcul(10.0);
    assert_eq!(proche_de_la_route.source, SourceSol::LidarHd);
    assert!(proche_de_la_route.devers.is_some());
    proche(proche_de_la_route.incertitude_hauteur, 0.23, 0.005);
    let loin = calcul(30.0);
    assert_eq!((loin.source, loin.devers), (SourceSol::RgeAlti, None));
    proche(loin.incertitude_hauteur, 0.85, 0.005);
}

#[test]
fn sans_altitude_pas_de_profil() {
    let scene = Scene::nouvelle(&|_, _| 0.0);
    let route = scene.route();
    let lecture = scene.lecture();
    for lidar_hd in [vec![None; lecture.points().len()], Vec::new()] {
        let terrain = Terrain {
            lidar_hd,
            rge_alti: None,
        };
        assert_eq!(
            calculer(
                &lecture,
                &terrain,
                &Reglages::default(),
                &route,
                &Lue::default(),
                None,
            ),
            None
        );
    }
}

#[test]
fn chute_et_talus_manuels_au_dela_de_la_zone_restent_actifs() {
    let sol = talus_simple(6.0, 0.5, 4.0);
    let scene = Scene::nouvelle(&sol);
    let route = scene.route();
    let lecture = scene.lecture();
    let terrain = scene.terrain(&lecture);
    let reglages = Reglages {
        zone: 10.0,
        chute: ParCote {
            gauche: None,
            droit: Some(ChuteManuelle {
                depart: 0.5,
                arrivee: 9.0,
            }),
        },
        talus: ParCote {
            gauche: None,
            droit: Some(TalusManuel {
                haut: 0.5,
                pied: 9.0,
            }),
        },
        ..Reglages::default()
    };
    let profil = calculer(&lecture, &terrain, &reglages, &route, &Lue::default(), None)
        .expect("profil calculé");
    let chute = profil.cotes.droit.chute.expect("chute droite");
    assert!(chute.manuel);
    proche(chute.distance, 9.0, 1e-6);
    let talus = profil.cotes.droit.talus.expect("talus droit");
    assert!(talus.manuel);
    proche(talus.pente.pied.distance, 9.0, 1e-6);
}

// ---------------------------------------------------------------------------------------------------------------
// Tablier lu dans le nuage
// ---------------------------------------------------------------------------------------------------------------

/// Accotements au bout d'une route de 10 m, et sous un pont de 8 m le fond franchi, 10 m plus bas.
fn route_large_et_fond_franchi(x: f64, le_long: f64) -> f64 {
    if le_long.abs() <= 4.0 {
        -10.0 + 0.05 * x
    } else {
        talus_simple(5.0, 0.5, 1.0)(x, le_long)
    }
}

/// Tablier de 8 m de long : chaussée penchée de 2 % vers la droite, bordures de 12 cm à 3 m de l'axe, trottoirs jusqu'à
/// 4,2 m ; il monte de 3 % dans le sens de la photo, de `niveau` à l'origine.
fn tablier_a_bordures(niveau: f64) -> impl Fn(f64, f64) -> Option<f64> {
    move |x, le_long| {
        let bordure = if x.abs() > 3.1 { 0.12 } else { 0.0 };
        (le_long.abs() <= 4.0 && x.abs() <= 4.2)
            .then_some(niveau - 0.02 * x + 0.03 * le_long + bordure)
    }
}

/// Le tablier du nuage donne son altitude, ses bords et son dévers, là où le terrain n'a que le fond franchi.
#[test]
fn le_nuage_donne_les_bords_et_le_devers_du_tablier() {
    let nuage = tablier_a_bordures(0.2);
    let scene = Scene {
        sur_un_pont: true,
        pont: Some((-4.0, 4.0)),
        nuage: Some(&nuage),
        ..Scene::nouvelle(&route_large_et_fond_franchi)
    };
    let profil = scene.calculer(&jusqu_a(14.0));
    for cote in Cote::TOUS {
        assert_eq!(bord(&profil, 0.0, cote), (3.0, OrigineBord::Tablier));
        // À terre, chacun garde le bord de son terrain
        assert_eq!(bord(&profil, 10.0, cote), (5.0, OrigineBord::Relief));
        assert_eq!(*profil.cotes.du(cote), ResultatCote::default());
    }
    let largeur = profil.largeur.expect("deux bords");
    assert_eq!(largeur.valeur, 6.0);
    assert!(largeur.incertitude.is_some());
    match profil.devers {
        Some(Devers::Unique(pente)) => proche(pente, 2.0, 0.1),
        autre => panic!("dévers {autre:?}"),
    }
    let droit = profil.demi(0.0, Cote::Droit).expect("travers lu");
    proche(droit.tablier.expect("tablier posé"), 0.2, 0.01);
    proche(droit.surface.last().expect("surface lue").0, 4.0, 1e-9);
    let long = profil.en_long.as_ref().expect("profil en long");
    let tablier = long.ouvrages[0].tablier.as_ref().expect("tablier posé");
    assert_eq!(tablier.source, SourceTablier::Nuage);
}

/// Sans bordure, la chaussée va jusqu'au bout du tablier.
#[test]
fn sans_bordure_le_bord_est_la_fin_du_tablier() {
    let nuage = |x: f64, le_long: f64| (le_long.abs() <= 4.0 && x.abs() <= 3.6).then_some(0.0);
    let profil = Scene {
        sur_un_pont: true,
        pont: Some((-4.0, 4.0)),
        nuage: Some(&nuage),
        ..Scene::nouvelle(&route_large_et_fond_franchi)
    }
    .calculer(&jusqu_a(14.0));
    for cote in Cote::TOUS {
        assert_eq!(bord(&profil, 0.0, cote), (3.5, OrigineBord::Tablier));
    }
}

/// Un travers du pont que le nuage ne couvre pas prend la largeur du reste du tablier, pas celle de l'accotement.
#[test]
fn un_travers_non_lu_prend_la_largeur_du_tablier() {
    let z = |x: f64, le_long: f64| route_large_et_fond_franchi(x, le_long * 4.0 / 7.0);
    let nuage = |x: f64, le_long: f64| {
        let bordure = if x.abs() > 3.1 { 0.12 } else { 0.0 };
        ((-7.0..=-1.0).contains(&le_long) && x.abs() <= 4.2).then_some(bordure)
    };
    let profil = Scene {
        sur_un_pont: true,
        pont: Some((-7.0, 7.0)),
        nuage: Some(&nuage),
        ..Scene::nouvelle(&z)
    }
    .calculer(&jusqu_a(14.0));
    for cote in Cote::TOUS {
        assert_eq!(bord(&profil, -5.0, cote), (3.0, OrigineBord::Tablier));
        assert_eq!(bord(&profil, 5.0, cote), (3.0, OrigineBord::Voisins));
    }
}

/// Pont de biais : un travers lu d'un seul côté prend la largeur des autres et n'entre pas dans le dévers.
#[test]
fn un_travers_lu_d_un_seul_cote_ne_fausse_pas_le_devers() {
    let z = |x: f64, le_long: f64| route_large_et_fond_franchi(x, le_long * 4.0 / 12.0);
    // En toit de 2 % ; le côté gauche ne commence qu'à 4 m derrière la photo
    let nuage = |x: f64, le_long: f64| {
        let dessus = le_long.abs() <= 12.0 && x.abs() <= 3.1 && (x > -0.1 || le_long >= -4.0);
        dessus.then_some(-0.02 * x.abs())
    };
    let scene = Scene {
        sur_un_pont: true,
        pont: Some((-12.0, 12.0)),
        nuage: Some(&nuage),
        ..Scene::nouvelle(&z)
    };
    let profil = scene.calculer(&jusqu_a(14.0));
    assert_eq!(
        bord(&profil, 0.0, Cote::Gauche),
        (3.0, OrigineBord::Tablier)
    );
    assert_eq!(
        bord(&profil, -10.0, Cote::Gauche),
        (3.0, OrigineBord::Voisins)
    );
    match profil.devers {
        Some(Devers::Toit(pente)) => proche(pente, 2.0, 0.1),
        autre => panic!("dévers {autre:?}"),
    }
}

/// Un pont qui passe 6 m au-dessus n'est pas le tablier de la photo.
#[test]
fn le_pont_qui_passe_au_dessus_est_ecarte() {
    let nuage = tablier_a_bordures(6.0);
    let profil = Scene {
        sur_un_pont: true,
        pont: Some((-4.0, 4.0)),
        nuage: Some(&nuage),
        ..Scene::nouvelle(&route_large_et_fond_franchi)
    }
    .calculer(&jusqu_a(14.0));
    let droit = profil.demi(0.0, Cote::Droit).expect("travers lu");
    proche(droit.tablier.expect("tablier posé"), 0.0, 1e-9);
    assert!(droit.surface.is_empty());
    assert_ne!(droit.bord.origine, OrigineBord::Tablier);
}

/// Un muret dans le fond franchi n'est pas le séparateur des chaussées du pont.
#[test]
fn le_fond_franchi_ne_donne_pas_de_separateur() {
    let z = |x: f64, le_long: f64| {
        let muret = if (4.9..=5.1).contains(&x) { 0.5 } else { 0.0 };
        if le_long.abs() <= 7.0 {
            muret - 10.0
        } else {
            0.0
        }
    };
    let profil = Scene {
        sur_un_pont: true,
        pont: Some((-9.0, 9.0)),
        autre: Some((10.0, 7.0)),
        largeur: 7.0,
        ..Scene::nouvelle(&z)
    }
    .calculer(&jusqu_a(20.0));
    let droit = profil.demi(0.0, Cote::Droit).expect("travers lu");
    assert!(droit.tablier.is_some());
    let separateur = droit.separateur.expect("séparateur type");
    assert_eq!(separateur.origine, OrigineSeparateur::LargeurType);
}
