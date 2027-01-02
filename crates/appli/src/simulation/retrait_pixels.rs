// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Le travail de fond d'un rebouchage : les pixels de la fenêtre, pris aux tuiles HD (gardées en mémoire ou
//! téléchargées) ou, à défaut, à l'image SD, puis le calcul de `coeur::simulation::rebouchage`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use coeur::simulation::rebouchage::{Demande, Piece, reboucher};
use coeur::simulation::trous::Fenetre;
use services::panoramax::GrilleTuiles;

use crate::photo::image_valide;
use crate::photo::rendu_photo::Image;
use crate::photo::telechargement::{Contenu, LireUneImage, decoder};

/// Tuiles lues à la fois.
const TUILES_A_LA_FOIS: usize = 4;

/// D'où viennent les pixels d'une photo.
#[derive(Clone)]
pub struct Sources {
    pub sd: Arc<Image>,
    /// Les tuiles HD, quand la photo en a et que la carte graphique les montre.
    pub grille: Option<GrilleTuiles>,
    pub lire: LireUneImage,
}

impl Sources {
    /// Largeur et hauteur du panorama où se posent les trous.
    pub fn dimensions(&self) -> [usize; 2] {
        match &self.grille {
            Some(g) => [
                (g.colonnes * g.largeur_tuile) as usize,
                (g.lignes * g.hauteur_tuile) as usize,
            ],
            None => [self.sd.largeur as usize, self.sd.hauteur as usize],
        }
    }
}

/// Une tuile illisible fait calculer sur l'image SD : elle n'est pas redemandée tant que rien ne change.
pub fn calculer(
    demande: &Demande,
    sources: &Sources,
    annuler: &AtomicBool,
) -> Result<Piece, String> {
    let fenetre = demande.fenetre().ok_or("aucun trou")?;
    let rvb = match sources
        .grille
        .as_ref()
        .map(|grille| des_tuiles(grille, &sources.lire, fenetre, annuler))
    {
        Some(Ok(rvb)) => rvb,
        _ if annuler.load(Ordering::Relaxed) => return Err("annulé".to_owned()),
        _ => de_l_image(&sources.sd, fenetre),
    };
    reboucher(demande, fenetre, &rvb, annuler).map_err(|e| e.to_string())
}

/// Les pixels de la fenêtre lus dans `image`, de la taille du panorama ou non (entre ses pixels sinon).
fn de_l_image(image: &Image, fenetre: Fenetre) -> Vec<u8> {
    let (largeur, hauteur) = (image.largeur as usize, image.hauteur as usize);
    let pixel = |x: i64, y: i64| {
        let x = x.rem_euclid(largeur as i64) as usize;
        let y = y.clamp(0, hauteur as i64 - 1) as usize;
        &image.rgba[4 * (y * largeur + x)..][..3]
    };
    let mut rvb = Vec::with_capacity(3 * fenetre.largeur * fenetre.hauteur);
    for y in 0..fenetre.hauteur {
        for x in 0..fenetre.largeur {
            let [u, v] = fenetre.place_du_pixel(x, y);
            let (u, v) = (u * largeur as f64 - 0.5, v * hauteur as f64 - 0.5);
            let (i, j) = (u.floor(), v.floor());
            let (a, b) = (u - i, v - j);
            let (i, j) = (i as i64, j as i64);
            let coins = [
                pixel(i, j),
                pixel(i + 1, j),
                pixel(i, j + 1),
                pixel(i + 1, j + 1),
            ];
            let poids = [(1.0 - a) * (1.0 - b), a * (1.0 - b), (1.0 - a) * b, a * b];
            rvb.extend((0..3).map(|k| {
                let somme: f64 = coins
                    .iter()
                    .zip(poids)
                    .map(|(c, p)| f64::from(c[k]) * p)
                    .sum();
                somme.round() as u8
            }));
        }
    }
    rvb
}

/// Les tuiles (colonne, ligne) que la fenêtre couvre.
fn tuiles_de(grille: &GrilleTuiles, fenetre: Fenetre) -> Vec<(u32, u32)> {
    let (l, h) = (grille.largeur_tuile as i64, grille.hauteur_tuile as i64);
    let premiere = fenetre.gauche.div_euclid(l);
    let derniere = (fenetre.gauche + fenetre.largeur as i64 - 1).div_euclid(l);
    let mut colonnes: Vec<u32> = (premiere..=derniere)
        .map(|c| c.rem_euclid(i64::from(grille.colonnes)) as u32)
        .collect();
    colonnes.sort_unstable();
    colonnes.dedup();
    let haut = fenetre.haut as i64 / h;
    let bas = (fenetre.haut + fenetre.hauteur - 1) as i64 / h;
    (haut..=bas.min(i64::from(grille.lignes) - 1))
        .flat_map(|ligne| colonnes.iter().map(move |&c| (c, ligne as u32)))
        .collect()
}

fn lire_une_tuile(lire: &LireUneImage, url: &str) -> Result<Image, String> {
    let image = decoder(&lire(url)?, Contenu::Tuile(0, 0))?;
    image_valide(&image)
        .then_some(image)
        .ok_or_else(|| "image vide".to_owned())
}

/// Copie dans `rvb` ce que la tuile (`colonne`, `ligne`) couvre de la fenêtre.
fn copier(
    rvb: &mut [u8],
    fenetre: Fenetre,
    grille: &GrilleTuiles,
    tuile: (u32, u32),
    image: &Image,
) {
    let [largeur_tuile, hauteur_tuile] =
        [grille.largeur_tuile, grille.hauteur_tuile].map(|v| v as usize);
    let (colonne, ligne) = (tuile.0 as usize, tuile.1 as usize);
    for y in 0..fenetre.hauteur {
        let dans = (fenetre.haut + y).checked_sub(ligne * hauteur_tuile);
        let Some(ty) = dans.filter(|&ty| ty < hauteur_tuile.min(image.hauteur as usize)) else {
            continue;
        };
        for x in 0..fenetre.largeur {
            let dans = fenetre.colonne(x).checked_sub(colonne * largeur_tuile);
            let Some(tx) = dans.filter(|&tx| tx < largeur_tuile.min(image.largeur as usize)) else {
                continue;
            };
            let source = 4 * (ty * image.largeur as usize + tx);
            let cible = 3 * (y * fenetre.largeur + x);
            rvb[cible..cible + 3].copy_from_slice(&image.rgba[source..source + 3]);
        }
    }
}

fn des_tuiles(
    grille: &GrilleTuiles,
    lire: &LireUneImage,
    fenetre: Fenetre,
    annuler: &AtomicBool,
) -> Result<Vec<u8>, String> {
    let mut rvb = vec![0; 3 * fenetre.largeur * fenetre.hauteur];
    for lot in tuiles_de(grille, fenetre).chunks(TUILES_A_LA_FOIS) {
        if annuler.load(Ordering::Relaxed) {
            return Err("annulé".to_owned());
        }
        let lues: Vec<Result<Image, String>> = std::thread::scope(|s| {
            let fils: Vec<_> = lot
                .iter()
                .map(|&(c, l)| s.spawn(move || lire_une_tuile(lire, &grille.url(c, l))))
                .collect();
            fils.into_iter()
                .map(|f| {
                    f.join()
                        .unwrap_or_else(|_| Err("lecture interrompue".to_owned()))
                })
                .collect()
        });
        for (&tuile, image) in lot.iter().zip(lues) {
            copier(&mut rvb, fenetre, grille, tuile, &image?);
        }
    }
    Ok(rvb)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grille() -> GrilleTuiles {
        GrilleTuiles {
            gabarit: "{TileCol}_{TileRow}".to_owned(),
            largeur_tuile: 16,
            hauteur_tuile: 8,
            colonnes: 4,
            lignes: 4,
        }
    }

    #[test]
    fn la_fenetre_prend_ses_tuiles_de_part_et_d_autre_de_la_couture() {
        let fenetre = Fenetre {
            gauche: -4,
            haut: 6,
            largeur: 8,
            hauteur: 4,
            image: [64, 32],
        };
        let mut tuiles = tuiles_de(&grille(), fenetre);
        tuiles.sort_unstable();
        assert_eq!(tuiles, [(0, 0), (0, 1), (3, 0), (3, 1)]);
        let mut rvb = vec![0; 3 * 8 * 4];
        let tuile = Image {
            largeur: 16,
            hauteur: 8,
            rgba: vec![7; 4 * 16 * 8],
        };
        copier(&mut rvb, fenetre, &grille(), (3, 1), &tuile);
        // Colonnes 60 à 63 (les quatre de gauche), lignes 8 et 9
        assert_eq!(rvb.iter().filter(|&&v| v == 7).count(), 3 * 4 * 2);
    }

    #[test]
    fn l_image_sd_se_lit_a_la_taille_du_panorama() {
        let image = Image {
            largeur: 4,
            hauteur: 2,
            rgba: [[0, 0, 0, 255], [200, 200, 200, 255]].concat().repeat(4),
        };
        let fenetre = Fenetre {
            gauche: 0,
            haut: 0,
            largeur: 8,
            hauteur: 4,
            image: [8, 4],
        };
        let rvb = de_l_image(&image, fenetre);
        assert_eq!(rvb.len(), 96);
        // Aux quarts entre deux pixels : un et trois quarts de l'un à l'autre
        assert!(rvb.iter().all(|&v| v == 50 || v == 150));
        assert!(rvb.contains(&50) && rvb.contains(&150));
    }
}
