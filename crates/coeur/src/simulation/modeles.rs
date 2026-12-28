// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Catalogue des panneaux posables : code, nom, format, cotes et dessin (`assets/simulation/panneaux/`). Un modèle
//! s'enregistre par son code : un projet survit ainsi à un ajout au catalogue.

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};

/// Famille d'un modèle, pour les menus.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Famille {
    Cyclables,
    Vitesse,
    Virages,
    Priorite,
    Panonceaux,
}

impl Famille {
    pub const TOUTES: [Self; 5] = [
        Self::Cyclables,
        Self::Vitesse,
        Self::Virages,
        Self::Priorite,
        Self::Panonceaux,
    ];

    pub fn nom(self) -> &'static str {
        match self {
            Self::Cyclables => "Cyclables",
            Self::Vitesse => "Vitesse",
            Self::Virages => "Virages",
            Self::Priorite => "Priorité",
            Self::Panonceaux => "Panonceaux",
        }
    }
}

/// Forme, qui fixe le rapport d'une gamme à l'autre.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Triangle,
    Disque,
    Octogone,
    Carre,
    /// J4 : la gamme fixe sa hauteur.
    Balise,
    /// J1, J3 : posé au sol sans mât, indépendant de la gamme.
    Cylindre,
    Panonceau,
}

/// Gamme de dimensions (IISR 1re partie, art. 5-3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Gamme {
    Miniature,
    Petite,
    #[default]
    Normale,
    Grande,
    TresGrande,
}

impl Gamme {
    pub const TOUTES: [Self; 5] = [
        Self::Miniature,
        Self::Petite,
        Self::Normale,
        Self::Grande,
        Self::TresGrande,
    ];

    pub fn nom(self) -> &'static str {
        match self {
            Self::Miniature => "miniature",
            Self::Petite => "petite",
            Self::Normale => "normale",
            Self::Grande => "grande",
            Self::TresGrande => "très grande",
        }
    }
}

/// Cotes nominales (mm) d'une gamme à l'autre (IISR 1re partie, art. 5-3).
const TRIANGLES: [f64; 5] = [500.0, 700.0, 1000.0, 1250.0, 1500.0];
const DISQUES: [f64; 5] = [450.0, 650.0, 850.0, 1050.0, 1250.0];
const OCTOGONES: [f64; 5] = [400.0, 600.0, 800.0, 1000.0, 1200.0];
/// Aussi pour les panonceaux : choix de Visura, ils suivent le panneau carré.
const CARRES: [f64; 5] = [350.0, 500.0, 700.0, 900.0, 1050.0];
/// Hauteurs (m) d'une balise J4 (art. 9-2 D) ; la miniature reprend la petite : choix de Visura.
const HAUTEURS_J4: [f64; 5] = [0.40, 0.40, 0.60, 0.80, 1.00];

/// Ce que le catalogue sait d'un modèle.
#[derive(Debug, PartialEq)]
pub struct Fiche {
    pub code: &'static str,
    pub nom: &'static str,
    pub famille: Famille,
    pub format: Format,
    /// Nom du SVG, sans dossier.
    pub fichier: &'static str,
    /// Le dessin se retourne de gauche à droite au rendu.
    pub miroir: bool,
    /// (largeur, hauteur) en mètres en gamme normale : la taille du SVG à l'échelle 1:5 ; J1 et J3 : art. 9-2.
    pub taille: (f64, f64),
}

const fn fiche(
    code: &'static str,
    nom: &'static str,
    (famille, format): (Famille, Format),
    fichier: &'static str,
    taille: (f64, f64),
) -> Fiche {
    Fiche {
        code,
        nom,
        famille,
        format,
        fichier,
        miroir: false,
        taille,
    }
}

const fn en_miroir(fiche: Fiche) -> Fiche {
    Fiche {
        miroir: true,
        ..fiche
    }
}

const CYCLE_CARRE: (Famille, Format) = (Famille::Cyclables, Format::Carre);
const CYCLE_DISQUE: (Famille, Format) = (Famille::Cyclables, Format::Disque);
const VITESSE: (Famille, Format) = (Famille::Vitesse, Format::Disque);
const ZONE: (Famille, Format) = (Famille::Vitesse, Format::Carre);
const VIRAGE: (Famille, Format) = (Famille::Virages, Format::Triangle);
const CHEVRONS: (Famille, Format) = (Famille::Virages, Format::Balise);
const PANONCEAU: (Famille, Format) = (Famille::Panonceaux, Format::Panonceau);

const C11: (f64, f64) = (0.701, 0.701);
const C11_VERTE: (f64, f64) = (0.697, 0.704);
const DISQUE: (f64, f64) = (0.8505, 0.8505);
const DISQUE_14: (f64, f64) = (0.8586, 0.857);
const ZONE_30: (f64, f64) = (0.700, 0.900);
const TRIANGLE: (f64, f64) = (0.926, 0.815);
const CYLINDRE: (f64, f64) = (0.20, 1.30);
const CHEVRONS_3: (f64, f64) = (0.600, 0.200);
const CHEVRON_1: (f64, f64) = (0.202, 0.202);
const M_LONG: (f64, f64) = (0.700, 0.200);

#[rustfmt::skip]
static TABLE: &[Fiche] = &[
    fiche("C113", "Piste ou bande cyclable conseillée et réservée aux cycles", CYCLE_CARRE, "C113.svg", C11),
    fiche("C114", "Fin de piste ou de bande cyclable conseillée", CYCLE_CARRE, "C114.svg", C11),
    fiche("C115", "Voie verte", CYCLE_CARRE, "C115.svg", C11_VERTE),
    fiche("C116", "Fin de voie verte", CYCLE_CARRE, "C116.svg", C11_VERTE),
    fiche("B22a", "Piste ou bande cyclable obligatoire", CYCLE_DISQUE, "B22a.svg", DISQUE),
    fiche("B40", "Fin de piste ou de bande cyclable obligatoire", CYCLE_DISQUE, "B40.svg", DISQUE),
    fiche("A21", "Débouché de cyclistes", (Famille::Cyclables, Format::Triangle), "A21.svg", TRIANGLE),
    fiche("B14 30", "Vitesse limitée à 30 km/h", VITESSE, "B14_30.svg", DISQUE_14),
    fiche("B14 40", "Vitesse limitée à 40 km/h", VITESSE, "B14_40.svg", DISQUE),
    fiche("B14 50", "Vitesse limitée à 50 km/h", VITESSE, "B14_50.svg", DISQUE_14),
    fiche("B14 60", "Vitesse limitée à 60 km/h", VITESSE, "B14_60.svg", DISQUE),
    fiche("B14 70", "Vitesse limitée à 70 km/h", VITESSE, "B14_70.svg", DISQUE_14),
    fiche("B14 80", "Vitesse limitée à 80 km/h", VITESSE, "B14_80.svg", DISQUE),
    fiche("B14 90", "Vitesse limitée à 90 km/h", VITESSE, "B14_90.svg", DISQUE_14),
    fiche("B14 110", "Vitesse limitée à 110 km/h", VITESSE, "B14_110.svg", DISQUE_14),
    fiche("B33 30", "Fin de limitation à 30 km/h", VITESSE, "B33_30.svg", DISQUE),
    fiche("B33 40", "Fin de limitation à 40 km/h", VITESSE, "B33_40.svg", DISQUE),
    fiche("B33 50", "Fin de limitation à 50 km/h", VITESSE, "B33_50.svg", DISQUE),
    fiche("B33 60", "Fin de limitation à 60 km/h", VITESSE, "B33_60.svg", DISQUE),
    fiche("B33 70", "Fin de limitation à 70 km/h", VITESSE, "B33_70.svg", DISQUE),
    fiche("B33 80", "Fin de limitation à 80 km/h", VITESSE, "B33_80.svg", DISQUE),
    fiche("B33 90", "Fin de limitation à 90 km/h", VITESSE, "B33_90.svg", DISQUE),
    fiche("B33 110", "Fin de limitation à 110 km/h", VITESSE, "B33_110.svg", DISQUE),
    fiche("B30", "Entrée de zone 30", ZONE, "B30.svg", ZONE_30),
    fiche("B51", "Sortie de zone 30", ZONE, "B51.svg", ZONE_30),
    fiche("B31", "Fin de toutes les interdictions", VITESSE, "B31.svg", DISQUE),
    fiche("A1a", "Virage à droite", VIRAGE, "A1a.svg", TRIANGLE),
    fiche("A1b", "Virage à gauche", VIRAGE, "A1b.svg", TRIANGLE),
    fiche("A1c", "Succession de virages, le premier à droite", VIRAGE, "A1c.svg", TRIANGLE),
    fiche("A1d", "Succession de virages, le premier à gauche", VIRAGE, "A1d.svg", TRIANGLE),
    fiche("J1", "Balise de virage", (Famille::Virages, Format::Cylindre), "J1.svg", CYLINDRE),
    fiche("J1 bis", "Balise de virage, section enneigée", (Famille::Virages, Format::Cylindre), "J1_bis.svg", CYLINDRE),
    fiche("J4 gauche", "Trois chevrons, virage à gauche", CHEVRONS, "J4-g.svg", CHEVRONS_3),
    fiche("J4 droite", "Trois chevrons, virage à droite", CHEVRONS, "J4-d.svg", CHEVRONS_3),
    en_miroir(fiche("J4 mono gauche", "Un chevron, virage à gauche", CHEVRONS, "J4ex2.svg", CHEVRON_1)),
    fiche("J4 mono droite", "Un chevron, virage à droite", CHEVRONS, "J4ex2.svg", CHEVRON_1),
    fiche("AB3a", "Cédez le passage", (Famille::Priorite, Format::Triangle), "AB3a.svg", (0.926, 1.015)),
    fiche("AB4", "Arrêt à l'intersection (stop)", (Famille::Priorite, Format::Octogone), "AB4.svg", (0.800, 0.801)),
    fiche("AB25", "Carrefour à sens giratoire", (Famille::Priorite, Format::Triangle), "AB25.svg", TRIANGLE),
    fiche("J3", "Balise d'intersection", (Famille::Priorite, Format::Cylindre), "J3.svg", CYLINDRE),
    fiche("M1 150 m", "Distance : 150 m", PANONCEAU, "M1_150m.svg", M_LONG),
    fiche("M1 200 m", "Distance : 200 m", PANONCEAU, "M1_200m.svg", M_LONG),
    fiche("M1 300 m", "Distance : 300 m", PANONCEAU, "M1_300m.svg", M_LONG),
    fiche("M1 500 m", "Distance : 500 m", PANONCEAU, "M1_500m.svg", M_LONG),
    fiche("M2 500 m", "Étendue : 500 m", PANONCEAU, "M2_500m.svg", M_LONG),
    fiche("M2 1000 m", "Étendue : 1 000 m", PANONCEAU, "M2_1000m.svg", M_LONG),
    fiche("M3a droite", "Flèche : voie à droite", PANONCEAU, "M3a1.svg", (0.702, 0.351)),
    fiche("M3a gauche", "Flèche : voie à gauche", PANONCEAU, "M3a2.svg", (0.705, 0.355)),
    fiche("M3b droite", "Flèche longue : direction à droite", PANONCEAU, "M3b1.svg", (0.705, 0.202)),
    fiche("M3b gauche", "Flèche longue : direction à gauche", PANONCEAU, "M3b2.svg", (0.704, 0.205)),
    fiche("M3b3", "Flèche à droite, à 50 m", PANONCEAU, "M3b3.svg", (0.705, 0.2055)),
    fiche("M3b4", "Flèche à gauche, à 50 m", PANONCEAU, "M3b4.svg", (0.705, 0.2055)),
    fiche("M3d", "Flèche vers la voie concernée", PANONCEAU, "M3d.svg", (0.504, 0.354)),
    fiche("M4d1", "Cycles", PANONCEAU, "M4d1.svg", (0.705, 0.205)),
    fiche("M4d2", "Cyclomoteurs", PANONCEAU, "M4d2.svg", (0.504, 0.204)),
    fiche("M9z RAPPEL", "Rappel", PANONCEAU, "M9z_RAPPEL.svg", M_LONG),
];

/// Modèle du catalogue : son rang dans la table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Modele(u8);

impl Modele {
    pub fn tous() -> impl Iterator<Item = Self> {
        (0..TABLE.len() as u8).map(Self)
    }

    pub fn par_code(code: &str) -> Option<Self> {
        Self::tous().find(|modele| modele.fiche().code == code)
    }

    pub fn fiche(self) -> &'static Fiche {
        &TABLE[usize::from(self.0)]
    }

    /// (largeur, hauteur) en mètres dans cette gamme.
    pub fn dimensions(self, gamme: Gamme) -> (f64, f64) {
        let fiche = self.fiche();
        let (largeur, hauteur) = fiche.taille;
        let rang = gamme as usize;
        let normale = Gamme::Normale as usize;
        let rapport = match fiche.format {
            Format::Triangle => TRIANGLES[rang] / TRIANGLES[normale],
            Format::Disque => DISQUES[rang] / DISQUES[normale],
            Format::Octogone => OCTOGONES[rang] / OCTOGONES[normale],
            Format::Carre | Format::Panonceau => CARRES[rang] / CARRES[normale],
            Format::Balise => HAUTEURS_J4[rang] / hauteur,
            Format::Cylindre => 1.0,
        };
        (largeur * rapport, hauteur * rapport)
    }
}

impl Serialize for Modele {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.fiche().code)
    }
}

impl<'de> Deserialize<'de> for Modele {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let code = String::deserialize(deserializer)?;
        Self::par_code(&code)
            .ok_or_else(|| D::Error::custom(format!("panneau inconnu du catalogue : « {code} »")))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::path::Path;

    use super::*;

    #[test]
    fn chaque_code_est_unique_et_son_dessin_est_la() {
        let dossier =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/simulation/panneaux");
        let mut codes = HashSet::new();
        for modele in Modele::tous() {
            let fiche = modele.fiche();
            assert!(codes.insert(fiche.code), "{}", fiche.code);
            assert!(dossier.join(fiche.fichier).is_file(), "{}", fiche.fichier);
        }
    }

    #[test]
    fn chaque_dessin_a_les_proportions_de_sa_taille() {
        let dossier =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/simulation/panneaux");
        for modele in Modele::tous() {
            let fiche = modele.fiche();
            let svg = std::fs::read_to_string(dossier.join(fiche.fichier)).expect("SVG");
            let cadre = svg.split("viewBox=\"").nth(1).expect("viewBox");
            let cadre: Vec<f64> = cadre
                .split('"')
                .next()
                .expect("fin du viewBox")
                .split_whitespace()
                .map(|v| v.parse().expect("nombre"))
                .collect();
            let [largeur, hauteur] = [cadre[2], cadre[3]];
            let rapport = (largeur / hauteur) / (fiche.taille.0 / fiche.taille.1);
            let tolerance = if fiche.format == Format::Cylindre {
                0.03
            } else {
                0.02
            };
            assert!(
                (rapport - 1.0).abs() < tolerance,
                "{} : {rapport}",
                fiche.code
            );
        }
    }

    #[test]
    fn les_gammes_suivent_les_cotes_nominales() {
        let cote = |code: &str, gamme| Modele::par_code(code).expect("modèle").dimensions(gamme);
        let normale = cote("A1a", Gamme::Normale).0;
        assert!((cote("A1a", Gamme::Petite).0 / normale - 0.7).abs() < 1e-9);
        let (largeur, hauteur) = cote("J4 droite", Gamme::Normale);
        assert!((hauteur - 0.6).abs() < 1e-9 && (largeur - 1.8).abs() < 1e-9);
        assert_eq!(cote("J1", Gamme::TresGrande), CYLINDRE);
    }

    #[test]
    fn un_modele_s_enregistre_par_son_code() {
        let modele = Modele::par_code("B14 70").expect("modèle");
        let texte = serde_json::to_string(&modele).expect("écriture");
        assert_eq!(texte, "\"B14 70\"");
        assert_eq!(serde_json::from_str::<Modele>(&texte).ok(), Some(modele));
        let erreur = serde_json::from_str::<Modele>("\"Z9\"").expect_err("inconnu");
        assert!(erreur.to_string().contains("Z9"), "{erreur}");
    }
}
