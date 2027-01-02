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
    let noms: Vec<String> = entete
        .iter()
        .map(|h| sans_protection(h.trim()).to_owned())
        .collect();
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
    let mut nb_ignores = 0;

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
        let Some(geom) = geom.filter(|g| !g.est_point_origine()) else {
            nb_ignores += 1;
            continue;
        };
        if premier_sommet.is_none() {
            premier_sommet = geom.premier_sommet();
        }
        let mut attributs = BTreeMap::new();
        // Une ligne plus courte que l'en-tête laisse les attributs de la fin absents.
        for (k, (nom, val)) in noms.iter().zip(cellules).enumerate() {
            if Some(k) == idx_wkt || (idx_wkt.is_none() && (Some(k) == idx_x || Some(k) == idx_y)) {
                continue;
            }
            attributs.insert(
                nom.clone(),
                Valeur::depuis_texte_saisi(sans_protection(val)),
            );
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
            id_origine: None,
            geometrie: g.convertir(crs),
            attributs,
            recalages: BTreeMap::new(),
        })
        .collect();

    Ok(CoucheSig {
        objets,
        colonnes,
        crs_origine: crs,
        entites_gardees: Vec::new(),
        nb_ignores,
    })
}

/// Exporte la couche en CSV (UTF-8 avec BOM, séparateur `;`, virgule décimale, `lon;lat` pour des points sinon `wkt`).
///
/// La position est à la fin, sauf si une colonne de la couche porte un nom de position (« x », « lat », « geom »…) : elle
/// passe alors devant, car c'est la première colonne de ce nom qui est relue.
pub fn ecrire_csv(couche: &CoucheSig) -> String {
    let a_une_colonne = |noms: &[&str]| {
        let mut colonnes = couche.colonnes.iter();
        colonnes.any(|c| noms.contains(&normaliser_entete(c).as_str()))
    };
    // Une colonne au nom de géométrie serait relue avant `lon` et `lat`, où qu'elle soit.
    let en_lon_lat =
        couche.objets.iter().all(|o| o.geometrie.est_point()) && !a_une_colonne(NOMS_WKT);
    let position_devant = [NOMS_WKT, NOMS_X, NOMS_Y].into_iter().any(a_une_colonne);
    let ligne = |attributs: Vec<String>, position: Vec<String>| {
        let cellules = if position_devant {
            [position, attributs]
        } else {
            [attributs, position]
        };
        cellules.concat().join(";") + "\n"
    };

    let mut sortie = String::from('\u{FEFF}');
    let noms_de_position: &[&str] = if en_lon_lat {
        &["lon", "lat"]
    } else {
        &["wkt"]
    };
    sortie.push_str(&ligne(
        couche.colonnes.iter().map(|c| echapper_texte(c)).collect(),
        noms_de_position.iter().map(|&nom| nom.to_owned()).collect(),
    ));

    for objet in &couche.objets {
        let attributs = couche
            .colonnes
            .iter()
            .map(|col| {
                let val = objet.attributs.get(col).unwrap_or(&Valeur::Nulle);
                match val {
                    Valeur::Texte(texte) => echapper_texte(texte),
                    _ => echapper_csv(&val.texte_saisie()),
                }
            })
            .collect();
        let position = match &objet.geometrie {
            Geometrie::Point(p) if en_lon_lat => [p.lon, p.lat]
                .map(|v| v.to_string().replace('.', ","))
                .to_vec(),
            geometrie => vec![echapper_csv(&geometrie.en_wkt())],
        };
        sortie.push_str(&ligne(attributs, position));
    }
    sortie
}

/// Vrai si un tableur lirait `texte` comme une formule. « - à revoir » ou « +33 6 12 » n'en sont pas : il faut aussi un
/// appel de fonction, une autre feuille ou une commande.
fn est_une_formule(texte: &str) -> bool {
    match texte.chars().next() {
        Some('=' | '@') => true,
        Some('+' | '-') => texte.contains(['(', '!', '|']),
        _ => false,
    }
}

/// Texte d'une couche, venu d'on ne sait où : une apostrophe devant une formule empêche le tableur de l'exécuter.
fn echapper_texte(texte: &str) -> String {
    if est_une_formule(texte) {
        echapper_csv(&format!("'{texte}"))
    } else {
        echapper_csv(texte)
    }
}

/// Texte d'origine d'une cellule écrite par [`echapper_texte`].
fn sans_protection(cellule: &str) -> &str {
    cellule
        .strip_prefix('\'')
        .filter(|texte| est_une_formule(texte))
        .unwrap_or(cellule)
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
    // Un séparateur entre guillemets fait partie d'un nom : seuls comptent les morceaux de rang pair.
    let nombre_hors_guillemets = |c: char| -> usize {
        let morceaux = premiere_ligne.split('"').step_by(2);
        morceaux.map(|morceau| morceau.matches(c).count()).sum()
    };
    // À égalité, le dernier l'emporte : « ; », celui des tableurs français.
    let sep = [',', '\t', ';']
        .into_iter()
        .max_by_key(|&c| nombre_hors_guillemets(c))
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
    /// Un point à exactement (0, 0) vaut « sans position ».
    fn est_point_origine(&self) -> bool {
        matches!(self, Self::Point((x, y, _)) if *x == 0.0 && *y == 0.0)
    }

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
    let corps = t[debut_par..].trim();
    if !corps.starts_with('(') || !corps.ends_with(')') {
        return None;
    }

    let (mot_type, avec_z) = analyser_type_wkt(&t[..debut_par]);
    let interne = &corps[1..corps.len() - 1];
    let sommet = |s: &str| parser_sommet_wkt(s, avec_z);
    let liste = |s: &str| parser_liste_sommets_wkt(s, avec_z);
    let anneaux = |s: &str| parser_anneaux_wkt(s, avec_z);

    match mot_type.as_str() {
        "POINT" => Some(GeometrieBrute::Point(sommet(interne)?)),
        "LINESTRING" => Some(GeometrieBrute::Ligne(liste(interne)?)),
        "POLYGON" => Some(GeometrieBrute::Polygone(anneaux(interne)?)),
        "MULTIPOINT" => {
            let morceaux = separer_groupes_parentheses(interne);
            if morceaux.is_empty() {
                Some(GeometrieBrute::MultiPoint(liste(interne)?))
            } else {
                let pts = morceaux
                    .into_iter()
                    .map(sommet)
                    .collect::<Option<Vec<_>>>()?;
                Some(GeometrieBrute::MultiPoint(pts))
            }
        }
        "MULTILINESTRING" => Some(GeometrieBrute::MultiLigne(anneaux(interne)?)),
        "MULTIPOLYGON" => {
            let groupes = separer_groupes_parentheses(interne);
            let polys = groupes
                .into_iter()
                .map(anneaux)
                .collect::<Option<Vec<_>>>()?;
            (!polys.is_empty()).then_some(GeometrieBrute::MultiPolygone(polys))
        }
        _ => None,
    }
}

/// Sépare le mot de type de son suffixe `Z`, `M` ou `ZM`, collé ou non. Le booléen est faux pour `M` seul : la
/// troisième valeur est alors une mesure et non une altitude.
fn analyser_type_wkt(entete: &str) -> (String, bool) {
    let mut mot: String = entete.split_whitespace().collect();
    mot.make_ascii_uppercase();
    for (suffixe, avec_z) in [("ZM", true), ("Z", true), ("M", false)] {
        if let Some(base) = mot.strip_suffix(suffixe) {
            return (base.to_owned(), avec_z);
        }
    }
    (mot, true)
}

fn parser_sommet_wkt(texte: &str, avec_z: bool) -> Option<SommetBrut> {
    let mut vals = Vec::new();
    for jeton in texte.split_whitespace() {
        let n = jeton.parse::<f64>().ok().filter(|n| n.is_finite())?;
        vals.push(n);
    }
    if !(2..=4).contains(&vals.len()) {
        return None;
    }
    let z = vals.get(2).copied().filter(|_| avec_z);
    Some((vals[0], vals[1], z))
}

fn parser_liste_sommets_wkt(texte: &str, avec_z: bool) -> Option<Vec<SommetBrut>> {
    let pts: Vec<SommetBrut> = texte
        .split(',')
        .map(|s| parser_sommet_wkt(s, avec_z))
        .collect::<Option<Vec<_>>>()?;
    (!pts.is_empty()).then_some(pts)
}

fn parser_anneaux_wkt(texte: &str, avec_z: bool) -> Option<Vec<Vec<SommetBrut>>> {
    let groupes = separer_groupes_parentheses(texte);
    let anneaux = groupes
        .into_iter()
        .map(|g| parser_liste_sommets_wkt(g, avec_z))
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

    /// La position relue est celle de l'objet, pas celle d'une colonne au même nom.
    #[test]
    fn une_colonne_au_nom_de_position_ne_deplace_pas_les_objets() {
        for colonnes in [["lon", "lat"], ["X", "Y"], ["geom", "note"]] {
            let mut couche = lire_csv(b"lon;lat;a;b\n5;47;1,5;2,5").expect("CSV valide");
            couche.colonnes = colonnes.map(str::to_owned).to_vec();
            couche.objets[0].attributs = colonnes
                .map(|nom| (nom.to_owned(), Valeur::Nombre(1.5)))
                .into();
            let relue = lire_csv(ecrire_csv(&couche).as_bytes()).expect("CSV valide");
            assert_eq!(relue.objets[0].geometrie, couche.objets[0].geometrie);
            assert_eq!(relue.objets[0].attributs, couche.objets[0].attributs);
            assert_eq!(relue.colonnes, couche.colonnes);
        }
    }

    #[test]
    fn separateur_reconnu_malgre_les_virgules_d_un_nom() {
        let couche = lire_csv(b"\"nom, prenom, age\";lon;lat\na;5;47").expect("CSV valide");
        assert_eq!(couche.colonnes, ["nom, prenom, age"]);
    }

    #[test]
    fn lignes_sans_position_comptees() {
        let couche = lire_csv(b"nom;lon;lat\na;5.0;47.0\nb;;\nc;x;47.0\n").unwrap();
        assert_eq!(couche.objets.len(), 1);
        assert_eq!(couche.nb_ignores, 2);
    }

    #[test]
    fn une_ligne_courte_ne_cree_pas_les_attributs_absents() {
        let couche = lire_csv(b"lon;lat;nom;note\n4,8;47;a").expect("CSV valide");
        assert_eq!(couche.colonnes, ["nom", "note"]);
        assert_eq!(couche.objets[0].attributs.len(), 1);
        assert!(ecrire_csv(&couche).contains("a;;4,8;47"));
    }

    #[test]
    fn une_formule_est_neutralisee_a_l_export_et_relue_telle_quelle() {
        let source = "lon;lat;nom;note\n4,8;47;=1+1;- à revoir\n4,8;47;+A(1);-0,5";
        let couche = lire_csv(source.as_bytes()).expect("CSV valide");
        let export = ecrire_csv(&couche);
        assert!(export.contains("\n'=1+1;- à revoir;"), "{export}");
        assert!(export.contains("\n'+A(1);-0,5;"), "{export}");
        let relue = lire_csv(export.as_bytes()).expect("CSV valide");
        for (avant, apres) in couche.objets.iter().zip(&relue.objets) {
            assert_eq!(avant.attributs, apres.attributs);
        }
    }

    #[test]
    fn point_origine_ignore() {
        let couche = lire_csv(b"nom;x;y\na;0;0\nb;700000;6600000\n").unwrap();
        assert_eq!(couche.objets.len(), 1);
        assert_eq!(couche.crs_origine, Crs::Lambert93);
        assert_eq!(couche.nb_ignores, 1);
        let Geometrie::Point(p) = couche.objets[0].geometrie else {
            panic!("point attendu");
        };
        assert!((p.lon - 3.0).abs() < 1e-6 && (p.lat - 46.5).abs() < 1e-6);

        let couche = lire_csv(b"wkt\nPOINT (0 0)\nPOINT (5 47)\n").unwrap();
        assert_eq!((couche.objets.len(), couche.nb_ignores), (1, 1));
    }

    fn altitudes(wkt: &str) -> Vec<Option<f64>> {
        let couche = lire_csv(format!("wkt;n\n\"{wkt}\";1\n").as_bytes()).unwrap();
        let mut z = Vec::new();
        couche.objets[0]
            .geometrie
            .pour_chaque_point(&mut |p| z.push(p.z));
        z
    }

    #[test]
    fn suffixes_wkt_z_et_m() {
        for wkt in [
            "POINTZ (5 47 200)",
            "POINT ZM (5 47 200 9)",
            "pointzm(5 47 200 9)",
        ] {
            assert_eq!(altitudes(wkt), [Some(200.0)], "{wkt}");
        }
        for wkt in ["POINT M (5 47 9)", "POINTM (5 47 9)"] {
            assert_eq!(altitudes(wkt), [None], "{wkt}");
        }
        assert_eq!(altitudes("LINESTRING M (5 47 1, 5.1 47 2)"), [None, None]);
        assert_eq!(
            altitudes("LINESTRINGZ (5 47 1, 5.1 47 2)"),
            [Some(1.0), Some(2.0)]
        );
    }

    #[test]
    fn parser_sommet_wkt_refuse_les_jetons_invalides() {
        assert_eq!(parser_sommet_wkt("1 abc 2", true), None);
        assert_eq!(parser_sommet_wkt("1 NaN", false), None);
        assert_eq!(parser_sommet_wkt("1 2 3 4 5", true), None);
        assert_eq!(
            parser_sommet_wkt("1 2 3", true),
            Some((1.0, 2.0, Some(3.0)))
        );
    }
}
