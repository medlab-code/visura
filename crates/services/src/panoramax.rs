// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Photos Panoramax (API STAC de l'instance « méta-catalogue ») : fiche d'une photo, photo la plus proche d'un point,
//! tuiles vectorielles du filaire et octets d'une image.
//!
//! Beaucoup de champs peuvent manquer d'une photo à l'autre : l'analyse lit le JSON champ par champ, sans jamais
//! échouer sur un champ absent ou d'un type inattendu. Seuls l'identifiant, la position et l'image SD sont requis.

use std::time::Duration;

use geo::geodesie::{EmpriseWgs84, LonLat};
use serde_json::Value;

use crate::cache;
use crate::mvt::{CoucheMvt, decoder_tuile_mvt};
use crate::reponse;
use crate::{ClientWeb, attente_apres_429, encoder_pour_adresse};

pub const URL_API: &str = "https://api.panoramax.xyz/api";
/// Site de l'instance Panoramax de l'IGN, utilisée par défaut dans Visura.
pub const SITE_IGN: &str = "https://panoramax.ign.fr";
/// Nombre de photos demandées à la recherche par emprise.
const PHOTOS_PAR_RECHERCHE: usize = 50;
/// Photos demandées à l'API quand on ne garde que celles d'un compte, tri fait après la réponse.
const LIMITE_AVANT_TRI: usize = 500;
/// Reprises d'une requête après une panne passagère (erreur réseau ou réponse 5xx).
const REPRISES: usize = 2;
const PAUSE_ENTRE_REPRISES: Duration = Duration::from_millis(300);
/// Écart minimal entre deux requêtes de l'API (recherches, tuiles) ; valeur de départ, à ajuster à l'essai.
const ECART_API: Duration = Duration::from_millis(150);
/// Nombre d'essais d'une requête refusée par « 429 », comptés à part des reprises sur erreur 5xx.
const TENTATIVES_429: usize = 4;
const METRES_PAR_DEGRE: f64 = 111_320.0;
/// Côté (en degrés) de la maille sur laquelle la bbox de recherche est quantifiée : deux recherches proches
/// partagent la même adresse.
const MAILLE_BBOX: f64 = 0.001;
/// Fraîcheur d'une réponse de recherche sur le disque : 5 minutes.
const FRAICHEUR_RECHERCHE: Duration = Duration::from_secs(5 * 60);
/// Champ de vision à partir duquel une photo est équirectangulaire (360°).
const CHAMP_PANORAMIQUE_DEG: f64 = 359.0;

/// Projection de l'image d'une photo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Projection {
    /// Photo à 360° : l'image couvre toute la sphère (largeur = 360°, hauteur = 180°).
    Equirectangulaire,
    /// Photo classique ; le champ horizontal, en degrés, peut être inconnu.
    Plane { champ_horizontal: Option<f64> },
}

/// Découpage de l'image HD d'une photo à 360° en tuiles.
#[derive(Clone, Debug, PartialEq)]
pub struct GrilleTuiles {
    /// Gabarit d'adresse, avec `{TileCol}` et `{TileRow}`.
    pub gabarit: String,
    pub largeur_tuile: u32,
    pub hauteur_tuile: u32,
    pub colonnes: u32,
    pub lignes: u32,
}

impl GrilleTuiles {
    /// Vrai si le nombre de tuiles et les dimensions de l'image tiennent dans un `u32` : la suite les multiplie.
    fn produits_representables(&self) -> bool {
        self.colonnes.checked_mul(self.lignes).is_some()
            && self.colonnes.checked_mul(self.largeur_tuile).is_some()
            && self.lignes.checked_mul(self.hauteur_tuile).is_some()
    }

    pub fn url(&self, colonne: u32, ligne: u32) -> String {
        self.gabarit
            .replace("{TileCol}", &colonne.to_string())
            .replace("{TileRow}", &ligne.to_string())
    }
}

/// Photo voisine dans la séquence.
#[derive(Clone, Debug, PartialEq)]
pub struct Voisine {
    pub id: String,
    pub position: LonLat,
}

/// Fiche d'une photo.
#[derive(Clone, Debug, PartialEq)]
pub struct Photo {
    /// Identifiant entier (UUID).
    pub id: String,
    pub sequence: Option<String>,
    pub position: LonLat,
    /// Cap du centre de l'image, en degrés depuis le nord vers l'est.
    pub cap: Option<f64>,
    /// Date de prise de vue, au format ISO 8601 de l'API.
    pub date: Option<String>,
    pub producteur: Option<String>,
    /// Identifiant (UUID) du compte producteur, tiré de `providers[].id` ; `None` si la fiche n'en donne pas.
    pub compte: Option<String>,
    /// Identifiants de tous les `providers` de la fiche (à la racine ou dans `properties`), vide s'il n'y en a pas.
    pub fournisseurs: Vec<String>,
    pub appareil: Option<String>,
    /// Précision horizontale du GPS, en mètres.
    pub precision_horizontale: Option<f64>,
    /// Cap au centième de degré (EXIF `GPSImgDirection`), seulement s'il concorde avec `view:azimuth`, que l'API arrondit
    /// au degré (`metadata.precise_heading` du Python). `None` : cap non précis.
    pub cap_precis: Option<f64>,
    /// Précision horizontale déclarée par l'appareil (EXIF `GPSHPositioningError`, m, positive).
    pub precision_declaree: Option<f64>,
    /// Position corrigée par un GPS différentiel (EXIF `GPSDifferential` = 1) : DGPS ou RTK, précision à vérifier.
    pub correction_differentielle: bool,
    /// Altitude GPS ellipsoïdale de la caméra (m, EXIF `GPSAltitude`, négative si `GPSAltitudeRef` vaut 1).
    pub altitude_ellipsoidale: Option<f64>,
    pub licence: Option<String>,
    pub projection: Projection,
    /// Dimensions de l'image HD (largeur, hauteur), si l'API les donne.
    pub dimensions: Option<(u32, u32)>,
    pub url_sd: String,
    pub url_hd: Option<String>,
    /// Vignette (asset `thumb`, 500 px de large), si la fiche en donne une.
    pub url_vignette: Option<String>,
    pub grille: Option<GrilleTuiles>,
    pub precedente: Option<Voisine>,
    pub suivante: Option<Voisine>,
    /// Rang de la photo dans sa séquence (à partir de 1), si la fiche le donne.
    pub rang: Option<u32>,
    /// Site de l'instance où la photo est publiée (sans `/api` ni `/` final), si la fiche le donne.
    pub site: Option<String>,
}

impl Photo {
    /// Cap à utiliser pour une mesure : le cap précis, sinon celui de l'API.
    pub fn cap_de_mesure(&self) -> Option<f64> {
        self.cap_precis.or(self.cap)
    }
}

fn texte(valeur: &Value, chemin: &[&str]) -> Option<String> {
    let mut courant = valeur;
    for cle in chemin {
        courant = courant.get(cle)?;
    }
    courant
        .as_str()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
}

fn nombre(valeur: &Value, chemin: &[&str]) -> Option<f64> {
    let mut courant = valeur;
    for cle in chemin {
        courant = courant.get(cle)?;
    }
    courant.as_f64().filter(|n| n.is_finite())
}

/// Entier strictement positif, lu d'un nombre JSON (entier ou flottant : `720.0`).
fn entier_positif(valeur: &Value, chemin: &[&str]) -> Option<u32> {
    let n = nombre(valeur, chemin)?;
    (n >= 1.0 && n <= f64::from(u32::MAX) && n.fract() == 0.0).then_some(n as u32)
}

/// Balise EXIF de la fiche (`properties.exif`), si elle est présente et non nulle.
fn balise_exif<'a>(proprietes: &'a Value, nom: &str) -> Option<&'a Value> {
    proprietes.get("exif")?.get(nom).filter(|v| !v.is_null())
}

/// Nombre d'un texte « a/b » ou « a » (`float(num) / float(den or 1)` du Python) ; `None` si le texte n'est pas un
/// nombre, si le dénominateur est nul ou si le résultat n'est pas fini.
fn rationnel(texte: &str) -> Option<f64> {
    let (numerateur, denominateur) = texte.split_once('/').unwrap_or((texte, ""));
    let denominateur = match denominateur {
        "" => 1.0,
        d => d.trim().parse::<f64>().ok()?,
    };
    let valeur = numerateur.trim().parse::<f64>().ok()? / denominateur;
    valeur.is_finite().then_some(valeur)
}

/// Valeur numérique d'une balise EXIF : rationnel « a/b » (texte) ou nombre (`metadata._exif_number`).
fn nombre_exif(proprietes: &Value, nom: &str) -> Option<f64> {
    match balise_exif(proprietes, nom)? {
        Value::String(t) => rationnel(t),
        Value::Number(n) => rationnel(&n.to_string()),
        _ => None,
    }
}

/// Cap arrondi de l'API (`metadata.item_heading`) : `view:azimuth`, sinon `heading`, nombre ou texte numérique.
fn cap_arrondi(proprietes: &Value) -> Option<f64> {
    ["view:azimuth", "heading"]
        .iter()
        .find_map(|cle| match proprietes.get(cle)? {
            Value::Number(n) => n.as_f64(),
            Value::String(t) => t.trim().parse().ok(),
            _ => None,
        })
}

/// Cap au centième de degré de l'EXIF (`GPSImgDirection`), retenu s'il concorde à moins de 1° avec le cap arrondi de
/// l'API : même mesure, non arrondie (`metadata.precise_heading`). Une valeur nulle ou vide est ignorée, comme dans le
/// Python.
fn cap_exif_precis(proprietes: &Value) -> Option<f64> {
    let arrondi = cap_arrondi(proprietes)?;
    let brut = balise_exif(proprietes, "Exif.GPSInfo.GPSImgDirection")?;
    let vide = match brut {
        Value::Bool(b) => !b,
        Value::Number(n) => n.as_f64() == Some(0.0),
        Value::String(t) => t.is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
        Value::Null => true,
    };
    if vide {
        return None;
    }
    let valeur = nombre_exif(proprietes, "Exif.GPSInfo.GPSImgDirection")?;
    let ecart = (valeur - arrondi + 540.0).rem_euclid(360.0) - 180.0;
    (ecart.abs() < 1.0).then(|| valeur.rem_euclid(360.0))
}

/// Altitude ellipsoïdale de la caméra, négative si `GPSAltitudeRef` vaut 1 (`metadata.item_altitude`).
fn altitude_exif(proprietes: &Value) -> Option<f64> {
    let altitude = nombre_exif(proprietes, "Exif.GPSInfo.GPSAltitude")?;
    let sous_le_niveau_de_la_mer =
        nombre_exif(proprietes, "Exif.GPSInfo.GPSAltitudeRef") == Some(1.0);
    Some(if sous_le_niveau_de_la_mer {
        -altitude
    } else {
        altitude
    })
}

fn position(geometrie: &Value) -> Option<LonLat> {
    let coordonnees = geometrie.get("coordinates")?.as_array()?;
    let lon = coordonnees.first()?.as_f64()?;
    let lat = coordonnees.get(1)?.as_f64()?;
    (lon.is_finite() && lat.is_finite()).then_some(LonLat { lon, lat })
}

fn voisine(fiche: &Value, relation: &str) -> Option<Voisine> {
    let lien = fiche
        .get("links")?
        .as_array()?
        .iter()
        .find(|lien| lien.get("rel").and_then(Value::as_str) == Some(relation))?;
    Some(Voisine {
        id: texte(lien, &["id"])?,
        position: position(lien.get("geometry")?)?,
    })
}

fn grille(fiche: &Value) -> Option<GrilleTuiles> {
    let gabarit = texte(fiche, &["asset_templates", "tiles", "href"])?;
    let matrice = fiche
        .get("properties")?
        .get("tiles:tile_matrix_sets")?
        .get("geovisio")?
        .get("tileMatrix")?
        .get(0)?;
    let grille = GrilleTuiles {
        gabarit,
        largeur_tuile: entier_positif(matrice, &["tileWidth"])?,
        hauteur_tuile: entier_positif(matrice, &["tileHeight"])?,
        colonnes: entier_positif(matrice, &["matrixWidth"])?,
        lignes: entier_positif(matrice, &["matrixHeight"])?,
    };
    grille.produits_representables().then_some(grille)
}

fn appareil(proprietes: &Value) -> Option<String> {
    let fabricant = texte(
        proprietes,
        &["pers:interior_orientation", "camera_manufacturer"],
    );
    let modele = texte(proprietes, &["pers:interior_orientation", "camera_model"]);
    match (fabricant, modele) {
        (Some(f), Some(m)) if m.to_lowercase().starts_with(&f.to_lowercase()) => Some(m),
        (Some(f), Some(m)) => Some(format!("{f} {m}")),
        (f, m) => f.or(m),
    }
}

fn producteur(fiche: &Value) -> Option<String> {
    texte(fiche, &["properties", "geovisio:producer"]).or_else(|| {
        fiche
            .get("providers")?
            .as_array()?
            .iter()
            .find_map(|fournisseur| texte(fournisseur, &["name"]))
    })
}

/// Site de l'instance où la photo est publiée : le lien `via` d'une fiche du méta-catalogue, sinon la racine (`root`) de
/// l'API qui a donné la fiche.
fn site_d_origine(fiche: &Value) -> Option<String> {
    let liens = fiche.get("links")?.as_array()?;
    let lien = |rel: &str| {
        liens
            .iter()
            .find(|lien| texte(lien, &["rel"]).as_deref() == Some(rel))
            .and_then(|lien| texte(lien, &["href"]))
    };
    let adresse = lien("via").or_else(|| lien("root"))?;
    Some(ApiPanoramax::depuis_site(Some(&adresse)).site().to_owned())
}

/// Identifiant du compte producteur : le premier `providers[].id` de la fiche.
fn compte(fiche: &Value) -> Option<String> {
    fiche
        .get("providers")?
        .as_array()?
        .iter()
        .find_map(|fournisseur| texte(fournisseur, &["id"]))
}

/// Identifiants des fournisseurs de la fiche : `providers` à la racine, sinon dans `properties` (comme `providers_of` de
/// `py/web_profils.py` du site).
fn fournisseurs(fiche: &Value) -> Vec<String> {
    let liste = fiche
        .get("providers")
        .and_then(Value::as_array)
        .or_else(|| fiche.get("properties")?.get("providers")?.as_array());
    liste
        .map(|fournisseurs| {
            fournisseurs
                .iter()
                .filter_map(|fournisseur| texte(fournisseur, &["id"]))
                .collect()
        })
        .unwrap_or_default()
}

/// Dimensions de l'image : celles de la grille de tuiles, sinon celles du capteur.
fn dimensions(proprietes: &Value, grille: Option<&GrilleTuiles>) -> Option<(u32, u32)> {
    if let Some(g) = grille {
        return Some((g.colonnes * g.largeur_tuile, g.lignes * g.hauteur_tuile));
    }
    let capteur = proprietes
        .get("pers:interior_orientation")?
        .get("sensor_array_dimensions")?
        .as_array()?;
    let [largeur, hauteur] = [capteur.first()?, capteur.get(1)?].map(|v| v.as_f64().unwrap_or(0.0));
    let representable = |cote: f64| (1.0..=f64::from(u32::MAX)).contains(&cote);
    (representable(largeur) && representable(hauteur)).then_some((largeur as u32, hauteur as u32))
}

/// Analyse la fiche d'une photo (un élément `features` de l'API).
pub fn parser_photo(fiche: &Value) -> Result<Photo, String> {
    let id = texte(fiche, &["id"]).ok_or("photo sans identifiant")?;
    // Il entre dans des adresses et dans des noms de fichiers.
    if !identifiant_valide(&id) {
        return Err(format!("identifiant de photo invalide : {id}"));
    }
    let position = fiche
        .get("geometry")
        .and_then(position)
        .ok_or_else(|| format!("photo {id} sans position"))?;
    let url_sd =
        texte(fiche, &["assets", "sd", "href"]).ok_or_else(|| format!("photo {id} sans image"))?;
    let proprietes = fiche.get("properties").unwrap_or(&Value::Null);
    let grille = grille(fiche);
    let champ = nombre(proprietes, &["pers:interior_orientation", "field_of_view"]);
    let projection = if grille.is_some() || champ.is_some_and(|c| c >= CHAMP_PANORAMIQUE_DEG) {
        Projection::Equirectangulaire
    } else {
        Projection::Plane {
            champ_horizontal: champ.filter(|&c| c > 0.0 && c < 180.0),
        }
    };
    Ok(Photo {
        sequence: texte(fiche, &["collection"]),
        position,
        cap: nombre(proprietes, &["view:azimuth"]),
        date: texte(proprietes, &["datetimetz"]).or_else(|| texte(proprietes, &["datetime"])),
        producteur: producteur(fiche),
        compte: compte(fiche),
        fournisseurs: fournisseurs(fiche),
        appareil: appareil(proprietes),
        precision_horizontale: nombre(proprietes, &["quality:horizontal_accuracy"]),
        cap_precis: cap_exif_precis(proprietes),
        precision_declaree: nombre_exif(proprietes, "Exif.GPSInfo.GPSHPositioningError")
            .filter(|&p| p > 0.0),
        correction_differentielle: nombre_exif(proprietes, "Exif.GPSInfo.GPSDifferential")
            == Some(1.0),
        altitude_ellipsoidale: altitude_exif(proprietes),
        licence: texte(proprietes, &["license"]),
        projection,
        dimensions: dimensions(proprietes, grille.as_ref()),
        url_sd,
        url_hd: texte(fiche, &["assets", "hd", "href"]),
        url_vignette: texte(fiche, &["assets", "thumb", "href"]),
        precedente: voisine(fiche, "prev"),
        suivante: voisine(fiche, "next"),
        rang: entier_positif(proprietes, &["geovisio:rank_in_collection"]),
        site: site_d_origine(fiche),
        grille,
        id,
    })
}

/// Les instances rendent la première fiche d'une page sans sa précédente : quand la page suit `depart`, c'est lui.
fn relier_a_la_precedente(photos: &mut [Photo], depart: &Photo) {
    if let Some(premiere) = photos.first_mut()
        && premiere.precedente.is_none()
        && depart
            .suivante
            .as_ref()
            .is_some_and(|v| v.id == premiere.id)
    {
        premiere.precedente = Some(Voisine {
            id: depart.id.clone(),
            position: depart.position,
        });
    }
}

/// Retire la première fiche d'une page si sa précédente manque alors qu'elle n'est pas la première de la séquence : gardée,
/// elle ferait croire au début de la séquence.
fn retirer_le_faux_debut(photos: &mut Vec<Photo>) {
    if photos
        .first()
        .is_some_and(|p| p.precedente.is_none() && p.rang != Some(1))
    {
        photos.remove(0);
    }
}

/// Lien qui ouvre une photo dans le méta-catalogue, quelle que soit son instance.
pub fn lien_photo(id: &str) -> String {
    let site = URL_API.trim_end_matches("/api");
    format!("{site}/#focus=pic&pic={id}")
}

/// Premier identifiant de photo dans le texte : un UUID (8-4-4-4-12 caractères hexadécimaux), en minuscules.
/// Accepte un identifiant collé seul ou un lien Panoramax qui le contient (privilégie `pic=` ou `/items/`).
pub fn identifiant_photo(texte: &str) -> Option<String> {
    let minuscules = texte.to_lowercase();
    let octets = minuscules.as_bytes();
    for marqueur in ["pic=", "/items/"] {
        let mut depart = 0;
        while let Some(pos) = minuscules[depart..].find(marqueur) {
            let debut = depart + pos + marqueur.len();
            if debut + 36 <= octets.len() && est_un_identifiant_borne(octets, debut) {
                return Some(minuscules[debut..debut + 36].to_owned());
            }
            depart = debut;
        }
    }
    (0..octets.len().saturating_sub(35))
        .find(|&debut| est_un_identifiant_borne(octets, debut))
        .map(|debut| minuscules[debut..debut + 36].to_owned())
}

fn est_un_identifiant_borne(octets: &[u8], debut: usize) -> bool {
    let avant_hex = debut > 0 && octets[debut - 1].is_ascii_hexdigit();
    let apres_hex = debut + 36 < octets.len() && octets[debut + 36].is_ascii_hexdigit();
    !avant_hex && !apres_hex && est_un_identifiant(&octets[debut..debut + 36])
}

fn est_un_identifiant(octets: &[u8]) -> bool {
    for (position, &octet) in octets.iter().enumerate() {
        if matches!(position, 8 | 13 | 18 | 23) {
            if octet != b'-' {
                return false;
            }
        } else if !octet.is_ascii_hexdigit() {
            return false;
        }
    }
    true
}

/// Photos d'une réponse `/search`, dans l'ordre ; une fiche inutilisable est ignorée.
pub fn parser_recherche(json: &str) -> Result<Vec<Photo>, String> {
    let valeur: Value =
        serde_json::from_str(json).map_err(|e| format!("réponse Panoramax illisible : {e}"))?;
    let fiches = valeur
        .get("features")
        .and_then(Value::as_array)
        .ok_or("réponse Panoramax sans photos")?;
    Ok(fiches.iter().filter_map(|f| parser_photo(f).ok()).collect())
}

/// Mois et année (`juin 2025`, mois en minuscules) d'une date ISO 8601 ; la date reçue est rendue telle quelle si elle
/// n'a pas la forme attendue.
pub fn mois_annee(iso: &str) -> String {
    const MOIS: [&str; 12] = [
        "janvier",
        "février",
        "mars",
        "avril",
        "mai",
        "juin",
        "juillet",
        "août",
        "septembre",
        "octobre",
        "novembre",
        "décembre",
    ];
    let chiffres = |debut: usize, fin: usize| {
        iso.get(debut..fin)
            .filter(|t| t.bytes().all(|c| c.is_ascii_digit()))
    };
    let mois = chiffres(5, 7)
        .and_then(|m| m.parse::<usize>().ok())
        .and_then(|m| MOIS.get(m.checked_sub(1)?));
    match (chiffres(0, 4), mois) {
        (Some(annee), Some(mois)) => format!("{mois} {annee}"),
        _ => iso.to_owned(),
    }
}

/// Distance approchée, en mètres, entre deux points proches.
pub fn distance_m(a: LonLat, b: LonLat) -> f64 {
    let dx = (b.lon - a.lon) * a.lat.to_radians().cos();
    let dy = b.lat - a.lat;
    dx.hypot(dy) * METRES_PAR_DEGRE
}

/// Instance Panoramax connue du méta-catalogue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Instance {
    /// Nom affiché par l'instance (« IGN »), sinon son nom court dans le méta-catalogue (« ign »).
    pub nom: String,
    pub url: String,
}

/// Séquence résolue depuis un identifiant de séquence ou de photo, avec son emprise si l'API la fournit.
#[derive(Clone, Debug, PartialEq)]
pub struct SequenceResolue {
    pub id: String,
    pub emprise: Option<EmpriseWgs84>,
}

/// Adresse d'une instance Panoramax (API STAC). Par défaut, le méta-catalogue (`URL_API`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApiPanoramax {
    base: String,
}

impl Default for ApiPanoramax {
    fn default() -> Self {
        Self::meta()
    }
}

impl ApiPanoramax {
    /// Instance « méta-catalogue » (`https://api.panoramax.xyz/api`).
    pub fn meta() -> Self {
        Self {
            base: URL_API.to_owned(),
        }
    }

    /// Construit l'API depuis l'adresse d'un site (ex. `https://panoramax.ign.fr`). `None` ou chaîne vide donne le
    /// méta-catalogue. Un éventuel suffixe `/api` ou `/` final est normalisé.
    pub fn depuis_site(site: Option<&str>) -> Self {
        let Some(site) = site else {
            return Self::meta();
        };
        let mut nettoye = site.trim().trim_end_matches('/');
        if let Some(sans_api) = nettoye.strip_suffix("/api") {
            nettoye = sans_api.trim_end_matches('/');
        }
        if nettoye.is_empty() {
            Self::meta()
        } else {
            Self {
                base: format!("{nettoye}/api"),
            }
        }
    }

    /// Adresse de base de l'API (avec `/api`).
    pub fn base(&self) -> &str {
        &self.base
    }

    /// Adresse du site de l'instance (sans `/api`).
    pub fn site(&self) -> &str {
        self.base.trim_end_matches("/api")
    }

    /// Photos d'un carré de `rayon_m` mètres de demi-côté autour de `centre`, au plus `limite`, éventuellement d'une
    /// seule séquence (UUID entier).
    pub fn photos_autour(
        &self,
        client: &ClientWeb,
        centre: LonLat,
        rayon_m: f64,
        sequence: Option<&str>,
        limite: usize,
    ) -> Result<Vec<Photo>, String> {
        if let Some(sequence) = sequence
            && !identifiant_valide(sequence)
        {
            return Err(format!("identifiant de séquence invalide : {sequence}"));
        }
        let url = url_recherche_sur(&self.base, centre, rayon_m, sequence, limite);
        let mut photos = parser_recherche(&json_recherche(client, &url)?)?;
        // Une réponse plus grande en cache peut servir une demande plus petite : la liste étant ordonnée, la
        // tronquer redonne exactement ce que le serveur aurait répondu avec ce limit.
        photos.truncate(limite);
        Ok(photos)
    }

    /// Photo d'identifiant `id` (UUID entier) ; erreur si elle n'existe pas.
    pub fn photo_par_id(&self, client: &ClientWeb, id: &str) -> Result<Photo, String> {
        if !identifiant_valide(id) {
            return Err(format!("identifiant de photo invalide : {id}"));
        }
        let url = format!("{}/search?ids={id}", self.base);
        parser_recherche(&json_recherche(client, &url)?)?
            .into_iter()
            .next()
            .ok_or_else(|| format!("photo {id} introuvable"))
    }

    /// Fiches des `limite` photos qui suivent `depart` dans sa séquence, dans l'ordre de la prise de vue : un seul appel
    /// pour les voisines suivantes. Vide si la fiche de `depart` ne permet pas de les demander.
    pub fn photos_suivantes_de_la_sequence(
        &self,
        client: &ClientWeb,
        depart: &Photo,
        limite: usize,
    ) -> Result<Vec<Photo>, String> {
        if let Some(sequence) = &depart.sequence
            && !identifiant_valide(sequence)
        {
            return Err(format!("identifiant de séquence invalide : {sequence}"));
        }
        let Some(url) = self.url_photos_suivantes(depart, limite) else {
            return Ok(Vec::new());
        };
        let mut photos = parser_recherche(&json(client, &url)?)?;
        relier_a_la_precedente(&mut photos, depart);
        Ok(photos)
    }

    /// Vrai si [`Self::photos_precedentes_de_la_sequence`] peut rendre des photos pour `depart`.
    pub fn rend_les_precedentes(&self, depart: &Photo) -> bool {
        self.url_photos_precedentes(depart, 1).is_some()
    }

    /// API qui rend les photos d'après leur rang : cette instance ou, le méta-catalogue ne lisant pas le rang, l'instance
    /// d'origine de `depart` (mêmes identifiants, rangs et images).
    fn api_par_rang(&self, depart: &Photo) -> Option<Self> {
        let api = if self.base == URL_API {
            Self::depuis_site(depart.site.as_deref())
        } else {
            self.clone()
        };
        (api.base != URL_API).then_some(api)
    }

    /// Fiches des photos qui précèdent `depart` dans sa séquence, `limite` au plus, dans l'ordre de la prise de vue. Vide
    /// si la fiche de `depart` ne permet pas de les demander.
    pub fn photos_precedentes_de_la_sequence(
        &self,
        client: &ClientWeb,
        depart: &Photo,
        limite: usize,
    ) -> Result<Vec<Photo>, String> {
        let Some(url) = self.url_photos_precedentes(depart, limite) else {
            return Ok(Vec::new());
        };
        let mut photos = parser_recherche(&json(client, &url)?)?;
        retirer_le_faux_debut(&mut photos);
        Ok(photos)
    }

    /// Adresse des `limite` photos qui précèdent `depart` (moins au début de la séquence).
    fn url_photos_precedentes(&self, depart: &Photo, limite: usize) -> Option<String> {
        let sequence = depart
            .sequence
            .as_deref()
            .filter(|s| identifiant_valide(s))?;
        let avant = depart.rang?.checked_sub(1).filter(|&n| n > 0)? as usize;
        let nombre = avant.min(limite);
        let api = self.api_par_rang(depart)?;
        Some(format!(
            "{}/collections/{sequence}/items?limit={nombre}&startAfterRank={}",
            api.base,
            avant - nombre
        ))
    }

    /// Adresse des `limite` photos qui suivent `depart` dans sa séquence. Le méta-catalogue et les instances ne lisent pas
    /// le même paramètre, et chacun ignore celui de l'autre : il rend alors le début de la séquence, sans erreur.
    fn url_photos_suivantes(&self, depart: &Photo, limite: usize) -> Option<String> {
        let sequence = depart.sequence.as_deref()?;
        let suite = if self.base == URL_API {
            // Même forme que le lien `next` rendu par le méta-catalogue.
            let apres = depart.date.as_deref()?;
            format!("page={}", encoder_pour_adresse(&format!("ts>'{apres}'")))
        } else {
            format!("startAfterRank={}", depart.rang?)
        };
        Some(format!(
            "{}/collections/{sequence}/items?limit={limite}&{suite}",
            self.base
        ))
    }

    /// Couches « sequences » (lignes) et « pictures » (points) de la tuile vectorielle du filaire ; vide si la tuile
    /// n'a rien.
    pub fn tuile_filaire(
        &self,
        client: &ClientWeb,
        z: u8,
        x: u32,
        y: u32,
    ) -> Result<Vec<CoucheMvt>, String> {
        let url = format!("{}/map/{z}/{x}/{y}.mvt", self.base);
        Ok(obtenir(client, &url, File::Filaire)?
            .map(|octets| decoder_tuile_mvt(&octets, z, x, y, &["sequences", "pictures"]))
            .unwrap_or_default())
    }

    /// Résout un identifiant de séquence ou de photo (dans ce cas, lit sa séquence dans sa fiche STAC), et renvoie
    /// l'emprise de la séquence si l'API la fournit.
    pub fn resoudre_sequence(
        &self,
        client: &ClientWeb,
        id: &str,
    ) -> Result<SequenceResolue, String> {
        if !identifiant_valide(id) {
            return Err(format!("identifiant de séquence invalide : {id}"));
        }
        let url_collection = format!("{}/collections/{id}", self.base);
        if let Some(octets) = obtenir(client, &url_collection, File::Fiches)? {
            let emprise = parser_emprise_collection(&octets);
            return Ok(SequenceResolue {
                id: id.to_owned(),
                emprise,
            });
        }
        // Peut-être l'identifiant d'une photo : sa fiche donne la séquence (`collection`).
        let photo = self
            .photo_par_id(client, id)
            .map_err(|_| "Séquence introuvable sur l'instance choisie.".to_owned())?;
        let Some(sequence) = photo.sequence else {
            return Err("Séquence introuvable sur l'instance choisie.".to_owned());
        };
        let url_sequence = format!("{}/collections/{sequence}", self.base);
        let emprise = obtenir(client, &url_sequence, File::Fiches)?
            .and_then(|octets| parser_emprise_collection(&octets));
        Ok(SequenceResolue {
            id: sequence,
            emprise,
        })
    }
}

/// Liste les instances Panoramax connues du méta-catalogue, triées par nom.
pub fn lister_instances(client: &ClientWeb) -> Result<Vec<Instance>, String> {
    let url = format!("{URL_API}/instances");
    let texte = json(client, &url)?;
    parser_instances(&texte)
}

fn parser_instances(json: &str) -> Result<Vec<Instance>, String> {
    let racine: Value = serde_json::from_str(json)
        .map_err(|erreur| format!("réponse instances illisible : {erreur}"))?;
    let mut instances: Vec<Instance> = racine
        .get("instances")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entree| {
            let url = entree
                .get("url")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())?;
            let nom = texte(entree, &["configuration", "name", "label"])
                .or_else(|| texte(entree, &["name"]))
                .unwrap_or_else(|| url.to_owned());
            Some(Instance {
                nom,
                url: url.to_owned(),
            })
        })
        .collect();
    instances.sort_by_key(|a| a.nom.to_lowercase());
    Ok(instances)
}

fn parser_emprise_collection(octets: &[u8]) -> Option<EmpriseWgs84> {
    let racine: Value = serde_json::from_slice(octets).ok()?;
    let bbox = racine
        .get("extent")?
        .get("spatial")?
        .get("bbox")?
        .as_array()?
        .first()?
        .as_array()?;
    if bbox.len() < 4 {
        return None;
    }
    Some(EmpriseWgs84 {
        lon_min: bbox[0].as_f64()?,
        lat_min: bbox[1].as_f64()?,
        lon_max: bbox[2].as_f64()?,
        lat_max: bbox[3].as_f64()?,
    })
}

/// File d'attente d'une requête. Chacune a sa cadence et ses refus « 429 » : une photo à ouvrir n'attend ni les tuiles de
/// la carte, ni l'inverse.
#[derive(Clone, Copy)]
enum File {
    /// Fiches et recherches de l'API, espacées de [`ECART_API`].
    Fiches,
    /// Tuiles du filaire, espacées de [`ECART_API`] entre elles.
    Filaire,
    /// Images, sans écart entre elles.
    Images,
}

impl File {
    fn attendre(self, client: &ClientWeb) {
        match self {
            Self::Fiches => client.cadencer_panoramax(ECART_API),
            Self::Filaire => client.cadencer_filaire(ECART_API),
            Self::Images => client.cadencer_image(),
        }
    }

    fn repousser(self, client: &ClientWeb, delai: Duration) {
        match self {
            Self::Fiches => client.repousser_panoramax(delai),
            Self::Filaire => client.repousser_filaire(delai),
            Self::Images => client.repousser_image(delai),
        }
    }
}

/// Réponse d'une adresse : `None` pour « pas de contenu » ou « introuvable » (tuile vide). Un serveur trop lent n'est pas
/// relancé : l'attente serait doublée pour rien.
fn obtenir(client: &ClientWeb, url: &str, file: File) -> Result<Option<Vec<u8>>, String> {
    let mut derniere_erreur = String::new();
    let mut essais_429 = 0;
    let mut essai = 0;
    while essai <= REPRISES {
        if essai > 0 {
            std::thread::sleep(PAUSE_ENTRE_REPRISES);
        }
        essai += 1;
        file.attendre(client);
        match client.http().get(url).send() {
            Ok(reponse) if reponse.status().as_u16() == 429 => {
                essais_429 += 1;
                if essais_429 >= TENTATIVES_429 {
                    return Err(
                        "Panoramax limite le nombre de requêtes : réessayez dans quelques secondes."
                            .to_owned(),
                    );
                }
                file.repousser(client, attente_apres_429(&reponse));
                essai -= 1; // un 429 ne consomme pas les reprises sur erreur serveur
            }
            Ok(reponse) if reponse.status().is_success() && reponse.status().as_u16() != 204 => {
                match reponse::octets(reponse) {
                    Ok(octets) => return Ok(Some(octets)),
                    Err(erreur) => derniere_erreur = format!("lecture interrompue : {erreur}"),
                }
            }
            Ok(reponse) if matches!(reponse.status().as_u16(), 204 | 404) => return Ok(None),
            Ok(reponse) if reponse.status().is_server_error() => {
                derniere_erreur = format!("Panoramax a répondu HTTP {}", reponse.status());
            }
            Ok(reponse) => {
                return Err(format!("Panoramax a répondu HTTP {}", reponse.status()));
            }
            Err(erreur) if erreur.is_timeout() => {
                return Err(
                    "Le serveur Panoramax ne répond pas pour le moment : réessayez plus tard."
                        .to_owned(),
                );
            }
            Err(erreur) => derniere_erreur = format!("Panoramax est injoignable : {erreur}"),
        }
    }
    Err(derniere_erreur)
}

fn json(client: &ClientWeb, url: &str) -> Result<String, String> {
    let octets = obtenir(client, url, File::Fiches)?.ok_or("Panoramax n'a rien répondu")?;
    String::from_utf8(octets).map_err(|_| "réponse Panoramax illisible".to_owned())
}

/// Réponse JSON d'une recherche `/search` : lue sur le disque si une entrée fraîche s'y trouve et qu'elle a été
/// demandée avec au moins ce `limit`, sinon demandée et écrite en cache. La clé ignore le `limit` : deux recherches
/// de la même zone partagent la même entrée ; une demande plus petite se sert de la plus grande réponse en cache
/// (la réponse de l'API est ordonnée, `limit` n'étant qu'un préfixe, donc la tronquer suffit).
fn json_recherche(client: &ClientWeb, url: &str) -> Result<String, String> {
    let (url_cle, limite) = separer_limite(url);
    let cle = cle_de_cache_recherche(&url_cle);
    if let Some(racine) = client.cache()
        && let Some(contenu) = cache::lire_si_frais(racine, "recherches", &cle, FRAICHEUR_RECHERCHE)
        && let Some((stockees, reponse)) = separer_reponse_cache(&contenu)
        && limite.is_none_or(|demandees| stockees >= demandees)
    {
        return Ok(reponse);
    }
    let reponse = json(client, url)?;
    if let Some(racine) = client.cache() {
        cache::ecrire_si_place(
            racine,
            "recherches",
            &cle,
            &entree_de_cache(limite, &reponse),
        );
    }
    Ok(reponse)
}

/// Entrée de cache d'une recherche : le limit demandé en première ligne, puis la réponse JSON. Une recherche sans
/// limit (par identifiants) se range sous [`usize::MAX`] : elle sert toute demande.
fn entree_de_cache(limite: Option<usize>, reponse: &str) -> String {
    format!("{}\n{}", limite.unwrap_or(usize::MAX), reponse)
}

/// Détache le `limit` d'une adresse de recherche : `(adresse sans ce limit, limit demandé)`. Les recherches par `ids`
/// ne portent pas de limit : `(adresse intacte, None)`.
fn separer_limite(url: &str) -> (String, Option<usize>) {
    let Some((avant, apres)) = url.split_once("&limit=") else {
        return (url.to_owned(), None);
    };
    let (valeur, reste) = match apres.find('&') {
        Some(position) => apres.split_at(position),
        None => (apres, ""),
    };
    let Ok(demandees) = valeur.parse::<usize>() else {
        return (url.to_owned(), None);
    };
    (format!("{avant}{reste}"), Some(demandees))
}

/// Sépare `(limit, réponse)` d'une entrée de cache au format `{limit}\n{réponse}` ; `None` si l'entrée est d'un ancien
/// format, sans limit en première ligne.
fn separer_reponse_cache(contenu: &str) -> Option<(usize, String)> {
    let (limite, reponse) = contenu.split_once('\n')?;
    Some((limite.parse().ok()?, reponse.to_owned()))
}

/// Clé de cache d'une adresse de recherche : l'adresse assainie, sûre comme nom de fichier (précédent :
/// `nuage::cle_de_cache`).
fn cle_de_cache_recherche(url: &str) -> String {
    url.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Adresse de recherche des photos d'un carré de `rayon_m` mètres de demi-côté autour de `centre`, éventuellement d'une
/// seule séquence (mêmes paramètres que `metadata.search_url` du Python : `bbox`, `limit`, `collections`).
fn url_recherche_sur(
    base: &str,
    centre: LonLat,
    rayon_m: f64,
    sequence: Option<&str>,
    limite: usize,
) -> String {
    let dlat = rayon_m / METRES_PAR_DEGRE;
    let dlon = dlat / centre.lat.to_radians().cos().max(0.01);
    // La bbox est étendue aux bords de la maille de 0,001° qui contient le carré d'origine : deux recherches
    // proches partagent la même adresse, et le cache disque peut faire effet.
    let lon_min = ((centre.lon - dlon) / MAILLE_BBOX).floor() * MAILLE_BBOX;
    let lat_min = ((centre.lat - dlat) / MAILLE_BBOX).floor() * MAILLE_BBOX;
    let lon_max = ((centre.lon + dlon) / MAILLE_BBOX).ceil() * MAILLE_BBOX;
    let lat_max = ((centre.lat + dlat) / MAILLE_BBOX).ceil() * MAILLE_BBOX;
    let mut url = format!(
        "{base}/search?bbox={lon_min:.3},{lat_min:.3},{lon_max:.3},{lat_max:.3}&limit={limite}",
    );
    if let Some(sequence) = sequence {
        url.push_str(&format!("&collections={sequence}"));
    }
    url
}

fn url_recherche(centre: LonLat, rayon_m: f64, sequence: Option<&str>, limite: usize) -> String {
    url_recherche_sur(URL_API, centre, rayon_m, sequence, limite)
}

/// Réponse brute (GeoJSON) de la recherche des photos de la séquence `sequence` dans un carré de `rayon_m` mètres de
/// demi-côté autour de `centre` ; erreur si l'identifiant de séquence est invalide.
pub(crate) fn recherche_sequence_brute(
    client: &ClientWeb,
    centre: LonLat,
    rayon_m: f64,
    sequence: &str,
    limite: usize,
) -> Result<String, String> {
    if !identifiant_valide(sequence) {
        return Err(format!("identifiant de séquence invalide : {sequence}"));
    }
    json_recherche(
        client,
        &url_recherche(centre, rayon_m, Some(sequence), limite),
    )
}

/// Un identifiant (UUID) ne porte que des chiffres hexadécimaux et des tirets : rien qui puisse changer une adresse ou un
/// chemin.
fn identifiant_valide(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|c| c.is_ascii_hexdigit() || c == b'-')
}

/// Photos du compte `compte` (UUID entier) ; `None` garde toutes les photos. L'API de recherche ne sait pas filtrer
/// par compte (`account_id` refusé dans `filter`) : le tri se fait ici.
pub fn photos_du_compte(photos: Vec<Photo>, compte: Option<&str>) -> Vec<Photo> {
    match compte {
        Some(compte) => photos
            .into_iter()
            .filter(|photo| photo.compte.as_deref() == Some(compte))
            .collect(),
        None => photos,
    }
}

/// Photos d'un carré de `rayon_m` mètres de demi-côté autour de `centre`, au plus `limite`, éventuellement d'une seule
/// séquence (UUID entier).
pub fn photos_autour(
    client: &ClientWeb,
    centre: LonLat,
    rayon_m: f64,
    sequence: Option<&str>,
    limite: usize,
) -> Result<Vec<Photo>, String> {
    photos_autour_du_compte(client, centre, rayon_m, sequence, limite, None)
}

/// [`photos_autour`] limitée aux photos du compte `compte` (`None` : toutes). Le tri se faisant après la réponse, la
/// recherche demande `LIMITE_AVANT_TRI` photos pour ne pas perdre celles du compte, puis garde `limite` au plus.
pub fn photos_autour_du_compte(
    client: &ClientWeb,
    centre: LonLat,
    rayon_m: f64,
    sequence: Option<&str>,
    limite: usize,
    compte: Option<&str>,
) -> Result<Vec<Photo>, String> {
    if let Some(compte) = compte
        && !identifiant_valide(compte)
    {
        return Err(format!("identifiant de compte invalide : {compte}"));
    }
    let demandees = if compte.is_some() {
        limite.max(LIMITE_AVANT_TRI)
    } else {
        limite
    };
    if let Some(sequence) = sequence
        && !identifiant_valide(sequence)
    {
        return Err(format!("identifiant de séquence invalide : {sequence}"));
    }
    let url = url_recherche(centre, rayon_m, sequence, demandees);
    let mut photos = photos_du_compte(parser_recherche(&json_recherche(client, &url)?)?, compte);
    photos.truncate(limite);
    Ok(photos)
}

/// Photo la plus proche de `position` dans un carré de `rayon_m` mètres de demi-côté ; `None` s'il n'y en a pas.
pub fn photo_la_plus_proche(
    client: &ClientWeb,
    position: LonLat,
    rayon_m: f64,
) -> Result<Option<Photo>, String> {
    photo_la_plus_proche_du_compte(client, position, rayon_m, None)
}

/// [`photo_la_plus_proche`] parmi les photos du compte `compte` seulement (`None` : toutes).
pub fn photo_la_plus_proche_du_compte(
    client: &ClientWeb,
    position: LonLat,
    rayon_m: f64,
    compte: Option<&str>,
) -> Result<Option<Photo>, String> {
    // Avec un compte, toutes les photos gardées après le tri sont comparées : les tronquer avant d'avoir cherché la
    // plus proche pourrait l'écarter.
    let limite = if compte.is_some() {
        LIMITE_AVANT_TRI
    } else {
        PHOTOS_PAR_RECHERCHE
    };
    let photos = photos_autour_du_compte(client, position, rayon_m, None, limite, compte)?;
    Ok(photos.into_iter().min_by(|a, b| {
        distance_m(position, a.position).total_cmp(&distance_m(position, b.position))
    }))
}

/// Photo d'identifiant `id` (UUID entier) ; erreur si elle n'existe pas.
pub fn photo_par_id(client: &ClientWeb, id: &str) -> Result<Photo, String> {
    ApiPanoramax::meta().photo_par_id(client, id)
}

/// Couches « sequences » (lignes) et « pictures » (points) de la tuile vectorielle du filaire ; vide si la tuile
/// n'a rien.
pub fn tuile_filaire(client: &ClientWeb, z: u8, x: u32, y: u32) -> Result<Vec<CoucheMvt>, String> {
    ApiPanoramax::meta().tuile_filaire(client, z, x, y)
}

/// Octets d'une adresse (image JPEG) ; rien n'est écrit sur disque.
pub fn octets(client: &ClientWeb, url: &str) -> Result<Vec<u8>, String> {
    obtenir(client, url, File::Images)?.ok_or_else(|| "image introuvable".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Photo à 360° avec tuiles, réduite à ce que lit l'analyse (champs réels, nombres flottants des tuiles).
    const PHOTO_360: &str = r#"{
      "id": "db88d363-469a-4dcf-85f6-7090a1ac9215",
      "collection": "3b1c8eb3-bc89-41c2-a83a-a0f21adb7641",
      "geometry": {"type": "Point", "coordinates": [5.0400045, 47.3199593]},
      "links": [
        {"rel": "self", "href": "https://exemple.test/self"},
        {"rel": "prev", "id": "8da1452d-88e7-4ce1-b5c2-4b975d2a384b",
         "geometry": {"type": "Point", "coordinates": [5.0400467, 47.3199569]}},
        {"rel": "next", "id": "2e578804-9e7b-4798-bc52-38e11fbee105",
         "geometry": {"type": "Point", "coordinates": [5.0399316, 47.3199676]}}
      ],
      "assets": {
        "hd": {"href": "https://exemple.test/hd.jpg"},
        "sd": {"href": "https://exemple.test/sd.jpg"},
        "thumb": {"href": "https://exemple.test/vignette.jpg"}
      },
      "asset_templates": {"tiles": {"href": "https://exemple.test/tiles/{TileCol}_{TileRow}.jpg"}},
      "providers": [{"id": "0162d97a-90c8-491e-b4e3-57872d9e456f", "name": "PierreNT", "roles": ["producer"]}],
      "properties": {
        "datetimetz": "2023-11-03T16:52:10+01:00",
        "datetime": "2023-11-03T15:52:10+00:00",
        "view:azimuth": 276,
        "license": "CC-BY-SA-4.0",
        "geovisio:producer": "PierreNT",
        "quality:horizontal_accuracy": 4.0,
        "pers:interior_orientation": {"camera_manufacturer": "GoPro", "camera_model": "Max",
          "field_of_view": 360, "sensor_array_dimensions": [5760, 2880]},
        "tiles:tile_matrix_sets": {"geovisio": {"tileMatrix": [
          {"tileWidth": 720.0, "tileHeight": 720.0, "matrixWidth": 8, "matrixHeight": 4}]}}
      }
    }"#;

    const PHOTO_CLASSIQUE: &str = r#"{
      "id": "6637b725-7437-4441-8aa8-7a4bc2b250a9",
      "geometry": {"coordinates": [4.9968699, 47.32703098]},
      "assets": {"sd": {"href": "https://exemple.test/sd.jpg"}, "hd": {"href": "https://exemple.test/hd.jpg"}},
      "properties": {
        "datetime": "2022-05-01T10:30:00+00:00",
        "view:azimuth": 347.5,
        "pers:interior_orientation": {"camera_manufacturer": "samsung", "camera_model": "SM-A202F",
          "field_of_view": 67, "sensor_array_dimensions": [1920, 1080]}
      }
    }"#;

    fn valeur(json: &str) -> Value {
        serde_json::from_str(json).expect("JSON de test valide")
    }

    #[test]
    fn photo_360_avec_tuiles() {
        let photo = parser_photo(&valeur(PHOTO_360)).expect("photo valide");
        assert_eq!(photo.id, "db88d363-469a-4dcf-85f6-7090a1ac9215");
        assert_eq!(photo.projection, Projection::Equirectangulaire);
        assert_eq!(photo.dimensions, Some((5760, 2880)));
        assert_eq!(photo.cap, Some(276.0));
        assert_eq!(photo.date.as_deref(), Some("2023-11-03T16:52:10+01:00"));
        assert_eq!(photo.producteur.as_deref(), Some("PierreNT"));
        assert_eq!(photo.appareil.as_deref(), Some("GoPro Max"));
        assert_eq!(photo.precision_horizontale, Some(4.0));
        assert_eq!(photo.licence.as_deref(), Some("CC-BY-SA-4.0"));
        assert_eq!(photo.url_hd.as_deref(), Some("https://exemple.test/hd.jpg"));
        assert_eq!(
            photo.url_vignette.as_deref(),
            Some("https://exemple.test/vignette.jpg")
        );
        let grille = photo.grille.expect("grille de tuiles");
        assert_eq!((grille.colonnes, grille.lignes), (8, 4));
        assert_eq!((grille.largeur_tuile, grille.hauteur_tuile), (720, 720));
        assert_eq!(grille.url(3, 2), "https://exemple.test/tiles/3_2.jpg");
        assert_eq!(
            photo.precedente.expect("précédente").id,
            "8da1452d-88e7-4ce1-b5c2-4b975d2a384b"
        );
        let suivante = photo.suivante.expect("suivante");
        assert!((suivante.position.lon - 5.0399316).abs() < 1e-9);
    }

    #[test]
    fn photo_classique_sans_tuiles() {
        let photo = parser_photo(&valeur(PHOTO_CLASSIQUE)).expect("photo valide");
        assert_eq!(
            photo.projection,
            Projection::Plane {
                champ_horizontal: Some(67.0)
            }
        );
        assert!(photo.grille.is_none());
        assert_eq!(photo.dimensions, Some((1920, 1080)));
        assert_eq!(photo.appareil.as_deref(), Some("samsung SM-A202F"));
        assert_eq!(photo.date.as_deref(), Some("2022-05-01T10:30:00+00:00"));
        assert!(photo.precedente.is_none() && photo.suivante.is_none());
        assert!(photo.licence.is_none() && photo.producteur.is_none() && photo.sequence.is_none());
    }

    #[test]
    fn champs_absents_ou_inattendus_ne_font_pas_echouer() {
        let minimale = valeur(
            r#"{"id": "a", "geometry": {"coordinates": [5, 47]}, "assets": {"sd": {"href": "u"}},
                "properties": {"view:azimuth": "nord", "pers:interior_orientation": {"field_of_view": "large",
                "sensor_array_dimensions": [0, "x"]}, "tiles:tile_matrix_sets": {"geovisio": {"tileMatrix": []}}},
                "links": [{"rel": "next"}, {"rel": "prev", "id": "b"}]}"#,
        );
        let photo = parser_photo(&minimale).expect("photo valide");
        assert_eq!(
            photo.projection,
            Projection::Plane {
                champ_horizontal: None
            }
        );
        assert!(photo.cap.is_none() && photo.dimensions.is_none() && photo.grille.is_none());
        assert!(photo.precedente.is_none() && photo.suivante.is_none());
        // Un fabricant seul suffit à nommer l'appareil.
        let fabricant = valeur(
            r#"{"id": "a", "geometry": {"coordinates": [5, 47]}, "assets": {"sd": {"href": "u"}},
                "properties": {"pers:interior_orientation": {"camera_manufacturer": "Insta360"}}}"#,
        );
        assert_eq!(
            parser_photo(&fabricant).unwrap().appareil.as_deref(),
            Some("Insta360")
        );
    }

    #[test]
    fn fiche_inutilisable_refusee_sans_panique() {
        for json in [
            r#"{}"#,
            r#"{"id": "a"}"#,
            r#"{"id": "a", "geometry": {"coordinates": [5]}, "assets": {"sd": {"href": "u"}}}"#,
            r#"{"id": "a", "geometry": {"coordinates": [5, 47]}}"#,
            r#"[1, 2]"#,
            r#""texte""#,
        ] {
            assert!(parser_photo(&valeur(json)).is_err(), "{json}");
        }
    }

    #[test]
    fn recherche_ignore_les_fiches_inutilisables() {
        let json = format!(r#"{{"features": [{PHOTO_360}, {{"id": "x"}}, {PHOTO_CLASSIQUE}]}}"#);
        let photos = parser_recherche(&json).expect("recherche valide");
        assert_eq!(photos.len(), 2);
        assert!(parser_recherche("pas du json").is_err());
        assert!(parser_recherche(r#"{"autre": 1}"#).is_err());
        assert!(parser_recherche(r#"{"features": []}"#).unwrap().is_empty());
    }

    #[test]
    fn grille_aux_produits_trop_grands_ignoree() {
        // 6 700 417 × 641 vaut 1 modulo 2^32 : le nombre de tuiles paraissait acceptable.
        let fiche = PHOTO_360
            .replace("\"matrixWidth\": 8", "\"matrixWidth\": 6700417")
            .replace("\"matrixHeight\": 4", "\"matrixHeight\": 641");
        assert!(parser_photo(&valeur(&fiche)).unwrap().grille.is_none());
        let fiche = PHOTO_360.replace("\"tileWidth\": 720.0", "\"tileWidth\": 4294967295");
        assert!(parser_photo(&valeur(&fiche)).unwrap().grille.is_none());
    }

    #[test]
    fn identifiant_de_photo_qui_sort_du_dossier_refuse() {
        for id in ["../../photo", "..\\\\photo", "C:photo", "a&ids=b"] {
            let fiche = PHOTO_360.replace("db88d363-469a-4dcf-85f6-7090a1ac9215", id);
            let erreur = parser_photo(&valeur(&fiche)).expect_err(id);
            assert!(erreur.contains("invalide"), "{erreur}");
        }
    }

    #[test]
    fn grille_a_zero_colonne_ignoree() {
        let fiche = PHOTO_360.replace("\"matrixWidth\": 8", "\"matrixWidth\": 0");
        let photo = parser_photo(&valeur(&fiche)).expect("photo valide");
        assert!(photo.grille.is_none());
        // 360° d'après le champ de vision, même sans grille ; dimensions du capteur.
        assert_eq!(photo.projection, Projection::Equirectangulaire);
        assert_eq!(photo.dimensions, Some((5760, 2880)));
    }

    #[test]
    fn dimensions_de_capteur_demesurees_ignorees() {
        let fiche = PHOTO_360
            .replace("\"matrixWidth\": 8", "\"matrixWidth\": 0")
            .replace("[5760, 2880]", "[1e12, 2880]");
        assert_eq!(parser_photo(&valeur(&fiche)).unwrap().dimensions, None);
    }

    #[test]
    fn mois_et_annee_en_minuscules() {
        assert_eq!(mois_annee("2025-06-14T10:00:00+02:00"), "juin 2025");
        assert_eq!(mois_annee("2023-03-01T00:00:00Z"), "mars 2023");
        assert_eq!(mois_annee("2024-12-31T23:59:59Z"), "décembre 2024");
        assert_eq!(mois_annee("2024-02-10"), "février 2024");
    }

    #[test]
    fn mois_et_annee_d_une_date_illisible_rendent_la_date() {
        assert_eq!(mois_annee("hier"), "hier");
        assert_eq!(mois_annee("2023-13-03T16:52:10"), "2023-13-03T16:52:10");
        assert_eq!(mois_annee("2023-00-03T16:52:10"), "2023-00-03T16:52:10");
        assert_eq!(mois_annee("é"), "é");
    }

    #[test]
    fn distance_a_quelques_metres() {
        let a = LonLat {
            lon: 5.0,
            lat: 47.0,
        };
        let b = LonLat {
            lon: 5.0,
            lat: 47.0001,
        };
        assert!((distance_m(a, b) - 11.132).abs() < 0.01);
    }

    /// Photo d'une séquence, de rang 5875.
    fn photo_de_sequence() -> Photo {
        let json = PHOTO_360.replace(
            "\"view:azimuth\": 276,",
            "\"view:azimuth\": 276, \"geovisio:rank_in_collection\": 5875,",
        );
        parser_photo(&valeur(&json)).expect("photo valide")
    }

    #[test]
    fn le_meta_catalogue_rend_les_photos_suivantes_d_apres_la_date() {
        assert_eq!(
            ApiPanoramax::meta()
                .url_photos_suivantes(&photo_de_sequence(), 50)
                .as_deref(),
            Some(
                "https://api.panoramax.xyz/api/collections/3b1c8eb3-bc89-41c2-a83a-a0f21adb7641/items?limit=50&page=ts%3E%272023-11-03T16%3A52%3A10%2B01%3A00%27"
            )
        );
    }

    #[test]
    fn une_instance_rend_les_photos_suivantes_d_apres_le_rang() {
        let ign = ApiPanoramax::depuis_site(Some(SITE_IGN));
        let depart = photo_de_sequence();
        assert_eq!(
            ign.url_photos_suivantes(&depart, 50).as_deref(),
            Some(
                "https://panoramax.ign.fr/api/collections/3b1c8eb3-bc89-41c2-a83a-a0f21adb7641/items?limit=50&startAfterRank=5875"
            )
        );
        let sans_rang = Photo {
            rang: None,
            ..depart
        };
        assert_eq!(ign.url_photos_suivantes(&sans_rang, 50), None);
    }

    #[test]
    fn une_instance_rend_les_photos_precedentes_d_apres_le_rang() {
        let ign = ApiPanoramax::depuis_site(Some(SITE_IGN));
        let fin_d_adresse = |rang| {
            let depart = Photo {
                rang: Some(rang),
                ..photo_de_sequence()
            };
            let url = ign.url_photos_precedentes(&depart, 50)?;
            url.split_once('?').map(|(_, fin)| fin.to_owned())
        };
        assert_eq!(
            fin_d_adresse(5875).as_deref(),
            Some("limit=50&startAfterRank=5824")
        );
        assert_eq!(
            fin_d_adresse(11).as_deref(),
            Some("limit=10&startAfterRank=0")
        );
        assert_eq!(fin_d_adresse(1), None, "première de la séquence");
    }

    #[test]
    fn le_meta_catalogue_demande_les_precedentes_a_l_instance_d_origine() {
        let meta = ApiPanoramax::meta();
        let depart = |site: Option<&str>| Photo {
            site: site.map(str::to_owned),
            ..photo_de_sequence()
        };
        assert_eq!(
            meta.url_photos_precedentes(&depart(Some(SITE_IGN)), 50)
                .as_deref(),
            Some(
                "https://panoramax.ign.fr/api/collections/3b1c8eb3-bc89-41c2-a83a-a0f21adb7641/items?limit=50&startAfterRank=5824"
            )
        );
        assert!(meta.rend_les_precedentes(&depart(Some(SITE_IGN))));
        for site in [None, Some("https://api.panoramax.xyz")] {
            assert!(!meta.rend_les_precedentes(&depart(site)), "{site:?}");
        }
    }

    #[test]
    fn la_premiere_fiche_d_une_page_n_est_pas_un_debut_de_sequence() {
        let sans_precedente = |rang| Photo {
            precedente: None,
            rang: Some(rang),
            ..photo_de_sequence()
        };
        let mut page = vec![sans_precedente(5825), photo_de_sequence()];
        retirer_le_faux_debut(&mut page);
        assert_eq!(page, [photo_de_sequence()]);
        let mut debut = vec![sans_precedente(1), photo_de_sequence()];
        retirer_le_faux_debut(&mut debut);
        assert_eq!(debut.len(), 2, "vrai début");

        let mut depart = photo_de_sequence();
        depart.id = "depart".to_owned();
        let mut suite = vec![sans_precedente(5876)];
        relier_a_la_precedente(&mut suite, &depart);
        assert_eq!(suite[0].precedente, None, "pas sa suivante");
        if let Some(suivante) = &mut depart.suivante {
            suivante.id = suite[0].id.clone();
        }
        relier_a_la_precedente(&mut suite, &depart);
        let precedente = suite[0].precedente.as_ref().map(|v| v.id.as_str());
        assert_eq!(precedente, Some("depart"));
    }

    /// Une image ne doit pas attendre derrière les requêtes de l'API, même refusées.
    #[test]
    fn les_images_n_attendent_pas_les_requetes_de_l_api() {
        let client = ClientWeb::new(
            crate::Application {
                dossier_cache: "test",
                agent: "test",
            },
            None,
        );
        client.repousser_panoramax(Duration::from_secs(5));
        let debut = std::time::Instant::now();
        // Adresse refusée sans réseau : seule compte l'attente avant l'envoi.
        assert!(octets(&client, "http://127.0.0.1:9/image.jpg").is_err());
        assert!(debut.elapsed() < Duration::from_secs(3));
    }

    /// Une carte qui défile demande des dizaines de tuiles : la fiche de la photo à ouvrir ne doit pas passer après elles.
    #[test]
    fn les_fiches_n_attendent_pas_les_tuiles_du_filaire() {
        let client = ClientWeb::new(
            crate::Application {
                dossier_cache: "test",
                agent: "test",
            },
            None,
        );
        // Adresses refusées sans réseau : seule compte l'attente avant l'envoi.
        let api = ApiPanoramax {
            base: "http://127.0.0.1:9/api".to_owned(),
        };
        let debut = std::time::Instant::now();
        std::thread::scope(|fils| {
            for x in 0..40 {
                let (api, client) = (&api, &client);
                fils.spawn(move || api.tuile_filaire(client, 15, x, 0));
            }
            std::thread::sleep(Duration::from_millis(200));
            let fiche = api.photo_par_id(&client, "7dba515a-bd64-4de9-9f6d-789ae5a80afd");
            assert!(fiche.is_err());
            assert!(debut.elapsed() < Duration::from_secs(3));
        });
    }

    #[test]
    #[ignore = "réseau : Panoramax"]
    fn les_photos_suivantes_commencent_par_la_voisine() {
        let client = ClientWeb::new(
            crate::Application {
                dossier_cache: "test",
                agent: "test",
            },
            None,
        );
        for api in [
            ApiPanoramax::meta(),
            ApiPanoramax::depuis_site(Some(SITE_IGN)),
        ] {
            let depart = api
                .photo_par_id(&client, "e809eff2-0e4e-444c-8c92-8b4355745888")
                .expect("photo");
            let suivantes = api
                .photos_suivantes_de_la_sequence(&client, &depart, 5)
                .expect("photos suivantes");
            assert_eq!(suivantes.len(), 5);
            let voisine = depart.suivante.as_ref().expect("photo suivante");
            assert_eq!(suivantes[0].id, voisine.id, "{}", api.base());
            assert!(suivantes[0].precedente.is_some(), "{}", api.base());
            let precedentes = api
                .photos_precedentes_de_la_sequence(&client, &depart, 5)
                .expect("photos précédentes");
            let voisine = depart.precedente.as_ref().expect("photo précédente");
            assert_eq!(precedentes.last().map(|p| &p.id), Some(&voisine.id));
            assert!(precedentes.iter().all(|p| p.precedente.is_some()));
        }
    }

    #[test]
    fn une_page_d_items_s_analyse_comme_une_recherche() {
        let json = format!(r#"{{"type": "FeatureCollection", "features": [{PHOTO_360}]}}"#);
        let photos = parser_recherche(&json).unwrap();
        assert_eq!(photos.len(), 1);
        assert_eq!(photos[0].id, "db88d363-469a-4dcf-85f6-7090a1ac9215");
    }

    #[test]
    fn une_sequence_invalide_est_refusee_sans_requete() {
        let client = ClientWeb::new(
            crate::Application {
                dossier_cache: "test",
                agent: "test",
            },
            None,
        );
        let depart = Photo {
            sequence: Some("x/../y".to_owned()),
            ..photo_de_sequence()
        };
        assert!(
            ApiPanoramax::meta()
                .photos_suivantes_de_la_sequence(&client, &depart, 5)
                .is_err()
        );
    }

    #[test]
    fn identifiant_invalide_refuse_sans_requete() {
        let client = ClientWeb::new(
            crate::Application {
                dossier_cache: "test",
                agent: "test",
            },
            None,
        );
        assert!(photo_par_id(&client, "a&b=c").is_err());
    }

    fn proprietes_exif(exif: &str, azimut: &str) -> Value {
        valeur(&format!(
            r#"{{"id": "a", "geometry": {{"coordinates": [5, 47]}}, "assets": {{"sd": {{"href": "u"}}}},
                "properties": {{{azimut} "exif": {exif}}}}}"#
        ))
    }

    #[test]
    fn exif_lu_comme_le_python() {
        let fiche = proprietes_exif(
            r#"{"Exif.GPSInfo.GPSImgDirection": "27634/100", "Exif.GPSInfo.GPSHPositioningError": "20/1000",
                "Exif.GPSInfo.GPSDifferential": 1, "Exif.GPSInfo.GPSAltitude": "35025/100",
                "Exif.GPSInfo.GPSAltitudeRef": "0"}"#,
            r#""view:azimuth": 276,"#,
        );
        let photo = parser_photo(&fiche).unwrap();
        assert_eq!(photo.cap_precis, Some(276.34));
        assert_eq!(photo.cap_de_mesure(), Some(276.34));
        assert_eq!(photo.precision_declaree, Some(0.02));
        assert!(photo.correction_differentielle);
        assert_eq!(photo.altitude_ellipsoidale, Some(350.25));
    }

    #[test]
    fn altitude_sous_le_niveau_de_la_mer_et_nombres_json() {
        let fiche = proprietes_exif(
            r#"{"Exif.GPSInfo.GPSAltitude": 12.5, "Exif.GPSInfo.GPSAltitudeRef": 1,
                "Exif.GPSInfo.GPSDifferential": "0/1", "Exif.GPSInfo.GPSHPositioningError": 0}"#,
            "",
        );
        let photo = parser_photo(&fiche).unwrap();
        assert_eq!(photo.altitude_ellipsoidale, Some(-12.5));
        assert!(!photo.correction_differentielle);
        assert_eq!(photo.precision_declaree, None);
    }

    /// Le cap EXIF n'est retenu que s'il concorde avec celui de l'API à moins de 1° (en tournant autour du nord) ; le
    /// cap de mesure retombe alors sur celui de l'API.
    #[test]
    fn cap_precis_seulement_s_il_concorde() {
        let cap_exif = |exif: &str, azimut: &str| {
            let exif = format!(r#"{{"Exif.GPSInfo.GPSImgDirection": {exif}}}"#);
            parser_photo(&proprietes_exif(&exif, azimut)).unwrap()
        };
        let photo = cap_exif(r#""35990/100""#, r#""view:azimuth": 0,"#);
        assert!((photo.cap_precis.unwrap() - 359.9).abs() < 1e-9); // 359,9 et 0 : 0,1° d'écart autour du nord
        let photo = cap_exif(r#""27800/100""#, r#""view:azimuth": 276,"#);
        assert_eq!(
            (photo.cap_precis, photo.cap_de_mesure()),
            (None, Some(276.0))
        );
        // Cap de l'API en texte ou sous la clé `heading`, valeur EXIF en nombre
        let photo = cap_exif("90.4", r#""heading": "90","#);
        assert_eq!(photo.cap_precis, Some(90.4));
        // Valeur nulle, dénominateur nul, texte, absence de cap de l'API : pas de cap précis
        for (exif, azimut) in [
            ("0", r#""view:azimuth": 0,"#),
            (r#""""#, r#""view:azimuth": 0,"#),
            (r#""9000/0""#, r#""view:azimuth": 90,"#),
            (r#""nord""#, r#""view:azimuth": 90,"#),
            (r#""9000/100""#, ""),
        ] {
            assert_eq!(cap_exif(exif, azimut).cap_precis, None, "{exif} {azimut}");
        }
    }

    #[test]
    fn exif_absent_ou_inattendu() {
        let photo = parser_photo(&valeur(PHOTO_CLASSIQUE)).unwrap();
        assert_eq!(
            (
                photo.cap_precis,
                photo.precision_declaree,
                photo.altitude_ellipsoidale
            ),
            (None, None, None)
        );
        assert!(!photo.correction_differentielle);
        assert_eq!(photo.cap_de_mesure(), Some(347.5));
        let fiche = proprietes_exif(
            r#"{"Exif.GPSInfo.GPSAltitude": [1], "Exif.GPSInfo.GPSHPositioningError": "abc/2",
                "Exif.GPSInfo.GPSDifferential": null}"#,
            "",
        );
        let photo = parser_photo(&fiche).unwrap();
        assert_eq!(
            (photo.altitude_ellipsoidale, photo.precision_declaree),
            (None, None)
        );
    }

    #[test]
    fn adresse_de_recherche() {
        let centre = LonLat {
            lon: 5.0,
            lat: 47.0,
        };
        // Carré de 25 m de demi-côté autour de (5.0, 47.0) : étendu aux bords de la maille de 0,001°.
        let url = url_recherche(centre, 25.0, None, 20);
        assert_eq!(
            url,
            "https://api.panoramax.xyz/api/search?bbox=4.999,46.999,5.001,47.001&limit=20"
        );
        let sequence = "3b1c8eb3-bc89-41c2-a83a-a0f21adb7641";
        let url = url_recherche(centre, 25.0, Some(sequence), 100);
        assert_eq!(
            url,
            format!(
                "https://api.panoramax.xyz/api/search?bbox=4.999,46.999,5.001,47.001&limit=100&collections={sequence}"
            )
        );
        // Le carré étendu contient le carré d'origine : aucune photo de bordure n'est perdue.
        let dlat = 25.0 / METRES_PAR_DEGRE;
        let dlon = dlat / centre.lat.to_radians().cos();
        let bbox: Vec<f64> = url["https://api.panoramax.xyz/api/search?bbox=".len()..]
            .split('&')
            .next()
            .unwrap()
            .split(',')
            .map(|n| n.parse().unwrap())
            .collect();
        assert!(
            bbox[0] <= centre.lon - dlon && bbox[2] >= centre.lon + dlon,
            "{bbox:?}"
        );
        assert!(
            bbox[1] <= centre.lat - dlat && bbox[3] >= centre.lat + dlat,
            "{bbox:?}"
        );
        // Bords alignés sur la maille : deux recherches proches partagent la même adresse.
        for bord in bbox {
            let milliemes = bord * 1000.0;
            assert!(
                (milliemes - milliemes.round()).abs() < 1e-6,
                "hors maille : {bord}"
            );
        }
        // Suivi à 80 m de demi-côté : le carré s'étale sur deux cases en longitude.
        assert_eq!(
            url_recherche(centre, 80.0, None, 20),
            "https://api.panoramax.xyz/api/search?bbox=4.998,46.999,5.002,47.001&limit=20"
        );
        // Centre en retrait de la maille : les bords s'étendent jusqu'aux cases voisines.
        let centre = LonLat {
            lon: 5.0005,
            lat: 47.0005,
        };
        assert_eq!(
            url_recherche(centre, 25.0, None, 20),
            "https://api.panoramax.xyz/api/search?bbox=5.000,47.000,5.001,47.001&limit=20"
        );
    }

    #[test]
    fn une_reponse_de_recherche_en_cache_evite_le_reseau() {
        let dossier = std::env::temp_dir().join(format!(
            "visura-test-recherche-cache-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dossier);
        let client = ClientWeb::new(
            crate::Application {
                dossier_cache: "test",
                agent: "test",
            },
            Some(dossier.clone()),
        );
        // Adresse injoignable : seule la cache peut répondre, sinon la requête échouerait.
        let url = "https://127.0.0.1:1/search?bbox=4.999,46.999,5.001,47.001&limit=20";
        let reponse = r#"{"type":"FeatureCollection","features":[]}"#;
        // Entrée au format `{limit}\n{réponse}`, rangée sous la clé sans le limit.
        let cle = cle_de_cache_recherche(&separer_limite(url).0);
        assert!(cache::ecrire_si_place(
            &dossier,
            "recherches",
            &cle,
            &format!("20\n{reponse}")
        ));
        assert_eq!(json_recherche(&client, url).unwrap(), reponse);
        let _ = std::fs::remove_dir_all(&dossier);
    }

    #[test]
    fn une_reponse_de_recherche_trop_ancienne_est_refaite() {
        let dossier =
            std::env::temp_dir().join(format!("visura-test-recherche-agee-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dossier);
        let client = ClientWeb::new(
            crate::Application {
                dossier_cache: "test",
                agent: "test",
            },
            Some(dossier.clone()),
        );
        let url = "https://127.0.0.1:1/search?bbox=4.999,46.999,5.001,47.001&limit=20";
        let reponse = r#"{"type":"FeatureCollection","features":[]}"#;
        let cle = cle_de_cache_recherche(&separer_limite(url).0);
        assert!(cache::ecrire_si_place(
            &dossier,
            "recherches",
            &cle,
            &format!("20\n{reponse}")
        ));
        // Vieillir l'entrée de 6 minutes : au-delà de la fraîcheur de 5 minutes, la requête doit être refaite.
        let chemin = dossier.join("recherches").join(format!("{cle}.json"));
        let fichier = std::fs::OpenOptions::new()
            .write(true)
            .open(&chemin)
            .unwrap();
        fichier
            .set_modified(std::time::SystemTime::now() - Duration::from_secs(6 * 60))
            .unwrap();
        // Adresse injoignable : l'entrée périmée ne doit pas servir, la requête échoue.
        assert!(json_recherche(&client, url).is_err());
        let _ = std::fs::remove_dir_all(&dossier);
    }

    #[test]
    fn une_recherche_plus_petite_se_sert_de_la_grande_reponse_en_cache() {
        let dossier = std::env::temp_dir().join(format!(
            "visura-test-recherche-agregee-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dossier);
        let client = ClientWeb::new(
            crate::Application {
                dossier_cache: "test",
                agent: "test",
            },
            Some(dossier.clone()),
        );
        // Une réponse de 50 photos en cache, rangée sous la clé sans le limit.
        let base = "https://127.0.0.1:1/search?bbox=4.999,46.999,5.001,47.001";
        let reponse = r#"{"type":"FeatureCollection","features":[]}"#;
        let cle = cle_de_cache_recherche(base);
        assert!(cache::ecrire_si_place(
            &dossier,
            "recherches",
            &cle,
            &entree_de_cache(Some(50), reponse)
        ));
        // Une demande de 50 ou de 10 photos se sert de la réponse en cache : aucune requête réseau.
        for limite in [50, 10] {
            assert_eq!(
                json_recherche(&client, &format!("{base}&limit={limite}")).unwrap(),
                reponse
            );
        }
        // Une demande de 200 photos dépasse la réponse en cache : elle est redemandée ; l'adresse
        // injoignable échoue, la plus petite réponse ne sert pas la plus grande demande.
        assert!(json_recherche(&client, &format!("{base}&limit=200")).is_err());
        let _ = std::fs::remove_dir_all(&dossier);
    }

    #[test]
    fn une_entree_de_cache_se_relis_son_limit() {
        let reponse = r#"{"type":"FeatureCollection","features":[]}"#;
        // Le limit demandé se range en première ligne, la réponse JSON ensuite.
        assert_eq!(
            separer_reponse_cache(&entree_de_cache(Some(200), reponse)),
            Some((200, reponse.to_owned()))
        );
        // Une recherche par identifiants, sans limit, se range sous la plus grande valeur : elle sert toujours.
        assert_eq!(
            separer_reponse_cache(&entree_de_cache(None, reponse)),
            Some((usize::MAX, reponse.to_owned()))
        );
    }

    #[test]
    fn sequence_invalide_refusee_sans_requete() {
        let client = ClientWeb::new(
            crate::Application {
                dossier_cache: "test",
                agent: "test",
            },
            None,
        );
        let centre = LonLat {
            lon: 5.0,
            lat: 47.0,
        };
        let erreur = photos_autour(&client, centre, 25.0, Some("a&b=c"), 20).unwrap_err();
        assert!(erreur.contains("séquence"), "{erreur}");
    }

    #[test]
    fn le_compte_est_lu_dans_les_fournisseurs() {
        let photo = parser_photo(&serde_json::from_str(PHOTO_360).unwrap()).unwrap();
        assert_eq!(
            photo.compte.as_deref(),
            Some("0162d97a-90c8-491e-b4e3-57872d9e456f")
        );
    }

    #[test]
    fn les_fournisseurs_sont_lus_a_la_racine_ou_dans_les_proprietes() {
        let mut fiche: Value = serde_json::from_str(PHOTO_360).unwrap();
        let photo = parser_photo(&fiche).unwrap();
        assert_eq!(
            photo.fournisseurs,
            vec!["0162d97a-90c8-491e-b4e3-57872d9e456f".to_owned()]
        );
        let fournisseurs = fiche["providers"].take();
        fiche["properties"]["providers"] = fournisseurs;
        assert_eq!(
            parser_photo(&fiche).unwrap().fournisseurs,
            photo.fournisseurs
        );
        fiche["properties"]["providers"] = Value::Null;
        assert!(parser_photo(&fiche).unwrap().fournisseurs.is_empty());
    }

    #[test]
    fn tri_des_photos_par_compte() {
        let photo = parser_photo(&serde_json::from_str(PHOTO_360).unwrap()).unwrap();
        let autre = Photo {
            compte: Some("autre".to_owned()),
            ..photo.clone()
        };
        let sans_compte = Photo {
            compte: None,
            ..photo.clone()
        };
        let toutes = vec![photo.clone(), autre, sans_compte];
        let compte = photo.compte.clone();
        assert_eq!(
            photos_du_compte(toutes.clone(), compte.as_deref()),
            vec![photo]
        );
        assert_eq!(photos_du_compte(toutes.clone(), None), toutes);
    }

    #[test]
    fn normalisation_adresse_instance() {
        assert_eq!(ApiPanoramax::depuis_site(None).base(), URL_API);
        assert_eq!(ApiPanoramax::depuis_site(Some("")).base(), URL_API);
        assert_eq!(
            ApiPanoramax::depuis_site(Some("https://panoramax.ign.fr")).base(),
            "https://panoramax.ign.fr/api"
        );
        assert_eq!(
            ApiPanoramax::depuis_site(Some("https://panoramax.ign.fr/")).base(),
            "https://panoramax.ign.fr/api"
        );
        assert_eq!(
            ApiPanoramax::depuis_site(Some("https://panoramax.ign.fr/api/")).base(),
            "https://panoramax.ign.fr/api"
        );
        assert_eq!(ApiPanoramax::depuis_site(Some(SITE_IGN)).site(), SITE_IGN);
    }

    #[test]
    fn lecture_liste_instances_triees() {
        let json = r#"{
          "instances": [
            {"name": "osm-fr", "url": "https://panoramax.openstreetmap.fr", "configuration": {"name": "sans titre"}},
            {"name": "ign", "url": "https://panoramax.ign.fr", "configuration": {"name": {"label": "IGN"}}},
            {"name": "Invalide", "url": ""}
          ]
        }"#;
        let liste = parser_instances(json).unwrap();
        assert_eq!(liste.len(), 2);
        assert_eq!(liste[0].nom, "IGN");
        assert_eq!(liste[1].nom, "osm-fr", "sans nom affiché : le nom court");
    }

    #[test]
    fn le_site_d_une_photo_est_celui_de_son_instance_d_origine() {
        let site = |liens: &str| {
            let mut fiche = valeur(PHOTO_360);
            fiche["links"] = valeur(liens);
            parser_photo(&fiche).expect("photo valide").site
        };
        let racine = r#"{"rel": "root", "href": "https://api.panoramax.xyz/api"}"#;
        let via = r#"{"rel": "via", "href": "https://panoramax.openstreetmap.fr", "instance_name": "osm-fr"}"#;
        assert_eq!(
            site(&format!("[{racine}, {via}]")).as_deref(),
            Some("https://panoramax.openstreetmap.fr"),
            "fiche du méta-catalogue"
        );
        let ign = r#"[{"rel": "root", "href": "https://panoramax.ign.fr/api/"}]"#;
        assert_eq!(site(ign).as_deref(), Some(SITE_IGN), "fiche de l'instance");
        assert_eq!(site("[]"), None);
    }

    #[test]
    fn lecture_emprise_collection() {
        let json = br#"{"extent": {"spatial": {"bbox": [[4.5, 47.0, 4.8, 47.3]]}}}"#;
        assert_eq!(
            parser_emprise_collection(json),
            Some(EmpriseWgs84 {
                lon_min: 4.5,
                lat_min: 47.0,
                lon_max: 4.8,
                lat_max: 47.3,
            })
        );
        assert_eq!(parser_emprise_collection(br"{}"), None);
    }

    #[test]
    fn identifiant_photo_prefere_pic_et_items_et_verifie_les_bornes() {
        let seq = "11111111-1111-1111-1111-111111111111";
        let pic = "333ff0ba-b1e5-4038-983f-5cff95b45f6b";
        assert_eq!(
            identifiant_photo(&format!(
                "https://panoramax.ign.fr/#focus=pic&seq={seq}&pic={pic}"
            ))
            .as_deref(),
            Some(pic)
        );
        assert_eq!(
            identifiant_photo(&format!(
                "https://panoramax.ign.fr/api/collections/{seq}/items/{pic}"
            ))
            .as_deref(),
            Some(pic)
        );
        assert_eq!(identifiant_photo(&format!("a{pic}")), None);
        assert_eq!(identifiant_photo(&format!("{pic}f")), None);
    }

    #[test]
    #[ignore = "réseau : télécharge une tuile du filaire Panoramax"]
    fn tuile_reelle_du_filaire() {
        let client = ClientWeb::new(
            crate::Application {
                dossier_cache: "essai",
                agent: "Visura-essai",
            },
            None,
        );
        // Centre de Dijon, au zoom 15.
        let couches = tuile_filaire(&client, 15, 16816, 11526).expect("tuile");
        let nom = |n: &str| couches.iter().find(|c| c.nom == n);
        let sequences = nom("sequences").expect("couche des séquences");
        assert!(!sequences.entites.is_empty());
        assert!(matches!(
            sequences.entites[0].geometrie,
            crate::mvt::GeometrieMvt::Lignes(_)
        ));
        let photos = nom("pictures").expect("couche des photos");
        assert!(
            photos
                .entites
                .iter()
                .any(|e| e.attributs.contains_key("id"))
        );
    }
}
