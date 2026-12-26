// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Route en remblai synthétique, pour les essais du graphique, de la légende et de la carte.

use coeur::precision::position_inconnue;
use coeur::profil::{Carrefour, Lecture, Lue, Origine, Profil, Route, Terrain, Troncon};
use coeur::repere::{PointLocal, vers_geographique};
use geo::geodesie::wgs84_vers_lambert93;

use super::etat::{Calcule, calculer_le_releve};
use super::lecture::{Releve, TablierDuNuage};
use super::preferences::Preferences;
use super::recalage::{Poignee, Recalage, Reperes};
use super::scene::{Police, Sujet};
use crate::photo::essais::fiche_a_360;

/// Route droite vers le nord, en dévers de 3 % vers la droite ; à 3,5 m, un talus à 50 % qui descend de 2 m puis un fond
/// plat à droite, un accotement plat à gauche. Un peu plus haute devant la photo.
fn altitude(p: PointLocal) -> f64 {
    let route = 250.0 + 0.01 * p.nord;
    let chaussee = -0.03 * p.est.clamp(-3.5, 3.5);
    let talus = -0.5 * (p.est - 3.5).clamp(0.0, 4.0);
    route + chaussee + talus
}

pub fn releve_en_remblai() -> Releve {
    releve(&[troncon_de_la_route(-150.0, 150.0, 0)], altitude)
}

fn troncon_de_la_route(debut: f64, fin: f64, niveau: i32) -> Troncon {
    Troncon {
        ligne: [debut, fin]
            .map(|nord| PointLocal { est: 0.0, nord })
            .to_vec(),
        nom: Some("D70".to_owned()),
        rue: None,
        nature: "Route à 1 chaussée".to_owned(),
        importance: "3".to_owned(),
        niveau,
        carrossable: true,
    }
}

fn releve(troncons: &[Troncon], du_terrain: impl Fn(PointLocal) -> f64) -> Releve {
    releve_avec(troncons, du_terrain, false)
}

fn releve_avec(
    troncons: &[Troncon],
    du_terrain: impl Fn(PointLocal) -> f64,
    ponts_autorises: bool,
) -> Releve {
    releve_nomme(troncons, du_terrain, ponts_autorises, &[])
}

fn releve_nomme(
    troncons: &[Troncon],
    du_terrain: impl Fn(PointLocal) -> f64,
    ponts_autorises: bool,
    noms_de_ponts: &[(PointLocal, String)],
) -> Releve {
    let (route, sur_un_pont) =
        Route::de_la_photo_avec(troncons, Some(0.0), ponts_autorises, noms_de_ponts)
            .expect("route");
    let lecture = Lecture::preparer(&route, Origine::Camera);
    let terrain = Terrain {
        lidar_hd: lecture
            .points()
            .into_iter()
            .map(|p| Some(du_terrain(p)))
            .collect(),
        rge_alti: None,
    };
    Releve {
        sur_un_pont,
        tablier_rtk: None,
        tablier_du_nuage: TablierDuNuage::Attendu,
        photo: fiche_a_360(Some(0.0)),
        position: position_inconnue(),
        route,
        lecture,
        terrain,
        eau: Lue::default(),
    }
}

/// Le terrain du remblai, creusé de 10 m entre les nord 22 et 38 : ce que le LiDAR donne sous un ouvrage.
fn altitude_au_creux(p: PointLocal) -> f64 {
    altitude(p)
        - if (22.0..=38.0).contains(&p.nord) {
            10.0
        } else {
            0.0
        }
}

/// Un pont de la BD TOPO au nord de la photo (niveau 1, de 20 à 40 m) : le profil en long y pose un tablier.
pub fn releve_sur_un_pont() -> Releve {
    releve(
        &[
            troncon_de_la_route(-150.0, 20.0, 0),
            troncon_de_la_route(20.0, 40.0, 1),
        ],
        altitude_au_creux,
    )
}

/// Le même creux, sans pont dans la BD TOPO : un creux comblé au profil en long.
pub fn releve_sur_un_creux() -> Releve {
    releve(&[troncon_de_la_route(-150.0, 150.0, 0)], altitude_au_creux)
}

/// Le terrain du remblai, creusé de 10 m sous la photo (entre les nord -6 et 6) : le fond franchi sous un tablier.
fn altitude_au_creux_centre(p: PointLocal) -> f64 {
    altitude(p)
        - if (-6.0..=6.0).contains(&p.nord) {
            10.0
        } else {
            0.0
        }
}

/// La photo posée sur un pont : la BD TOPO le pose de -8 à 8 m, le LiDAR lit dessous le fond franchi (creusé de
/// 10 m) : la plateforme des travers couverts se pose sur le tablier.
pub fn releve_sur_le_tablier() -> Releve {
    releve_avec(
        &[
            troncon_de_la_route(-150.0, -8.0, 0),
            troncon_de_la_route(-8.0, 8.0, 1),
            troncon_de_la_route(8.0, 150.0, 0),
        ],
        altitude_au_creux_centre,
        true,
    )
}

/// Points du tablier de ce pont, en Lambert 93 : 8 m de large, bordures de 12 cm à 3 m de l'axe de la route.
pub fn points_du_tablier(releve: &Releve) -> Vec<[f64; 3]> {
    let pas = |k: i32| f64::from(k) * 0.2;
    (-20..=20)
        .flat_map(|i| (-40..=40).map(move |j| (pas(i), pas(j))))
        .map(|(est, nord)| {
            let p = wgs84_vers_lambert93(vers_geographique(
                PointLocal { est, nord },
                releve.photo.position,
            ));
            let bordure = if est.abs() > 3.1 { 0.12 } else { 0.0 };
            [p.x, p.y, altitude(PointLocal { est: 0.0, nord }) + bordure]
        })
        .collect()
}

/// Le même pont, nommé dans la BD TOPO (le toponyme posé au milieu) : son nom apparaît aux graphiques.
pub fn releve_sur_le_pont_nomme() -> Releve {
    releve_nomme(
        &[
            troncon_de_la_route(-150.0, -8.0, 0),
            troncon_de_la_route(-8.0, 8.0, 1),
            troncon_de_la_route(8.0, 150.0, 0),
        ],
        altitude_au_creux_centre,
        true,
        &[(
            PointLocal {
                est: 0.0,
                nord: 0.0,
            },
            "pont de la Vouge".to_owned(),
        )],
    )
}

/// Un pont plus long que la grille du profil en long (±50 m) : son tablier dépasse les bords du graphique.
pub fn releve_sur_un_grand_pont() -> Releve {
    releve_avec(
        &[
            troncon_de_la_route(-150.0, -60.0, 0),
            troncon_de_la_route(-60.0, 60.0, 1),
            troncon_de_la_route(60.0, 150.0, 0),
        ],
        altitude_au_creux,
        true,
    )
}

pub fn profil_en_remblai() -> Profil {
    Cas::en_remblai().calcule.profil
}

/// Profil calculé et préférences modifiables.
pub struct Cas {
    pub releve: Releve,
    pub calcule: Calcule,
    pub preferences: Preferences,
    pub recalage: Recalage,
    pub carrefour: Option<Carrefour>,
}

impl Cas {
    pub fn en_remblai() -> Self {
        Self::depuis(releve_en_remblai())
    }

    /// Le même cas, sur un pont de la BD TOPO creusé dessous : tablier et fond franchi au profil en long.
    pub fn sur_un_pont() -> Self {
        Self::depuis(releve_sur_un_pont())
    }

    /// Le même cas, sur un creux sans pont dans la BD TOPO : creux comblé au profil en long.
    pub fn sur_un_creux() -> Self {
        Self::depuis(releve_sur_un_creux())
    }

    /// La photo posée sur un pont de la BD TOPO, le fond franchi lu dessous : plateforme posée sur le tablier.
    pub fn sur_le_tablier() -> Self {
        Self::depuis(releve_sur_le_tablier())
    }

    /// Le même pont, nommé dans la BD TOPO.
    pub fn sur_le_pont_nomme() -> Self {
        Self::depuis(releve_sur_le_pont_nomme())
    }

    /// Un pont plus long que la grille du profil en long : la plateforme y est coupée aux bords.
    pub fn sur_un_grand_pont() -> Self {
        Self::depuis(releve_sur_un_grand_pont())
    }

    fn depuis(releve: Releve) -> Self {
        let preferences = Preferences::default();
        Self {
            calcule: calculer_le_releve(&releve, &preferences, &Recalage::default())
                .expect("profil"),
            releve,
            preferences,
            recalage: Recalage::default(),
            carrefour: None,
        }
    }

    pub fn recalculer(&mut self) {
        self.calcule =
            calculer_le_releve(&self.releve, &self.preferences, &self.recalage).expect("profil");
    }

    pub fn reperes(&self) -> Reperes<'_> {
        Reperes {
            profil: &self.calcule.profil,
            coupes: &self.calcule.coupes,
            recalage: &self.recalage,
        }
    }

    /// Glisse une poignée jusqu'à `abscisse` et recalcule.
    pub fn regler(&mut self, poignee: Poignee, abscisse: f64) {
        if let Some(recalage) = self.reperes().poser(poignee, abscisse) {
            self.recalage = recalage;
            self.recalculer();
        }
    }

    pub fn sujet(&self) -> Sujet<'_> {
        Sujet {
            profil: &self.calcule.profil,
            coupes: &self.calcule.coupes,
            etendue: &self.calcule.etendue,
            origine: self.releve.lecture.origine,
            hauteur_camera: 1.9,
            carrefour: self.carrefour.as_ref(),
            abords_de_pont: false,
            sur_un_pont: self.releve.sur_un_pont,
            nuage: None,
            preferences: &self.preferences,
            recalage: &self.recalage,
        }
    }
}

/// Largeur d'un texte sans police : un peu plus que la moitié de sa taille par caractère.
pub fn largeur_approchee(texte: &str, police: Police) -> f32 {
    0.56 * police.taille * texte.chars().count() as f32
}
