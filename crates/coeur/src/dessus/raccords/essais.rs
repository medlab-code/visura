// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Essais du recalage sur des scènes de synthèse à réponse connue (compilé pour les tests seulement).
//!
//! Un sol procédural (bruit à trois échelles et marquages) est vu par trois caméras dont on connaît la pose vraie. On donne à
//! l'algorithme des poses de départ fausses d'une quantité connue : il doit retrouver cette quantité et ramener l'écart
//! au bord sous le centimètre. Les panoramas sont dessinés ici, rayon par rayon, avec la même [`Sol`] que le calcul.

use crate::dessus::contour::Contour;
use crate::dessus::pose::{OrigineInclinaison, PoseDessus, RaisonSolPlat, SIGMA_TANGAGE_RACCORDS};
use crate::dessus::raccords::camera::{
    A_GAUCHE, Camera, Correction, HAUTEUR, INCONNUES, LACET, LE_LONG, ROULIS, Sol, TANGAGE,
};
use crate::dessus::raccords::gris::Panorama;
use crate::dessus::raccords::{
    ECART_BIEN_CALE, LIMITE_AFFICHEE, LIMITE_VOISINE, Recalage, Refus, depassement,
    inconnues_libres, pose_recalee, recaler, refus_ou_deja_bien_calees,
};
use crate::dessus::scenes::une_pose;
use crate::dessus::source::{PhotoDessus, Photos};
use crate::dessus::terrain::Grille;
use crate::repere::PointLocal;

/// Hauteur de la caméra (m).
const H_CAMERA: f64 = 1.95;
/// Largeur et hauteur des panoramas de synthèse (pixels) : une image SD de la taille de celles de Panoramax.
const LARGEUR: usize = 2048;
const HAUTEUR_IMAGE: usize = 1024;

fn hachage(i: i64, j: i64) -> f64 {
    let mut h = (i.wrapping_mul(73_856_093) ^ j.wrapping_mul(19_349_663)) as u64;
    h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    h ^= h >> 31;
    (h >> 11) as f64 / (1_u64 << 53) as f64 * 2.0 - 1.0
}

/// Bruit de valeur lissé, dans [−1, 1], de période une unité.
fn bruit(x: f64, y: f64) -> f64 {
    let (i, j) = (x.floor(), y.floor());
    let lisse = |t: f64| t * t * (3.0 - 2.0 * t);
    let (u, v) = (lisse(x - i), lisse(y - j));
    let n = |a: i64, b: i64| hachage(i as i64 + a, j as i64 + b);
    (n(0, 0) * (1.0 - u) + n(1, 0) * u) * (1.0 - v) + (n(0, 1) * (1.0 - u) + n(1, 1) * u) * v
}

/// Gris du sol en (`est`, `nord`) : un fond granuleux à trois échelles (12, 30 et 90 cm) et des marquages (ligne centrale
/// pointillée, deux lignes de rive).
fn texture(est: f64, nord: f64) -> f64 {
    let fond = 100.0
        + 35.0 * bruit(est / 0.12, nord / 0.12)
        + 30.0 * bruit(est / 0.3, nord / 0.3)
        + 15.0 * bruit(est / 0.9, nord / 0.9);
    let centrale = (est - 1.8).abs() < 0.07 && nord.rem_euclid(6.0) < 3.0;
    let rive = (est + 4.5).abs() < 0.1 || (est - 5.0).abs() < 0.1;
    let marquage = if centrale || rive { 90.0 } else { 0.0 };
    (fond + marquage).clamp(0.0, 255.0)
}

/// Sol de la scène : plat (altitude 0) ou en relief.
pub struct Monde {
    pub grille: Option<Grille>,
}

impl Monde {
    pub fn plat() -> Self {
        Self { grille: None }
    }

    /// Relief doux : pente de 3 % vers l'est, de −2 % vers le nord, et une ondulation de 12 cm sur 8 m.
    pub fn en_relief() -> Self {
        let altitudes = (0..31 * 31)
            .map(|k| {
                let (e, n) = ((k % 31) as f64 - 15.0, (k / 31) as f64 - 15.0);
                300.0 + 0.03 * e - 0.02 * n + 0.12 * (0.8 * e).sin() * (0.7 * n + 0.5).cos()
            })
            .collect();
        Self {
            grille: Some(Grille::nouvelle(31, altitudes).unwrap()),
        }
    }

    fn sol(&self) -> Sol<'_> {
        Sol::nouveau(self.grille.as_ref())
    }

    /// Niveaux de gris (8 bits) de l'image vue par la caméra `camera` corrigée de `d` : le sol sous l'horizon, un gris uni
    /// au-dessus. `intrus` : zone du sol (est min, est max, nord min, nord max) où une autre texture remplace la vraie (un
    /// véhicule arrêté, un objet qui bouge : des correspondances fausses).
    fn gris(&self, camera: &Camera, d: &Correction, intrus: Option<[f64; 4]>) -> Vec<u8> {
        let vue = camera.vue(d);
        let sol = self.sol();
        (0..LARGEUR * HAUTEUR_IMAGE)
            .map(|k| {
                let (x, y) = (
                    ((k % LARGEUR) as f64 + 0.5) / LARGEUR as f64,
                    ((k / LARGEUR) as f64 + 0.5) / HAUTEUR_IMAGE as f64,
                );
                if y < 0.5 {
                    return 128;
                }
                let direction = vue.projection.direction_vraie(x, y);
                sol.croiser(vue.position, direction, 60.0).map_or(128, |p| {
                    let dans_l_intrus = intrus.is_some_and(|[e0, e1, n0, n1]| {
                        (e0..e1).contains(&p[0]) && (n0..n1).contains(&p[1])
                    });
                    let (est, nord) = if dans_l_intrus {
                        (p[0] + 37.0, p[1] - 11.0)
                    } else {
                        (p[0], p[1])
                    };
                    texture(est, nord).round() as u8
                })
            })
            .collect()
    }
}

fn en_panorama(gris: &[u8], largeur: usize, hauteur: usize) -> Panorama {
    let rgba: Vec<u8> = gris.iter().flat_map(|&v| [v, v, v, 255]).collect();
    Panorama::depuis_rgba(largeur, hauteur, &rgba).unwrap()
}

/// Une photo de la scène : où elle est, son cap, et ce dont sa pose de départ diffère de sa pose vraie.
pub struct Prise {
    pub position: PointLocal,
    pub cap: f64,
    /// Correction qui mène de la pose de départ à la pose vraie.
    pub vrai: Correction,
}

/// Une scène : le monde et les prises (la photo affichée d'abord, en (0, 0)).
pub struct Scene {
    pub monde: Monde,
    pub prises: Vec<Prise>,
    contour: Contour,
    poses: Vec<PoseDessus>,
}

/// Position et cap vrais d'une prise, pour la construire.
pub fn prise(est: f64, nord: f64, cap: f64, vrai: Correction) -> Prise {
    Prise {
        position: PointLocal { est, nord },
        cap,
        vrai,
    }
}

impl Scene {
    pub fn nouvelle(monde: Monde, prises: Vec<Prise>) -> Self {
        let poses = prises
            .iter()
            .map(|p| {
                let pose = une_pose(H_CAMERA, p.cap, 0.4, -0.6);
                match &monde.grille {
                    Some(grille) => PoseDessus {
                        niveau_sol: Some(grille.altitude(p.position.est, p.position.nord)),
                        ..pose
                    },
                    None => PoseDessus {
                        niveau_sol: None,
                        sol_plat: Some(RaisonSolPlat::Case),
                        ..pose
                    },
                }
            })
            .collect();
        Self {
            monde,
            prises,
            contour: Contour::Ellipse,
            poses,
        }
    }

    fn photo(&self, k: usize) -> PhotoDessus<'_> {
        PhotoDessus::nouvelle(self.prises[k].position, &self.poses[k], &self.contour)
    }

    /// Niveaux de gris vus depuis les poses vraies ; `intrus` s'applique à la photo de ce rang.
    fn images(&self, intrus: Option<(usize, [f64; 4])>) -> Vec<Vec<u8>> {
        (0..self.prises.len())
            .map(|k| {
                let camera = Camera::nouvelle(self.photo(k), self.monde.sol());
                let zone = intrus.filter(|(rang, _)| *rang == k).map(|(_, zone)| zone);
                self.monde.gris(&camera, &self.prises[k].vrai, zone)
            })
            .collect()
    }

    /// Panoramas vus depuis les poses vraies.
    pub fn panoramas(&self) -> Vec<Panorama> {
        self.images(None)
            .iter()
            .map(|g| en_panorama(g, LARGEUR, HAUTEUR_IMAGE))
            .collect()
    }

    /// Recale les photos de départ sur les panoramas donnés.
    pub fn recaler_sur(&self, panoramas: &[Panorama]) -> Result<Recalage, Refus> {
        let voisines: Vec<PhotoDessus> = (1..self.prises.len()).map(|k| self.photo(k)).collect();
        let photos = Photos {
            affichee: self.photo(0),
            voisines: &voisines,
            sol: self.monde.grille.as_ref(),
        };
        let references: Vec<&Panorama> = panoramas.iter().collect();
        recaler(&photos, &references)
    }

    pub fn recaler(&self) -> Result<Recalage, Refus> {
        self.recaler_sur(&self.panoramas())
    }
}

/// Correction ne touchant qu'une inconnue.
fn seule(inconnue: usize, valeur: f64) -> Correction {
    let mut d = [0.0; INCONNUES];
    d[inconnue] = valeur;
    d
}

/// Photo affichée et deux voisines à 7 m devant et derrière, de même cap (ligne droite).
fn en_ligne_droite(monde: Monde, vrais: [Correction; 3]) -> Scene {
    Scene::nouvelle(
        monde,
        vec![
            prise(0.0, 0.0, 0.0, vrais[0]),
            prise(0.3, -7.0, 0.0, vrais[1]),
            prise(-0.2, 7.0, 0.0, vrais[2]),
        ],
    )
}

/// Photo affichée et deux voisines sur un arc de 30 m de rayon, qui tourne vers la droite : caps de ±13,4°.
fn en_virage(monde: Monde, vrais: [Correction; 3]) -> Scene {
    let (rayon, pas) = (30.0_f64, 7.0_f64);
    let angle = pas / rayon;
    let sur_l_arc = |s: f64| {
        let a = s * angle;
        (rayon * (1.0 - a.cos()), rayon * a.sin(), a.to_degrees())
    };
    let (e1, n1, c1) = sur_l_arc(-1.0);
    let (e2, n2, c2) = sur_l_arc(1.0);
    Scene::nouvelle(
        monde,
        vec![
            prise(0.0, 0.0, 0.0, vrais[0]),
            prise(e1, n1, c1, vrais[1]),
            prise(e2, n2, c2, vrais[2]),
        ],
    )
}

fn corriger(c: &[(usize, f64)]) -> Correction {
    let mut d = [0.0; INCONNUES];
    for &(inconnue, valeur) in c {
        d[inconnue] = valeur;
    }
    d
}

/// Erreurs de pose de départ typiques : tangage et roulis de la photo affichée, et pour les voisines quelques centimètres,
/// quelques dixièmes de degré.
fn erreurs() -> [Correction; 3] {
    [
        corriger(&[(TANGAGE, 0.30), (ROULIS, -0.40)]),
        corriger(&[
            (LE_LONG, 0.20),
            (A_GAUCHE, -0.12),
            (TANGAGE, 0.25),
            (LACET, 0.40),
            (ROULIS, -0.30),
        ]),
        corriger(&[
            (LE_LONG, -0.15),
            (A_GAUCHE, 0.10),
            (TANGAGE, -0.20),
            (LACET, -0.35),
            (ROULIS, 0.25),
        ]),
    ]
}

/// Tolérances sur les corrections retrouvées, par inconnue (m ou degrés). Les scènes n'ont pas de bruit : le reste vient de
/// l'échantillonnage des panoramas (0,18° par pixel, soit 3 cm de sol à 10 m), de la quadrique du pic, et surtout de l'a priori
/// serré sur l'inclinaison de la photo affichée (`RESSERREMENT_INCLINAISON`), qui retient une part des corrections. Mesuré au
/// plus : 8 mm le long, 4 mm en travers, 0,028° en tangage, 0,048° en cap, 4 mm en hauteur, 0,021° en roulis.
const TOLERANCES: Correction = [0.015, 0.01, 0.05, 0.08, 0.006, 0.05];

/// Les corrections trouvées sont les erreurs de départ, aux tolérances près. La photo affichée n'a que tangage et roulis.
fn verifier_les_corrections(r: &Recalage, scene: &Scene) {
    for (k, prise) in scene.prises.iter().enumerate() {
        for q in 0..INCONNUES {
            let libre = k > 0 || q == TANGAGE || q == ROULIS;
            let ecart = r.corrections[k][q] - if libre { prise.vrai[q] } else { 0.0 };
            assert!(
                ecart.abs() <= TOLERANCES[q],
                "photo {k} inconnue {q} : trouvé {:+.4}, vrai {:+.4}",
                r.corrections[k][q],
                prise.vrai[q]
            );
        }
    }
}

/// L'écart au bord passe sous 1 cm, de plus de 3 cm auparavant : le recalage a servi.
fn verifier_le_raccord(r: &Recalage) {
    assert!(r.ecart_avant > 0.03, "avant : {:.4} m", r.ecart_avant);
    assert!(r.ecart_apres < 0.01, "après : {:.4} m", r.ecart_apres);
    assert!(
        r.mesures > 100 && r.dispersion < 0.02,
        "{} mesures, sd {}",
        r.mesures,
        r.dispersion
    );
    assert_eq!(r.deformations.len(), r.voisines.len());
    for champ in &r.deformations {
        let max = champ
            .deplacements()
            .iter()
            .map(|&[dx, dy]| f64::from(dx).hypot(f64::from(dy)))
            .fold(0.0_f64, f64::max);
        assert!(
            max <= crate::dessus::raccords::deformation::DEPLACEMENT_MAX + 1e-6,
            "déplacement hors limite : {max}"
        );
        assert!(
            max < 0.04,
            "déformation inattendue sans distorsion : max {max:.4} m"
        );
        let non_nulles: Vec<f64> = champ
            .deplacements()
            .iter()
            .map(|&[dx, dy]| f64::from(dx).hypot(f64::from(dy)))
            .filter(|&n| n > 1e-4)
            .collect();
        let moyenne = non_nulles.iter().sum::<f64>() / non_nulles.len().max(1) as f64;
        assert!(
            moyenne < 0.015,
            "déformation moyenne trop élevée sans distorsion : {moyenne:.4} m"
        );
    }
}

fn verifier_la_photo_affichee_immobile(r: &Recalage, scene: &Scene) {
    let depart = scene.poses[0];
    assert_eq!(
        (r.affichee.position, r.affichee.cap, r.affichee.hauteur),
        (depart.position, depart.cap, depart.hauteur)
    );
    assert_eq!(r.voisines.len(), scene.prises.len() - 1);
}

#[test]
fn ligne_droite_sur_sol_plat() {
    let scene = en_ligne_droite(Monde::plat(), erreurs());
    let r = scene.recaler().unwrap();
    verifier_les_corrections(&r, &scene);
    verifier_le_raccord(&r);
    verifier_la_photo_affichee_immobile(&r, &scene);
}

#[test]
fn ligne_droite_en_relief() {
    let scene = en_ligne_droite(Monde::en_relief(), erreurs());
    let r = scene.recaler().unwrap();
    verifier_les_corrections(&r, &scene);
    verifier_le_raccord(&r);
    verifier_la_photo_affichee_immobile(&r, &scene);
}

#[test]
fn virage_sur_sol_plat() {
    let scene = en_virage(Monde::plat(), erreurs());
    let r = scene.recaler().unwrap();
    verifier_les_corrections(&r, &scene);
    verifier_le_raccord(&r);
}

#[test]
fn virage_en_relief() {
    let scene = en_virage(Monde::en_relief(), erreurs());
    let r = scene.recaler().unwrap();
    verifier_les_corrections(&r, &scene);
    verifier_le_raccord(&r);
    // Les positions corrigées des voisines sont les positions vraies : départ plus déplacement vrai (cap des voisines)
    for (k, voisine) in r.voisines.iter().enumerate() {
        let (prise, vrai) = (&scene.prises[k + 1], &scene.prises[k + 1].vrai);
        let (sin, cos) = prise.cap.to_radians().sin_cos();
        let attendu = (
            prise.position.est + vrai[LE_LONG] * sin - vrai[A_GAUCHE] * cos,
            prise.position.nord + vrai[LE_LONG] * cos + vrai[A_GAUCHE] * sin,
        );
        assert!(
            (voisine.position.est - attendu.0).abs() < 0.01
                && (voisine.position.nord - attendu.1).abs() < 0.01
        );
        assert!((voisine.pose.cap - (prise.cap + vrai[LACET])).abs() < TOLERANCES[LACET]);
    }
}

#[test]
fn chaque_inconnue_a_son_signe() {
    // Une erreur de hauteur à part : les six inconnues d'une voisine sont retrouvées avec leur signe, et en les changeant
    // de signe sur l'autre voisine
    let mut a = erreurs();
    a[1][HAUTEUR] = 0.01;
    a[2][HAUTEUR] = -0.008;
    let scene = en_ligne_droite(Monde::en_relief(), a);
    let r = scene.recaler().unwrap();
    verifier_les_corrections(&r, &scene);
    for k in 1..3 {
        for q in 0..INCONNUES {
            // Chaque erreur est assez grande pour que son signe compte : plus que la tolérance
            assert!(a[k][q] == 0.0 || a[k][q].abs() > TOLERANCES[q]);
            assert!(
                a[k][q] * r.corrections[k][q] >= 0.0,
                "signe de l'inconnue {q} de la photo {k}"
            );
        }
    }
}

#[test]
fn une_seule_voisine_en_bout_de_sequence() {
    let vrais = erreurs();
    let scene = Scene::nouvelle(
        Monde::en_relief(),
        vec![
            prise(0.0, 0.0, 0.0, vrais[0]),
            prise(0.3, -7.0, 0.0, vrais[1]),
        ],
    );
    let r = scene.recaler().unwrap();
    assert_eq!(r.corrections.len(), 2);
    verifier_le_raccord(&r);
    // Un seul raccord : le tangage et le roulis de la photo affichée se confondent en partie avec ceux de la voisine, l'a
    // priori tranche ; l'écart au bord, lui, est ramené sous 1 cm, et les positions sont retrouvées
    for q in [LE_LONG, A_GAUCHE] {
        assert!(
            (r.corrections[1][q] - vrais[1][q]).abs() < 0.03,
            "inconnue {q}"
        );
    }
}

#[test]
fn une_mauvaise_voisine_ne_prive_pas_l_autre_de_son_recalage() {
    // La voisine de devant est à 2 m et 8° de la place annoncée (GPS qui saute) : hors des limites
    let mut vrais = erreurs();
    vrais[2] = seule(LE_LONG, 2.0);
    vrais[2][LACET] = 8.0;
    let scene = en_ligne_droite(Monde::en_relief(), vrais);
    let r = scene.recaler().unwrap();
    assert_eq!(r.seule_voisine, Some(0));
    assert!(r.ecart_apres < r.ecart_avant && r.ecart_apres <= ECART_BIEN_CALE);
    for q in [LE_LONG, A_GAUCHE] {
        assert!((r.corrections[1][q] - vrais[1][q]).abs() < 0.03, "{q}");
    }
    // L'autre garde sa pose d'origine : elle ne passe pas pour recalée
    assert_eq!(r.corrections[2], [0.0; INCONNUES]);
    assert_eq!(r.voisines[1].pose, scene.poses[2]);
    assert_eq!(r.voisines[1].position, scene.prises[2].position);
    assert_eq!((r.voisines.len(), r.deformations.len()), (2, 2));
}

#[test]
fn des_photos_deja_bien_calees_ne_sont_pas_un_echec() {
    let refus = Refus::EcartNonReduit {
        avant: 0.038,
        apres: 0.041,
    };
    let deja = refus_ou_deja_bien_calees(refus, 0.038);
    assert_eq!(deja, Refus::DejaBienCalees { ecart: 0.038 });
    assert_eq!(
        deja.texte(),
        "déjà bien calés, écart de 3,8 cm entre photos"
    );
    assert_eq!(refus_ou_deja_bien_calees(refus, 0.056), refus);
}

#[test]
fn une_photo_sans_texture_est_refusee_proprement() {
    let scene = en_ligne_droite(Monde::plat(), erreurs());
    let uni = en_panorama(&vec![100; LARGEUR * HAUTEUR_IMAGE], LARGEUR, HAUTEUR_IMAGE);
    let panoramas = vec![uni.clone(), uni.clone(), uni];
    match scene.recaler_sur(&panoramas) {
        Err(Refus::PeuDeMesures(m)) => assert_eq!(m.retenues, 0),
        autre => panic!("{autre:?}"),
    }
}

#[test]
fn des_photos_sans_recouvrement_sont_refusees_proprement() {
    // Voisines à 16 m : au-delà de la portée des paires, aucune mesure
    let scene = Scene::nouvelle(
        Monde::plat(),
        vec![
            prise(0.0, 0.0, 0.0, erreurs()[0]),
            prise(0.0, -16.0, 0.0, erreurs()[1]),
            prise(0.0, 16.0, 0.0, erreurs()[2]),
        ],
    );
    match scene.recaler() {
        Err(Refus::PeuDeMesures(m)) => assert_eq!((m.faites, m.retenues), (0, 0)),
        autre => panic!("{autre:?}"),
    }
}

#[test]
fn des_donnees_incompletes_sont_refusees() {
    let scene = en_ligne_droite(Monde::plat(), erreurs());
    let panoramas = scene.panoramas();
    assert_eq!(
        scene.recaler_sur(&panoramas[..2]).unwrap_err(),
        Refus::DonneesIncompletes
    );
    let seule = Scene::nouvelle(Monde::plat(), vec![prise(0.0, 0.0, 0.0, [0.0; INCONNUES])]);
    assert_eq!(
        seule.recaler_sur(&panoramas[..1]).unwrap_err(),
        Refus::DonneesIncompletes
    );
}

#[test]
fn de_fausses_correspondances_ne_faussent_pas_la_correction() {
    // Une zone de 2,6 m sur 3 m du sol, hors des véhicules, vue de la voisine arrière, n'est pas celle des autres photos (un véhicule arrêté
    // qui ne s'y trouvait pas) : ses blocs donnent de fausses correspondances, que la coupure robuste écarte
    let scene = en_ligne_droite(Monde::en_relief(), erreurs());
    let images = scene.images(Some((1, [3.2, 5.8, -4.0, -1.0])));
    let panoramas: Vec<Panorama> = images
        .iter()
        .map(|g| en_panorama(g, LARGEUR, HAUTEUR_IMAGE))
        .collect();
    let r = scene.recaler_sur(&panoramas).unwrap();
    verifier_les_corrections(&r, &scene);
    verifier_le_raccord(&r);
    assert!(
        r.mesures < r.mesures_faites,
        "{} retenues sur {}",
        r.mesures,
        r.mesures_faites
    );
}

#[test]
fn des_tuiles_hd_melees_a_l_image_de_base() {
    // Image de base à demi-résolution ; tuiles HD de 256 × 256 sur la moitié gauche des deux rangées du bas seulement
    let scene = en_ligne_droite(Monde::en_relief(), erreurs());
    let panoramas: Vec<Panorama> = scene
        .images(None)
        .iter()
        .map(|g| {
            let base: Vec<u8> = (0..LARGEUR / 2 * HAUTEUR_IMAGE / 2)
                .map(|k| {
                    let (c, l) = (2 * (k % (LARGEUR / 2)), 2 * (k / (LARGEUR / 2)));
                    let somme: u32 = [(0, 0), (1, 0), (0, 1), (1, 1)]
                        .iter()
                        .map(|(dc, dl)| u32::from(g[(l + dl) * LARGEUR + c + dc]))
                        .sum();
                    ((somme + 2) / 4) as u8
                })
                .collect();
            let mut panorama = en_panorama(&base, LARGEUR / 2, HAUTEUR_IMAGE / 2)
                .avec_grille_hd(8, 4, 256, 256)
                .unwrap();
            for ligne in 2..4 {
                for colonne in 0..4 {
                    let tuile: Vec<u8> = (0..256 * 256)
                        .flat_map(|k| {
                            let v = g[(ligne * 256 + k / 256) * LARGEUR + colonne * 256 + k % 256];
                            [v, v, v, 255]
                        })
                        .collect();
                    assert!(panorama.ajouter_tuile(colonne, ligne, &tuile));
                }
            }
            panorama
        })
        .collect();
    let r = scene.recaler_sur(&panoramas).unwrap();
    verifier_le_raccord(&r);
    // La moitié de l'image est à demi-résolution : tolérances doublées
    for k in 1..3 {
        for q in 0..INCONNUES {
            assert!(
                (r.corrections[k][q] - scene.prises[k].vrai[q]).abs() <= 2.0 * TOLERANCES[q],
                "photo {k} inconnue {q}"
            );
        }
    }
}

#[test]
fn les_limites_de_correction_sont_appliquees() {
    let mut corrections = vec![[0.0; INCONNUES]; 3];
    assert_eq!(depassement(&corrections), None);
    corrections[0][TANGAGE] = LIMITE_AFFICHEE + 0.01;
    assert_eq!(
        depassement(&corrections),
        Some(Refus::CorrectionTropGrande {
            photo: 0,
            inconnue: TANGAGE,
            valeur: 3.01
        })
    );
    corrections[0][TANGAGE] = -LIMITE_AFFICHEE;
    corrections[2][HAUTEUR] = LIMITE_VOISINE[HAUTEUR] + 0.001;
    assert!(matches!(
        depassement(&corrections),
        Some(Refus::CorrectionTropGrande {
            photo: 2,
            inconnue: HAUTEUR,
            ..
        })
    ));
    corrections[2][HAUTEUR] = -LIMITE_VOISINE[HAUTEUR];
    corrections[1][LE_LONG] = 1.21;
    assert!(matches!(
        depassement(&corrections),
        Some(Refus::CorrectionTropGrande {
            photo: 1,
            inconnue: LE_LONG,
            ..
        })
    ));
}

#[test]
fn les_refus_se_lisent_avec_photo_inconnue_unite_et_limite() {
    let trop_grande = |photo, inconnue, valeur| Refus::CorrectionTropGrande {
        photo,
        inconnue,
        valeur,
    };
    assert_eq!(
        trop_grande(0, TANGAGE, 3.41).texte(),
        "correction trop grande : tangage de la photo affichée, 3,41° (limite 3,00°)"
    );
    assert_eq!(
        trop_grande(1, HAUTEUR, -0.134).texte(),
        "correction trop grande : hauteur de la photo voisine, −13,4 cm (limite 12,0 cm)"
    );
    assert_eq!(
        trop_grande(2, LE_LONG, 1.25).texte(),
        "correction trop grande : position le long de la route de la photo voisine, 1,25 m (limite 1,20 m)"
    );
    let noms = [
        (A_GAUCHE, "position en travers"),
        (LACET, "cap"),
        (ROULIS, "roulis"),
    ];
    for (inconnue, nom) in noms {
        assert!(trop_grande(1, inconnue, 5.0).texte().contains(nom));
    }
    assert_eq!(
        Refus::EcartNonReduit {
            avant: 0.0724,
            apres: 0.081
        }
        .texte(),
        "l'écart au bord ne baisse pas (7,2 cm avant, 8,1 cm après)"
    );
}

#[test]
fn les_poses_recalees_disent_l_inclinaison_lue_sur_les_raccords() {
    let scene = en_ligne_droite(Monde::en_relief(), erreurs());
    let camera = Camera::nouvelle(scene.photo(0), scene.monde.sol());
    let d = seule(TANGAGE, 0.2);
    // Hors sol plat : origine « raccords », tangage à 0,2° (la pose disait 0,5°), roulis inchangé (1°)
    let pose = pose_recalee(&camera, &d, scene.poses[0].position);
    assert_eq!(pose.origine_inclinaison, OrigineInclinaison::Raccords);
    assert_eq!(pose.sigma_inclinaison.tangage, SIGMA_TANGAGE_RACCORDS);
    assert_eq!(
        pose.sigma_inclinaison.roulis,
        scene.poses[0].sigma_inclinaison.roulis
    );
    let (tangage0, _) = scene.poses[0].tangage_et_roulis();
    assert!((pose.tangage_et_roulis().0 - tangage0 - 0.2).abs() < 1e-9);
    // Une pose plus sûre que 0,2° (verticales) garde son écart-type
    let sure = PoseDessus {
        sigma_inclinaison: crate::dessus::pose::SigmaInclinaison {
            tangage: 0.1,
            roulis: 0.3,
        },
        ..scene.poses[0]
    };
    let photo = PhotoDessus::nouvelle(
        PointLocal {
            est: 0.0,
            nord: 0.0,
        },
        &sure,
        &scene.contour,
    );
    let pose = pose_recalee(
        &Camera::nouvelle(photo, scene.monde.sol()),
        &d,
        sure.position,
    );
    assert_eq!(
        (
            pose.sigma_inclinaison.tangage,
            pose.sigma_inclinaison.roulis
        ),
        (0.1, 0.3)
    );
    // Sol plat : aucun resserrement, origine et écarts-types inchangés
    let plat = en_ligne_droite(Monde::plat(), erreurs());
    let camera = Camera::nouvelle(plat.photo(0), plat.monde.sol());
    let pose = pose_recalee(&camera, &d, plat.poses[0].position);
    assert_eq!(pose.origine_inclinaison, plat.poses[0].origine_inclinaison);
    assert_eq!(pose.sigma_inclinaison, plat.poses[0].sigma_inclinaison);
}

#[test]
fn les_inconnues_libres_et_leurs_a_priori() {
    let pose = scene_pose_sure();
    // Photo affichée libre : tangage et roulis, a priori de la route (0,5° et 1°) ou de la pose si elle est plus sûre (0,1° en
    // tangage ici), divisé par 10 : les mesures qui se recouvrent ne doivent pas emporter le roulis
    let libres = inconnues_libres(&pose, 2);
    assert_eq!(libres.len(), 2 + 12);
    let affichee: Vec<(usize, f64)> = libres
        .iter()
        .filter(|l| l.photo == 0)
        .map(|l| (l.inconnue, l.a_priori))
        .collect();
    assert_eq!(affichee, vec![(TANGAGE, 0.1 / 10.0), (ROULIS, 1.0 / 10.0)]);
    // Voisines : les six, avec les a priori du banc
    for photo in 1..=2 {
        let a_priori: Vec<f64> = libres
            .iter()
            .filter(|l| l.photo == photo)
            .map(|l| l.a_priori)
            .collect();
        assert_eq!(a_priori, vec![0.3, 0.3, 1.0, 1.0, 0.01, 1.0]);
    }
    assert_eq!(inconnues_libres(&pose, 1).len(), 8);
}

/// Pose dont le tangage est sûr à 0,1° et le roulis à plus de 1° : l'a priori est le plus petit des deux.
fn scene_pose_sure() -> PoseDessus {
    PoseDessus {
        sigma_inclinaison: crate::dessus::pose::SigmaInclinaison {
            tangage: 0.1,
            roulis: 2.5,
        },
        ..une_pose(H_CAMERA, 0.0, 0.0, 0.0)
    }
}
