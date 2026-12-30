// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Fichier d'un dossier de travail (JSON) : écriture et lecture. Une partie illisible n'empêche pas de reprendre les autres.

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use crate::favoris::{Favoris, est_un_identifiant};
use crate::filtres::formater_date_fr;
use crate::horloge::DateHeure;
use crate::mesures::seance::MesuresGardees;
use crate::sig::couche_de_dossier::CoucheGardee;
use crate::simulation::format::SimulationGardee;

const FORMAT: &str = "visura/dossier";
/// À augmenter quand un fichier écrit par cette version ne pourrait plus être lu par la précédente.
const VERSION: u32 = 1;

/// La photo ouverte et ce qu'il faut pour la rouvrir de la même façon.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Vue {
    /// UUID entier.
    pub photo: String,
    /// Cap regardé (degrés) ; `None` si la photo n'a pas d'azimut.
    pub cap: Option<f64>,
    /// Code INSEE du département choisi.
    pub departement: String,
    /// Site de l'instance Panoramax ; `None` pour toutes.
    pub instance: Option<String>,
}

/// Le fichier, chaque partie gardée en JSON.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Fichier {
    format: String,
    version: u32,
    date: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    vue: Option<Vue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    favoris: Option<Box<RawValue>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mesures: Option<Box<RawValue>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    couche: Option<Box<RawValue>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    simulation: Option<Box<RawValue>>,
}

/// Ce qui entre dans un dossier, figé au moment de l'enregistrer.
pub struct AEnregistrer {
    pub vue: Option<Vue>,
    pub favoris: Favoris,
    /// Texte des mesures, comme dans le fichier de la séance.
    pub mesures: Option<String>,
    pub couche: Option<CoucheGardee>,
    /// Texte de la simulation, comme dans le fichier de la séance.
    pub simulation: Option<String>,
}

impl AEnregistrer {
    /// Contenu du fichier, relu pour s'assurer qu'il pourra être repris.
    pub fn ecrire(self, date: DateHeure) -> Result<Vec<u8>, String> {
        let [annee, mois, jour, heure, minute, seconde] = date;
        let favoris = (!self.favoris.vide()).then(|| self.favoris.en_chaine());
        let couche = self.couche.map(CoucheGardee::ecrire).transpose()?;
        let fichier = Fichier {
            format: FORMAT.to_owned(),
            version: VERSION,
            date: format!("{annee:04}-{mois:02}-{jour:02}T{heure:02}:{minute:02}:{seconde:02}"),
            vue: self.vue,
            favoris: favoris.map(en_partie).transpose()?,
            mesures: self.mesures.map(en_partie).transpose()?,
            couche: couche.map(en_partie).transpose()?,
            simulation: self.simulation.map(en_partie).transpose()?,
        };
        let texte = serde_json::to_string(&fichier).map_err(|erreur| erreur.to_string())?;
        Dossier::lire(&texte)?.verifier()?;
        Ok(texte.into_bytes())
    }
}

fn en_partie(texte: String) -> Result<Box<RawValue>, String> {
    RawValue::from_string(texte).map_err(|erreur| erreur.to_string())
}

/// Partie d'un dossier : absente, lue, ou illisible avec la raison.
pub type Partie<T> = Option<Result<T, String>>;

/// Un dossier lu.
pub struct Dossier {
    /// Jour de l'enregistrement (JJ/MM/AAAA).
    pub jour: Option<String>,
    pub vue: Option<Vue>,
    pub favoris: Partie<Favoris>,
    pub mesures: Partie<MesuresGardees>,
    pub couche: Partie<CoucheGardee>,
    pub simulation: Partie<SimulationGardee>,
}

impl Dossier {
    pub fn lire(texte: &str) -> Result<Self, String> {
        const AUTRE_FICHIER: &str = "ce n'est pas un dossier de travail";
        let fichier: Fichier = serde_json::from_str(texte).map_err(|_| AUTRE_FICHIER.to_owned())?;
        if fichier.format != FORMAT {
            return Err(AUTRE_FICHIER.to_owned());
        }
        if fichier.version > VERSION {
            return Err("il vient d'une version plus récente".to_owned());
        }
        Ok(Self {
            jour: (!fichier.date.is_empty()).then(|| formater_date_fr(&fichier.date)),
            vue: fichier.vue.filter(|vue| est_un_identifiant(&vue.photo)),
            favoris: fichier
                .favoris
                .map(|favoris| lire_les_favoris(favoris.get()))
                .filter(|lus| !matches!(lus, Ok(favoris) if favoris.vide())),
            mesures: fichier
                .mesures
                .map(|mesures| MesuresGardees::lire(mesures.get())),
            couche: fichier
                .couche
                .map(|couche| CoucheGardee::lire(couche.get())),
            simulation: fichier
                .simulation
                .map(|simulation| SimulationGardee::lire(simulation.get()))
                .filter(|lue| !matches!(lue, Ok(gardee) if gardee.nombre_de_photos() == 0)),
        })
    }

    /// La première partie illisible, en erreur.
    fn verifier(self) -> Result<(), String> {
        self.favoris.transpose()?;
        self.mesures.transpose()?;
        self.couche.transpose()?;
        self.simulation.transpose()?;
        Ok(())
    }
}

fn lire_les_favoris(texte: &str) -> Result<Favoris, String> {
    let mut favoris = Favoris::default();
    favoris.importer(texte)?;
    Ok(favoris)
}

#[cfg(test)]
pub(crate) mod essais {
    use super::*;
    use crate::mesures::seance::essais::session_de_la_version_1;
    use crate::sig::couche_de_dossier::essais::session_avec_reglages;

    pub const PHOTO: &str = "507b4204-ff1f-411b-93ed-63c88df9e513";

    pub fn favoris(ids: &[&str]) -> Favoris {
        let elements: Vec<String> = ids.iter().map(|id| format!(r#"{{"id":"{id}"}}"#)).collect();
        Favoris::lire(&format!("[{}]", elements.join(",")))
    }

    pub fn vue() -> Vue {
        Vue {
            photo: PHOTO.to_owned(),
            cap: Some(12.5),
            departement: "39".to_owned(),
            instance: None,
        }
    }

    /// Dossier de trois mesures, d'une couche, d'un favori et d'une photo.
    pub fn dossier_complet() -> String {
        let contenu = AEnregistrer {
            vue: Some(vue()),
            favoris: favoris(&[PHOTO]),
            mesures: session_de_la_version_1().a_garder().unwrap(),
            couche: session_avec_reglages().couche_a_garder(),
            simulation: None,
        };
        String::from_utf8(contenu.ecrire([2026, 12, 24, 9, 5, 0]).unwrap()).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::essais::{PHOTO, dossier_complet, favoris, vue};
    use super::*;

    #[test]
    fn un_dossier_enregistre_se_relit_en_entier() {
        let dossier = Dossier::lire(&dossier_complet()).unwrap();
        assert_eq!(dossier.jour.as_deref(), Some("24/12/2026"));
        assert_eq!(dossier.vue, Some(vue()));
        assert_eq!(dossier.favoris.unwrap().unwrap().nombre(), 1);
        assert_eq!(dossier.mesures.unwrap().unwrap().nombre(), 3);
        assert_eq!(dossier.couche.unwrap().unwrap().nombre(), 2);
    }

    #[test]
    fn les_parties_vides_ne_sont_pas_ecrites() {
        let contenu = AEnregistrer {
            vue: Some(vue()),
            favoris: Favoris::default(),
            mesures: None,
            couche: None,
            simulation: None,
        };
        let texte = String::from_utf8(contenu.ecrire([2026, 1, 2, 3, 4, 5]).unwrap()).unwrap();
        assert_eq!(
            texte,
            format!(
                r#"{{"format":"visura/dossier","version":1,"date":"2026-01-02T03:04:05","vue":{{"photo":"{PHOTO}","cap":12.5,"departement":"39","instance":null}}}}"#
            )
        );
    }

    #[test]
    fn une_partie_illisible_laisse_les_autres() {
        let texte = dossier_complet().replace("visura/mesures", "autre");
        let dossier = Dossier::lire(&texte).unwrap();
        assert!(dossier.mesures.unwrap().is_err());
        assert!(dossier.couche.unwrap().is_ok());
    }

    #[test]
    fn une_simulation_illisible_laisse_les_autres_parties() {
        let simulation = crate::simulation::essais::scene_de(PHOTO)
            .0
            .a_garder()
            .unwrap();
        let ecrire = |simulation| {
            let contenu = AEnregistrer {
                vue: Some(vue()),
                favoris: favoris(&[PHOTO]),
                mesures: None,
                couche: None,
                simulation,
            };
            String::from_utf8(contenu.ecrire([2026, 1, 2, 3, 4, 5]).unwrap()).unwrap()
        };
        let texte = ecrire(simulation);
        let dossier = Dossier::lire(&texte).unwrap();
        assert_eq!(dossier.simulation.unwrap().unwrap().nombre_de_photos(), 1);
        let abime = Dossier::lire(&texte.replace("visura/simulation", "autre")).unwrap();
        assert!(abime.simulation.unwrap().is_err());
        assert_eq!(abime.favoris.unwrap().unwrap().nombre(), 1);
        assert_eq!(abime.vue, Some(vue()));
    }

    #[test]
    fn un_autre_fichier_ou_une_version_plus_recente_sont_refuses() {
        for texte in ["", "[]", r#"{"type":"FeatureCollection","features":[]}"#] {
            assert_eq!(
                Dossier::lire(texte).err().as_deref(),
                Some("ce n'est pas un dossier de travail")
            );
        }
        let futur = r#"{"format":"visura/dossier","version":2}"#;
        assert!(Dossier::lire(futur).err().unwrap().contains("plus récente"));
    }
}
