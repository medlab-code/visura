// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Règles d'implantation de l'IISR qu'un panneau posé ne suit pas. Elles avertissent sans rien interdire.

use serde::{Deserialize, Serialize};

use crate::simulation::modeles::{Format, Gamme, Modele};
use crate::simulation::objets::{Dessin, Objet, ObjetPose, Panneau};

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

/// Règle d'implantation qu'un objet peut ne pas suivre. Le rang de chacune est enregistré ([`Regles`]) : ajouter à la fin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Regle {
    PanneauTropPres,
    SupportTropPres,
    SupportExclusif,
    TropBas,
    TropHaut,
    Miniature,
    J1Serrees,
    AplatSeul,
}

/// Des règles, enregistrées avec un objet : celles que l'utilisateur garde enfreintes par choix.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Regles(u16);

impl Regles {
    pub fn est_vide(&self) -> bool {
        self.0 == 0
    }

    pub fn contient(self, regle: Regle) -> bool {
        self.0 & (1 << regle as u16) != 0
    }

    #[must_use]
    pub fn avec(self, regle: Regle) -> Self {
        Self(self.0 | (1 << regle as u16))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Alerte {
    pub regle: Regle,
    pub texte: &'static str,
    pub source: &'static str,
}

const PANNEAU_TROP_PRES: Alerte = Alerte {
    regle: Regle::PanneauTropPres,
    texte: "Panneau à moins de 0,70 m du bord de chaussée, ou au-dessus d'elle.",
    source: "IISR 1re partie, art. 8 i)",
};
const SUPPORT_TROP_PRES: Alerte = Alerte {
    regle: Regle::SupportTropPres,
    texte: "En rase campagne, support à 2 m au moins du bord de chaussée, sauf circonstances particulières.",
    source: "IISR 1re partie, art. 8 i)",
};
const SUPPORT_EXCLUSIF: Alerte = Alerte {
    regle: Regle::SupportExclusif,
    texte: "Le support d'un AB3a ou d'un AB4 ne porte aucun autre panneau.",
    source: "IISR 1re partie, art. 8",
};
const TROP_BAS: Alerte = Alerte {
    regle: Regle::TropBas,
    texte: "En rase campagne, hauteur sous panneau de 1 m en principe.",
    source: "IISR 1re partie, art. 9 a)",
};
const TROP_HAUT: Alerte = Alerte {
    regle: Regle::TropHaut,
    texte: "En agglomération, hauteur sous panneau de 2,30 m au plus.",
    source: "IISR 1re partie, art. 9 b)",
};
const MINIATURE: Alerte = Alerte {
    regle: Regle::Miniature,
    texte: "La gamme miniature est réservée à l'agglomération et aux tunnels.",
    source: "IISR 1re partie, art. 5-3",
};
const J1_SERREES: Alerte = Alerte {
    regle: Regle::J1Serrees,
    texte: "Balises J1 à moins de 8 m les unes des autres.",
    source: "IISR 1re partie, art. 9-2 B",
};

const APLAT_SEUL: Alerte = Alerte {
    regle: Regle::AplatSeul,
    texte: "Un revêtement de couleur ne remplace pas le marquage",
    source: "IISR 7e partie, art. 113-1",
};

/// Un revêtement de couleur est visible sans aucune bande ni ligne visible.
pub fn aplat_sans_marquage(objets: &[ObjetPose]) -> Option<Alerte> {
    let visible = |filtre: fn(&Objet) -> bool| objets.iter().any(|p| p.visible && filtre(&p.objet));
    let aplat = visible(|o| matches!(o, Objet::Aplat(_)));
    let marquage = visible(|o| matches!(o, Objet::Bande(_) | Objet::Ligne(_)));
    (aplat && !marquage).then_some(APLAT_SEUL)
}

/// Changement d'un seul réglage qui fait suivre une règle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Correction {
    /// Support à cette distance (m) du bord de chaussée de son côté.
    Distance(f64),
    /// Hauteur (m) sous le panneau.
    Hauteur(f64),
    Gamme(Gamme),
    /// Intervalle (m) entre les exemplaires.
    Intervalle(f64),
}

/// Au centimètre supérieur : arrondie vers la chaussée, la place resterait en défaut.
fn au_centimetre_au_dessus(metres: f64) -> f64 {
    ((metres - TOLERANCE) * 100.0).ceil() / 100.0
}

/// Le support de `panneau` écarté du bord de chaussée de son côté, assez pour le support et pour le panneau.
fn ecarter(
    panneau: &Panneau,
    lieu: Lieu,
    bord_oppose: &dyn Fn(f64) -> f64,
    importees: &[[f64; 2]],
) -> (Correction, Panneau) {
    let support = Support::de(panneau, importees);
    let demi = support.largeur / 2.0 * panneau.rotation.to_radians().cos().abs();
    let mut distance = au_centimetre_au_dessus(RECUL_DU_PANNEAU + demi);
    if lieu == Lieu::RaseCampagne {
        distance = distance.max(RECUL_DU_SUPPORT);
    }
    let oppose = bord_oppose(panneau.abscisse);
    // Sens qui sort de la chaussée du côté de la référence
    let dehors = if oppose > 0.0 { -1.0 } else { 1.0 };
    let en_face = (panneau.decalage - oppose / 2.0) * dehors < 0.0;
    let bord = if en_face {
        panneau.abscisses().map(bord_oppose).fold(oppose, |a, b| {
            if dehors > 0.0 { a.min(b) } else { a.max(b) }
        })
    } else {
        0.0
    };
    let sens = if en_face { -dehors } else { dehors };
    let decalage = sens * au_centimetre_au_dessus(sens * bord + distance);
    let corrige = Panneau {
        decalage,
        ..*panneau
    };
    (Correction::Distance(distance), corrige)
}

/// La correction d'une règle enfreinte et le panneau corrigé ; `None` s'il n'y en a pas de simple et sûre.
pub fn correction(
    panneau: &Panneau,
    regle: Regle,
    lieu: Lieu,
    bord_oppose: &dyn Fn(f64) -> f64,
    importees: &[[f64; 2]],
) -> Option<(Correction, Panneau)> {
    let mut corrige = *panneau;
    let correction = match regle {
        Regle::PanneauTropPres | Regle::SupportTropPres => {
            return Some(ecarter(panneau, lieu, bord_oppose, importees));
        }
        Regle::TropBas => {
            corrige.hauteur = HAUTEUR_EN_RASE_CAMPAGNE;
            Correction::Hauteur(corrige.hauteur)
        }
        Regle::TropHaut => {
            corrige.hauteur = HAUTEUR_EN_AGGLOMERATION;
            Correction::Hauteur(corrige.hauteur)
        }
        Regle::Miniature => {
            corrige.gamme = Gamme::Petite;
            Correction::Gamme(corrige.gamme)
        }
        Regle::J1Serrees => {
            let serie = corrige.repetition.as_mut()?;
            serie.intervalle = INTERVALLE_DES_J1;
            Correction::Intervalle(serie.intervalle)
        }
        Regle::SupportExclusif | Regle::AplatSeul => return None,
    };
    Some((correction, corrige))
}

/// Alertes non gardées des objets visibles ; celle des revêtements sans marquage compte une fois.
pub fn points_a_verifier(
    objets: &[ObjetPose],
    lieu: Lieu,
    bord_oppose: Option<&dyn Fn(f64) -> f64>,
    importees: &[[f64; 2]],
) -> usize {
    let visibles = || objets.iter().filter(|pose| pose.visible);
    let des_panneaux: usize = visibles()
        .filter_map(|pose| {
            let Objet::Panneau(panneau) = pose.objet else {
                return None;
            };
            // Au carrefour, les règles restantes se vérifient sans ligne de référence
            let sans_bord: &dyn Fn(f64) -> f64 = &|_| 0.0;
            let bord = bord_oppose.or(panneau.carrefour.map(|_| sans_bord))?;
            let a_voir = alertes(&panneau, lieu, bord, importees)
                .iter()
                .filter(|a| !pose.gardees.contient(a.regle))
                .count();
            Some(a_voir)
        })
        .sum();
    let aplat_non_garde = aplat_sans_marquage(objets).is_some()
        && visibles().any(|pose| {
            matches!(pose.objet, Objet::Aplat(_)) && !pose.gardees.contient(Regle::AplatSeul)
        });
    des_panneaux + usize::from(aplat_non_garde)
}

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
            .filter(|m| m.is_none_or(|m| m.fiche().format != Format::Panonceau))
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
    // Au carrefour, pas de bord de chaussée à respecter, et un seul exemplaire
    let au_carrefour = panneau.carrefour.is_some();
    let (nombre, intervalle) = panneau
        .repetition
        .filter(|_| !au_carrefour)
        .map_or((1, 0.0), |r| (r.nombre.max(1), r.intervalle));
    // Le panneau trop près l'est aussi par son support : une seule alerte, la plus grave
    let reculs: Vec<(bool, bool)> = (0..nombre)
        .filter(|_| !au_carrefour)
        .map(|k| bord_oppose(panneau.abscisse + f64::from(k) * intervalle))
        .map(|bord| trop_pres(panneau, &support, bord))
        .collect();
    let rase_campagne = lieu == Lieu::RaseCampagne;
    let panneau_trop_pres = reculs.iter().any(|r| r.0);
    let pose_haute = !support.cylindre;
    let regles = [
        (panneau_trop_pres, PANNEAU_TROP_PRES),
        (
            rase_campagne && !panneau_trop_pres && reculs.iter().any(|r| r.1),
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
    use geo::geodesie::LonLat;

    use super::*;
    use crate::simulation::objets::{Aplat, AuCarrefour, BandeCyclable, Ligne, Marque, Repetition};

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
    fn un_aplat_ne_remplace_pas_le_marquage() {
        let pose = |objet, visible| ObjetPose {
            objet,
            visible,
            gardees: Regles::default(),
        };
        let aplat = pose(Objet::Aplat(Aplat::default()), true);
        assert_eq!(aplat_sans_marquage(&[]), None);
        assert_eq!(aplat_sans_marquage(&[aplat]), Some(APLAT_SEUL));
        let marque = pose(Objet::Marque(Marque::default()), true);
        assert_eq!(aplat_sans_marquage(&[aplat, marque]), Some(APLAT_SEUL));
        for marquage in [
            Objet::Ligne(Ligne::default()),
            Objet::Bande(BandeCyclable::default()),
        ] {
            assert_eq!(aplat_sans_marquage(&[aplat, pose(marquage, true)]), None);
            let cache = pose(marquage, false);
            assert_eq!(aplat_sans_marquage(&[aplat, cache]), Some(APLAT_SEUL));
        }
        let cache = pose(aplat.objet, false);
        assert_eq!(aplat_sans_marquage(&[cache]), None);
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

    /// Les règles de distance de `panneau` sur une chaussée de 6 m à gauche de la référence.
    fn distances_enfreintes(panneau: &Panneau, lieu: Lieu) -> usize {
        de(*panneau, lieu)
            .iter()
            .filter(|a| matches!(a.regle, Regle::PanneauTropPres | Regle::SupportTropPres))
            .count()
    }

    #[test]
    fn le_support_s_ecarte_du_bon_cote_de_la_route() {
        let bord = |_| -6.0;
        // Trop près de la référence, sur la chaussée, puis trop près du bord d'en face
        for (depart, attendu) in [(1.27, 2.0), (-1.0, 2.0), (-6.5, -8.0), (-5.0, -8.0)] {
            let panneau = pose(depart);
            let (correction, corrige) = correction(
                &panneau,
                Regle::SupportTropPres,
                Lieu::RaseCampagne,
                &bord,
                &[],
            )
            .expect("correction");
            assert_eq!(correction, Correction::Distance(2.0), "{depart}");
            assert!(
                (corrige.decalage - attendu).abs() < 1e-9,
                "{}",
                corrige.decalage
            );
            assert_eq!(distances_enfreintes(&corrige, Lieu::RaseCampagne), 0);
        }
    }

    #[test]
    fn en_agglomeration_le_panneau_s_ecarte_de_sa_demi_largeur() {
        let (correction, corrige) = correction(
            &pose(0.2),
            Regle::PanneauTropPres,
            Lieu::Agglomeration,
            &|_| -6.0,
            &[],
        )
        .expect("correction");
        assert_eq!(correction, Correction::Distance(corrige.decalage));
        assert!(corrige.decalage > 1.0 && corrige.decalage < 1.1);
        assert_eq!(distances_enfreintes(&corrige, Lieu::Agglomeration), 0);
    }

    #[test]
    fn une_correction_d_un_reglage_ote_l_alerte_les_autres_n_en_ont_pas() {
        let bord = |_| -6.0;
        for (hauteur, regle, lieu) in [
            (0.4, Regle::TropBas, Lieu::RaseCampagne),
            (2.8, Regle::TropHaut, Lieu::Agglomeration),
        ] {
            let panneau = Panneau {
                hauteur,
                ..pose(3.0)
            };
            let (_, corrige) = correction(&panneau, regle, lieu, &bord, &[]).expect("hauteur");
            assert_eq!(de(corrige, lieu), []);
        }
        let exclusif = correction(
            &pose(3.0),
            Regle::SupportExclusif,
            Lieu::RaseCampagne,
            &bord,
            &[],
        );
        assert_eq!(exclusif, None);
    }

    #[test]
    fn une_regle_gardee_sort_du_compte_une_nouvelle_y_entre() {
        let mut objet = ObjetPose {
            objet: Objet::Panneau(pose(1.2)),
            visible: true,
            gardees: Regles::default(),
        };
        let bord = |_| -6.0;
        let compte = |objet: ObjetPose, lieu| points_a_verifier(&[objet], lieu, Some(&bord), &[]);
        assert_eq!(compte(objet, Lieu::RaseCampagne), 1);
        objet.gardees = objet.gardees.avec(Regle::SupportTropPres);
        assert_eq!(compte(objet, Lieu::RaseCampagne), 0);
        let Objet::Panneau(panneau) = &mut objet.objet else {
            unreachable!()
        };
        panneau.hauteur = 0.5;
        assert_eq!(compte(objet, Lieu::RaseCampagne), 1);
        objet.visible = false;
        assert_eq!(compte(objet, Lieu::RaseCampagne), 0);
    }

    #[test]
    fn au_carrefour_ni_recul_ni_balises_serrees() {
        let carrefour = AuCarrefour {
            pied: LonLat {
                lon: 5.0,
                lat: 47.0,
            },
            cap: 0.0,
        };
        let sur_la_chaussee = Panneau {
            carrefour: Some(carrefour),
            ..pose(-3.0)
        };
        assert_eq!(de(sur_la_chaussee, Lieu::RaseCampagne), []);
        let balises = Panneau {
            dessins: [dessin("J1"), None, None],
            hauteur: 0.0,
            repetition: Some(Repetition {
                nombre: 3,
                intervalle: 1.0,
            }),
            ..sur_la_chaussee
        };
        assert_eq!(de(balises, Lieu::RaseCampagne), []);
        // Les autres règles restent, comptées même sans ligne de référence
        let bas = Panneau {
            hauteur: 0.5,
            ..sur_la_chaussee
        };
        assert_eq!(de(bas, Lieu::RaseCampagne), [TROP_BAS]);
        let objet = ObjetPose {
            objet: Objet::Panneau(bas),
            visible: true,
            gardees: Default::default(),
        };
        assert_eq!(
            points_a_verifier(&[objet], Lieu::RaseCampagne, None, &[]),
            1
        );
    }
}
