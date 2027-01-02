// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Altitude NGF-IGN69 : grille RAF20 de l'IGN (ondulation du géoïde), comme le fait PROJ.
//!
//! La grille est celle que PROJ distribue (PROJ-data, `fr_ign_RAF20.tif`, 340 Ko, Licence Ouverte Etalab 2.0,
//! « Dérivé d'un travail de l'IGN France »), copiée dans `donnees/` et embarquée dans le programme : 421 × 381
//! nœuds, 1/30° × 0,025°, France métropolitaine. Lue sans GDAL, et seulement dans le format de ce fichier :
//! GeoTIFF petit-boutiste, flottants 32 bits, une bande, tuiles compressées (deflate zlib) avec le prédicteur des
//! flottants (TIFF, prédicteur 3). Porté de `web-measures` (`py/geoid.py`).

use std::collections::HashMap;
use std::fmt;
use std::io::Read;
use std::sync::LazyLock;

use flate2::read::ZlibDecoder;

static FICHIER_RAF20: &[u8] = include_bytes!("../donnees/fr_ign_RAF20.tif");

/// Écart plausible entre l'ellipsoïde et NGF-IGN69 en France (m), comme le plugin.
pub const PLAGE_ONDULATION: (f64, f64) = (30.0, 70.0);

/// Taille maximale (en nœuds ou en pixels) d'un côté de grille ou de tuile, pour borner la mémoire d'un fichier
/// corrompu.
const COTE_MAX: usize = 4096;

/// Grille illisible.
#[derive(Clone, Debug, PartialEq)]
pub enum ErreurGeoide {
    PasUnTiff,
    FormatInattendu,
    CompressionNonPriseEnCharge,
    PasAuxNoeuds,
    /// Fichier tronqué ou corrompu (cas propre à Rust : Python lève alors une erreur de `struct` ou de `zlib`).
    Illisible,
}

impl fmt::Display for ErreurGeoide {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::PasUnTiff => "pas un fichier TIFF",
            Self::FormatInattendu => "format de grille inattendu (flottants 32 bits, une bande)",
            Self::CompressionNonPriseEnCharge => "compression de grille non prise en charge",
            Self::PasAuxNoeuds => "grille attendue aux nœuds (PixelIsPoint)",
            Self::Illisible => "grille illisible",
        };
        write!(f, "{message}")
    }
}

impl std::error::Error for ErreurGeoide {}

/// Entrée d'un répertoire TIFF : type de la valeur et octets de la valeur.
struct Entree<'a> {
    genre: u16,
    octets: &'a [u8],
}

type Entrees<'a> = HashMap<u16, Entree<'a>>;

fn lire_u16(octets: &[u8], debut: usize) -> Result<u16, ErreurGeoide> {
    let brut = octets
        .get(debut..debut + 2)
        .ok_or(ErreurGeoide::Illisible)?;
    Ok(u16::from_le_bytes([brut[0], brut[1]]))
}

fn lire_u32(octets: &[u8], debut: usize) -> Result<u32, ErreurGeoide> {
    let brut = octets
        .get(debut..debut + 4)
        .ok_or(ErreurGeoide::Illisible)?;
    Ok(u32::from_le_bytes([brut[0], brut[1], brut[2], brut[3]]))
}

/// Répertoire des étiquettes du fichier : valeur de chacune, en ligne (4 octets au plus) ou à son adresse.
fn lire_entrees(octets: &[u8]) -> Result<Entrees<'_>, ErreurGeoide> {
    if octets.get(..4) != Some(b"II*\0".as_slice()) {
        return Err(ErreurGeoide::PasUnTiff);
    }
    let repertoire = lire_u32(octets, 4)? as usize;
    let nombre = lire_u16(octets, repertoire)? as usize;
    let mut entrees = HashMap::new();
    for i in 0..nombre {
        let entree = 12usize
            .checked_mul(i)
            .and_then(|d| d.checked_add(2))
            .and_then(|d| repertoire.checked_add(d))
            .ok_or(ErreurGeoide::Illisible)?;
        let etiquette = lire_u16(octets, entree)?;
        let genre = lire_u16(octets, entree + 2)?;
        let compte = lire_u32(octets, entree + 4)? as usize;
        let taille_valeur: usize = match genre {
            3 => 2,
            4 | 11 => 4,
            12 => 8,
            _ => 1,
        };
        let taille = taille_valeur
            .checked_mul(compte)
            .ok_or(ErreurGeoide::Illisible)?;
        let debut = if taille <= 4 {
            entree + 8
        } else {
            lire_u32(octets, entree + 8)? as usize
        };
        let fin = debut.checked_add(taille).ok_or(ErreurGeoide::Illisible)?;
        let brut = octets.get(debut..fin).ok_or(ErreurGeoide::Illisible)?;
        entrees.insert(
            etiquette,
            Entree {
                genre,
                octets: brut,
            },
        );
    }
    Ok(entrees)
}

/// Entiers (courts ou longs) d'une étiquette ; vide si l'étiquette est absente ou d'un autre type.
fn entiers(entrees: &Entrees, etiquette: u16) -> Vec<usize> {
    match entrees.get(&etiquette) {
        Some(e) if e.genre == 3 => e
            .octets
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c) as usize)
            .collect(),
        Some(e) if e.genre == 4 => e
            .octets
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| u32::from_le_bytes(*c) as usize)
            .collect(),
        _ => Vec::new(),
    }
}

/// Réels (doubles) d'une étiquette ; vide si l'étiquette est absente ou d'un autre type.
fn reels(entrees: &Entrees, etiquette: u16) -> Vec<f64> {
    match entrees.get(&etiquette) {
        Some(e) if e.genre == 12 => e
            .octets
            .as_chunks::<8>()
            .0
            .iter()
            .map(|c| f64::from_le_bytes(*c))
            .collect(),
        _ => Vec::new(),
    }
}

/// Première valeur d'une étiquette entière, ou `None`.
fn premier(entrees: &Entrees, etiquette: u16) -> Option<usize> {
    entiers(entrees, etiquette).first().copied()
}

/// Grille d'ondulation du géoïde (m), interpolée linéairement entre les nœuds.
pub struct Grille {
    colonnes: usize,
    lignes: usize,
    /// Pas en longitude et en latitude (degrés).
    dx: f64,
    dy: f64,
    /// Longitude et latitude du nœud en haut à gauche (degrés).
    lon0: f64,
    lat0: f64,
    /// Ondulations, ligne par ligne (du nord au sud).
    valeurs: Vec<f32>,
}

impl Grille {
    /// Décode un fichier au format de `fr_ign_RAF20.tif`.
    pub fn decoder(octets: &[u8]) -> Result<Self, ErreurGeoide> {
        let t = lire_entrees(octets)?;
        let colonnes = premier(&t, 256).ok_or(ErreurGeoide::FormatInattendu)?;
        let lignes = premier(&t, 257).ok_or(ErreurGeoide::FormatInattendu)?;
        let (largeur_tuile, hauteur_tuile) = (
            premier(&t, 322).ok_or(ErreurGeoide::FormatInattendu)?,
            premier(&t, 323).ok_or(ErreurGeoide::FormatInattendu)?,
        );
        let flottants_32_une_bande = premier(&t, 258) == Some(32)
            && premier(&t, 339) == Some(3)
            && premier(&t, 277) == Some(1);
        let cotes_acceptes = [colonnes, lignes, largeur_tuile, hauteur_tuile]
            .iter()
            .all(|c| (2..=COTE_MAX).contains(c));
        if !flottants_32_une_bande || !cotes_acceptes {
            return Err(ErreurGeoide::FormatInattendu);
        }
        if premier(&t, 259) != Some(8) || premier(&t, 317) != Some(3) {
            return Err(ErreurGeoide::CompressionNonPriseEnCharge);
        }
        let cles = entiers(&t, 34735);
        let aux_noeuds = cles
            .as_chunks::<4>()
            .0
            .iter()
            .skip(1)
            .find(|cle| cle[0] == 1025)
            .map(|cle| cle[3]);
        if !cles.is_empty() && aux_noeuds != Some(2) {
            return Err(ErreurGeoide::PasAuxNoeuds);
        }
        let (echelle, repere) = (reels(&t, 33550), reels(&t, 33922));
        if echelle.len() < 2 || repere.len() < 5 {
            return Err(ErreurGeoide::FormatInattendu);
        }
        let mut grille = Self {
            colonnes,
            lignes,
            dx: echelle[0],
            dy: echelle[1],
            lon0: repere[3],
            lat0: repere[4],
            valeurs: vec![0.0; colonnes * lignes],
        };
        let (adresses, tailles) = (entiers(&t, 324), entiers(&t, 325));
        let tuiles_par_ligne = colonnes.div_ceil(largeur_tuile);
        let tuiles_attendues = tuiles_par_ligne
            .checked_mul(lignes.div_ceil(hauteur_tuile))
            .ok_or(ErreurGeoide::FormatInattendu)?;
        if adresses.len() != tailles.len() || adresses.len() > tuiles_attendues {
            return Err(ErreurGeoide::FormatInattendu);
        }
        for (k, (&debut, &taille)) in adresses.iter().zip(&tailles).enumerate() {
            let compresse = octets
                .get(debut..debut.saturating_add(taille))
                .ok_or(ErreurGeoide::Illisible)?;
            let brut = decompresser(compresse, largeur_tuile * hauteur_tuile * 4)?;
            grille.ranger_tuile(
                &brut,
                k / tuiles_par_ligne,
                k % tuiles_par_ligne,
                (largeur_tuile, hauteur_tuile),
            );
        }
        Ok(grille)
    }

    /// Recopie une tuile décodée (prédicteur 3) dans la grille ; les pixels hors de la grille sont ignorés.
    fn ranger_tuile(&mut self, brut: &[u8], ty: usize, tx: usize, (tw, th): (usize, usize)) {
        for r in 0..th {
            let ligne = ty * th + r;
            if ligne >= self.lignes {
                break;
            }
            let octets = &brut[r * tw * 4..(r + 1) * tw * 4];
            let mut cumul = 0u8; // octets différenciés, rangés par plan (poids fort d'abord)
            let cumules: Vec<u8> = octets
                .iter()
                .map(|&b| {
                    cumul = cumul.wrapping_add(b);
                    cumul
                })
                .collect();
            for c in 0..tw {
                let colonne = tx * tw + c;
                if colonne < self.colonnes {
                    let valeur = [
                        cumules[c],
                        cumules[tw + c],
                        cumules[2 * tw + c],
                        cumules[3 * tw + c],
                    ];
                    self.valeurs[ligne * self.colonnes + colonne] = f32::from_be_bytes(valeur);
                }
            }
        }
    }

    fn valeur(&self, colonne: usize, ligne: usize) -> f64 {
        f64::from(self.valeurs[ligne * self.colonnes + colonne])
    }

    /// Ondulation du géoïde (m) au point, ou `None` hors de la grille (ou si une coordonnée n'est pas un nombre).
    pub fn ondulation(&self, lon: f64, lat: f64) -> Option<f64> {
        let x = (lon - self.lon0) / self.dx;
        let y = (self.lat0 - lat) / self.dy;
        let dans_la_grille = (0.0..=(self.colonnes - 1) as f64).contains(&x)
            && (0.0..=(self.lignes - 1) as f64).contains(&y);
        if !dans_la_grille {
            return None;
        }
        let i = (x as usize).min(self.colonnes - 2);
        let j = (y as usize).min(self.lignes - 2);
        let (fx, fy) = (x - i as f64, y - j as f64);
        let haut = self.valeur(i, j) * (1.0 - fx) + self.valeur(i + 1, j) * fx;
        let bas = self.valeur(i, j + 1) * (1.0 - fx) + self.valeur(i + 1, j + 1) * fx;
        Some(haut * (1.0 - fy) + bas * fy)
    }
}

/// Décompresse une tuile (zlib) ; elle doit contenir au moins `taille_attendue` octets.
fn decompresser(compresse: &[u8], taille_attendue: usize) -> Result<Vec<u8>, ErreurGeoide> {
    let mut brut = Vec::with_capacity(taille_attendue);
    ZlibDecoder::new(compresse)
        .take(taille_attendue as u64)
        .read_to_end(&mut brut)
        .map_err(|_| ErreurGeoide::Illisible)?;
    if brut.len() < taille_attendue {
        return Err(ErreurGeoide::Illisible);
    }
    Ok(brut)
}

/// Grille RAF20 embarquée, décodée à la première utilisation.
static RAF20: LazyLock<Option<Grille>> = LazyLock::new(|| Grille::decoder(FICHIER_RAF20).ok());

/// Ondulation du géoïde RAF20 (m) au point, ou `None` hors de la grille.
pub fn ondulation(lon: f64, lat: f64) -> Option<f64> {
    RAF20.as_ref()?.ondulation(lon, lat)
}

/// Altitude NGF-IGN69 (m) d'un point d'altitude ellipsoïdale, ou `None` (hors de France, valeur invraisemblable,
/// altitude qui n'est pas un nombre fini).
pub fn altitude_ngf(lon: f64, lat: f64, ellipsoidale: f64) -> Option<f64> {
    altitude_depuis_ondulation(ondulation(lon, lat), ellipsoidale)
}

fn altitude_depuis_ondulation(ondulation: Option<f64>, ellipsoidale: f64) -> Option<f64> {
    let n = ondulation?;
    if !ellipsoidale.is_finite() || !(PLAGE_ONDULATION.0..=PLAGE_ONDULATION.1).contains(&n) {
        return None;
    }
    Some(ellipsoidale - n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grille() -> &'static Grille {
        RAF20.as_ref().expect("la grille embarquée se décode")
    }

    #[test]
    fn grille_embarquee_decodee() {
        let g = grille();
        assert_eq!((g.colonnes, g.lignes), (421, 381));
        assert_eq!((g.lon0, g.lat0), (-5.5, 51.5));
    }

    #[test]
    fn ondulation_a_dijon() {
        let n = ondulation(5.04, 47.32).unwrap();
        assert!((40.0..55.0).contains(&n), "ondulation {n}"); // environ 48 m
        assert!((ondulation(3.0, 46.5).unwrap() - 48.2).abs() < 2.0);
    }

    #[test]
    fn altitude_ngf_a_dijon() {
        let h = altitude_ngf(5.04, 47.32, 300.0).unwrap();
        assert!((h - (300.0 - ondulation(5.04, 47.32).unwrap())).abs() < 1e-12);
        assert!((40.0..260.0).contains(&h));
    }

    #[test]
    fn hors_grille_ou_invraisemblable() {
        assert_eq!(ondulation(-6.0, 47.0), None);
        assert_eq!(ondulation(5.0, 55.0), None);
        assert_eq!(altitude_ngf(2.35, 38.0, 100.0), None);
        assert_eq!(altitude_depuis_ondulation(Some(29.9), 100.0), None);
        assert_eq!(altitude_depuis_ondulation(Some(70.1), 100.0), None);
        assert_eq!(altitude_depuis_ondulation(Some(48.0), 100.0), Some(52.0));
    }

    #[test]
    fn pas_de_panique_sur_les_valeurs_extremes() {
        for (lon, lat) in [
            (f64::NAN, 47.0),
            (5.0, f64::NAN),
            (f64::INFINITY, 47.0),
            (5.0, f64::NEG_INFINITY),
            (f64::MAX, f64::MIN),
        ] {
            assert_eq!(ondulation(lon, lat), None);
        }
        assert_eq!(altitude_ngf(5.04, 47.32, f64::NAN), None);
        assert_eq!(altitude_ngf(5.04, 47.32, f64::INFINITY), None);
    }

    #[test]
    fn bords_de_la_grille() {
        let g = grille();
        let lon_max = g.lon0 + (g.colonnes - 1) as f64 * g.dx;
        let lat_min = g.lat0 - (g.lignes - 1) as f64 * g.dy;
        assert!(ondulation(g.lon0, g.lat0).is_some());
        assert!(ondulation(lon_max, lat_min).is_some());
        assert!(ondulation(lon_max + 1e-6, lat_min).is_none());
    }

    #[test]
    fn fichiers_refuses() {
        assert_eq!(Grille::decoder(b"").err(), Some(ErreurGeoide::PasUnTiff));
        assert_eq!(
            Grille::decoder(b"MM\0*\0\0\0\x08").err(),
            Some(ErreurGeoide::PasUnTiff)
        );
        assert_eq!(
            Grille::decoder(&FICHIER_RAF20[..2000]).err(),
            Some(ErreurGeoide::Illisible)
        );
        assert_eq!(
            Grille::decoder(&FICHIER_RAF20[..8]).err(),
            Some(ErreurGeoide::Illisible)
        );
        // Compte démesuré sur une étiquette : refusé sans débordement.
        let mut forge = FICHIER_RAF20.to_vec();
        let rep = lire_u32(&forge, 4).unwrap() as usize;
        forge[rep + 2 + 4..rep + 2 + 8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(Grille::decoder(&forge).err(), Some(ErreurGeoide::Illisible));
    }
}
