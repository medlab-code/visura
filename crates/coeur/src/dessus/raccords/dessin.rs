// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Dessin d'une photo dans un repère commun : une grille de pixels de 3 cm sur le sol, centrée sur la photo affichée.
//!
//! L'axe « le long » est le cap de la photo affichée, « en travers » sa droite. Pour chaque pixel : le gris de la photo, ce
//! qu'elle voit (hors du contour de son véhicule, avec un point lu dans l'image), ce qu'elle voit sûrement (à
//! [`PORTEE_SURE`] m au plus de la caméra), puis le passe-haut du gris, seul détail que la corrélation compare.

use crate::dessus::raccords::camera::{Camera, Correction};
use crate::dessus::raccords::gris::Panorama;
use crate::repere::PointLocal;

/// Côté d'un pixel du dessin (m) : `VIEW_RES`, `tools/ajustement_fenetre.py:106` (3 cm, `SIZE` de `dessus-cv.js`).
pub const PIXEL: f64 = 0.03;
/// Demi-longueur de la zone dessinée le long du cap (m) : banc de l'étude D4 du 18/12/2026 (`A0`).
pub const DEMI_LONG: f64 = 12.5;
/// Demi-largeur de la zone dessinée en travers (m) : banc de l'étude D4 (`C0`).
pub const DEMI_LARGE: f64 = 6.5;
/// Distance de la caméra (m) jusqu'où un pixel compte pour la corrélation : au-delà, un pixel du panorama couvre trop de
/// sol (banc de l'étude D4, `rendre`, `portee`).
pub const PORTEE_SURE: f64 = 11.0;
/// Portée (m) du dessin qui sert à juger l'écart au bord du véhicule : banc de l'étude D4 (`mesurer`).
pub const PORTEE_DU_CONTROLE: f64 = 13.0;
/// Rayon (pixels) de la moyenne locale du passe-haut : `_highpass`, `tools/ajustement_fenetre.py:264` (moyenne de 3 px).
const PETIT_RAYON: usize = 1;
/// Rayon (pixels) de la moyenne à grande échelle du passe-haut : 0,4 m, `max(4, round(0,4 / res))` de `_highpass`.
const GRAND_RAYON: usize = 13;

/// Grille de points du sol, du centre de la photo affichée.
pub struct Repere {
    /// Nombre de lignes (le long du cap, de l'arrière vers l'avant) et de colonnes (en travers, de la gauche vers la droite).
    pub lignes: usize,
    pub colonnes: usize,
    /// (est, nord, altitude) du centre de chaque pixel, ligne par ligne.
    pub points: Vec<[f64; 3]>,
    /// Vecteurs unitaires (est, nord) vers l'avant et vers la droite.
    pub devant: [f64; 2],
    pub droite: [f64; 2],
}

impl Repere {
    /// Repère de ±[`DEMI_LONG`] m le long du cap de `centre` et ±[`DEMI_LARGE`] m en travers, posé sur son sol.
    pub fn autour(centre: &Camera) -> Self {
        let (sin, cos) = centre.photo.pose.cap.to_radians().sin_cos();
        let (devant, droite) = ([sin, cos], [cos, -sin]);
        let (lignes, colonnes) = (
            (2.0 * DEMI_LONG / PIXEL) as usize,
            (2.0 * DEMI_LARGE / PIXEL) as usize,
        );
        let PointLocal { est, nord } = centre.photo.position;
        let points = (0..lignes * colonnes)
            .map(|k| {
                let le_long = -DEMI_LONG + ((k / colonnes) as f64 + 0.5) * PIXEL;
                let en_travers = -DEMI_LARGE + ((k % colonnes) as f64 + 0.5) * PIXEL;
                let e = est + le_long * devant[0] + en_travers * droite[0];
                let n = nord + le_long * devant[1] + en_travers * droite[1];
                [e, n, centre.sol.altitude(e, n)]
            })
            .collect();
        Self {
            lignes,
            colonnes,
            points,
            devant,
            droite,
        }
    }
}

/// Une photo dessinée dans un [`Repere`].
pub struct Dessin {
    /// Passe-haut du gris, 0 hors de la zone vue.
    pub passe_haut: Vec<f32>,
    /// Pixel vu : un point de l'image, hors du contour du véhicule.
    pub vu: Vec<bool>,
    /// Pixel vu et à [`PORTEE_SURE`] m au plus de la caméra (ou de la portée donnée).
    pub sur: Vec<bool>,
}

/// Vue empruntée d'un dessin (évite de cloner `passe_haut` et `vu` entre les deux portées).
#[derive(Clone, Copy)]
pub(crate) struct VueDessin<'a> {
    pub passe_haut: &'a [f32],
    pub vu: &'a [bool],
    pub sur: &'a [bool],
}

impl Dessin {
    pub(crate) fn vue(&self) -> VueDessin<'_> {
        VueDessin {
            passe_haut: &self.passe_haut,
            vu: &self.vu,
            sur: &self.sur,
        }
    }
}

/// Dessin d'une photo à sa pose d'origine, partagé entre le tour 1 d'ajustement ([`PORTEE_SURE`]) et le contrôle de
/// départ ([`PORTEE_DU_CONTROLE`]).
pub(crate) struct DessinInitial {
    pub passe_haut: Vec<f32>,
    pub vu: Vec<bool>,
    pub sur_ajustement: Vec<bool>,
    pub sur_controle: Vec<bool>,
}

impl DessinInitial {
    pub(crate) fn vue_ajustement(&self) -> VueDessin<'_> {
        VueDessin {
            passe_haut: &self.passe_haut,
            vu: &self.vu,
            sur: &self.sur_ajustement,
        }
    }

    pub(crate) fn vue_controle(&self) -> VueDessin<'_> {
        VueDessin {
            passe_haut: &self.passe_haut,
            vu: &self.vu,
            sur: &self.sur_controle,
        }
    }
}

/// Dessine la photo de `camera`, corrigée de `d`, lue dans `panorama`. `portee` : distance (m) de la caméra jusqu'où un
/// pixel est « sûr ».
pub fn dessiner(
    camera: &Camera,
    d: &Correction,
    panorama: &Panorama,
    repere: &Repere,
    portee: f64,
) -> Dessin {
    let vue = camera.vue(d);
    let n = repere.points.len();
    let (mut gris, mut vu, mut sur) = (vec![0.0_f32; n], vec![false; n], vec![false; n]);
    for (k, point) in repere.points.iter().enumerate() {
        let depuis_la_camera = [
            point[0] - vue.position[0],
            point[1] - vue.position[1],
            point[2] - vue.position[2],
        ];
        let (x, y) = vue.projection.pixel(depuis_la_camera);
        let Some(valeur) = panorama.lire(x, y) else {
            continue;
        };
        let au_sol = PointLocal {
            est: depuis_la_camera[0],
            nord: depuis_la_camera[1],
        };
        let denivele = point[2] - camera.niveau;
        if camera
            .photo
            .contour
            .cache_avec(au_sol, denivele, &vue.pose, &vue.projection)
        {
            continue;
        }
        gris[k] = valeur;
        vu[k] = true;
        sur[k] = depuis_la_camera[0].hypot(depuis_la_camera[1]) <= portee;
    }
    Dessin {
        passe_haut: passe_haut(&gris, &vu, repere.lignes, repere.colonnes),
        vu,
        sur,
    }
}

/// Dessine la photo à sa pose d'origine en une seule projection et un seul passe-haut pour les deux portées
/// ([`PORTEE_SURE`] et [`PORTEE_DU_CONTROLE`]).
pub(crate) fn dessiner_initial(
    camera: &Camera,
    panorama: &Panorama,
    repere: &Repere,
) -> DessinInitial {
    let vue = camera.vue(&[0.0; crate::dessus::raccords::camera::INCONNUES]);
    let n = repere.points.len();
    let (mut gris, mut vu) = (vec![0.0_f32; n], vec![false; n]);
    let (mut sur_ajustement, mut sur_controle) = (vec![false; n], vec![false; n]);
    for (k, point) in repere.points.iter().enumerate() {
        let depuis_la_camera = [
            point[0] - vue.position[0],
            point[1] - vue.position[1],
            point[2] - vue.position[2],
        ];
        let (x, y) = vue.projection.pixel(depuis_la_camera);
        let Some(valeur) = panorama.lire(x, y) else {
            continue;
        };
        let au_sol = PointLocal {
            est: depuis_la_camera[0],
            nord: depuis_la_camera[1],
        };
        let denivele = point[2] - camera.niveau;
        if camera
            .photo
            .contour
            .cache_avec(au_sol, denivele, &vue.pose, &vue.projection)
        {
            continue;
        }
        gris[k] = valeur;
        vu[k] = true;
        let distance = depuis_la_camera[0].hypot(depuis_la_camera[1]);
        sur_ajustement[k] = distance <= PORTEE_SURE;
        sur_controle[k] = distance <= PORTEE_DU_CONTROLE;
    }
    DessinInitial {
        passe_haut: passe_haut(&gris, &vu, repere.lignes, repere.colonnes),
        vu,
        sur_ajustement,
        sur_controle,
    }
}

/// Passe-haut : moyenne sur 3 pixels moins moyenne sur 27 pixels (0,4 m de rayon, bords prolongés) ; hors de la zone `vue`,
/// la moyenne est prise sur la moyenne de la zone et le résultat vaut 0 (`_highpass`).
fn passe_haut(gris: &[f32], vue: &[bool], lignes: usize, colonnes: usize) -> Vec<f32> {
    let nombre = vue.iter().filter(|&&v| v).count();
    let moyenne = if nombre == 0 {
        0.0
    } else {
        gris.iter()
            .zip(vue)
            .filter(|(_, v)| **v)
            .map(|(g, _)| f64::from(*g))
            .sum::<f64>()
            / nombre as f64
    };
    let rempli: Vec<f32> = gris
        .iter()
        .zip(vue)
        .map(|(g, &v)| if v { *g } else { moyenne as f32 })
        .collect();
    let fin = moyenne_glissante(&rempli, lignes, colonnes, PETIT_RAYON);
    let large = moyenne_glissante(&rempli, lignes, colonnes, GRAND_RAYON);
    fin.iter()
        .zip(&large)
        .zip(vue)
        .map(|((f, g), &v)| if v { f - g } else { 0.0 })
        .collect()
}

/// Moyenne glissante carrée de `2 rayon + 1` pixels de côté, bords prolongés par leur dernier pixel (`_box_filter_2d`,
/// `tools/calage-campagne.py:282`).
fn moyenne_glissante(valeurs: &[f32], lignes: usize, colonnes: usize, rayon: usize) -> Vec<f32> {
    let mut en_travers = vec![0.0_f64; valeurs.len()];
    for (ligne, sortie) in valeurs
        .chunks_exact(colonnes)
        .zip(en_travers.chunks_exact_mut(colonnes))
    {
        moyenne_d_une_ligne(ligne.iter().map(|&v| f64::from(v)), rayon, sortie);
    }
    let mut resultat = vec![0.0_f32; valeurs.len()];
    let (mut colonne, mut moyennes) = (vec![0.0_f64; lignes], vec![0.0_f64; lignes]);
    for c in 0..colonnes {
        for (l, v) in colonne.iter_mut().enumerate() {
            *v = en_travers[l * colonnes + c];
        }
        moyenne_d_une_ligne(colonne.iter().copied(), rayon, &mut moyennes);
        for (l, m) in moyennes.iter().enumerate() {
            resultat[l * colonnes + c] = *m as f32;
        }
    }
    resultat
}

/// Moyenne glissante de `2 rayon + 1` valeurs d'une suite, bords prolongés.
fn moyenne_d_une_ligne(valeurs: impl Iterator<Item = f64>, rayon: usize, sortie: &mut [f64]) {
    let valeurs: Vec<f64> = valeurs.collect();
    let n = valeurs.len();
    let prolongee = |i: isize| valeurs[i.clamp(0, n as isize - 1) as usize];
    let largeur = 2 * rayon + 1;
    let r = rayon as isize;
    let mut somme: f64 = (-r..=r).map(prolongee).sum();
    for (i, s) in sortie.iter_mut().enumerate() {
        *s = somme / largeur as f64;
        somme += prolongee(i as isize + r + 1) - prolongee(i as isize - r);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dessus::pose::PoseDessus;

    /// Caméra à 2 m de haut au centre d'un sol plat, vue par un panorama uni de gris 100.
    fn dessiner_sur_sol_plat(portee: f64) -> (Dessin, Repere) {
        use crate::dessus::contour::Contour;
        use crate::dessus::raccords::camera::Sol;
        use crate::dessus::scenes::une_pose;
        use crate::dessus::source::PhotoDessus;
        let pose = PoseDessus {
            niveau_sol: None,
            ..une_pose(2.0, 0.0, 0.0, 0.0)
        };
        let contour = Contour::Ellipse;
        let photo = PhotoDessus::nouvelle(
            PointLocal {
                est: 0.0,
                nord: 0.0,
            },
            &pose,
            &contour,
        );
        let camera = Camera::nouvelle(photo, Sol::nouveau(None));
        let panorama =
            Panorama::depuis_rgba(64, 32, &[100, 100, 100, 255].repeat(64 * 32)).unwrap();
        let repere = Repere::autour(&camera);
        (
            dessiner(&camera, &[0.0; 6], &panorama, &repere, portee),
            repere,
        )
    }

    #[test]
    fn le_dessin_voit_hors_du_vehicule_et_juge_sur_jusqu_a_la_portee() {
        let (dessin, repere) = dessiner_sur_sol_plat(PORTEE_SURE);
        assert_eq!((repere.lignes, repere.colonnes), (833, 433));
        let pixel_a = |le_long: f64, en_travers: f64| {
            let l = ((le_long + DEMI_LONG) / PIXEL) as usize;
            let c = ((en_travers + DEMI_LARGE) / PIXEL) as usize;
            l * repere.colonnes + c
        };
        // Dans l'ellipse du véhicule (à 2 m devant la caméra) : non vu
        assert!(!dessin.vu[pixel_a(2.0, 0.0)] && !dessin.sur[pixel_a(2.0, 0.0)]);
        // Hors de l'ellipse (±5,8 m le long, ±2,9 m en travers) : vu
        assert!(dessin.vu[pixel_a(0.0, 3.5)] && dessin.sur[pixel_a(0.0, 3.5)]);
        assert!(dessin.vu[pixel_a(6.5, 0.0)] && dessin.sur[pixel_a(6.5, 0.0)]);
        // Vu mais pas sûr au-delà de 11 m (12 m devant, jusqu'au bord de la zone à 12,5 m)
        assert!(dessin.vu[pixel_a(12.0, 0.0)] && !dessin.sur[pixel_a(12.0, 0.0)]);
        // À 13 m de portée (le contrôle), il l'est
        let (large, _) = dessiner_sur_sol_plat(PORTEE_DU_CONTROLE);
        assert!(large.sur[pixel_a(12.0, 0.0)]);
        // Un panorama uni n'a aucun détail
        assert!(dessin.passe_haut.iter().all(|h| h.abs() < 1e-3));
    }

    #[test]
    fn dessiner_initial_correspond_aux_deux_portees() {
        use crate::dessus::contour::Contour;
        use crate::dessus::raccords::camera::Sol;
        use crate::dessus::scenes::une_pose;
        use crate::dessus::source::PhotoDessus;
        let pose = PoseDessus {
            niveau_sol: None,
            ..une_pose(2.0, 0.0, 0.0, 0.0)
        };
        let contour = Contour::Ellipse;
        let photo = PhotoDessus::nouvelle(
            PointLocal {
                est: 0.0,
                nord: 0.0,
            },
            &pose,
            &contour,
        );
        let camera = Camera::nouvelle(photo, Sol::nouveau(None));
        let panorama =
            Panorama::depuis_rgba(64, 32, &[100, 100, 100, 255].repeat(64 * 32)).unwrap();
        let repere = Repere::autour(&camera);
        let ajust = dessiner(&camera, &[0.0; 6], &panorama, &repere, PORTEE_SURE);
        let ctrl = dessiner(&camera, &[0.0; 6], &panorama, &repere, PORTEE_DU_CONTROLE);
        let initial = dessiner_initial(&camera, &panorama, &repere);
        assert_eq!(initial.vu, ajust.vu);
        assert_eq!(initial.vu, ctrl.vu);
        assert_eq!(initial.sur_ajustement, ajust.sur);
        assert_eq!(initial.sur_controle, ctrl.sur);
        assert_eq!(initial.passe_haut, ajust.passe_haut);
        assert_eq!(initial.passe_haut, ctrl.passe_haut);
    }

    #[test]
    fn la_moyenne_glissante_prolonge_les_bords() {
        let valeurs = [1.0_f32, 2.0, 3.0, 4.0, 5.0, 6.0];
        let m = moyenne_glissante(&valeurs, 2, 3, 1);
        // Ligne 0 : 1 2 3 puis ligne 1 : 4 5 6 ; colonnes prolongées : (1+1+2)/3, (1+2+3)/3, (2+3+3)/3 ; idem ligne 1
        let en_ligne = [4.0 / 3.0, 2.0, 8.0 / 3.0, 13.0 / 3.0, 5.0, 17.0 / 3.0];
        // Puis lignes : bords prolongés (avec deux lignes, chaque ligne voit 2 × elle-même + l'autre)
        let attendu: Vec<f32> = (0..6)
            .map(|k| {
                let (l, c) = (k / 3, k % 3);
                let autre = en_ligne[(1 - l) * 3 + c];
                ((2.0 * en_ligne[k] + autre) / 3.0) as f32
            })
            .collect();
        for (a, b) in m.iter().zip(&attendu) {
            assert!((a - b).abs() < 1e-5, "{m:?} {attendu:?}");
        }
    }

    #[test]
    fn le_passe_haut_ote_le_fond_et_laisse_le_detail() {
        // Un fond qui monte doucement plus un point brillant : le passe-haut garde le point, pas la pente
        let (lignes, colonnes) = (60, 60);
        let mut gris: Vec<f32> = (0..lignes * colonnes)
            .map(|k| (k % colonnes) as f32 * 0.5)
            .collect();
        gris[30 * colonnes + 30] += 40.0;
        let vue = vec![true; lignes * colonnes];
        let hp = passe_haut(&gris, &vue, lignes, colonnes);
        // 40 étalés sur 3 × 3 pixels, moins 40 étalés sur 27 × 27
        let attendu = 40.0 / 9.0 - 40.0 / 729.0;
        assert!(
            (hp[30 * colonnes + 30] - attendu).abs() < 0.01,
            "{}",
            hp[30 * colonnes + 30]
        );
        // Loin du point, à plus de 13 pixels : la pente seule, que le passe-haut ôte
        assert!(
            hp[45 * colonnes + 45].abs() < 1e-3,
            "{}",
            hp[45 * colonnes + 45]
        );
    }

    #[test]
    fn hors_de_la_zone_vue_le_passe_haut_est_nul() {
        let (lignes, colonnes) = (40, 40);
        let gris: Vec<f32> = (0..lignes * colonnes)
            .map(|k| ((k * 7) % 13) as f32)
            .collect();
        let vue: Vec<bool> = (0..lignes * colonnes).map(|k| k % colonnes < 20).collect();
        let hp = passe_haut(&gris, &vue, lignes, colonnes);
        assert!(hp.iter().zip(&vue).all(|(h, v)| *v || *h == 0.0));
        assert!(hp.iter().zip(&vue).any(|(h, v)| *v && *h != 0.0));
    }
}
