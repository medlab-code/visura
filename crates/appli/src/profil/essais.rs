// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Route en remblai synthétique, pour les essais du graphique, de la légende et de la carte.

use coeur::precision::position_inconnue;
use coeur::profil::{Carrefour, Lecture, Lue, Origine, Profil, Route, Terrain, Troncon};
use coeur::repere::PointLocal;

use super::etat::{Calcule, calculer_le_releve};
use super::lecture::Releve;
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
    let troncon = Troncon {
        ligne: [-150.0, 150.0]
            .map(|nord| PointLocal { est: 0.0, nord })
            .to_vec(),
        nom: Some("D70".to_owned()),
        nature: "Route à 1 chaussée".to_owned(),
        importance: "3".to_owned(),
        niveau: 0,
        carrossable: true,
    };
    let route = Route::de_la_photo(&[troncon], Some(0.0)).expect("route");
    let lecture = Lecture::preparer(&route, Origine::Camera);
    let terrain = Terrain {
        lidar_hd: lecture
            .points()
            .into_iter()
            .map(|p| Some(altitude(p)))
            .collect(),
        rge_alti: None,
    };
    Releve {
        photo: fiche_a_360(Some(0.0)),
        position: position_inconnue(),
        route,
        lecture,
        terrain,
        eau: Lue::default(),
    }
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
        let releve = releve_en_remblai();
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
            preferences: &self.preferences,
            recalage: &self.recalage,
        }
    }
}

/// Largeur d'un texte sans police : un peu plus que la moitié de sa taille par caractère.
pub fn largeur_approchee(texte: &str, police: Police) -> f32 {
    0.56 * police.taille * texte.chars().count() as f32
}
