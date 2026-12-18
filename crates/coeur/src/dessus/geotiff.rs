// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! GeoTIFF de la vue du dessus, pour un SIG (QGIS) : Lambert 93 (EPSG:2154), RVB et transparence, compression deflate
//! avec prédicteur horizontal, une seule bande de données. Écriture à la main : le format est court et fixe.
//!
//! Le passage pixel vers Lambert 93 est affine, exact aux trois premiers coins (haut gauche, haut droit, bas gauche) :
//! sur 30 m, l'écart de la projection à une transformation affine reste sous le millimètre (voir les essais).
//!
//! Porté de `web-measures` (`src/dessus-webgl.js` : `geotiff`).

use std::io::Write;

use flate2::Compression;
use flate2::write::ZlibEncoder;
use geo::geodesie::{LonLat, wgs84_vers_lambert93};

/// Code EPSG de Lambert 93 (RGF93).
const EPSG_LAMBERT93: u16 = 2154;
/// Octets par pixel : rouge, vert, bleu, transparence.
const OCTETS_PAR_PIXEL: usize = 4;

/// Valeurs d'une étiquette TIFF, avec leur type.
enum Valeurs {
    Ascii(Vec<u8>),
    Court(Vec<u16>),
    Long(Vec<u32>),
    Double(Vec<f64>),
}

impl Valeurs {
    /// Type TIFF : 2 ASCII, 3 SHORT, 4 LONG, 12 DOUBLE.
    fn type_tiff(&self) -> u16 {
        match self {
            Valeurs::Ascii(_) => 2,
            Valeurs::Court(_) => 3,
            Valeurs::Long(_) => 4,
            Valeurs::Double(_) => 12,
        }
    }

    fn nombre(&self) -> usize {
        match self {
            Valeurs::Ascii(v) => v.len(),
            Valeurs::Court(v) => v.len(),
            Valeurs::Long(v) => v.len(),
            Valeurs::Double(v) => v.len(),
        }
    }

    /// Valeurs en petit-boutiste.
    fn octets(&self) -> Vec<u8> {
        match self {
            Valeurs::Ascii(v) => v.clone(),
            Valeurs::Court(v) => v.iter().flat_map(|x| x.to_le_bytes()).collect(),
            Valeurs::Long(v) => v.iter().flat_map(|x| x.to_le_bytes()).collect(),
            Valeurs::Double(v) => v.iter().flat_map(|x| x.to_le_bytes()).collect(),
        }
    }
}

/// Une entrée du répertoire TIFF : son code et ses valeurs.
struct Etiquette {
    code: u16,
    valeurs: Valeurs,
}

/// Fichier GeoTIFF d'une image RGBA (`largeur` × `hauteur` pixels, ligne par ligne depuis le haut, alpha NON
/// prémultiplié). `coins` : haut gauche, haut droit, bas droit, bas gauche de l'image. `description` : texte libre, réduit
/// à l'ASCII (« ? » pour les autres caractères). Erreur si la taille ou le nombre d'octets est incohérent.
pub fn geotiff(
    largeur: u32,
    hauteur: u32,
    rgba: &[u8],
    coins: [LonLat; 4],
    description: &str,
) -> Result<Vec<u8>, String> {
    let attendu = octets_attendus(largeur, hauteur)?;
    if rgba.len() != attendu {
        return Err(format!(
            "Image de {largeur} × {hauteur} pixels : {attendu} octets attendus, {} reçus",
            rgba.len()
        ));
    }
    let bande = compresser(&avec_predicteur(rgba, largeur as usize))?;
    let etiquettes = etiquettes(largeur, hauteur, bande.len(), coins, description)?;
    Ok(ecrire(etiquettes, &bande))
}

/// Nombre d'octets d'une image RGBA de cette taille ; erreur si elle est vide ou ne tient pas dans un TIFF classique.
fn octets_attendus(largeur: u32, hauteur: u32) -> Result<usize, String> {
    let total = u64::from(largeur) * u64::from(hauteur) * OCTETS_PAR_PIXEL as u64;
    if total == 0 || total > u64::from(u32::MAX) {
        return Err(format!(
            "Image de {largeur} × {hauteur} pixels non exportable"
        ));
    }
    Ok(total as usize)
}

/// Prédicteur 2 de TIFF : chaque octet moins celui du pixel à sa gauche (modulo 256), ligne par ligne ; le premier pixel
/// de chaque ligne reste tel quel.
fn avec_predicteur(rgba: &[u8], largeur: usize) -> Vec<u8> {
    let par_ligne = largeur * OCTETS_PAR_PIXEL;
    let mut sortie = rgba.to_vec();
    for ligne in sortie.chunks_exact_mut(par_ligne) {
        for k in (OCTETS_PAR_PIXEL..par_ligne).rev() {
            ligne[k] = ligne[k].wrapping_sub(ligne[k - OCTETS_PAR_PIXEL]);
        }
    }
    sortie
}

/// Compression « deflate » au format zlib (code TIFF 8).
fn compresser(octets: &[u8]) -> Result<Vec<u8>, String> {
    let mut encodeur = ZlibEncoder::new(Vec::new(), Compression::default());
    encodeur
        .write_all(octets)
        .and_then(|()| encodeur.finish())
        .map_err(|e| format!("Compression de l'image impossible : {e}"))
}

/// Transformation affine pixel vers Lambert 93 : matrice 4 × 4 de `ModelTransformationTag`, ligne par ligne. Le coin haut
/// gauche du premier pixel est en (0, 0) ; exacte aux coins haut gauche, haut droit et bas gauche.
fn transformation(largeur: u32, hauteur: u32, coins: [LonLat; 4]) -> [f64; 16] {
    let haut_gauche = wgs84_vers_lambert93(coins[0]);
    let haut_droit = wgs84_vers_lambert93(coins[1]);
    let bas_gauche = wgs84_vers_lambert93(coins[3]);
    let (l, h) = (f64::from(largeur), f64::from(hauteur));
    [
        (haut_droit.x - haut_gauche.x) / l,
        (bas_gauche.x - haut_gauche.x) / h,
        0.0,
        haut_gauche.x,
        (haut_droit.y - haut_gauche.y) / l,
        (bas_gauche.y - haut_gauche.y) / h,
        0.0,
        haut_gauche.y,
        0.0,
        0.0,
        0.0,
        0.0,
        0.0,
        0.0,
        0.0,
        1.0,
    ]
}

/// Description en ASCII seul (autres caractères remplacés par « ? »), terminée par un octet nul.
fn description_ascii(texte: &str) -> Vec<u8> {
    texte
        .chars()
        .map(|c| if c.is_ascii() { c as u8 } else { b'?' })
        .chain([0])
        .collect()
}

/// GeoKeys : modèle projeté, pixel = surface, projection EPSG:2154.
fn cles_geographiques() -> Vec<u16> {
    vec![
        1,
        1,
        0,
        3, // version 1.1.0, trois clés
        1024,
        0,
        1,
        1, // GTModelTypeGeoKey : projeté
        1025,
        0,
        1,
        1, // GTRasterTypeGeoKey : le pixel est une surface
        3072,
        0,
        1,
        EPSG_LAMBERT93, // ProjectedCSTypeGeoKey
    ]
}

/// Étiquettes de l'image, sans l'adresse de la bande (`StripOffsets`, ajoutée à l'écriture).
fn etiquettes(
    largeur: u32,
    hauteur: u32,
    taille_bande: usize,
    coins: [LonLat; 4],
    description: &str,
) -> Result<Vec<Etiquette>, String> {
    let taille_bande =
        u32::try_from(taille_bande).map_err(|_| "Image compressée trop grande".to_owned())?;
    let etiquette = |code, valeurs| Etiquette { code, valeurs };
    Ok(vec![
        etiquette(256, Valeurs::Long(vec![largeur])),
        etiquette(257, Valeurs::Long(vec![hauteur])),
        etiquette(258, Valeurs::Court(vec![8, 8, 8, 8])),
        etiquette(259, Valeurs::Court(vec![8])), // deflate zlib
        etiquette(262, Valeurs::Court(vec![2])), // RVB
        etiquette(270, Valeurs::Ascii(description_ascii(description))),
        etiquette(277, Valeurs::Court(vec![4])),
        etiquette(278, Valeurs::Long(vec![hauteur])), // une seule bande
        etiquette(279, Valeurs::Long(vec![taille_bande])),
        etiquette(284, Valeurs::Court(vec![1])),
        etiquette(317, Valeurs::Court(vec![2])), // prédicteur horizontal
        etiquette(338, Valeurs::Court(vec![2])), // alpha non associé (non prémultiplié)
        etiquette(
            34264,
            Valeurs::Double(transformation(largeur, hauteur, coins).to_vec()),
        ),
        etiquette(34735, Valeurs::Court(cles_geographiques())),
    ])
}

/// Arrondit au multiple de 8 supérieur.
fn aligner(position: usize) -> usize {
    position.div_ceil(8) * 8
}

/// Fichier complet : en-tête, répertoire, valeurs trop longues pour l'entrée, puis la bande. Ajoute `StripOffsets`
/// (code 273) et trie les étiquettes par code croissant, comme l'exige TIFF.
fn ecrire(mut etiquettes: Vec<Etiquette>, bande: &[u8]) -> Vec<u8> {
    // L'adresse de la bande ne dépend que des autres étiquettes : la sienne (un seul LONG) tient dans son entrée.
    let nombre = etiquettes.len() + 1;
    let mut fin = 8 + 2 + 12 * nombre + 4;
    for e in &etiquettes {
        let taille = e.valeurs.octets().len();
        if taille > 4 {
            fin = aligner(fin) + taille;
        }
    }
    let debut_bande = aligner(fin);
    let debut_bande_tiff = u32::try_from(debut_bande).unwrap_or(u32::MAX);
    etiquettes.push(Etiquette {
        code: 273,
        valeurs: Valeurs::Long(vec![debut_bande_tiff]),
    });
    etiquettes.sort_by_key(|e| e.code);

    let mut fichier = vec![b'I', b'I', 42, 0, 8, 0, 0, 0]; // petit-boutiste, premier répertoire à l'octet 8
    fichier.extend((nombre as u16).to_le_bytes());
    let mut entrees = Vec::with_capacity(12 * nombre);
    let mut annexe: Vec<u8> = Vec::new();
    let debut_annexe = 8 + 2 + 12 * nombre + 4;
    for e in &etiquettes {
        let octets = e.valeurs.octets();
        entrees.extend(e.code.to_le_bytes());
        entrees.extend(e.valeurs.type_tiff().to_le_bytes());
        entrees.extend((e.valeurs.nombre() as u32).to_le_bytes());
        if octets.len() <= 4 {
            entrees.extend(&octets);
            entrees.resize(entrees.len() + 4 - octets.len(), 0);
        } else {
            annexe.resize(aligner(debut_annexe + annexe.len()) - debut_annexe, 0);
            entrees.extend(((debut_annexe + annexe.len()) as u32).to_le_bytes());
            annexe.extend(octets);
        }
    }
    fichier.extend(entrees);
    fichier.extend([0; 4]); // pas de répertoire suivant
    fichier.extend(annexe);
    fichier.resize(debut_bande, 0);
    fichier.extend(bande);
    fichier
}

/// Défait la prémultiplication de l'alpha, en place (octets RGBA) : la carte graphique rend des couleurs multipliées par
/// l'opacité, le GeoTIFF les veut seules. Opacité nulle : couleur nulle.
pub fn depremultiplier(rgba: &mut [u8]) {
    for pixel in rgba.as_chunks_mut::<OCTETS_PAR_PIXEL>().0 {
        let alpha = u32::from(pixel[3]);
        for couleur in &mut pixel[..3] {
            *couleur = match alpha {
                0 => 0,
                255 => *couleur,
                _ => ((u32::from(*couleur) * 255 + alpha / 2) / alpha).min(255) as u8,
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use tiff::decoder::{Decoder, DecodingResult};
    use tiff::tags::Tag;

    use super::*;
    use crate::dessus::cadre::cadre;

    const POSITION: LonLat = LonLat {
        lon: 5.04,
        lat: 47.32,
    };

    /// Pixels d'essai tous différents (l'alpha varie aussi).
    fn pixels(largeur: u32, hauteur: u32) -> Vec<u8> {
        (0..largeur * hauteur * 4)
            .map(|k| (k.wrapping_mul(37) ^ (k / 5)) as u8)
            .collect()
    }

    fn coins_obliques() -> [LonLat; 4] {
        cadre(POSITION, 37.0, false, false).coins
    }

    fn relire(fichier: &[u8]) -> Decoder<Cursor<&[u8]>> {
        Decoder::new(Cursor::new(fichier)).expect("TIFF lisible")
    }

    #[test]
    fn un_lecteur_independant_retrouve_les_pixels_et_les_etiquettes() {
        let (l, h) = (7, 5);
        let rgba = pixels(l, h);
        let fichier = geotiff(l, h, &rgba, coins_obliques(), "essai").unwrap();
        let mut lecteur = relire(&fichier);
        assert_eq!(lecteur.dimensions().unwrap(), (l, h));
        let DecodingResult::U8(lus) = lecteur.read_image().unwrap() else {
            panic!("octets attendus");
        };
        assert_eq!(lus, rgba);
        assert_eq!(
            lecteur.get_tag_u16_vec(Tag::BitsPerSample).unwrap(),
            [8, 8, 8, 8]
        );
        assert_eq!(lecteur.get_tag_u16_vec(Tag::Compression).unwrap(), [8]);
        assert_eq!(lecteur.get_tag_u16_vec(Tag::Predictor).unwrap(), [2]);
        assert_eq!(lecteur.get_tag_u16_vec(Tag::ExtraSamples).unwrap(), [2]);
        assert_eq!(
            lecteur.get_tag_ascii_string(Tag::ImageDescription).unwrap(),
            "essai"
        );
        assert_eq!(
            lecteur.get_tag_u16_vec(Tag::GeoKeyDirectoryTag).unwrap(),
            cles_geographiques()
        );
    }

    /// Lambert 93 du point du pixel (colonne, ligne) d'après la transformation relue dans le fichier.
    fn lambert_du_pixel(m: &[f64], colonne: f64, ligne: f64) -> (f64, f64) {
        (
            m[0] * colonne + m[1] * ligne + m[3],
            m[4] * colonne + m[5] * ligne + m[7],
        )
    }

    #[test]
    fn les_coins_sont_retrouves_sur_une_image_non_carree_a_axe_oblique() {
        let (l, h) = (16, 30);
        let coins = coins_obliques();
        let fichier = geotiff(l, h, &pixels(l, h), coins, "").unwrap();
        let m = relire(&fichier)
            .get_tag_f64_vec(Tag::ModelTransformationTag)
            .unwrap();
        let (l, h) = (f64::from(l), f64::from(h));
        let ecart = |coin: LonLat, colonne, ligne| {
            let attendu = wgs84_vers_lambert93(coin);
            let (x, y) = lambert_du_pixel(&m, colonne, ligne);
            (x - attendu.x).hypot(y - attendu.y)
        };
        // Haut gauche, haut droit et bas gauche : exacts (1 mm de tolérance, les erreurs d'arrondi sont bien plus bas)
        assert!(ecart(coins[0], 0.0, 0.0) < 0.001);
        assert!(ecart(coins[1], l, 0.0) < 0.001);
        assert!(ecart(coins[3], 0.0, h) < 0.001);
        // Bas droit : écart de la projection à l'affine, mesuré à 0,04 mm sur ce cadre de 16 × 30 m (tolérance 5 mm)
        let bas_droit = ecart(coins[2], l, h);
        assert!(bas_droit < 0.005, "bas droit : {bas_droit} m");
        // Un axe oblique donne bien des termes croisés non nuls
        assert!(m[1].abs() > 0.01 && m[4].abs() > 0.01);
    }

    #[test]
    fn une_taille_incoherente_donne_une_erreur_sans_panique() {
        let coins = coins_obliques();
        let court = geotiff(4, 4, &[0; 63], coins, "");
        assert!(court.unwrap_err().contains("64 octets attendus, 63 reçus"));
        assert!(geotiff(0, 4, &[], coins, "").is_err());
        assert!(geotiff(4, 0, &[], coins, "").is_err());
    }

    #[test]
    fn la_description_est_en_ascii_et_terminee_par_un_zero() {
        assert_eq!(description_ascii("Vue éé"), b"Vue ??\0");
    }

    #[test]
    fn le_predicteur_soustrait_le_pixel_de_gauche_ligne_par_ligne() {
        // Deux lignes de deux pixels : le premier pixel de chaque ligne reste, le second perd son voisin
        let rgba = [10, 20, 30, 40, 11, 18, 35, 255, 1, 2, 3, 4, 0, 0, 0, 0];
        assert_eq!(
            avec_predicteur(&rgba, 2),
            [
                10, 20, 30, 40, 1, 254, 5, 215, 1, 2, 3, 4, 255, 254, 253, 252
            ]
        );
    }

    #[test]
    fn depremultiplier_retrouve_la_couleur_et_vide_l_alpha_nul() {
        // Opacité 127/255 : 100 × 255 / 127 = 200,8, arrondi à 201 ; pleine opacité : inchangé ; nulle : couleur nulle ; couleur au-dessus de
        // l'alpha (arrondis de la carte graphique) : bornée à 255.
        let mut pixels = [100, 50, 0, 127, 9, 8, 7, 255, 5, 6, 7, 0, 130, 0, 1, 127];
        depremultiplier(&mut pixels);
        assert_eq!(pixels[..4], [201, 100, 0, 127]);
        assert_eq!(pixels[4..8], [9, 8, 7, 255]);
        assert_eq!(pixels[8..12], [0, 0, 0, 0]);
        assert_eq!(pixels[12..], [255, 0, 2, 127]);
    }

    /// Écrit un fichier pour un contrôle par `gdalinfo` : `VISURA_ESSAI_GEOTIFF=/chemin/vue.tif cargo test -p coeur
    /// ecrire_un_fichier_pour_gdal -- --ignored`.
    #[test]
    #[ignore = "écrit un fichier hors du dépôt, pour un contrôle manuel"]
    fn ecrire_un_fichier_pour_gdal() {
        let chemin = std::env::var("VISURA_ESSAI_GEOTIFF").expect("VISURA_ESSAI_GEOTIFF");
        let (l, h) = (160, 300);
        let rgba: Vec<u8> = (0..l * h)
            .flat_map(|k| [(k % l) as u8, (k / l) as u8, 90, (k % 256) as u8])
            .collect();
        let description = "Vue du dessus, photo Panoramax essai, 16 x 30 m";
        let fichier = geotiff(l, h, &rgba, coins_obliques(), description).unwrap();
        std::fs::write(chemin, fichier).unwrap();
    }
}
