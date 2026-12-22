// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Décodage de la bande de ciel d'une photo équirectangulaire (JPEG), pour l'inclinaison par les verticales.
//!
//! Repris de `mesures-core` (`decode.rs`, vérifié contre Pillow), lui-même porté de `decode_band` de
//! `py/web_worker.py` de `web-measures` : luminance seule, réduite dès le décodage par la mise à l'échelle de la DCT
//! (1/2, 1/4 ou 1/8, comme `Image.draft` de Pillow), éventuellement réduite encore en bilinéaire jusqu'à `largeur`
//! colonnes, puis rognée aux lignes de la bande d'élévation `elevation_min..elevation_max`.
//!
//! Choix de la crate `jpeg-decoder` : elle sait réduire à la DCT (IDCT 1/2, 1/4, 1/8, donc sans passer par la pleine
//! taille de 12 288 px), ce que `zune-jpeg` 0.5 ne sait pas (il sait en revanche sortir la luminance seule, mais à
//! pleine taille). `jpeg-decoder` ne rend pas la luminance seule d'un JPEG en couleur (`ColorTransform::None` est
//! inutilisable en 4:2:0 : il écrit les plans à plat et déborde) : on décode en RVB à l'échelle réduite, puis on
//! recalcule la luminance BT.601 (celle de la conversion JPEG), à ±1 près de la valeur Y d'origine. Sans la
//! dépendance `rayon` (pas de threads : compilable pour `wasm32-unknown-unknown`).
//!
//! L'équivalence avec Pillow n'est pas au bit près : l'IDCT réduite de `jpeg-decoder` n'est pas celle de libjpeg.

use jpeg_decoder::{Decoder, PixelFormat};

/// Bande décodée : les lignes `premiere_ligne..` de l'image réduite entière, de `hauteur` × `largeur` pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Bande {
    /// Niveaux de gris en `f32`, ligne par ligne.
    pub pixels: Vec<f32>,
    /// Première ligne de la bande dans l'image réduite entière.
    pub premiere_ligne: usize,
    /// Hauteur de l'image réduite entière (pas celle de la bande).
    pub hauteur: usize,
    /// Largeur de l'image réduite, donc de la bande.
    pub largeur: usize,
}

/// Pixels au plus d'une photo décodée ici (les plus grandes photos à 360° en ont environ 75 millions) : quelques octets
/// suffisent à annoncer une image de plusieurs milliards de pixels, dont le décodage remplirait la mémoire.
const PIXELS_MAX: usize = 100_000_000;

/// Vrai si une photo de ces dimensions peut être décodée.
fn dimensions_acceptees(largeur: usize, hauteur: usize) -> bool {
    largeur * hauteur <= PIXELS_MAX
}

/// Coefficients d'un filtre : pour chaque sortie, `(premier pixel d'entrée, poids normalisés)`.
type Coefficients = Vec<(usize, Vec<f32>)>;

/// Photo équirectangulaire en niveaux de gris, réduite à `largeur` colonnes au plus et rognée à la bande d'élévation
/// `elevation_min..elevation_max` (degrés). `None` si le JPEG est illisible ou si l'image n'est pas équirectangulaire
/// (`largeur_pleine < 2 × hauteur_pleine − 2`).
pub fn decoder_bande(
    octets: &[u8],
    largeur: usize,
    elevation_min: f64,
    elevation_max: f64,
) -> Option<Bande> {
    if largeur == 0 {
        return None;
    }
    let mut decodeur = Decoder::new(octets);
    decodeur.read_info().ok()?;
    let info = decodeur.info()?;
    let (largeur_source, hauteur_source) = (usize::from(info.width), usize::from(info.height));
    if !dimensions_acceptees(largeur_source, hauteur_source) {
        return None;
    }
    // Même demande que `draft` : au moins `min(largeur, largeur_source)` colonnes, hauteur proportionnelle.
    let largeur_voulue = largeur.min(largeur_source);
    let hauteur_voulue =
        (largeur_voulue as f64 * hauteur_source as f64 / largeur_source as f64).round() as usize;
    let (largeur_pleine, hauteur_pleine) = decodeur
        .scale(
            u16::try_from(largeur_voulue).ok()?,
            u16::try_from(hauteur_voulue.max(1)).ok()?,
        )
        .ok()
        .map(|(l, h)| (usize::from(l), usize::from(h)))?;
    if largeur_pleine < (2 * hauteur_pleine).saturating_sub(2) {
        return None; // pas une photo équirectangulaire
    }
    let (l, h) = (
        largeur.min(largeur_pleine),
        (largeur.min(largeur_pleine) as f64 * hauteur_pleine as f64 / largeur_pleine as f64).round()
            as usize,
    );
    let ligne0 = ((90.0 - elevation_max) / 180.0 * h as f64) as usize;
    let ligne1 = (((90.0 - elevation_min) / 180.0 * h as f64) as usize).min(h);
    if ligne1 <= ligne0 {
        return None;
    }
    let pixels = decodeur.decode().ok()?;
    let n = largeur_pleine * hauteur_pleine;
    let luminance = |p: &[u8; 3]| -> u8 {
        // Y = 0,299 R + 0,587 G + 0,114 B, en virgule fixe (16 bits), arrondi.
        ((19595 * u32::from(p[0]) + 38470 * u32::from(p[1]) + 7471 * u32::from(p[2]) + 32768) >> 16)
            as u8
    };
    if (l, h) == (largeur_pleine, hauteur_pleine) {
        let bande = match info.pixel_format {
            PixelFormat::L8 if pixels.len() >= n => pixels[ligne0 * l..ligne1 * l]
                .iter()
                .map(|&p| f32::from(p))
                .collect(),
            PixelFormat::RGB24 if pixels.len() >= 3 * n => pixels[3 * ligne0 * l..3 * ligne1 * l]
                .as_chunks::<3>()
                .0
                .iter()
                .map(|p| f32::from(luminance(p)))
                .collect(),
            _ => return None,
        };
        return Some(Bande {
            pixels: bande,
            premiere_ligne: ligne0,
            hauteur: h,
            largeur: l,
        });
    }
    let coef_verticaux = coefficients_plage(hauteur_pleine, h, ligne0, ligne1);
    let source_y0 = coef_verticaux.iter().map(|(d, _)| *d).min().unwrap_or(0);
    let source_y1 = coef_verticaux
        .iter()
        .map(|(d, p)| d + p.len())
        .max()
        .unwrap_or(source_y0)
        .min(hauteur_pleine);
    let hauteur_bande_source = source_y1 - source_y0;
    let coef_horizontaux = coefficients_plage(largeur_pleine, l, 0, l);
    let mut milieu = vec![0u8; l * hauteur_bande_source];
    match info.pixel_format {
        PixelFormat::L8 if pixels.len() >= n => {
            passe_horizontale(
                &pixels[source_y0 * largeur_pleine..source_y1 * largeur_pleine],
                largeur_pleine,
                l,
                &coef_horizontaux,
                &mut milieu,
            );
            drop(pixels);
        }
        PixelFormat::RGB24 if pixels.len() >= 3 * n => {
            let mut ligne_gris = vec![0u8; largeur_pleine];
            for y in 0..hauteur_bande_source {
                let debut = 3 * (source_y0 + y) * largeur_pleine;
                for (gris, p) in ligne_gris
                    .iter_mut()
                    .zip(pixels[debut..debut + 3 * largeur_pleine].as_chunks::<3>().0)
                {
                    *gris = luminance(p);
                }
                passe_horizontale_ligne(
                    &ligne_gris,
                    &coef_horizontaux,
                    &mut milieu[y * l..(y + 1) * l],
                );
            }
            drop(pixels);
        }
        _ => return None,
    }
    let bande = passe_verticale_bande(&milieu, l, source_y0, &coef_verticaux)
        .into_iter()
        .map(f32::from)
        .collect();
    Some(Bande {
        pixels: bande,
        premiere_ligne: ligne0,
        hauteur: h,
        largeur: l,
    })
}

/// Coefficients d'un filtre triangulaire (bilinéaire de Pillow, avec élargissement à la réduction) :
/// pour les sorties `sortie0..sortie1`, `(premier pixel d'entrée, poids normalisés)`.
fn coefficients_plage(
    n_entree: usize,
    n_sortie: usize,
    sortie0: usize,
    sortie1: usize,
) -> Coefficients {
    let echelle = n_entree as f64 / n_sortie as f64;
    let filtre = echelle.max(1.0);
    let support = filtre; // rayon du filtre triangulaire : 1 pixel de sortie
    (sortie0..sortie1)
        .map(|i| {
            let centre = (i as f64 + 0.5) * echelle;
            let debut = ((centre - support).floor().max(0.0)) as usize;
            let fin = ((centre + support).ceil() as usize).min(n_entree);
            let mut poids: Vec<f64> = (debut..fin)
                .map(|j| {
                    let x = ((j as f64 + 0.5 - centre) / filtre).abs();
                    (1.0 - x).max(0.0)
                })
                .collect();
            let somme: f64 = poids.iter().sum();
            if somme > 0.0 {
                poids.iter_mut().for_each(|p| *p /= somme);
            }
            (debut, poids.into_iter().map(|p| p as f32).collect())
        })
        .collect()
}

#[inline]
fn arrondi_octet(v: f32) -> u8 {
    v.round().clamp(0.0, 255.0) as u8
}

fn passe_horizontale_ligne(ligne: &[u8], coefficients: &Coefficients, sortie: &mut [u8]) {
    for (pixel, (debut, poids)) in sortie.iter_mut().zip(coefficients) {
        let somme: f32 = poids
            .iter()
            .zip(&ligne[*debut..])
            .map(|(p, &v)| p * f32::from(v))
            .sum();
        *pixel = arrondi_octet(somme);
    }
}

fn passe_horizontale(
    source: &[u8],
    largeur_entree: usize,
    largeur_sortie: usize,
    coefficients: &Coefficients,
    milieu: &mut [u8],
) {
    for (ligne, sortie) in source
        .chunks_exact(largeur_entree)
        .zip(milieu.chunks_exact_mut(largeur_sortie))
    {
        passe_horizontale_ligne(ligne, coefficients, sortie);
    }
}

fn passe_verticale_bande(
    milieu: &[u8],
    largeur_sortie: usize,
    source_y0: usize,
    coefficients: &Coefficients,
) -> Vec<u8> {
    let mut sortie = Vec::with_capacity(largeur_sortie * coefficients.len());
    let mut cumul = vec![0.0f32; largeur_sortie];
    for (debut, poids) in coefficients {
        cumul.fill(0.0);
        for (k, &p) in poids.iter().enumerate() {
            let ligne_debut = (debut - source_y0 + k) * largeur_sortie;
            let ligne = &milieu[ligne_debut..ligne_debut + largeur_sortie];
            for (c, &v) in cumul.iter_mut().zip(ligne) {
                *c += p * f32::from(v);
            }
        }
        sortie.extend(cumul.iter().map(|&s| arrondi_octet(s)));
    }
    sortie
}

/// Réduction bilinéaire séparable d'une image 8 bits (horizontale puis verticale, arrondi à l'octet à chaque passe
/// comme Pillow).
#[cfg(test)]
fn reduire_bilineaire(
    source: &[u8],
    largeur_entree: usize,
    hauteur_entree: usize,
    largeur_sortie: usize,
    hauteur_sortie: usize,
) -> Vec<u8> {
    let horizontaux = coefficients_plage(largeur_entree, largeur_sortie, 0, largeur_sortie);
    let mut milieu = vec![0u8; largeur_sortie * hauteur_entree];
    passe_horizontale(
        source,
        largeur_entree,
        largeur_sortie,
        &horizontaux,
        &mut milieu,
    );
    let verticaux = coefficients_plage(hauteur_entree, hauteur_sortie, 0, hauteur_sortie);
    passe_verticale_bande(&milieu, largeur_sortie, 0, &verticaux)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn une_image_geante_n_est_pas_decodee() {
        assert!(dimensions_acceptees(12_288, 6_144), "plus grandes photos");
        assert!(!dimensions_acceptees(65_500, 32_700));
    }

    #[test]
    fn octets_illisibles() {
        assert!(decoder_bande(b"pas un jpeg", 6144, -45.0, 3.0).is_none());
        assert!(decoder_bande(&[], 6144, -45.0, 3.0).is_none());
        assert!(decoder_bande(&[], 0, -45.0, 3.0).is_none());
    }

    #[test]
    fn reduction_conserve_un_aplat() {
        let source = vec![100u8; 40 * 20];
        let reduite = reduire_bilineaire(&source, 40, 20, 16, 8);
        assert_eq!(reduite.len(), 16 * 8);
        assert!(reduite.iter().all(|&p| p == 100));
    }

    #[test]
    fn bande_reduite_identique_a_image_entiere() {
        let (l_entree, h_entree, l_sortie, h_sortie) = (64, 32, 48, 24);
        let source: Vec<u8> = (0..l_entree * h_entree)
            .map(|i| ((i * 37 + 13) % 256) as u8)
            .collect();
        let entiere = reduire_bilineaire(&source, l_entree, h_entree, l_sortie, h_sortie);
        let (ligne0, ligne1) = (6, 15);
        let horizontaux = coefficients_plage(l_entree, l_sortie, 0, l_sortie);
        let verticaux = coefficients_plage(h_entree, h_sortie, ligne0, ligne1);
        let source_y0 = verticaux.iter().map(|(d, _)| *d).min().unwrap();
        let source_y1 = verticaux.iter().map(|(d, p)| d + p.len()).max().unwrap();
        let mut milieu = vec![0u8; l_sortie * (source_y1 - source_y0)];
        passe_horizontale(
            &source[source_y0 * l_entree..source_y1 * l_entree],
            l_entree,
            l_sortie,
            &horizontaux,
            &mut milieu,
        );
        let bande = passe_verticale_bande(&milieu, l_sortie, source_y0, &verticaux);
        assert_eq!(bande, entiere[ligne0 * l_sortie..ligne1 * l_sortie]);
    }
}
