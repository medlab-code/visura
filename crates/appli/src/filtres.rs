// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Filtres des photos et choix de l'instance Panoramax, portés de `web-measures` (`py/core/filters.py`,
//! `src/app.js`, `src/carte.js`).

use std::sync::Arc;

use eframe::egui::Context;
use geo::departements::Departement;
use geo::geodesie::LonLat;
use interface::tache::Tache;
use serde::{Deserialize, Serialize};
use services::ClientWeb;
use services::mvt::EntiteMvt;
use services::panoramax::{
    ApiPanoramax, Instance, Photo, Projection, SITE_IGN, SequenceResolue, lister_instances,
};

/// Photos demandées au moins quand un filtre est actif.
const LIMITE_AVANT_TRI: usize = 500;

/// Producteur sélectionné par défaut : « Conseil départemental de la Côte-d'Or » (même UUID que
/// `DEFAULT_PRODUCER` de `web-measures`).
pub const ID_PRODUCTEUR_PAR_DEFAUT: &str = "8f943f10-a781-4e03-a18c-de035be6f6f8";
pub const NOM_PRODUCTEUR_PAR_DEFAUT: &str = "Conseil départemental de la Côte-d'Or";

/// Type de caméra filtré.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TypePhoto {
    #[serde(rename = "360")]
    Panoramique,
    #[serde(rename = "flat")]
    Classique,
}

impl TypePhoto {
    pub fn libelle(self) -> &'static str {
        match self {
            Self::Panoramique => "360°",
            Self::Classique => "Classiques",
        }
    }

    pub fn type_mvt(self) -> &'static str {
        match self {
            Self::Panoramique => "equirectangular",
            Self::Classique => "flat",
        }
    }
}

/// Producteur de photos Panoramax (`providers[].id` / `account_id`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Producteur {
    pub id: String,
    pub nom: String,
}

impl Producteur {
    pub fn par_defaut() -> Self {
        Self {
            id: ID_PRODUCTEUR_PAR_DEFAUT.to_owned(),
            nom: NOM_PRODUCTEUR_PAR_DEFAUT.to_owned(),
        }
    }
}

/// Critères appliqués aux fiches STAC et aux tuiles vectorielles du filaire.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FiltrePhotos {
    pub producteur: Option<Producteur>,
    pub precision_gps_max: Option<f64>,
    pub type_photo: Option<TypePhoto>,
    /// Date minimale au format ISO `"AAAA-MM-JJ"`.
    pub depuis: Option<String>,
    /// Identifiant (UUID entier) de la seule séquence affichée ; non persisté entre séances.
    pub sequence: Option<String>,
}

impl FiltrePhotos {
    pub fn par_defaut() -> Self {
        Self {
            producteur: Some(Producteur::par_defaut()),
            ..Self::default()
        }
    }

    pub fn est_actif(&self) -> bool {
        self.producteur.is_some()
            || self.precision_gps_max.is_some()
            || self.type_photo.is_some()
            || self.depuis.is_some()
            || self.sequence.is_some()
    }

    /// Photos à demander au serveur pour en garder `voulues` : le filtre ne trie qu'après la réponse.
    fn limite_de_recherche(&self, voulues: usize) -> usize {
        if self.est_actif() {
            voulues.max(LIMITE_AVANT_TRI)
        } else {
            voulues
        }
    }

    /// Photos à `rayon_m` mètres de `centre` qui satisfont le filtre, éventuellement d'une seule séquence.
    pub fn photos_autour(
        &self,
        api: &ApiPanoramax,
        client: &ClientWeb,
        centre: LonLat,
        rayon_m: f64,
        sequence: Option<&str>,
        voulues: usize,
    ) -> Result<Vec<Photo>, String> {
        let limite = self.limite_de_recherche(voulues);
        let mut photos = api.photos_autour(client, centre, rayon_m, sequence, limite)?;
        photos.retain(|photo| self.accepte_photo(photo));
        Ok(photos)
    }

    /// Vrai si la fiche STAC d'une photo satisfait tous les critères actifs.
    pub fn accepte_photo(&self, photo: &Photo) -> bool {
        if let Some(depuis) = &self.depuis {
            let ok = photo
                .date
                .as_deref()
                .and_then(|d| d.get(..10))
                .is_some_and(|d| d >= depuis.as_str());
            if !ok {
                return false;
            }
        }
        if let Some(type_photo) = self.type_photo {
            let ok = match type_photo {
                TypePhoto::Panoramique => matches!(photo.projection, Projection::Equirectangulaire),
                TypePhoto::Classique => matches!(photo.projection, Projection::Plane { .. }),
            };
            if !ok {
                return false;
            }
        }
        if let Some(max_gps) = self.precision_gps_max
            && !photo
                .precision_horizontale
                .is_some_and(|precision| precision <= max_gps)
        {
            return false;
        }
        if let Some(producteur) = &self.producteur {
            let ok = photo.fournisseurs.iter().any(|id| id == &producteur.id)
                || photo.compte.as_deref() == Some(producteur.id.as_str());
            if !ok {
                return false;
            }
        }
        if let Some(sequence) = &self.sequence
            && photo.sequence.as_deref() != Some(sequence.as_str())
        {
            return false;
        }
        true
    }

    /// Vrai si une entité de tuile vectorielle (`sequences` ou `pictures`) satisfait tous les critères actifs.
    pub fn accepte_entite_mvt(&self, couche: &str, entite: &EntiteMvt) -> bool {
        let attribut = |cle: &str| entite.attributs.get(cle).map(String::as_str);

        if let Some(depuis) = &self.depuis {
            let champ = match couche {
                "sequences" => "date",
                "pictures" => "ts",
                _ => return false,
            };
            let ok = attribut(champ)
                .and_then(|v| v.get(..10))
                .is_some_and(|d| d >= depuis.as_str());
            if !ok {
                return false;
            }
        }
        if let Some(type_photo) = self.type_photo
            && attribut("type") != Some(type_photo.type_mvt())
        {
            return false;
        }
        if let Some(max_gps) = self.precision_gps_max {
            let ok = attribut("gps_accuracy")
                .and_then(|v| v.parse::<f64>().ok())
                .is_some_and(|precision| precision <= max_gps);
            if !ok {
                return false;
            }
        }
        if let Some(producteur) = &self.producteur
            && attribut("account_id") != Some(producteur.id.as_str())
        {
            return false;
        }
        if let Some(sequence) = &self.sequence {
            let ok = match couche {
                "sequences" => attribut("id") == Some(sequence.as_str()),
                "pictures" => {
                    attribut("first_sequence") == Some(sequence.as_str())
                        || attribut("sequences").is_some_and(|liste| liste.contains(sequence))
                }
                _ => false,
            };
            if !ok {
                return false;
            }
        }
        true
    }

    /// Résumé lisible du filtre actif, ou `"aucun"` s'il n'y en a pas.
    pub fn resume(&self) -> String {
        let mut parties = Vec::new();
        if let Some(depuis) = &self.depuis {
            parties.push(format!("depuis le {}", formater_date_fr(depuis)));
        }
        if let Some(type_photo) = self.type_photo {
            parties.push(type_photo.libelle().to_lowercase());
        }
        if let Some(max_gps) = self.precision_gps_max {
            let texte = format!("{max_gps:.6}")
                .trim_end_matches('0')
                .trim_end_matches('.')
                .replace('.', ",");
            parties.push(format!("GPS ≤ {texte} m"));
        }
        if let Some(producteur) = &self.producteur {
            parties.push(format!("producteur « {} »", producteur.nom));
        }
        if let Some(sequence) = &self.sequence {
            parties.push(format!("séquence {sequence}"));
        }
        if parties.is_empty() {
            "aucun".to_owned()
        } else {
            parties.join(", ")
        }
    }
}

/// Formate une date ISO `"AAAA-MM-JJ"` (ou débutant ainsi) en `"JJ/MM/AAAA"`. Si la forme ne correspond pas,
/// renvoie la chaîne telle quelle.
pub fn formater_date_fr(iso: &str) -> String {
    let Some(jour) = iso.get(..10) else {
        return iso.to_owned();
    };
    let forme_ok = jour.bytes().enumerate().all(|(rang, octet)| match rang {
        4 | 7 => octet == b'-',
        _ => octet.is_ascii_digit(),
    });
    if forme_ok {
        format!("{}/{}/{}", &jour[8..10], &jour[5..7], &jour[0..4])
    } else {
        iso.to_owned()
    }
}

/// Valide une date saisie au format `AAAA-MM-JJ` ou `JJ/MM/AAAA` et la normalise en `AAAA-MM-JJ`.
pub fn valider_date(saisie: &str) -> Option<String> {
    let propre = saisie.trim();
    let (annee, mois, jour) = if let Some((a, reste)) = propre.split_once('-') {
        let (m, j) = reste.split_once('-')?;
        if a.len() != 4 || m.len() != 2 || j.len() != 2 {
            return None;
        }
        (
            a.parse::<u32>().ok()?,
            m.parse::<u32>().ok()?,
            j.parse::<u32>().ok()?,
        )
    } else if let Some((j, reste)) = propre.split_once('/') {
        let (m, a) = reste.split_once('/')?;
        if j.len() != 2 || m.len() != 2 || a.len() != 4 {
            return None;
        }
        (
            a.parse::<u32>().ok()?,
            m.parse::<u32>().ok()?,
            j.parse::<u32>().ok()?,
        )
    } else {
        return None;
    };
    if !(1900..=2100).contains(&annee) || !(1..=12).contains(&mois) {
        return None;
    }
    let jours_du_mois = match mois {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            let bissextile = (annee % 4 == 0 && annee % 100 != 0) || annee % 400 == 0;
            if bissextile { 29 } else { 28 }
        }
        _ => return None,
    };
    if !(1..=jours_du_mois).contains(&jour) {
        return None;
    }
    Some(format!("{annee:04}-{mois:02}-{jour:02}"))
}

#[derive(Serialize, Deserialize)]
struct FiltresEnregistres {
    instance: Option<String>,
    producteur: Option<Producteur>,
    precision_gps_max: Option<f64>,
    type_photo: Option<TypePhoto>,
    depuis: Option<String>,
    /// Code INSEE.
    #[serde(default)]
    departement: Option<String>,
    #[serde(default)]
    masquer_metropoles: Option<bool>,
    #[serde(default)]
    producteur_suspendu: bool,
}

/// État complet des filtres dans l'application : instance, critères, listes connues et tâches de fond.
pub struct Filtres {
    /// Site de l'instance Panoramax (`None` = méta-catalogue).
    pub instance: Option<String>,
    pub criteres: FiltrePhotos,
    /// Département auquel se limitent les données géographiques et les photos.
    pub departement: &'static Departement,
    pub masquer_metropoles: bool,
    /// Le producteur par défaut a été mis de côté en quittant la Côte-d'Or : il sera rétabli au retour.
    producteur_suspendu: bool,
    pub producteurs_connus: Vec<Producteur>,
    pub instances_connues: Vec<Instance>,
    chargement_instances: Option<Tache<Result<Vec<Instance>, String>>>,
    resolution_sequence: Option<Tache<Result<SequenceResolue, String>>>,
    /// Dernier message de la résolution de séquence : `(texte, est_une_erreur)`.
    pub message_sequence: Option<(String, bool)>,
}

impl Default for Filtres {
    fn default() -> Self {
        Self::par_defaut()
    }
}

impl Filtres {
    pub fn par_defaut() -> Self {
        Self {
            instance: Some(SITE_IGN.to_owned()),
            criteres: FiltrePhotos::par_defaut(),
            departement: Departement::cote_dor(),
            masquer_metropoles: true,
            producteur_suspendu: false,
            producteurs_connus: vec![Producteur::par_defaut()],
            instances_connues: Vec::new(),
            chargement_instances: None,
            resolution_sequence: None,
            message_sequence: None,
        }
    }

    pub fn lire(texte: &str) -> Self {
        let Ok(lu) = serde_json::from_str::<FiltresEnregistres>(texte) else {
            return Self::par_defaut();
        };
        let mut etat = Self {
            instance: lu.instance.filter(|s| !s.trim().is_empty()),
            criteres: FiltrePhotos {
                producteur: lu.producteur,
                precision_gps_max: lu.precision_gps_max.filter(|&max| max > 0.0),
                type_photo: lu.type_photo,
                depuis: lu.depuis.and_then(|d| valider_date(&d)),
                sequence: None,
            },
            departement: lu
                .departement
                .and_then(|code| Departement::trouver(&code))
                .unwrap_or_else(Departement::cote_dor),
            masquer_metropoles: lu.masquer_metropoles.unwrap_or(true),
            producteur_suspendu: lu.producteur_suspendu,
            producteurs_connus: vec![Producteur::par_defaut()],
            instances_connues: Vec::new(),
            chargement_instances: None,
            resolution_sequence: None,
            message_sequence: None,
        };
        if let Some(producteur) = &etat.criteres.producteur {
            etat.ajouter_producteur(producteur.clone());
        }
        etat
    }

    pub fn en_chaine(&self) -> String {
        let enregistre = FiltresEnregistres {
            instance: self.instance.clone(),
            producteur: self.criteres.producteur.clone(),
            precision_gps_max: self.criteres.precision_gps_max,
            type_photo: self.criteres.type_photo,
            depuis: self.criteres.depuis.clone(),
            departement: Some(self.departement.code.to_owned()),
            masquer_metropoles: Some(self.masquer_metropoles),
            producteur_suspendu: self.producteur_suspendu,
        };
        serde_json::to_string(&enregistre).unwrap_or_default()
    }

    pub fn est_par_defaut(&self) -> bool {
        self.instance.as_deref() == Some(SITE_IGN)
            && self.criteres == FiltrePhotos::par_defaut()
            && self.departement == Departement::cote_dor()
            && self.masquer_metropoles
    }

    /// Le producteur par défaut ne photographie que la Côte-d'Or : il est mis de côté hors d'elle, et rétabli au retour
    /// si l'utilisateur n'en a pas choisi un autre. Une séquence de l'ancien département viderait la carte : elle est
    /// retirée, comme sa recherche en cours.
    pub fn choisir_departement(&mut self, departement: &'static Departement) {
        if departement != self.departement {
            self.retirer_sequence();
        }
        let cote_dor = Departement::cote_dor();
        if self.departement == cote_dor
            && departement != cote_dor
            && self.est_le_producteur_par_defaut()
        {
            self.criteres.producteur = None;
            self.producteur_suspendu = true;
        } else if departement == cote_dor {
            if self.producteur_suspendu && self.criteres.producteur.is_none() {
                self.criteres.producteur = Some(Producteur::par_defaut());
            }
            self.producteur_suspendu = false;
        }
        self.departement = departement;
    }

    /// Vrai si les photos sont réduites à celles du conseil départemental.
    pub fn est_le_producteur_par_defaut(&self) -> bool {
        self.criteres.producteur == FiltrePhotos::par_defaut().producteur
    }

    pub fn reinitialiser(&mut self) {
        self.instance = Some(SITE_IGN.to_owned());
        self.criteres = FiltrePhotos::par_defaut();
        self.departement = Departement::cote_dor();
        self.masquer_metropoles = true;
        self.producteur_suspendu = false;
        self.message_sequence = None;
        self.resolution_sequence = None;
    }

    pub fn api(&self) -> ApiPanoramax {
        ApiPanoramax::depuis_site(self.instance.as_deref())
    }

    pub fn lancer_chargement_instances(&mut self, contexte: &Context, client: &Arc<ClientWeb>) {
        let client = Arc::clone(client);
        self.chargement_instances =
            Some(Tache::lancer(contexte, move || lister_instances(&client)));
    }

    pub fn lancer_resolution_sequence(
        &mut self,
        contexte: &Context,
        client: &Arc<ClientWeb>,
        id: String,
    ) {
        let api = self.api();
        let client = Arc::clone(client);
        self.message_sequence = Some(("Recherche de la séquence…".to_owned(), false));
        self.resolution_sequence = Some(Tache::lancer(contexte, move || {
            api.resoudre_sequence(&client, &id)
        }));
    }

    pub fn resolution_en_cours(&self) -> bool {
        self.resolution_sequence.is_some()
    }

    /// Relève les tâches de fond ; renvoie `Some(SequenceResolue)` lorsqu'une séquence vient d'être résolue.
    pub fn avancer(&mut self) -> Option<SequenceResolue> {
        if let Some(tache) = &mut self.chargement_instances
            && let Some(resultat) = tache.relever_l_issue()
        {
            self.chargement_instances = None;
            if let Ok(instances) = resultat {
                self.instances_connues = instances;
            }
        }
        if let Some(tache) = &mut self.resolution_sequence
            && let Some(resultat) = tache.relever_l_issue()
        {
            self.resolution_sequence = None;
            match resultat {
                Ok(sequence) => {
                    self.criteres.sequence = Some(sequence.id.clone());
                    let msg = if sequence.emprise.is_some() {
                        format!("Séquence {} seule affichée.", sequence.id)
                    } else {
                        format!(
                            "Séquence {} seule affichée (emprise inconnue : carte non cadrée).",
                            sequence.id
                        )
                    };
                    self.message_sequence = Some((msg, false));
                    return Some(sequence);
                }
                Err(erreur) => {
                    self.message_sequence = Some((erreur, true));
                }
            }
        }
        None
    }

    pub fn retirer_sequence(&mut self) {
        self.criteres.sequence = None;
        self.message_sequence = None;
        self.resolution_sequence = None;
    }

    /// Ajoute le producteur d'une photo ouverte à la liste déroulante s'il n'y figure pas encore.
    pub fn noter_producteur_photo(&mut self, fiche: &Photo) {
        let Some(id) = fiche.compte.as_deref() else {
            return;
        };
        let nom = fiche
            .producteur
            .as_deref()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or(id);
        self.ajouter_producteur(Producteur {
            id: id.to_owned(),
            nom: nom.to_owned(),
        });
    }

    fn ajouter_producteur(&mut self, producteur: Producteur) {
        if !self
            .producteurs_connus
            .iter()
            .any(|p| p.id == producteur.id)
        {
            self.producteurs_connus.push(producteur);
        }
    }

    /// Instance d'un dossier de travail, telle qu'elle sera choisie : une adresse inconnue venue d'un fichier n'est jamais
    /// interrogée, toutes les instances la remplacent. Une barre oblique finale ne fait pas une autre instance.
    pub fn instance_sure(&self, site: Option<&str>) -> Option<String> {
        let site = site?.trim_end_matches('/');
        let connue = self.instance_connue(site).map(|connue| &connue.url);
        [self.instance.as_ref(), connue]
            .into_iter()
            .flatten()
            .find(|url| url.trim_end_matches('/') == site)
            .cloned()
            .or_else(|| (site == SITE_IGN).then(|| SITE_IGN.to_owned()))
    }

    /// Libellé lisible de l'instance sélectionnée.
    pub fn nom_instance_courante(&self) -> String {
        let Some(url) = &self.instance else {
            return "Toutes les instances (méta-catalogue)".to_owned();
        };
        if let Some(connue) = self.instance_connue(url) {
            return connue.nom.clone();
        }
        if url.trim_end_matches('/') == SITE_IGN {
            return "IGN (panoramax.ign.fr)".to_owned();
        }
        url.clone()
    }

    fn instance_connue(&self, site: &str) -> Option<&Instance> {
        let site = site.trim_end_matches('/');
        self.instances_connues
            .iter()
            .find(|instance| instance.url.trim_end_matches('/') == site)
    }

    /// Nom court de l'instance qui publie une photo, d'après son site ; l'adresse du site si l'instance est inconnue.
    pub fn nom_du_site(&self, site: &str) -> String {
        match self.instance_connue(site) {
            Some(connue) => connue.nom.clone(),
            None if site == SITE_IGN => "IGN".to_owned(),
            None => site.trim_start_matches("https://").to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use geo::geodesie::LonLat;
    use services::mvt::GeometrieMvt;

    use super::*;
    use crate::photo::essais::fiche_a_360;

    #[test]
    fn le_nom_du_site_est_celui_de_l_instance_connue() {
        let mut filtres = Filtres::default();
        assert_eq!(filtres.nom_du_site(SITE_IGN), "IGN", "liste pas encore lue");
        let osm = "https://panoramax.openstreetmap.fr";
        assert_eq!(filtres.nom_du_site(osm), "panoramax.openstreetmap.fr");
        filtres.instances_connues = vec![Instance {
            nom: "OSM-FR".to_owned(),
            url: format!("{osm}/"),
        }];
        assert_eq!(filtres.nom_du_site(osm), "OSM-FR");
    }

    #[test]
    fn une_barre_finale_ne_change_pas_l_instance_d_un_dossier() {
        let mut filtres = Filtres::par_defaut();
        filtres.instance = Some("https://a.fr".to_owned());
        filtres.instances_connues = vec![Instance {
            nom: "B".to_owned(),
            url: "https://b.fr/".to_owned(),
        }];
        let sure = |site: &str| filtres.instance_sure(Some(site));
        assert_eq!(sure("https://a.fr/").as_deref(), Some("https://a.fr"));
        assert_eq!(sure("https://b.fr").as_deref(), Some("https://b.fr/"));
        assert_eq!(sure(&format!("{SITE_IGN}/")).as_deref(), Some(SITE_IGN));
        assert_eq!(sure("https://inconnue.fr"), None);
        assert_eq!(filtres.instance_sure(None), None);
    }

    #[test]
    fn une_precision_gps_nulle_ou_negative_n_est_pas_reprise() {
        let lue = |max| {
            Filtres::lire(&format!(r#"{{"precision_gps_max":{max}}}"#))
                .criteres
                .precision_gps_max
        };
        assert_eq!(lue("2.0"), Some(2.0));
        assert_eq!(lue("0.0"), None);
        assert_eq!(lue("-1.0"), None);
    }

    fn entite(couche: &str, attributs: &[(&str, &str)]) -> (&'static str, EntiteMvt) {
        let _ = couche;
        let map: HashMap<String, String> = attributs
            .iter()
            .map(|&(k, v)| (k.to_owned(), v.to_owned()))
            .collect();
        (
            "ok",
            EntiteMvt {
                geometrie: GeometrieMvt::Points(vec![LonLat {
                    lon: 5.0,
                    lat: 47.0,
                }]),
                attributs: map,
            },
        )
    }

    #[test]
    fn filtre_fiche_photo_tous_criteres() {
        let mut fiche = fiche_a_360(None);
        fiche.date = Some("2025-06-15T10:00:00+02:00".to_owned());
        fiche.precision_horizontale = Some(1.5);
        fiche.compte = Some("prod-1".to_owned());
        fiche.fournisseurs = vec!["prod-1".to_owned()];
        fiche.sequence = Some("seq-1".to_owned());

        let filtre = FiltrePhotos {
            producteur: Some(Producteur {
                id: "prod-1".to_owned(),
                nom: "Prod 1".to_owned(),
            }),
            precision_gps_max: Some(2.0),
            type_photo: Some(TypePhoto::Panoramique),
            depuis: Some("2025-06-01".to_owned()),
            sequence: Some("seq-1".to_owned()),
        };
        assert!(filtre.accepte_photo(&fiche));

        let mut mauvaise_date = fiche.clone();
        mauvaise_date.date = Some("2025-05-31T23:59:59Z".to_owned());
        assert!(!filtre.accepte_photo(&mauvaise_date));

        let mut mauvais_gps = fiche.clone();
        mauvais_gps.precision_horizontale = Some(2.5);
        assert!(!filtre.accepte_photo(&mauvais_gps));
        mauvais_gps.precision_horizontale = None;
        assert!(!filtre.accepte_photo(&mauvais_gps));

        let mut classique = fiche.clone();
        classique.projection = Projection::Plane {
            champ_horizontal: Some(70.0),
        };
        assert!(!filtre.accepte_photo(&classique));

        let mut autre_seq = fiche.clone();
        autre_seq.sequence = Some("seq-2".to_owned());
        assert!(!filtre.accepte_photo(&autre_seq));
    }

    #[test]
    fn filtre_entite_mvt_sequences_et_photos() {
        let filtre = FiltrePhotos {
            producteur: Some(Producteur {
                id: "acc-1".to_owned(),
                nom: "IGN".to_owned(),
            }),
            precision_gps_max: Some(2.0),
            type_photo: Some(TypePhoto::Panoramique),
            depuis: Some("2025-01-01".to_owned()),
            sequence: Some("seq-abc".to_owned()),
        };

        let (_, seq_ok) = entite(
            "sequences",
            &[
                ("account_id", "acc-1"),
                ("gps_accuracy", "1.2"),
                ("type", "equirectangular"),
                ("date", "2025-03-10"),
                ("id", "seq-abc"),
            ],
        );
        assert!(filtre.accepte_entite_mvt("sequences", &seq_ok));

        let (_, pic_ok) = entite(
            "pictures",
            &[
                ("account_id", "acc-1"),
                ("gps_accuracy", "2.0"),
                ("type", "equirectangular"),
                ("ts", "2025-03-10T12:00:00Z"),
                ("sequences", "[\"seq-autre\",\"seq-abc\"]"),
            ],
        );
        assert!(filtre.accepte_entite_mvt("pictures", &pic_ok));

        let (_, pic_trop_imprecis) = entite(
            "pictures",
            &[
                ("account_id", "acc-1"),
                ("gps_accuracy", "2.5"),
                ("type", "equirectangular"),
                ("ts", "2025-03-10T12:00:00Z"),
                ("first_sequence", "seq-abc"),
            ],
        );
        assert!(!filtre.accepte_entite_mvt("pictures", &pic_trop_imprecis));
    }

    #[test]
    fn validation_des_dates() {
        assert_eq!(valider_date("2025-06-15").as_deref(), Some("2025-06-15"));
        assert_eq!(valider_date(" 15/06/2025 ").as_deref(), Some("2025-06-15"));
        assert_eq!(valider_date("2024-02-29").as_deref(), Some("2024-02-29"));
        assert_eq!(valider_date("2025-02-29"), None);
        assert_eq!(valider_date("2025-13-01"), None);
        assert_eq!(valider_date("pas-une-date"), None);
        assert_eq!(formater_date_fr("2025-06-15"), "15/06/2025");
        assert_eq!(formater_date_fr("2025-06-15T10:00:00Z"), "15/06/2025");
        assert_eq!(formater_date_fr("hier"), "hier");
    }

    #[test]
    fn resume_des_filtres() {
        assert_eq!(FiltrePhotos::default().resume(), "aucun");
        let filtre = FiltrePhotos {
            producteur: Some(Producteur {
                id: "id".to_owned(),
                nom: "CD21".to_owned(),
            }),
            precision_gps_max: Some(2.0),
            type_photo: Some(TypePhoto::Panoramique),
            depuis: Some("2025-06-15".to_owned()),
            sequence: None,
        };
        assert_eq!(
            filtre.resume(),
            "depuis le 15/06/2025, 360°, GPS ≤ 2 m, producteur « CD21 »"
        );
    }

    #[test]
    fn persistance_aller_retour_sans_la_sequence() {
        let mut filtres = Filtres::par_defaut();
        filtres.instance = None;
        filtres.criteres.precision_gps_max = Some(2.0);
        filtres.criteres.type_photo = Some(TypePhoto::Classique);
        filtres.criteres.depuis = Some("2025-01-10".to_owned());
        filtres.criteres.sequence = Some("seq-temporaire".to_owned());

        let relu = Filtres::lire(&filtres.en_chaine());
        assert_eq!(relu.instance, None);
        assert_eq!(relu.criteres.precision_gps_max, Some(2.0));
        assert_eq!(relu.criteres.type_photo, Some(TypePhoto::Classique));
        assert_eq!(relu.criteres.depuis.as_deref(), Some("2025-01-10"));
        assert_eq!(relu.criteres.sequence, None);

        // JSON cassé -> repli sur les valeurs par défaut.
        assert!(Filtres::lire("{invalide").est_par_defaut());
    }

    fn jura() -> &'static Departement {
        Departement::trouver("39").expect("Jura")
    }

    #[test]
    fn quitter_la_cote_d_or_met_de_cote_le_producteur_par_defaut_puis_le_retablit() {
        let mut filtres = Filtres::par_defaut();
        filtres.choisir_departement(jura());
        assert_eq!(filtres.criteres.producteur, None);
        assert!(filtres.producteur_suspendu);
        filtres.choisir_departement(Departement::cote_dor());
        assert_eq!(filtres.criteres.producteur, Some(Producteur::par_defaut()));
        assert!(!filtres.producteur_suspendu);
        assert!(filtres.est_par_defaut());
    }

    #[test]
    fn un_producteur_choisi_par_l_utilisateur_n_est_pas_modifie() {
        let autre = Some(Producteur {
            id: "autre".to_owned(),
            nom: "Autre".to_owned(),
        });
        for choisi in [None, autre.clone()] {
            let mut filtres = Filtres::par_defaut();
            filtres.criteres.producteur = choisi.clone();
            filtres.choisir_departement(jura());
            assert_eq!(filtres.criteres.producteur, choisi);
            assert!(!filtres.producteur_suspendu);
            filtres.choisir_departement(Departement::cote_dor());
            assert_eq!(filtres.criteres.producteur, choisi);
        }
        // Choisi hors de la Côte-d'Or, après la mise de côté.
        let mut filtres = Filtres::par_defaut();
        filtres.choisir_departement(jura());
        filtres.criteres.producteur = autre.clone();
        filtres.choisir_departement(Departement::cote_dor());
        assert_eq!(filtres.criteres.producteur, autre);
        assert!(!filtres.producteur_suspendu);
    }

    #[test]
    fn passer_entre_deux_autres_departements_ne_change_pas_le_producteur() {
        let mut filtres = Filtres::par_defaut();
        filtres.choisir_departement(jura());
        filtres.choisir_departement(Departement::trouver("71").expect("Saône-et-Loire"));
        assert_eq!(filtres.criteres.producteur, None);
        assert!(filtres.producteur_suspendu);
    }

    #[test]
    fn changer_de_departement_retire_la_sequence() {
        let mut filtres = Filtres::par_defaut();
        filtres.criteres.sequence = Some("sequence".to_owned());
        filtres.choisir_departement(Departement::cote_dor());
        assert!(filtres.criteres.sequence.is_some(), "même département");
        filtres.choisir_departement(jura());
        assert_eq!(filtres.criteres.sequence, None);
    }

    #[test]
    fn le_territoire_est_enregistre() {
        let mut filtres = Filtres::par_defaut();
        filtres.choisir_departement(jura());
        filtres.masquer_metropoles = false;
        assert!(!filtres.est_par_defaut());
        let mut relu = Filtres::lire(&filtres.en_chaine());
        assert_eq!(relu.departement, jura());
        assert!(!relu.masquer_metropoles);
        relu.choisir_departement(Departement::cote_dor());
        assert_eq!(relu.criteres.producteur, Some(Producteur::par_defaut()));
        relu.reinitialiser();
        assert!(relu.est_par_defaut());
    }

    #[test]
    fn un_ancien_enregistrement_ou_un_code_inconnu_donne_la_cote_d_or() {
        for texte in [r#"{"instance":null}"#, r#"{"departement":"2A"}"#] {
            let filtres = Filtres::lire(texte);
            assert_eq!(filtres.departement, Departement::cote_dor(), "{texte}");
            assert!(filtres.masquer_metropoles);
        }
    }
}
