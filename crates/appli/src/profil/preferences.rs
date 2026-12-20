// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Choix de l'utilisateur pour le profil en travers, retenus d'une séance à l'autre.

use std::ops::RangeInclusive;

use coeur::profil::{COUPES, Reglages, ZONE_DEFAUT};

/// Clé des préférences dans le stockage de l'application (voir [`Preferences::texte`]).
pub const CLE_PROFIL: &str = "profil_en_travers";

/// Distance examinée (m) : bornes et pas de la réglette.
pub const ZONES: RangeInclusive<f64> = 5.0..=30.0;
pub const PAS_ZONE: f64 = 5.0;

/// Élément du graphique que l'utilisateur peut masquer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Element {
    Chute,
    Talus,
    Devers,
    Largeur,
    Plateforme,
    Bords,
    Accotements,
    Separateur,
    Camera,
    Pentes,
    Cassure,
    Carrefours,
    Eau,
    Ouvrages,
    Fond,
    Vegetation,
    Herbe,
    Peinture,
}

impl Element {
    pub const TOUS: [Self; 18] = [
        Self::Chute,
        Self::Talus,
        Self::Devers,
        Self::Largeur,
        Self::Plateforme,
        Self::Bords,
        Self::Accotements,
        Self::Separateur,
        Self::Camera,
        Self::Pentes,
        Self::Cassure,
        Self::Carrefours,
        Self::Eau,
        Self::Ouvrages,
        Self::Fond,
        Self::Vegetation,
        Self::Herbe,
        Self::Peinture,
    ];

    pub fn libelle(self) -> &'static str {
        match self {
            Self::Chute => "Hauteur de chute",
            Self::Talus => "Talus",
            Self::Devers => "Dévers de la plateforme",
            Self::Largeur => "Largeur de la plateforme",
            Self::Plateforme => "Plateforme",
            Self::Bords => "Bords de chaussée",
            Self::Accotements => "Accotements",
            Self::Separateur => "Séparateur de chaussée",
            Self::Camera => "Caméra",
            Self::Pentes => "Pentes du profil en long",
            Self::Cassure => "Cassure de pente du profil en long",
            Self::Carrefours => "Carrefours et fins de route du profil en long",
            Self::Eau => "Eau de la BD TOPO",
            Self::Ouvrages => "Ponts, creux comblés et tunnels du profil en long",
            Self::Fond => "Terrain sous les ponts du profil en long",
            Self::Vegetation => "Végétation lue dans le nuage",
            Self::Herbe => "Herbe au sol lue dans le nuage",
            Self::Peinture => "Lignes blanches lues dans le nuage",
        }
    }

    fn code(self) -> &'static str {
        match self {
            Self::Chute => "chute",
            Self::Talus => "talus",
            Self::Devers => "devers",
            Self::Largeur => "largeur",
            Self::Plateforme => "plateforme",
            Self::Bords => "bords",
            Self::Accotements => "accotements",
            Self::Separateur => "separateur",
            Self::Camera => "camera",
            Self::Pentes => "pentes",
            Self::Cassure => "cassure",
            Self::Carrefours => "carrefours",
            Self::Eau => "eau",
            Self::Ouvrages => "ouvrages",
            Self::Fond => "fond",
            Self::Vegetation => "vegetation",
            Self::Herbe => "herbe",
            Self::Peinture => "peinture",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Preferences {
    /// Distance examinée de part et d'autre du milieu de la chaussée (m).
    pub zone: f64,
    /// Coupes voisines retenues, à 5 m puis à 10 m devant et derrière.
    pub coupes_voisines: [bool; 2],
    pub masques: Vec<Element>,
    /// « Autoriser le profil sur les ponts » : la photo posée sur un tablier donne un profil, dont le terrain lu est
    /// le fond franchi. Relit le terrain quand elle change.
    pub ponts_autorises: bool,
    /// Ajouter le profil en long en 2e page de l'export PDF.
    pub pdf_en_long: bool,
}

/// Distances des coupes voisines (m), dans l'ordre de [`Preferences::coupes_voisines`].
pub const COUPES_VOISINES: [f64; 2] = [5.0, 10.0];

impl Default for Preferences {
    fn default() -> Self {
        Self {
            zone: ZONE_DEFAUT,
            coupes_voisines: [true; 2],
            masques: Vec::new(),
            ponts_autorises: false,
            pdf_en_long: false,
        }
    }
}

impl Preferences {
    pub fn montre(&self, element: Element) -> bool {
        !self.masques.contains(&element)
    }

    pub fn montrer(&mut self, element: Element, montre: bool) {
        self.masques.retain(|&masque| masque != element);
        if !montre {
            self.masques.push(element);
        }
    }

    pub fn reglages(&self) -> Reglages {
        Reglages {
            zone: self.zone,
            coupes: COUPES.map(|le_long| {
                COUPES_VOISINES
                    .iter()
                    .zip(self.coupes_voisines)
                    .all(|(&distance, retenue)| retenue || le_long.abs() != distance)
            }),
            ..Reglages::default()
        }
    }

    /// « distance, coupes à 5 et 10 m, éléments masqués, options » (« 10 11 chute,talus ponts pdf_en_long »).
    pub fn texte(&self) -> String {
        let coupes: String = self
            .coupes_voisines
            .map(|retenue| if retenue { '1' } else { '0' })
            .iter()
            .collect();
        let masques: Vec<&str> = self.masques.iter().map(|e| e.code()).collect();
        let mut ligne = format!("{} {coupes} {}", self.zone, masques.join(","));
        if self.ponts_autorises {
            ligne.push_str(" ponts");
        }
        if self.pdf_en_long {
            ligne.push_str(" pdf_en_long");
        }
        ligne
    }

    /// Ce qui est illisible garde sa valeur par défaut.
    pub fn lire(texte: &str) -> Self {
        let mut champs = texte.split(' ');
        let defaut = Self::default();
        let zone = champs
            .next()
            .and_then(|champ| champ.parse().ok())
            .filter(|zone| ZONES.contains(zone))
            .unwrap_or(defaut.zone);
        let coupes_voisines = match champs.next().map(str::as_bytes) {
            Some(&[cinq, dix]) => [cinq, dix].map(|chiffre| chiffre != b'0'),
            _ => defaut.coupes_voisines,
        };
        let codes: Vec<&str> = champs.next().unwrap_or_default().split(',').collect();
        let options: Vec<&str> = champs.collect();
        Self {
            zone,
            coupes_voisines,
            masques: Element::TOUS
                .into_iter()
                .filter(|e| codes.contains(&e.code()))
                .collect(),
            ponts_autorises: options.contains(&"ponts"),
            pdf_en_long: options.contains(&"pdf_en_long"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn les_preferences_sont_relues_et_l_illisible_vaut_le_defaut() {
        let preferences = Preferences {
            zone: 25.0,
            coupes_voisines: [true, false],
            masques: vec![Element::Chute, Element::Bords],
            ponts_autorises: true,
            pdf_en_long: true,
        };
        assert_eq!(Preferences::lire(&preferences.texte()), preferences);
        for texte in ["", "abc", "90 1 rien", "NaN"] {
            assert_eq!(
                Preferences::lire(texte),
                Preferences::default(),
                "« {texte} »"
            );
        }
    }

    #[test]
    fn retirer_les_coupes_a_dix_metres_garde_les_autres() {
        let preferences = Preferences {
            coupes_voisines: [true, false],
            ..Preferences::default()
        };
        assert_eq!(
            preferences.reglages().coupes,
            [false, true, true, true, false]
        );
    }
}
