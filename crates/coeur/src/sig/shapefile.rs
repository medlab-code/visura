// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Lecture Shapefile (`.shp` + `.dbf` + `.prj`/`.cpg` optionnels, ou archive `.zip` compressée/stockée) en Rust pur.

use std::collections::BTreeMap;
use std::io::Read;

use flate2::read::DeflateDecoder;

use super::{
    CoucheSig, Crs, Geometrie, ObjetSig, PointGeo, Valeur, convertir_point,
    decoder_texte_utf8_ou_win1252, detecter_crs,
};

/// Lit un Shapefile (`.shp`, `.dbf`, et `.prj`/`.cpg` optionnels) et le convertit en WGS 84.
pub fn lire_shapefile(
    shp: &[u8],
    dbf: &[u8],
    prj: Option<&str>,
    cpg: Option<&str>,
) -> Result<CoucheSig, String> {
    let enregistrements = lire_shp(shp)?;
    let (colonnes, lignes_dbf) = lire_dbf(dbf, cpg)?;

    let premier = enregistrements
        .iter()
        .flatten()
        .find_map(GeometrieShp::premier_sommet)
        .ok_or_else(|| "aucun objet avec une géométrie dans le Shapefile".to_owned())?;
    let crs = detecter_crs(prj, premier)?;

    let mut objets = Vec::new();
    let mut nb_ignores = 0;
    for (i, geom_opt) in enregistrements.into_iter().enumerate() {
        // Un .dbf plus court que le .shp laisse les attributs vides.
        let attributs = match lignes_dbf.get(i) {
            Some(None) => continue,
            Some(Some(ligne)) => ligne.clone(),
            None => BTreeMap::new(),
        };
        let Some(geom) = geom_opt else {
            nb_ignores += 1;
            continue;
        };
        objets.push(ObjetSig {
            id: objets.len(),
            id_origine: None,
            geometrie: geom.convertir(crs),
            attributs,
            recalages: BTreeMap::new(),
        });
    }

    if objets.is_empty() {
        return Err("aucun objet avec une géométrie dans le Shapefile".to_owned());
    }

    Ok(CoucheSig {
        objets,
        colonnes,
        crs_origine: crs,
        entites_gardees: Vec::new(),
        nb_ignores,
    })
}

/// Fichiers d'un Shapefile lus dans une archive ; les autres (index, métadonnées, documents) sont laissés.
const EXTENSIONS_UTILES: [&str; 4] = [".shp", ".dbf", ".prj", ".cpg"];

fn est_utile(nom: &str) -> bool {
    let nom = nom.to_ascii_lowercase().replace('\\', "/");
    if nom.split('/').any(|morceau| morceau == "__macosx") {
        return false;
    }
    let fichier = nom.rsplit('/').next().unwrap_or(&nom);
    if fichier.starts_with("._") {
        return false;
    }
    EXTENSIONS_UTILES.iter().any(|ext| fichier.ends_with(ext))
}

/// Lit un Shapefile depuis une archive `.zip` (méthodes `Stored` et `Deflate`).
pub fn lire_shapefile_zip(octets_zip: &[u8]) -> Result<CoucheSig, String> {
    let entrees = extraire_zip(octets_zip, ZIP_MAX_OCTETS)?;
    let Some((nom_shp, shp)) = entrees
        .iter()
        .find(|(nom, _)| nom.to_ascii_lowercase().ends_with(".shp"))
    else {
        return Err("aucun fichier .shp dans l'archive ZIP".to_owned());
    };
    let prefixe = nom_shp[..nom_shp.len() - 4].to_ascii_lowercase();
    let trouver = |ext: &str| -> Option<&[u8]> {
        let cible = format!("{prefixe}.{ext}");
        entrees
            .iter()
            .find(|(nom, _)| nom.to_ascii_lowercase() == cible)
            .map(|(_, data)| data.as_slice())
    };
    let dbf = trouver("dbf").ok_or_else(|| {
        "fichier .dbf manquant dans l'archive ZIP pour accompagner le .shp".to_owned()
    })?;
    let prj = trouver("prj").map(decoder_texte_utf8_ou_win1252);
    let cpg = trouver("cpg").map(decoder_texte_utf8_ou_win1252);
    lire_shapefile(shp, dbf, prj.as_deref(), cpg.as_deref())
}

// --- Lecture .shp ---

type SommetShp = (f64, f64, Option<f64>);

enum GeometrieShp {
    Point(SommetShp),
    MultiPoint(Vec<SommetShp>),
    PolyLine(Vec<Vec<SommetShp>>),
    Polygon(Vec<Vec<SommetShp>>),
}

impl GeometrieShp {
    fn premier_sommet(&self) -> Option<(f64, f64)> {
        let p = match self {
            Self::Point(p) => *p,
            Self::MultiPoint(pts) => *pts.first()?,
            Self::PolyLine(ps) | Self::Polygon(ps) => *ps.first()?.first()?,
        };
        Some((p.0, p.1))
    }

    fn convertir(self, crs: Crs) -> Geometrie {
        let conv = |p: SommetShp| convertir_point(p.0, p.1, p.2, crs);
        let conv_l = |pts: Vec<SommetShp>| pts.into_iter().map(conv).collect();
        match self {
            Self::Point(p) => Geometrie::Point(conv(p)),
            Self::MultiPoint(pts) => Geometrie::MultiPoint(conv_l(pts)),
            Self::PolyLine(mut parties) => {
                if parties.len() == 1 {
                    Geometrie::Ligne(conv_l(parties.remove(0)))
                } else {
                    Geometrie::MultiLigne(parties.into_iter().map(conv_l).collect())
                }
            }
            Self::Polygon(anneaux) => regrouper_polygones(anneaux, crs),
        }
    }
}

fn point_dans_anneau_shp(p: (f64, f64), anneau: &[SommetShp]) -> bool {
    let mut dedans = false;
    let n = anneau.len();
    for i in 0..n {
        let (x1, y1, _) = anneau[i];
        let (x2, y2, _) = anneau[(i + 1) % n];
        if (y1 > p.1) != (y2 > p.1) {
            let x_inter = x1 + (p.1 - y1) * (x2 - x1) / (y2 - y1);
            if p.0 < x_inter {
                dedans = !dedans;
            }
        }
    }
    dedans
}

/// Distance au contour, rapportée aux coordonnées, sous laquelle un point est dessus : quelques millimètres en mètres
/// Lambert, moins d'un millimètre en degrés.
const TOLERANCE_CONTOUR: f64 = 1e-9;

fn sur_le_contour(p: (f64, f64), anneau: &[SommetShp]) -> bool {
    let tolerance = TOLERANCE_CONTOUR * p.0.abs().max(p.1.abs());
    (0..anneau.len()).any(|i| {
        let (x1, y1, _) = anneau[i];
        let (x2, y2, _) = anneau[(i + 1) % anneau.len()];
        let (dx, dy) = (x2 - x1, y2 - y1);
        let carre = dx * dx + dy * dy;
        let t = if carre > 0.0 {
            (((p.0 - x1) * dx + (p.1 - y1) * dy) / carre).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (p.0 - x1 - t * dx).hypot(p.1 - y1 - t * dy) <= tolerance
    })
}

/// Vrai si `trou` est dans `exterieur`. Un trou peut toucher le contour : le premier de ses points qui n'est pas dessus
/// décide (sommets, puis milieux des côtés).
fn anneau_dans_anneau(trou: &[SommetShp], exterieur: &[SommetShp]) -> bool {
    let sommets = trou.iter().map(|p| (p.0, p.1));
    let milieux = trou
        .windows(2)
        .map(|c| (0.5 * (c[0].0 + c[1].0), 0.5 * (c[0].1 + c[1].1)));
    sommets
        .chain(milieux)
        .find(|&p| !sur_le_contour(p, exterieur))
        .is_some_and(|p| point_dans_anneau_shp(p, exterieur))
}

/// Regroupe les anneaux d'un polygone Shapefile (extérieur horaire = aire négative, trous anti-horaires).
fn regrouper_polygones(anneaux: Vec<Vec<SommetShp>>, crs: Crs) -> Geometrie {
    let conv_anneau = |pts: Vec<SommetShp>| -> Vec<PointGeo> {
        pts.into_iter()
            .map(|p| convertir_point(p.0, p.1, p.2, crs))
            .collect()
    };
    // Les extérieurs d'abord : un trou peut être écrit avant le sien.
    let (exterieurs, trous): (Vec<_>, Vec<_>) = anneaux
        .into_iter()
        .partition(|anneau| aire_signee(anneau) <= 0.0);
    let mut polygones: Vec<Vec<Vec<SommetShp>>> =
        exterieurs.into_iter().map(|anneau| vec![anneau]).collect();
    for trou in trous {
        let hote = polygones
            .iter_mut()
            .filter(|polygone| anneau_dans_anneau(&trou, &polygone[0]))
            .min_by(|a, b| {
                aire_signee(&a[0])
                    .abs()
                    .total_cmp(&aire_signee(&b[0]).abs())
            });
        match hote {
            Some(polygone) => polygone.push(trou),
            // Anneau anti-horaire hors de tout extérieur connu : traité comme un polygone à part.
            None => polygones.push(vec![trou]),
        }
    }
    let mut convertis: Vec<Vec<Vec<PointGeo>>> = polygones
        .into_iter()
        .map(|poly| poly.into_iter().map(conv_anneau).collect())
        .collect();
    if convertis.len() == 1 {
        Geometrie::Polygone(convertis.remove(0))
    } else {
        Geometrie::MultiPolygone(convertis)
    }
}

fn aire_signee(pts: &[SommetShp]) -> f64 {
    if pts.len() < 3 {
        return 0.0;
    }
    let mut somme = 0.0;
    for i in 0..pts.len() {
        let (x1, y1, _) = pts[i];
        let (x2, y2, _) = pts[(i + 1) % pts.len()];
        somme += x1 * y2 - x2 * y1;
    }
    0.5 * somme
}

fn lire_u32_be(b: &[u8], pos: usize) -> Result<u32, String> {
    let tranche: [u8; 4] = b
        .get(pos..pos + 4)
        .and_then(|s| s.try_into().ok())
        .ok_or_else(|| "fin inattendue du fichier .shp".to_owned())?;
    Ok(u32::from_be_bytes(tranche))
}

fn lire_u32_le(b: &[u8], pos: usize) -> Result<u32, String> {
    let tranche: [u8; 4] = b
        .get(pos..pos + 4)
        .and_then(|s| s.try_into().ok())
        .ok_or_else(|| "fin inattendue du fichier .shp".to_owned())?;
    Ok(u32::from_le_bytes(tranche))
}

fn lire_f64_le(b: &[u8], pos: usize) -> Result<f64, String> {
    let tranche: [u8; 8] = b
        .get(pos..pos + 8)
        .and_then(|s| s.try_into().ok())
        .ok_or_else(|| "fin inattendue du fichier .shp".to_owned())?;
    Ok(f64::from_le_bytes(tranche))
}

fn lire_shp(shp: &[u8]) -> Result<Vec<Option<GeometrieShp>>, String> {
    if shp.len() < 100 || lire_u32_be(shp, 0)? != 9994 {
        return Err("fichier .shp invalide".to_owned());
    }
    let mut pos = 100usize;
    let mut out = Vec::new();
    while pos + 8 <= shp.len() {
        let _num = lire_u32_be(shp, pos)?;
        let mots = lire_u32_be(shp, pos + 4)? as usize;
        let taille = mots.saturating_mul(2);
        pos += 8;
        let fin = pos
            .checked_add(taille)
            .filter(|&fin| fin <= shp.len())
            .ok_or_else(|| "fichier .shp tronqué".to_owned())?;
        let bloc = &shp[pos..fin];
        pos = fin;
        if bloc.len() < 4 {
            out.push(None);
            continue;
        }
        let code = lire_u32_le(bloc, 0)?;
        out.push(parser_enregistrement_shp(code, bloc)?);
    }
    Ok(out)
}

fn parser_enregistrement_shp(code: u32, bloc: &[u8]) -> Result<Option<GeometrieShp>, String> {
    match code {
        0 => Ok(None),
        1 | 11 | 21 => {
            if bloc.len() < 20 {
                return Ok(None);
            }
            let x = lire_f64_le(bloc, 4)?;
            let y = lire_f64_le(bloc, 12)?;
            let z = (code == 11 && bloc.len() >= 28)
                .then(|| lire_f64_le(bloc, 20))
                .transpose()?
                .filter(|v| v.is_finite() && *v > -1e38);
            Ok((x.is_finite() && y.is_finite()).then_some(GeometrieShp::Point((x, y, z))))
        }
        8 | 18 | 28 => {
            if bloc.len() < 40 {
                return Ok(None);
            }
            let nb = lire_u32_le(bloc, 36)? as usize;
            let base_xy = 40usize;
            let Some(base_z) = nb
                .checked_mul(16)
                .and_then(|d| base_xy.checked_add(d))
                .and_then(|d| d.checked_add(16))
            else {
                return Ok(None);
            };
            // Le nombre annoncé n'est pas fiable : la réservation est bornée par les octets présents.
            let mut pts = Vec::with_capacity(nb.min(bloc.len() / 16));
            for i in 0..nb {
                let x = lire_f64_le(bloc, base_xy + i * 16)?;
                let y = lire_f64_le(bloc, base_xy + i * 16 + 8)?;
                let z = (code == 18
                    && i.checked_add(1)
                        .and_then(|k| k.checked_mul(8))
                        .and_then(|d| base_z.checked_add(d))
                        .is_some_and(|fin| bloc.len() >= fin))
                .then(|| lire_f64_le(bloc, base_z + i * 8))
                .transpose()?
                .filter(|v| v.is_finite() && *v > -1e38);
                if x.is_finite() && y.is_finite() {
                    pts.push((x, y, z));
                }
            }
            Ok((!pts.is_empty()).then_some(GeometrieShp::MultiPoint(pts)))
        }
        3 | 13 | 23 | 5 | 15 | 25 => {
            if bloc.len() < 44 {
                return Ok(None);
            }
            let nb_parties = lire_u32_le(bloc, 36)? as usize;
            let nb_points = lire_u32_le(bloc, 40)? as usize;
            if nb_parties == 0 || nb_points == 0 {
                return Ok(None);
            }
            let debut_parties = 44usize;
            let Some(debut_xy) = nb_parties
                .checked_mul(4)
                .and_then(|d| debut_parties.checked_add(d))
            else {
                return Ok(None);
            };
            let Some(debut_z) = nb_points
                .checked_mul(16)
                .and_then(|d| debut_xy.checked_add(d))
                .and_then(|d| d.checked_add(16))
            else {
                return Ok(None);
            };
            let a_z = code == 13 || code == 15;

            let mut indices = Vec::with_capacity(nb_parties.min(bloc.len() / 4));
            for i in 0..nb_parties {
                indices.push(lire_u32_le(bloc, debut_parties + i * 4)? as usize);
            }
            // Des parties qui se recouvrent recopieraient sans fin les mêmes points.
            if !indices.is_sorted() {
                return Ok(None);
            }
            let mut points = Vec::with_capacity(nb_points.min(bloc.len() / 16));
            for i in 0..nb_points {
                let x = lire_f64_le(bloc, debut_xy + i * 16)?;
                let y = lire_f64_le(bloc, debut_xy + i * 16 + 8)?;
                let z = (a_z && bloc.len() >= debut_z + (i + 1) * 8)
                    .then(|| lire_f64_le(bloc, debut_z + i * 8))
                    .transpose()?
                    .filter(|v| v.is_finite() && *v > -1e38);
                // Sans ce sommet, la forme serait fausse : l'objet entier est ignoré.
                if !x.is_finite() || !y.is_finite() {
                    return Ok(None);
                }
                points.push((x, y, z));
            }
            let mut parties = Vec::with_capacity(indices.len());
            for p in 0..nb_parties {
                let d = indices[p];
                let f = indices
                    .get(p + 1)
                    .copied()
                    .unwrap_or(nb_points)
                    .min(nb_points);
                if d < f && f <= points.len() {
                    parties.push(points[d..f].to_vec());
                }
            }
            if parties.is_empty() {
                return Ok(None);
            }
            if matches!(code, 3 | 13 | 23) {
                Ok(Some(GeometrieShp::PolyLine(parties)))
            } else {
                Ok(Some(GeometrieShp::Polygon(parties)))
            }
        }
        autre => Err(format!(
            "type de géométrie Shapefile non pris en charge ({autre})"
        )),
    }
}

// --- Lecture .dbf ---

/// Noms des champs et lignes du `.dbf` ; `None` pour une ligne supprimée, qui garde ainsi son rang.
type ChampsEtLignes = (Vec<String>, Vec<Option<BTreeMap<String, Valeur>>>);

fn lire_dbf(dbf: &[u8], cpg: Option<&str>) -> Result<ChampsEtLignes, String> {
    if dbf.len() < 32 {
        return Err("fichier .dbf invalide".to_owned());
    }
    let nb_lignes = u32::from_le_bytes([dbf[4], dbf[5], dbf[6], dbf[7]]) as usize;
    let taille_entete = u16::from_le_bytes([dbf[8], dbf[9]]) as usize;
    let taille_ligne = u16::from_le_bytes([dbf[10], dbf[11]]) as usize;
    if taille_entete < 32 || taille_ligne == 0 || dbf.len() < taille_entete {
        return Err("en-tête .dbf invalide".to_owned());
    }

    let utf8_force = cpg
        .map(|s| s.to_ascii_uppercase().contains("UTF"))
        .unwrap_or(false);

    struct ChampDbf {
        nom: String,
        kind: u8,
        longueur: usize,
    }

    let mut champs = Vec::new();
    let mut pos = 32usize;
    while pos + 32 <= taille_entete && dbf[pos] != 0x0D {
        let nom_brut = &dbf[pos..pos + 11];
        let fin_nom = nom_brut.iter().position(|&b| b == 0).unwrap_or(11);
        let nom = decoder_dbf(&nom_brut[..fin_nom], utf8_force)
            .trim()
            .to_owned();
        let kind = dbf[pos + 11];
        let longueur = dbf[pos + 16] as usize;
        champs.push(ChampDbf {
            nom,
            kind,
            longueur,
        });
        pos += 32;
    }

    // Des champs qui débordent de la ligne donneraient à chacune des milliers de valeurs vides.
    let largeur_des_champs: usize = champs.iter().map(|c| c.longueur.max(1)).sum();
    if largeur_des_champs >= taille_ligne && !champs.is_empty() {
        return Err("en-tête .dbf invalide".to_owned());
    }

    let colonnes: Vec<String> = champs.iter().map(|c| c.nom.clone()).collect();
    let mut lignes = Vec::with_capacity(nb_lignes.min((dbf.len() - taille_entete) / taille_ligne));
    let mut curseur = taille_entete;

    for _ in 0..nb_lignes {
        if curseur >= dbf.len() || dbf[curseur] == 0x1A {
            break;
        }
        if curseur + taille_ligne > dbf.len() {
            return Err("fichier .dbf tronqué".to_owned());
        }
        let enreg = &dbf[curseur..curseur + taille_ligne];
        curseur += taille_ligne;
        // L'octet 0 vaut '*' si l'enregistrement est marqué supprimé
        if enreg[0] == b'*' {
            lignes.push(None);
            continue;
        }
        let mut map = BTreeMap::new();
        let mut col_pos = 1usize;
        for champ in &champs {
            let fin = (col_pos + champ.longueur).min(enreg.len());
            let brut = enreg.get(col_pos..fin).unwrap_or(&[]);
            col_pos = fin;
            let texte = decoder_dbf(brut, utf8_force).trim().to_owned();
            let valeur = match champ.kind {
                b'N' | b'F' => {
                    if texte.is_empty() {
                        Valeur::Nulle
                    } else if let Ok(n) = texte.replace(',', ".").parse::<f64>()
                        && n.is_finite()
                    {
                        Valeur::Nombre(n)
                    } else {
                        Valeur::Texte(texte)
                    }
                }
                b'L' => match texte.to_ascii_uppercase().as_str() {
                    "T" | "Y" | "O" | "1" => Valeur::Bool(true),
                    "F" | "N" | "0" => Valeur::Bool(false),
                    _ => Valeur::Nulle,
                },
                _ => {
                    if texte.is_empty() {
                        Valeur::Nulle
                    } else {
                        Valeur::Texte(texte)
                    }
                }
            };
            map.insert(champ.nom.clone(), valeur);
        }
        lignes.push(Some(map));
    }

    Ok((colonnes, lignes))
}

fn decoder_dbf(octets: &[u8], utf8_force: bool) -> String {
    if utf8_force {
        String::from_utf8_lossy(octets).into_owned()
    } else {
        decoder_texte_utf8_ou_win1252(octets)
    }
}

// --- Lecteur ZIP minimal (Stored + Deflate) ---

/// Octets décompressés au plus, toutes entrées comprises : une petite archive peut en annoncer des milliards.
const ZIP_MAX_OCTETS: usize = 512 * 1024 * 1024;

/// Fichiers utiles de l'archive (voir [`est_utile`]), décompressés.
fn extraire_zip(octets: &[u8], maximum: usize) -> Result<Vec<(String, Vec<u8>)>, String> {
    if octets.len() < 22 {
        return Err("archive ZIP trop courte".to_owned());
    }
    let min_pos = octets.len().saturating_sub(65_535 + 22);
    let eocd_pos = (min_pos..=octets.len() - 22)
        .rev()
        .find(|&i| octets[i..i + 4] == [0x50, 0x4B, 0x05, 0x06])
        .ok_or_else(|| "archive ZIP invalide (fin de répertoire introuvable)".to_owned())?;

    let nb_entrees_u16 = u16::from_le_bytes([octets[eocd_pos + 10], octets[eocd_pos + 11]]);
    let cd_offset_u32 = u32::from_le_bytes([
        octets[eocd_pos + 16],
        octets[eocd_pos + 17],
        octets[eocd_pos + 18],
        octets[eocd_pos + 19],
    ]);
    if nb_entrees_u16 == 0xFFFF || cd_offset_u32 == 0xFFFF_FFFF {
        return Err("archives ZIP64 non prises en charge".to_owned());
    }
    let nb_entrees = nb_entrees_u16 as usize;
    let cd_offset = cd_offset_u32 as usize;

    let mut pos = cd_offset;
    let mut sorties = Vec::with_capacity(nb_entrees);
    let mut place = maximum;

    for _ in 0..nb_entrees {
        let Some(fin_entete) = pos.checked_add(46) else {
            break;
        };
        if fin_entete > octets.len() || octets[pos..fin_entete - 42] != [0x50, 0x4B, 0x01, 0x02] {
            break;
        }
        let drapeaux = u16::from_le_bytes([octets[pos + 8], octets[pos + 9]]);
        let methode = u16::from_le_bytes([octets[pos + 10], octets[pos + 11]]);
        let taille_comp_u32 = u32::from_le_bytes([
            octets[pos + 20],
            octets[pos + 21],
            octets[pos + 22],
            octets[pos + 23],
        ]);
        let len_nom = u16::from_le_bytes([octets[pos + 28], octets[pos + 29]]) as usize;
        let len_extra = u16::from_le_bytes([octets[pos + 30], octets[pos + 31]]) as usize;
        let len_comm = u16::from_le_bytes([octets[pos + 32], octets[pos + 33]]) as usize;
        let loc_offset_u32 = u32::from_le_bytes([
            octets[pos + 42],
            octets[pos + 43],
            octets[pos + 44],
            octets[pos + 45],
        ]);
        let Some(fin_nom) = fin_entete.checked_add(len_nom) else {
            break;
        };
        let nom =
            String::from_utf8_lossy(octets.get(fin_entete..fin_nom).unwrap_or(&[])).into_owned();
        let Some(suivant) = fin_nom
            .checked_add(len_extra)
            .and_then(|d| d.checked_add(len_comm))
        else {
            break;
        };
        pos = suivant;

        if !est_utile(&nom) {
            continue;
        }
        if taille_comp_u32 == 0xFFFF_FFFF || loc_offset_u32 == 0xFFFF_FFFF {
            return Err("archives ZIP64 non prises en charge".to_owned());
        }
        if drapeaux & 1 != 0 {
            return Err(format!("archive ZIP chiffrée non prise en charge ({nom})"));
        }
        let taille_comp = taille_comp_u32 as usize;
        let loc_offset = loc_offset_u32 as usize;
        let Some(loc_fin) = loc_offset.checked_add(30) else {
            continue;
        };
        if loc_fin > octets.len() || octets[loc_offset..loc_offset + 4] != [0x50, 0x4B, 0x03, 0x04]
        {
            continue;
        }
        let loc_nom =
            u16::from_le_bytes([octets[loc_offset + 26], octets[loc_offset + 27]]) as usize;
        let loc_extra =
            u16::from_le_bytes([octets[loc_offset + 28], octets[loc_offset + 29]]) as usize;
        let Some(data_debut) = loc_fin
            .checked_add(loc_nom)
            .and_then(|d| d.checked_add(loc_extra))
        else {
            continue;
        };
        let Some(data_fin) = data_debut.checked_add(taille_comp) else {
            continue;
        };
        let Some(compresse) = octets.get(data_debut..data_fin) else {
            continue;
        };

        let contenu: Box<dyn Read> = match methode {
            0 => Box::new(compresse),
            8 => Box::new(DeflateDecoder::new(compresse)),
            autre => {
                return Err(format!(
                    "compression ZIP non prise en charge (méthode {autre})"
                ));
            }
        };
        let mut decompresse = Vec::new();
        // Un octet de plus que la place restante suffit à voir le dépassement.
        contenu
            .take(place as u64 + 1)
            .read_to_end(&mut decompresse)
            .map_err(|e| format!("décompression ZIP impossible pour {nom} : {e}"))?;
        place = place
            .checked_sub(decompresse.len())
            .ok_or("archive ZIP trop volumineuse une fois décompressée")?;
        sorties.push((nom, decompresse));
    }

    Ok(sorties)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use flate2::Compression;
    use flate2::write::DeflateEncoder;

    use super::*;

    fn construire_shp_points(points: &[(f64, f64)]) -> Vec<u8> {
        let mut shp = vec![0u8; 100];
        shp[0..4].copy_from_slice(&9994u32.to_be_bytes());
        for (i, (x, y)) in points.iter().enumerate() {
            // Point : code 1 + 16 octets = 20 octets = 10 mots de 16 bits
            shp.extend_from_slice(&(i as u32 + 1).to_be_bytes());
            shp.extend_from_slice(&10u32.to_be_bytes());
            shp.extend_from_slice(&1u32.to_le_bytes());
            shp.extend_from_slice(&x.to_le_bytes());
            shp.extend_from_slice(&y.to_le_bytes());
        }
        shp
    }

    /// Une colonne texte ; chaque ligne est `(supprimée, valeur)`.
    fn construire_dbf_simple(nom_col: &str, lignes: &[(bool, &str)]) -> Vec<u8> {
        let mut dbf = vec![0u8; 32];
        dbf[4..8].copy_from_slice(&(lignes.len() as u32).to_le_bytes());
        dbf[8..10].copy_from_slice(&65u16.to_le_bytes()); // en-tête = 32 + 32 + 1
        dbf[10..12].copy_from_slice(&11u16.to_le_bytes()); // longueur ligne = 1 + 10
        let mut desc = [0u8; 32];
        let b = nom_col.as_bytes();
        desc[..b.len().min(10)].copy_from_slice(&b[..b.len().min(10)]);
        desc[11] = b'C';
        desc[16] = 10;
        dbf.extend_from_slice(&desc);
        dbf.push(0x0D);
        for &(supprimee, valeur) in lignes {
            dbf.push(if supprimee { b'*' } else { b' ' });
            let mut val_buf = [b' '; 10];
            let vb = valeur.as_bytes();
            val_buf[..vb.len().min(10)].copy_from_slice(&vb[..vb.len().min(10)]);
            dbf.extend_from_slice(&val_buf);
        }
        dbf
    }

    fn construire_zip_deflate(fichiers: &[(&str, &[u8])]) -> Vec<u8> {
        let mut zip = Vec::new();
        let mut cd = Vec::new();
        for (nom, data) in fichiers {
            let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
            enc.write_all(data).unwrap();
            let comp = enc.finish().unwrap();
            let loc_off = zip.len() as u32;
            let nom_b = nom.as_bytes();

            zip.extend_from_slice(&[0x50, 0x4B, 0x03, 0x04]);
            zip.extend_from_slice(&20u16.to_le_bytes());
            zip.extend_from_slice(&0u16.to_le_bytes());
            zip.extend_from_slice(&8u16.to_le_bytes()); // deflate
            zip.extend_from_slice(&[0u8; 8]);
            zip.extend_from_slice(&(comp.len() as u32).to_le_bytes());
            zip.extend_from_slice(&(data.len() as u32).to_le_bytes());
            zip.extend_from_slice(&(nom_b.len() as u16).to_le_bytes());
            zip.extend_from_slice(&0u16.to_le_bytes());
            zip.extend_from_slice(nom_b);
            zip.extend_from_slice(&comp);

            cd.extend_from_slice(&[0x50, 0x4B, 0x01, 0x02]);
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&8u16.to_le_bytes());
            cd.extend_from_slice(&[0u8; 8]);
            cd.extend_from_slice(&(comp.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(data.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(nom_b.len() as u16).to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&[0u8; 8]);
            cd.extend_from_slice(&loc_off.to_le_bytes());
            cd.extend_from_slice(nom_b);
        }
        let cd_off = zip.len() as u32;
        let cd_size = cd.len() as u32;
        zip.extend_from_slice(&cd);
        zip.extend_from_slice(&[0x50, 0x4B, 0x05, 0x06]);
        zip.extend_from_slice(&[0u8; 4]);
        zip.extend_from_slice(&(fichiers.len() as u16).to_le_bytes());
        zip.extend_from_slice(&(fichiers.len() as u16).to_le_bytes());
        zip.extend_from_slice(&cd_size.to_le_bytes());
        zip.extend_from_slice(&cd_off.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip
    }

    #[test]
    fn lecture_shapefile_directe_et_zip() {
        let shp = construire_shp_points(&[(700_000.0, 6_600_000.0)]);
        let dbf = construire_dbf_simple("nom", &[(false, "Borne")]);
        let prj = r#"PROJCS["RGF93_Lambert_93",PROJECTION["Lambert_Conformal_Conic_2SP"]]"#;

        let couche = lire_shapefile(&shp, &dbf, Some(prj), Some("UTF-8")).unwrap();
        assert_eq!(couche.crs_origine, Crs::Lambert93);
        assert_eq!(couche.objets.len(), 1);
        assert_eq!(
            couche.objets[0].attributs.get("nom"),
            Some(&Valeur::Texte("Borne".to_owned()))
        );

        let zip = construire_zip_deflate(&[
            ("couche/points.shp", &shp),
            ("couche/points.dbf", &dbf),
            ("couche/points.prj", prj.as_bytes()),
        ]);
        let couche_zip = lire_shapefile_zip(&zip).unwrap();
        assert_eq!(couche_zip.objets.len(), 1);
        assert_eq!(couche_zip.crs_origine, Crs::Lambert93);
    }

    #[test]
    fn ligne_dbf_supprimee_sans_decalage_des_attributs() {
        let shp = construire_shp_points(&[(5.0, 47.0), (5.1, 47.1), (5.2, 47.2)]);
        let dbf = construire_dbf_simple("nom", &[(false, "A"), (true, "B"), (false, "C")]);

        let couche = lire_shapefile(&shp, &dbf, None, None).unwrap();

        let lus: Vec<_> = couche
            .objets
            .iter()
            .map(|o| {
                (
                    o.attributs["nom"].formater(),
                    o.premier_sommet().unwrap().lon,
                )
            })
            .collect();
        assert_eq!(lus, [("A".to_owned(), 5.0), ("C".to_owned(), 5.2)]);
        assert_eq!(couche.nb_ignores, 0);
    }

    #[test]
    fn dbf_plus_court_et_enregistrement_sans_geometrie() {
        let mut shp = construire_shp_points(&[(5.0, 47.0), (5.1, 47.1)]);
        // Troisième enregistrement de type nul
        shp.extend_from_slice(&3u32.to_be_bytes());
        shp.extend_from_slice(&2u32.to_be_bytes());
        shp.extend_from_slice(&0u32.to_le_bytes());
        let dbf = construire_dbf_simple("nom", &[(false, "A")]);

        let couche = lire_shapefile(&shp, &dbf, None, None).unwrap();

        assert_eq!(couche.objets.len(), 2);
        assert!(couche.objets[1].attributs.is_empty());
        assert_eq!(couche.nb_ignores, 1);
    }

    #[test]
    fn multipoint_au_nombre_de_points_mensonger() {
        let mut shp = construire_shp_points(&[]);
        shp.extend_from_slice(&1u32.to_be_bytes());
        shp.extend_from_slice(&20u32.to_be_bytes());
        let mut bloc = [0u8; 40];
        bloc[0..4].copy_from_slice(&8u32.to_le_bytes());
        bloc[36..40].copy_from_slice(&u32::MAX.to_le_bytes());
        shp.extend_from_slice(&bloc);
        let dbf = construire_dbf_simple("nom", &[(false, "A")]);

        let erreur = lire_shapefile(&shp, &dbf, None, None).unwrap_err();
        assert!(erreur.contains("fin inattendue"), "{erreur}");
    }

    #[test]
    fn dbf_au_nombre_de_lignes_mensonger() {
        let mut dbf = construire_dbf_simple("nom", &[(false, "A")]);
        dbf[4..8].copy_from_slice(&u32::MAX.to_le_bytes());

        let (_, lignes) = lire_dbf(&dbf, None).unwrap();
        assert_eq!(lignes.len(), 1);
    }

    #[test]
    fn archive_trop_volumineuse_une_fois_decompressee() {
        let zeros = vec![0u8; 100_000];
        let zip = construire_zip_deflate(&[("a.shp", &zeros), ("a.dbf", &zeros)]);
        assert!(zip.len() < 1_000);
        assert_eq!(extraire_zip(&zip, 200_000).expect("tout tient").len(), 2);
        let erreur = extraire_zip(&zip, 199_999).expect_err("le total dépasse");
        assert!(erreur.contains("trop volumineuse"), "{erreur}");
    }

    #[test]
    fn un_fichier_inutile_de_l_archive_ne_gene_pas_la_lecture() {
        let shp = construire_shp_points(&[(5.0, 47.0)]);
        let dbf = construire_dbf_simple("nom", &[(false, "A")]);
        let mut zip =
            construire_zip_deflate(&[("notice.pdf", b"notice"), ("a.shp", &shp), ("a.dbf", &dbf)]);
        // Compression inconnue de la notice, dans le répertoire de l'archive
        let entete = [0x50, 0x4B, 0x01, 0x02];
        let repertoire = zip
            .windows(4)
            .position(|o| o == entete)
            .expect("répertoire");
        zip[repertoire + 10] = 99;
        assert_eq!(lire_shapefile_zip(&zip).expect("lisible").objets.len(), 1);
    }

    #[test]
    fn une_ligne_au_sommet_illisible_est_ignoree() {
        let polyligne = |dernier: f64| {
            let mut bloc = vec![0u8; 48];
            bloc[0] = 3;
            bloc[36] = 1; // partie
            bloc[40] = 2; // points
            bloc.extend(
                [5.0, 47.0, 5.1, dernier]
                    .iter()
                    .flat_map(|v| v.to_le_bytes()),
            );
            parser_enregistrement_shp(3, &bloc).expect("enregistrement lisible")
        };
        assert!(polyligne(47.1).is_some());
        assert!(polyligne(f64::NAN).is_none());
        assert!(polyligne(f64::INFINITY).is_none());
    }

    #[test]
    fn des_parties_qui_se_recouvrent_ne_recopient_pas_les_points() {
        let polyligne = |indices: [u32; 4]| {
            let mut bloc = vec![0u8; 44];
            bloc[0] = 3;
            bloc[36] = 4; // parties
            bloc[40] = 8; // points
            bloc.extend(indices.iter().flat_map(|i| i.to_le_bytes()));
            bloc.extend([0u8; 8 * 16]);
            parser_enregistrement_shp(3, &bloc).expect("enregistrement lisible")
        };
        assert!(polyligne([0, 2, 4, 6]).is_some());
        assert!(polyligne([0, 8, 0, 8]).is_none());
    }

    #[test]
    fn dbf_aux_champs_plus_larges_que_la_ligne() {
        let mut dbf = construire_dbf_simple("nom", &[(false, "valeur")]);
        assert!(lire_dbf(&dbf, None).is_ok());
        dbf[10] = 1; // une ligne d'un seul octet
        assert!(lire_dbf(&dbf, None).is_err());
    }

    #[test]
    fn zip_ignore_les_metadonnees_macos() {
        let shp = construire_shp_points(&[(5.0, 47.0)]);
        let dbf = construire_dbf_simple("nom", &[(false, "A")]);
        let zip = construire_zip_deflate(&[
            ("__MACOSX/._couche.shp", b"faux"),
            ("couche.shp", &shp),
            ("couche.dbf", &dbf),
        ]);
        let couche = lire_shapefile_zip(&zip).expect("archive lisible");
        assert_eq!(couche.objets.len(), 1);
    }

    #[test]
    fn zip64_et_entree_chiffree_sont_refuses() {
        let shp = construire_shp_points(&[(5.0, 47.0)]);
        let dbf = construire_dbf_simple("nom", &[(false, "A")]);
        let mut zip64 = construire_zip_deflate(&[("a.shp", &shp), ("a.dbf", &dbf)]);
        let eocd = zip64.len() - 22;
        zip64[eocd + 10..eocd + 12].copy_from_slice(&0xFFFFu16.to_le_bytes());
        let err = extraire_zip(&zip64, ZIP_MAX_OCTETS).unwrap_err();
        assert!(err.contains("ZIP64"), "{err}");

        let mut chiffre = construire_zip_deflate(&[("a.shp", &shp), ("a.dbf", &dbf)]);
        let repertoire = chiffre
            .windows(4)
            .position(|o| o == [0x50, 0x4B, 0x01, 0x02])
            .expect("répertoire");
        chiffre[repertoire + 8] |= 1;
        let err = extraire_zip(&chiffre, ZIP_MAX_OCTETS).unwrap_err();
        assert!(err.contains("chiffrée"), "{err}");
    }

    #[test]
    fn shp_tronque_et_dbf_tronque_sont_refuses_mais_eof_1a_est_accepte() {
        let mut shp = construire_shp_points(&[(5.0, 47.0), (5.1, 47.1)]);
        shp.truncate(shp.len() - 4);
        assert!(
            lire_shp(&shp)
                .err()
                .expect("erreur .shp tronqué")
                .contains("tronqué")
        );

        let mut dbf = construire_dbf_simple("nom", &[(false, "A"), (false, "B")]);
        dbf.truncate(dbf.len() - 3);
        assert!(lire_dbf(&dbf, None).unwrap_err().contains("tronqué"));

        let mut dbf_eof = construire_dbf_simple("nom", &[(false, "A")]);
        dbf_eof[4..8].copy_from_slice(&3u32.to_le_bytes());
        dbf_eof.push(0x1A);
        dbf_eof.extend_from_slice(&[b' '; 20]);
        let (_, lignes) = lire_dbf(&dbf_eof, None).expect("EOF 0x1A accepté");
        assert_eq!(lignes.len(), 1);
    }

    #[test]
    fn regrouper_polygones_rattache_le_trou_a_son_hote_et_separe_les_exterieurs_ccw() {
        let ext1 = vec![
            (0.0, 0.0, None),
            (0.0, 10.0, None),
            (10.0, 10.0, None),
            (10.0, 0.0, None),
            (0.0, 0.0, None),
        ]; // horaire (aire < 0)
        let ext2 = vec![
            (20.0, 0.0, None),
            (20.0, 10.0, None),
            (30.0, 10.0, None),
            (30.0, 0.0, None),
            (20.0, 0.0, None),
        ]; // horaire (aire < 0)
        let trou_de_ext1 = vec![
            (2.0, 2.0, None),
            (4.0, 2.0, None),
            (4.0, 4.0, None),
            (2.0, 4.0, None),
            (2.0, 2.0, None),
        ]; // anti-horaire (aire > 0)
        match regrouper_polygones(vec![ext1, ext2, trou_de_ext1], Crs::Wgs84) {
            Geometrie::MultiPolygone(polys) => {
                assert_eq!(polys.len(), 2);
                assert_eq!(polys[0].len(), 2, "trou rattaché à ext1");
                assert_eq!(polys[1].len(), 1, "ext2 sans trou");
            }
            _ => panic!("multipolygone attendu"),
        }

        let ccw1 = vec![
            (0.0, 0.0, None),
            (5.0, 0.0, None),
            (5.0, 5.0, None),
            (0.0, 5.0, None),
        ];
        let ccw2 = vec![
            (10.0, 0.0, None),
            (15.0, 0.0, None),
            (15.0, 5.0, None),
            (10.0, 5.0, None),
        ];
        match regrouper_polygones(vec![ccw1, ccw2], Crs::Wgs84) {
            Geometrie::MultiPolygone(polys) => assert_eq!(polys.len(), 2),
            _ => panic!("deux polygones attendus"),
        }
    }

    fn carre(x: f64, y: f64, cote: f64) -> Vec<SommetShp> {
        [(0.0, 0.0), (0.0, 1.0), (1.0, 1.0), (1.0, 0.0), (0.0, 0.0)]
            .map(|(u, v)| (x + u * cote, y + v * cote, None))
            .to_vec()
    }

    fn anneaux_par_polygone(anneaux: Vec<Vec<SommetShp>>) -> Vec<usize> {
        match regrouper_polygones(anneaux, Crs::Wgs84) {
            Geometrie::Polygone(anneaux) => vec![anneaux.len()],
            Geometrie::MultiPolygone(polygones) => polygones.iter().map(Vec::len).collect(),
            _ => panic!("polygone attendu"),
        }
    }

    #[test]
    fn un_trou_qui_touche_le_contour_reste_un_trou() {
        for (x, y) in [(5.0, 10.0), (10.0, 5.0), (5.0, 0.0), (0.0, 5.0)] {
            let mut trou = vec![
                (x, y, None),
                (4.0, 5.0, None),
                (6.0, 4.0, None),
                (x, y, None),
            ];
            if aire_signee(&trou) < 0.0 {
                trou.reverse();
            }
            assert_eq!(
                anneaux_par_polygone(vec![carre(0.0, 0.0, 10.0), trou]),
                [2],
                "contact en ({x}, {y})"
            );
        }
    }

    #[test]
    fn un_trou_ecrit_avant_son_exterieur_le_rejoint() {
        let mut trou = carre(22.0, 2.0, 2.0);
        trou.reverse();
        let anneaux = vec![carre(0.0, 0.0, 10.0), trou, carre(20.0, 0.0, 10.0)];
        assert_eq!(anneaux_par_polygone(anneaux), [1, 2]);
    }
}
