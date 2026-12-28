// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Ce que l'utilisateur pose sur le sol. Les décalages (m) sont positifs à droite du véhicule depuis la ligne de
//! référence ; les abscisses (m) courent le long de cette ligne depuis le droit de la caméra, positives devant.

use serde::{Deserialize, Serialize};

use crate::simulation::lignes::TypeLigne;
use crate::simulation::modeles::{Gamme, Modele};

/// Largeur, en unités u, de la ligne qui borde une bande cyclable (IISR 7e partie, art. 114-3 : T3 de 5u).
pub const LARGEUR_LIGNE_DE_BANDE_U: f64 = 5.0;

/// Largeur (m) d'une bande cyclable posée : choix de Visura, la largeur recommandée usuelle.
const LARGEUR_DE_BANDE: f64 = 1.5;
/// Intervalle (m) entre les figurines d'une bande posée : choix de Visura.
const INTERVALLE_DES_FIGURINES: f64 = 25.0;
/// Largeur (u) et décalage (m) d'une ligne posée : choix de Visura.
const LARGEUR_DE_LIGNE_U: f64 = 3.0;
const DECALAGE_DE_LIGNE: f64 = -0.30;
/// Abscisse et décalage (m) d'une marque posée : choix de Visura, visible devant le véhicule.
const ABSCISSE_DE_MARQUE: f64 = 10.0;
const DECALAGE_DE_MARQUE: f64 = -0.75;
/// Abscisse et décalage (m) d'un panneau posé : choix de Visura, sur l'accotement à 2 m du bord (IISR 1re partie,
/// art. 8 i), du côté opposé aux marques.
const ABSCISSE_DE_PANNEAU: f64 = 15.0;
const DECALAGE_DE_PANNEAU: f64 = 2.0;
/// Hauteur (m) sous le panneau : IISR 1re partie, art. 9 a.
const HAUTEUR_SOUS_PANNEAU: f64 = 1.0;
/// Rotation (degrés) vers l'extérieur de la route : choix de Visura, l'art. 8 a la veut légère.
const ROTATION_DE_PANNEAU: f64 = 3.0;

/// Marquage d'un seul tenant, dessiné d'après un fichier SVG.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Motif {
    Velo,
    VeloFleche,
    VeloEncadre,
    VeloEncadreBarre,
    DoublesChevronsVelo,
    FlecheDirecte,
    FlecheGauche,
    FlecheDroite,
    FlecheRabattement,
}

impl Motif {
    pub const TOUS: [Self; 9] = [
        Self::Velo,
        Self::VeloFleche,
        Self::VeloEncadre,
        Self::VeloEncadreBarre,
        Self::DoublesChevronsVelo,
        Self::FlecheDirecte,
        Self::FlecheGauche,
        Self::FlecheDroite,
        Self::FlecheRabattement,
    ];

    pub fn nom(self) -> &'static str {
        match self {
            Self::Velo => "vélo",
            Self::VeloFleche => "vélo et flèche",
            Self::VeloEncadre => "vélo encadré",
            Self::VeloEncadreBarre => "vélo encadré barré",
            Self::DoublesChevronsVelo => "doubles chevrons et vélo",
            Self::FlecheDirecte => "flèche tout droit",
            Self::FlecheGauche => "flèche à gauche",
            Self::FlecheDroite => "flèche à droite",
            Self::FlecheRabattement => "flèche de rabattement",
        }
    }

    /// (largeur, longueur) en mètres, d'après `catalogue-marquage.json` de `ressources-iisr` (IISR 7e partie,
    /// art. 115-3 et 118-1, annexes B et D).
    pub fn dimensions(self) -> (f64, f64) {
        match self {
            Self::Velo => (0.8, 1.28),
            Self::VeloFleche => (0.8, 3.48),
            Self::VeloEncadre | Self::VeloEncadreBarre => (1.1, 1.95),
            Self::DoublesChevronsVelo => (0.8, 2.38),
            Self::FlecheDirecte => (0.7, 4.0),
            Self::FlecheGauche | Self::FlecheDroite => (1.0, 4.0),
            Self::FlecheRabattement => (0.879, 6.0),
        }
    }

    /// Nom du fichier SVG, sans dossier.
    pub fn fichier(self) -> &'static str {
        match self {
            Self::Velo => "D1-velo.svg",
            Self::VeloFleche => "D1-velo-fleche.svg",
            Self::VeloEncadre => "D1-velo-encadre.svg",
            Self::VeloEncadreBarre => "D1-velo-encadre-barre.svg",
            Self::DoublesChevronsVelo => "D1-doubles-chevrons-velo.svg",
            Self::FlecheDirecte => "B2-tout-droit.svg",
            Self::FlecheGauche => "B2-tourne-a-gauche.svg",
            Self::FlecheDroite => "B2-tourne-a-droite.svg",
            Self::FlecheRabattement => "B1-rabattement-droite.svg",
        }
    }
}

/// Bande cyclable contre la ligne de référence, côté chaussée.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct BandeCyclable {
    /// Du bord d'enrobé au bord proche de la ligne (m).
    pub largeur: f64,
    pub figurines: bool,
    /// Entre deux figurines (m).
    pub intervalle: f64,
    /// `None` : bout de la ligne de référence.
    pub debut: Option<f64>,
    pub fin: Option<f64>,
}

impl Default for BandeCyclable {
    fn default() -> Self {
        Self {
            largeur: LARGEUR_DE_BANDE,
            figurines: true,
            intervalle: INTERVALLE_DES_FIGURINES,
            debut: None,
            fin: None,
        }
    }
}

/// D'où se compte le décalage d'une ligne.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Appui {
    /// De la ligne de référence.
    #[default]
    Bord,
    /// Du milieu de la largeur laissée aux voitures ([`crate::simulation::milieu`]).
    Milieu,
}

/// Ligne longitudinale.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ligne {
    pub type_ligne: TypeLigne,
    /// En unités u.
    pub largeur_u: f64,
    /// De l'axe de la ligne.
    pub decalage: f64,
    /// `None` : bout de la ligne de référence.
    pub debut: Option<f64>,
    pub fin: Option<f64>,
    #[serde(default)]
    pub appui: Appui,
}

impl Default for Ligne {
    fn default() -> Self {
        Self {
            type_ligne: TypeLigne::T2,
            largeur_u: LARGEUR_DE_LIGNE_U,
            decalage: DECALAGE_DE_LIGNE,
            debut: None,
            fin: None,
            appui: Appui::Bord,
        }
    }
}

/// Motif isolé.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Marque {
    pub motif: Motif,
    /// De son centre, comme l'abscisse.
    pub decalage: f64,
    pub abscisse: f64,
    /// Lue en venant de l'autre sens.
    pub retournee: bool,
}

impl Default for Marque {
    fn default() -> Self {
        Self {
            motif: Motif::Velo,
            decalage: DECALAGE_DE_MARQUE,
            abscisse: ABSCISSE_DE_MARQUE,
            retournee: false,
        }
    }
}

/// Ce qui est dessiné sur une place d'un support.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Dessin {
    Modele(Modele),
    /// Rang dans la liste des dessins importés de la séance.
    Importe(u32),
}

/// Exemplaires d'un panneau alignés le long de la référence, abscisses croissantes.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Repetition {
    /// Exemplaires en tout.
    pub nombre: u32,
    /// Entre deux exemplaires (m).
    pub intervalle: f64,
}

/// Panneaux d'un même support, et leur place.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Panneau {
    /// De haut en bas.
    pub dessins: [Option<Dessin>; 3],
    pub gamme: Gamme,
    /// Du pied, comme l'abscisse.
    pub decalage: f64,
    pub abscisse: f64,
    /// Hauteur (m) de l'accotement par rapport au sol prolongé de la chaussée.
    pub pied: f64,
    /// Du pied au bas du dernier dessin (m).
    pub hauteur: f64,
    /// Degrés, positive vers l'extérieur de la route.
    pub rotation: f64,
    /// Lu en venant de l'autre sens.
    pub retourne: bool,
    pub repetition: Option<Repetition>,
}

impl Default for Panneau {
    fn default() -> Self {
        Self {
            dessins: [Some(Dessin::Modele(Modele::default())), None, None],
            gamme: Gamme::Normale,
            decalage: DECALAGE_DE_PANNEAU,
            abscisse: ABSCISSE_DE_PANNEAU,
            pied: 0.0,
            hauteur: HAUTEUR_SOUS_PANNEAU,
            rotation: ROTATION_DE_PANNEAU,
            retourne: false,
            repetition: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Objet {
    Bande(BandeCyclable),
    Ligne(Ligne),
    Marque(Marque),
    Panneau(Panneau),
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ObjetPose {
    pub objet: Objet,
    pub visible: bool,
}

/// Largeur (m) d'une ligne de `largeur_u` unités u, u valant `u_cm` cm.
pub fn largeur_de_ligne(largeur_u: f64, u_cm: f64) -> f64 {
    largeur_u * u_cm / 100.0
}

/// Largeur (m) de chaussée qui reste entre les bandes cyclables visibles et leurs lignes.
pub fn largeur_restante(chaussee: f64, objets: &[ObjetPose], u_cm: f64) -> f64 {
    let ligne = largeur_de_ligne(LARGEUR_LIGNE_DE_BANDE_U, u_cm);
    let prise: f64 = objets
        .iter()
        .filter(|pose| pose.visible)
        .filter_map(|pose| match pose.objet {
            Objet::Bande(bande) => Some(bande.largeur + ligne),
            Objet::Ligne(_) | Objet::Marque(_) | Objet::Panneau(_) => None,
        })
        .sum();
    chaussee - prise
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_largeur_restante_deduit_les_bandes_visibles() {
        let bande = |visible| ObjetPose {
            objet: Objet::Bande(BandeCyclable::default()),
            visible,
        };
        let ligne = ObjetPose {
            objet: Objet::Ligne(Ligne::default()),
            visible: true,
        };
        let restante = largeur_restante(7.10, &[bande(true), bande(false), ligne], 5.0);
        assert!((restante - 5.35).abs() < 1e-9, "{restante}");
    }

    #[test]
    fn un_objet_pose_se_relit() {
        let pose = ObjetPose {
            objet: Objet::Marque(Marque::default()),
            visible: true,
        };
        let texte = serde_json::to_string(&pose).expect("écriture");
        assert_eq!(serde_json::from_str::<ObjetPose>(&texte).ok(), Some(pose));
    }

    #[test]
    fn un_panneau_pose_se_relit() {
        let pose = ObjetPose {
            objet: Objet::Panneau(Panneau {
                dessins: [Some(Dessin::Importe(2)), None, None],
                repetition: Some(Repetition {
                    nombre: 4,
                    intervalle: 10.0,
                }),
                ..Panneau::default()
            }),
            visible: true,
        };
        let texte = serde_json::to_string(&pose).expect("écriture");
        assert_eq!(serde_json::from_str::<ObjetPose>(&texte).ok(), Some(pose));
    }
}
