// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Tuiles HD utiles à une voisine : celles de son panorama qui montrent le sol caché par le véhicule de la photo affichée
//! et que [`crate::dessus::source`] attribue à cette voisine.
//!
//! Le sol caché est échantillonné au pas de [`PAS_ECHANTILLON`] sur l'emprise du cadre, avec le relief si la grille est
//! disponible. Chaque point attribué à une voisine est projeté dans son panorama par la même [`Projection`] que le rendu.
//! Pour que l'interpolation au bord d'une tuile ne manque pas, les tuiles touchées par les points voisins à ±1 pas
//! (est, nord) sont ajoutées, sans anneau entier de tuiles.
//!
//! Étude de référence : `docs/VUE-DU-DESSUS.md` § 3quater (calcul indépendant en Python, pas de 0,05 m).

use std::collections::BTreeSet;

use crate::dessus::cadre::Cadre;
use crate::dessus::masque::SousLeVehicule;
use crate::dessus::source::{PORTEE_VOISINE, PhotoDessus, Source, choisir_source};
use crate::dessus::terrain::Grille;
use crate::repere::PointLocal;

/// Pas (m) de l'échantillonnage du sol caché : choix de Visura (la finesse des tuiles est de 2 à 9 cm au sol).
pub const PAS_ECHANTILLON: f64 = 0.10;

/// Demi-côté (m) du carré, autour de la caméra, où le masque de la visionneuse se cherche : il va jusqu'à 7 m, fondu compris.
const DEMI_COTE_DU_MASQUE: f64 = 7.5;

/// Tuile (colonne, ligne) d'une grille de panorama ; la ligne 0 est en haut.
pub type Tuile = (u32, u32);

/// Tuile qui contient le pixel normalisé (`x`, `y`) dans [0, 1] d'une grille de `colonnes` × `lignes` tuiles.
fn tuile_du_pixel((x, y): (f64, f64), colonnes: u32, lignes: u32) -> Tuile {
    let colonne = (x * f64::from(colonnes))
        .floor()
        .rem_euclid(f64::from(colonnes));
    let ligne = (y * f64::from(lignes))
        .floor()
        .clamp(0.0, f64::from(lignes - 1));
    (colonne as u32, ligne as u32)
}

/// Points (mètres depuis la photo affichée) du cadre au pas [`PAS_ECHANTILLON`], dans la portée de la vue.
fn points_du_cadre(cadre: &Cadre) -> impl Iterator<Item = PointLocal> {
    let (sin, cos) = cadre.axe.to_radians().sin_cos();
    let demi_long = (cadre.demi_long / PAS_ECHANTILLON).floor() as i32;
    let demi_large = (cadre.demi_large / PAS_ECHANTILLON).floor() as i32;
    (-demi_long..=demi_long)
        .flat_map(move |i| (-demi_large..=demi_large).map(move |j| (i, j)))
        .map(move |(i, j)| {
            let (le_long, en_travers) = (
                f64::from(i) * PAS_ECHANTILLON,
                f64::from(j) * PAS_ECHANTILLON,
            );
            PointLocal {
                est: le_long * sin + en_travers * cos,
                nord: le_long * cos - en_travers * sin,
            }
        })
        .filter(|p| p.est.hypot(p.nord) <= PORTEE_VOISINE)
}

/// Le point et ses quatre voisins à ±1 pas en est et en nord.
fn point_et_voisins(p: PointLocal) -> [PointLocal; 5] {
    let decale = |est: f64, nord: f64| PointLocal {
        est: p.est + est,
        nord: p.nord + nord,
    };
    [
        p,
        decale(PAS_ECHANTILLON, 0.0),
        decale(-PAS_ECHANTILLON, 0.0),
        decale(0.0, PAS_ECHANTILLON),
        decale(0.0, -PAS_ECHANTILLON),
    ]
}

/// Tuiles utiles de chaque voisine, dans l'ordre de `voisines` (colonne, ligne, triées, sans doublon). `sol` : terrain
/// autour de la photo affichée, `None` en sol plat ; `grilles` : (colonnes, lignes) de la grille de tuiles du panorama
/// entier de chaque voisine (une par voisine, elles peuvent différer), `None` si la voisine n'a pas de tuiles : aucune
/// tuile utile.
pub fn tuiles_utiles(
    affichee: &PhotoDessus,
    voisines: &[PhotoDessus],
    sol: Option<&Grille>,
    cadre: &Cadre,
    grilles: &[Option<(u32, u32)>],
) -> Vec<Vec<Tuile>> {
    debug_assert_eq!(voisines.len(), grilles.len());
    let mut tuiles = vec![BTreeSet::new(); voisines.len()];
    for point in points_du_cadre(cadre) {
        let Source::Voisine(rang) = choisir_source(point, sol, affichee, voisines) else {
            continue;
        };
        let Some((colonnes, lignes)) = grilles[rang] else {
            continue;
        };
        let voisine = &voisines[rang];
        for p in point_et_voisins(point) {
            let vers_le_sol = voisine.vers_le_sol(p, sol);
            let pixel = voisine.projection().pixel(vers_le_sol);
            tuiles[rang].insert(tuile_du_pixel(pixel, colonnes, lignes));
        }
    }
    tuiles
        .into_iter()
        .map(|ensemble| ensemble.into_iter().collect())
        .collect()
}

/// Tuiles utiles de chaque voisine pour masquer le véhicule dans la visionneuse : celles du sol dont elle donne une part
/// ([`SousLeVehicule::parts`]). `grilles` : comme [`tuiles_utiles`].
pub fn tuiles_du_masque(sol: &SousLeVehicule, grilles: &[Option<(u32, u32)>]) -> Vec<Vec<Tuile>> {
    let voisines = sol.photos.voisines;
    debug_assert_eq!(voisines.len(), grilles.len());
    let mut tuiles = vec![BTreeSet::new(); voisines.len()];
    let demi_cote = (DEMI_COTE_DU_MASQUE / PAS_ECHANTILLON) as i32;
    for (i, j) in
        (-demi_cote..=demi_cote).flat_map(|i| (-demi_cote..=demi_cote).map(move |j| (i, j)))
    {
        let point = PointLocal {
            est: f64::from(j) * PAS_ECHANTILLON,
            nord: f64::from(i) * PAS_ECHANTILLON,
        };
        let parts = sol.parts(point);
        for (rang, voisine) in voisines.iter().enumerate() {
            let (true, Some((colonnes, lignes))) = (parts[rang] > 0.0, grilles[rang]) else {
                continue;
            };
            for p in point_et_voisins(point) {
                let pixel = voisine.projection().pixel(sol.rayon(voisine, p));
                tuiles[rang].insert(tuile_du_pixel(pixel, colonnes, lignes));
            }
        }
    }
    tuiles
        .into_iter()
        .map(|ensemble| ensemble.into_iter().collect())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dessus::cadre::cadre;
    use crate::dessus::contour::{CAPTUR, CLIO_5_BLANCHE, Contour};
    use crate::dessus::scenes::une_pose;
    use crate::dessus::source::Photos;
    use geo::geodesie::LonLat;

    const POSITION: LonLat = LonLat {
        lon: 5.0,
        lat: 47.0,
    };

    fn point(est: f64, nord: f64) -> PointLocal {
        PointLocal { est, nord }
    }

    /// Tuiles des deux voisines, à `pas` m devant et derrière, en ligne droite vers le nord, sol plat, grille 16 × 8.
    fn tuiles_en_ligne_droite(hauteur: f64, contour: &Contour, pas: f64) -> Vec<Vec<Tuile>> {
        let pose = une_pose(hauteur, 0.0, 0.0, 0.0);
        let affichee = PhotoDessus::nouvelle(point(0.0, 0.0), &pose, contour);
        let voisines = [
            PhotoDessus::nouvelle(point(0.0, pas), &pose, contour),
            PhotoDessus::nouvelle(point(0.0, -pas), &pose, contour),
        ];
        let cadre = cadre(POSITION, 0.0, false, false);
        tuiles_utiles(&affichee, &voisines, None, &cadre, &[Some((16, 8)); 2])
    }

    fn nombres(tuiles: &[Vec<Tuile>]) -> Vec<usize> {
        tuiles.iter().map(Vec::len).collect()
    }

    /// Valeurs de référence : `/tmp/etude-d3/tuiles.py` (pas de 0,05 m, tuiles exactes sans marge), 16 × 8, sol plat.
    #[test]
    fn nombre_de_tuiles_a_5_m_comme_l_etude_de_reference() {
        let clio = nombres(&tuiles_en_ligne_droite(
            1.90,
            &Contour::Releve(&CLIO_5_BLANCHE),
            5.0,
        ));
        let captur = nombres(&tuiles_en_ligne_droite(
            2.04,
            &Contour::Releve(&CAPTUR),
            5.0,
        ));
        for (obtenu, reference) in [(clio, [6, 7]), (captur, [8, 8])] {
            for (n, r) in obtenu.iter().zip(reference) {
                assert!(
                    (r..=r + 2).contains(n),
                    "{n} tuiles pour {r} de référence (marge de 2 au plus)"
                );
            }
        }
    }

    #[test]
    fn les_tuiles_de_la_vue_et_du_masque_reunies_tiennent_dans_les_12_couches_d_une_voisine() {
        for (contour, hauteur) in [
            (Contour::Releve(&CLIO_5_BLANCHE), 1.90),
            (Contour::Releve(&CAPTUR), 2.04),
        ] {
            for pas in [4.0, 5.0, 7.0, 10.0] {
                let pose = une_pose(hauteur, 0.0, 0.0, 0.0);
                let photo = |nord| PhotoDessus::nouvelle(point(0.0, nord), &pose, &contour);
                let voisines = [photo(pas), photo(-pas)];
                let sol = SousLeVehicule {
                    photos: Photos {
                        affichee: photo(0.0),
                        voisines: &voisines,
                        sol: None,
                    },
                    montee: [0.0; 2],
                    limite: None,
                };
                let masque = tuiles_du_masque(&sol, &[Some((16, 8)); 2]);
                let vue = tuiles_en_ligne_droite(hauteur, &contour, pas);
                for rang in 0..2 {
                    let mut ensemble = masque[rang].clone();
                    ensemble.extend(&vue[rang]);
                    ensemble.sort_unstable();
                    ensemble.dedup();
                    assert!(
                        (1..=12).contains(&ensemble.len()),
                        "{pas} m : {}",
                        ensemble.len()
                    );
                }
            }
        }
    }

    #[test]
    fn les_tuiles_sont_dans_la_moitie_basse_du_panorama() {
        for tuiles in tuiles_en_ligne_droite(1.90, &Contour::Releve(&CLIO_5_BLANCHE), 5.0) {
            assert!(tuiles.iter().all(|&(c, l)| c < 16 && (4..8).contains(&l)));
            assert!(tuiles.windows(2).all(|w| w[0] < w[1]));
        }
    }

    #[test]
    fn sans_voisine_il_n_y_a_pas_de_tuile() {
        let pose = une_pose(1.9, 0.0, 0.0, 0.0);
        let contour = Contour::Releve(&CLIO_5_BLANCHE);
        let affichee = PhotoDessus::nouvelle(point(0.0, 0.0), &pose, &contour);
        let cadre = cadre(POSITION, 0.0, false, false);
        assert!(tuiles_utiles(&affichee, &[], None, &cadre, &[]).is_empty());
    }

    #[test]
    fn une_voisine_a_10_m_serait_a_peine_utile_et_une_voisine_hors_de_portee_aucune() {
        let tuiles = tuiles_en_ligne_droite(1.90, &Contour::Releve(&CLIO_5_BLANCHE), 20.0);
        assert_eq!(nombres(&tuiles), [0, 0]);
    }

    #[test]
    fn le_relief_est_pris_en_compte() {
        // Sol à 0,8 m au-dessus du sol sous la caméra (niveau 300 m) : plus près de l'horizon, le véhicule en cache moins
        let pose = une_pose(1.9, 0.0, 0.0, 0.0);
        let contour = Contour::Releve(&CLIO_5_BLANCHE);
        let affichee = PhotoDessus::nouvelle(point(0.0, 0.0), &pose, &contour);
        let voisines = [PhotoDessus::nouvelle(point(0.0, -5.0), &pose, &contour)];
        let cadre = cadre(POSITION, 0.0, false, false);
        let grille = Grille::nouvelle(31, vec![300.8; 31 * 31]).unwrap();
        let plat = tuiles_utiles(&affichee, &voisines, None, &cadre, &[Some((16, 8))]);
        let en_pente = tuiles_utiles(
            &affichee,
            &voisines,
            Some(&grille),
            &cadre,
            &[Some((16, 8))],
        );
        assert_ne!(plat, en_pente);
        assert!(en_pente[0].len() <= plat[0].len());
    }

    #[test]
    fn chaque_voisine_a_sa_grille_et_une_voisine_sans_tuiles_n_en_demande_pas() {
        let pose = une_pose(1.9, 0.0, 0.0, 0.0);
        let contour = Contour::Releve(&CLIO_5_BLANCHE);
        let affichee = PhotoDessus::nouvelle(point(0.0, 0.0), &pose, &contour);
        let voisines = [
            PhotoDessus::nouvelle(point(0.0, 5.0), &pose, &contour),
            PhotoDessus::nouvelle(point(0.0, -5.0), &pose, &contour),
        ];
        let cadre = cadre(POSITION, 0.0, false, false);
        let fine = tuiles_utiles(&affichee, &voisines, None, &cadre, &[Some((16, 8)); 2]);
        let mixte = tuiles_utiles(
            &affichee,
            &voisines,
            None,
            &cadre,
            &[Some((16, 8)), Some((8, 4))],
        );
        assert_eq!(
            fine[0], mixte[0],
            "la grille de l'une ne change pas l'autre"
        );
        assert!(mixte[1].iter().all(|&(c, l)| c < 8 && l < 4));
        assert!(mixte[1].len() < fine[1].len());
        let sans = tuiles_utiles(&affichee, &voisines, None, &cadre, &[Some((16, 8)), None]);
        assert!(sans[1].is_empty());
        assert_eq!(sans[0], fine[0]);
    }

    /// Mesure ponctuelle (`cargo test -p coeur --release mesure_du_temps -- --ignored --nocapture`, seule, sans autre
    /// compilation en même temps) : durée de `tuiles_utiles` sur un maillage en relief, grille 16 × 8, 5 m de pas.
    #[test]
    #[ignore = "mesure ponctuelle, en --release"]
    fn mesure_du_temps_de_tuiles_utiles_en_relief() {
        let pose = une_pose(1.9, 0.0, 0.0, 0.0);
        let contour = Contour::Releve(&CLIO_5_BLANCHE);
        let affichee = PhotoDessus::nouvelle(point(0.0, 0.0), &pose, &contour);
        let voisines = [
            PhotoDessus::nouvelle(point(0.0, 5.0), &pose, &contour),
            PhotoDessus::nouvelle(point(0.0, -5.0), &pose, &contour),
        ];
        let altitudes = (0..31 * 31)
            .map(|k| {
                let (est, nord) = ((k % 31) as f64 - 15.0, (k / 31) as f64 - 15.0);
                300.0 + 0.05 * est + 0.08 * nord + 0.01 * est * est
            })
            .collect();
        let grille = Grille::nouvelle(31, altitudes).unwrap();
        let cadre = cadre(POSITION, 0.0, false, false);
        let grilles = [Some((16, 8)); 2];
        let essais = 20;
        let debut = std::time::Instant::now();
        for _ in 0..essais {
            std::hint::black_box(tuiles_utiles(
                &affichee,
                &voisines,
                Some(&grille),
                &cadre,
                &grilles,
            ));
        }
        println!(
            "tuiles_utiles en relief : {:.1} ms (moyenne de {essais})",
            debut.elapsed().as_secs_f64() * 1000.0 / f64::from(essais)
        );
    }
}
