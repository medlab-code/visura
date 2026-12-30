// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Panneaux à texte saisi (`docs/SIMULATION.md` § 3.13) : une saisie donne un SVG au 1:5 et sa taille réelle, ou
//! pourquoi elle est refusée. Porté du générateur Python de `ressources-iisr` (`outils/direction_iisr`), qui reste la
//! référence : mêmes règles, mêmes arrondis, sans les symboles ni les encarts.
//!
//! Un fichier par rôle : `agglomeration` (EB10, EB20), `lieu_dit` (E31), `fleches` (D21), `hameaux` (D29),
//! `carrefour` (D42a, D42b) et son `tronc` courbe, `presignalisation` (D43),
//! `cartouche` (numéro de route), `dimensions` (tableaux de l'IISR), `ligne` (une ligne de texte vectorisée),
//! `texte` (règles de composition), `polices` (polices embarquées), `trace` (SVG) et `zones` (parties cliquables).

mod agglomeration;
mod carrefour;
mod cartouche;
mod dimensions;
mod fleches;
mod hameaux;
mod lieu_dit;
mod ligne;
mod polices;
mod presignalisation;
mod texte;
mod trace;
mod tronc;
mod zones;

pub use fleches::valeur_km;
use serde::{Deserialize, Serialize};
pub use zones::{Zone, partie_au_point};

use crate::simulation::objets::TypeSupport;

/// Longueur maximale d'un texte saisi, en caractères.
pub const TEXTE_MAX: usize = 60;
/// Nombre maximal de lignes d'un lieu-dit.
pub const LIGNES_MAX: usize = 4;
/// Nombre maximal de lames d'un ensemble de flèches.
pub const LAMES_MAX: usize = 6;
/// Nombre maximal de mentions d'une lame.
pub const MENTIONS_MAX: usize = 4;

/// Nombre maximal de branches d'un D42.
pub const BRANCHES_MAX: usize = 5;
/// Angle maximal d'une branche avec la verticale, en degrés, d'un côté comme de l'autre.
pub const ANGLE_MAX: f64 = 135.0;
/// Écart minimal entre deux branches, en degrés : plus proches, elles se confondent.
pub const ECART_DES_BRANCHES: f64 = 20.0;
/// Nombre maximal de couleurs d'une branche.
pub const BLOCS_MAX: usize = 3;
/// Nombre maximal de destinations d'une couleur de branche ou d'un registre.
pub const DESTINATIONS_MAX: usize = 4;
/// Nombre maximal de registres d'un D43.
pub const REGISTRES_MAX: usize = 4;

/// Côté vers lequel pointe une flèche.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Sens {
    Gauche,
    #[default]
    Droite,
}

/// Couleur d'une lame de direction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Fond {
    Bleu,
    Vert,
    #[default]
    Blanc,
    Jaune,
}

/// Une ligne d'une lame D21.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Mention {
    pub texte: String,
    pub italique: bool,
    /// Distance, avec ou sans unité (« 18 », « 2,5 », « 500 m »).
    pub distance: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Lame {
    pub fond: Fond,
    pub mentions: Vec<Mention>,
}

/// Une ligne d'un panneau D29 ; la distance s'écrit sans unité.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct MentionHameau {
    pub texte: String,
    pub distance: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Hameau {
    pub sens: Sens,
    pub mentions: Vec<MentionHameau>,
}

/// Une ligne d'un panneau de présignalisation D42 ou D43, sans distance.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Destination {
    pub texte: String,
    pub italique: bool,
}

/// Les destinations d'une couleur sur une branche.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Bloc {
    pub fond: Fond,
    pub mentions: Vec<Destination>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Branche {
    /// En degrés : 0 tout droit, -90 à gauche, 90 à droite.
    pub angle: f64,
    pub blocs: Vec<Bloc>,
}

/// La flèche d'un registre D43.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Fleche {
    Gauche,
    ObliqueGauche,
    #[default]
    ToutDroit,
    ObliqueDroite,
    Droite,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Registre {
    pub fond: Fond,
    pub fleche: Fleche,
    pub mentions: Vec<Destination>,
}

/// Saisie d'un panneau à texte. `hauteur` est la hauteur de base Hb des lettres, en millimètres réels.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum PanneauCompose {
    /// EB10 (entrée) ou EB20 (sortie) ; la commune s'écrit avec sa préposition (« de SAINT-AUBIN »).
    Agglomeration {
        sortie: bool,
        nom: String,
        commune: Option<String>,
        route: Option<String>,
        hauteur: f64,
    },
    /// E31 ; une ligne de texte par ligne du panneau.
    LieuDit { texte: String, hauteur: f64 },
    /// D21a (avec distances) ou D21b.
    Fleches {
        sens: Sens,
        lames: Vec<Lame>,
        route: Option<String>,
        hauteur: f64,
    },
    /// D29a (toutes les distances) ou D29b (aucune).
    Hameaux { panneaux: Vec<Hameau>, hauteur: f64 },
    /// D42a (carrefour) ou D42b (giratoire), avec sa distance d'implantation (« 150 m »).
    Carrefour {
        giratoire: bool,
        branches: Vec<Branche>,
        distance: String,
        hauteur: f64,
    },
    /// D43, un registre par direction, de haut en bas.
    Presignalisation {
        registres: Vec<Registre>,
        route: Option<String>,
        hauteur: f64,
    },
}

/// Panneau composé : SVG au 1:5, taille réelle (largeur, hauteur) en mètres et zones de ses parties.
#[derive(Clone, Debug, PartialEq)]
pub struct Compose {
    pub svg: String,
    pub taille: [f64; 2],
    pub zones: Vec<Zone>,
    /// Hauteur (m) prise en haut par le cartouche de route et son blanc ; 0 sans cartouche.
    pub cartouche: f64,
}

impl Default for PanneauCompose {
    fn default() -> Self {
        Self::agglomeration()
    }
}

impl PanneauCompose {
    /// Entrée d'agglomération aux valeurs par défaut du générateur.
    pub fn agglomeration() -> Self {
        Self::Agglomeration {
            sortie: false,
            nom: "BOURG".into(),
            commune: None,
            route: None,
            hauteur: 100.0,
        }
    }

    pub fn lieu_dit() -> Self {
        Self::LieuDit {
            texte: "le Moulin".into(),
            hauteur: 100.0,
        }
    }

    pub fn fleches() -> Self {
        Self::Fleches {
            sens: Sens::Droite,
            lames: vec![Lame {
                fond: Fond::Blanc,
                mentions: vec![Mention {
                    texte: "BOURG".into(),
                    ..Mention::default()
                }],
            }],
            route: None,
            hauteur: 100.0,
        }
    }

    pub fn hameaux() -> Self {
        Self::Hameaux {
            panneaux: vec![Hameau {
                sens: Sens::Droite,
                mentions: vec![MentionHameau {
                    texte: "les Vignes".into(),
                    distance: None,
                }],
            }],
            hauteur: 62.5,
        }
    }

    /// D42a : une croix.
    pub fn carrefour() -> Self {
        Self::diagramme(false)
    }

    /// D42b : un giratoire à trois sorties.
    pub fn giratoire() -> Self {
        Self::diagramme(true)
    }

    fn diagramme(giratoire: bool) -> Self {
        let branche = |angle, nom: &str| Branche {
            angle,
            blocs: vec![Bloc {
                fond: Fond::Blanc,
                mentions: vec![destination(nom)],
            }],
        };
        Self::Carrefour {
            giratoire,
            branches: vec![
                branche(-90.0, "OUEST"),
                branche(0.0, "BOURG"),
                branche(90.0, "EST"),
            ],
            distance: "150 m".into(),
            hauteur: 100.0,
        }
    }

    pub fn presignalisation() -> Self {
        let registre = |fleche, nom: &str| Registre {
            fond: Fond::Blanc,
            fleche,
            mentions: vec![destination(nom)],
        };
        Self::Presignalisation {
            registres: vec![
                registre(Fleche::ToutDroit, "BOURG"),
                registre(Fleche::Droite, "NORD"),
            ],
            route: None,
            hauteur: 100.0,
        }
    }

    /// Hauteurs Hb admises pour ce panneau, en millimètres, de la plus petite à la plus grande.
    pub fn hauteurs_admises(&self) -> &'static [f64] {
        match self {
            Self::Hameaux { .. } => &hameaux::HAUTEURS,
            _ => &dimensions::SERIE,
        }
    }

    pub fn composer(&self) -> Result<Compose, String> {
        match self {
            Self::Agglomeration {
                sortie,
                nom,
                commune,
                route,
                hauteur,
            } => {
                self.verifier_hauteur(*hauteur)?;
                agglomeration::composer(
                    *sortie,
                    nom,
                    commune.as_deref(),
                    route.as_deref(),
                    *hauteur,
                )
            }
            Self::LieuDit { texte, hauteur } => {
                self.verifier_hauteur(*hauteur)?;
                lieu_dit::composer(texte, *hauteur)
            }
            Self::Fleches {
                sens,
                lames,
                route,
                hauteur,
            } => {
                self.verifier_hauteur(*hauteur)?;
                fleches::composer(*sens, lames, route.as_deref(), *hauteur)
            }
            Self::Hameaux { panneaux, hauteur } => {
                self.verifier_hauteur(*hauteur)?;
                hameaux::composer(panneaux, *hauteur)
            }
            Self::Carrefour {
                giratoire,
                branches,
                distance,
                hauteur,
            } => {
                self.verifier_hauteur(*hauteur)?;
                carrefour::composer(*giratoire, branches, distance, *hauteur)
            }
            Self::Presignalisation {
                registres,
                route,
                hauteur,
            } => {
                self.verifier_hauteur(*hauteur)?;
                presignalisation::composer(registres, route.as_deref(), *hauteur)
            }
        }
    }

    fn verifier_hauteur(&self, hauteur: f64) -> Result<(), String> {
        if self.hauteurs_admises().contains(&hauteur) {
            Ok(())
        } else {
            Err("Cette hauteur de lettres n'est pas dans la série réglementaire.".into())
        }
    }

    /// Code réglementaire ; « D29 » quand seules certaines mentions ont une distance.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Agglomeration { sortie: false, .. } => "EB10",
            Self::Agglomeration { sortie: true, .. } => "EB20",
            Self::LieuDit { .. } => "E31",
            Self::Fleches { lames, .. } => fleches::code(lames),
            Self::Hameaux { panneaux, .. } => hameaux::code(panneaux),
            Self::Carrefour {
                giratoire: false, ..
            } => "D42a",
            Self::Carrefour {
                giratoire: true, ..
            } => "D42b",
            Self::Presignalisation { .. } => "D43",
        }
    }

    /// Famille officielle de support correspondant à ce panneau composé et à sa largeur (m).
    pub fn type_support(&self, largeur: f64) -> TypeSupport {
        match self {
            Self::Agglomeration { .. } | Self::LieuDit { .. } | Self::Hameaux { .. } => {
                TypeSupport::Sd1
            }
            Self::Fleches { .. } | Self::Carrefour { .. } | Self::Presignalisation { .. } => {
                if largeur > 2.50 {
                    TypeSupport::Sd3
                } else {
                    TypeSupport::Sd2
                }
            }
        }
    }

    /// Premier texte du panneau, abrégé, pour les listes ; le code à défaut.
    pub fn nom_court(&self) -> String {
        const LONGUEUR: usize = 30;
        let texte = match self {
            Self::Agglomeration { nom, .. } => Some(nom.as_str()),
            Self::LieuDit { texte, .. } => texte.lines().find(|l| !l.trim().is_empty()),
            Self::Fleches { lames, .. } => lames
                .iter()
                .flat_map(|l| &l.mentions)
                .map(|m| m.texte.as_str())
                .next(),
            Self::Hameaux { panneaux, .. } => panneaux
                .iter()
                .flat_map(|p| &p.mentions)
                .map(|m| m.texte.as_str())
                .next(),
            Self::Carrefour { branches, .. } => branches
                .iter()
                .flat_map(|b| &b.blocs)
                .flat_map(|b| &b.mentions)
                .map(|m| m.texte.as_str())
                .next(),
            Self::Presignalisation { registres, .. } => registres
                .iter()
                .flat_map(|r| &r.mentions)
                .map(|m| m.texte.as_str())
                .next(),
        };
        let texte = texte.map(str::trim).filter(|t| !t.is_empty());
        let Some(texte) = texte else {
            return self.code().into();
        };
        if texte.chars().count() <= LONGUEUR {
            return texte.into();
        }
        let debut: String = texte.chars().take(LONGUEUR - 1).collect();
        format!("{}…", debut.trim_end())
    }
}

fn destination(texte: &str) -> Destination {
    Destination {
        texte: texte.into(),
        italique: false,
    }
}

/// Lignes des destinations d'un bloc ou d'un registre, à la hauteur `hc` (unités SVG).
fn composer_les_destinations(
    mentions: &[Destination],
    style: &fleches::StyleFond,
    hc: f64,
) -> Result<Vec<ligne::Ligne>, String> {
    if !(1..=DESTINATIONS_MAX).contains(&mentions.len()) {
        return Err(format!(
            "Chaque couleur porte de 1 à {DESTINATIONS_MAX} destinations."
        ));
    }
    mentions
        .iter()
        .map(|m| {
            let texte = saisie(&m.texte, "Destination")?;
            ligne::vectoriser(style.police(m.italique), texte, hc, true)
        })
        .collect()
}

/// Texte saisi, sans ses blancs de bord : refusé vide ou trop long.
fn saisie<'a>(texte: &'a str, quoi: &str) -> Result<&'a str, String> {
    facultative(Some(texte), quoi)?.ok_or_else(|| format!("{quoi} : le texte est vide."))
}

/// Comme [`saisie`], un champ laissé blanc valant absent.
fn facultative<'a>(texte: Option<&'a str>, quoi: &str) -> Result<Option<&'a str>, String> {
    let Some(texte) = texte.map(str::trim).filter(|t| !t.is_empty()) else {
        return Ok(None);
    };
    if texte.chars().nth(TEXTE_MAX).is_some() {
        return Err(format!(
            "{quoi} : texte trop long ({TEXTE_MAX} caractères au plus)."
        ));
    }
    Ok(Some(texte))
}

#[cfg(test)]
mod essais;
