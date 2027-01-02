// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Essais hors écran du marquage peint (`peinture.wgsl`), sautés sans adaptateur graphique : un panorama de synthèse, une
//! route plate et la ligne de référence à droite de la caméra.

use std::f64::consts::{PI, TAU};
use std::sync::Arc;

use coeur::dessus::contour::{CLIO_5_BLANCHE, Contour};
use coeur::dessus::pose::PoseDessus;
use coeur::hauteur::Direction;
use coeur::repere::PointLocal;
use coeur::simulation::effacement::{Copie, Effacement, Gomme, Terrain, effacer};
use coeur::simulation::lignes::TypeLigne;
use coeur::simulation::masque::{Masquage, Masque};
use coeur::simulation::milieu::Milieu;
use coeur::simulation::objets::{
    Aplat, BandeCyclable, Ligne, Marque, Motif, Objet, ObjetPose, Teinte,
};
use coeur::simulation::peinture::Peinture;
use coeur::simulation::reference::Reference;
use coeur::simulation::sol::SolSimulation;
use coeur::vue::Vue;
use eframe::egui::{Color32, ColorImage, Pos2, Rect, vec2};
use eframe::egui_wgpu::wgpu;

use super::rendu::SimulationAPoser;
use super::source::{angle_d_un_texel, lecteur};
use crate::dessus::vue_dessus::EtatCalage;
use crate::mesures::dessin_hauteur::Cadre;
use crate::mesures::mesure_largeur::essais::{fiche, posee};
use crate::photo::panorama::FORMAT_TEXTURE;
use crate::photo::rendu_photo::hors_ecran::{image, lire_image, peripherique, peripherique_gl};
use crate::photo::rendu_photo::{Envoi, Image, Parametres, ProjectionImage, RenduPhoto};
use crate::photo::table_couches::ENTREES_MAX;

const SANS_TABLE: [i32; ENTREES_MAX] = [-1; ENTREES_MAX];
const PETITE: [u32; 2] = [640, 360];
/// Bord de chaussée (m à droite).
const BORD: f64 = 3.0;
const ENROBE: u8 = 100;
/// Distance (m) du bord opposé supposé.
const BORD_OPPOSE: f64 = 6.0;

mod panneaux;
mod tampons;
mod volet;

type Peripherique = (wgpu::Device, wgpu::Queue);

fn peripherique_ou_arret() -> Option<Peripherique> {
    let peripherique = peripherique();
    if peripherique.is_none() {
        println!("aucun adaptateur graphique : essai de rendu non exécuté");
    }
    peripherique
}

/// Caméra de niveau à 2 m, et la route : `devant` m et `droite` m dans le sens du cap.
struct Route {
    sol: SolSimulation,
    pose: PoseDessus,
    reference: Reference,
}

impl Route {
    fn nouvelle() -> Self {
        let pose = posee(&fiche("a", 0.0), 2.0, EtatCalage::Calee).pose;
        let points = [-20.0, 100.0].map(|devant| point(pose.cap, devant, BORD));
        Self {
            sol: SolSimulation::nouveau(pose, None),
            reference: Reference::nouvelle(&points, pose.cap).expect("référence"),
            pose,
        }
    }

    fn poser(&self, objets: &[Objet]) -> Arc<Peinture> {
        let poses: Vec<ObjetPose> = objets
            .iter()
            .map(|&objet| ObjetPose {
                objet,
                visible: true,
                gardees: Default::default(),
            })
            .collect();
        let milieu = Milieu::nouveau(&self.reference, None, -BORD_OPPOSE, &poses, 5.0);
        let peinture = Peinture::nouvelle(
            &self.sol,
            &self.reference,
            &milieu,
            &poses,
            5.0,
            60.0,
            Default::default(),
        );
        Arc::new(peinture)
    }

    /// Panorama dont chaque point du sol a la couleur `couleur(devant, droite, x, y)` ; le ciel est uni.
    fn panorama(&self, couleur: impl Fn(f64, f64, u32, u32) -> [u8; 3]) -> Arc<Image> {
        let (sin, cos) = self.pose.cap.to_radians().sin_cos();
        image(2048, 1024, |x, y| {
            let lacet = (f64::from(x) + 0.5) / 2048.0 * TAU - PI;
            let elevation = PI / 2.0 - (f64::from(y) + 0.5) / 1024.0 * PI;
            let direction = Direction {
                cap: (self.pose.cap + lacet.to_degrees()).rem_euclid(360.0),
                elevation: elevation.to_degrees(),
            };
            match self.sol.point_de_la_direction(direction) {
                Some(p) => couleur(p.nord * cos + p.est * sin, p.est * cos - p.nord * sin, x, y),
                None => [170, 190, 215],
            }
        })
    }

    /// Place à l'écran du point du sol, comme les tracés de la visionneuse.
    fn a_l_ecran(&self, parametres: &Parametres, devant: f64, droite: f64) -> Pos2 {
        let [largeur, hauteur] = parametres.taille_pixels;
        let cadre = Cadre {
            cap_mesure: self.pose.cap,
            vue: parametres.vue,
            zone: Rect::from_min_size(Pos2::ZERO, vec2(largeur, hauteur)),
            rapport: parametres.rapport,
        };
        let p = point(self.pose.cap, devant, droite);
        let direction = self.sol.direction_du_point(p).expect("direction");
        cadre.vers_ecran(direction).expect("à l'écran")
    }
}

fn point(cap: f64, devant: f64, droite: f64) -> PointLocal {
    let (sin, cos) = cap.to_radians().sin_cos();
    PointLocal {
        est: devant * sin + droite * cos,
        nord: devant * cos - droite * sin,
    }
}

fn parametres([largeur, hauteur]: [u32; 2]) -> Parametres {
    Parametres {
        vue: Vue {
            lacet: 0.0,
            tangage: -0.2,
            champ_vertical: 70.0_f64.to_radians(),
            roulis: 0.0,
        },
        rapport: f64::from(largeur) / f64::from(hauteur),
        decentrage: [0.0, 0.0],
        taille_pixels: [largeur as f32, hauteur as f32],
        projection: ProjectionImage::Equirectangulaire,
        fond: [0.2, 0.2, 0.2],
        reglage: [1.0, 1.0],
        vehicule_masque: false,
    }
}

/// La photo seule, puis repeinte : les pixels de la visionneuse.
struct Banc {
    peripherique: Peripherique,
    rendu: RenduPhoto,
    taille: [u32; 2],
}

impl Banc {
    fn nouveau(photo: Arc<Image>, taille: [u32; 2]) -> Option<Self> {
        Self::sur(peripherique_ou_arret()?, photo, taille)
    }

    fn sur(peripherique: Peripherique, photo: Arc<Image>, taille: [u32; 2]) -> Option<Self> {
        let (device, queue) = &peripherique;
        let mut rendu = RenduPhoto::new(device, FORMAT_TEXTURE);
        let envois = vec![
            Envoi::NouvellePhoto {
                grille: None,
                couches: 0,
            },
            Envoi::Base(photo),
        ];
        rendu.preparer_principale(
            device,
            queue,
            envois,
            &parametres(taille),
            &SANS_TABLE,
            taille,
        );
        Some(Self {
            peripherique,
            rendu,
            taille,
        })
    }

    fn masquer_le_vehicule(&mut self) {
        self.rendu.masque_suppose = true;
        // Le prochain dessin doit être refait
        let (device, queue) = &self.peripherique;
        self.rendu.definir_la_simulation(device, queue, None);
    }

    fn dessiner(&mut self, peinture: Option<SimulationAPoser>) -> Vec<[u8; 4]> {
        let (device, queue) = &self.peripherique;
        self.rendu.definir_la_simulation(device, queue, peinture);
        let parametres = Parametres {
            vehicule_masque: self.rendu.masque_suppose,
            ..parametres(self.taille)
        };
        self.rendu.preparer_principale(
            device,
            queue,
            Vec::new(),
            &parametres,
            &SANS_TABLE,
            self.taille,
        );
        lire_image(device, queue, self.taille, |passe| {
            self.rendu.recopier(passe);
        })
    }
}

fn peinture(maillage: &Arc<Peinture>, usure: f32, eclaircissement: f32) -> SimulationAPoser {
    SimulationAPoser {
        pieces: Vec::new(),
        effacements_sous_le_vehicule: None,
        tampons: None,
        effacements: None,
        peinture: Some(Arc::clone(maillage)),
        panneaux: None,
        importes: Arc::default(),
        force_des_ombres: 0.5,
        luminosite_des_panneaux: 1.0,
        masques: None,
        enrobe: [f32::from(ENROBE) / 255.0; 3],
        usure,
        eclaircissement,
        vehicule: None,
        volet: None,
    }
}

/// Rouge du pixel sous la position `place` d'une image de [`PETITE`].
fn rouge(pixels: &[[u8; 4]], place: Pos2) -> u8 {
    pixels[place.y as usize * PETITE[0] as usize + place.x as usize][0]
}

fn continue_devant(largeur_u: f64) -> Objet {
    Objet::Ligne(Ligne {
        type_ligne: TypeLigne::Continue,
        largeur_u,
        decalage: -BORD,
        ..Ligne::default()
    })
}

#[test]
fn sans_objet_la_photo_est_intacte_et_une_ligne_est_a_sa_place() {
    let route = Route::nouvelle();
    let Some(mut banc) = Banc::nouveau(route.panorama(|_, _, _, _| [ENROBE; 3]), PETITE) else {
        return;
    };
    let nue = banc.dessiner(None);
    let ligne = route.poser(&[continue_devant(3.0)]);
    let peinte = banc.dessiner(Some(peinture(&ligne, 0.0, 0.25)));
    let vue = parametres(PETITE);
    let axe = route.a_l_ecran(&vue, 10.0, 0.0);
    assert!(rouge(&peinte, axe) > ENROBE + 80, "{}", rouge(&peinte, axe));
    for droite in [-0.5, 0.5] {
        let a_cote = route.a_l_ecran(&vue, 10.0, droite);
        assert_eq!(rouge(&peinte, a_cote), rouge(&nue, a_cote), "{droite}");
    }
    assert!(banc.dessiner(None) == nue, "la photo d'origine revient");
}

#[test]
fn sans_simulation_les_pipelines_restent_et_les_copies_sont_rendues() {
    let route = Route::nouvelle();
    let Some(mut banc) = Banc::nouveau(route.panorama(|_, _, _, _| [ENROBE; 3]), PETITE) else {
        return;
    };
    let ligne = route.poser(&[continue_devant(3.0)]);
    let pose = || Some(peinture(&ligne, 0.0, 0.25));
    let peinte = banc.dessiner(pose());
    assert_eq!(banc.rendu.etat_de_la_simulation(), (true, true));
    banc.dessiner(None);
    assert_eq!(banc.rendu.etat_de_la_simulation(), (true, false));
    assert!(banc.dessiner(pose()) == peinte, "même image au retour");
}

#[test]
fn un_aplat_vert_colore_l_enrobe_et_la_ligne_posee_avant_lui_reste_blanche() {
    let route = Route::nouvelle();
    let Some(mut banc) = Banc::nouveau(route.panorama(|_, _, _, _| [ENROBE; 3]), PETITE) else {
        return;
    };
    let aplat = Objet::Aplat(Aplat {
        teinte: Teinte::Vert,
        largeur: 2.0,
        decalage: -BORD,
        ..Aplat::default()
    });
    let maillage = route.poser(&[continue_devant(3.0), aplat]);
    let pixels = banc.dessiner(Some(peinture(&maillage, 0.0, 0.25)));
    let vue = parametres(PETITE);
    let lire = |droite: f64| {
        let place = route.a_l_ecran(&vue, 8.0, droite);
        pixels[place.y as usize * PETITE[0] as usize + place.x as usize]
    };
    let [r, v, b, _] = lire(0.6);
    assert!(v > r + 25 && v > b + 20, "{r} {v} {b}");
    let [r, v, b, _] = lire(0.0);
    assert!(r > ENROBE + 80, "{r}");
    assert!(r.abs_diff(v) <= 8 && r.abs_diff(b) <= 10, "{r} {v} {b}");
    let dehors = lire(1.4);
    assert!(dehors[1].abs_diff(ENROBE) <= 2, "{dehors:?}");
}

#[test]
fn une_t3_a_des_pleins_et_des_vides() {
    let route = Route::nouvelle();
    let Some(mut banc) = Banc::nouveau(route.panorama(|_, _, _, _| [ENROBE; 3]), PETITE) else {
        return;
    };
    let t3 = route.poser(&[Objet::Ligne(Ligne {
        type_ligne: TypeLigne::T3,
        decalage: -BORD,
        ..Ligne::default()
    })]);
    let pixels = banc.dessiner(Some(peinture(&t3, 0.0, 0.25)));
    let vue = parametres(PETITE);
    let plein = rouge(&pixels, route.a_l_ecran(&vue, 10.0, 0.0));
    let vide = rouge(&pixels, route.a_l_ecran(&vue, 8.0, 0.0));
    assert!(plein > ENROBE + 80, "{plein}");
    assert!(vide.abs_diff(ENROBE) <= 2, "{vide}");
}

#[test]
fn l_ombre_traverse_la_peinture_et_s_eclaircit() {
    let route = Route::nouvelle();
    let ombre = route.panorama(|devant, _, _, _| [if devant > 12.0 { 50 } else { ENROBE }; 3]);
    let Some(mut banc) = Banc::nouveau(ombre, PETITE) else {
        return;
    };
    let ligne = route.poser(&[continue_devant(5.0)]);
    let vue = parametres(PETITE);
    let [soleil, a_l_ombre] = [10.0, 15.0].map(|d| route.a_l_ecran(&vue, d, 0.0));
    let sombre = banc.dessiner(Some(peinture(&ligne, 0.0, 0.0)));
    assert!(rouge(&sombre, a_l_ombre) + 40 < rouge(&sombre, soleil));
    let claire = banc.dessiner(Some(peinture(&ligne, 0.0, 1.0)));
    assert!(rouge(&claire, a_l_ombre) > rouge(&sombre, a_l_ombre) + 40);
}

#[test]
fn la_fleche_a_gauche_se_lit_dans_son_sens_et_retournee() {
    let route = Route::nouvelle();
    let Some(mut banc) = Banc::nouveau(route.panorama(|_, _, _, _| [ENROBE; 3]), PETITE) else {
        return;
    };
    let vue = parametres(PETITE);
    // La tête est à 3 m du début dans le sens de lecture : à 11 m à l'endroit, à 9 m retournée.
    for (retournee, devant, cote) in [(false, 11.0, -1.0), (true, 9.0, 1.0)] {
        let fleche = route.poser(&[Objet::Marque(Marque {
            motif: Motif::FlecheGauche,
            decalage: -BORD,
            abscisse: 10.0,
            retournee,
        })]);
        let pixels = banc.dessiner(Some(peinture(&fleche, 0.0, 0.25)));
        let tete = rouge(&pixels, route.a_l_ecran(&vue, devant, 0.32 * cote));
        let autre = rouge(&pixels, route.a_l_ecran(&vue, devant, -0.32 * cote));
        assert!(
            tete > ENROBE + 60 && autre.abs_diff(ENROBE) <= 10,
            "{retournee} : {tete} {autre}"
        );
    }
}

#[test]
fn l_usure_ternit_la_peinture() {
    let route = Route::nouvelle();
    let Some(mut banc) = Banc::nouveau(route.panorama(|_, _, _, _| [ENROBE; 3]), PETITE) else {
        return;
    };
    let ligne = route.poser(&[continue_devant(5.0)]);
    let vue = parametres(PETITE);
    let [neuve, usee] = [0.0, 1.0].map(|usure| {
        let pixels = banc.dessiner(Some(peinture(&ligne, usure, 0.25)));
        (6..30)
            .map(|k| {
                u32::from(rouge(
                    &pixels,
                    route.a_l_ecran(&vue, f64::from(k) * 0.5, 0.0),
                ))
            })
            .sum::<u32>()
    });
    assert!(usee + 200 < neuve, "{usee} {neuve}");
}

#[test]
fn les_trois_couches_se_dessinent_aussi_en_opengl() {
    let route = Route::nouvelle();
    let Some(peripherique) = peripherique_gl() else {
        println!("aucun adaptateur OpenGL : essai de rendu non exécuté");
        return;
    };
    let photo = avec_une_ancienne_ligne(&route);
    let mut banc = Banc::sur(peripherique, Arc::clone(&photo), PETITE).expect("banc");
    let ligne = route.poser(&[continue_devant(2.0)]);
    let masque = masque_autour_de(&route, 14.0);
    let pose = couches(Some(gomme(&route, &photo)), Some(ligne), Some(masque));
    let nue = banc.dessiner(None);
    let pixels = banc.dessiner(Some(pose));
    let vue = parametres(PETITE);
    assert!(rouge(&pixels, route.a_l_ecran(&vue, 8.0, 0.0)) > ENROBE + 80);
    let a_cote = rouge(&pixels, route.a_l_ecran(&vue, 8.0, 0.12));
    assert!(a_cote.abs_diff(ENROBE) <= 3, "{a_cote}");
    let masque = route.a_l_ecran(&vue, 14.0, 0.0);
    assert_eq!(rouge(&pixels, masque), rouge(&nue, masque));
}

/// Masque de 2 m sur 4 m autour du sol droit devant, à `devant` m.
fn masque_autour_de(route: &Route, devant: f64) -> Arc<Masquage> {
    let coins = [(-1.0, -2.0), (1.0, -2.0), (1.0, 2.0), (-1.0, 2.0)];
    let points = coins.map(|(droite, long)| {
        let p = point(route.pose.cap, devant + long, droite);
        route.sol.direction_du_point(p).expect("direction")
    });
    let masque = Masque {
        points: points.to_vec(),
        visible: true,
    };
    Arc::new(Masquage::nouveau(&[masque], route.pose.cap))
}

/// Gris d'enrobé avec un grain léger.
fn grain(x: u32, y: u32) -> [u8; 3] {
    let hasard = x.wrapping_mul(73_856_093) ^ y.wrapping_mul(19_349_663);
    let v = 92 + ((hasard >> 7) % 17) as u8;
    [v, v, v]
}

/// L'effacement de la ligne droite devant la caméra, de 4 à 25 m, calculé sur `photo`.
fn gomme(route: &Route, photo: &Image) -> Arc<Gomme> {
    gomme_copiee(route, photo, Copie::Auto)
}

fn gomme_copiee(route: &Route, photo: &Image, copie: Copie) -> Arc<Gomme> {
    let points = [4.0, 25.0].map(|devant| {
        let p = point(route.pose.cap, devant, 0.0);
        route.sol.direction_du_point(p).expect("direction")
    });
    let effacement = Effacement {
        points: points.to_vec(),
        largeur: 0.4,
        copie,
        ..Effacement::default()
    };
    let lire = lecteur(Some(photo), &route.sol, Contour::Ellipse);
    let terrain = Terrain {
        sol: &route.sol,
        reference: &route.reference,
        ecart: None,
        distance_fiable: 60.0,
        texel: angle_d_un_texel(Some(photo)),
        lire: &lire,
    };
    let mut gomme = Gomme::default();
    let compte = effacer(&terrain, &effacement, &mut gomme);
    assert!(!compte.sans_source && !gomme.indices.is_empty());
    Arc::new(gomme)
}

fn couches(
    effacements: Option<Arc<Gomme>>,
    peinte: Option<Arc<Peinture>>,
    masques: Option<Arc<Masquage>>,
) -> SimulationAPoser {
    let base = peinture(&Arc::default(), 0.0, 0.25);
    SimulationAPoser {
        effacements,
        peinture: peinte,
        masques,
        ..base
    }
}

/// Route à l'enrobé uni et à la ligne blanche de 15 cm droit devant.
fn avec_une_ancienne_ligne(route: &Route) -> Arc<Image> {
    route.panorama(|_, droite, _, _| {
        if droite.abs() < 0.075 {
            [230; 3]
        } else {
            [ENROBE; 3]
        }
    })
}

#[test]
fn une_ancienne_ligne_effacee_rend_l_enrobe() {
    let route = Route::nouvelle();
    let photo = avec_une_ancienne_ligne(&route);
    let Some(mut banc) = Banc::nouveau(Arc::clone(&photo), PETITE) else {
        return;
    };
    let nue = banc.dessiner(None);
    let efface = banc.dessiner(Some(couches(Some(gomme(&route, &photo)), None, None)));
    let vue = parametres(PETITE);
    for devant in [6.0, 9.0, 14.0, 20.0] {
        let axe = route.a_l_ecran(&vue, devant, 0.0);
        assert!(rouge(&nue, axe) > ENROBE + 50, "{devant}");
        let reste = rouge(&efface, axe);
        assert!(reste.abs_diff(ENROBE) <= 3, "{devant} : {reste}");
    }
}

#[test]
fn la_peinture_se_pose_sur_la_ligne_effacee() {
    let route = Route::nouvelle();
    let photo = avec_une_ancienne_ligne(&route);
    let Some(mut banc) = Banc::nouveau(Arc::clone(&photo), PETITE) else {
        return;
    };
    let nouvelle = route.poser(&[continue_devant(2.0)]);
    let pose = couches(Some(gomme(&route, &photo)), Some(nouvelle), None);
    let pixels = banc.dessiner(Some(pose));
    let vue = parametres(PETITE);
    assert!(rouge(&pixels, route.a_l_ecran(&vue, 8.0, 0.0)) > ENROBE + 80);
    let a_cote = rouge(&pixels, route.a_l_ecran(&vue, 8.0, 0.12));
    assert!(a_cote.abs_diff(ENROBE) <= 3, "{a_cote}");
}

#[test]
fn un_masque_rend_la_photo_au_bit_pres() {
    let route = Route::nouvelle();
    let photo = route.panorama(|_, _, x, y| grain(x, y));
    let Some(mut banc) = Banc::nouveau(photo, PETITE) else {
        return;
    };
    let nue = banc.dessiner(None);
    let ligne = route.poser(&[continue_devant(5.0)]);
    let masquage = masque_autour_de(&route, 10.0);
    let peinte = banc.dessiner(Some(couches(None, Some(Arc::clone(&ligne)), None)));
    let masquee = banc.dessiner(Some(couches(None, Some(ligne), Some(masquage))));
    let vue = parametres(PETITE);
    let [dedans, dehors] = [10.0, 6.0].map(|devant| route.a_l_ecran(&vue, devant, 0.0));
    let rang = |p: Pos2| p.y as usize * PETITE[0] as usize + p.x as usize;
    assert_ne!(peinte[rang(dedans)], nue[rang(dedans)]);
    assert_eq!(masquee[rang(dedans)], nue[rang(dedans)]);
    assert_eq!(masquee[rang(dehors)], peinte[rang(dehors)]);
}

#[test]
fn la_peinture_est_coupee_par_le_vehicule_visible_pas_par_le_vehicule_masque() {
    let route = Route::nouvelle();
    let Some(mut banc) = Banc::nouveau(route.panorama(|_, _, _, _| [ENROBE; 3]), PETITE) else {
        return;
    };
    let ligne = route.poser(&[continue_devant(5.0)]);
    let pose = || SimulationAPoser {
        vehicule: Contour::Releve(&CLIO_5_BLANCHE).pour_le_shader(),
        volet: None,
        ..couches(None, Some(Arc::clone(&ligne)), None)
    };
    let vue = parametres(PETITE);
    // À 3 m le sol est sous le capot, à 8 m au-dessus
    let [sous, loin] = [3.0, 8.0].map(|devant| route.a_l_ecran(&vue, devant, 0.0));
    let visible = banc.dessiner(Some(pose()));
    assert!(rouge(&visible, sous).abs_diff(ENROBE) <= 1);
    assert!(rouge(&visible, loin) > ENROBE + 80);
    banc.masquer_le_vehicule();
    let masque = banc.dessiner(Some(pose()));
    assert!(rouge(&masque, sous) > ENROBE + 80);
}

#[test]
fn sans_rien_de_visible_l_image_est_la_photo() {
    let route = Route::nouvelle();
    let photo = route.panorama(|_, _, x, y| grain(x, y));
    let Some(mut banc) = Banc::nouveau(photo, PETITE) else {
        return;
    };
    let nue = banc.dessiner(None);
    assert!(banc.dessiner(Some(couches(None, None, None))) == nue);
}

#[test]
#[ignore = "écrit une image à regarder"]
fn planche_de_la_peinture() {
    let route = Route::nouvelle();
    let taille = [1600, 900];
    let photo = route.panorama(|_, droite, x, y| {
        if droite > BORD {
            [110, 120, 80]
        } else {
            grain(x, y)
        }
    });
    let Some(mut banc) = Banc::nouveau(photo, taille) else {
        return;
    };
    let axiale = Objet::Ligne(Ligne {
        type_ligne: TypeLigne::T1,
        decalage: -4.5,
        ..Ligne::default()
    });
    let fleche = Objet::Marque(Marque {
        motif: Motif::FlecheGauche,
        decalage: -3.0,
        abscisse: 14.0,
        retournee: false,
    });
    let marquage = route.poser(&[Objet::Bande(BandeCyclable::default()), axiale, fleche]);
    let mut pose = peinture(&marquage, 0.3, 0.25);
    pose.enrobe = [100.0 / 255.0; 3];
    let pixels: Vec<Color32> = banc
        .dessiner(Some(pose))
        .iter()
        .map(|&[r, v, b, _]| Color32::from_rgb(r, v, b))
        .collect();
    let taille = taille.map(|n| n as usize);
    let planche = ColorImage::new(taille, pixels);
    crate::planche::ecrire(&planche, "peinture");
}

/// Pixels d'une texture d'export, lus comme le fait le fil de fond.
fn lire(peripherique: &Peripherique, texture: &wgpu::Texture) -> Vec<u8> {
    let (device, queue) = peripherique;
    let copie = crate::dessus::rendu_dessus::copier_texture(device, queue, texture);
    copie.and_then(|c| c.lire()).expect("lecture")
}

#[test]
fn l_export_rend_la_photo_puis_la_retouche_sans_toucher_l_ecran() {
    let route = Route::nouvelle();
    let photo = route.panorama(|_, _, _, _| [ENROBE; 3]);
    // Une zone en 16:9 et une taille double : le cadre est toute la vue
    let Some(mut banc) = Banc::nouveau(photo, PETITE) else {
        return;
    };
    let ecran = banc.dessiner(None);
    let ligne = couches(None, Some(route.poser(&[continue_devant(5.0)])), None);
    let taille = [1280, 720];
    let (device, queue) = &banc.peripherique;
    let [avant, apres] = banc
        .rendu
        .rendre_pour_export(device, queue, taille, &ligne)
        .expect("export");
    assert_eq!([avant.width(), apres.height()], taille);
    let [avant, apres] = [avant, apres].map(|t| lire(&banc.peripherique, &t));
    let place = route.a_l_ecran(&parametres(taille), 8.0, 0.0);
    let rang = 4 * (place.y as usize * taille[0] as usize + place.x as usize);
    assert!(avant.as_chunks::<4>().0.iter().all(|p| p[0] != 0));
    assert!(avant[rang].abs_diff(ENROBE) <= 1, "{}", avant[rang]);
    assert!(apres[rang] > ENROBE + 80, "{}", apres[rang]);
    assert!(banc.dessiner(None) == ecran);
    // La simulation de l'écran revient à l'identique après un export d'une autre
    let autre = route.poser(&[continue_devant(2.0)]);
    let montree = banc.dessiner(Some(couches(None, Some(Arc::clone(&autre)), None)));
    let (device, queue) = &banc.peripherique;
    banc.rendu
        .rendre_pour_export(device, queue, taille, &ligne)
        .expect("export");
    // Luminosité changée puis rendue : la photo gardée est redessinée avec les maillages de l'écran
    let parametres_clairs = Parametres {
        reglage: [1.2, 1.0],
        ..parametres(PETITE)
    };
    banc.rendu.preparer_principale(
        device,
        queue,
        Vec::new(),
        &parametres_clairs,
        &SANS_TABLE,
        PETITE,
    );
    assert!(banc.dessiner(Some(couches(None, Some(autre), None))) == montree);
}
