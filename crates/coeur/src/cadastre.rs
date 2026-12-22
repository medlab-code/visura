// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Parcelle cadastrale regardée par une photo, porté de `web-measures` (`src/carte.js` : `parcelScene`, `firstParcel`,
//! `parcelMiddle` ; `py/web_app.py::view_point`).
//!
//! C'est la première que coupe la visée en partant de la caméra. Celle où se tient la caméra (cour, chemin privé) est
//! écartée : elle est signalée à part.

use geo::geodesie::LonLat;

use crate::calage::Calage;
use crate::repere::{PointLocal, vers_geographique, vers_local};
use crate::sig::projection::direction_dans_photo;

/// Portée de la visée (m) : au-delà, la photo ne montre plus assez la parcelle.
pub const PORTEE_M: f64 = 50.0;
/// Hauteur de l'étiquette de la parcelle au-dessus du sol (m).
pub const HAUTEUR_ETIQUETTE_M: f64 = 1.5;
/// Précision de la recherche des limites latérales d'une parcelle (degrés).
const PRECISION_LIMITE_DEG: f64 = 0.01;

/// Côté d'une parcelle, en mètres depuis la caméra.
struct Cote {
    parcelle: usize,
    depart: PointLocal,
    vecteur: PointLocal,
}

impl Cote {
    /// Distance à laquelle la visée de direction `(est, nord)` coupe ce côté.
    fn distance(&self, est: f64, nord: f64) -> Option<f64> {
        let (a, e) = (self.depart, self.vecteur);
        let determinant = est * e.nord - nord * e.est;
        if determinant == 0.0 {
            return None;
        }
        let distance = (a.est * e.nord - a.nord * e.est) / determinant;
        let part = (a.est * nord - a.nord * est) / determinant;
        ((0.0..=PORTEE_M).contains(&distance) && (0.0..=1.0).contains(&part)).then_some(distance)
    }
}

/// Parcelles proches d'une caméra, désignées par leur indice dans la liste donnée.
pub struct Scene {
    camera: LonLat,
    cotes: Vec<Cote>,
    sous_la_camera: Vec<usize>,
}

impl Scene {
    /// Chaque parcelle est donnée par ses anneaux, contours et trous.
    pub fn nouvelle<'a>(
        camera: LonLat,
        parcelles: impl IntoIterator<Item = &'a [Vec<LonLat>]>,
    ) -> Self {
        let mut scene = Self {
            camera,
            cotes: Vec::new(),
            sous_la_camera: Vec::new(),
        };
        for (indice, anneaux) in parcelles.into_iter().enumerate() {
            scene.ajouter(indice, anneaux);
        }
        // Les parcelles de la caméra sont connues une fois toutes lues.
        let sous_la_camera = &scene.sous_la_camera;
        scene
            .cotes
            .retain(|cote| !sous_la_camera.contains(&cote.parcelle));
        scene
    }

    fn ajouter(&mut self, parcelle: usize, anneaux: &[Vec<LonLat>]) {
        let mut dedans = false;
        for anneau in anneaux {
            let sommets: Vec<PointLocal> =
                anneau.iter().map(|&p| vers_local(p, self.camera)).collect();
            for (i, &b) in sommets.iter().enumerate() {
                let a = sommets[(i + sommets.len() - 1) % sommets.len()];
                let vecteur = PointLocal {
                    est: b.est - a.est,
                    nord: b.nord - a.nord,
                };
                // Règle pair-impair, le long d'une demi-droite vers l'est
                if (a.nord > 0.0) != (b.nord > 0.0)
                    && a.est - vecteur.est * a.nord / vecteur.nord > 0.0
                {
                    dedans = !dedans;
                }
                if a_portee(a, b) {
                    self.cotes.push(Cote {
                        parcelle,
                        depart: a,
                        vecteur,
                    });
                }
            }
        }
        if dedans {
            self.sous_la_camera.push(parcelle);
        }
    }

    /// Parcelle où se tient la caméra ; aucune sur la voie publique.
    pub fn parcelle_de_la_camera(&self) -> Option<usize> {
        self.sous_la_camera.first().copied()
    }

    /// Parcelle regardée au cap `cap` (degrés) ; aucune à moins de [`PORTEE_M`] mètres : `None`.
    pub fn parcelle_visee(&self, cap: f64) -> Option<usize> {
        self.premiere(cap).map(|(parcelle, _)| parcelle)
    }

    /// Première parcelle coupée au cap `cap`, et sa distance.
    fn premiere(&self, cap: f64) -> Option<(usize, f64)> {
        let (est, nord) = cap.to_radians().sin_cos();
        self.cotes
            .iter()
            .filter_map(|cote| Some((cote.parcelle, cote.distance(est, nord)?)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// Milieu de la partie de la parcelle visée au cap `cap` que la caméra voit directement : celui du segment qui joint
    /// ses deux limites latérales. Il ne dépend pas du cap tant que la même parcelle reste visée.
    pub fn milieu_de_la_visee(&self, cap: f64) -> Option<LonLat> {
        let (parcelle, _) = self.premiere(cap)?;
        let gauche = self.limite(parcelle, cap, -1.0)?;
        let droite = self.limite(parcelle, cap, 1.0)?;
        let milieu = PointLocal {
            est: (gauche.est + droite.est) / 2.0,
            nord: (gauche.nord + droite.nord) / 2.0,
        };
        Some(vers_geographique(milieu, self.camera))
    }

    /// Dernier point de `parcelle` rencontré en premier quand la visée tourne depuis `cap` dans le sens `sens` (±1).
    fn limite(&self, parcelle: usize, cap: f64, sens: f64) -> Option<PointLocal> {
        let vue = |cap: f64| self.parcelle_visee(cap) == Some(parcelle);
        let mut dedans = cap;
        let mut dehors = None;
        for tour in 1..=180 {
            let essai = cap + sens * f64::from(tour);
            if !vue(essai) {
                dehors = Some(essai);
                break;
            }
            dedans = essai;
        }
        while let Some(limite) = dehors
            && (limite - dedans).abs() > PRECISION_LIMITE_DEG
        {
            let milieu = (dedans + limite) / 2.0;
            if vue(milieu) {
                dedans = milieu;
            } else {
                dehors = Some(milieu);
            }
        }
        let (_, distance) = self.premiere(dedans)?;
        let (est, nord) = dedans.to_radians().sin_cos();
        Some(PointLocal {
            est: distance * est,
            nord: distance * nord,
        })
    }
}

/// Faux si la boîte du côté est tout entière au-delà de la portée.
fn a_portee(a: PointLocal, b: PointLocal) -> bool {
    let ecart = |a: f64, b: f64| a.min(b).max(-a.max(b)).max(0.0);
    ecart(a.est, b.est).hypot(ecart(a.nord, b.nord)) <= PORTEE_M
}

/// Caméra d'une photo, pour y placer un point du terrain.
pub struct Camera<'a> {
    pub position: LonLat,
    /// Hauteur au-dessus du sol (m).
    pub hauteur: f64,
    /// Cap du centre de la photo (degrés).
    pub cap: f64,
    pub id_photo: &'a str,
    pub calage: &'a Calage,
}

/// Direction `(cap en degrés, élévation en degrés)`, calage compris, de l'étiquette posée [`HAUTEUR_ETIQUETTE_M`] mètres
/// au-dessus du sol en `point`. `denivele` : altitude du sol sous la caméra moins celle du sol en `point`.
pub fn direction_de_l_etiquette(camera: &Camera, point: LonLat, denivele: f64) -> (f64, f64) {
    let local = vers_local(point, camera.position);
    let (lacet, tangage) = direction_dans_photo(
        local.est,
        local.nord,
        camera.hauteur + denivele - HAUTEUR_ETIQUETTE_M,
        local.est.hypot(local.nord),
        camera.cap,
        camera.id_photo,
        camera.calage,
    );
    (
        (camera.cap + lacet.to_degrees()).rem_euclid(360.0),
        tangage.to_degrees(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAMERA: LonLat = LonLat {
        lon: 5.04,
        lat: 47.32,
    };

    /// Rectangle de `(est, nord)` min à `(est, nord)` max, en mètres depuis la caméra.
    fn rectangle(min: (f64, f64), max: (f64, f64)) -> Vec<LonLat> {
        [min, (max.0, min.1), max, (min.0, max.1), min]
            .into_iter()
            .map(|(est, nord)| vers_geographique(PointLocal { est, nord }, CAMERA))
            .collect()
    }

    fn scene(parcelles: &[Vec<Vec<LonLat>>]) -> Scene {
        Scene::nouvelle(CAMERA, parcelles.iter().map(Vec::as_slice))
    }

    /// Rue nord-sud de 10 m de large : à l'est, deux parcelles côte à côte et une troisième derrière.
    fn rue() -> Vec<Vec<Vec<LonLat>>> {
        vec![
            vec![rectangle((5.0, -10.0), (25.0, 10.0))],
            vec![rectangle((5.0, 10.0), (25.0, 30.0))],
            vec![rectangle((25.0, -10.0), (45.0, 10.0))],
        ]
    }

    #[test]
    fn la_premiere_parcelle_coupee_est_visee() {
        let scene = scene(&rue());
        assert_eq!(scene.parcelle_visee(90.0), Some(0), "pas celle de derrière");
        assert_eq!(scene.parcelle_visee(450.0), Some(0), "cap au-delà de 360°");
        assert_eq!(scene.parcelle_visee(20.0), Some(1));
        assert_eq!(scene.parcelle_visee(270.0), None, "rien de l'autre côté");
        assert_eq!(scene.parcelle_de_la_camera(), None, "sur la voie publique");
    }

    #[test]
    fn rien_au_dela_de_la_portee() {
        let pres = [vec![rectangle((49.0, -5.0), (60.0, 5.0))]];
        let loin = [vec![rectangle((51.0, -5.0), (60.0, 5.0))]];
        assert_eq!(scene(&pres).parcelle_visee(90.0), Some(0));
        assert_eq!(scene(&loin).parcelle_visee(90.0), None);
    }

    #[test]
    fn la_parcelle_de_la_camera_est_signalee_mais_pas_visee() {
        let mut parcelles = rue();
        parcelles.push(vec![rectangle((-5.0, -40.0), (5.0, 40.0))]);
        let scene = scene(&parcelles);
        assert_eq!(scene.parcelle_de_la_camera(), Some(3));
        assert_eq!(scene.parcelle_visee(90.0), Some(0));
    }

    #[test]
    fn la_camera_dans_un_trou_n_est_pas_dans_la_parcelle() {
        let anneaux = vec![
            rectangle((-20.0, -20.0), (20.0, 20.0)),
            rectangle((-8.0, -8.0), (8.0, 8.0)),
        ];
        let scene = scene(&[anneaux]);
        assert_eq!(scene.parcelle_de_la_camera(), None);
        assert_eq!(scene.parcelle_visee(0.0), Some(0));
    }

    #[test]
    fn le_milieu_est_celui_de_la_facade_quel_que_soit_le_cap() {
        let scene = scene(&rue());
        for cap in [40.0, 90.0, 130.0] {
            if scene.parcelle_visee(cap) != Some(0) {
                continue;
            }
            let milieu = scene.milieu_de_la_visee(cap).expect("visée");
            let local = vers_local(milieu, CAMERA);
            // Façade de (5, −10) à (5, 10)
            assert!((local.est - 5.0).abs() < 0.02, "cap {cap} : {local:?}");
            assert!(local.nord.abs() < 0.02, "cap {cap} : {local:?}");
        }
        assert_eq!(scene.milieu_de_la_visee(270.0), None);
    }

    #[test]
    fn un_grand_mur_vu_jusqu_a_la_portee_a_son_milieu_devant() {
        let scene = scene(&[vec![rectangle((5.0, -500.0), (600.0, 500.0))]]);
        let milieu = scene.milieu_de_la_visee(100.0).expect("visée");
        let local = vers_local(milieu, CAMERA);
        assert!((local.est - 5.0).abs() < 0.05, "{local:?}");
        assert!(local.nord.abs() < 0.2, "{local:?}");
    }

    #[test]
    fn l_etiquette_est_a_sa_hauteur_au_dessus_du_sol() {
        let calage = Calage::default();
        let camera = Camera {
            position: CAMERA,
            hauteur: 2.5,
            cap: 80.0,
            id_photo: "photo",
            calage: &calage,
        };
        let point = vers_geographique(
            PointLocal {
                est: 10.0,
                nord: 0.0,
            },
            CAMERA,
        );
        let (cap, elevation) = direction_de_l_etiquette(&camera, point, 0.0);
        assert!((cap - 90.0).abs() < 1e-6, "{cap}");
        // 1 m plus bas que la caméra, à 10 m
        assert!((elevation + 0.1_f64.atan().to_degrees()).abs() < 1e-6);
        // Sol 1 m plus haut sous le point : l'étiquette est à hauteur de caméra.
        let (_, elevation) = direction_de_l_etiquette(&camera, point, -1.0);
        assert!(elevation.abs() < 1e-6, "{elevation}");
    }
}
