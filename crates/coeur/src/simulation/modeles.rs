// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Catalogue des panneaux posables : code, nom, format, cotes et dessin (`assets/simulation/panneaux/`). Un modèle
//! s'enregistre par son code : un projet survit ainsi à un ajout au catalogue.

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};

/// Famille d'un modèle, pour le catalogue.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Famille {
    Cyclables,
    Vitesse,
    Virages,
    Dangers,
    Priorite,
    Interdictions,
    Zones,
    Obligations,
    Indications,
    Panonceaux,
}

impl Famille {
    pub const TOUTES: [Self; 10] = [
        Self::Cyclables,
        Self::Vitesse,
        Self::Virages,
        Self::Dangers,
        Self::Priorite,
        Self::Interdictions,
        Self::Zones,
        Self::Obligations,
        Self::Indications,
        Self::Panonceaux,
    ];

    pub fn nom(self) -> &'static str {
        match self {
            Self::Cyclables => "Cyclables",
            Self::Vitesse => "Vitesse",
            Self::Virages => "Virages",
            Self::Dangers => "Dangers",
            Self::Priorite => "Priorité",
            Self::Interdictions => "Interdictions",
            Self::Zones => "Zones",
            Self::Obligations => "Obligations",
            Self::Indications => "Indications",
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
    /// J1, J3, J6 : posé au sol sans mât, indépendant de la gamme. Le J6, de section triangulaire, est dessiné de même.
    Cylindre,
    Panonceau,
    /// B56 à B59, deux fois plus grands que les autres panneaux de zone.
    GrandeZone,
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
/// B56 et B58 ; l'IISR ne donne pas les B57 et B59, repris de même. Ni miniature ni très grande : la gamme voisine, choix
/// de Visura.
const GRANDES_ZONES: [f64; 5] = [600.0, 600.0, 1200.0, 1600.0, 1600.0];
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
    /// (largeur, hauteur) en mètres en gamme normale : la taille du SVG à l'échelle 1:5 ; J1, J3 et J6 : art. 9-2.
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
const CYCLE_PANONCEAU: (Famille, Format) = (Famille::Cyclables, Format::Panonceau);
const DANGER: (Famille, Format) = (Famille::Dangers, Format::Triangle);
const PRIORITE: (Famille, Format) = (Famille::Priorite, Format::Triangle);
const PRIORITE_CARRE: (Famille, Format) = (Famille::Priorite, Format::Carre);
const INTERDICTION: (Famille, Format) = (Famille::Interdictions, Format::Disque);
const ZONE_DE_PRESCRIPTION: (Famille, Format) = (Famille::Zones, Format::Carre);
const GRANDE_ZONE: (Famille, Format) = (Famille::Zones, Format::GrandeZone);
const OBLIGATION: (Famille, Format) = (Famille::Obligations, Format::Disque);
/// Le C3, rectangulaire, suit aussi les rapports du carré : choix de Visura.
const INDICATION: (Famille, Format) = (Famille::Indications, Format::Carre);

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
    fiche("B9b", "Accès interdit aux cycles", CYCLE_DISQUE, "B9b.svg", (0.8505, 0.8505)),
    fiche("C13d", "Impasse avec issue pour les piétons et les cyclistes", CYCLE_CARRE, "C13d.svg", (0.7006, 0.7006)),
    fiche("M9v1", "Interdit sauf aux cycles", CYCLE_PANONCEAU, "M9v1.svg", (0.7019, 0.3519)),
    fiche("M9v2", "Sauf cycles", CYCLE_PANONCEAU, "M9v2.svg", (0.7019, 0.3519)),
    fiche("M12a", "Cycles : franchissement du feu autorisé pour tourner à droite", CYCLE_PANONCEAU, "M12a.svg", (0.4436, 0.3881)),
    fiche("M12b", "Cycles : franchissement du feu autorisé pour aller tout droit", CYCLE_PANONCEAU, "M12b.svg", (0.4436, 0.3881)),
    fiche("M12b droite", "Cycles : franchissement du feu autorisé tout droit et à droite", CYCLE_PANONCEAU, "M12b_droite.svg", (0.4436, 0.3881)),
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
    fiche("J6 droite", "Délinéateur, côté droit", (Famille::Virages, Format::Cylindre), "J6-d.svg", (0.1519, 1.0785)),
    fiche("J6 gauche", "Délinéateur, côté gauche", (Famille::Virages, Format::Cylindre), "J6-g.svg", (0.1519, 1.0785)),
    fiche("J4 gauche", "Trois chevrons, virage à gauche", CHEVRONS, "J4-g.svg", CHEVRONS_3),
    fiche("J4 droite", "Trois chevrons, virage à droite", CHEVRONS, "J4-d.svg", CHEVRONS_3),
    en_miroir(fiche("J4 mono gauche", "Un chevron, virage à gauche", CHEVRONS, "J4ex2.svg", CHEVRON_1)),
    fiche("J4 mono droite", "Un chevron, virage à droite", CHEVRONS, "J4ex2.svg", CHEVRON_1),
    fiche("A2a", "Cassis ou dos-d'âne", DANGER, "A2a.svg", (0.9259, 0.8154)),
    fiche("A2b", "Ralentisseur de type dos-d'âne", DANGER, "A2b.svg", (0.9259, 0.8154)),
    fiche("A3", "Chaussée rétrécie", DANGER, "A3.svg", (0.9259, 0.8154)),
    fiche("A3a", "Chaussée rétrécie par la droite", DANGER, "A3a.svg", (0.9259, 0.8154)),
    fiche("A3b", "Chaussée rétrécie par la gauche", DANGER, "A3b.svg", (0.9259, 0.8154)),
    fiche("A4", "Chaussée particulièrement glissante", DANGER, "A4.svg", (0.9259, 0.8154)),
    fiche("A6", "Pont mobile", DANGER, "A6.svg", (0.9259, 0.8154)),
    fiche("A7", "Passage à niveau muni de barrières", DANGER, "A7.svg", (0.9259, 0.8154)),
    fiche("A8", "Passage à niveau sans barrière", DANGER, "A8.svg", (0.9259, 0.8154)),
    fiche("A9a", "Traversée de voie de transports en commun", DANGER, "A9a.svg", (0.9256, 0.8151)),
    fiche("A9b", "Traversée de voie de tramway", DANGER, "A9.svg", (0.9256, 0.8151)),
    fiche("A13a", "Endroit fréquenté par les enfants", DANGER, "A13a.svg", (0.9259, 0.8154)),
    fiche("A13b", "Passage pour piétons", DANGER, "A13b.svg", (0.9259, 0.8155)),
    fiche("A14", "Autre danger", DANGER, "A14.svg", (0.9259, 0.8154)),
    fiche("A15a1", "Passage d'animaux domestiques : bovins", DANGER, "A15a1.svg", (0.9259, 0.8154)),
    fiche("A15a2", "Passage d'animaux domestiques : ovins", DANGER, "A15a2.svg", (0.9259, 0.8154)),
    fiche("A15b", "Passage d'animaux sauvages", DANGER, "A15b.svg", (0.9259, 0.8154)),
    fiche("A15c", "Passage de cavaliers", DANGER, "A15c.svg", (0.9259, 0.8154)),
    fiche("A16", "Descente dangereuse (10 %)", DANGER, "A16.svg", (0.9259, 0.8154)),
    fiche("A17", "Annonce de feux tricolores", DANGER, "A17.svg", (0.9259, 0.8154)),
    fiche("A18", "Circulation dans les deux sens", DANGER, "A18.svg", (0.9259, 0.8154)),
    fiche("A19", "Risque de chute de pierres", DANGER, "A19.svg", (0.9259, 0.8154)),
    fiche("A20", "Débouché sur un quai ou une berge", DANGER, "A20.svg", (0.9259, 0.8154)),
    fiche("A23", "Traversée d'une aire de danger aérien", DANGER, "A23.svg", (0.9259, 0.8154)),
    fiche("A24", "Vent latéral", DANGER, "A24.svg", (0.9259, 0.8154)),
    fiche("AB3a", "Cédez le passage", (Famille::Priorite, Format::Triangle), "AB3a.svg", (0.926, 1.015)),
    fiche("AB4", "Arrêt à l'intersection (stop)", (Famille::Priorite, Format::Octogone), "AB4.svg", (0.800, 0.801)),
    fiche("AB25", "Carrefour à sens giratoire", (Famille::Priorite, Format::Triangle), "AB25.svg", TRIANGLE),
    fiche("J3", "Balise d'intersection", (Famille::Priorite, Format::Cylindre), "J3.svg", CYLINDRE),
    fiche("AB1", "Intersection avec priorité à droite", PRIORITE, "AB1.svg", (0.9259, 0.8154)),
    fiche("AB2", "Intersection avec une route à qui céder le passage", PRIORITE, "AB2.svg", (0.9259, 0.8154)),
    fiche("AB3b", "Cédez le passage à 150 m", PRIORITE, "AB3b.svg", (0.9259, 1.0154)),
    fiche("AB5", "Stop à 150 m", PRIORITE, "AB5.svg", (0.9264, 1.3147)),
    fiche("AB6", "Route à caractère prioritaire", PRIORITE_CARRE, "AB6.svg", (0.9553, 0.9553)),
    fiche("AB7", "Fin du caractère prioritaire", PRIORITE_CARRE, "AB7.svg", (0.9553, 0.9553)),
    fiche("J5", "Balise de tête d'îlot", PRIORITE_CARRE, "J5.svg", (0.7006, 0.7006)),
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
    fiche("B0", "Circulation interdite dans les deux sens", INTERDICTION, "B0.svg", (0.8505, 0.8505)),
    fiche("B1", "Sens interdit", INTERDICTION, "B1.svg", (0.8505, 0.8505)),
    fiche("B2a", "Interdiction de tourner à gauche", INTERDICTION, "B2a.svg", (0.8505, 0.8505)),
    fiche("B2b", "Interdiction de tourner à droite", INTERDICTION, "B2b.svg", (0.8505, 0.8505)),
    fiche("B2c", "Interdiction de faire demi-tour", INTERDICTION, "B2c.svg", (0.8505, 0.8505)),
    fiche("B3", "Interdiction de dépasser", INTERDICTION, "B3.svg", (0.8505, 0.8505)),
    fiche("B3a", "Interdiction de dépasser pour les camions", INTERDICTION, "B3a.svg", (0.8505, 0.8505)),
    fiche("B4", "Arrêt au poste de douane", INTERDICTION, "B4.svg", (0.8505, 0.8505)),
    fiche("B5a", "Arrêt au poste de gendarmerie", INTERDICTION, "B5a.svg", (0.8505, 0.8505)),
    fiche("B5b", "Arrêt au poste de police", INTERDICTION, "B5b.svg", (0.8505, 0.8505)),
    fiche("B5c", "Arrêt au poste de péage", INTERDICTION, "B5c.svg", (0.8625, 0.8581)),
    fiche("B6a1", "Stationnement interdit", INTERDICTION, "B6a1.svg", (0.8505, 0.8505)),
    fiche("B6a2", "Stationnement interdit du 1er au 15 du mois", INTERDICTION, "B6a2.svg", (0.8505, 0.8505)),
    fiche("B6a3", "Stationnement interdit du 16 à la fin du mois", INTERDICTION, "B6a3.svg", (0.8505, 0.8505)),
    fiche("B6d", "Arrêt et stationnement interdits", INTERDICTION, "B6d.svg", (0.8505, 0.8505)),
    fiche("B7a", "Accès interdit aux véhicules à moteur sauf cyclomoteurs", INTERDICTION, "B7a.svg", (0.8505, 0.8505)),
    fiche("B7b", "Accès interdit à tous les véhicules à moteur", INTERDICTION, "B7b.svg", (0.8505, 0.8505)),
    fiche("B8", "Accès interdit au transport de marchandises", INTERDICTION, "B8.svg", (0.8505, 0.8505)),
    fiche("B9a", "Accès interdit aux piétons", INTERDICTION, "B9a.svg", (0.8505, 0.8505)),
    fiche("B9c", "Accès interdit aux véhicules à traction animale", INTERDICTION, "B9c.svg", (0.8505, 0.8505)),
    fiche("B9d", "Accès interdit aux véhicules agricoles à moteur", INTERDICTION, "B9d.svg", (0.8505, 0.8505)),
    fiche("B9e", "Accès interdit aux voitures à bras", INTERDICTION, "B9e.svg", (0.8505, 0.8505)),
    fiche("B9f", "Accès interdit aux transports en commun", INTERDICTION, "B9f.svg", (0.8505, 0.8505)),
    fiche("B9g", "Accès interdit aux cyclomoteurs", INTERDICTION, "B9g.svg", (0.8505, 0.8505)),
    fiche("B9h", "Accès interdit aux motocyclettes", INTERDICTION, "B9h.svg", (0.8461, 0.8462)),
    fiche("B9i", "Accès interdit aux caravanes et remorques de plus de 250 kg", INTERDICTION, "B9i.svg", (0.8461, 0.8461)),
    fiche("B10a", "Accès interdit : longueur de plus de 10 m", INTERDICTION, "B10a.svg", (0.8505, 0.8505)),
    fiche("B11", "Accès interdit : largeur de plus de 2,5 m", INTERDICTION, "B11.svg", (0.8505, 0.8505)),
    fiche("B12", "Accès interdit : hauteur de plus de 3,5 m", INTERDICTION, "B12.svg", (0.8505, 0.8505)),
    fiche("B13", "Accès interdit : plus de 5,5 t", INTERDICTION, "B13.svg", (0.8505, 0.8505)),
    fiche("B13a", "Accès interdit : plus de 2 t par essieu", INTERDICTION, "B13a.svg", (0.8505, 0.8505)),
    fiche("B15", "Céder le passage au sens inverse", INTERDICTION, "B15.svg", (0.8505, 0.8505)),
    fiche("B16", "Signaux sonores interdits", INTERDICTION, "B16.svg", (0.8505, 0.8505)),
    fiche("B18a", "Accès interdit aux matières explosives ou inflammables", INTERDICTION, "B18a.svg", (0.8505, 0.8505)),
    fiche("B18b", "Accès interdit aux matières polluant les eaux", INTERDICTION, "B18b.svg", (0.8505, 0.8505)),
    fiche("B18c", "Accès interdit aux matières dangereuses", INTERDICTION, "B18c.svg", (0.8505, 0.8505)),
    fiche("B19", "Autre interdiction (exemple : troupeaux)", INTERDICTION, "B19.svg", (0.8505, 0.8505)),
    fiche("B34", "Fin d'interdiction de dépasser", INTERDICTION, "B34.svg", (0.8505, 0.8505)),
    fiche("B34a", "Fin d'interdiction de dépasser pour les camions", INTERDICTION, "B34a.svg", (0.8505, 0.8505)),
    fiche("B35", "Fin d'interdiction de l'avertisseur sonore", INTERDICTION, "B35.svg", (0.8505, 0.8505)),
    fiche("B39", "Fin d'interdiction (exemple : skieurs)", INTERDICTION, "B39.svg", (0.8505, 0.8505)),
    fiche("B52", "Entrée d'une zone de rencontre", ZONE_DE_PRESCRIPTION, "B52.svg", (0.6993, 0.6993)),
    fiche("B53", "Sortie d'une zone de rencontre", ZONE_DE_PRESCRIPTION, "B53.svg", (0.6993, 0.6993)),
    fiche("B54", "Entrée d'aire piétonne", ZONE_DE_PRESCRIPTION, "B54.svg", (0.7006, 0.7006)),
    fiche("B55", "Sortie d'aire piétonne", ZONE_DE_PRESCRIPTION, "B55.svg", (0.7006, 0.7006)),
    fiche("B6b1", "Entrée d'une zone à stationnement interdit", ZONE_DE_PRESCRIPTION, "B6b1.svg", (0.7006, 0.7006)),
    fiche("B6b2", "Entrée d'une zone à stationnement alterné semi-mensuel", ZONE_DE_PRESCRIPTION, "B6b2.svg", (0.7006, 0.7006)),
    fiche("B6b3", "Entrée d'une zone à stationnement de durée limitée", ZONE_DE_PRESCRIPTION, "B6b3.svg", (0.7087, 0.7088)),
    fiche("B6b4", "Entrée d'une zone à stationnement payant", ZONE_DE_PRESCRIPTION, "B6b4.svg", (0.7006, 0.7006)),
    fiche("B6b5", "Entrée d'une zone à stationnement alterné et à durée limitée", ZONE_DE_PRESCRIPTION, "B6b5.svg", (0.7087, 0.7088)),
    fiche("B50a", "Sortie de zone à stationnement interdit", ZONE_DE_PRESCRIPTION, "B50a.svg", (0.7006, 0.7006)),
    fiche("B50b", "Sortie de zone à stationnement alterné semi-mensuel", ZONE_DE_PRESCRIPTION, "B50b.svg", (0.7006, 0.7006)),
    fiche("B50c", "Sortie de zone à stationnement de durée limitée", ZONE_DE_PRESCRIPTION, "B50c.svg", (0.7087, 0.7111)),
    fiche("B50d", "Sortie de zone à stationnement payant", ZONE_DE_PRESCRIPTION, "B50d.svg", (0.7006, 0.7006)),
    fiche("B50e", "Sortie de zone à stationnement alterné et à durée limitée", ZONE_DE_PRESCRIPTION, "B50e.svg", (0.7087, 0.7132)),
    fiche("B56", "Entrée de zone à circulation restreinte", GRANDE_ZONE, "B56.svg", (1.200, 1.800)),
    fiche("B57", "Sortie de zone à circulation restreinte", GRANDE_ZONE, "B57.svg", (1.200, 1.800)),
    fiche("B58", "Entrée de zone à équipements d'hiver obligatoires", GRANDE_ZONE, "B58.svg", (1.200, 1.800)),
    fiche("B59", "Sortie de zone à équipements d'hiver obligatoires", GRANDE_ZONE, "B59.svg", (1.200, 1.800)),
    fiche("B21-1", "Tourner à droite avant le panneau", OBLIGATION, "B21-1.svg", (0.8505, 0.8505)),
    fiche("B21-2", "Tourner à gauche avant le panneau", OBLIGATION, "B21-2.svg", (0.8505, 0.8505)),
    fiche("B21a1", "Contournement par la droite", OBLIGATION, "B21a1.svg", (0.8505, 0.8505)),
    fiche("B21a2", "Contournement par la gauche", OBLIGATION, "B21a2.svg", (0.8505, 0.8505)),
    fiche("B21b", "Direction obligatoire : tout droit", OBLIGATION, "B21b.svg", (0.8505, 0.8505)),
    fiche("B21c1", "Direction obligatoire : à droite", OBLIGATION, "B21c1.svg", (0.8505, 0.8505)),
    fiche("B21c2", "Direction obligatoire : à gauche", OBLIGATION, "B21c2.svg", (0.8505, 0.8505)),
    fiche("B21d1", "Directions obligatoires : tout droit ou à droite", OBLIGATION, "B21d1.svg", (0.8505, 0.8505)),
    fiche("B21d2", "Directions obligatoires : tout droit ou à gauche", OBLIGATION, "B21d2.svg", (0.8505, 0.8505)),
    fiche("B21e", "Directions obligatoires : à droite ou à gauche", OBLIGATION, "B21e.svg", (0.8505, 0.8505)),
    fiche("B22b", "Chemin obligatoire pour les piétons", OBLIGATION, "B22b.svg", (0.8505, 0.8505)),
    fiche("B22c", "Chemin obligatoire pour les cavaliers", OBLIGATION, "B22c.svg", (0.8505, 0.8505)),
    fiche("B25 30", "Vitesse minimale de 30 km/h", OBLIGATION, "B25-30.svg", (0.8505, 0.8505)),
    fiche("B25 50", "Vitesse minimale de 50 km/h", OBLIGATION, "B25-50.svg", (0.8505, 0.8505)),
    fiche("B26", "Chaînes à neige obligatoires", OBLIGATION, "B26.svg", (0.8505, 0.8505)),
    fiche("B27a", "Voie réservée aux transports en commun", OBLIGATION, "B27a.svg", (0.8505, 0.8505)),
    fiche("B27b", "Voie réservée aux tramways", OBLIGATION, "B27b.svg", (0.8502, 0.8502)),
    fiche("B41", "Fin de chemin obligatoire pour les piétons", OBLIGATION, "B41.svg", (0.8505, 0.8505)),
    fiche("B42", "Fin de chemin obligatoire pour les cavaliers", OBLIGATION, "B42.svg", (0.8505, 0.8505)),
    fiche("B43", "Fin de vitesse minimale obligatoire", OBLIGATION, "B43.svg", (0.8505, 0.8505)),
    fiche("B44", "Fin d'obligation des chaînes à neige", OBLIGATION, "B44.svg", (0.8505, 0.8505)),
    fiche("B45a", "Fin de voie réservée aux transports en commun", OBLIGATION, "B45a.svg", (0.8505, 0.8505)),
    fiche("B45b", "Fin de voie réservée aux tramways", OBLIGATION, "B45b.svg", (0.8502, 0.8502)),
    fiche("C1a", "Lieu aménagé pour le stationnement", INDICATION, "C1a.svg", (0.7006, 0.7006)),
    fiche("C1b", "Stationnement gratuit à durée limitée", INDICATION, "C1b.svg", (0.7087, 0.7087)),
    fiche("C1c", "Stationnement payant", INDICATION, "C1c.svg", (0.7006, 0.7006)),
    fiche("C3", "Risque d'incendie", INDICATION, "C3.svg", (0.6001, 0.8004)),
    fiche("C4a 30", "Vitesse conseillée : 30 km/h", INDICATION, "C4a_30.svg", (0.7006, 0.7006)),
    fiche("C4a 60", "Vitesse conseillée : 60 km/h", INDICATION, "C4a_60.svg", (0.7006, 0.7006)),
    fiche("C4a 70", "Vitesse conseillée : 70 km/h", INDICATION, "C4a_70.svg", (0.7074, 0.7074)),
    fiche("C4b 30", "Fin de vitesse conseillée : 30 km/h", INDICATION, "C4b_30.svg", (0.7006, 0.7006)),
    fiche("C4b 60", "Fin de vitesse conseillée : 60 km/h", INDICATION, "C4b_60.svg", (0.7006, 0.7006)),
    fiche("C4b 70", "Fin de vitesse conseillée : 70 km/h", INDICATION, "C4b_70.svg", (0.7006, 0.7006)),
    fiche("C5", "Station de taxis", INDICATION, "C5.svg", (0.7006, 0.7006)),
    fiche("C6", "Arrêt d'autobus", INDICATION, "C6.svg", (0.7006, 0.7006)),
    fiche("C8", "Emplacement d'arrêt d'urgence", INDICATION, "C8.svg", (0.7016, 0.7016)),
    fiche("C12", "Circulation à sens unique", INDICATION, "C12.svg", (0.7006, 0.7006)),
    fiche("C13a", "Impasse", INDICATION, "C13a.svg", (0.7006, 0.7006)),
    fiche("C13b", "Présignalisation d'une impasse", INDICATION, "C13b.svg", (0.7006, 0.7006)),
    fiche("C18", "Priorité sur le sens inverse", INDICATION, "C18.svg", (0.7006, 0.7006)),
    fiche("C20a", "Passage pour piétons", INDICATION, "C20a.svg", (0.7066, 0.7052)),
    fiche("C20c", "Traversée de voies de tramways", INDICATION, "C20c.svg", (0.7067, 0.7052)),
    fiche("C27", "Surélévation de chaussée", INDICATION, "C27.svg", (0.7066, 0.7052)),
    fiche("C28 4-3", "Réduction de 4 à 3 voies", INDICATION, "C28_ex1.svg", (0.7006, 0.7006)),
    fiche("C28 3-2", "Réduction de 3 à 2 voies", INDICATION, "C28_ex2.svg", (0.7006, 0.7006)),
    fiche("C28 2-1", "Réduction de 2 à 1 voie", INDICATION, "C28_ex3.svg", (0.7006, 0.7006)),
    fiche("C29a", "Présignalisation d'un créneau de dépassement", INDICATION, "C29a.svg", (0.7133, 0.7133)),
    fiche("C29b", "Créneau : deux voies dans ce sens, une en face", INDICATION, "C29b.svg", (0.7133, 0.7133)),
    fiche("C29c", "Trois voies : une dans ce sens, deux en face", INDICATION, "C29c.svg", (0.7132, 0.7132)),
    fiche("C30", "Fin d'un créneau de dépassement à trois voies", INDICATION, "C30.svg", (0.7133, 0.7132)),
    fiche("C107", "Route à accès réglementé", INDICATION, "C107.svg", (0.7006, 0.7006)),
    fiche("C108", "Fin de route à accès réglementé", INDICATION, "C108.svg", (0.7006, 0.7006)),
    fiche("C111", "Entrée d'un tunnel", INDICATION, "C111.svg", (0.7087, 0.7087)),
    fiche("C112", "Sortie de tunnel", INDICATION, "C112.svg", (0.7065, 0.7087)),
    fiche("C207", "Début d'une section d'autoroute", INDICATION, "C207.svg", (0.7006, 0.7006)),
    fiche("C208", "Fin d'une section d'autoroute", INDICATION, "C208.svg", (0.7006, 0.7006)),
    fiche("M4a", "Véhicules de moins de 3,5 t", PANONCEAU, "M4a.svg", (0.7081, 0.2080)),
    fiche("M4b", "Transports en commun", PANONCEAU, "M4b.svg", (0.7078, 0.2044)),
    fiche("M4c", "Motocyclettes", PANONCEAU, "M4c.svg", (0.7086, 0.2053)),
    fiche("M4f", "Véhicules de plus de 4,5 t", PANONCEAU, "M4f.svg", (0.5030, 0.2039)),
    fiche("M4g", "Transport de marchandises", PANONCEAU, "M4g.svg", (0.7002, 0.3552)),
    fiche("M4h", "Transport de marchandises de plus de 4,5 t", PANONCEAU, "M4h.svg", (0.5034, 0.5540)),
    fiche("M4i", "Véhicules agricoles à moteur", PANONCEAU, "M4i.svg", (0.5031, 0.3541)),
    fiche("M4p", "Piétons", PANONCEAU, "M4p.svg", (0.5044, 0.3536)),
    fiche("M4x", "Caravanes et remorques de plus de 250 kg", PANONCEAU, "M4x.svg", (0.7039, 0.2044)),
    fiche("M4y", "Cavaliers", PANONCEAU, "M4y.svg", (0.7002, 0.3502)),
    fiche("M5a", "Stop à 150 m", PANONCEAU, "M5a.svg", (0.5038, 0.5061)),
    fiche("M5b", "Stop à 150 m, sur une ligne", PANONCEAU, "M5b.svg", (0.5030, 0.1537)),
    fiche("M6a", "Stationnement gênant", PANONCEAU, "M6a.svg", (0.5048, 0.1554)),
    fiche("M6h", "Sauf personnes handicapées", PANONCEAU, "M6h.svg", (0.5034, 0.1539)),
    fiche("M8a", "Début de la section", PANONCEAU, "M8a.svg", (0.2030, 0.5044)),
    fiche("M8b", "Fin de la section", PANONCEAU, "M8b.svg", (0.2037, 0.5034)),
    fiche("M8c", "Rappel dans la section", PANONCEAU, "M8c.svg", (0.2025, 0.5009)),
    fiche("M8d", "Section à droite", PANONCEAU, "M8d.svg", (0.5005, 0.2004)),
    fiche("M8e", "Section à gauche", PANONCEAU, "M8e.svg", (0.5005, 0.2004)),
    fiche("M8f", "Section à droite et à gauche", PANONCEAU, "M8f.svg", (0.7000, 0.2004)),
    fiche("M9c", "Cédez le passage", PANONCEAU, "M9C.svg", (0.5003, 0.2006)),
    fiche("M9d", "Passage pour piétons surélevé", PANONCEAU, "M9D.svg", (0.7003, 0.2005)),
    fiche("M9j1", "Risque de heurt de véhicules lents en descente", PANONCEAU, "M9j1.svg", (0.9009, 0.5009)),
    fiche("M9j2", "Risque de heurt de véhicules lents en montée", PANONCEAU, "M9j2.svg", (0.9022, 0.5022)),
];

/// Modèle du catalogue : son rang dans la table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Modele(u8);

/// Où un modèle s'emploie, pour le catalogue : rangement choisi par Visura.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Usage {
    /// Courant en rase campagne.
    Courant,
    Agglomeration,
    /// D'autoroute, ou rare.
    Rare,
}

const EN_AGGLOMERATION: &[&str] = &[
    "B30",
    "B51",
    "B52",
    "B53",
    "B54",
    "B55",
    "B6b1",
    "B6b2",
    "B6b3",
    "B6b4",
    "B6b5",
    "B50a",
    "B50b",
    "B50c",
    "B50d",
    "B50e",
    "B56",
    "B57",
    "A2b",
    "A9a",
    "A9b",
    "A13b",
    "B6a1",
    "B6a2",
    "B6a3",
    "B6d",
    "B9a",
    "B9f",
    "B16",
    "B35",
    "B22b",
    "B27a",
    "B27b",
    "B41",
    "B45a",
    "B45b",
    "C1b",
    "C1c",
    "C5",
    "C13d",
    "C20a",
    "C20c",
    "C27",
    "M6a",
    "M6h",
    "M8a",
    "M8b",
    "M8c",
    "M8d",
    "M8e",
    "M8f",
    "M9d",
    "M12a",
    "M12b",
    "M12b droite",
];
const RARES: &[&str] = &[
    "J1 bis", "M9v1", "A6", "A8", "A20", "A23", "A24", "B4", "B5a", "B5b", "B5c", "B7a", "B9c",
    "B9e", "B9g", "B9h", "B9i", "B13a", "B18a", "B18b", "B18c", "B19", "B39", "B21e", "B22c",
    "B25 30", "B25 50", "B26", "B42", "B43", "B44", "B58", "B59", "C3", "C4a 30", "C4b 30",
    "C28 4-3", "C111", "C112", "C207", "C208", "M4a", "M4b", "M4c", "M4d2", "M4x", "M4y",
];

impl Modele {
    pub fn usage(self) -> Usage {
        let code = &self.fiche().code;
        if EN_AGGLOMERATION.contains(code) {
            Usage::Agglomeration
        } else if RARES.contains(code) {
            Usage::Rare
        } else {
            Usage::Courant
        }
    }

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
            Format::GrandeZone => GRANDES_ZONES[rang] / GRANDES_ZONES[normale],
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
    fn les_panneaux_ranges_a_part_sont_au_catalogue() {
        for code in EN_AGGLOMERATION.iter().chain(RARES) {
            assert!(Modele::par_code(code).is_some(), "{code}");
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
    fn la_table_tient_dans_un_rang_d_un_octet() {
        assert!(TABLE.len() < 256, "{}", TABLE.len());
    }

    #[test]
    fn chaque_famille_a_des_modeles() {
        for famille in Famille::TOUTES {
            assert!(
                Modele::tous().any(|m| m.fiche().famille == famille),
                "{}",
                famille.nom()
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
        // Carré sur pointe : le côté nominal règle aussi la diagonale
        let diagonale = cote("AB6", Gamme::Normale).0;
        assert!((cote("AB6", Gamme::Petite).0 / diagonale - 500.0 / 700.0).abs() < 1e-9);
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
