// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Règles d'implantation de l'IISR qu'un panneau posé ne suit pas. Elles avertissent sans rien interdire.

use serde::{Deserialize, Serialize};

use crate::simulation::modeles::{Famille, Format, Gamme, Modele};
use crate::simulation::objets::{Dessin, Panneau};

/// Du bord de chaussée à l'aplomb du panneau (m) : IISR 1re partie, art. 8 i).
const RECUL_DU_PANNEAU: f64 = 0.70;
/// Du bord de chaussée au support en rase campagne (m) : même article.
const RECUL_DU_SUPPORT: f64 = 2.0;
/// Hauteur sous panneau (m) en rase campagne et au plus en agglomération : art. 9 a et b.
const HAUTEUR_EN_RASE_CAMPAGNE: f64 = 1.0;
const HAUTEUR_EN_AGGLOMERATION: f64 = 2.30;
/// Intervalle (m) le plus court entre des balises J1 : art. 9-2 B.
const INTERVALLE_DES_J1: f64 = 8.0;
/// Écart (m) sous lequel une valeur est à son seuil : un dixième de millimètre.
const TOLERANCE: f64 = 1e-4;

/// Où est la route de la photo.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Lieu {
    #[default]
    RaseCampagne,
    Agglomeration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Alerte {
    pub texte: &'static str,
    pub source: &'static str,
}

const PANNEAU_TROP_PRES: Alerte = Alerte {
    texte: "Panneau à moins de 0,70 m du bord de chaussée, ou au-dessus d'elle.",
    source: "IISR 1re partie, art. 8 i)",
};
const SUPPORT_TROP_PRES: Alerte = Alerte {
    texte: "En rase campagne, support à 2 m au moins du bord de chaussée, sauf circonstances particulières.",
    source: "IISR 1re partie, art. 8 i)",
};
const SUPPORT_EXCLUSIF: Alerte = Alerte {
    texte: "Le support d'un AB3a ou d'un AB4 ne porte aucun autre panneau.",
    source: "IISR 1re partie, art. 8",
};
const TROP_BAS: Alerte = Alerte {
    texte: "En rase campagne, hauteur sous panneau de 1 m en principe.",
    source: "IISR 1re partie, art. 9 a)",
};
const TROP_HAUT: Alerte = Alerte {
    texte: "En agglomération, hauteur sous panneau de 2,30 m au plus.",
    source: "IISR 1re partie, art. 9 b)",
};
const MINIATURE: Alerte = Alerte {
    texte: "La gamme miniature est réservée à l'agglomération et aux tunnels.",
    source: "IISR 1re partie, art. 5-3",
};
const J1_SERREES: Alerte = Alerte {
    texte: "Balises J1 à moins de 8 m les unes des autres.",
    source: "IISR 1re partie, art. 9-2 B",
};

/// Ce que les règles regardent d'un support.
struct Support {
    modeles: Vec<Option<Modele>>,
    /// Largeur (m) du plus large dessin.
    largeur: f64,
    cylindre: bool,
}

impl Support {
    fn de(panneau: &Panneau, importees: &[[f64; 2]]) -> Self {
        let dessins = panneau.dessins.iter().flatten();
        let modeles: Vec<Option<Modele>> = dessins
            .clone()
            .map(|&dessin| match dessin {
                Dessin::Modele(modele) => Some(modele),
                Dessin::Importe(_) => None,
            })
            .collect();
        let largeur = dessins
            .filter_map(|&dessin| match dessin {
                Dessin::Modele(modele) => Some(modele.dimensions(panneau.gamme).0),
                Dessin::Importe(rang) => importees.get(rang as usize).map(|taille| taille[0]),
            })
            .fold(0.0, f64::max);
        let cylindre = modeles
            .first()
            .copied()
            .flatten()
            .is_some_and(|m| m.fiche().format == Format::Cylindre);
        Self {
            modeles,
            largeur,
            cylindre,
        }
    }

    fn porte(&self, codes: &[&str]) -> bool {
        self.modeles
            .iter()
            .flatten()
            .any(|m| codes.contains(&m.fiche().code))
    }

    /// Un importé compte comme un panneau.
    fn panneaux_sans_les_panonceaux(&self) -> usize {
        self.modeles
            .iter()
            .filter(|m| m.is_none_or(|m| m.fiche().famille != Famille::Panonceaux))
            .count()
    }
}

/// Jour (m) entre la chaussée, de la référence (0) à `bord_oppose`, et l'intervalle en travers `centre` ± `demi` ;
/// négatif s'ils se recouvrent.
fn jour(bord_oppose: f64, centre: f64, demi: f64) -> f64 {
    let (gauche, droite) = (bord_oppose.min(0.0), bord_oppose.max(0.0));
    (centre - demi - droite).max(gauche - centre - demi)
}

/// Alertes de recul à une abscisse : (panneau, support).
fn trop_pres(panneau: &Panneau, support: &Support, bord_oppose: f64) -> (bool, bool) {
    let rotation = panneau.rotation.to_radians();
    let demi = support.largeur / 2.0 * rotation.cos().abs();
    let du_panneau = jour(bord_oppose, panneau.decalage, demi) < RECUL_DU_PANNEAU - TOLERANCE;
    let du_support = jour(bord_oppose, panneau.decalage, 0.0) < RECUL_DU_SUPPORT - TOLERANCE;
    (du_panneau, du_support)
}

/// Règles que `panneau` ne suit pas en ce `lieu` ; `bord_oppose` donne le décalage (m) de l'autre bord de chaussée à
/// une abscisse, `importees` les (largeur, hauteur) des dessins importés.
pub fn alertes(
    panneau: &Panneau,
    lieu: Lieu,
    bord_oppose: &dyn Fn(f64) -> f64,
    importees: &[[f64; 2]],
) -> Vec<Alerte> {
    let support = Support::de(panneau, importees);
    if support.modeles.is_empty() {
        return Vec::new();
    }
    let (nombre, intervalle) = panneau
        .repetition
        .map_or((1, 0.0), |r| (r.nombre.max(1), r.intervalle));
    let reculs: Vec<(bool, bool)> = (0..nombre)
        .map(|k| bord_oppose(panneau.abscisse + f64::from(k) * intervalle))
        .map(|bord| trop_pres(panneau, &support, bord))
        .collect();
    let rase_campagne = lieu == Lieu::RaseCampagne;
    let pose_haute = !support.cylindre;
    let regles = [
        (reculs.iter().any(|r| r.0), PANNEAU_TROP_PRES),
        (
            rase_campagne && reculs.iter().any(|r| r.1),
            SUPPORT_TROP_PRES,
        ),
        (
            support.porte(&["AB3a", "AB4"]) && support.panneaux_sans_les_panonceaux() > 1,
            SUPPORT_EXCLUSIF,
        ),
        (
            pose_haute && rase_campagne && panneau.hauteur < HAUTEUR_EN_RASE_CAMPAGNE - TOLERANCE,
            TROP_BAS,
        ),
        (
            pose_haute && !rase_campagne && panneau.hauteur > HAUTEUR_EN_AGGLOMERATION + TOLERANCE,
            TROP_HAUT,
        ),
        (
            pose_haute && rase_campagne && panneau.gamme == Gamme::Miniature,
            MINIATURE,
        ),
        (
            support.porte(&["J1", "J1 bis"])
                && nombre > 1
                && intervalle < INTERVALLE_DES_J1 - TOLERANCE,
            J1_SERREES,
        ),
    ];
    regles
        .into_iter()
        .filter_map(|(enfreinte, alerte)| enfreinte.then_some(alerte))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::objets::Repetition;

    fn dessin(code: &str) -> Option<Dessin> {
        Modele::par_code(code).map(Dessin::Modele)
    }

    /// Chaussée de 6 m à gauche de la référence.
    fn de(panneau: Panneau, lieu: Lieu) -> Vec<Alerte> {
        alertes(&panneau, lieu, &|_| -6.0, &[])
    }

    fn pose(decalage: f64) -> Panneau {
        Panneau {
            decalage,
            rotation: 0.0,
            ..Panneau::default()
        }
    }

    #[test]
    fn les_reculs_du_panneau_et_du_support() {
        // C113 de 0,701 m : son bord est à 0,70 m quand son axe est à 1,0505 m
        for (cote, decalage) in [(1.0, 0.0), (-1.0, -6.0)] {
            let a = |recul: f64, lieu| de(pose(decalage + cote * recul), lieu);
            assert_eq!(a(1.06, Lieu::Agglomeration), []);
            assert_eq!(a(1.04, Lieu::Agglomeration), [PANNEAU_TROP_PRES]);
            assert_eq!(a(2.01, Lieu::RaseCampagne), []);
            assert_eq!(a(1.99, Lieu::RaseCampagne), [SUPPORT_TROP_PRES]);
        }
        assert_eq!(de(pose(-3.0), Lieu::Agglomeration), [PANNEAU_TROP_PRES]);
    }

    #[test]
    fn les_hauteurs_et_la_miniature() {
        let haut = |hauteur, lieu| {
            de(
                Panneau {
                    hauteur,
                    ..pose(3.0)
                },
                lieu,
            )
        };
        assert_eq!(haut(1.0, Lieu::RaseCampagne), []);
        assert_eq!(haut(0.99, Lieu::RaseCampagne), [TROP_BAS]);
        assert_eq!(haut(2.30, Lieu::Agglomeration), []);
        assert_eq!(haut(2.31, Lieu::Agglomeration), [TROP_HAUT]);
        let miniature = Panneau {
            gamme: Gamme::Miniature,
            ..pose(3.0)
        };
        assert_eq!(de(miniature, Lieu::RaseCampagne), [MINIATURE]);
        assert_eq!(de(miniature, Lieu::Agglomeration), []);
        let balise = Panneau {
            dessins: [dessin("J1"), None, None],
            hauteur: 0.0,
            ..miniature
        };
        assert_eq!(de(balise, Lieu::RaseCampagne), []);
    }

    #[test]
    fn le_support_d_un_stop_ne_porte_qu_un_panonceau() {
        let avec = |second| {
            let panneau = Panneau {
                dessins: [dessin("AB4"), second, None],
                ..pose(3.0)
            };
            de(panneau, Lieu::RaseCampagne)
        };
        assert_eq!(avec(dessin("M1 150 m")), []);
        assert_eq!(avec(dessin("B14 50")), [SUPPORT_EXCLUSIF]);
        assert_eq!(avec(Some(Dessin::Importe(0))), [SUPPORT_EXCLUSIF]);
    }

    #[test]
    fn les_balises_j1_a_huit_metres_au_moins() {
        let serie = |intervalle| {
            let panneau = Panneau {
                dessins: [dessin("J1"), None, None],
                repetition: Some(Repetition {
                    nombre: 3,
                    intervalle,
                }),
                ..pose(3.0)
            };
            de(panneau, Lieu::RaseCampagne)
        };
        assert_eq!(serie(8.0), []);
        assert_eq!(serie(7.9), [J1_SERREES]);
    }
}
