// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Favoris : photos gardées d'une séance à l'autre, nommées d'après leur lieu (« Lieu-dit – Commune – D16 –
//! PR 27 +0185 »). Portage des fonctions de `favoris.js` de `web-measures` : ajout, renommage, réorganisation,
//! suppression, export et import d'un fichier JSON `[{ id, name, titre, cap, commune, voie }]` ; l'export de
//! web-measures s'importe tel quel.

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::sync::Arc;

use eframe::egui::Context;
use interface::tache::Tache;
use rfd::FileDialog;
use serde::Serialize;
use serde_json::Value;
use services::ClientWeb;
use services::lieu::{Lieu, decrire_lieu, texte_pr};
use services::panoramax::Photo;

use crate::enregistrer_sous::enregistrer_sous;
use crate::photo::PhotoOuverte;

/// Taille maximale du nom automatique et du titre choisi à la main.
const LIMITE_NOM: usize = 200;
/// Taille maximale des communes et des voies gardées à l'ajout.
const LIMITE_COMMUNE_VOIE: usize = 100;
/// Taille maximale d'un fichier importé (octets), plus de 10 000 favoris : au-delà, un autre fichier JSON a été choisi.
const TAILLE_MAX_FICHIER: u64 = 10 * 1024 * 1024;

/// Un favori : une photo, son nom automatique de lieu, un titre éventuel choisi à la main et le cap regardé à
/// l'ajout. Les noms de champs JSON sont ceux de web-measures, pour que les fichiers passent d'une application
/// à l'autre.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Favori {
    pub id: String,
    /// Nom automatique (« Lieu-dit – Commune – D16 – PR 27 +0185 ») ou de repli (« Photo du 19/12/2026 »).
    #[serde(rename = "name")]
    pub nom: String,
    /// Commune et voie, gardées à l'ajout pour la présentation de la liste.
    pub commune: String,
    pub voie: String,
    /// Titre choisi à la main ; sans lui, le nom automatique s'affiche.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub titre: Option<String>,
    /// Cap regardé à l'ajout (degrés, de 0 à 360, au dixième) ; `None` sans azimut dans la fiche de la photo.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cap: Option<f64>,
}

impl Favori {
    /// Le favori d'une photo : nom automatique d'après le lieu (repli sur la date de prise de vue), commune et
    /// voie gardées, cap regardé s'il existe.
    pub fn de_la_photo(
        id: String,
        lieu: Option<&Lieu>,
        date: Option<&str>,
        cap: Option<f64>,
    ) -> Self {
        Self {
            commune: lieu
                .and_then(|lieu| lieu.commune.clone())
                .unwrap_or_default(),
            voie: lieu
                .and_then(|lieu| lieu.voie.clone().or_else(|| lieu.rue.clone()))
                .unwrap_or_default(),
            nom: nom_de_lieu(lieu, date),
            id: id.to_lowercase(),
            titre: None,
            cap,
        }
    }

    /// Favori lu d'un JSON `[{ id, name, titre, cap }]`, champs limités et cap ramené à 0-360, comme l'import
    /// de favoris.js. `None` sans identifiant de photo.
    fn du_json(valeur: &Value) -> Option<Self> {
        let id = valeur.get("id")?.as_str()?;
        if !est_un_identifiant(id) {
            return None;
        }
        let nom = valeur
            .get("name")
            .and_then(Value::as_str)
            .filter(|nom| !nom.is_empty())
            .unwrap_or(id)
            .chars()
            .take(LIMITE_NOM)
            .collect();
        let champ = |cle: &str| -> String {
            valeur
                .get(cle)
                .and_then(Value::as_str)
                .unwrap_or("")
                .chars()
                .take(LIMITE_COMMUNE_VOIE)
                .collect()
        };
        let titre = valeur
            .get("titre")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|titre| !titre.is_empty())
            .map(|titre| titre.chars().take(LIMITE_NOM).collect::<String>());
        let cap = valeur
            .get("cap")
            .and_then(Value::as_f64)
            .filter(|cap| cap.is_finite())
            .map(|cap| cap.rem_euclid(360.0));
        Some(Self {
            id: id.to_lowercase(),
            nom,
            commune: champ("commune"),
            voie: champ("voie"),
            titre,
            cap,
        })
    }

    /// Vrai si ce favori porte sur la photo d'identifiant `id`, sans tenir compte de la casse.
    fn meme_photo(&self, id: &str) -> bool {
        self.id.eq_ignore_ascii_case(id)
    }
}

/// Un identifiant de photo : 36 caractères hexadécimaux et tirets, en 8-4-4-4-12.
pub fn est_un_identifiant(texte: &str) -> bool {
    let octets = texte.as_bytes();
    octets.len() == 36
        && octets.iter().enumerate().all(|(position, &octet)| {
            if matches!(position, 8 | 13 | 18 | 23) {
                octet == b'-'
            } else {
                octet.is_ascii_hexdigit()
            }
        })
}

/// La liste des favoris, dans l'ordre choisi par l'utilisateur.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Favoris {
    favoris: Vec<Favori>,
}

impl Favoris {
    /// Favoris lus d'une chaîne du stockage de l'application ; liste vide si elle est illisible.
    pub fn lire(texte: &str) -> Self {
        let favoris = serde_json::from_str::<Value>(texte)
            .ok()
            .and_then(|valeur| {
                valeur
                    .as_array()
                    .map(|elements| elements.iter().filter_map(Favori::du_json).collect())
            })
            .unwrap_or_default();
        Self { favoris }
    }

    /// JSON compact, pour le stockage de l'application.
    pub fn en_chaine(&self) -> String {
        serde_json::to_string(&self.favoris).unwrap_or_else(|_| "[]".to_owned())
    }

    /// JSON indenté, pour un fichier d'export.
    pub fn en_fichier(&self) -> String {
        serde_json::to_string_pretty(&self.favoris).unwrap_or_else(|_| "[]".to_owned())
    }

    pub fn liste(&self) -> &[Favori] {
        &self.favoris
    }

    pub fn nombre(&self) -> usize {
        self.favoris.len()
    }

    pub fn vide(&self) -> bool {
        self.favoris.is_empty()
    }

    /// Vrai si la photo d'identifiant `id` est déjà favorite.
    pub fn contient(&self, id: &str) -> bool {
        self.favoris.iter().any(|favori| favori.meme_photo(id))
    }

    /// Ajoute le favori en fin de liste ; il remplace celui de la même photo.
    pub fn ajouter(&mut self, favori: Favori) {
        self.favoris.retain(|f| !f.meme_photo(&favori.id));
        self.favoris.push(favori);
    }

    /// Retire le favori de la photo d'identifiant `id`.
    pub fn retirer(&mut self, id: &str) {
        self.favoris.retain(|favori| !favori.meme_photo(id));
    }

    /// Change le titre du favori de la photo d'identifiant `id` ; vide ou blanc : retour au nom automatique,
    /// comme `renameFavorite` de favoris.js. Le nom automatique n'est jamais modifié.
    pub fn renommer(&mut self, id: &str, titre: &str) {
        let titre = titre.trim();
        let titre = (!titre.is_empty()).then(|| titre.chars().take(LIMITE_NOM).collect::<String>());
        if let Some(favori) = self.favoris.iter_mut().find(|favori| favori.meme_photo(id)) {
            favori.titre = titre;
        }
    }

    /// Déplace le favori d'identifiant `id` à l'index d'insertion `index` (0 à n, compté dans la liste avant le
    /// retrait), comme `moveFavorite` de favoris.js : sans effet s'il ne change rien.
    pub fn deplacer(&mut self, id: &str, index: usize) {
        let Some(depart) = self.favoris.iter().position(|favori| favori.meme_photo(id)) else {
            return;
        };
        if index == depart || index == depart + 1 {
            return;
        }
        let favori = self.favoris.remove(depart);
        let arrivee = if index > depart { index - 1 } else { index }.min(self.favoris.len());
        self.favoris.insert(arrivee, favori);
    }

    /// Ajoute les favoris d'un fichier (JSON `[{ id, name, titre, cap }]`, export de Visura ou de web-measures) :
    /// identifiants de photo seuls, une fois chacun, jamais en double. Rend le nombre ajouté, ou l'erreur si le
    /// fichier est illisible.
    pub fn importer(&mut self, texte: &str) -> Result<usize, String> {
        let Ok(Value::Array(elements)) = serde_json::from_str::<Value>(texte) else {
            return Err("Fichier de favoris illisible.".to_owned());
        };
        Ok(self.completer(elements.iter().filter_map(Favori::du_json)))
    }

    /// Ajoute les favoris des photos qui n'en ont pas encore ; rend leur nombre.
    pub fn completer(&mut self, favoris: impl IntoIterator<Item = Favori>) -> usize {
        let mut connus: HashSet<String> = self
            .favoris
            .iter()
            .map(|favori| favori.id.clone())
            .collect();
        let avant = self.favoris.len();
        self.favoris.extend(
            favoris
                .into_iter()
                .filter(|favori| connus.insert(favori.id.clone())),
        );
        self.favoris.len() - avant
    }
}

/// Nom automatique d'un favori : « Lieu-dit – Commune – D16 – PR 27 +0185 » (l'ordre de l'ajout de favoris.js ;
/// une voie sans numéro de route prend son nom). Sans lieu : « Photo du 19/12/2026 », « Photo » sans date lisible.
pub fn nom_de_lieu(lieu: Option<&Lieu>, date: Option<&str>) -> String {
    let Some(lieu) = lieu else {
        return nom_de_repli(date);
    };
    let pr = lieu.pr.map(|(numero, distance)| texte_pr(numero, distance));
    let voie = lieu.voie.clone().or_else(|| lieu.rue.clone());
    let elements: Vec<String> = [lieu.lieudit.clone(), lieu.commune.clone(), voie, pr]
        .into_iter()
        .flatten()
        .filter(|element| !element.is_empty())
        .collect();
    if elements.is_empty() {
        nom_de_repli(date)
    } else {
        elements.join(" – ")
    }
}

/// Nom de repli d'un favori sans lieu.
fn nom_de_repli(date: Option<&str>) -> String {
    let Some(jour) = date.and_then(|date| date.get(..10)) else {
        return "Photo".to_owned();
    };
    let forme_ok = jour.bytes().enumerate().all(|(rang, octet)| match rang {
        4 | 7 => octet == b'-',
        _ => octet.is_ascii_digit(),
    });
    if forme_ok {
        format!("Photo du {}/{}/{}", &jour[8..10], &jour[5..7], &jour[0..4])
    } else {
        "Photo".to_owned()
    }
}

/// Cap regardé, en degrés normalisés (0 à 360) et arrondis au dixième, comme l'ajout de favoris.js.
pub fn cap_de_la_vision(cap_radians: f64) -> f64 {
    let degres = cap_radians.to_degrees().rem_euclid(360.0);
    (degres * 10.0).round() / 10.0
}

/// Ajout d'un favori en cours : la photo à ajouter et la recherche de son lieu, sur un fil de fond.
struct AjoutFavori {
    id: String,
    date: Option<String>,
    cap: Option<f64>,
    tache: Tache<Result<Lieu, String>>,
}

impl AjoutFavori {
    /// Lance la recherche du lieu de la photo, comme `Lieu.describe` à l'ajout de favoris.js. `cap_vision` :
    /// cap regardé (degrés, 0 à 360), gardé seulement si la fiche connaît l'azimut de la photo.
    fn lancer(
        contexte: &Context,
        client: Arc<ClientWeb>,
        photo: &Photo,
        cap_vision: Option<f64>,
    ) -> Self {
        let (id, date) = (photo.id.clone(), photo.date.clone());
        let cap = photo.cap.and(cap_vision);
        let (position, cap_de_mesure, sequence) = (
            photo.position,
            photo.cap_de_mesure(),
            photo.sequence.clone(),
        );
        let tache = Tache::lancer(contexte, move || {
            decrire_lieu(
                &client,
                position.lon,
                position.lat,
                cap_de_mesure,
                sequence.as_deref(),
            )
        });
        Self {
            id,
            date,
            cap,
            tache,
        }
    }

    /// Résultat de la recherche de lieu, une seule fois ; `None` tant qu'elle n'a pas fini.
    fn relever(&mut self) -> Option<Result<Lieu, String>> {
        self.tache.relever()
    }

    /// Vrai tant que la recherche n'a pas répondu.
    fn en_cours(&self) -> bool {
        self.tache.en_cours()
    }

    /// Le favori à ajouter, nommé d'après le lieu trouvé (`None` : repli sur la date de prise de vue).
    fn en_favori(self, lieu: Option<&Lieu>) -> Favori {
        Favori::de_la_photo(self.id, lieu, self.date.as_deref(), self.cap)
    }
}

/// Fin d'une opération de fichier sur les favoris : le nom du fichier écrit (export) ou son texte (import) ;
/// `Annule` si l'utilisateur a refermé la fenêtre sans choisir.
enum FichierFavoris {
    Exporte(String),
    Importe(String),
    Annule,
}

fn lire_le_fichier(chemin: &Path) -> Result<String, String> {
    let en_erreur = |erreur| format!("lecture impossible : {erreur}");
    if fs::metadata(chemin).map_err(en_erreur)?.len() > TAILLE_MAX_FICHIER {
        return Err("Fichier trop gros pour être un fichier de favoris.".to_owned());
    }
    fs::read_to_string(chemin).map_err(en_erreur)
}

/// Les favoris et ce qui est en cours sur eux.
#[derive(Default)]
pub struct SessionFavoris {
    pub liste: Favoris,
    /// Ajout en cours : la photo à ajouter et la recherche de son lieu.
    ajout: Option<AjoutFavori>,
    /// Export ou import en cours : la fenêtre de fichier, sur un fil de fond.
    fichier: Option<Tache<Result<FichierFavoris, String>>>,
}

impl SessionFavoris {
    pub fn lire(texte: &str) -> Self {
        Self {
            liste: Favoris::lire(texte),
            ..Self::default()
        }
    }

    /// Ajout en cours, export ou import en cours.
    pub fn etat(&self) -> (bool, bool) {
        (self.ajout.is_some(), self.fichier.is_some())
    }

    /// Lance l'ajout de la photo affichée : la recherche de son lieu part sur un fil de fond, le nom automatique
    /// (« hameau – commune – voie – PR ») en attendra le résultat. Sans effet si elle est déjà favorite ou si un ajout
    /// est déjà en cours.
    pub fn ajouter(&mut self, contexte: &Context, client: &Arc<ClientWeb>, photo: &PhotoOuverte) {
        if self.liste.contient(&photo.fiche.id) || self.ajout.is_some() || photo.en_chargement() {
            return;
        }
        // Cap regardé gardé seulement si la fiche connaît l'azimut de la photo, comme dans web-measures.
        let cap_vision = photo
            .fiche
            .cap
            .is_some()
            .then(|| cap_de_la_vision(photo.cap_regarde()));
        self.ajout = Some(AjoutFavori::lancer(
            contexte,
            Arc::clone(client),
            &photo.fiche,
            cap_vision,
        ));
    }

    /// Relève l'ajout en cours : le favori prend son nom automatique (repli sur la date de prise de vue si la
    /// recherche du lieu a échoué).
    pub fn relever_l_ajout(&mut self) {
        let Some(mut ajout) = self.ajout.take() else {
            return;
        };
        match ajout.relever() {
            Some(lieu) => self.liste.ajouter(ajout.en_favori(lieu.ok().as_ref())),
            None if ajout.en_cours() => self.ajout = Some(ajout),
            // Le fil a paniqué avant de répondre : plus rien à attendre.
            None => {}
        }
    }

    /// Ouvre la fenêtre « Enregistrer sous » et écrit les favoris en JSON, sur un fil de fond.
    pub fn exporter(&mut self, contexte: &Context, cadre: &eframe::Frame) {
        if self.fichier.is_some() {
            return;
        }
        let texte = self.liste.en_fichier();
        let dialogue = FileDialog::new()
            .set_title("Exporter les favoris")
            .set_file_name("favoris.json")
            .add_filter("Favoris JSON", &["json"])
            .set_parent(cadre);
        self.fichier = Some(Tache::lancer(contexte, move || {
            let ecrit = enregistrer_sous(dialogue, "json", || Ok(texte.into_bytes()))?;
            Ok(ecrit.map_or(FichierFavoris::Annule, |chemin| {
                FichierFavoris::Exporte(chemin.display().to_string())
            }))
        }));
    }

    /// Ouvre la fenêtre « Ouvrir » et lit un fichier de favoris (export de Visura ou de web-measures), sur un fil de
    /// fond.
    pub fn importer(&mut self, contexte: &Context, cadre: &eframe::Frame) {
        if self.fichier.is_some() {
            return;
        }
        let dialogue = FileDialog::new()
            .set_title("Importer des favoris")
            .add_filter("Favoris JSON", &["json"])
            .set_parent(cadre);
        self.fichier = Some(Tache::lancer(contexte, move || {
            let Some(chemin) = dialogue.pick_file() else {
                return Ok(FichierFavoris::Annule);
            };
            lire_le_fichier(&chemin).map(FichierFavoris::Importe)
        }));
    }

    /// Relève l'export ou l'import en cours : ajoute les favoris lus et rend le message à afficher.
    pub fn relever_le_fichier(&mut self) -> Option<String> {
        let mut tache = self.fichier.take()?;
        let Some(resultat) = tache.relever() else {
            // Si le fil a paniqué avant de répondre, plus rien à attendre.
            self.fichier = tache.en_cours().then_some(tache);
            return None;
        };
        Some(match resultat {
            Ok(FichierFavoris::Annule) => return None,
            Ok(FichierFavoris::Exporte(chemin)) => format!("Favoris enregistrés : {chemin}"),
            Ok(FichierFavoris::Importe(texte)) => match self.liste.importer(&texte) {
                Ok(0) => "Favoris importés : rien de nouveau.".to_owned(),
                Ok(1) => "1 favori importé.".to_owned(),
                Ok(nombre) => format!("{nombre} favoris importés."),
                Err(erreur) => erreur,
            },
            Err(erreur) => erreur,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn favori(id: &str, nom: &str) -> Favori {
        Favori {
            id: id.to_owned(),
            nom: nom.to_owned(),
            commune: String::new(),
            voie: String::new(),
            titre: None,
            cap: None,
        }
    }

    #[test]
    fn l_ajout_remplace_le_meme_identifiant_et_va_a_la_fin() {
        let mut favoris = Favoris::default();
        favoris.ajouter(favori("a", "A"));
        favoris.ajouter(favori("b", "B"));
        favoris.ajouter(favori("a", "A2"));
        let ids: Vec<&str> = favoris.liste().iter().map(|f| f.id.as_str()).collect();
        assert_eq!(ids, ["b", "a"]);
        assert_eq!(favoris.liste()[1].nom, "A2");
        assert!(favoris.contient("A"));
        assert!(!favoris.contient("c"));
    }

    #[test]
    fn le_retrait_et_le_renommage_ne_touchent_que_le_favori_vise() {
        let mut favoris = Favoris::default();
        favoris.ajouter(favori("a", "A"));
        favoris.ajouter(favori("b", "B"));
        favoris.renommer("A", "  Mon titre  ");
        assert_eq!(favoris.liste()[0].titre.as_deref(), Some("Mon titre"));
        assert_eq!(favoris.liste()[1].titre, None);
        // Titre vide : retour au nom automatique
        favoris.renommer("a", "   ");
        assert_eq!(favoris.liste()[0].titre, None);
        // Identifiant inconnu : sans effet
        favoris.renommer("x", "titre");
        assert_eq!(favoris.liste()[0].titre, None);
        favoris.retirer("b");
        assert_eq!(favoris.nombre(), 1);
        favoris.retirer("b");
        assert_eq!(favoris.nombre(), 1);
    }

    #[test]
    fn le_titre_est_limite_a_deux_cents_caracteres() {
        let mut favoris = Favoris::default();
        favoris.ajouter(favori("a", "A"));
        let long = "n".repeat(250);
        favoris.renommer("a", &long);
        assert_eq!(favoris.liste()[0].titre.as_deref().map(str::len), Some(200));
    }

    #[test]
    fn le_deplacement_suit_les_regles_d_insertion_de_web_measures() {
        let mut favoris = Favoris::default();
        for id in ["a", "b", "c", "d"] {
            favoris.ajouter(favori(id, id));
        }
        // De a (index 0) à l'index d'insertion 3 : passe après c
        favoris.deplacer("a", 3);
        assert_eq!(ids(&favoris), ["b", "c", "a", "d"]);
        // De d (index 3) à l'index 1 : remonte entre a et b
        favoris.deplacer("d", 1);
        assert_eq!(ids(&favoris), ["b", "d", "c", "a"]);
        // Juste avant ou après soi-même : rien ne change
        favoris.deplacer("d", 1);
        favoris.deplacer("d", 2);
        assert_eq!(ids(&favoris), ["b", "d", "c", "a"]);
        // Index au-delà de la liste : fin de liste
        favoris.deplacer("b", 99);
        assert_eq!(ids(&favoris), ["d", "c", "a", "b"]);
        // Identifiant inconnu : rien ne change
        favoris.deplacer("x", 0);
        assert_eq!(ids(&favoris), ["d", "c", "a", "b"]);
    }

    fn ids(favoris: &Favoris) -> Vec<&str> {
        favoris.liste().iter().map(|f| f.id.as_str()).collect()
    }

    #[test]
    fn la_lire_et_l_en_chaine_font_l_aller_retour() {
        let mut favoris = Favoris::default();
        favoris.ajouter(Favori {
            id: "333ff0ba-b1e5-4038-983f-5cff95b45f6b".to_owned(),
            nom: "Hameau – Pouilly-en-Auxois – D16 – PR 27 +0185".to_owned(),
            commune: "Pouilly-en-Auxois".to_owned(),
            voie: "D16".to_owned(),
            titre: Some("Pont de l'Ouche".to_owned()),
            cap: Some(123.4),
        });
        favoris.ajouter(favori(
            "0fbae307-19e2-492c-a6f0-194fe476b3fe",
            "Pouilly-en-Auxois – D16",
        ));
        let relus = Favoris::lire(&favoris.en_chaine());
        assert_eq!(relus, favoris);
        // Chaîne illisible : liste vide, jamais de panique
        assert!(Favoris::lire("pas du JSON").vide());
        assert!(Favoris::lire("{}").vide());
        // Un élément sans identifiant valide est écarté, les autres gardés
        let relus = Favoris::lire(
            r#"[{"id":"court","name":"x"},{"id":"333ff0ba-b1e5-4038-983f-5cff95b45f6b","name":"y"}]"#,
        );
        assert_eq!(ids(&relus), ["333ff0ba-b1e5-4038-983f-5cff95b45f6b"]);
    }

    #[test]
    fn l_import_lit_un_fichier_de_web_measures_et_deduplique() {
        let mut favoris = Favoris::default();
        favoris.ajouter(favori("333ff0ba-b1e5-4038-983f-5cff95b45f6b", "Déjà là"));
        let fichier = r#"[
         {"id":"333FF0BA-B1E5-4038-983F-5CFF95B45F6B","name":"déjà favorite"},
         {"id":"0fbae307-19e2-492c-a6f0-194fe476b3fe","name":"Pouilly – D16","commune":"Pouilly","voie":"D16","titre":"L'Ouche","cap":370},
         {"id":"0fbae307-19e2-492c-a6f0-194fe476b3fe","name":"doublon du fichier"},
         {"id":"8b2c8422","name":"identifiant invalide"},
         {"id":"e549b0f5-c0f6-4a0b-9839-0139ff84eb0f","name":"nom","titre":"   ","cap":"pas un nombre"}
        ]"#;
        assert_eq!(favoris.importer(fichier), Ok(2));
        assert_eq!(
            ids(&favoris),
            [
                "333ff0ba-b1e5-4038-983f-5cff95b45f6b",
                "0fbae307-19e2-492c-a6f0-194fe476b3fe",
                "e549b0f5-c0f6-4a0b-9839-0139ff84eb0f"
            ]
        );
        let importe = favoris
            .liste()
            .iter()
            .find(|f| f.id == "0fbae307-19e2-492c-a6f0-194fe476b3fe")
            .expect("l'identifiant valide est importé");
        assert_eq!(importe.nom, "Pouilly – D16");
        assert_eq!(importe.titre.as_deref(), Some("L'Ouche"));
        assert_eq!(importe.cap, Some(10.0));
        // Titre blanc : pas de titre ; cap illisible : pas de cap
        let dernier = favoris
            .liste()
            .iter()
            .find(|f| f.id == "e549b0f5-c0f6-4a0b-9839-0139ff84eb0f")
            .expect("le cinquième favori est importé");
        assert_eq!(dernier.titre, None);
        assert_eq!(dernier.cap, None);
        assert_eq!(dernier.commune, "");
        assert_eq!(favoris.importer("[{}]"), Ok(0));
        assert_eq!(
            favoris.importer("{oops"),
            Err("Fichier de favoris illisible.".to_owned())
        );
    }

    #[test]
    fn le_nom_de_lieu_suit_l_ordre_de_l_ajout_de_web_measures() {
        let lieu = Lieu {
            voie: Some("D16".to_owned()),
            pr: Some((27, 185.4)),
            rue: Some("Place du Marché".to_owned()),
            lieudit: Some("Hameau du Creux".to_owned()),
            commune: Some("Pouilly-en-Auxois".to_owned()),
            ..Lieu::default()
        };
        assert_eq!(
            nom_de_lieu(Some(&lieu), Some("2026-12-19T16:52:10+01:00")),
            "Hameau du Creux – Pouilly-en-Auxois – D16 – PR 27 +0185"
        );
        // Voie sans numéro de route : son nom
        let mut lieu = lieu.clone();
        lieu.voie = None;
        assert_eq!(
            nom_de_lieu(Some(&lieu), None),
            "Hameau du Creux – Pouilly-en-Auxois – Place du Marché – PR 27 +0185"
        );
        // Sans lieu : repli sur la date, sans elle « Photo »
        assert_eq!(
            nom_de_lieu(None, Some("2026-12-19T16:52:10+01:00")),
            "Photo du 19/12/2026"
        );
        assert_eq!(nom_de_lieu(None, Some("bientôt")), "Photo");
        assert_eq!(nom_de_lieu(None, None), "Photo");
        // Lieu sans aucun élément : repli aussi
        assert_eq!(nom_de_lieu(Some(&Lieu::default()), None), "Photo");
    }

    #[test]
    fn le_favori_d_une_photo_garde_lieu_commune_voie_et_cap() {
        let mut lieu = Lieu {
            voie: Some("D16".to_owned()),
            commune: Some("Pouilly-en-Auxois".to_owned()),
            ..Lieu::default()
        };
        lieu.rue = Some("12 Place du Marché".to_owned());
        let favori = Favori::de_la_photo(
            "333ff0ba-b1e5-4038-983f-5cff95b45f6b".to_owned(),
            Some(&lieu),
            Some("2026-12-19T16:52:10+01:00"),
            Some(359.97),
        );
        assert_eq!(favori.nom, "Pouilly-en-Auxois – D16");
        assert_eq!(favori.commune, "Pouilly-en-Auxois");
        assert_eq!(favori.voie, "D16");
        assert_eq!(favori.cap, Some(359.97));
        assert_eq!(favori.titre, None);
    }

    #[test]
    fn le_cap_de_la_vision_est_normalise_et_arrondi() {
        assert_eq!(cap_de_la_vision(0.0), 0.0);
        assert_eq!(cap_de_la_vision(std::f64::consts::FRAC_PI_2), 90.0);
        assert_eq!(cap_de_la_vision((-10.0f64).to_radians()), 350.0);
        assert_eq!(cap_de_la_vision((123.456_f64).to_radians()), 123.5);
    }

    #[test]
    fn une_photo_en_majuscules_ne_devient_pas_un_second_favori() {
        let id = "0A1B2C3D-0000-4000-8000-00000000ABCD";
        let mut favoris = Favoris::default();
        favoris.ajouter(Favori::de_la_photo(id.to_owned(), None, None, None));
        let importes = favoris.importer(&format!(r#"[{{"id":"{id}"}}]"#));
        assert_eq!(importes, Ok(0));
    }

    #[test]
    fn un_fichier_trop_gros_n_est_pas_lu() {
        let chemin =
            std::env::temp_dir().join(format!("visura-essai-favoris-{}.json", std::process::id()));
        fs::write(&chemin, "[]").unwrap();
        assert_eq!(lire_le_fichier(&chemin), Ok("[]".to_owned()));
        let fichier = fs::File::create(&chemin).unwrap();
        fichier.set_len(TAILLE_MAX_FICHIER + 1).unwrap();
        let erreur = lire_le_fichier(&chemin).unwrap_err();
        fs::remove_file(&chemin).unwrap();
        assert!(erreur.contains("trop gros"), "{erreur}");
    }

    #[test]
    fn les_identifiants_de_photo_sont_reconnus() {
        assert!(est_un_identifiant("333ff0ba-b1e5-4038-983f-5cff95b45f6b"));
        assert!(est_un_identifiant("00000000-0000-0000-0000-000000000000"));
        assert!(!est_un_identifiant("333ff0ba-b1e5-4038-983f-5cff95b45f6"));
        assert!(!est_un_identifiant("333ff0ba-b1e5-4038-983f-5cff95b45f6g"));
        assert!(!est_un_identifiant(""));
        assert!(!est_un_identifiant("8b2c8422"));
    }

    fn relever_jusqu_au_bout(session: &mut SessionFavoris) -> Option<String> {
        let limite = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while session.fichier.is_some() {
            if let Some(message) = session.relever_le_fichier() {
                return Some(message);
            }
            assert!(std::time::Instant::now() < limite, "réponse trop longue");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        None
    }

    #[test]
    fn la_fin_d_un_export_ou_d_un_import_est_annoncee_une_fois() {
        let mut source = Favoris::default();
        source.ajouter(favori("333ff0ba-b1e5-4038-983f-5cff95b45f6b", "Semur"));
        let texte = source.en_fichier();
        for (resultat, attendu) in [
            (Ok(FichierFavoris::Annule), None),
            (
                Ok(FichierFavoris::Exporte("f.json".to_owned())),
                Some("Favoris enregistrés : f.json"),
            ),
            (
                Ok(FichierFavoris::Importe(texte)),
                Some("1 favori importé."),
            ),
            (Err("disque plein".to_owned()), Some("disque plein")),
        ] {
            let mut session = SessionFavoris {
                fichier: Some(Tache::lancer(&Context::default(), move || resultat)),
                ..SessionFavoris::default()
            };
            assert_eq!(relever_jusqu_au_bout(&mut session).as_deref(), attendu);
            assert_eq!(session.etat(), (false, false));
        }
    }

    #[test]
    fn une_operation_de_fichier_qui_plante_est_oubliee() {
        let mut session = SessionFavoris {
            fichier: Some(Tache::lancer(&Context::default(), || panic!("essai"))),
            ..SessionFavoris::default()
        };
        assert_eq!(relever_jusqu_au_bout(&mut session), None);
        assert_eq!(session.etat(), (false, false));
    }
}
