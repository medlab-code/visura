// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Retirer un objet d'une photo : le trou est rempli avec des morceaux de la photo prise autour de lui.
//!
//! Point d'entrée : [`retirer`]. Le remplissage est celui de l'outil « Remove » de PhotoCraft (A. Newson et al.,
//! *Non-Local Patch-Based Image Inpainting*, IPOL 7, 2017), repris sous licence MIT dans les fichiers voisins :
//! - [`nonlocal`] : recherche des petits carrés ressemblants et raccords ;
//! - [`remove`] : découpage en tuiles des trous longs et fins, repli quand rien n'est à copier ;
//! - [`poisson`] : membrane qui efface les écarts de teinte ;
//! - [`peel_frontier`], [`square_dilate`], [`inpaint`], [`interrupt`] : outils des précédents ;
//! - [`fils`] : partage du calcul entre fils.
//!
//! Le trou est séparé en morceaux, traités l'un après l'autre, chacun dans une fenêtre autour de lui : le temps suit
//! la taille des morceaux et non celle de la photo.

mod fils;
mod inpaint;
mod interrupt;
mod nonlocal;
mod peel_frontier;
mod poisson;
mod remove;
mod square_dilate;

#[cfg(test)]
mod essais;

use std::fmt;
use std::sync::atomic::AtomicBool;

use interrupt::Interrupt;
use nonlocal::Params;

/// Deux morceaux du trou séparés par au plus `2 × PROCHE` pixels sont traités ensemble : remplis à part, chacun
/// verrait l'autre comme un obstacle à un endroit où le raccord doit être continu.
const PROCHE: usize = 7;
/// Bornes de la marge de la fenêtre autour d'un morceau, en pixels.
const MARGE_MIN: usize = 80;
const MARGE_MAX: usize = 250;

/// Ce qui règle un remplissage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reglages {
    /// Graine des tirages : la même entrée avec la même graine donne la même image.
    pub graine: u64,
    /// Nombre de fils de calcul ; 0 : autant que la machine en offre. Sans effet sur le résultat.
    pub fils: usize,
}

impl Default for Reglages {
    fn default() -> Self {
        Self { graine: 1, fils: 0 }
    }
}

/// Pourquoi un remplissage n'a pas eu lieu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Erreur {
    /// L'image ou un masque n'a pas la taille annoncée.
    Tailles {
        largeur: usize,
        hauteur: usize,
        octets: usize,
        trou: usize,
        interdit: Option<usize>,
    },
    /// Tous les pixels sont dans le trou ou interdits.
    RienACopier,
    /// Arrêt demandé.
    Annule,
}

impl fmt::Display for Erreur {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Tailles {
                largeur,
                hauteur,
                octets,
                trou,
                interdit,
            } => {
                write!(
                    f,
                    "tailles incohérentes pour une image de {largeur} × {hauteur} : {octets} octets, trou de {trou}"
                )?;
                interdit.map_or(Ok(()), |n| write!(f, ", masque interdit de {n}"))
            }
            Self::RienACopier => f.write_str(
                "rien à copier : le trou et les pixels interdits couvrent toute l'image",
            ),
            Self::Annule => f.write_str("remplissage annulé"),
        }
    }
}

impl std::error::Error for Erreur {}

/// Rectangle de pixels : `x0..x1` × `y0..y1`.
#[derive(Clone, Copy)]
struct Cadre {
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
}

impl Cadre {
    fn elargi(self, marge: usize, largeur: usize, hauteur: usize) -> Self {
        Self {
            x0: self.x0.saturating_sub(marge),
            y0: self.y0.saturating_sub(marge),
            x1: (self.x1 + marge).min(largeur),
            y1: (self.y1 + marge).min(hauteur),
        }
    }

    /// Indices dans l'image des pixels du cadre, ligne par ligne.
    fn indices(self, largeur: usize) -> impl Iterator<Item = usize> {
        (self.y0..self.y1).flat_map(move |y| y * largeur + self.x0..y * largeur + self.x1)
    }
}

/// Un morceau du trou et le rectangle qui l'entoure.
struct Morceau {
    pixels: Vec<usize>,
    cadre: Cadre,
}

/// Les morceaux du trou, dans l'ordre de lecture de leur premier pixel.
fn morceaux(largeur: usize, hauteur: usize, trou: &[bool]) -> Vec<Morceau> {
    // Morceaux connexes (huit voisins) du trou grossi : cela réunit ceux qui sont proches.
    let mut libre = square_dilate::dilate_square(largeur, hauteur, trou, PROCHE);
    let mut liste = Vec::new();
    let mut pile = Vec::new();
    for depart in 0..trou.len() {
        if !libre[depart] {
            continue;
        }
        libre[depart] = false;
        pile.push(depart);
        let mut m = Morceau {
            pixels: Vec::new(),
            cadre: Cadre {
                x0: largeur,
                y0: hauteur,
                x1: 0,
                y1: 0,
            },
        };
        while let Some(i) = pile.pop() {
            let (x, y) = (i % largeur, i / largeur);
            if trou[i] {
                m.pixels.push(i);
                let c = m.cadre;
                m.cadre = Cadre {
                    x0: c.x0.min(x),
                    y0: c.y0.min(y),
                    x1: c.x1.max(x + 1),
                    y1: c.y1.max(y + 1),
                };
            }
            for vy in y.saturating_sub(1)..(y + 2).min(hauteur) {
                for vx in x.saturating_sub(1)..(x + 2).min(largeur) {
                    let v = vy * largeur + vx;
                    if libre[v] {
                        libre[v] = false;
                        pile.push(v);
                    }
                }
            }
        }
        liste.push(m);
    }
    liste
}

/// La marge de la fenêtre : l'épaisseur du morceau (deux fois son rayon), bornée. Un trou épais a besoin de chercher
/// plus loin ; un trou fin trouve de quoi copier tout près.
fn marge(largeur: usize, hauteur: usize, m: &Morceau) -> usize {
    // Un pixel de plus tout autour : la distance au bord du trou se mesure de l'extérieur.
    let c = m.cadre.elargi(1, largeur, hauteur);
    let cote = c.x1 - c.x0;
    let mut masque = vec![false; cote * (c.y1 - c.y0)];
    for &i in &m.pixels {
        masque[(i / largeur - c.y0) * cote + i % largeur - c.x0] = true;
    }
    let rayon = remove::hole_radius(cote, c.y1 - c.y0, &masque) as usize;
    rayon.saturating_mul(2).clamp(MARGE_MIN, MARGE_MAX)
}

/// Remplit le `trou` (un booléen par pixel) d'une image RVB de 8 bits, ligne par ligne, à partir de ses alentours.
///
/// Les pixels `interdit`s ne sont jamais copiés (véhicule, autre objet à ôter) et ne sont pas modifiés ; un pixel à
/// la fois interdit et dans le trou est rempli. L'image rendue est identique à l'entrée hors du trou. `annuler`, mis
/// à vrai par un autre fil, arrête le calcul.
///
/// # Errors
///
/// [`Erreur::Tailles`] si une longueur ne correspond pas à `largeur` × `hauteur`, [`Erreur::RienACopier`] s'il ne reste
/// aucun pixel à copier, [`Erreur::Annule`] après un arrêt demandé.
pub fn retirer(
    largeur: usize,
    hauteur: usize,
    rvb: &[u8],
    trou: &[bool],
    interdit: Option<&[bool]>,
    reglages: &Reglages,
    annuler: &AtomicBool,
) -> Result<Vec<u8>, Erreur> {
    let coherent = largeur.checked_mul(hauteur).is_some_and(|n| {
        n.checked_mul(3) == Some(rvb.len())
            && trou.len() == n
            && interdit.is_none_or(|m| m.len() == n)
    });
    if !coherent {
        let interdit = interdit.map(<[bool]>::len);
        return Err(Erreur::Tailles {
            largeur,
            hauteur,
            octets: rvb.len(),
            trou: trou.len(),
            interdit,
        });
    }
    let mut sortie = rvb.to_vec();
    if !trou.contains(&true) {
        return Ok(sortie);
    }
    let est_interdit = |i: usize| interdit.is_some_and(|m| m[i]);
    if (0..trou.len()).all(|i| trou[i] || est_interdit(i)) {
        return Err(Erreur::RienACopier);
    }
    let ctl = Interrupt::new(annuler);
    let fils = match reglages.fils {
        0 => std::thread::available_parallelism().map_or(1, usize::from),
        n => n,
    };
    // Ce qui reste à remplir : les morceaux suivants ne doivent pas être copiés dans le morceau en cours.
    let mut reste = trou.to_vec();
    // Un seul masque pour tous les morceaux, remis à zéro après chacun : la photo peut être grande.
    let mut a_remplir = vec![false; trou.len()];
    for (k, m) in morceaux(largeur, hauteur, trou).iter().enumerate() {
        ctl.check().map_err(|_| Erreur::Annule)?;
        m.pixels.iter().for_each(|&i| a_remplir[i] = true);
        let decoupe = |c: Cadre| -> (Vec<bool>, Vec<bool>) {
            c.indices(largeur)
                .map(|i| (a_remplir[i], !a_remplir[i] && (reste[i] || est_interdit(i))))
                .unzip()
        };
        let mut cadre = m.cadre.elargi(marge(largeur, hauteur, m), largeur, hauteur);
        let (mut sous_trou, mut bloques) = decoupe(cadre);
        // Aucun carré propre dans la fenêtre (entourée de pixels interdits) : chercher dans toute la photo.
        if !nonlocal::has_source(
            cadre.x1 - cadre.x0,
            cadre.y1 - cadre.y0,
            &sous_trou,
            &bloques,
        ) {
            cadre = Cadre {
                x0: 0,
                y0: 0,
                x1: largeur,
                y1: hauteur,
            };
            (sous_trou, bloques) = decoupe(cadre);
        }
        let image: Vec<f32> = cadre
            .indices(largeur)
            .flat_map(|i| {
                sortie[3 * i..3 * i + 3]
                    .iter()
                    .map(|v| f32::from(*v) / 255.0)
            })
            .collect();
        let params = Params {
            seed: reglages.graine.wrapping_add((k as u64) << 32),
            threads: fils,
            ..Params::default()
        };
        let (l, h) = (cadre.x1 - cadre.x0, cadre.y1 - cadre.y0);
        let rempli = remove::remove_with(
            nonlocal::Input {
                w: l,
                h,
                ch: 3,
                img: &image,
                hole: &sous_trou,
                blocked: &bloques,
            },
            &params,
            ctl,
        )
        .map_err(|_| Erreur::Annule)?;
        for ((i, pixel), dedans) in cadre
            .indices(largeur)
            .zip(rempli.as_chunks::<3>().0)
            .zip(&sous_trou)
        {
            if *dedans {
                for (o, v) in sortie[3 * i..3 * i + 3].iter_mut().zip(pixel) {
                    *o = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                }
                reste[i] = false;
            }
        }
        m.pixels.iter().for_each(|&i| a_remplir[i] = false);
    }
    ctl.check().map_err(|_| Erreur::Annule)?;
    Ok(sortie)
}

/// Le masque élargi de `rayon` pixels (voisinage carré).
pub(super) fn dilater(largeur: usize, hauteur: usize, masque: &[bool], rayon: usize) -> Vec<bool> {
    square_dilate::dilate_square(largeur, hauteur, masque, rayon)
}
