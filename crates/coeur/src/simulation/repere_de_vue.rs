// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Un aménagement se partage entre plusieurs photos : chaque vue a son repère, son origine le long de la route et son
//! sens. Abscisse d'aménagement = origine + sens × abscisse de la vue ; décalage d'aménagement = sens × décalage de la
//! vue.

use geo::geodesie::LonLat;
use serde::{Deserialize, Serialize};

use crate::repere::{PointLocal, vers_local};
use crate::simulation::courbe::Courbe;
use crate::simulation::objets::{Objet, ObjetPose};

/// Écart (m) entre les bords de deux vues au-delà duquel ce ne sont sans doute pas les mêmes : choix de Visura.
pub const ECART_ENTRE_BORDS_MAX: f64 = 2.5;
/// Demi-pas (m) de la tangente à la référence : choix de Visura.
const DEMI_PAS_DE_TANGENTE: f64 = 0.5;

/// Place d'une vue dans son aménagement.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct RepereDeVue {
    /// Abscisse (m), dans l'aménagement, du droit de la caméra.
    pub origine: f64,
    /// +1, ou −1 pour une photo prise dans l'autre sens de circulation.
    pub sens: f64,
}

impl Default for RepereDeVue {
    fn default() -> Self {
        Self {
            origine: 0.0,
            sens: 1.0,
        }
    }
}

/// Au dixième de millimètre : un aller-retour rend exactement les valeurs arrondies.
fn arrondi(metres: f64) -> f64 {
    (metres * 1e4).round() / 1e4
}

impl RepereDeVue {
    pub fn abscisse_dans_l_amenagement(self, vue: f64) -> f64 {
        arrondi(self.origine + self.sens * vue)
    }

    pub fn abscisse_dans_la_vue(self, amenagement: f64) -> f64 {
        arrondi(self.sens * (amenagement - self.origine))
    }

    /// Abscisse, dans la vue, du zéro de l'aménagement.
    pub fn zero(self) -> f64 {
        self.abscisse_dans_la_vue(0.0)
    }

    pub fn vers_l_amenagement(self, pose: ObjetPose) -> ObjetPose {
        self.convertir(pose, |a| self.abscisse_dans_l_amenagement(a))
    }

    pub fn vers_la_vue(self, pose: ObjetPose) -> ObjetPose {
        self.convertir(pose, |a| self.abscisse_dans_la_vue(a))
    }

    fn convertir(self, mut pose: ObjetPose, abscisse: impl Fn(f64) -> f64) -> ObjetPose {
        let inverse = self.sens < 0.0;
        let decalage = |d: f64| arrondi(self.sens * d);
        let bornes = |debut: Option<f64>, fin: Option<f64>| {
            let (debut, fin) = (debut.map(&abscisse), fin.map(&abscisse));
            if inverse { (fin, debut) } else { (debut, fin) }
        };
        match &mut pose.objet {
            Objet::Bande(bande) => (bande.debut, bande.fin) = bornes(bande.debut, bande.fin),
            Objet::Ligne(ligne) => {
                (ligne.debut, ligne.fin) = bornes(ligne.debut, ligne.fin);
                ligne.decalage = decalage(ligne.decalage);
            }
            Objet::Aplat(aplat) => {
                (aplat.debut, aplat.fin) = bornes(aplat.debut, aplat.fin);
                aplat.decalage = decalage(aplat.decalage);
            }
            Objet::Marque(marque) => {
                marque.abscisse = abscisse(marque.abscisse);
                marque.decalage = decalage(marque.decalage);
                marque.retournee ^= inverse;
            }
            Objet::Panneau(panneau) => {
                // Les exemplaires vont en croissant : en sens inverse, le premier est l'ancien dernier
                let premier = if inverse {
                    panneau.abscisses().last().unwrap_or(panneau.abscisse)
                } else {
                    panneau.abscisse
                };
                panneau.abscisse = abscisse(premier);
                panneau.decalage = decalage(panneau.decalage);
                panneau.retourne ^= inverse;
                if inverse {
                    // La droite d'une vue est la gauche de l'autre ; soustraire évite un zéro négatif
                    panneau.inclinaison = 0.0 - panneau.inclinaison;
                }
            }
        }
        pose
    }
}

/// Courbe d'une ligne de référence géographique, dans le repère local autour de `origine`.
fn courbe_locale(reference: &[LonLat], origine: LonLat) -> Option<Courbe> {
    let points: Vec<PointLocal> = reference.iter().map(|&p| vers_local(p, origine)).collect();
    Courbe::des_sommets(&points)
}

/// Repère d'une vue dont la caméra est en `camera` et regarde au cap `cap` (degrés), d'après une autre vue : sa ligne
/// de référence, son repère et la position `droit_de_l_autre` de sa caméra. `None` sans ligne de référence.
pub fn rattacher(
    reference_de_l_autre: &[LonLat],
    autre: RepereDeVue,
    droit_de_l_autre: LonLat,
    camera: LonLat,
    cap: f64,
) -> Option<RepereDeVue> {
    let courbe = courbe_locale(reference_de_l_autre, droit_de_l_autre)?;
    let droit = courbe
        .projeter(vers_local(droit_de_l_autre, droit_de_l_autre))
        .0;
    let ici = courbe.projeter(vers_local(camera, droit_de_l_autre)).0;
    let avant = courbe.point(ici - DEMI_PAS_DE_TANGENTE, 0.0);
    let apres = courbe.point(ici + DEMI_PAS_DE_TANGENTE, 0.0);
    let (sin, cos) = cap.to_radians().sin_cos();
    let meme_sens = (apres.est - avant.est) * sin + (apres.nord - avant.nord) * cos >= 0.0;
    let origine = autre.origine + autre.sens * (ici - droit);
    Some(RepereDeVue {
        origine: (origine * 100.0).round() / 100.0,
        sens: if meme_sens { autre.sens } else { -autre.sens },
    })
}

/// Écart médian (m) entre deux lignes de référence là où elles se font face ; `None` si elles ne se recouvrent pas.
pub fn ecart_entre_bords(une: &[LonLat], autre: &[LonLat]) -> Option<f64> {
    let origine = *une.first()?;
    let courbe = courbe_locale(une, origine)?;
    let mut ecarts: Vec<f64> = autre
        .iter()
        .filter_map(|&p| {
            let (s, decalage) = courbe.projeter(vers_local(p, origine));
            (0.0..=courbe.longueur())
                .contains(&s)
                .then_some(decalage.abs())
        })
        .collect();
    ecarts.sort_by(f64::total_cmp);
    ecarts.get(ecarts.len() / 2).copied()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repere::vers_geographique;
    use crate::simulation::essais::{PHOTO, sur_la_route};
    use crate::simulation::objets::{
        Aplat, AuCarrefour, BandeCyclable, Ligne, Marque, Panneau, Repetition,
    };
    use crate::simulation::reference::Reference;

    fn pose(objet: Objet) -> ObjetPose {
        ObjetPose {
            objet,
            visible: true,
            gardees: Default::default(),
        }
    }

    fn objets() -> [ObjetPose; 5] {
        [
            pose(Objet::Bande(BandeCyclable {
                debut: Some(-3.0),
                fin: None,
                ..BandeCyclable::default()
            })),
            pose(Objet::Ligne(Ligne {
                debut: Some(5.5),
                fin: Some(40.0),
                ..Ligne::default()
            })),
            pose(Objet::Marque(Marque::default())),
            pose(Objet::Panneau(Panneau {
                repetition: Some(Repetition {
                    nombre: 4,
                    intervalle: 10.0,
                }),
                inclinaison: 1.5,
                ..Panneau::default()
            })),
            pose(Objet::Aplat(Aplat {
                debut: Some(5.5),
                fin: Some(40.0),
                ..Aplat::default()
            })),
        ]
    }

    #[test]
    fn un_objet_fait_l_aller_retour_dans_les_deux_sens() {
        for sens in [1.0, -1.0] {
            let repere = RepereDeVue {
                origine: 12.34,
                sens,
            };
            for objet in objets() {
                let dans = repere.vers_l_amenagement(objet);
                assert_eq!(repere.vers_la_vue(dans), objet, "{sens}");
            }
        }
    }

    #[test]
    fn au_carrefour_le_lieu_fait_l_aller_retour_sans_changer() {
        let carrefour =
            AuCarrefour::face_a(vers_geographique(sur_la_route(None, 20.0), PHOTO), PHOTO);
        let objet = pose(Objet::Panneau(Panneau {
            carrefour: Some(carrefour),
            ..Panneau::default()
        }));
        for sens in [1.0, -1.0] {
            let repere = RepereDeVue {
                origine: 12.34,
                sens,
            };
            let dans = repere.vers_l_amenagement(objet);
            let Objet::Panneau(panneau) = dans.objet else {
                panic!()
            };
            assert_eq!(panneau.carrefour, Some(carrefour), "{sens}");
            assert_eq!(repere.vers_la_vue(dans), objet, "{sens}");
        }
    }

    #[test]
    fn en_sens_inverse_les_bouts_s_echangent_et_la_serie_part_de_son_dernier() {
        let repere = RepereDeVue {
            origine: 100.0,
            sens: -1.0,
        };
        let [bande, ligne, marque, panneau, aplat] =
            objets().map(|o| repere.vers_l_amenagement(o).objet);
        let Objet::Aplat(aplat) = aplat else { panic!() };
        assert_eq!((aplat.debut, aplat.fin), (Some(60.0), Some(94.5)));
        assert_eq!(aplat.decalage, 0.75);
        let Objet::Bande(bande) = bande else { panic!() };
        assert_eq!((bande.debut, bande.fin), (None, Some(103.0)));
        let Objet::Ligne(ligne) = ligne else { panic!() };
        assert_eq!((ligne.debut, ligne.fin), (Some(60.0), Some(94.5)));
        assert_eq!(ligne.decalage, 0.3);
        let Objet::Marque(marque) = marque else {
            panic!()
        };
        assert!(marque.retournee && marque.abscisse == 90.0);
        let Objet::Panneau(panneau) = panneau else {
            panic!()
        };
        // Exemplaires à 15, 25, 35 et 45 m devant la vue
        assert_eq!((panneau.abscisse, panneau.decalage), (55.0, -2.0));
        assert!(panneau.retourne && panneau.rotation == Panneau::default().rotation);
        assert_eq!(panneau.inclinaison, -1.5);
    }

    /// Ligne de référence d'une vue dont la caméra est à l'abscisse `droit` de la route, à 3 m à droite de l'axe.
    fn vue(rayon: Option<f64>, droit: f64, sens: f64) -> (Vec<LonLat>, LonLat, f64, Reference) {
        let camera = sur_la_route(rayon, droit);
        let avant = sur_la_route(rayon, droit + sens);
        let cap = (avant.est - camera.est)
            .atan2(avant.nord - camera.nord)
            .to_degrees();
        // Le même bord pour toutes les vues : à l'est de l'axe parcouru vers le nord
        let route: Vec<PointLocal> = (-20..=40)
            .map(|k| sur_la_route(rayon, f64::from(k) * 2.5))
            .collect();
        let axe = Courbe::par(&route).expect("route");
        let bord: Vec<PointLocal> = (0..=20)
            .map(|k| {
                let p = axe.point(50.0 + droit - 40.0 + f64::from(k) * 5.0, 3.0);
                PointLocal {
                    est: p.est - camera.est,
                    nord: p.nord - camera.nord,
                }
            })
            .collect();
        let reference = Reference::nouvelle(&bord, cap).expect("référence");
        let position = vers_geographique(camera, PHOTO);
        (
            reference.geographique(position, 1.0),
            position,
            cap,
            reference,
        )
    }

    /// Place au sol, depuis [`PHOTO`], d'un panneau de la vue.
    fn au_sol(reference: &Reference, camera: LonLat, panneau: &Panneau) -> PointLocal {
        let courbe = reference.courbe();
        let droit = courbe
            .projeter(PointLocal {
                est: 0.0,
                nord: 0.0,
            })
            .0;
        let p = courbe.point(droit + panneau.abscisse, panneau.decalage);
        let camera = vers_local(camera, PHOTO);
        PointLocal {
            est: camera.est + p.est,
            nord: camera.nord + p.nord,
        }
    }

    #[test]
    fn deux_vues_donnent_la_meme_place_au_sol() {
        for rayon in [None, Some(150.0), Some(-150.0)] {
            let (bord_a, camera_a, _, reference_a) = vue(rayon, 0.0, 1.0);
            for (droit, sens) in [(22.0, 1.0), (30.0, -1.0)] {
                let (bord_b, camera_b, cap_b, reference_b) = vue(rayon, droit, sens);
                let a = RepereDeVue::default();
                let b = rattacher(&bord_a, a, camera_a, camera_b, cap_b).expect("rattaché");
                assert_eq!(b.sens, sens, "{rayon:?}");
                assert!((b.origine - droit).abs() < 0.8, "{rayon:?} {}", b.origine);
                let dans_a = pose(Objet::Panneau(Panneau {
                    abscisse: 35.0,
                    decalage: 2.0,
                    ..Panneau::default()
                }));
                let Objet::Panneau(dans_b) = b.vers_la_vue(a.vers_l_amenagement(dans_a)).objet
                else {
                    panic!()
                };
                let Objet::Panneau(dans_a) = dans_a.objet else {
                    panic!()
                };
                let une = au_sol(&reference_a, camera_a, &dans_a);
                let autre = au_sol(&reference_b, camera_b, &dans_b);
                let ecart = (une.est - autre.est).hypot(une.nord - autre.nord);
                assert!(ecart < 0.8, "{rayon:?} {sens} : {ecart}");
                assert!(ecart_entre_bords(&bord_a, &bord_b).expect("face à face") < 0.1);
            }
        }
    }

    #[test]
    fn l_autre_bord_se_voit_a_son_ecart() {
        let ligne = |est: f64, sud: f64, nord: f64| -> Vec<LonLat> {
            [sud, nord]
                .map(|n| vers_geographique(PointLocal { est, nord: n }, PHOTO))
                .into()
        };
        let un = ligne(3.0, 0.0, 60.0);
        let autre: Vec<LonLat> = (0..=20)
            .map(|k| {
                let nord = f64::from(k) * 3.0;
                vers_geographique(PointLocal { est: -3.2, nord }, PHOTO)
            })
            .collect();
        let ecart = ecart_entre_bords(&un, &autre).expect("face à face");
        assert!((ecart - 6.2).abs() < 0.01 && ecart > ECART_ENTRE_BORDS_MAX);
        assert_eq!(ecart_entre_bords(&un, &ligne(3.0, 100.0, 120.0)), None);
        assert_eq!(ecart_entre_bords(&un, &[]), None);
    }
}
