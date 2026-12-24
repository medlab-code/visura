// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Couche SIG d'un dossier de travail : objets et réglages.

use coeur::sig::CoucheSig;
use coeur::sig::geojson::ecrire_geojson;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use super::{CoucheChargee, EtatSigSauve, SessionSig, lire_couche_gardee};

/// Nom d'une couche qui n'en a pas.
const SANS_NOM: &str = "couche";

/// Couche et réglages, sans l'état de l'affichage.
pub struct CoucheGardee {
    etat: EtatSigSauve,
    couche: CoucheSig,
}

/// La couche telle qu'elle est écrite dans un dossier de Visura.
#[derive(Serialize, Deserialize)]
struct CoucheEcrite {
    reglages: EtatSigSauve,
    /// GeoJSON.
    objets: Box<RawValue>,
}

impl CoucheGardee {
    pub fn nom(&self) -> &str {
        if self.etat.nom.is_empty() {
            SANS_NOM
        } else {
            &self.etat.nom
        }
    }

    pub fn nombre(&self) -> usize {
        self.couche.objets.len()
    }

    pub fn ecrire(self) -> Result<String, String> {
        let objets = ecrire_geojson(&self.couche)?;
        let ecrite = CoucheEcrite {
            reglages: self.etat,
            objets: RawValue::from_string(objets).map_err(|erreur| erreur.to_string())?,
        };
        serde_json::to_string(&ecrite).map_err(|erreur| erreur.to_string())
    }

    pub fn lire(texte: &str) -> Result<Self, String> {
        let CoucheEcrite { reglages, objets } =
            serde_json::from_str(texte).map_err(|erreur| erreur.to_string())?;
        let couche = lire_couche_gardee(objets.get(), &reglages.colonnes)?;
        Ok(Self {
            etat: reglages,
            couche,
        })
    }
}

impl SessionSig {
    /// La couche, pour un dossier de travail. Le chemin de son fichier n'y est pas : il ne vaut que sur ce poste.
    pub fn couche_a_garder(&self) -> Option<CoucheGardee> {
        let chargee = self.couche.as_ref()?;
        Some(CoucheGardee {
            etat: EtatSigSauve {
                chemin_geojson: None,
                modifiee: true,
                ..EtatSigSauve::de(chargee)
            },
            couche: chargee.couche.clone(),
        })
    }

    /// Remplace la couche par celle d'un dossier de travail et cadre la carte dessus. Elle n'est dans aucun fichier de
    /// ce poste : elle est à enregistrer.
    pub fn reprendre_du_dossier(&mut self, gardee: CoucheGardee) {
        let emprise = gardee.couche.emprise();
        self.remplacer_la_couche(CoucheChargee::reprise(gardee.etat, gardee.couche, || {
            SANS_NOM.to_owned()
        }));
        self.emprise_a_cadrer = emprise;
        self.message = None;
    }
}

#[cfg(test)]
pub(crate) mod essais {
    use super::*;
    use crate::sig::essais::session;

    /// Séance d'une couche de deux points, avec un réglage et le chemin de son fichier.
    pub fn session_avec_reglages() -> SessionSig {
        let mut session = session(&[(4.84, 47.02), (4.85, 47.03)]);
        let chargee = session.couche.as_mut().unwrap();
        chargee.nom = "essai".to_owned();
        chargee.chemin_geojson = Some("/ailleurs/essai.geojson".into());
        chargee.style.etiquette1.suffixe = "cm".to_owned();
        chargee.visible = false;
        session
    }
}

#[cfg(test)]
mod tests {
    use super::essais::session_avec_reglages;
    use super::*;

    fn reprise(gardee: CoucheGardee) -> SessionSig {
        let mut session = SessionSig::default();
        session.reprendre_du_dossier(gardee);
        session
    }

    #[test]
    fn la_couche_revient_avec_ses_reglages_sans_le_chemin_de_son_fichier() {
        let avant = session_avec_reglages();
        let texte = avant.couche_a_garder().unwrap().ecrire().unwrap();
        assert!(!texte.contains("ailleurs"));
        let mut apres = reprise(CoucheGardee::lire(&texte).unwrap());
        assert!(apres.prendre_emprise_a_cadrer().is_some());
        let (avant, apres) = (avant.couche().unwrap(), apres.couche().unwrap());
        assert_eq!(apres.couche.objets.len(), 2);
        assert_eq!(apres.nom, "essai");
        assert_eq!(apres.style.etiquette1.suffixe, "cm");
        assert_eq!(apres.couche.colonnes, avant.couche.colonnes);
        assert!(!apres.visible && apres.modifiee && apres.donnees_a_sauver);
        assert!(apres.chemin_geojson.is_none());
    }
}
