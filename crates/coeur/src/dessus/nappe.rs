// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Maillage du sol reconstitué sous le véhicule de la photo affichée ([`SousLeVehicule`]) : la part de chaque voisine y est
//! calculée une fois par sommet, au changement de photo ou de pose. La carte graphique n'a plus qu'à l'interpoler, et ne
//! dessine que là où il y a quelque chose à montrer. Affichage seulement : aucune mesure ne s'appuie dessus.
//!
//! Vu de la caméra, le maillage est fait de colonnes, celles du contour relevé, et d'anneaux : de la verticale de la photo au
//! bord du véhicule, puis jusqu'au bout du fondu.

use crate::dessus::contour::COLONNES;
use crate::dessus::masque::{FONDU_DU_CONTOUR, Reconstitution, SousLeVehicule, VOISINES_MAX};
use crate::dessus::tuiles::{Tuile, tuile_du_pixel};
use crate::repere::PointLocal;

/// Anneaux entre la verticale et le bord du véhicule, à pas égaux au sol : 0,25 m au plus devant le capot.
const ANNEAUX_SOUS_LE_VEHICULE: usize = 20;
/// Anneaux du fondu, à pas égaux en élévation.
const ANNEAUX_DU_FONDU: usize = 8;
/// Une part plus petite ne change pas une couleur sur 8 bits.
const PART_VISIBLE: f64 = 1.0 / 255.0;
const SOMMETS_PAR_COLONNE: usize = 1 + ANNEAUX_SOUS_LE_VEHICULE + ANNEAUX_DU_FONDU;
pub const SOMMETS: usize = COLONNES * SOMMETS_PAR_COLONNE;
/// Indices au plus dans les triangles d'une voisine.
pub const INDICES_MAX: usize = 6 * COLONNES * (SOMMETS_PAR_COLONNE - 1);

// Les triangles désignent leurs sommets sur 16 bits.
const _: () = assert!(SOMMETS <= u16::MAX as usize);

/// Un point du sol, en mètres depuis la photo affichée, sa hauteur au-dessus du sol de celle-ci, et ce que les voisines en
/// donnent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sommet {
    pub point: PointLocal,
    pub hauteur: f64,
    pub sol: Reconstitution,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Nappe {
    /// Colonne par colonne, de la verticale vers l'extérieur.
    pub sommets: Vec<Sommet>,
}

impl Nappe {
    /// Maillage de `sol`, sans tenir compte de sa limite ; `None` si le contour du véhicule n'est pas relevé.
    pub fn nouvelle(sol: &SousLeVehicule) -> Option<Self> {
        let sol = SousLeVehicule {
            limite: None,
            ..*sol
        };
        let cotes = sol.cotes_des_voisines();
        let mut sommets = Vec::with_capacity(SOMMETS);
        for colonne in 0..COLONNES {
            let u = colonne as f64 / COLONNES as f64;
            let bord = sol.photos.affichee.contour.elevation(u)?;
            let mut point = PointLocal {
                est: 0.0,
                nord: 0.0,
            };
            for elevation in elevations(bord) {
                let place = (u, 0.5 - elevation / 180.0);
                // Au-delà de l'horizon, le sommet reste sur le précédent : un triangle vide.
                let atteint = sol.point_vu(place);
                point = atteint.unwrap_or(point);
                let hauteur = sol.hauteur_du_sol(point);
                sommets.push(Sommet {
                    point,
                    hauteur,
                    sol: atteint.map_or_else(Reconstitution::default, |point| {
                        sol.reconstitution_avec_hauteur(point, hauteur, &cotes)
                    }),
                });
            }
        }
        Some(Self { sommets })
    }

    fn parcourir_triangles_visibles(&self, rang: usize, mut visite: impl FnMut([usize; 3])) {
        if rang >= VOISINES_MAX || self.sommets.len() < SOMMETS {
            return;
        }
        for colonne in 0..COLONNES {
            let (ici, a_cote) = (
                colonne * SOMMETS_PAR_COLONNE,
                (colonne + 1) % COLONNES * SOMMETS_PAR_COLONNE,
            );
            for anneau in 0..SOMMETS_PAR_COLONNE - 1 {
                let coins = [ici, a_cote, ici + 1, a_cote + 1].map(|coin| coin + anneau);
                for triangle in [[0, 1, 2], [2, 1, 3]] {
                    let sommets = triangle.map(|coin| coins[coin]);
                    if sommets
                        .iter()
                        .any(|&s| self.sommets[s].sol.parts[rang] > PART_VISIBLE)
                    {
                        visite(sommets);
                    }
                }
            }
        }
    }

    /// Triangles (trois indices de sommets chacun) où la part de la voisine `rang` se voit.
    pub fn triangles(&self, rang: usize) -> Vec<u16> {
        let mut indices = Vec::with_capacity(INDICES_MAX);
        self.parcourir_triangles_visibles(rang, |sommets| {
            indices.extend(sommets.map(|s| s as u16));
        });
        indices
    }

    /// Tuiles de chaque voisine de `sol` que lisent ses triangles (colonne, ligne, triées, sans doublon) ; `grilles` : (colonnes,
    /// lignes) de sa grille de tuiles, `None` si elle n'en a pas.
    pub fn tuiles(&self, sol: &SousLeVehicule, grilles: &[Option<(u32, u32)>]) -> Vec<Vec<Tuile>> {
        let de_la_voisine = |(rang, grille): (usize, &Option<(u32, u32)>)| {
            let Some((colonnes, lignes)) = *grille else {
                return Vec::new();
            };
            if rang >= sol.photos.voisines.len()
                || rang >= VOISINES_MAX
                || colonnes == 0
                || lignes == 0
            {
                return Vec::new();
            }
            let voisine = &sol.photos.voisines[rang];
            let mut lus = vec![false; self.sommets.len()];
            self.parcourir_triangles_visibles(rang, |sommets| {
                for sommet in sommets {
                    lus[sommet] = true;
                }
            });
            let mut tuiles: Vec<Tuile> = self
                .sommets
                .iter()
                .zip(lus)
                .filter(|(_, lu)| *lu)
                .map(|(sommet, _)| {
                    let Sommet {
                        point, sol: donne, ..
                    } = *sommet;
                    let lu = sol.point_etire(rang, point, donne.etirements[rang]);
                    let rayon = sol.rayon(voisine, lu);
                    tuile_du_pixel(voisine.projection().pixel(rayon), colonnes, lignes)
                })
                .collect();
            tuiles.sort_unstable();
            tuiles.dedup();
            tuiles
        };
        grilles.iter().enumerate().map(de_la_voisine).collect()
    }
}

/// Élévations (degrés) des sommets d'une colonne où le bord du véhicule est à `bord`.
fn elevations(bord: f64) -> impl Iterator<Item = f64> {
    let portee_du_bord = 1.0 / (-bord).to_radians().tan();
    let dessous = (0..=ANNEAUX_SOUS_LE_VEHICULE).map(move |anneau| {
        let portee = portee_du_bord * anneau as f64 / ANNEAUX_SOUS_LE_VEHICULE as f64;
        -1.0_f64.atan2(portee).to_degrees()
    });
    let fondu = (1..=ANNEAUX_DU_FONDU)
        .map(move |anneau| bord + FONDU_DU_CONTOUR * anneau as f64 / ANNEAUX_DU_FONDU as f64);
    dessous.chain(fondu)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dessus::contour::{CAPTUR, CLIO_5_BLANCHE, Contour};
    use crate::dessus::scenes::{terrain, une_pose};
    use crate::dessus::source::{PORTEE_VOISINE, PhotoDessus, Photos};
    use std::collections::BTreeSet;

    fn point(est: f64, nord: f64) -> PointLocal {
        PointLocal { est, nord }
    }

    /// Appelle `essai` pour deux véhicules et plusieurs écarts entre photos, caméra un peu penchée, route en pente et bosselée.
    fn sur_plusieurs_scenes(essai: impl Fn(&SousLeVehicule, &str)) {
        let relief = terrain(|est, nord| 0.02 * est - 0.04 * nord + 0.1 * (nord * 0.4).sin());
        for (contour, hauteur) in [(&CLIO_5_BLANCHE, 1.9), (&CAPTUR, 2.04)] {
            let contour = Contour::Releve(contour);
            for ecart in [4.0, 5.0, 7.0, 10.0] {
                let pose = une_pose(hauteur, 0.0, 1.0, -1.5);
                let photo = |nord| PhotoDessus::nouvelle(point(0.0, nord), &pose, &contour);
                let voisines = [photo(-ecart), photo(ecart)];
                let sol = SousLeVehicule {
                    photos: Photos {
                        affichee: photo(0.0),
                        voisines: &voisines,
                        sol: Some(&relief),
                    },
                    limite: None,
                };
                essai(&sol, &format!("{hauteur} m, écart de {ecart} m"));
            }
        }
    }

    /// Parts interpolées dans le triangle qui contient `p`, `None` hors du maillage.
    fn parts_interpolees(nappe: &Nappe, triangles: &[u16], p: PointLocal) -> Option<[f64; 2]> {
        triangles.as_chunks::<3>().0.iter().find_map(|triangle| {
            let [a, b, c] = [0, 1, 2].map(|k| nappe.sommets[usize::from(triangle[k])]);
            let aire = |p: PointLocal, q: PointLocal, r: PointLocal| {
                (q.est - p.est) * (r.nord - p.nord) - (q.nord - p.nord) * (r.est - p.est)
            };
            let total = aire(a.point, b.point, c.point);
            if total.abs() < 1e-12 {
                return None;
            }
            let poids = [
                aire(p, b.point, c.point) / total,
                aire(a.point, p, c.point) / total,
                aire(a.point, b.point, p) / total,
            ];
            poids.iter().all(|&poids| poids >= -1e-9).then(|| {
                std::array::from_fn(|k| {
                    poids[0] * a.sol.parts[k]
                        + poids[1] * b.sol.parts[k]
                        + poids[2] * c.sol.parts[k]
                })
            })
        })
    }

    /// `part` est entre les parts extrêmes que la règle donne à la voisine `rang` à moins de 0,4 m de `p`.
    fn entre_les_parts_voisines(
        sol: &SousLeVehicule,
        p: PointLocal,
        rang: usize,
        part: f64,
    ) -> bool {
        let parts: Vec<f64> = (-2..=2)
            .flat_map(|i| (-2..=2).map(move |j| (f64::from(i) * 0.2, f64::from(j) * 0.2)))
            .map(|(nord, est)| sol.parts(point(p.est + est, p.nord + nord))[rang])
            .collect();
        parts.iter().any(|&autour| autour <= part + 0.03)
            && parts.iter().any(|&autour| autour >= part - 0.03)
    }

    #[test]
    fn les_parts_interpolees_sont_celles_de_la_regle() {
        sur_plusieurs_scenes(|sol, scene| {
            let nappe = Nappe::nouvelle(sol).expect("contour relevé");
            assert_eq!(nappe.sommets.len(), SOMMETS);
            let tous: Vec<u16> = {
                let mut tous = nappe.triangles(0);
                tous.extend(nappe.triangles(1));
                tous
            };
            let (mut ecarts, mut nombre) = (Vec::new(), 0);
            for (i, j) in (-23..=23).flat_map(|i| (-23..=23).map(move |j| (i, j))) {
                let p = point(f64::from(j) * 0.3 + 0.03, f64::from(i) * 0.3 + 0.07);
                // Une voisine cesse de compter net à la limite de sa portée, où les mailles font jusqu'à 1,2 m
                let au_bout_de_la_portee = sol.photos.voisines.iter().any(|voisine| {
                    let distance = p.est.hypot(p.nord - voisine.position.nord);
                    (distance - PORTEE_VOISINE).abs() < 1.0
                });
                if au_bout_de_la_portee {
                    continue;
                }
                let exactes = sol.parts(p);
                let lues = parts_interpolees(&nappe, &tous, p).unwrap_or_default();
                nombre += usize::from(exactes.iter().sum::<f64>() > 0.0);
                for k in [0, 1] {
                    let ecart = (exactes[k] - lues[k]).abs();
                    ecarts.push(ecart);
                    // Un bord franc (là où aucune voisine ne voit plus) est adouci sur une maille : jamais plus loin
                    assert!(
                        ecart < 0.03 || entre_les_parts_voisines(sol, p, k, lues[k]),
                        "{scene} {p:?} : {lues:?}, {exactes:?}"
                    );
                }
            }
            ecarts.sort_unstable_by(f64::total_cmp);
            assert!(nombre > 100, "{scene} : {nombre}");
            assert!(ecarts[ecarts.len() * 95 / 100] < 0.01, "{scene}");
        });
    }

    #[test]
    fn le_vehicule_reste_entierement_couvert() {
        sur_plusieurs_scenes(|sol, scene| {
            let nappe = Nappe::nouvelle(sol).expect("contour relevé");
            for sommet in &nappe.sommets {
                if sol.photos.affichee.cache(sommet.point, sol.photos.sol) {
                    let total: f64 = sommet.sol.parts.iter().sum();
                    let exact: f64 = sol.parts(sommet.point).iter().sum();
                    assert!((total - exact).abs() < 1e-9, "{scene} {sommet:?}");
                }
            }
        });
    }

    #[test]
    fn les_tuiles_demandees_sont_toutes_celles_qui_se_voient_et_guere_plus() {
        sur_plusieurs_scenes(|sol, scene| {
            let nappe = Nappe::nouvelle(sol).expect("contour relevé");
            let demandees = nappe.tuiles(sol, &[Some((16, 8)); 2]);
            for (rang, voisine) in sol.photos.voisines.iter().enumerate() {
                let mut vues = BTreeSet::new();
                for (i, j) in (-75..=75).flat_map(|i| (-75..=75).map(move |j| (i, j))) {
                    let p = point(f64::from(j) * 0.2, f64::from(i) * 0.2);
                    if sol.parts(p)[rang] > 0.02 {
                        let pixel = voisine.projection().pixel(sol.rayon(voisine, p));
                        vues.insert(tuile_du_pixel(pixel, 16, 8));
                    }
                }
                let demandees = &demandees[rang];
                assert!(
                    vues.iter().all(|tuile| demandees.contains(tuile)),
                    "{scene}"
                );
                assert!(
                    demandees.len() <= vues.len() + 3,
                    "{scene} : {demandees:?} {vues:?}"
                );
                assert!((1..=12).contains(&demandees.len()), "{scene}");
            }
            assert_eq!(nappe.tuiles(sol, &[None; 2]), vec![Vec::new(); 2]);
        });
    }

    #[test]
    fn sans_contour_releve_il_n_y_a_pas_de_maillage() {
        let pose = une_pose(1.9, 0.0, 0.0, 0.0);
        let sol = SousLeVehicule {
            photos: Photos {
                affichee: PhotoDessus::nouvelle(point(0.0, 0.0), &pose, &Contour::Ellipse),
                voisines: &[],
                sol: None,
            },
            limite: None,
        };
        assert_eq!(Nappe::nouvelle(&sol), None);
    }

    #[test]
    fn nappe_supporte_les_indices_hors_bornes_et_grilles_vides() {
        let pose = une_pose(1.9, 0.0, 0.0, 0.0);
        let contour = Contour::Releve(&CLIO_5_BLANCHE);
        let photo = |nord| PhotoDessus::nouvelle(point(0.0, nord), &pose, &contour);
        let voisines = [photo(-5.0), photo(5.0)];
        let sol = SousLeVehicule {
            photos: Photos {
                affichee: photo(0.0),
                voisines: &voisines,
                sol: None,
            },
            limite: None,
        };
        let nappe = Nappe::nouvelle(&sol).expect("contour relevé");
        assert!(nappe.triangles(2).is_empty());
        assert_eq!(
            nappe.tuiles(&sol, &[Some((0, 0)), Some((16, 8)), Some((16, 8))])[0],
            Vec::new()
        );
        assert_eq!(
            nappe.tuiles(&sol, &[Some((0, 0)), Some((16, 8)), Some((16, 8))])[2],
            Vec::new()
        );
    }
}
