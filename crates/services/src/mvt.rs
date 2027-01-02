// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Décodeur Mapbox Vector Tile (MVT v2) en Rust pur, limité aux couches demandées, et lecture des tuiles vectorielles de
//! la Géoplateforme de l'IGN.

use std::collections::HashMap;

use geo::geodesie::LonLat;

use crate::ClientWeb;
use crate::cache::{AGE_MAXIMAL_CACHE, ecrire_fichier_si_place, lire_fichier_si_frais};
use crate::reponse;

/// Géométrie décodée d'une entité vectorielle en WGS 84.
#[derive(Clone, Debug, PartialEq)]
pub enum GeometrieMvt {
    Points(Vec<LonLat>),
    Lignes(Vec<Vec<LonLat>>),
    /// Anneaux fermés d'un ou plusieurs polygones : contours et trous, à remplir par la règle pair-impair.
    Anneaux(Vec<Vec<LonLat>>),
}

/// Entité d'une couche MVT avec ses attributs utiles sous forme de texte.
#[derive(Clone, Debug, PartialEq)]
pub struct EntiteMvt {
    pub geometrie: GeometrieMvt,
    pub attributs: HashMap<String, String>,
}

/// Couche décodée d'une tuile MVT.
#[derive(Clone, Debug, PartialEq)]
pub struct CoucheMvt {
    pub nom: String,
    pub entites: Vec<EntiteMvt>,
}

fn lire_varint(donnees: &[u8], curseur: &mut usize) -> Option<u64> {
    let mut valeur = 0u64;
    let mut decalage = 0u32;
    while *curseur < donnees.len() {
        let octet = donnees[*curseur];
        *curseur += 1;
        valeur |= u64::from(octet & 0x7f) << decalage;
        if octet & 0x80 == 0 {
            return Some(valeur);
        }
        decalage += 7;
        if decalage >= 64 {
            return None;
        }
    }
    None
}

fn lire_octets<'a>(donnees: &'a [u8], curseur: &mut usize) -> Option<&'a [u8]> {
    let len = usize::try_from(lire_varint(donnees, curseur)?).ok()?;
    let fin = curseur.checked_add(len)?;
    let tranche = donnees.get(*curseur..fin)?;
    *curseur = fin;
    Some(tranche)
}

fn sauter_champ(donnees: &[u8], wire_type: u64, curseur: &mut usize) -> Option<()> {
    match wire_type {
        0 => {
            lire_varint(donnees, curseur)?;
            Some(())
        }
        1 => {
            *curseur = curseur.checked_add(8)?;
            (*curseur <= donnees.len()).then_some(())
        }
        2 => {
            lire_octets(donnees, curseur)?;
            Some(())
        }
        5 => {
            *curseur = curseur.checked_add(4)?;
            (*curseur <= donnees.len()).then_some(())
        }
        _ => None,
    }
}

fn zigzag(n: u32) -> i32 {
    ((n >> 1) as i32) ^ -((n & 1) as i32)
}

fn zigzag64(n: u64) -> i64 {
    ((n >> 1) as i64) ^ -((n & 1) as i64)
}

fn lire_packed_u32(donnees: &[u8]) -> Vec<u32> {
    let mut c = 0;
    let mut out = Vec::new();
    while c < donnees.len() {
        let Some(v) = lire_varint(donnees, &mut c) else {
            break;
        };
        out.push(v as u32);
    }
    out
}

fn decoder_valeur(donnees: &[u8]) -> Option<String> {
    let mut c = 0;
    while c < donnees.len() {
        let tag = lire_varint(donnees, &mut c)?;
        let champ = tag >> 3;
        let wt = tag & 7;
        match (champ, wt) {
            (1, 2) => {
                let s = lire_octets(donnees, &mut c)?;
                return Some(String::from_utf8_lossy(s).into_owned());
            }
            (2, 5) => {
                let tranche: [u8; 4] = donnees.get(c..c + 4)?.try_into().ok()?;
                return Some(f32::from_le_bytes(tranche).to_string());
            }
            (3, 1) => {
                let tranche: [u8; 8] = donnees.get(c..c + 8)?.try_into().ok()?;
                return Some(f64::from_le_bytes(tranche).to_string());
            }
            (4, 0) => return Some(lire_varint(donnees, &mut c)?.to_string()),
            (5, 0) => return Some(lire_varint(donnees, &mut c)?.to_string()),
            (6, 0) => return Some(zigzag64(lire_varint(donnees, &mut c)?).to_string()),
            (7, 0) => return Some((lire_varint(donnees, &mut c)? != 0).to_string()),
            _ => sauter_champ(donnees, wt, &mut c)?,
        }
    }
    None
}

fn projeter_tuile(tx: i32, ty: i32, z: u8, x: u32, y: u32, extent: f64) -> LonLat {
    let n = 2.0_f64.powi(i32::from(z));
    let px = f64::from(x) + f64::from(tx) / extent;
    let py = f64::from(y) + f64::from(ty) / extent;
    let lon = px / n * 360.0 - 180.0;
    let lat = (std::f64::consts::PI * (1.0 - 2.0 * py / n))
        .sinh()
        .atan()
        .to_degrees();
    LonLat { lon, lat }
}

fn decoder_geometrie(
    cmds: &[u32],
    geom_type: u64,
    z: u8,
    x: u32,
    y: u32,
    extent: f64,
) -> Option<GeometrieMvt> {
    if !(1..=3).contains(&geom_type) {
        return None;
    }
    let mut i = 0;
    let mut cx = 0i32;
    let mut cy = 0i32;
    let mut points = Vec::new();
    let mut lignes: Vec<Vec<LonLat>> = Vec::new();
    let mut courante: Vec<LonLat> = Vec::new();

    while i < cmds.len() {
        let entete = cmds[i];
        i += 1;
        let id = entete & 0x7;
        let compte = (entete >> 3) as usize;
        match id {
            1 => {
                // MoveTo
                for _ in 0..compte {
                    let dx = *cmds.get(i)?;
                    let dy = *cmds.get(i + 1)?;
                    i += 2;
                    cx = cx.saturating_add(zigzag(dx));
                    cy = cy.saturating_add(zigzag(dy));
                    let p = projeter_tuile(cx, cy, z, x, y, extent);
                    if geom_type == 1 {
                        points.push(p);
                    } else {
                        if courante.len() >= 2 {
                            lignes.push(std::mem::take(&mut courante));
                        } else {
                            courante.clear();
                        }
                        courante.push(p);
                    }
                }
            }
            2 => {
                // LineTo
                for _ in 0..compte {
                    let dx = *cmds.get(i)?;
                    let dy = *cmds.get(i + 1)?;
                    i += 2;
                    cx = cx.saturating_add(zigzag(dx));
                    cy = cy.saturating_add(zigzag(dy));
                    if geom_type != 1 {
                        courante.push(projeter_tuile(cx, cy, z, x, y, extent));
                    }
                }
            }
            7 => {
                // ClosePath
                if geom_type != 1
                    && let Some(&debut) = courante.first()
                {
                    courante.push(debut);
                }
            }
            _ => return None,
        }
    }

    if geom_type == 1 {
        (!points.is_empty()).then_some(GeometrieMvt::Points(points))
    } else {
        if courante.len() >= 2 {
            lignes.push(courante);
        }
        let geometrie = if geom_type == 2 {
            GeometrieMvt::Lignes
        } else {
            GeometrieMvt::Anneaux
        };
        (!lignes.is_empty()).then(|| geometrie(lignes))
    }
}

fn decoder_entite(
    donnees: &[u8],
    cles: &[String],
    valeurs: &[Option<String>],
    z: u8,
    x: u32,
    y: u32,
    extent: f64,
) -> Option<EntiteMvt> {
    let mut c = 0;
    let mut tags: Vec<u32> = Vec::new();
    let mut geom_type = 0u64;
    let mut geom_cmds: Vec<u32> = Vec::new();

    while c < donnees.len() {
        let tag = lire_varint(donnees, &mut c)?;
        let champ = tag >> 3;
        let wt = tag & 7;
        match (champ, wt) {
            (2, 2) => tags = lire_packed_u32(lire_octets(donnees, &mut c)?),
            (3, 0) => geom_type = lire_varint(donnees, &mut c)?,
            (4, 2) => geom_cmds = lire_packed_u32(lire_octets(donnees, &mut c)?),
            _ => sauter_champ(donnees, wt, &mut c)?,
        }
    }

    let geometrie = decoder_geometrie(&geom_cmds, geom_type, z, x, y, extent)?;
    let mut attributs = HashMap::new();
    for paire in tags.as_chunks::<2>().0 {
        if let (Some(k), Some(Some(v))) =
            (cles.get(paire[0] as usize), valeurs.get(paire[1] as usize))
        {
            attributs.insert(k.clone(), v.clone());
        }
    }
    Some(EntiteMvt {
        geometrie,
        attributs,
    })
}

fn decoder_couche(
    donnees: &[u8],
    z: u8,
    x: u32,
    y: u32,
    couches_voulues: &[&str],
) -> Option<CoucheMvt> {
    let mut c = 0;
    let mut nom = String::new();
    let mut extent = 4096u64;
    let mut cles: Vec<String> = Vec::new();
    let mut valeurs: Vec<Option<String>> = Vec::new();
    let mut blocs_entites: Vec<&[u8]> = Vec::new();

    while c < donnees.len() {
        let tag = lire_varint(donnees, &mut c)?;
        let champ = tag >> 3;
        let wt = tag & 7;
        match (champ, wt) {
            (1, 2) => {
                nom = String::from_utf8_lossy(lire_octets(donnees, &mut c)?).into_owned();
                if !couches_voulues.is_empty() && !couches_voulues.contains(&nom.as_str()) {
                    return None;
                }
            }
            (2, 2) => blocs_entites.push(lire_octets(donnees, &mut c)?),
            (3, 2) => {
                cles.push(String::from_utf8_lossy(lire_octets(donnees, &mut c)?).into_owned());
            }
            (4, 2) => valeurs.push(decoder_valeur(lire_octets(donnees, &mut c)?)),
            (5, 0) => extent = lire_varint(donnees, &mut c)?.max(1),
            _ => sauter_champ(donnees, wt, &mut c)?,
        }
    }

    if nom.is_empty() || (!couches_voulues.is_empty() && !couches_voulues.contains(&nom.as_str())) {
        return None;
    }

    let entites = blocs_entites
        .into_iter()
        .filter_map(|bloc| decoder_entite(bloc, &cles, &valeurs, z, x, y, extent as f64))
        .collect();
    Some(CoucheMvt { nom, entites })
}

/// Décode les couches `couches_voulues` d'une tuile MVT v2 non compressée.
pub fn decoder_tuile_mvt(
    octets: &[u8],
    z: u8,
    x: u32,
    y: u32,
    couches_voulues: &[&str],
) -> Vec<CoucheMvt> {
    let mut c = 0;
    let mut couches = Vec::new();
    while c < octets.len() {
        let Some(tag) = lire_varint(octets, &mut c) else {
            break;
        };
        let champ = tag >> 3;
        let wt = tag & 7;
        if champ == 3 && wt == 2 {
            let Some(bloc) = lire_octets(octets, &mut c) else {
                break;
            };
            if let Some(couche) = decoder_couche(bloc, z, x, y, couches_voulues) {
                couches.push(couche);
            }
        } else if sauter_champ(octets, wt, &mut c).is_none() {
            break;
        }
    }
    couches
}

/// Vrai si `octets` se lit de bout en bout comme une tuile MVT : ni page d'erreur, ni tuile tronquée.
pub(crate) fn est_tuile_mvt(octets: &[u8]) -> bool {
    let mut c = 0;
    while c < octets.len() {
        let lu = lire_varint(octets, &mut c).and_then(|tag| sauter_champ(octets, tag & 7, &mut c));
        if lu.is_none() {
            return false;
        }
    }
    true
}

/// Tuile vectorielle d'un jeu de la Géoplateforme (`PLAN.IGN`, `BDTOPO`…), réduite aux couches voulues et gardée en cache
/// disque ; vide si la Géoplateforme n'a pas de tuile à cet endroit.
pub fn tuile_geoplateforme(
    client: &ClientWeb,
    jeu: &str,
    (z, x, y): (u8, u32, u32),
    couches_voulues: &[&str],
) -> Result<Vec<CoucheMvt>, String> {
    let jeu_cache = crate::cache::assainir_segment(jeu);
    let chemin = client.cache().map(|racine| {
        racine
            .join("mvt")
            .join(jeu_cache)
            .join(format!("{z}_{x}_{y}.pbf"))
    });
    if let Some(octets) = chemin
        .as_deref()
        .and_then(|chemin| lire_fichier_si_frais(chemin, AGE_MAXIMAL_CACHE))
        .filter(|octets| est_tuile_mvt(octets))
    {
        return Ok(decoder_tuile_mvt(&octets, z, x, y, couches_voulues));
    }
    let url = format!("https://data.geopf.fr/tms/1.0.0/{jeu}/{z}/{x}/{y}.pbf");
    let reponse = client
        .http()
        .get(&url)
        .send()
        .map_err(|erreur| format!("tuile {jeu} injoignable : {erreur}"))?;
    if reponse.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(Vec::new());
    }
    let octets = reponse
        .error_for_status()
        .map_err(|erreur| erreur.to_string())
        .and_then(reponse::octets)
        .map_err(|erreur| format!("tuile {jeu} refusée : {erreur}"))?;
    if !est_tuile_mvt(&octets) {
        return Err(format!("tuile {jeu} illisible"));
    }
    if let Some(chemin) = chemin {
        ecrire_fichier_si_place(&chemin, &octets);
    }
    Ok(decoder_tuile_mvt(&octets, z, x, y, couches_voulues))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push_varint(out: &mut Vec<u8>, mut v: u64) {
        loop {
            let b = (v & 0x7f) as u8;
            v >>= 7;
            if v == 0 {
                out.push(b);
                break;
            }
            out.push(b | 0x80);
        }
    }

    fn push_bytes(out: &mut Vec<u8>, champ: u64, data: &[u8]) {
        push_varint(out, (champ << 3) | 2);
        push_varint(out, data.len() as u64);
        out.extend_from_slice(data);
    }

    fn enc_zigzag(v: i32) -> u32 {
        ((v << 1) ^ (v >> 31)) as u32
    }

    #[test]
    fn decode_tuile_mvt_synthetique() {
        let mut geom = Vec::new();
        // MoveTo(1) -> (2048, 2048), LineTo(1) -> (+1024, 0)
        for cmd in [
            (1u32 << 3) | 1,
            enc_zigzag(2048),
            enc_zigzag(2048),
            (1u32 << 3) | 2,
            enc_zigzag(1024),
            enc_zigzag(0),
        ] {
            push_varint(&mut geom, u64::from(cmd));
        }
        let mut tags = Vec::new();
        push_varint(&mut tags, 0);
        push_varint(&mut tags, 0);

        let mut feat = Vec::new();
        push_bytes(&mut feat, 2, &tags);
        push_varint(&mut feat, 3 << 3);
        push_varint(&mut feat, 2); // LineString
        push_bytes(&mut feat, 4, &geom);

        let mut val = Vec::new();
        push_bytes(&mut val, 1, b"D974");

        let mut layer = Vec::new();
        push_bytes(&mut layer, 1, b"toponyme_routier_numero_lin");
        push_bytes(&mut layer, 2, &feat);
        push_bytes(&mut layer, 3, b"texte");
        push_bytes(&mut layer, 4, &val);
        push_varint(&mut layer, 5 << 3);
        push_varint(&mut layer, 4096);

        let mut tuile = Vec::new();
        push_bytes(&mut tuile, 3, &layer);

        assert!(est_tuile_mvt(&tuile));
        assert!(!est_tuile_mvt(&tuile[..tuile.len() - 1]), "tuile tronquée");
        assert!(!est_tuile_mvt(b"<html>panne</html>"));
        let couches = decoder_tuile_mvt(&tuile, 12, 2105, 1433, &["toponyme_routier_numero_lin"]);
        assert_eq!(couches.len(), 1);
        assert_eq!(couches[0].entites.len(), 1);
        assert_eq!(
            couches[0].entites[0]
                .attributs
                .get("texte")
                .map(String::as_str),
            Some("D974")
        );
        match &couches[0].entites[0].geometrie {
            GeometrieMvt::Lignes(lignes) => {
                assert_eq!(lignes.len(), 1);
                assert_eq!(lignes[0].len(), 2);
                assert!((lignes[0][1].lon - lignes[0][0].lon) > 0.0);
            }
            autre => panic!("ligne attendue : {autre:?}"),
        }
    }

    /// Carré de côté `cote` tracé depuis (`x`, `y`) relatifs au curseur, puis fermé.
    fn commandes_carre(x: i32, y: i32, cote: i32) -> Vec<u32> {
        let z = enc_zigzag;
        let mut commandes = vec![(1 << 3) | 1, z(x), z(y), (3 << 3) | 2];
        commandes.extend([z(cote), z(0), z(0), z(cote), z(-cote), z(0)]);
        commandes.push((1 << 3) | 7);
        commandes
    }

    #[test]
    fn decode_un_polygone_troue_en_anneaux_fermes() {
        let mut commandes = commandes_carre(0, 0, 100);
        // Le curseur est resté au dernier sommet posé, (0, 100).
        commandes.extend(commandes_carre(20, -80, 50));
        let geometrie = decoder_geometrie(&commandes, 3, 0, 0, 0, 4096.0);
        let Some(GeometrieMvt::Anneaux(anneaux)) = geometrie else {
            panic!("anneaux attendus : {geometrie:?}");
        };
        assert_eq!(anneaux.len(), 2);
        for anneau in &anneaux {
            assert_eq!(anneau.len(), 5);
            assert_eq!(anneau.first(), anneau.last());
        }
        assert!(anneaux[1][0].lon > anneaux[0][0].lon);
        assert_eq!(decoder_geometrie(&commandes, 4, 0, 0, 0, 4096.0), None);
    }

    #[test]
    fn decode_valeurs_flottantes_mvt() {
        let mut val_float = Vec::new();
        push_varint(&mut val_float, (2 << 3) | 5);
        val_float.extend_from_slice(&2.5f32.to_le_bytes());
        assert_eq!(decoder_valeur(&val_float).as_deref(), Some("2.5"));

        let mut val_double = Vec::new();
        push_varint(&mut val_double, (3 << 3) | 1);
        val_double.extend_from_slice(&1.25f64.to_le_bytes());
        assert_eq!(decoder_valeur(&val_double).as_deref(), Some("1.25"));
    }

    #[test]
    fn est_tuile_mvt_refuse_une_page_html() {
        assert!(!est_tuile_mvt(b"<html>erreur</html>"));
        assert!(est_tuile_mvt(&[]));
    }

    #[test]
    fn projeter_tuile_ne_deborde_pas_a_zoom_eleve() {
        let point = projeter_tuile(0, 0, 32, 0, 0, 4096.0);
        assert!(point.lon.is_finite());
        assert!(point.lat.is_finite());
    }
}
