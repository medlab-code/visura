// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Bords, accotements et talus réglés à la main : valeurs gardées par photo, limites et curseurs. Sans interface : la
//! carte et le graphique s'en servent tous les deux.

use std::collections::BTreeMap;

use coeur::profil::{
    ChuteManuelle, Cote, NaturePente, Origine, ParCote, Pente, Profil, Reglages, TalusManuel,
};
use interface::theme::nombre;
use serde::{Deserialize, Serialize};

use super::coupe::Coupe;
use super::preferences::{Element, Preferences};

/// Largeur d'un accotement tant qu'elle n'est pas réglée, et la plus petite (m) : valeurs du site. Simple repère, il
/// n'entre dans aucun calcul.
const ACCOTEMENT_DEFAUT: f64 = 3.0;
const ACCOTEMENT_MIN: f64 = 0.10;
/// Écart minimal entre les deux bords, et entre le haut et le pied d'un talus (m) : valeurs du site.
const ECART_MIN: f64 = 0.10;

/// Ce que l'utilisateur peut faire glisser le long du travers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Poignee {
    Bord(Cote),
    Accotement(Cote),
    DepartDeChute(Cote),
    ArriveeDeChute(Cote),
    HautDuTalus(Cote),
    PiedDuTalus(Cote),
}

impl Poignee {
    pub fn est_un_point(self) -> bool {
        matches!(
            self,
            Self::HautDuTalus(_) | Self::PiedDuTalus(_) | Self::DepartDeChute(_)
        )
    }

    pub fn sur_la_carte(self) -> bool {
        matches!(self, Self::Bord(_) | Self::Accotement(_))
    }
}

/// Réglages d'une photo ; ce qui n'est pas réglé suit le calcul.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Recalage {
    /// Distance à l'origine (m).
    pub bords: ParCote<Option<f64>>,
    /// Largeur (m) : l'accotement suit son bord.
    pub accotements: ParCote<Option<f64>>,
    /// Distances au bord (m), que la chute suit.
    pub chute: ParCote<Option<ChuteManuelle>>,
    /// Distances au bord (m), que le talus suit.
    pub talus: ParCote<Option<TalusManuel>>,
}

impl Recalage {
    pub fn est_automatique(&self) -> bool {
        *self == Self::default()
    }

    pub fn accotement(&self, cote: Cote) -> f64 {
        self.accotements.du(cote).unwrap_or(ACCOTEMENT_DEFAUT)
    }

    /// Réglages du calcul : les préférences, et ce qui est réglé sur cette photo.
    pub fn reglages(&self, preferences: &Preferences) -> Reglages {
        Reglages {
            bords: self.bords,
            chute: self.chute,
            talus: self.talus,
            ..preferences.reglages()
        }
    }
}

/// Réglages de toutes les photos de la séance.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Recalages(BTreeMap<String, Recalage>);

impl Recalages {
    pub fn est_vide(&self) -> bool {
        self.0.is_empty()
    }

    pub fn de(&self, photo: &str) -> Recalage {
        self.0.get(photo).copied().unwrap_or_default()
    }

    /// Vrai si `autres` règle une photo qui ne l'est pas encore ici.
    pub fn manque_de(&self, autres: &Self) -> bool {
        autres.0.keys().any(|photo| !self.0.contains_key(photo))
    }

    /// Vrai si les deux règlent une même photo différemment.
    pub fn contredit(&self, autres: &Self) -> bool {
        autres
            .0
            .iter()
            .any(|(photo, reglage)| self.0.get(photo).is_some_and(|mien| mien != reglage))
    }

    /// Ajoute les réglages des photos qui n'en ont pas encore.
    pub fn completer(&mut self, autres: Self) {
        for (photo, recalage) in autres.0 {
            self.0.entry(photo).or_insert(recalage);
        }
    }

    pub fn garder(&mut self, photo: &str, recalage: Recalage) {
        if recalage.est_automatique() {
            self.0.remove(photo);
        } else {
            self.0.insert(photo.to_owned(), recalage);
        }
    }
}

/// Profil calculé sur lequel on règle.
#[derive(Clone, Copy)]
pub struct Reperes<'a> {
    pub profil: &'a Profil,
    pub coupes: &'a [Coupe],
    pub recalage: &'a Recalage,
}

impl<'a> Reperes<'a> {
    fn coupe(&self, le_long: f64) -> Option<&'a Coupe> {
        self.coupes.iter().find(|c| c.le_long == le_long)
    }

    /// Travers où l'on règle la chute d'un côté, et la chute.
    fn chute(&self, cote: Cote) -> Option<(&'a Coupe, ChuteManuelle)> {
        let chute = self.profil.cotes.du(cote).chute?;
        let place = ChuteManuelle {
            depart: chute.depart,
            arrivee: chute.distance,
        };
        Some((self.coupe(chute.le_long)?, place))
    }

    /// Travers où l'on règle le talus d'un côté, et le talus.
    fn talus(&self, cote: Cote) -> Option<(&'a Coupe, TalusManuel)> {
        let talus = self.profil.cotes.du(cote).talus?;
        let place = TalusManuel {
            haut: talus.pente.haut.distance,
            pied: talus.pente.pied.distance,
        };
        Some((self.coupe(talus.le_long)?, place))
    }

    /// Abscisse d'une poignée sur son travers (m) ; `None` si ce profil n'en a pas.
    pub fn abscisse(&self, poignee: Poignee) -> Option<f64> {
        let du_bord = |coupe: &Coupe, cote: Cote, distance: f64| {
            Some(coupe.bord(cote)? + cote.signe() * distance)
        };
        match poignee {
            Poignee::Bord(cote) => self.coupe(0.0)?.bord(cote),
            Poignee::Accotement(cote) => {
                du_bord(self.coupe(0.0)?, cote, self.recalage.accotement(cote))
            }
            Poignee::DepartDeChute(cote) => {
                let (coupe, chute) = self.chute(cote)?;
                du_bord(coupe, cote, chute.depart)
            }
            Poignee::ArriveeDeChute(cote) => {
                let (coupe, chute) = self.chute(cote)?;
                du_bord(coupe, cote, chute.arrivee)
            }
            Poignee::HautDuTalus(cote) => {
                let (coupe, talus) = self.talus(cote)?;
                du_bord(coupe, cote, talus.haut)
            }
            Poignee::PiedDuTalus(cote) => {
                let (coupe, talus) = self.talus(cote)?;
                du_bord(coupe, cote, talus.pied)
            }
        }
    }

    /// Réglages avec la poignée à l'abscisse permise la plus proche de `abscisse`, au centimètre ; `None` si elle ne peut
    /// pas y aller.
    pub fn poser(&self, poignee: Poignee, abscisse: f64) -> Option<Recalage> {
        let mut recalage = *self.recalage;
        match poignee {
            Poignee::Bord(cote) => {
                let coupe = self.coupe(0.0)?;
                // De son côté de l'origine, sans toucher l'autre bord
                let autre = coupe.bord(oppose(cote)).map_or(f64::INFINITY, f64::abs);
                let moins = (ECART_MIN - autre).max(0.0);
                let distance = borner(cote.signe() * abscisse, moins, portee(coupe, cote)?);
                *recalage.bords.du_mut(cote) = Some(distance);
            }
            Poignee::Accotement(cote) => {
                let coupe = self.coupe(0.0)?;
                let bord = cote.signe() * coupe.bord(cote)?;
                let place = portee(coupe, cote)? - bord;
                let largeur = borner(cote.signe() * abscisse - bord, ACCOTEMENT_MIN, place);
                *recalage.accotements.du_mut(cote) = Some(largeur);
            }
            Poignee::DepartDeChute(cote) | Poignee::ArriveeDeChute(cote) => {
                let (coupe, mut place) = self.chute(cote)?;
                let bord = cote.signe() * coupe.bord(cote)?;
                let distance = cote.signe() * abscisse - bord;
                if poignee == Poignee::DepartDeChute(cote) {
                    place.depart = borner(distance, 0.0, place.arrivee - ECART_MIN);
                } else {
                    let loin = portee(coupe, cote)? - bord;
                    place.arrivee = borner(distance, place.depart + ECART_MIN, loin);
                }
                // Le départ reste plus haut que l'arrivée, sinon le calcul reviendrait à la chute automatique
                let altitude = |distance| coupe.altitude(cote.signe() * (bord + distance));
                if altitude(place.depart)? <= altitude(place.arrivee)? {
                    return None;
                }
                *recalage.chute.du_mut(cote) = Some(place);
            }
            Poignee::HautDuTalus(cote) | Poignee::PiedDuTalus(cote) => {
                let (coupe, mut place) = self.talus(cote)?;
                let bord = cote.signe() * coupe.bord(cote)?;
                let distance = cote.signe() * abscisse - bord;
                if poignee == Poignee::HautDuTalus(cote) {
                    place.haut = borner(distance, 0.0, place.pied - ECART_MIN);
                } else {
                    let loin = portee(coupe, cote)? - bord;
                    place.pied = borner(distance, place.haut + ECART_MIN, loin);
                }
                // Le haut reste plus haut que le pied, sinon le calcul reviendrait au talus automatique
                let altitude = |distance| coupe.altitude(cote.signe() * (bord + distance));
                if altitude(place.haut)? <= altitude(place.pied)? {
                    return None;
                }
                *recalage.talus.du_mut(cote) = Some(place);
            }
        }
        Some(recalage)
    }
}

fn oppose(cote: Cote) -> Cote {
    match cote {
        Cote::Gauche => Cote::Droit,
        Cote::Droit => Cote::Gauche,
    }
}

/// Distance à l'origine du dernier terrain lu d'un côté (m).
fn portee(coupe: &Coupe, cote: Cote) -> Option<f64> {
    let bout = match cote {
        Cote::Gauche => coupe.points.first(),
        Cote::Droit => coupe.points.last(),
    };
    bout.map(|&(x, _)| cote.signe() * x)
}

/// Valeur permise la plus proche, au centimètre ; le minimum l'emporte si la place manque.
fn borner(valeur: f64, min: f64, max: f64) -> f64 {
    (100.0 * valeur.min(max).max(min)).round() / 100.0
}

/// Poignée posée sur le travers, et ce qu'elle mesure.
#[derive(Clone, Debug, PartialEq)]
pub struct Curseur {
    pub poignee: Poignee,
    pub abscisse: f64,
    pub texte: String,
}

/// Curseurs d'un profil, sans ceux des éléments masqués. Sur un tablier, les accotements n'ont pas de sens :
/// la plateforme est celle du pont, aucun n'est offert au réglage.
pub fn curseurs(
    reperes: &Reperes,
    preferences: &Preferences,
    origine: Origine,
    sur_un_pont: bool,
) -> Vec<Curseur> {
    let montre = |element| preferences.montre(element);
    Cote::TOUS
        .into_iter()
        .flat_map(|cote| {
            [
                (Poignee::Bord(cote), montre(Element::Bords)),
                (
                    Poignee::Accotement(cote),
                    montre(Element::Accotements) && !sur_un_pont,
                ),
                (Poignee::HautDuTalus(cote), montre(Element::Talus)),
                (Poignee::PiedDuTalus(cote), montre(Element::Talus)),
                (Poignee::DepartDeChute(cote), montre(Element::Chute)),
                (Poignee::ArriveeDeChute(cote), montre(Element::Chute)),
            ]
        })
        .filter(|&(_, montre)| montre)
        .filter_map(|(poignee, _)| {
            Some(Curseur {
                poignee,
                abscisse: reperes.abscisse(poignee)?,
                texte: texte(reperes, poignee, origine)?,
            })
        })
        .collect()
}

/// Sans pourcentage pour un mur : le modèle de terrain l'adoucit, il serait faux.
fn texte_de_la_pente(pente: &Pente) -> String {
    match pente.nature() {
        NaturePente::Talus | NaturePente::Paroi => {
            format!("pente {} %", nombre(100.0 * pente.valeur(), 0))
        }
        NaturePente::ParoiVerticale => "paroi".to_owned(),
    }
}

fn texte(reperes: &Reperes, poignee: Poignee, origine: Origine) -> Option<String> {
    let adjectif = |cote| match cote {
        Cote::Gauche => "gauche",
        Cote::Droit => "droit",
    };
    let cote_nom = |cote| match cote {
        Cote::Gauche => "gauche",
        Cote::Droit => "droite",
    };
    let chute = |cote, bout: &str, distance: f64| {
        let hauteur = reperes.profil.cotes.du(cote).chute?.hauteur;
        Some(format!(
            "{bout} de la chute à {} : {} m du bord · chute {} m",
            cote_nom(cote),
            nombre(distance, 2),
            nombre(hauteur, 2)
        ))
    };
    let talus = |cote, bout: &str, distance: f64| {
        let pente = reperes.profil.cotes.du(cote).talus?.pente;
        Some(format!(
            "{bout} du talus {} : {} m du bord · {}",
            adjectif(cote),
            nombre(distance, 2),
            texte_de_la_pente(&pente)
        ))
    };
    match poignee {
        Poignee::Bord(cote) => {
            let vers = match cote {
                Cote::Gauche => "gauche",
                Cote::Droit => "droite",
            };
            let origine = match origine {
                Origine::Camera => "de la caméra",
                Origine::Axe => "de l'axe",
            };
            let distance = reperes.abscisse(poignee)?.abs();
            let largeur = reperes.profil.largeur.map_or(String::new(), |l| {
                format!(" · largeur {} m", nombre(l.valeur, 2))
            });
            Some(format!(
                "bord {} : {} m à {vers} {origine}{largeur}",
                adjectif(cote),
                nombre(distance, 2)
            ))
        }
        Poignee::Accotement(cote) => Some(format!(
            "accotement {} : {} m depuis le bord",
            adjectif(cote),
            nombre(reperes.recalage.accotement(cote), 2)
        )),
        Poignee::DepartDeChute(cote) => chute(cote, "départ", reperes.chute(cote)?.1.depart),
        Poignee::ArriveeDeChute(cote) => chute(cote, "arrivée", reperes.chute(cote)?.1.arrivee),
        Poignee::HautDuTalus(cote) => talus(cote, "haut", reperes.talus(cote)?.1.haut),
        Poignee::PiedDuTalus(cote) => talus(cote, "pied", reperes.talus(cote)?.1.pied),
    }
}

#[cfg(test)]
mod tests {
    use coeur::profil::PointDeTalus;

    use super::*;
    use crate::profil::essais::Cas;

    fn abscisse(cas: &Cas, poignee: Poignee) -> f64 {
        cas.reperes().abscisse(poignee).expect("poignée")
    }

    #[test]
    fn la_pente_d_un_mur_n_a_pas_de_pourcentage() {
        let pente = |hauteur| Pente {
            haut: PointDeTalus {
                distance: 1.0,
                altitude: hauteur,
            },
            pied: PointDeTalus {
                distance: 2.0,
                altitude: 0.0,
            },
        };
        assert_eq!(texte_de_la_pente(&pente(0.5)), "pente 50 %");
        assert_eq!(texte_de_la_pente(&pente(1.2)), "pente 120 %");
        assert_eq!(texte_de_la_pente(&pente(4.0)), "paroi");
    }

    #[test]
    fn un_bord_regle_change_la_largeur_et_l_accotement_le_suit() {
        let mut cas = Cas::en_remblai();
        cas.regler(Poignee::Accotement(Cote::Droit), 5.0);
        let largeur = cas.recalage.accotement(Cote::Droit);
        cas.regler(Poignee::Bord(Cote::Droit), 3.0);
        assert!((abscisse(&cas, Poignee::Bord(Cote::Droit)) - 3.0).abs() < 1e-9);
        assert!((abscisse(&cas, Poignee::Accotement(Cote::Droit)) - 3.0 - largeur).abs() < 1e-9);
        let gauche = abscisse(&cas, Poignee::Bord(Cote::Gauche));
        let mesuree = cas.calcule.profil.largeur.expect("largeur").valeur;
        assert!((mesuree - (3.0 - gauche)).abs() < 1e-9);
    }

    #[test]
    fn les_bords_restent_de_leur_cote_et_ecartes() {
        let mut cas = Cas::en_remblai();
        cas.regler(Poignee::Bord(Cote::Gauche), 4.0);
        assert!(abscisse(&cas, Poignee::Bord(Cote::Gauche)).abs() < 1e-9);
        cas.regler(Poignee::Bord(Cote::Droit), -4.0);
        assert!((abscisse(&cas, Poignee::Bord(Cote::Droit)) - ECART_MIN).abs() < 1e-9);
        cas.regler(Poignee::Bord(Cote::Droit), 500.0);
        assert!(
            abscisse(&cas, Poignee::Bord(Cote::Droit)) <= 40.0,
            "terrain lu"
        );
    }

    #[test]
    fn le_talus_se_regle_par_son_haut_et_son_pied() {
        let mut cas = Cas::en_remblai();
        let (haut, pied) = (
            Poignee::HautDuTalus(Cote::Droit),
            Poignee::PiedDuTalus(Cote::Droit),
        );
        cas.regler(pied, 6.0);
        cas.regler(haut, 5.0);
        let talus = cas.calcule.profil.cotes.droit.talus.expect("talus");
        assert!(talus.manuel);
        assert!((talus.pente.valeur() - 0.5).abs() < 0.02);
        assert!((abscisse(&cas, haut) - 5.0).abs() < 0.011);
        assert!((abscisse(&cas, pied) - 6.0).abs() < 0.011);
        // Le haut ne passe pas le pied
        cas.regler(haut, 12.0);
        assert!(abscisse(&cas, haut) < abscisse(&cas, pied));
    }

    #[test]
    fn un_talus_remontant_est_refuse() {
        let mut cas = Cas::en_remblai();
        // Sur le fond plat, au-delà du pied : le haut y serait aussi bas que le pied
        cas.regler(Poignee::PiedDuTalus(Cote::Droit), 9.5);
        let avant = cas.recalage;
        assert_eq!(
            cas.reperes().poser(Poignee::HautDuTalus(Cote::Droit), 9.0),
            None
        );
        assert_eq!(cas.recalage, avant);
    }

    #[test]
    fn les_curseurs_disent_ce_qu_ils_mesurent_et_suivent_les_elements_masques() {
        let mut cas = Cas::en_remblai();
        cas.regler(Poignee::Bord(Cote::Gauche), -3.0);
        cas.regler(Poignee::Bord(Cote::Droit), 3.42);
        let curseurs = &cas.calcule.curseurs;
        let bord = curseurs
            .iter()
            .find(|c| c.poignee == Poignee::Bord(Cote::Droit))
            .expect("bord droit");
        assert_eq!(
            bord.texte,
            "bord droit : 3,42 m à droite de la caméra · largeur 6,42 m"
        );
        cas.preferences.montrer(Element::Accotements, false);
        cas.preferences.montrer(Element::Chute, false);
        cas.preferences.montrer(Element::Talus, false);
        cas.recalculer();
        assert_eq!(cas.calcule.curseurs.len(), 2);
    }

    #[test]
    fn la_chute_se_regle_par_son_depart_et_son_arrivee() {
        let mut cas = Cas::en_remblai();
        let (depart, arrivee) = (
            Poignee::DepartDeChute(Cote::Droit),
            Poignee::ArriveeDeChute(Cote::Droit),
        );
        cas.regler(arrivee, 6.0);
        cas.regler(depart, 5.0);
        let chute = cas.calcule.profil.cotes.droit.chute.expect("chute");
        assert!(chute.manuel);
        assert!((chute.hauteur - 0.5).abs() < 0.02);
        assert!((abscisse(&cas, depart) - 5.0).abs() < 0.011);
        assert!((abscisse(&cas, arrivee) - 6.0).abs() < 0.011);
        // Le départ ne passe pas l'arrivée
        cas.regler(depart, 12.0);
        assert!(abscisse(&cas, depart) < abscisse(&cas, arrivee));
        // Une chute remontante (départ aussi bas que l'arrivée) est refusée
        cas.regler(arrivee, 9.5);
        let avant = cas.recalage;
        assert_eq!(cas.reperes().poser(depart, 9.0), None);
        assert_eq!(cas.recalage, avant);
    }

    /// Sur un tablier, la plateforme est celle du pont : pas d'accotement à régler, même tout affiché.
    #[test]
    fn sur_un_tablier_les_curseurs_d_accotement_quittent() {
        let cas = Cas::sur_le_tablier();
        assert!(
            cas.calcule
                .curseurs
                .iter()
                .all(|c| !matches!(c.poignee, Poignee::Accotement(_))),
            "aucun accotement sur un tablier"
        );
        // Hors tablier, le même profil offre ses accotements au réglage
        let cas = Cas::en_remblai();
        assert!(
            cas.calcule
                .curseurs
                .iter()
                .any(|c| matches!(c.poignee, Poignee::Accotement(_)))
        );
    }
}
