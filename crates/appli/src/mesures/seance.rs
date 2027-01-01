// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Mesures gardées d'une séance à l'autre, dans un fichier JSON du dossier de Visura.
//!
//! Le fichier contient ce que l'utilisateur a pointé et tout ce qui a servi au calcul (calage des photos, positions
//! vérifiées, sol lu) : les hauteurs se recalculent à l'identique, sans réseau. Une photo y est désignée par son UUID
//! entier, sans aucune adresse : celle de son image est redemandée à Panoramax s'il reste une lecture à faire.
//!
//! Un fichier qu'on ne sait pas lire (abîmé, ou d'une version plus récente) est mis de côté sous un autre nom, jamais
//! écrasé.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use coeur::dessus::pose::PoseDessus;
use coeur::hauteur::Direction;
use coeur::largeur::Droite;
use coeur::triangulation::SolAuPoint;
use geo::geodesie::LonLat;
use serde::{Deserialize, Serialize};
use services::fichier::ecrire_atomique;
use services::panoramax::{Photo, Projection};

use crate::mesures::mesure_carte::MesureCarte;
use crate::mesures::mesure_hauteur::{
    Instantane, Mesures, Saisie, SessionHauteur, Sommet, VisePhoto,
};
use crate::mesures::mesure_largeur::{InstantaneLargeur, Largeur};
use crate::mesures::preparation::{LecturesGardees, Preparations};
use crate::profil::Recalages;

const FORMAT: &str = "visura/mesures";
/// À augmenter quand un fichier écrit par cette version ne pourrait plus être lu par la précédente.
const VERSION: u32 = 1;

/// Où sont gardées les mesures, et ce que contient le fichier. Sans chemin, rien n'est écrit.
#[derive(Default)]
pub(super) struct Seance {
    chemin: Option<PathBuf>,
    ecrit: Option<String>,
    /// Le dernier enregistrement a échoué, et l'avertissement affiché le dit.
    echec: bool,
}

#[derive(Deserialize)]
struct Entete {
    format: String,
    version: u32,
}

#[derive(Serialize, Deserialize)]
struct Contenu {
    format: String,
    version: u32,
    photos: Vec<PhotoGardee>,
    hauteurs: Vec<HauteurGardee>,
    largeurs: Vec<LargeurGardee>,
    carte: Vec<MesureCarte>,
    profils: Recalages,
    lectures: LecturesGardees,
}

/// Ce que les mesures utilisent de la fiche d'une photo.
#[derive(Serialize, Deserialize)]
struct PhotoGardee {
    id: String,
    sequence: Option<String>,
    position: LonLat,
    cap: Option<f64>,
    cap_precis: Option<f64>,
    date: Option<String>,
    producteur: Option<String>,
    fournisseurs: Vec<String>,
    licence: Option<String>,
    precision_horizontale: Option<f64>,
    precision_declaree: Option<f64>,
    correction_differentielle: bool,
    altitude_ellipsoidale: Option<f64>,
    a_360: bool,
    champ_horizontal: Option<f64>,
}

#[derive(Serialize, Deserialize)]
struct HauteurGardee {
    nom: String,
    visees: Vec<ViseeGardee>,
    sommets: Vec<Sommet>,
    ajout: bool,
    sol_lu: Option<SolAuPoint>,
}

#[derive(Serialize, Deserialize)]
struct ViseeGardee {
    photo: String,
    direction: Direction,
    pied: Option<Direction>,
    axe: f64,
}

/// Une largeur, sans le relief de sa photo (plusieurs milliers d'altitudes) : il est relu avec elle.
#[derive(Serialize, Deserialize)]
struct LargeurGardee {
    nom: String,
    photo: String,
    droite: Droite,
    directions: [Direction; 2],
    decalages: [f64; 2],
    incertitude: f64,
    calee: bool,
    pose: PoseDessus,
}

impl PhotoGardee {
    fn de(photo: &Photo) -> Self {
        Self {
            id: photo.id.clone(),
            sequence: photo.sequence.clone(),
            position: photo.position,
            cap: photo.cap,
            cap_precis: photo.cap_precis,
            date: photo.date.clone(),
            producteur: photo.producteur.clone(),
            fournisseurs: photo.fournisseurs.clone(),
            licence: photo.licence.clone(),
            precision_horizontale: photo.precision_horizontale,
            precision_declaree: photo.precision_declaree,
            correction_differentielle: photo.correction_differentielle,
            altitude_ellipsoidale: photo.altitude_ellipsoidale,
            a_360: photo.projection == Projection::Equirectangulaire,
            champ_horizontal: match photo.projection {
                Projection::Equirectangulaire => None,
                Projection::Plane { champ_horizontal } => champ_horizontal,
            },
        }
    }

    /// Fiche sans adresses (voir [`crate::mesures::lectures::est_reprise`]).
    fn fiche(self) -> Photo {
        Photo {
            id: self.id,
            sequence: self.sequence,
            position: self.position,
            cap: self.cap,
            date: self.date,
            producteur: self.producteur,
            compte: None,
            fournisseurs: self.fournisseurs,
            appareil: None,
            precision_horizontale: self.precision_horizontale,
            cap_precis: self.cap_precis,
            precision_declaree: self.precision_declaree,
            correction_differentielle: self.correction_differentielle,
            altitude_ellipsoidale: self.altitude_ellipsoidale,
            licence: self.licence,
            projection: if self.a_360 {
                Projection::Equirectangulaire
            } else {
                Projection::Plane {
                    champ_horizontal: self.champ_horizontal,
                }
            },
            dimensions: None,
            url_sd: String::new(),
            url_hd: None,
            url_vignette: None,
            grille: None,
            precedente: None,
            suivante: None,
            rang: None,
            site: None,
        }
    }
}

impl HauteurGardee {
    fn de(saisie: &Saisie, sol_lu: Option<SolAuPoint>) -> Self {
        Self {
            nom: saisie.nom.clone(),
            visees: saisie
                .visees
                .iter()
                .map(|v| ViseeGardee {
                    photo: v.fiche.id.clone(),
                    direction: v.direction,
                    pied: v.pied,
                    axe: v.axe,
                })
                .collect(),
            sommets: saisie.sommets.clone(),
            ajout: saisie.ajout,
            sol_lu,
        }
    }

    fn reprendre(self, fiches: &Fiches) -> Result<(Saisie, Option<SolAuPoint>), String> {
        let visees = self
            .visees
            .into_iter()
            .map(|v| {
                Ok(VisePhoto {
                    fiche: fiches.de(&v.photo)?,
                    direction: v.direction,
                    pied: v.pied,
                    axe: v.axe,
                })
            })
            .collect::<Result<_, String>>()?;
        let saisie = Saisie {
            nom: self.nom,
            visees,
            sommets: self.sommets,
            ajout: self.ajout,
        };
        Ok((saisie, self.sol_lu))
    }
}

impl LargeurGardee {
    fn de(largeur: &Largeur) -> Self {
        Self {
            nom: largeur.nom.clone(),
            photo: largeur.fiche.id.clone(),
            droite: largeur.droite,
            directions: largeur.directions,
            decalages: largeur.decalages,
            incertitude: largeur.incertitude,
            calee: largeur.calee,
            pose: largeur.pose,
        }
    }

    fn reprendre(self, fiches: &Fiches) -> Result<Largeur, String> {
        Ok(Largeur {
            nom: self.nom,
            fiche: fiches.de(&self.photo)?,
            droite: self.droite,
            directions: self.directions,
            decalages: self.decalages,
            incertitude: self.incertitude,
            calee: self.calee,
            pose: self.pose,
            maillage: None,
        })
    }
}

/// Fiches des photos du fichier, par identifiant.
struct Fiches(BTreeMap<String, Photo>);

impl Fiches {
    fn de(&self, id: &str) -> Result<Photo, String> {
        self.0
            .get(id)
            .cloned()
            .ok_or_else(|| format!("la photo {id} manque"))
    }
}

/// Texte du fichier ; `None` s'il n'y a rien à garder. Les mesures vides sont laissées de côté.
fn ecrire(mesures: &Mesures, preparations: &Preparations) -> Result<Option<String>, String> {
    let etat = mesures.instantane();
    let hauteurs: Vec<_> = etat
        .saisies
        .iter()
        .filter(|(saisie, _)| !saisie.visees.is_empty())
        .collect();
    let largeurs = &etat.largeur.liste;
    if hauteurs.is_empty()
        && largeurs.is_empty()
        && etat.cartes.is_empty()
        && etat.profils.est_vide()
    {
        return Ok(None);
    }
    let mesurees: BTreeMap<&str, &Photo> = hauteurs
        .iter()
        .flat_map(|(saisie, _)| saisie.visees.iter().map(|v| &v.fiche))
        .chain(largeurs.iter().map(|largeur| &largeur.fiche))
        .map(|fiche| (fiche.id.as_str(), fiche))
        .collect();
    let mesurees: Vec<&Photo> = mesurees.into_values().collect();
    let contenu = Contenu {
        format: FORMAT.to_owned(),
        version: VERSION,
        photos: mesurees.iter().map(|p| PhotoGardee::de(p)).collect(),
        hauteurs: hauteurs
            .iter()
            .map(|(saisie, sol_lu)| HauteurGardee::de(saisie, *sol_lu))
            .collect(),
        largeurs: largeurs.iter().map(LargeurGardee::de).collect(),
        lectures: preparations.garder(&mesurees),
        carte: etat.cartes,
        profils: etat.profils,
    };
    serde_json::to_string(&contenu)
        .map(Some)
        .map_err(|erreur| erreur.to_string())
}

/// Mesures et préparations du texte d'un fichier, ou pourquoi il n'est pas lisible.
fn lire(texte: &str) -> Result<(Instantane, Preparations), String> {
    let entete: Entete = serde_json::from_str(texte).map_err(|erreur| erreur.to_string())?;
    if entete.format != FORMAT {
        return Err("ce n'est pas un fichier de mesures".to_owned());
    }
    if entete.version > VERSION {
        return Err("il vient d'une version plus récente de Visura".to_owned());
    }
    let contenu: Contenu = serde_json::from_str(texte).map_err(|erreur| erreur.to_string())?;
    let fiches = Fiches(
        contenu
            .photos
            .into_iter()
            .map(|photo| (photo.id.clone(), photo.fiche()))
            .collect(),
    );
    let saisies = contenu
        .hauteurs
        .into_iter()
        .map(|hauteur| hauteur.reprendre(&fiches))
        .collect::<Result<_, _>>()?;
    let largeurs = contenu
        .largeurs
        .into_iter()
        .map(|largeur| largeur.reprendre(&fiches))
        .collect::<Result<_, _>>()?;
    let etat = Instantane {
        saisies,
        // Aucune mesure en cours : la première visée de la séance ne doit pas s'ajouter à une ancienne mesure.
        courante: None,
        cartes: contenu.carte,
        largeur: InstantaneLargeur::reprise(largeurs),
        profils: contenu.profils,
    };
    Ok((etat, Preparations::reprendre(contenu.lectures)))
}

/// Mesures lues d'un dossier de travail, avec ce qui les cale.
pub struct MesuresGardees {
    etat: Instantane,
    preparations: Preparations,
}

impl MesuresGardees {
    pub fn lire(texte: &str) -> Result<Self, String> {
        let (etat, preparations) = lire(texte)?;
        Ok(Self { etat, preparations })
    }

    /// Nombre de mesures ; les réglages des profils n'en sont pas.
    pub fn nombre(&self) -> usize {
        self.etat.saisies.len() + self.etat.largeur.liste.len() + self.etat.cartes.len()
    }

    /// Retire les mesures déjà présentes dans `etat`, quel que soit leur nom.
    fn retirer_les_connues(&mut self, etat: &Instantane) {
        let connues = empreintes(etat);
        let nouvelle = |empreinte: String| !connues.contains(&empreinte);
        self.etat
            .saisies
            .retain(|(saisie, _)| nouvelle(empreinte_hauteur(saisie)));
        self.etat
            .largeur
            .liste
            .retain(|largeur| nouvelle(empreinte_largeur(largeur)));
        self.etat
            .cartes
            .retain(|carte| nouvelle(empreinte_carte(carte)));
    }

    /// Renomme les mesures dont le nom est déjà pris dans `etat`.
    fn eviter_les_noms_pris(&mut self, etat: &Instantane) {
        let mut pris: BTreeSet<String> = etat
            .saisies
            .iter()
            .map(|(saisie, _)| &saisie.nom)
            .chain(etat.largeur.liste.iter().map(|largeur| &largeur.nom))
            .chain(etat.cartes.iter().map(|carte| &carte.nom))
            .cloned()
            .collect();
        let noms = self
            .etat
            .saisies
            .iter_mut()
            .map(|(saisie, _)| &mut saisie.nom)
            .chain(self.etat.largeur.liste.iter_mut().map(|l| &mut l.nom))
            .chain(self.etat.cartes.iter_mut().map(|carte| &mut carte.nom));
        for nom in noms {
            *nom = nom_libre(nom, &pris);
            pris.insert(nom.clone());
        }
    }
}

/// `nom`, ou s'il est pris : le premier numéro libre de sa suite pour un nom automatique (« Hauteur 3 »), sinon le nom
/// entier suivi de « (2) », « (3) »…
fn nom_libre(nom: &str, pris: &BTreeSet<String>) -> String {
    if !pris.contains(nom) {
        return nom.to_owned();
    }
    let genre = genre_du_nom_automatique(nom);
    (2..)
        .map(|numero| match genre {
            Some(genre) => format!("{genre} {numero}"),
            None => format!("{nom} ({numero})"),
        })
        .find(|candidat| !pris.contains(candidat))
        .expect("les numéros sont sans fin")
}

/// « Hauteur » pour « Hauteur 12 » ; `None` pour un nom donné à la main.
fn genre_du_nom_automatique(nom: &str) -> Option<&str> {
    let (genre, numero) = nom.rsplit_once(' ')?;
    let connu = ["Hauteur", "Largeur", "Longueur", "Surface"].contains(&genre);
    (connu && numero.parse::<usize>().is_ok()).then_some(genre)
}

fn empreintes(etat: &Instantane) -> BTreeSet<String> {
    etat.saisies
        .iter()
        .map(|(saisie, _)| empreinte_hauteur(saisie))
        .chain(etat.largeur.liste.iter().map(empreinte_largeur))
        .chain(etat.cartes.iter().map(empreinte_carte))
        .collect()
}

/// Ce qui distingue une hauteur d'une autre : ce qui a été pointé, sans le nom ni le sol lu ensuite.
fn empreinte_hauteur(saisie: &Saisie) -> String {
    empreinte(&HauteurGardee {
        nom: String::new(),
        ajout: false,
        ..HauteurGardee::de(saisie, None)
    })
}

/// La photo et ce qui y a été pointé : le reste est recalculé quand elle est affichée.
fn empreinte_largeur(largeur: &Largeur) -> String {
    empreinte(&(&largeur.fiche.id, largeur.droite, largeur.directions))
}

fn empreinte_carte(carte: &MesureCarte) -> String {
    empreinte(&MesureCarte {
        nom: String::new(),
        ..carte.clone()
    })
}

fn empreinte(mesure: &impl Serialize) -> String {
    serde_json::to_string(mesure).unwrap_or_default()
}

/// Renomme un fichier illisible pour qu'il ne soit pas écrasé, et donne son nouveau chemin : `nom`, numéroté.
pub(crate) fn mettre_de_cote(chemin: &Path, nom: &str) -> Result<PathBuf, String> {
    let libre = (1..)
        .map(|n| chemin.with_file_name(format!("{nom}-{n}.json")))
        .find(|chemin| !chemin.exists())
        .ok_or("aucun nom libre")?;
    fs::rename(chemin, &libre).map_err(|erreur| erreur.to_string())?;
    Ok(libre)
}

impl SessionHauteur {
    /// Reprend les mesures gardées dans `chemin` ; `None` : rien n'est repris ni gardé. Un fichier illisible est mis de
    /// côté, et l'onglet « Mesures » le dit.
    pub fn reprendre(chemin: Option<PathBuf>) -> Self {
        let mut session = Self::default();
        let Some(chemin) = chemin else {
            return session;
        };
        let lu = match fs::read_to_string(&chemin) {
            Ok(texte) => lire(&texte).map(|contenu| (contenu, texte)),
            Err(erreur) if erreur.kind() == ErrorKind::NotFound => {
                session.seance.chemin = Some(chemin);
                return session;
            }
            Err(erreur) => Err(erreur.to_string()),
        };
        match lu {
            Ok(((etat, preparations), texte)) => {
                session.mesures.restaurer(etat);
                session.preparations = preparations;
                session.seance = Seance {
                    chemin: Some(chemin),
                    ecrit: Some(texte),
                    echec: false,
                };
            }
            Err(raison) => {
                let suite = match mettre_de_cote(&chemin, "mesures-non-reprises") {
                    Ok(garde) => {
                        session.seance.chemin = Some(chemin);
                        format!("Leur fichier est gardé : {}", garde.display())
                    }
                    Err(_) => format!(
                        "Leur fichier est laissé en place, et les mesures de cette séance ne seront pas gardées : {}",
                        chemin.display()
                    ),
                };
                session.mesures.avertissement = Some(format!(
                    "Les mesures de la séance précédente n'ont pas pu être reprises ({raison}). {suite}"
                ));
            }
        }
        session
    }

    /// Texte des mesures pour un dossier de travail ; `None` s'il n'y en a pas.
    pub fn a_garder(&self) -> Result<Option<String>, String> {
        ecrire(&self.mesures, &self.preparations)
    }

    /// Nombre de mesures d'un dossier de travail qui ne sont pas encore ici.
    pub fn nombre_de_nouvelles(&self, gardees: &MesuresGardees) -> usize {
        let connues = empreintes(&self.mesures.instantane());
        empreintes(&gardees.etat).difference(&connues).count()
    }

    /// Vrai si le dossier règle le profil d'une photo qui ne l'est pas ici.
    pub fn manque_de_reglages(&self, gardees: &MesuresGardees) -> bool {
        self.mesures.recalages().manque_de(&gardees.etat.profils)
    }

    /// Vrai si le profil d'une photo est réglé autrement dans le dossier ; les réglages d'ici restent.
    pub fn contredit_des_reglages(&self, gardees: &MesuresGardees) -> bool {
        self.mesures.recalages().contredit(&gardees.etat.profils)
    }

    /// Ajoute les mesures d'un dossier de travail, sauf celles déjà présentes ; Ctrl+Z annule l'ajout.
    pub fn ajouter_du_dossier(&mut self, mut gardees: MesuresGardees) {
        let mut etat = self.mesures.instantane();
        gardees.retirer_les_connues(&etat);
        gardees.eviter_les_noms_pris(&etat);
        let mesurees: Vec<&Photo> = etat
            .saisies
            .iter()
            .flat_map(|(saisie, _)| saisie.visees.iter().map(|visee| &visee.fiche))
            .chain(etat.largeur.liste.iter().map(|largeur| &largeur.fiche))
            .collect();
        self.preparations.completer(gardees.preparations, &mesurees);

        etat.saisies.extend(gardees.etat.saisies);
        etat.largeur.liste.extend(gardees.etat.largeur.liste);
        etat.cartes.extend(gardees.etat.cartes);
        etat.profils.completer(gardees.etat.profils);
        self.mesures.memoriser();
        self.mesures.restaurer(etat);
    }

    /// Écrit les mesures si elles ont changé depuis la dernière fois ; sans mesure, retire le fichier.
    pub fn enregistrer(&mut self) {
        let Some(chemin) = &self.seance.chemin else {
            return;
        };
        let resultat = ecrire(&self.mesures, &self.preparations).and_then(|texte| {
            if texte == self.seance.ecrit {
                return Ok(());
            }
            // Un nombre infini s'écrit `null` et ne se relirait pas : mieux vaut garder le fichier d'avant.
            if let Some(texte) = &texte {
                lire(texte)?;
            }
            garder(chemin, texte.as_deref())?;
            self.seance.ecrit = texte;
            Ok(())
        });
        match resultat {
            Ok(()) => {
                if std::mem::take(&mut self.seance.echec) {
                    self.mesures.avertissement = None;
                }
            }
            Err(raison) => {
                self.seance.echec = true;
                self.mesures.avertissement = Some(format!(
                    "Les mesures n'ont pas pu être enregistrées : {raison}"
                ));
            }
        }
    }
}

/// Écrit `texte` dans le fichier d'une séance ; sans texte, le retire.
pub(crate) fn garder(chemin: &Path, texte: Option<&str>) -> Result<(), String> {
    let Some(texte) = texte else {
        return match fs::remove_file(chemin) {
            Err(erreur) if erreur.kind() != ErrorKind::NotFound => Err(erreur.to_string()),
            _ => Ok(()),
        };
    };
    if let Some(dossier) = chemin.parent() {
        fs::create_dir_all(dossier).map_err(|erreur| erreur.to_string())?;
    }
    ecrire_atomique(chemin, texte.as_bytes())
}

#[cfg(test)]
pub(crate) mod essais {
    use std::sync::Arc;

    use eframe::egui::Context;
    use services::ClientWeb;

    use super::*;

    pub fn avancer(session: &mut SessionHauteur) {
        let client = Arc::new(ClientWeb::new(crate::APPLICATION, None));
        session.avancer(&Context::default(), &client, None);
    }

    /// Séance du fichier témoin `seance-v1.json` : une hauteur, une largeur et une longueur.
    pub fn session_de_la_version_1() -> SessionHauteur {
        let (etat, preparations) = lire(include_str!("seance-v1.json")).unwrap();
        let mut session = SessionHauteur::default();
        session.preparations = preparations;
        session.mesures.restaurer(etat);
        avancer(&mut session);
        session
    }
}

#[cfg(test)]
mod tests {
    use coeur::calage::PhotoCalage;
    use coeur::inclinaison::verticale_depuis_composantes;
    use coeur::precision::{Resultat, Terrain};
    use coeur::sol_vehicule::{SolVehicule, SourceSol};
    use coeur::triangulation::AltitudeSol;
    use coeur::verticales::Verticales;

    use super::essais::{avancer, session_de_la_version_1};
    use super::*;
    use crate::mesures::mesure_carte::Resultat as ResultatCarte;
    use crate::mesures::mesure_largeur::Bord;
    use crate::mesures::mesure_largeur::essais::{fiche, mesures_sur};
    use crate::mesures::panneau_hauteur::essais::mesures_a_deux_visees;
    use crate::profil::Recalage;

    /// Valeurs (m) du fichier `seance-v1.json`.
    const HAUTEUR_V1: f64 = 2.226_986_633_389_745_2;
    const LARGEUR_V1: f64 = 6.4;

    /// Fichier d'un dossier d'essai neuf.
    fn chemin(nom: &str) -> PathBuf {
        let dossier =
            std::env::temp_dir().join(format!("visura-essai-seance-{nom}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dossier);
        fs::create_dir_all(&dossier).unwrap();
        dossier.join("mesures.json")
    }

    fn nettoyer(chemin: &Path) {
        fs::remove_dir_all(chemin.parent().unwrap()).unwrap();
    }

    fn calage(pente: f64, avec_verticales: bool) -> PhotoCalage {
        PhotoCalage {
            sequence: Some("seq".to_owned()),
            cap: 0.0,
            verticales: avec_verticales.then(|| Verticales {
                verticale_vraie: verticale_depuis_composantes(pente + 1.0, 0.3, 0.0),
                inclinaison: pente + 1.0,
                vers_cap: 0.0,
                dispersion: 0.1,
                nombre_segments: 80,
                sigma: 0.12,
                aretes: 12,
                plus_grand_vide: 90.0,
                sigma_tangage: 0.1,
                sigma_roulis: 0.1,
                raison_fragile: None,
            }),
            verticales_elargies: None,
            sol: Some(SolVehicule {
                pente,
                devers: 0.7,
                source: SourceSol::LidarHd,
            }),
            relief: None,
        }
    }

    /// Hauteur calée par le LiDAR de sa séquence, avec le sol lu au point ; une largeur ; une longueur ; un profil réglé.
    fn session(chemin: &Path) -> SessionHauteur {
        let (mut mesures, mut preparations) = mesures_a_deux_visees();
        for (id, pente) in [("p0", 2.0), ("p1", -1.0), ("p2", 4.0), ("p3", 0.0)] {
            preparations.donner_lectures(id, "seq", calage(pente, true));
        }
        for id in ["a", "b"] {
            preparations.donner_lectures(id, "seq", calage(3.0, false));
        }
        preparations.donner_position(
            "seq",
            Resultat {
                precision: Some(0.05),
                terrain: Terrain::Connu(SourceSol::LidarHd),
                nombre_photos: 5,
                dispersion: Some(0.02),
                hauteur_camera: Some(2.3),
                motif: String::new(),
                provisoire: false,
            },
        );
        mesures.poser_sommet(preparations.calage(), "a", 0, 4.0);

        let mut etat = mesures.instantane();
        for visee in &mut etat.saisies[0].0.visees {
            visee.fiche.sequence = Some("seq".to_owned());
        }
        etat.saisies[0].1 = Some(SolAuPoint {
            position: etat.saisies[0].0.visees[0].fiche.position,
            sol: AltitudeSol::lidar(250.0),
        });
        let largeurs = {
            let mut mesures = mesures_sur(&fiche("large", 0.0));
            mesures.decaler_bord(Bord::Droit, 0.4, true);
            mesures.instantane().largeur
        };
        etat.largeur = largeurs;
        etat.cartes = vec![MesureCarte {
            nom: "Longueur 1".to_owned(),
            points: vec![etat.saisies[0].0.visees[0].fiche.position; 2],
            resultat: ResultatCarte::Longueur {
                metres: 12.345,
                incertitude: None,
            },
            photo: None,
        }];
        let mut recalage = Recalage::default();
        recalage.bords.gauche = Some(-3.2);
        etat.profils.garder("a", recalage);
        mesures.restaurer(etat);
        let mut session = SessionHauteur::default();
        session.mesures = mesures;
        session.preparations = preparations;
        session.seance.chemin = Some(chemin.to_owned());
        avancer(&mut session);
        session
    }

    /// Tout ce que la liste des mesures affiche.
    fn affichage(session: &SessionHauteur) -> Vec<String> {
        let mesures = &session.mesures;
        let hauteurs = mesures.liste().iter().map(|m| {
            let valeurs = m.calcul.hauteurs_acceptees();
            format!(
                "{} {valeurs:?} {} {:?}",
                m.saisie.nom,
                m.resume(),
                m.details()
            )
        });
        let largeurs = mesures
            .largeurs()
            .iter()
            .map(|l| format!("{} {:?} {}", l.nom, l.valeur(), l.resume().texte()));
        let cartes = mesures.cartes().iter().map(|c| format!("{c:?}"));
        hauteurs
            .chain(largeurs)
            .chain(cartes)
            .chain([format!("{:?}", mesures.recalages())])
            .collect()
    }

    #[test]
    fn les_mesures_reviennent_a_l_identique_sans_reseau() {
        let chemin = chemin("identique");
        let mut avant = session(&chemin);
        assert_eq!(avant.mesures.nombre_total(), 3);
        assert!(
            !avant.mesures.liste()[0]
                .calcul
                .hauteurs_acceptees()
                .is_empty()
        );
        assert!(avant.preparations.calage().inclinaison("a").is_some());
        avant.enregistrer();
        assert_eq!(avant.mesures.avertissement, None);

        let mut apres = SessionHauteur::reprendre(Some(chemin.clone()));
        avancer(&mut apres);
        assert_eq!(affichage(&apres), affichage(&avant));
        assert_eq!(apres.mesures.avertissement, None);
        assert!(apres.mesures.courante().is_none());
        assert!(!apres.mesures.peut_annuler(), "l'historique repart de zéro");

        // Relancer l'outil ne relit rien pour ces photos : la valeur ne peut pas changer.
        for id in ["a", "b"] {
            assert!(!apres.preparations.reste_a_lire(id), "{id}");
        }
        nettoyer(&chemin);
    }

    fn mesures_du_dossier() -> MesuresGardees {
        let texte = session_de_la_version_1().a_garder().unwrap().unwrap();
        MesuresGardees::lire(&texte).unwrap()
    }

    #[test]
    fn un_dossier_ajoute_ses_mesures_a_l_identique_et_ctrl_z_annule_l_ajout() {
        let source = session_de_la_version_1();
        let mut session = SessionHauteur::default();
        let mut mienne = source.mesures.cartes()[0].clone();
        mienne.points[0].lon += 0.001;
        session.mesures.ajouter_carte(mienne);
        let avant = affichage(&session);

        assert_eq!(session.nombre_de_nouvelles(&mesures_du_dossier()), 3);
        session.ajouter_du_dossier(mesures_du_dossier());
        avancer(&mut session);
        assert_eq!(session.mesures.nombre_total(), 4);
        let apres = affichage(&session);
        for ligne in avant[..1].iter().chain(&affichage(&source)[..2]) {
            assert!(apres.contains(ligne), "{ligne}");
        }
        let noms: Vec<&str> = session
            .mesures
            .cartes()
            .iter()
            .map(|c| c.nom.as_str())
            .collect();
        assert_eq!(noms, ["Longueur 1", "Longueur 2"]);
        for id in ["a", "b"] {
            assert!(!session.preparations.reste_a_lire(id), "{id}");
        }

        session.mesures.annuler();
        avancer(&mut session);
        assert_eq!(affichage(&session), avant);
    }

    #[test]
    fn rouvrir_le_meme_dossier_ne_double_rien_meme_apres_un_changement_de_nom() {
        let mut session = SessionHauteur::default();
        let mut mienne = session_de_la_version_1().mesures.cartes()[0].clone();
        mienne.points[0].lon += 0.001;
        session.mesures.ajouter_carte(mienne);
        session.ajouter_du_dossier(mesures_du_dossier());
        avancer(&mut session);
        assert_eq!(session.nombre_de_nouvelles(&mesures_du_dossier()), 0);
        session.ajouter_du_dossier(mesures_du_dossier());
        assert_eq!(session.mesures.nombre_total(), 4);
    }

    /// À l'affichage de sa photo, une largeur est relue avec la pose et le relief du moment.
    #[test]
    fn une_largeur_recalculee_reste_reconnue_dans_son_dossier() {
        let mut session = session_de_la_version_1();
        let mut etat = session.mesures.instantane();
        let largeur = &mut etat.largeur.liste[0];
        largeur.decalages[0] += 0.02;
        largeur.incertitude += 0.01;
        largeur.calee = !largeur.calee;
        session.mesures.restaurer(etat);
        assert_eq!(session.nombre_de_nouvelles(&mesures_du_dossier()), 0);
        // Un autre bord pointé en fait une autre largeur
        let mut etat = session.mesures.instantane();
        etat.largeur.liste[0].directions[0].cap += 0.5;
        session.mesures.restaurer(etat);
        assert_eq!(session.nombre_de_nouvelles(&mesures_du_dossier()), 1);
    }

    #[test]
    fn un_nom_pris_recoit_le_premier_numero_libre() {
        let pris = ["Hauteur 1", "Hauteur 2", "Pont"].map(str::to_owned).into();
        for (nom, attendu) in [
            ("Hauteur 1", "Hauteur 3"),
            ("Hauteur 7", "Hauteur 7"),
            ("Pont", "Pont (2)"),
        ] {
            assert_eq!(nom_libre(nom, &pris), attendu);
        }
    }

    #[test]
    fn un_nom_donne_a_la_main_garde_ses_chiffres() {
        let pris = ["RD 996", "RD 996 (2)", "Surface 4"]
            .map(str::to_owned)
            .into();
        assert_eq!(nom_libre("RD 996", &pris), "RD 996 (3)");
        assert_eq!(nom_libre("Surface 4", &pris), "Surface 2");
    }

    /// Le trait d'une largeur reprise rejoint les deux bords pointés, sans le relief qui n'est pas enregistré.
    #[test]
    fn une_largeur_reprise_se_dessine_entre_ses_deux_bords() {
        let chemin = chemin("largeur");
        session(&chemin).enregistrer();
        let apres = SessionHauteur::reprendre(Some(chemin.clone()));
        let [debut, fin] = apres.mesures.largeurs()[0].directions;
        let fixes = apres.mesures.fixes_sur("large");
        let directions = &fixes[0].directions;
        for (trace, bord) in [(directions[0], debut), (*directions.last().unwrap(), fin)] {
            assert!((trace.elevation - bord.elevation).abs() < 1e-9);
            let ecart = (trace.cap - bord.cap + 180.0).rem_euclid(360.0) - 180.0;
            assert!(ecart.abs() < 1e-9, "{ecart}");
        }
        nettoyer(&chemin);
    }

    #[test]
    fn le_fichier_n_est_ecrit_que_si_les_mesures_changent_et_disparait_avec_elles() {
        let chemin = chemin("ecriture");
        let mut session = session(&chemin);
        session.enregistrer();
        fs::remove_file(&chemin).unwrap();
        session.enregistrer();
        assert!(!chemin.exists(), "rien de neuf : rien à écrire");
        session.mesures.supprimer_carte(0);
        session.enregistrer();
        assert!(chemin.exists());
        session.mesures.tout_effacer();
        session
            .mesures
            .recaler_le_profil("a", Recalage::default(), 1);
        session.enregistrer();
        assert!(!chemin.exists());
        nettoyer(&chemin);
    }

    /// Une séance reprise puis enregistrée sans rien toucher donne le même fichier.
    #[test]
    fn le_fichier_repris_est_stable_et_sans_adresse() {
        let chemin = chemin("stable");
        session(&chemin).enregistrer();
        let texte = fs::read_to_string(&chemin).unwrap();
        assert!(!texte.contains("http"), "{texte}");
        let mut apres = SessionHauteur::reprendre(Some(chemin.clone()));
        avancer(&mut apres);
        let reecrit = ecrire(&apres.mesures, &apres.preparations).unwrap();
        assert_eq!(reecrit.as_deref(), Some(texte.as_str()));
        nettoyer(&chemin);
    }

    #[test]
    fn un_fichier_illisible_ou_plus_recent_est_mis_de_cote() {
        let chemin = chemin("illisible");
        let dossier = chemin.parent().unwrap().to_owned();
        let plus_recent = format!("{{\"format\":\"{FORMAT}\",\"version\":{}}}", VERSION + 1);
        for (rang, (texte, raison)) in [
            ("{\"format\":", "EOF"),
            (plus_recent.as_str(), "plus récente"),
            (
                "{\"format\":\"autre\",\"version\":1}",
                "pas un fichier de mesures",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            fs::write(&chemin, texte).unwrap();
            let mut session = SessionHauteur::reprendre(Some(chemin.clone()));
            let avertissement = session.mesures.avertissement.clone().expect("signalé");
            assert!(avertissement.contains(raison), "{avertissement}");
            session.enregistrer();
            let garde = dossier.join(format!("mesures-non-reprises-{}.json", rang + 1));
            assert_eq!(fs::read_to_string(garde).unwrap(), texte);
            assert!(!chemin.exists());
            assert!(session.mesures.avertissement.is_some(), "toujours signalé");
        }
        nettoyer(&chemin);
    }

    #[test]
    fn un_enregistrement_impossible_est_signale_puis_oublie_quand_il_reussit() {
        let chemin = chemin("impossible");
        let mut session = session(&chemin);
        // Un dossier occupe la place du fichier.
        fs::create_dir_all(chemin.join("occupe")).unwrap();
        session.enregistrer();
        assert!(session.mesures.avertissement.is_some());
        fs::remove_dir_all(&chemin).unwrap();
        session.enregistrer();
        assert_eq!(session.mesures.avertissement, None);
        assert!(chemin.is_file());
        nettoyer(&chemin);
    }

    /// Fichier écrit par la première version : il doit rester lisible, avec les mêmes valeurs. S'il ne l'est plus, changer
    /// [`VERSION`] et savoir lire l'ancienne forme, sans toucher à ce fichier.
    #[test]
    fn le_fichier_de_la_version_1_reste_lisible() {
        let session = session_de_la_version_1();
        assert_eq!(session.mesures.nombre_total(), 3);
        let hauteur = session.mesures.liste()[0].calcul.hauteurs_acceptees()[0];
        let largeur = session.mesures.largeurs()[0].valeur();
        assert!((hauteur - HAUTEUR_V1).abs() < 1e-6, "{hauteur}");
        assert!((largeur - LARGEUR_V1).abs() < 1e-6, "{largeur}");
    }
}
