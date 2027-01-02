// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! La simulation en texte JSON, pour le dossier de travail et pour la séance. Une photo y est désignée par son UUID
//! entier ; ni pose ni relief, refaits à l'ouverture. Les dessins importés y sont en entier.

use std::collections::{BTreeMap, HashSet};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use coeur::simulation::direction::PanneauCompose;
use coeur::simulation::objets::{Dessin, Objet, ObjetPose};
use coeur::simulation::repere_de_vue::RepereDeVue;
use geo::geodesie::LonLat;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::favoris::est_un_identifiant;
use crate::simulation::import::{self, DessinImporte, Sorte};
use crate::simulation::vues::{Amenagement, CadrageDeVue, Teintes};
use crate::simulation::{EtatDeLaPhoto, Saisie, Simulation};

const FORMAT: &str = "visura/simulation";
/// À augmenter quand un fichier écrit par cette version ne pourrait plus être lu par la précédente.
const VERSION: u32 = 1;
/// Plus grande valeur absolue d'un nombre du fichier : bien au-delà de toute saisie, et sans débordement dans les
/// calculs.
const NOMBRE_MAX: f64 = 1e7;
const TAILLE_TEXTE_MAX: usize = 64 * 1024 * 1024;
const DESSINS_MAX: usize = 256;
const AMENAGEMENTS_MAX: usize = 512;
const VUES_MAX: usize = 2_000;

#[derive(Serialize, Deserialize)]
pub(super) struct Contenu {
    format: String,
    version: u32,
    #[serde(default)]
    pub(super) dessins: Vec<DessinEcrit>,
    #[serde(default)]
    pub(super) amenagements: Vec<Amenagement>,
    #[serde(default)]
    pub(super) vues: Vec<VueEcrite>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct DessinEcrit {
    nom: String,
    /// Sur le support (m) ; non écrite (0) pour un panneau à texte, que sa saisie dimensionne.
    #[serde(default, skip_serializing_if = "sans_largeur")]
    largeur: f64,
    contenu: FichierDuDessin,
}

fn sans_largeur(largeur: &f64) -> bool {
    *largeur == 0.0
}

/// Le SVG en texte, les octets d'une image en base64, ou la saisie d'un panneau à texte, recomposé à l'ouverture.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum FichierDuDessin {
    Svg(String),
    Png(String),
    Jpeg(String),
    Compose(PanneauCompose),
}

#[derive(Serialize, Deserialize)]
pub(super) struct VueEcrite {
    pub(super) photo: String,
    /// Rang dans `amenagements`.
    #[serde(default)]
    pub(super) amenagement: Option<usize>,
    pub(super) repere: RepereDeVue,
    #[serde(default)]
    pub(super) origine_calculee: Option<f64>,
    /// Sans les objets, que donne l'aménagement.
    pub(super) saisie: Saisie,
    pub(super) teintes: Teintes,
    #[serde(default)]
    pub(super) teintes_de_depart: Teintes,
    #[serde(default)]
    pub(super) cadrage: Option<CadrageDeVue>,
    #[serde(default)]
    pub(super) position: Option<LonLat>,
    #[serde(default)]
    pub(super) cap: Option<f64>,
    #[serde(default)]
    pub(super) reference: Vec<LonLat>,
    /// Absent sans bord opposé cliqué.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) ecart_au_bord_oppose: Option<f64>,
}

impl DessinEcrit {
    fn de(dessin: &DessinImporte) -> Self {
        let image = || STANDARD.encode(&dessin.octets);
        Self {
            nom: dessin.nom.clone(),
            largeur: if dessin.compose.is_some() {
                0.0
            } else {
                dessin.taille[0]
            },
            contenu: match (&dessin.compose, dessin.sorte) {
                (Some(saisie), _) => FichierDuDessin::Compose(PanneauCompose::clone(saisie)),
                (None, Sorte::Svg) => {
                    FichierDuDessin::Svg(String::from_utf8_lossy(&dessin.octets).into_owned())
                }
                (None, Sorte::Png) => FichierDuDessin::Png(image()),
                (None, Sorte::Jpeg) => FichierDuDessin::Jpeg(image()),
            },
        }
    }

    /// Les octets du fichier gardé ; `None` pour un panneau à texte.
    fn octets(&self) -> Result<Option<(Sorte, Vec<u8>)>, String> {
        let decoder = |texte: &String| {
            STANDARD
                .decode(texte)
                .map_err(|_| format!("le dessin « {} » est abîmé", self.nom))
        };
        Ok(match &self.contenu {
            FichierDuDessin::Svg(texte) => Some((Sorte::Svg, texte.clone().into_bytes())),
            FichierDuDessin::Png(texte) => Some((Sorte::Png, decoder(texte)?)),
            FichierDuDessin::Jpeg(texte) => Some((Sorte::Jpeg, decoder(texte)?)),
            FichierDuDessin::Compose(_) => None,
        })
    }

    /// Le dessin, refait comme à l'import.
    fn dessiner(&self) -> Result<DessinImporte, String> {
        let illisible = |erreur| format!("le dessin « {} » est illisible : {erreur}", self.nom);
        if let FichierDuDessin::Compose(saisie) = &self.contenu {
            return import::composer(saisie).map_err(illisible);
        }
        let (sorte, octets) = self.octets()?.ok_or_else(|| illisible("vide".to_owned()))?;
        let mut dessin = import::dessiner(self.nom.clone(), sorte, &octets)
            .map_err(illisible)?
            .dessin;
        dessin.regler_la_largeur(self.largeur);
        Ok(dessin)
    }
}

/// Les rangs des dessins importés que portent `objets`.
pub(super) fn rangs_des_dessins(objets: &mut [ObjetPose]) -> impl Iterator<Item = &mut u32> {
    objets
        .iter_mut()
        .filter_map(|pose| match &mut pose.objet {
            Objet::Panneau(panneau) => Some(&mut panneau.dessins),
            Objet::Bande(_) | Objet::Ligne(_) | Objet::Marque(_) | Objet::Aplat(_) => None,
        })
        .flatten()
        .filter_map(|dessin| match dessin {
            Some(Dessin::Importe(rang)) => Some(rang),
            _ => None,
        })
}

/// Au cent-millionième de degré, de l'ordre du millimètre.
fn arrondie(point: LonLat) -> LonLat {
    let arrondi = |degres: f64| (degres * 1e8).round() / 1e8;
    LonLat {
        lon: arrondi(point.lon),
        lat: arrondi(point.lat),
    }
}

/// Faux aussi pour une position qui n'est pas un nombre.
fn sur_le_globe(point: LonLat) -> bool {
    point.lon.abs() <= 180.0 && point.lat.abs() <= 90.0
}

fn nombres_raisonnables(valeur: &Value) -> bool {
    match valeur {
        Value::Number(nombre) => nombre.as_f64().is_some_and(|x| x.abs() <= NOMBRE_MAX),
        Value::Array(elements) => elements.iter().all(nombres_raisonnables),
        Value::Object(champs) => champs.values().all(nombres_raisonnables),
        Value::Null | Value::Bool(_) | Value::String(_) => true,
    }
}

impl Contenu {
    /// Le contenu d'un texte, sans dessiner ses dessins, ou pourquoi il n'est pas lisible.
    fn lire(texte: &str) -> Result<Self, String> {
        if texte.len() > TAILLE_TEXTE_MAX {
            return Err("le fichier de simulation est trop volumineux".to_owned());
        }
        let valeur: Value = serde_json::from_str(texte).map_err(|erreur| erreur.to_string())?;
        if valeur["format"] != FORMAT {
            return Err("ce n'est pas un fichier de simulation".to_owned());
        }
        if valeur["version"].as_u64() == Some(0) {
            return Err("ce n'est pas un fichier de simulation".to_owned());
        }
        if valeur["version"]
            .as_u64()
            .is_some_and(|v| v > u64::from(VERSION))
        {
            return Err("il vient d'une version plus récente".to_owned());
        }
        if !nombres_raisonnables(&valeur) {
            return Err("un nombre est hors de toute mesure".to_owned());
        }
        let mut contenu: Self =
            serde_json::from_value(valeur).map_err(|erreur| erreur.to_string())?;
        contenu.verifier()?;
        Ok(contenu)
    }

    /// Les rangs désignent ce qui existe, et chaque vue est celle d'une photo.
    fn verifier(&mut self) -> Result<(), String> {
        if self.dessins.len() > DESSINS_MAX
            || self.amenagements.len() > AMENAGEMENTS_MAX
            || self.vues.len() > VUES_MAX
        {
            return Err("le fichier de simulation contient trop d'éléments".to_owned());
        }
        let dessins = self.dessins.len();
        for amenagement in &mut self.amenagements {
            if rangs_des_dessins(&mut amenagement.objets).any(|&mut r| r as usize >= dessins) {
                return Err("un panneau porte un dessin qui manque".to_owned());
            }
            let hors_du_globe = amenagement.objets.iter().any(|pose| {
                matches!(pose.objet, Objet::Panneau(p)
                    if p.carrefour.is_some_and(|c| !sur_le_globe(c.pied) || !c.cap.is_finite()))
            });
            if hors_du_globe {
                return Err("une position est hors du globe".to_owned());
            }
            let echelle_invalide = amenagement.objets.iter().any(|pose| {
                matches!(pose.objet, Objet::Panneau(p) if !p.echelle.is_finite() || p.echelle <= 0.0)
            });
            if echelle_invalide {
                return Err("une échelle de panneau est invalide".to_owned());
            }
            if !amenagement.u_cm.is_finite() || !(1.0..=50.0).contains(&amenagement.u_cm) {
                return Err("l'unité u d'un aménagement est invalide".to_owned());
            }
            let dimension_invalide = amenagement.objets.iter().any(|pose| match pose.objet {
                Objet::Aplat(a) => !a.largeur.is_finite() || a.largeur <= 0.0 || a.largeur > 50.0,
                Objet::Bande(b) => {
                    !b.largeur.is_finite()
                        || b.largeur <= 0.0
                        || b.largeur > 50.0
                        || !b.intervalle.is_finite()
                        || b.intervalle <= 0.0
                }
                Objet::Ligne(l) => {
                    !l.largeur_u.is_finite() || l.largeur_u <= 0.0 || l.largeur_u > 100.0
                }
                _ => false,
            });
            if dimension_invalide {
                return Err("une dimension de marquage est invalide".to_owned());
            }
        }
        for dessin in &self.dessins {
            if !dessin.largeur.is_finite() || dessin.largeur < 0.0 || dessin.largeur > 50.0 {
                return Err(format!(
                    "la largeur du dessin « {} » est invalide",
                    dessin.nom
                ));
            }
            dessin.octets()?;
        }
        let mut photos = HashSet::new();
        for vue in &self.vues {
            if !est_un_identifiant(&vue.photo) {
                return Err("une photo n'a pas d'identifiant valide".to_owned());
            }
            if !photos.insert(vue.photo.to_ascii_lowercase()) {
                return Err("deux vues de la même photo".to_owned());
            }
            if vue
                .amenagement
                .is_some_and(|r| r >= self.amenagements.len())
            {
                return Err("une vue désigne un aménagement qui manque".to_owned());
            }
            if vue.repere.sens != 1.0 && vue.repere.sens != -1.0 {
                return Err("le sens d'une vue n'est ni 1 ni −1".to_owned());
            }
            if !vue.saisie.objets.is_empty() {
                return Err("des objets sont hors de tout aménagement".to_owned());
            }
            if vue.cap.is_some_and(|cap| !cap.is_finite()) {
                return Err("un cap de vue est invalide".to_owned());
            }
            if vue
                .saisie
                .effacements
                .iter()
                .any(|e| !e.largeur.is_finite() || e.largeur <= 0.0 || e.largeur > 50.0)
            {
                return Err("une largeur d'effacement est invalide".to_owned());
            }
            let mut points = vue.reference.iter().chain(&vue.position);
            if points.any(|&p| !sur_le_globe(p)) {
                return Err("une position est hors du globe".to_owned());
            }
        }
        Ok(())
    }
}

/// Une simulation lue, ses dessins refaits.
pub struct SimulationGardee {
    pub(super) contenu: Contenu,
    /// Au rang de `contenu.dessins`.
    pub(super) dessins: Vec<DessinImporte>,
}

impl SimulationGardee {
    pub fn lire(texte: &str) -> Result<Self, String> {
        let contenu = Contenu::lire(texte)?;
        let dessins = contenu
            .dessins
            .iter()
            .map(DessinEcrit::dessiner)
            .collect::<Result<_, _>>()?;
        Ok(Self { contenu, dessins })
    }

    pub fn nombre_de_photos(&self) -> usize {
        self.contenu.vues.len()
    }

    pub fn contient(&self, photo: &str) -> bool {
        self.contenu.vues.iter().any(|vue| vue.photo == photo)
    }
}

impl Simulation {
    /// Rien de saisi sur cette photo.
    fn vierge(&self, etat: &EtatDeLaPhoto) -> bool {
        let amenagement = etat.amenagement.and_then(|id| self.amenagements.get(&id));
        let mut saisie = etat.saisie.clone();
        saisie.objets.clear();
        amenagement.is_none_or(|a| a.objets.is_empty())
            && saisie == Saisie::default()
            && etat.teintes == etat.teintes_de_depart
    }

    pub fn rien_a_garder(&self) -> bool {
        self.photos.values().all(|etat| self.vierge(etat))
    }

    /// Ce qui est à garder, dans un ordre qui ne dépend que de lui.
    pub(super) fn contenu(&self) -> Option<Contenu> {
        let photos: BTreeMap<&String, &EtatDeLaPhoto> = self
            .photos
            .iter()
            .filter(|(_, etat)| !self.vierge(etat))
            .collect();
        if photos.is_empty() {
            return None;
        }
        let mut amenagements = Vec::new();
        let mut rangs = BTreeMap::new();
        let vues = photos
            .into_iter()
            .map(|(photo, etat)| {
                let amenagement = etat.amenagement.and_then(|id| {
                    let amenagement = self.amenagements.get(&id)?;
                    Some(*rangs.entry(id).or_insert_with(|| {
                        amenagements.push(amenagement.clone());
                        amenagements.len() - 1
                    }))
                });
                let mut saisie = etat.saisie.clone();
                saisie.objets.clear();
                VueEcrite {
                    photo: photo.clone(),
                    amenagement,
                    repere: etat.repere,
                    origine_calculee: etat.origine_calculee,
                    saisie,
                    teintes: etat.teintes,
                    teintes_de_depart: etat.teintes_de_depart,
                    cadrage: etat.cadrage,
                    position: etat.position,
                    cap: etat.cap,
                    reference: etat.reference.iter().map(|&p| arrondie(p)).collect(),
                    ecart_au_bord_oppose: etat.ecart_au_bord_oppose,
                }
            })
            .collect();
        let dessins = self.dessins_utilises(&mut amenagements);
        Some(Contenu {
            format: FORMAT.to_owned(),
            version: VERSION,
            dessins,
            amenagements,
            vues,
        })
    }

    /// Les seuls dessins que portent les objets, dans l'ordre où ils les portent ; leurs rangs sont refaits.
    fn dessins_utilises(&self, amenagements: &mut [Amenagement]) -> Vec<DessinEcrit> {
        let mut utilises: Vec<u32> = Vec::new();
        for amenagement in amenagements {
            for rang in rangs_des_dessins(&mut amenagement.objets) {
                if self.importes.get(*rang as usize).is_none() {
                    continue;
                }
                let nouveau = utilises.iter().position(|r| r == rang).unwrap_or_else(|| {
                    utilises.push(*rang);
                    utilises.len() - 1
                });
                *rang = nouveau as u32;
            }
        }
        utilises
            .iter()
            .filter_map(|&rang| self.importes.get(rang as usize))
            .map(DessinEcrit::de)
            .collect()
    }

    /// Texte de la simulation ; `None` s'il n'y a rien à garder.
    pub fn a_garder(&self) -> Result<Option<String>, String> {
        let Some(contenu) = self.contenu() else {
            return Ok(None);
        };
        serde_json::to_string(&contenu)
            .map(Some)
            .map_err(|erreur| erreur.to_string())
    }
}

/// Un nombre infini s'écrit `null` et ne se relirait pas.
pub(super) fn verifier(texte: &str) -> Result<(), String> {
    Contenu::lire(texte).map(drop)
}

#[cfg(test)]
pub(crate) mod tests;
