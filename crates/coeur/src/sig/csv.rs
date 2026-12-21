// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Lecture et écriture CSV (séparateur auto-détecté à l'import, tableur français `;` et virgule décimale à l'export).

use std::collections::BTreeMap;

use super::{
    CoucheSig, Crs, Geometrie, ObjetSig, Valeur, convertir_point, decoder_texte_utf8_ou_win1252,
    detecter_crs,
};

const NOMS_WKT: &[&str] = &["wkt", "geometry", "geometrie", "geom", "the_geom"];
const NOMS_X: &[&str] = &[
    "x",
    "lon",
    "lng",
    "long",
    "longitude",
    "x_l93",
    "xl93",
    "coord_x",
    "easting",
];
const NOMS_Y: &[&str] = &[
    "y", "lat", "latitude", "y_l93", "yl93", "coord_y", "northing",
];

/// Lit un fichier CSV (UTF-8 ou Windows-1252) avec colonnes `X`/`Y`, `lon`/`lat` ou `wkt`.
pub fn lire_csv(octets: &[u8]) -> Result<CoucheSig, String> {
    let texte = decoder_texte_utf8_ou_win1252(octets);
    let lignes = decouper_lignes_csv(&texte);
    let Some((entete, corps)) = lignes.split_first() else {
        return Err("CSV vide".to_owned());
    };
    if corps.is_empty() {
        return Err("CSV vide".to_owned());
    }
    let noms: Vec<String> = entete.iter().map(|h| h.trim().to_owned()).collect();
    let trouver = |cibles: &[&str]| -> Option<usize> {
        noms.iter()
            .position(|h| cibles.contains(&normaliser_entete(h).as_str()))
    };

    let idx_wkt = trouver(NOMS_WKT);
    let idx_x = trouver(NOMS_X);
    let idx_y = trouver(NOMS_Y);
    if idx_wkt.is_none() && (idx_x.is_none() || idx_y.is_none()) {
        return Err("colonnes de position introuvables : X et Y, lon et lat, ou wkt".to_owned());
    }

    let mut bruts: Vec<(GeometrieBrute, BTreeMap<String, Valeur>)> = Vec::new();
    let mut premier_sommet: Option<(f64, f64)> = None;

    for cellules in corps {
        let geom = if let Some(w) = idx_wkt {
            cellules.get(w).and_then(|s| parser_wkt(s))
        } else if let (Some(ix), Some(iy)) = (idx_x, idx_y) {
            let x = cellules.get(ix).and_then(|s| parser_nombre_cellule(s));
            let y = cellules.get(iy).and_then(|s| parser_nombre_cellule(s));
            match (x, y) {
                (Some(x), Some(y)) => Some(GeometrieBrute::Point((x, y, None))),
                _ => None,
            }
        } else {
            None
        };
        let Some(geom) = geom else {
            continue;
        };
        if premier_sommet.is_none() {
            premier_sommet = geom.premier_sommet();
        }
        let mut attributs = BTreeMap::new();
        for (k, nom) in noms.iter().enumerate() {
            if Some(k) == idx_wkt || (idx_wkt.is_none() && (Some(k) == idx_x || Some(k) == idx_y)) {
                continue;
            }
            let val = cellules.get(k).map_or("", String::as_str);
            attributs.insert(nom.clone(), Valeur::depuis_texte_saisi(val));
        }
        bruts.push((geom, attributs));
    }

    let Some(premier) = premier_sommet else {
        return Err("aucun objet avec une géométrie".to_owned());
    };
    let crs = detecter_crs(None, premier)?;

    let colonnes: Vec<String> = noms
        .iter()
        .enumerate()
        .filter(|(k, _)| {
            Some(*k) != idx_wkt && !(idx_wkt.is_none() && (Some(*k) == idx_x || Some(*k) == idx_y))
        })
        .map(|(_, n)| n.clone())
        .collect();

    let objets = bruts
        .into_iter()
        .enumerate()
        .map(|(id, (g, attributs))| ObjetSig {
            id,
            geometrie: g.convertir(crs),
            attributs,
            recalages: BTreeMap::new(),
        })
        .collect();

    Ok(CoucheSig {
        objets,
        colonnes,
        crs_origine: crs,
    })
}

/// Exporte la couche en CSV (UTF-8 avec BOM, séparateur `;`, virgule décimale, `lon;lat` pour des points sinon `wkt`).
pub fn ecrire_csv(couche: &CoucheSig) -> String {
    let tous_points = couche.objets.iter().all(|o| o.geometrie.est_point());
    let mut sortie = String::from('\u{FEFF}');
    let mut entete: Vec<String> = couche.colonnes.iter().map(|c| echapper_csv(c)).collect();
    if tous_points {
        entete.push("lon".to_owned());
        entete.push("lat".to_owned());
    } else {
        entete.push("wkt".to_owned());
    }
    sortie.push_str(&entete.join(";"));
    sortie.push('\n');

    for objet in &couche.objets {
        let mut cellules: Vec<String> = couche
            .colonnes
            .iter()
            .map(|col| {
                let val = objet.attributs.get(col).unwrap_or(&Valeur::Nulle);
                echapper_csv(&formater_cellule_csv(val))
            })
            .collect();
        if tous_points {
            if let Geometrie::Point(p) = &objet.geometrie {
                cellules.push(echapper_csv(&p.lon.to_string().replace('.', ",")));
                cellules.push(echapper_csv(&p.lat.to_string().replace('.', ",")));
            } else {
                cellules.push(String::new());
                cellules.push(String::new());
            }
        } else {
            cellules.push(echapper_csv(&objet.geometrie.en_wkt()));
        }
        sortie.push_str(&cellules.join(";"));
        sortie.push('\n');
    }
    sortie
}

fn formater_cellule_csv(v: &Valeur) -> String {
    match v {
        Valeur::Nulle => String::new(),
        Valeur::Bool(b) => if *b { "oui" } else { "non" }.to_owned(),
        Valeur::Nombre(x) => x.to_string().replace('.', ","),
        Valeur::Texte(s) => s.clone(),
    }
}

fn echapper_csv(texte: &str) -> String {
    if texte.contains([';', '"', '\n', '\r']) {
        format!("\"{}\"", texte.replace('"', "\"\""))
    } else {
        texte.to_owned()
    }
}

fn normaliser_entete(s: &str) -> String {
    s.trim()
        .chars()
        .map(|c| match c.to_ascii_lowercase() {
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'à' | 'â' | 'ä' => 'a',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            autre => autre,
        })
        .collect()
}

fn parser_nombre_cellule(s: &str) -> Option<f64> {
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    t.replace(',', ".")
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}

fn decouper_lignes_csv(texte: &str) -> Vec<Vec<String>> {
    let premiere_ligne = texte.lines().next().unwrap_or("");
    let sep = [';', '\t', ',']
        .into_iter()
        .max_by_key(|&c| premiere_ligne.matches(c).count())
        .unwrap_or(';');

    let mut lignes = vec![Vec::new()];
    let mut cellule = String::new();
    let mut entre_guillemets = false;
    let mut chars = texte.chars().peekable();

    while let Some(c) = chars.next() {
        if entre_guillemets {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cellule.push('"');
                } else {
                    entre_guillemets = false;
                }
            } else {
                cellule.push(c);
            }
        } else if c == '"' {
            entre_guillemets = true;
        } else if c == sep {
            lignes.last_mut().expect("au moins une ligne").push(cellule);
            cellule = String::new();
        } else if c == '\n' || c == '\r' {
            if c == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            lignes.last_mut().expect("au moins une ligne").push(cellule);
            cellule = String::new();
            lignes.push(Vec::new());
        } else {
            cellule.push(c);
        }
    }
    lignes.last_mut().expect("au moins une ligne").push(cellule);
    lignes
        .into_iter()
        .filter(|r| r.iter().any(|v| !v.trim().is_empty()))
        .collect()
}

type SommetBrut = (f64, f64, Option<f64>);

enum GeometrieBrute {
    Point(SommetBrut),
    MultiPoint(Vec<SommetBrut>),
    Ligne(Vec<SommetBrut>),
    MultiLigne(Vec<Vec<SommetBrut>>),
    Polygone(Vec<Vec<SommetBrut>>),
    MultiPolygone(Vec<Vec<Vec<SommetBrut>>>),
}

impl GeometrieBrute {
    fn premier_sommet(&self) -> Option<(f64, f64)> {
        let p = match self {
            Self::Point(p) => *p,
            Self::MultiPoint(pts) | Self::Ligne(pts) => *pts.first()?,
            Self::MultiLigne(ls) | Self::Polygone(ls) => *ls.first()?.first()?,
            Self::MultiPolygone(ps) => *ps.first()?.first()?.first()?,
        };
        Some((p.0, p.1))
    }

    fn convertir(self, crs: Crs) -> Geometrie {
        let conv = |p: SommetBrut| convertir_point(p.0, p.1, p.2, crs);
        let conv_l = |pts: Vec<SommetBrut>| pts.into_iter().map(conv).collect();
        let conv_ls = |ls: Vec<Vec<SommetBrut>>| ls.into_iter().map(conv_l).collect();
        match self {
            Self::Point(p) => Geometrie::Point(conv(p)),
            Self::MultiPoint(pts) => Geometrie::MultiPoint(conv_l(pts)),
            Self::Ligne(pts) => Geometrie::Ligne(conv_l(pts)),
            Self::MultiLigne(ls) => Geometrie::MultiLigne(conv_ls(ls)),
            Self::Polygone(ls) => Geometrie::Polygone(conv_ls(ls)),
            Self::MultiPolygone(ps) => {
                Geometrie::MultiPolygone(ps.into_iter().map(conv_ls).collect())
            }
        }
    }
}

/// Parseur WKT (2D/Z/M/ZM) : `POINT`, `LINESTRING`, `POLYGON`, `MULTIPOINT`, `MULTILINESTRING`, `MULTIPOLYGON`.
fn parser_wkt(texte: &str) -> Option<GeometrieBrute> {
    let t = texte.trim();
    let debut_par = t.find('(')?;
    let entete = t[..debut_par].trim().to_ascii_uppercase();
    let corps = t[debut_par..].trim();
    if !corps.starts_with('(') || !corps.ends_with(')') {
        return None;
    }

    let mut mots = entete.split_whitespace();
    let mot_type = mots.next()?;
    let a_z = mots.any(|m| m == "Z" || m == "ZM");
    let interne = &corps[1..corps.len() - 1];

    match mot_type {
        "POINT" => Some(GeometrieBrute::Point(parser_sommet_wkt(interne, a_z)?)),
        "LINESTRING" => Some(GeometrieBrute::Ligne(parser_liste_sommets_wkt(
            interne, a_z,
        )?)),
        "POLYGON" => Some(GeometrieBrute::Polygone(parser_anneaux_wkt(interne, a_z)?)),
        "MULTIPOINT" => {
            let morceaux = separer_groupes_parentheses(interne);
            if morceaux.is_empty() {
                let pts = parser_liste_sommets_wkt(interne, a_z)?;
                Some(GeometrieBrute::MultiPoint(pts))
            } else {
                let pts = morceaux
                    .into_iter()
                    .map(|m| parser_sommet_wkt(m, a_z))
                    .collect::<Option<Vec<_>>>()?;
                Some(GeometrieBrute::MultiPoint(pts))
            }
        }
        "MULTILINESTRING" => Some(GeometrieBrute::MultiLigne(parser_anneaux_wkt(
            interne, a_z,
        )?)),
        "MULTIPOLYGON" => {
            let groupes = separer_groupes_parentheses(interne);
            let polys = groupes
                .into_iter()
                .map(|g| parser_anneaux_wkt(g, a_z))
                .collect::<Option<Vec<_>>>()?;
            (!polys.is_empty()).then_some(GeometrieBrute::MultiPolygone(polys))
        }
        _ => None,
    }
}

fn parser_sommet_wkt(texte: &str, _a_z: bool) -> Option<SommetBrut> {
    let mut vals = texte
        .split_whitespace()
        .filter_map(|v| v.parse::<f64>().ok().filter(|n| n.is_finite()));
    let x = vals.next()?;
    let y = vals.next()?;
    let z = vals.next();
    Some((x, y, z))
}

fn parser_liste_sommets_wkt(texte: &str, a_z: bool) -> Option<Vec<SommetBrut>> {
    let pts: Vec<SommetBrut> = texte
        .split(',')
        .map(|s| parser_sommet_wkt(s, a_z))
        .collect::<Option<Vec<_>>>()?;
    (!pts.is_empty()).then_some(pts)
}

fn parser_anneaux_wkt(texte: &str, a_z: bool) -> Option<Vec<Vec<SommetBrut>>> {
    let groupes = separer_groupes_parentheses(texte);
    let anneaux = groupes
        .into_iter()
        .map(|g| parser_liste_sommets_wkt(g, a_z))
        .collect::<Option<Vec<_>>>()?;
    (!anneaux.is_empty()).then_some(anneaux)
}

fn separer_groupes_parentheses(texte: &str) -> Vec<&str> {
    let mut groupes = Vec::new();
    let mut profondeur = 0usize;
    let mut debut = None;
    for (idx, ch) in texte.char_indices() {
        match ch {
            '(' => {
                if profondeur == 0 {
                    debut = Some(idx + 1);
                }
                profondeur += 1;
            }
            ')' if profondeur > 0 => {
                profondeur -= 1;
                if profondeur == 0
                    && let Some(d) = debut.take()
                {
                    groupes.push(&texte[d..idx]);
                }
            }
            _ => {}
        }
    }
    groupes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lecture_csv_lambert93_et_export() {
        let contenu = "nom;X;Y;code\nBorne;700000;6600000;012\n";
        let couche = lire_csv(contenu.as_bytes()).unwrap();
        assert_eq!(couche.crs_origine, Crs::Lambert93);
        assert_eq!(couche.colonnes, vec!["nom", "code"]);
        assert_eq!(
            couche.objets[0].attributs.get("code"),
            Some(&Valeur::Texte("012".to_owned()))
        );

        let csv_out = ecrire_csv(&couche);
        assert!(csv_out.contains(";lon;lat\n"));
        let relu = lire_csv(csv_out.as_bytes()).unwrap();
        assert_eq!(relu.objets.len(), 1);
        assert_eq!(relu.crs_origine, Crs::Wgs84);
    }

    #[test]
    fn lecture_csv_wkt_polygone() {
        let contenu = "id,wkt\n1,\"POLYGON ((5.0 47.3, 5.1 47.3, 5.1 47.4, 5.0 47.3))\"\n";
        let couche = lire_csv(contenu.as_bytes()).unwrap();
        assert_eq!(couche.objets.len(), 1);
        assert!(matches!(couche.objets[0].geometrie, Geometrie::Polygone(_)));
        let csv_out = ecrire_csv(&couche);
        assert!(csv_out.contains("POLYGON"));
    }
}
