// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Couches vectorielles SIG : import (GeoJSON, Shapefile, CSV), export (GeoJSON, CSV), style, filtres et
//! projection dans les photos Panoramax.
//!
//! Porté de `web-measures` (`src/couche.js`, `src/objets.js` et `py/web_app.py::overlay_marks`).

pub mod csv;
pub mod geojson;
pub mod projection;
pub mod shapefile;
pub mod style;

use std::collections::{BTreeMap, BTreeSet};

use geo::Point2;
use geo::geodesie::{EmpriseWgs84, LonLat, lambert93_vers_wgs84};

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
    let s = t.strip_prefix('-').unwrap_or(t);
    let Some((entier, frac)) = s.split_once('.').or_else(|| s.split_once(',')).map_or_else(
        || Some((s, "")),
        |(e, f)| (!f.is_empty() && f.bytes().all(|b| b.is_ascii_digit())).then_some((e, f)),
    ) else {
        return false;
    };
    let _ = frac;
    if entier == "0" {
        return true;
    }
    let mut octets = entier.bytes();
    let Some(premier) = octets.next() else {
        return false;
    };
    matches!(premier, b'1'..=b'9') && octets.all(|b| b.is_ascii_digit())
}

fn formater_nombre_fr(x: f64) -> String {
    if !x.is_finite() {
        return String::new();
    }
    let arrondi = (x * 100.0).round() / 100.0;
    let abs = arrondi.abs();
    let negatif = arrondi < 0.0;
    let entier = abs.trunc() as u64;
    let centiemes = ((abs - entier as f64) * 100.0).round() as u64;
    let mut partie_ent = entier.to_string();
    if entier >= 10_000 {
        let mut regroupe = String::with_capacity(partie_ent.len() + 4);
        for (i, ch) in partie_ent.chars().rev().enumerate() {
            if i > 0 && i % 3 == 0 {
                regroupe.push(' ');
            }
            regroupe.push(ch);
        }
        partie_ent = regroupe.chars().rev().collect();
    }
    let mut sortie = String::new();
    if negatif && (entier > 0 || centiemes > 0) {
        sortie.push('-');
    }
    sortie.push_str(&partie_ent);
    if centiemes > 0 {
        sortie.push(',');
        if centiemes.is_multiple_of(10) {
            sortie.push(char::from(b'0' + (centiemes / 10) as u8));
        } else {
            sortie.push(char::from(b'0' + (centiemes / 10) as u8));
            sortie.push(char::from(b'0' + (centiemes % 10) as u8));
        }
    }
    sortie
}

/// Recalage manuel d'un objet dans une photo Panoramax.
///
/// Format compatible avec le membre `recalages` de `web-measures`.
#[derive(Clone, Debug, PartialEq)]
pub struct Recalage {
    /// Décalage `(lacet, tangage)` en radians.
    pub decalage: [f64; 2],
    /// Position `[lon, lat]` de la photo lors du recalage.
    pub position: Option<[f64; 2]>,
    /// Identifiant de séquence de la photo.
    pub sequence: Option<String>,
}

/// Un objet de la couche SIG.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjetSig {
    pub id: usize,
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
}

impl CoucheSig {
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

    /// Ajoute un nouveau point à la couche avec tous les champs existants à `Nulle` ; retourne son indice.
    pub fn ajouter_point(&mut self, position: LonLat) -> usize {
        let prochain_id = self.objets.iter().map(|o| o.id).max().map_or(0, |m| m + 1);
        let mut attributs = BTreeMap::new();
        for col in &self.colonnes {
            attributs.insert(col.clone(), Valeur::Nulle);
        }
        self.objets.push(ObjetSig {
            id: prochain_id,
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

/// Détecte le système de coordonnées à partir du nom déclaré et d'un premier sommet.
pub fn detecter_crs(nom_crs: Option<&str>, premier: (f64, f64)) -> Result<Crs, String> {
    let nom = nom_crs.unwrap_or("").trim();
    let maj = nom.to_ascii_uppercase();
    if maj.contains("2154")
        || maj.contains("LAMBERT_CONFORMAL_CONIC")
        || maj.contains("RGF93")
        || maj.contains("RGF_1993")
    {
        return Ok(Crs::Lambert93);
    }
    if nom.is_empty() || maj.contains("4326") || maj.contains("CRS84") || maj.contains("WGS_1984") {
        let (x, y) = premier;
        if x.abs() <= 180.0 && y.abs() <= 90.0 {
            return Ok(Crs::Wgs84);
        }
        if x > 0.0 && x < 1.3e6 && y > 6.0e6 && y < 7.2e6 {
            return Ok(Crs::Lambert93);
        }
    }
    let detail = if nom.is_empty() {
        "coordonnées en mètres inconnues"
    } else {
        nom
    };
    Err(format!(
        "système de coordonnées non pris en charge ({detail}) : WGS 84 ou Lambert 93"
    ))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formatage_nombres_francais() {
        assert_eq!(Valeur::Nombre(1985.0).formater(), "1985");
        assert_eq!(Valeur::Nombre(12345.678).formater(), "12 345,68");
        assert_eq!(Valeur::Nombre(-3.5).formater(), "-3,5");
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
    fn detection_crs_auto() {
        assert_eq!(detecter_crs(None, (5.04, 47.32)).unwrap(), Crs::Wgs84);
        assert_eq!(
            detecter_crs(None, (854_000.0, 6_692_000.0)).unwrap(),
            Crs::Lambert93
        );
        assert!(detecter_crs(Some("EPSG:3857"), (500_000.0, 5_000_000.0)).is_err());
    }
}
