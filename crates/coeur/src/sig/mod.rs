// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Couches vectorielles SIG : import (GeoJSON, Shapefile, CSV), export (GeoJSON, CSV), style, filtres et
//! projection dans les photos Panoramax.
//!
//! Porté de `web-measures` (`src/couche.js`, `src/objets.js` et `py/web_app.py::overlay_marks`).

pub mod csv;
pub mod geojson;
pub mod projection;
pub mod remplissage;
pub mod shapefile;
pub mod style;

use std::collections::{BTreeMap, BTreeSet};

use geo::Point2;
use geo::geodesie::{EmpriseWgs84, LonLat, lambert93_vers_wgs84};

use crate::repere::vers_local;

/// Sommet géographique en WGS 84 avec altitude éventuelle (mètres, NGF).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointGeo {
    pub lon: f64,
    pub lat: f64,
    pub z: Option<f64>,
}

impl PointGeo {
    pub fn lon_lat(self) -> LonLat {
        LonLat {
            lon: self.lon,
            lat: self.lat,
        }
    }
}

/// Géométrie d'un objet SIG, toujours stockée en WGS 84.
#[derive(Clone, Debug, PartialEq)]
pub enum Geometrie {
    Point(PointGeo),
    MultiPoint(Vec<PointGeo>),
    Ligne(Vec<PointGeo>),
    MultiLigne(Vec<Vec<PointGeo>>),
    Polygone(Vec<Vec<PointGeo>>),
    MultiPolygone(Vec<Vec<Vec<PointGeo>>>),
}

impl Geometrie {
    /// Vrai si la géométrie est un point simple.
    pub fn est_point(&self) -> bool {
        matches!(self, Self::Point(_))
    }

    /// Libellé français du type géométrique.
    pub fn nom_type(&self) -> &'static str {
        match self {
            Self::Point(_) => "Point",
            Self::MultiPoint(_) => "Multipoint",
            Self::Ligne(_) => "Ligne",
            Self::MultiLigne(_) => "Multiligne",
            Self::Polygone(_) => "Polygone",
            Self::MultiPolygone(_) => "Multipolygone",
        }
    }

    /// Appelle `f` sur chaque sommet de la géométrie.
    pub fn pour_chaque_point(&self, f: &mut impl FnMut(PointGeo)) {
        match self {
            Self::Point(p) => f(*p),
            Self::MultiPoint(pts) | Self::Ligne(pts) => {
                for p in pts {
                    f(*p);
                }
            }
            Self::MultiLigne(lignes) | Self::Polygone(lignes) => {
                for ligne in lignes {
                    for p in ligne {
                        f(*p);
                    }
                }
            }
            Self::MultiPolygone(polys) => {
                for poly in polys {
                    for anneau in poly {
                        for p in anneau {
                            f(*p);
                        }
                    }
                }
            }
        }
    }

    /// Emprise rectangulaire WGS 84 de la géométrie.
    pub fn emprise(&self) -> Option<EmpriseWgs84> {
        let mut lon_min = f64::INFINITY;
        let mut lat_min = f64::INFINITY;
        let mut lon_max = f64::NEG_INFINITY;
        let mut lat_max = f64::NEG_INFINITY;
        let mut trouve = false;
        self.pour_chaque_point(&mut |p| {
            trouve = true;
            lon_min = lon_min.min(p.lon);
            lat_min = lat_min.min(p.lat);
            lon_max = lon_max.max(p.lon);
            lat_max = lat_max.max(p.lat);
        });
        trouve.then_some(EmpriseWgs84 {
            lon_min,
            lat_min,
            lon_max,
            lat_max,
        })
    }

    /// Centre de l'emprise (ou sommet unique pour un point) : sert à cadrer la photo la plus proche.
    pub fn centre(&self) -> Option<LonLat> {
        match self {
            Self::Point(p) => Some(p.lon_lat()),
            _ => self.emprise().map(|e| LonLat {
                lon: 0.5 * (e.lon_min + e.lon_max),
                lat: 0.5 * (e.lat_min + e.lat_max),
            }),
        }
    }

    /// Représentation WKT 2D (pour l'export CSV relu par QGIS).
    pub fn en_wkt(&self) -> String {
        let pt = |p: &PointGeo| format!("{} {}", p.lon, p.lat);
        let liste = |pts: &[PointGeo]| {
            let corps: Vec<String> = pts.iter().map(pt).collect();
            format!("({})", corps.join(", "))
        };
        let anneaux = |lignes: &[Vec<PointGeo>]| {
            let corps: Vec<String> = lignes.iter().map(|l| liste(l)).collect();
            format!("({})", corps.join(", "))
        };
        match self {
            Self::Point(p) => format!("POINT ({})", pt(p)),
            Self::MultiPoint(pts) => {
                let corps: Vec<String> = pts.iter().map(|p| format!("({})", pt(p))).collect();
                format!("MULTIPOINT ({})", corps.join(", "))
            }
            Self::Ligne(pts) => format!("LINESTRING {}", liste(pts)),
            Self::MultiLigne(lignes) => format!("MULTILINESTRING {}", anneaux(lignes)),
            Self::Polygone(lignes) => format!("POLYGON {}", anneaux(lignes)),
            Self::MultiPolygone(polys) => {
                let corps: Vec<String> = polys.iter().map(|p| anneaux(p)).collect();
                format!("MULTIPOLYGON ({})", corps.join(", "))
            }
        }
    }
}

/// Valeur d'un attribut SIG.
#[derive(Clone, Debug, PartialEq)]
pub enum Valeur {
    Nulle,
    Bool(bool),
    Nombre(f64),
    Texte(String),
}

impl Valeur {
    /// Vrai si la valeur est absente ou vide.
    pub fn est_vide(&self) -> bool {
        match self {
            Self::Nulle => true,
            Self::Texte(s) => s.trim().is_empty(),
            Self::Bool(_) | Self::Nombre(_) => false,
        }
    }

    /// Convertit en nombre si la valeur est numérique (virgule décimale acceptée).
    pub fn en_nombre(&self) -> Option<f64> {
        match self {
            Self::Nombre(x) if x.is_finite() => Some(*x),
            Self::Texte(s) => {
                let t = s.trim();
                if t.is_empty() {
                    None
                } else {
                    t.replace(',', ".")
                        .parse::<f64>()
                        .ok()
                        .filter(|x| x.is_finite())
                }
            }
            Self::Nulle | Self::Bool(_) | Self::Nombre(_) => None,
        }
    }

    /// Formate à la française pour les étiquettes (2 décimales au plus, sans séparateur des milliers sous 10 000).
    pub fn formater(&self) -> String {
        match self {
            Self::Nulle => String::new(),
            Self::Bool(b) => if *b { "oui" } else { "non" }.to_owned(),
            Self::Nombre(x) => formater_nombre_fr(*x),
            Self::Texte(s) => s.clone(),
        }
    }

    /// Texte complet pour un champ de saisie ou une cellule CSV : toutes les décimales, virgule décimale,
    /// sans séparateur de milliers.
    pub fn texte_saisie(&self) -> String {
        match self {
            Self::Nulle => String::new(),
            Self::Bool(b) => if *b { "oui" } else { "non" }.to_owned(),
            Self::Nombre(x) => x.to_string().replace('.', ","),
            Self::Texte(s) => s.clone(),
        }
    }

    /// Interprète une chaîne saisie ou lue depuis un CSV : vide → `Nulle`, nombre (hors codes commençant par `0`
    /// comme « 012 ») → `Nombre`, sinon `Texte`.
    pub fn depuis_texte_saisi(s: &str) -> Self {
        let t = s.trim();
        if t.is_empty() {
            return Self::Nulle;
        }
        if est_nombre_canonique(t)
            && let Ok(n) = t.replace(',', ".").parse::<f64>()
            && n.is_finite()
        {
            return Self::Nombre(n);
        }
        Self::Texte(t.to_owned())
    }
}

fn est_nombre_canonique(t: &str) -> bool {
    let chiffres = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let s = t.strip_prefix('-').unwrap_or(t);
    let (entier, decimales) = match s.split_once(['.', ',']) {
        Some((entier, decimales)) => (entier, Some(decimales)),
        None => (s, None),
    };
    chiffres(entier)
        && (entier == "0" || !entier.starts_with('0'))
        && decimales.is_none_or(chiffres)
}

/// Nombre à la française, à 2 décimales au plus : « 12 345,68 », « -3,5 ».
fn formater_nombre_fr(x: f64) -> String {
    if !x.is_finite() {
        return String::new();
    }
    // Au-delà, les centièmes ne sont plus représentables et `x * 100.0` finirait par déborder.
    let arrondi = if x.abs() < 1e13 {
        (x * 100.0).round() / 100.0
    } else {
        x
    };
    let texte = format!("{:.2}", arrondi.abs());
    let (entier, decimales) = texte.split_once('.').unwrap_or((&texte, ""));
    let decimales = decimales.trim_end_matches('0');
    let mut sortie = String::new();
    if arrondi < 0.0 {
        sortie.push('-');
    }
    for (i, chiffre) in entier.chars().enumerate() {
        if i > 0 && entier.len() > 4 && (entier.len() - i).is_multiple_of(3) {
            sortie.push(' ');
        }
        sortie.push(chiffre);
    }
    if !decimales.is_empty() {
        sortie.push(',');
        sortie.push_str(decimales);
    }
    sortie
}

/// Recalage d'un objet dans une photo Panoramax, fait à la main ou par le relevé d'objets.
#[derive(Clone, Debug, PartialEq)]
pub struct Recalage {
    /// Décalage `(lacet, tangage)` en radians.
    pub decalage: [f64; 2],
    /// Position `[lon, lat]` de la photo lors du recalage.
    pub position: Option<[f64; 2]>,
    /// Identifiant de séquence de la photo.
    pub sequence: Option<String>,
    /// Fait par le relevé d'objets, au pied visé, et non à la main.
    pub automatique: bool,
}

/// Un objet de la couche SIG.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjetSig {
    pub id: usize,
    /// Membre `id` du Feature GeoJSON lu, réécrit tel quel à l'export.
    pub id_origine: Option<serde_json::Value>,
    pub geometrie: Geometrie,
    pub attributs: BTreeMap<String, Valeur>,
    pub recalages: BTreeMap<String, Recalage>,
}

impl ObjetSig {
    /// Nom d'affichage dans la fiche : colonne `id` ou `nom` (insensible à la casse, non vide), sinon `index + 1`.
    pub fn nom_affichage(&self, index: usize) -> String {
        for cible in ["id", "nom"] {
            if let Some(val) = self
                .attributs
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(cible))
                .map(|(_, v)| v.formater())
                .filter(|t| !t.trim().is_empty())
            {
                return val;
            }
        }
        (index + 1).to_string()
    }

    /// Premier sommet de la géométrie de l'objet.
    pub fn premier_sommet(&self) -> Option<PointGeo> {
        let mut premier = None;
        self.geometrie.pour_chaque_point(&mut |p| {
            if premier.is_none() {
                premier = Some(p);
            }
        });
        premier
    }

    /// Photo où l'objet a été recalé, pour l'y montrer : à la main d'abord, puis la plus proche de lui.
    pub fn photo_de_recalage(&self) -> Option<&str> {
        let objet = self.premier_sommet()?.lon_lat();
        let distance = |recalage: &Recalage| {
            recalage.position.map_or(f64::INFINITY, |[lon, lat]| {
                let photo = vers_local(LonLat { lon, lat }, objet);
                photo.est.hypot(photo.nord)
            })
        };
        self.recalages
            .iter()
            .min_by(|(_, a), (_, b)| {
                let manuel_d_abord = a.automatique.cmp(&b.automatique);
                manuel_d_abord.then(distance(a).total_cmp(&distance(b)))
            })
            .map(|(photo, _)| photo.as_str())
    }
}

/// Attributs formatés d'un objet pour sa fiche PDF, dans l'ordre des `colonnes` demandées, avec suffixes
/// d'étiquettes éventuels (`etiquette1` prioritaire sur `etiquette2`).
pub fn attributs_fiche(
    objet: &ObjetSig,
    colonnes: &[String],
    style: &style::StyleCouche,
) -> Vec<(String, String)> {
    let suffixe_pour = |col: &str| -> Option<&str> {
        for reglage in [&style.etiquette1, &style.etiquette2] {
            if reglage.colonne == col {
                let s = reglage.suffixe.trim();
                if !s.is_empty() {
                    return Some(s);
                }
            }
        }
        None
    };

    colonnes
        .iter()
        .map(|col| {
            let texte = objet
                .attributs
                .get(col)
                .map_or_else(String::new, Valeur::formater);
            let valeur = match suffixe_pour(col) {
                Some(s) if !texte.is_empty() => format!("{texte} {s}"),
                _ => texte,
            };
            (col.clone(), valeur)
        })
        .collect()
}

/// Système de coordonnées reconnu à l'import.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Crs {
    Wgs84,
    Lambert93,
}

impl Crs {
    pub fn nom(self) -> &'static str {
        match self {
            Self::Wgs84 => "WGS 84",
            Self::Lambert93 => "Lambert 93",
        }
    }
}

/// Couche SIG complète, en mémoire.
#[derive(Clone, Debug, PartialEq)]
pub struct CoucheSig {
    pub objets: Vec<ObjetSig>,
    pub colonnes: Vec<String>,
    pub crs_origine: Crs,
    /// Features GeoJSON non affichables (géométrie nulle, vide ou `GeometryCollection`), en WGS 84,
    /// réécrits à l'export GeoJSON.
    pub entites_gardees: Vec<serde_json::Value>,
    /// Nombre d'objets du fichier non affichés, faute de géométrie lisible.
    pub nb_ignores: usize,
}

impl CoucheSig {
    /// Emprise de chaque objet, dans l'ordre de la couche.
    pub fn emprises(&self) -> Vec<Option<EmpriseWgs84>> {
        self.objets.iter().map(|o| o.geometrie.emprise()).collect()
    }

    /// Emprise globale de la couche en WGS 84.
    pub fn emprise(&self) -> Option<EmpriseWgs84> {
        let mut emprise: Option<EmpriseWgs84> = None;
        for objet in &self.objets {
            if let Some(e) = objet.geometrie.emprise() {
                emprise = Some(match emprise {
                    None => e,
                    Some(courante) => EmpriseWgs84 {
                        lon_min: courante.lon_min.min(e.lon_min),
                        lat_min: courante.lat_min.min(e.lat_min),
                        lon_max: courante.lon_max.max(e.lon_max),
                        lat_max: courante.lat_max.max(e.lat_max),
                    },
                });
            }
        }
        emprise
    }

    /// Ajoute une colonne à la liste si elle n'existe pas encore.
    pub fn assurer_colonne(&mut self, nom: &str) {
        if !self.colonnes.iter().any(|c| c == nom) {
            self.colonnes.push(nom.to_owned());
        }
    }

    /// Ajoute un champ à tous les objets, vide sauf une colonne « id » : ils y sont numérotés dans l'ordre de la couche.
    pub fn ajouter_un_champ(&mut self, nom: &str) {
        self.assurer_colonne(nom);
        if !est_colonne_d_identifiants(nom) {
            return;
        }
        let Some(premier) = numero_entier(&self.identifiant_suivant(nom)) else {
            return;
        };
        for (numero, objet) in (premier..).zip(&mut self.objets) {
            objet
                .attributs
                .insert(nom.to_owned(), Valeur::Nombre(numero as f64));
        }
    }

    /// Valeurs déjà saisies dans une colonne, sans doublon, de la plus fréquente à la plus rare.
    pub fn valeurs_saisies(&self, colonne: &str) -> Vec<Valeur> {
        let mut comptes: BTreeMap<String, (usize, &Valeur)> = BTreeMap::new();
        for objet in &self.objets {
            if let Some(valeur) = objet.attributs.get(colonne).filter(|v| !v.est_vide()) {
                comptes
                    .entry(valeur.texte_saisie())
                    .or_insert((0, valeur))
                    .0 += 1;
            }
        }
        let mut valeurs: Vec<(usize, &Valeur)> = comptes.into_values().collect();
        // Tri stable : à fréquence égale, l'ordre alphabétique reste.
        valeurs.sort_by_key(|&(compte, _)| std::cmp::Reverse(compte));
        valeurs
            .into_iter()
            .map(|(_, valeur)| valeur.clone())
            .collect()
    }

    /// Numéro à proposer dans une colonne d'identifiants : le plus grand plus un, écrit comme lui (« 012 » donne
    /// « 013 ») ; 1 si la colonne est vide, `Nulle` si elle ne contient aucun nombre entier.
    fn identifiant_suivant(&self, colonne: &str) -> Valeur {
        let affiches = self
            .objets
            .iter()
            .filter_map(|objet| objet.attributs.get(colonne).cloned());
        let gardes = self.entites_gardees.iter().filter_map(|entite| {
            match entite.get("properties")?.get(colonne)? {
                serde_json::Value::Number(n) => n.as_f64().map(Valeur::Nombre),
                serde_json::Value::String(s) => Some(Valeur::Texte(s.clone())),
                _ => None,
            }
        });
        let valeurs: Vec<Valeur> = affiches.chain(gardes).filter(|v| !v.est_vide()).collect();
        if valeurs.is_empty() {
            return Valeur::Nombre(1.0);
        }
        valeurs
            .iter()
            .filter_map(|valeur| Some((numero_entier(valeur)?, valeur)))
            .max_by_key(|&(numero, _)| numero)
            .map_or(Valeur::Nulle, |(numero, valeur)| match valeur {
                Valeur::Texte(texte) => {
                    let largeur = texte.trim().len();
                    Valeur::Texte(format!("{:0largeur$}", numero + 1))
                }
                _ => Valeur::Nombre((numero + 1) as f64),
            })
    }

    /// Ajoute un nouveau point à la couche, ses champs à `Nulle` sauf une colonne « id », qui reçoit le numéro suivant ;
    /// retourne son indice.
    pub fn ajouter_point(&mut self, position: LonLat) -> usize {
        let prochain_id = self.objets.iter().map(|o| o.id).max().map_or(0, |m| m + 1);
        let mut attributs = BTreeMap::new();
        for col in &self.colonnes {
            let valeur = if est_colonne_d_identifiants(col) {
                self.identifiant_suivant(col)
            } else {
                Valeur::Nulle
            };
            attributs.insert(col.clone(), valeur);
        }
        self.objets.push(ObjetSig {
            id: prochain_id,
            id_origine: None,
            geometrie: Geometrie::Point(PointGeo {
                lon: position.lon,
                lat: position.lat,
                z: None,
            }),
            attributs,
            recalages: BTreeMap::new(),
        });
        self.objets.len() - 1
    }

    /// Supprime l'objet à l'indice donné ; retourne `true` s'il existait.
    pub fn supprimer_objet(&mut self, index: usize) -> bool {
        if index < self.objets.len() {
            self.objets.remove(index);
            true
        } else {
            false
        }
    }

    /// Résumé des types géométriques présents (ex. « Points », « Lignes et polygones »).
    pub fn resume_geometries(&self) -> String {
        let mut types = BTreeSet::new();
        for objet in &self.objets {
            types.insert(objet.geometrie.nom_type());
        }
        let liste: Vec<&str> = types.into_iter().collect();
        liste.join(", ")
    }
}

/// Détecte le système de coordonnées à partir du nom déclaré (code ou WKT) et d'un premier sommet.
pub fn detecter_crs(nom_crs: Option<&str>, premier: (f64, f64)) -> Result<Crs, String> {
    let nom = nom_crs.unwrap_or("").trim();
    let maj = nom.to_ascii_uppercase();
    if est_nom_lambert93(&maj) {
        return Ok(Crs::Lambert93);
    }
    let (x, y) = premier;
    let en_degres = x.abs() <= 180.0 && y.abs() <= 90.0;
    if en_degres && est_nom_rgf93_geographique(&maj) {
        return Ok(Crs::Wgs84);
    }
    if nom.is_empty() || maj.contains("4326") || maj.contains("CRS84") || maj.contains("WGS_1984") {
        if en_degres {
            return Ok(Crs::Wgs84);
        }
        if x > 0.0 && x < 1.3e6 && y > 6.0e6 && y < 7.2e6 {
            return Ok(Crs::Lambert93);
        }
    }
    let detail = if nom.is_empty() {
        "coordonnées en mètres inconnues"
    } else if nom.contains('[') {
        // WKT : son premier nom entre guillemets suffit à le reconnaître.
        nom.split('"').nth(1).unwrap_or(nom)
    } else {
        nom
    };
    Err(format!(
        "système de coordonnées non pris en charge ({detail}) : WGS 84 ou Lambert 93"
    ))
}

/// Majuscules, lettres et chiffres seulement : ignore les variantes d'écriture d'un nom de système.
fn normaliser_nom_crs(maj: &str) -> String {
    maj.chars().filter(char::is_ascii_alphanumeric).collect()
}

fn est_nom_lambert93(maj: &str) -> bool {
    let nom = normaliser_nom_crs(maj);
    maj.contains("2154")
        || nom.contains("LAMBERT93")
        || (nom.contains("FALSEEASTING700000") && nom.contains("FALSENORTHING6600000"))
}

fn est_nom_rgf93_geographique(maj: &str) -> bool {
    let nom = normaliser_nom_crs(maj);
    maj.contains("4171")
        || (maj.contains("GEOGCS")
            && !maj.contains("PROJCS")
            && (nom.contains("RGF93") || nom.contains("RGF1993")))
}

/// Convertit un sommet `(x, y, z)` depuis `crs` vers WGS 84.
pub fn convertir_point(x: f64, y: f64, z: Option<f64>, crs: Crs) -> PointGeo {
    let z = z.filter(|v| v.is_finite());
    match crs {
        Crs::Wgs84 => PointGeo { lon: x, lat: y, z },
        Crs::Lambert93 => {
            let p = lambert93_vers_wgs84(Point2 { x, y });
            PointGeo {
                lon: p.lon,
                lat: p.lat,
                z,
            }
        }
    }
}

/// Vérifie qu'une chaîne a la forme d'un UUID (36 caractères hexadécimaux et tirets).
pub fn est_uuid(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

/// Décode un texte en UTF-8 strict, sinon en Windows-1252 (CSV ou DBF enregistré sous Windows).
pub fn decoder_texte_utf8_ou_win1252(octets: &[u8]) -> String {
    let texte = match std::str::from_utf8(octets) {
        Ok(s) => s.to_owned(),
        Err(_) => octets.iter().map(|&b| octet_win1252(b)).collect(),
    };
    texte.strip_prefix('\u{FEFF}').unwrap_or(&texte).to_owned()
}

fn octet_win1252(b: u8) -> char {
    match b {
        0x80 => '\u{20AC}',
        0x82 => '\u{201A}',
        0x83 => '\u{0192}',
        0x84 => '\u{201E}',
        0x85 => '\u{2026}',
        0x86 => '\u{2020}',
        0x87 => '\u{2021}',
        0x88 => '\u{02C6}',
        0x89 => '\u{2030}',
        0x8A => '\u{0160}',
        0x8B => '\u{2039}',
        0x8C => '\u{0152}',
        0x8E => '\u{017D}',
        0x91 => '\u{2018}',
        0x92 => '\u{2019}',
        0x93 => '\u{201C}',
        0x94 => '\u{201D}',
        0x95 => '\u{2022}',
        0x96 => '\u{2013}',
        0x97 => '\u{2014}',
        0x98 => '\u{02DC}',
        0x99 => '\u{2122}',
        0x9A => '\u{0161}',
        0x9B => '\u{203A}',
        0x9C => '\u{0153}',
        0x9E => '\u{017E}',
        0x9F => '\u{0178}',
        _ => char::from(b),
    }
}

fn est_colonne_d_identifiants(nom: &str) -> bool {
    nom.trim().eq_ignore_ascii_case("id")
}

/// Numéro entier positif d'une valeur, écrit en chiffres seuls ou en nombre.
fn numero_entier(valeur: &Valeur) -> Option<u64> {
    /// Au-delà, un nombre à virgule flottante ne distingue plus deux entiers voisins.
    const ENTIER_MAX: u64 = 1 << 53;
    let numero = match valeur {
        Valeur::Nombre(x) if *x >= 0.0 && x.fract() == 0.0 => *x as u64,
        Valeur::Texte(texte) => {
            let texte = texte.trim();
            let en_chiffres = texte.bytes().all(|octet| octet.is_ascii_digit());
            en_chiffres.then(|| texte.parse().ok()).flatten()?
        }
        _ => return None,
    };
    (numero < ENTIER_MAX).then_some(numero)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Identifiant d'un point ajouté à une couche dont la colonne « ID » contient `presents`.
    fn identifiant_propose(presents: &[Valeur]) -> Valeur {
        let mut couche = CoucheSig {
            objets: Vec::new(),
            colonnes: vec!["ID".to_owned(), "type".to_owned()],
            crs_origine: Crs::Wgs84,
            entites_gardees: Vec::new(),
            nb_ignores: 0,
        };
        let position = LonLat {
            lon: 4.8,
            lat: 47.0,
        };
        for valeur in presents {
            let index = couche.ajouter_point(position);
            couche.objets[index]
                .attributs
                .insert("ID".to_owned(), valeur.clone());
        }
        let index = couche.ajouter_point(position);
        assert_eq!(couche.objets[index].attributs["type"], Valeur::Nulle);
        couche.objets[index].attributs["ID"].clone()
    }

    #[test]
    fn un_point_ajoute_recoit_l_identifiant_suivant() {
        let texte = |s: &str| Valeur::Texte(s.to_owned());
        let nombre = Valeur::Nombre;
        assert_eq!(identifiant_propose(&[]), nombre(1.0));
        assert_eq!(
            identifiant_propose(&[nombre(7.0), nombre(41.0), Valeur::Nulle, nombre(12.0)]),
            nombre(42.0)
        );
        assert_eq!(
            identifiant_propose(&[texte("009"), texte("A15")]),
            texte("010")
        );
        assert_eq!(identifiant_propose(&[texte("A15")]), Valeur::Nulle);
    }

    #[test]
    fn un_champ_id_ajoute_numerote_les_objets_presents() {
        let mut couche = CoucheSig {
            objets: Vec::new(),
            colonnes: vec!["type".to_owned()],
            crs_origine: Crs::Wgs84,
            entites_gardees: Vec::new(),
            nb_ignores: 0,
        };
        let position = LonLat {
            lon: 4.8,
            lat: 47.0,
        };
        couche.ajouter_point(position);
        couche.ajouter_point(position);
        couche.ajouter_un_champ("hauteur");
        couche.ajouter_un_champ("Id");
        couche.ajouter_point(position);
        let ids: Vec<&Valeur> = couche.objets.iter().map(|o| &o.attributs["Id"]).collect();
        assert_eq!(ids, [1.0, 2.0, 3.0].map(Valeur::Nombre).each_ref());
        assert!(couche.valeurs_saisies("hauteur").is_empty());
    }

    #[test]
    fn l_identifiant_suivant_compte_les_objets_non_affiches() {
        let mut couche = CoucheSig {
            objets: Vec::new(),
            colonnes: vec!["id".to_owned()],
            crs_origine: Crs::Wgs84,
            entites_gardees: vec![serde_json::json!({"properties": {"id": 8}})],
            nb_ignores: 1,
        };
        let index = couche.ajouter_point(LonLat {
            lon: 4.8,
            lat: 47.0,
        });
        assert_eq!(couche.objets[index].attributs["id"], Valeur::Nombre(9.0));
    }

    #[test]
    fn les_valeurs_saisies_viennent_de_la_plus_frequente_a_la_plus_rare() {
        let mut couche = CoucheSig {
            objets: Vec::new(),
            colonnes: vec!["type".to_owned()],
            crs_origine: Crs::Wgs84,
            entites_gardees: Vec::new(),
            nb_ignores: 0,
        };
        for texte in ["B14", "AB4", "AB4", "", "A1"] {
            let index = couche.ajouter_point(LonLat {
                lon: 4.8,
                lat: 47.0,
            });
            let valeur = Valeur::depuis_texte_saisi(texte);
            couche.objets[index]
                .attributs
                .insert("type".to_owned(), valeur);
        }
        let textes: Vec<String> = couche
            .valeurs_saisies("type")
            .iter()
            .map(Valeur::texte_saisie)
            .collect();
        assert_eq!(textes, ["AB4", "A1", "B14"]);
        assert!(couche.valeurs_saisies("absente").is_empty());
    }

    #[test]
    fn formatage_nombres_francais() {
        assert_eq!(Valeur::Nombre(1985.0).formater(), "1985");
        assert_eq!(Valeur::Nombre(12345.678).formater(), "12 345,68");
        assert_eq!(Valeur::Nombre(-3.5).formater(), "-3,5");
        assert_eq!(Valeur::Nombre(1.05).formater(), "1,05");
        assert_eq!(Valeur::Nombre(-0.001).formater(), "0");
        let tres_grand = format!("100{}", "_000".repeat(6)).replace('_', " ");
        assert_eq!(Valeur::Nombre(1e20).formater(), tres_grand);
        assert!(Valeur::Nombre(-1e300).formater().starts_with("-1"));
        assert_eq!(Valeur::Bool(true).formater(), "oui");
    }

    #[test]
    fn interpretation_texte_saisi() {
        assert_eq!(Valeur::depuis_texte_saisi("  "), Valeur::Nulle);
        assert_eq!(Valeur::depuis_texte_saisi("42,5"), Valeur::Nombre(42.5));
        assert_eq!(
            Valeur::depuis_texte_saisi("012"),
            Valeur::Texte("012".to_owned())
        );
    }

    #[test]
    fn la_photo_d_un_objet_est_celle_recalee_a_la_main_puis_la_plus_proche() {
        let recalage = |lat: f64, automatique: bool| Recalage {
            decalage: [0.0, 0.0],
            position: Some([4.8, lat]),
            sequence: None,
            automatique,
        };
        let mut objet = ObjetSig {
            id: 0,
            id_origine: None,
            geometrie: Geometrie::Point(PointGeo {
                lon: 4.8,
                lat: 47.0,
                z: None,
            }),
            attributs: BTreeMap::new(),
            recalages: BTreeMap::from([
                ("a".to_owned(), recalage(47.0003, true)),
                ("b".to_owned(), recalage(47.0001, true)),
            ]),
        };
        assert_eq!(objet.photo_de_recalage(), Some("b"));
        objet
            .recalages
            .insert("c".to_owned(), recalage(47.0009, false));
        assert_eq!(objet.photo_de_recalage(), Some("c"));
    }

    #[test]
    fn detection_crs_auto() {
        assert_eq!(detecter_crs(None, (5.04, 47.32)).unwrap(), Crs::Wgs84);
        assert_eq!(
            detecter_crs(None, (854_000.0, 6_692_000.0)).unwrap(),
            Crs::Lambert93
        );
        assert!(detecter_crs(Some("EPSG:3857"), (500_000.0, 5_000_000.0)).is_err());
    }

    #[test]
    fn prj_lambert93_reconnus_et_autres_lambert_refuses() {
        let esri = r#"PROJCS["RGF_1993_Lambert_93",GEOGCS["GCS_RGF_1993",DATUM["D_RGF_1993",SPHEROID["GRS_1980",6378137.0,298.257222101]],PRIMEM["Greenwich",0.0],UNIT["Degree",0.0174532925199433]],PROJECTION["Lambert_Conformal_Conic"],PARAMETER["False_Easting",700000.0],PARAMETER["False_Northing",6600000.0],PARAMETER["Central_Meridian",3.0],PARAMETER["Standard_Parallel_1",49.0],PARAMETER["Standard_Parallel_2",44.0],PARAMETER["Latitude_Of_Origin",46.5],UNIT["Meter",1.0]]"#;
        let metres = (854_000.0, 6_692_000.0);
        for nom in [esri, "RGF93 / Lambert-93", "urn:ogc:def:crs:EPSG::2154"] {
            assert_eq!(detecter_crs(Some(nom), metres), Ok(Crs::Lambert93), "{nom}");
        }

        let cc47 = r#"PROJCS["RGF93_CC47",GEOGCS["GCS_RGF_1993",DATUM["D_RGF_1993",SPHEROID["GRS_1980",6378137.0,298.257222101]]],PROJECTION["Lambert_Conformal_Conic"],PARAMETER["False_Easting",1700000.0],PARAMETER["False_Northing",6200000.0],UNIT["Meter",1.0]]"#;
        let erreur = detecter_crs(Some(cc47), (1_854_000.0, 6_292_000.0)).unwrap_err();
        assert!(erreur.contains("(RGF93_CC47)"), "{erreur}");
        assert!(detecter_crs(Some("NTF / Lambert zone II"), metres).is_err());
    }

    #[test]
    fn rgf93_geographique_accepte_comme_wgs84() {
        let esri = r#"GEOGCS["GCS_RGF_1993",DATUM["D_RGF_1993",SPHEROID["GRS_1980",6378137.0,298.257222101]],PRIMEM["Greenwich",0.0],UNIT["Degree",0.0174532925199433]]"#;
        for nom in [esri, "EPSG:4171"] {
            assert_eq!(
                detecter_crs(Some(nom), (5.04, 47.32)),
                Ok(Crs::Wgs84),
                "{nom}"
            );
        }
    }

    #[test]
    fn texte_saisie_aller_retour() {
        let cas = [
            (Valeur::Nombre(12.3456), "12,3456"),
            (Valeur::Nombre(12345.0), "12345"),
            (Valeur::Nombre(1.05), "1,05"),
            (Valeur::Nombre(-0.5), "-0,5"),
            (Valeur::Texte("mur haut".to_owned()), "mur haut"),
        ];
        for (valeur, texte) in cas {
            assert_eq!(valeur.texte_saisie(), texte);
            assert_eq!(Valeur::depuis_texte_saisi(texte), valeur);
        }
    }
}
