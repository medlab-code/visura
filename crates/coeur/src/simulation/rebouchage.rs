// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Reboucher les trous d'un panorama : de leurs contours en places à la pièce à poser sur la photo. Les trous proches se
//! calculent ensemble, dans une fenêtre autour d'eux ; la pièce rend la photo du tour du trou, remplie à l'intérieur,
//! et une opacité qui s'éteint en [`FONDU`] pixels au-dehors, où elle est égale à la photo : aucun bord ne se voit.

use std::sync::atomic::AtomicBool;

use crate::dessus::contour::COLONNES;
use crate::hauteur::Direction;
use crate::points::direction;
use crate::repere::PointLocal;
use crate::simulation::ligne_peinte::{Vue, trou_de_la_ligne};
use crate::simulation::retirer::{Erreur, Reglages, dilater, retirer};
use crate::simulation::sol::SolSimulation;
use crate::simulation::trous::{
    self, Fenetre, Place, derouler, remplir_le_polygone, sous_le_vehicule,
};

/// Marge (pixels) de la fenêtre autour des trous : au-delà de la plus grande que [`retirer`] regarde.
const MARGE: usize = 260;
/// Deux trous dont les rectangles élargis d'autant (pixels) se touchent se calculent ensemble : choix de Visura.
const PROCHE: usize = 80;
/// Marge (degrés) au-dessus du véhicule où rien ne se copie, comme pour les autres sources de la simulation.
const MARGE_DU_VEHICULE: f64 = 2.5;
/// Largeur (pixels) d'un panorama en dessous de laquelle c'est l'image SD : les halos y sont plus étroits.
const LARGEUR_HD: usize = 4000;
/// Pixels lus de chaque côté d'un trou lointain pour le raccorder : choix de Visura.
const RACCORD_DU_LOINTAIN: usize = 4;
/// Opacités (sur 255) des anneaux successifs autour du trou.
const FONDU: [u8; 3] = [191, 128, 64];
/// Niveaux réduits au plus, pour les vues larges.
const NIVEAUX_MAX: usize = 7;

/// Un trou, en places du panorama.
#[derive(Clone, Debug, PartialEq)]
pub enum Trou {
    /// Le contour d'un objet.
    Objet(Vec<Place>),
    /// Les deux bords de la bande d'une ancienne ligne, aux mêmes stations.
    Ligne {
        bords: [Vec<Place>; 2],
        toute_la_bande: bool,
    },
}

impl Trou {
    fn places(&self) -> impl Iterator<Item = Place> + '_ {
        let (objet, bords) = match self {
            Self::Objet(contour) => (Some(contour), None),
            Self::Ligne { bords, .. } => (None, Some(bords)),
        };
        objet
            .into_iter()
            .chain(bords.into_iter().flatten())
            .flatten()
            .copied()
    }

    /// Le milieu, en largeur, des places du trou.
    fn milieu_en_travers(&self) -> f64 {
        let (gauche, droite) = self
            .places()
            .fold((f64::MAX, f64::MIN), |(g, d), p| (g.min(p[0]), d.max(p[0])));
        f64::midpoint(gauche, droite)
    }
}

/// Les places des trous, chacun ramené d'un seul tenant au tour le plus proche du premier : des trous de part et
/// d'autre de la couture restent voisins.
fn au_meme_tour(trous: &[Trou]) -> impl Iterator<Item = Place> + '_ {
    let repere = trous.first().map_or(0.0, Trou::milieu_en_travers);
    trous.iter().flat_map(move |trou| {
        let tours = (repere - trou.milieu_en_travers()).round();
        trou.places().map(move |[x, y]| [x + tours, y])
    })
}

/// Ce dont une pièce dépend, avec les pixels : deux demandes égales donnent la même.
#[derive(Clone, Debug, PartialEq)]
pub struct Demande {
    /// Largeur et hauteur du panorama lu.
    pub image: [usize; 2],
    pub trous: Vec<Trou>,
    /// Ce qui est à ôter ailleurs ou autrement : rien ne s'y copie.
    pub interdits: Vec<Trou>,
    /// Élévations du bord du véhicule de la photo.
    pub vehicule: Option<[f32; COLONNES]>,
}

impl Demande {
    /// La fenêtre de pixels à fournir à [`reboucher`] ; `None` sans trou.
    pub fn fenetre(&self) -> Option<Fenetre> {
        Fenetre::autour(au_meme_tour(&self.trous), self.image, MARGE)
    }
}

/// Une image RVBA de la pièce.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Niveau {
    pub largeur: usize,
    pub hauteur: usize,
    pub rgba: Vec<u8>,
}

/// Ce qui se pose sur la photo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    /// La partie du panorama qu'elle couvre.
    pub fenetre: Fenetre,
    /// L'image entière, puis ses réductions de moitié ; vide quand aucun trou n'a de pixel.
    pub niveaux: Vec<Niveau>,
    /// Pixels de chaque trou de la demande.
    pub pixels: Vec<usize>,
}

/// Les trous (leurs rangs) qui se calculent ensemble, dans l'ordre du premier de chaque groupe.
pub fn groupes(trous: &[Trou], image: [usize; 2]) -> Vec<Vec<usize>> {
    let fenetres: Vec<Option<Fenetre>> = trous
        .iter()
        .map(|t| Fenetre::autour(t.places(), image, PROCHE))
        .collect();
    let mut groupes: Vec<Vec<usize>> = Vec::new();
    for (rang, fenetre) in fenetres.iter().enumerate() {
        let Some(fenetre) = fenetre else {
            continue;
        };
        let mut reunis = vec![rang];
        groupes.retain(|groupe| {
            let touche = groupe
                .iter()
                .filter_map(|&r| fenetres[r])
                .any(|autre| se_touchent(*fenetre, autre));
            if touche {
                reunis.extend_from_slice(groupe);
            }
            !touche
        });
        reunis.sort_unstable();
        groupes.push(reunis);
    }
    groupes.sort_by_key(|g| g[0]);
    groupes
}

/// Les deux fenêtres ont des pixels communs, d'un côté ou de l'autre de la couture.
pub fn se_touchent(a: Fenetre, b: Fenetre) -> bool {
    let lignes = a.haut < b.haut + b.hauteur && b.haut < a.haut + a.hauteur;
    let tour = a.image[0] as i64;
    let colonnes = [-tour, 0, tour].iter().any(|d| {
        a.gauche < b.gauche + d + b.largeur as i64 && b.gauche + d < a.gauche + a.largeur as i64
    });
    lignes && colonnes
}

/// Les trous d'une ligne effacée, un par partie que le sol montre, à partir des deux bords au sol de sa bande (mêmes
/// stations) : derrière une crête, on ne cherche pas de peinture. La bande se prolonge jusqu'aux clics `lointains`.
pub fn trous_de_la_bande(
    sol: &SolSimulation,
    bords: &[Vec<PointLocal>],
    lointains: &[Direction],
    toute_la_bande: bool,
) -> Vec<Trou> {
    let [gauche, droite] = bords else {
        return Vec::new();
    };
    let vers = sol.vers_la_photo();
    let stations: Vec<Option<[Place; 2]>> = gauche
        .iter()
        .zip(droite)
        .map(|(&g, &d)| {
            (sol.visible(g) && sol.visible(d)).then(|| {
                [g, d].map(|p| {
                    let (x, y) = trous::place(vers(p));
                    [x, y]
                })
            })
        })
        .collect();
    let mut parties: Vec<[Vec<Place>; 2]> = stations
        .split(Option::is_none)
        .filter(|partie| partie.len() > 1)
        .map(|partie| {
            let mut bords = [0, 1]
                .map(|cote| -> Vec<Place> { partie.iter().flatten().map(|s| s[cote]).collect() });
            let depart = bords[0][0][0];
            bords.iter_mut().for_each(|b| derouler(b, depart));
            bords
        })
        .collect();
    prolonger_au_loin(&mut parties, sol.pose().cap, lointains);
    parties
        .into_iter()
        .map(|bords| Trou::Ligne {
            bords,
            toute_la_bande,
        })
        .collect()
}

/// Prolonge, droit dans l'image et à demi-largeur constante, le bout de bande le plus proche de chaque clic lointain
/// jusqu'à lui.
fn prolonger_au_loin(parties: &mut [[Vec<Place>; 2]], cap: f64, lointains: &[Direction]) {
    let mut clics = lointains.to_vec();
    clics.sort_by(|a, b| a.elevation.total_cmp(&b.elevation));
    for clic in clics {
        let [est, nord, haut] = direction(clic.cap - cap, clic.elevation);
        let (x, y) = trous::place([est, haut, nord]);
        let station = |partie: &[Vec<Place>; 2], fin: bool| {
            let k = if fin { partie[0].len() - 1 } else { 0 };
            [partie[0][k], partie[1][k]]
        };
        // Écart en travers, au plus court autour du tour, et en hauteur ; la largeur d'une place vaut deux hauteurs
        let ecart = |[g, d]: [Place; 2]| {
            let travers = x - (g[0] + d[0]) / 2.0;
            (2.0 * (travers - travers.round())).hypot(y - (g[1] + d[1]) / 2.0)
        };
        let Some((rang, fin)) = (0..parties.len())
            .flat_map(|rang| [(rang, false), (rang, true)])
            .min_by(|&(a, fa), &(b, fb)| {
                ecart(station(&parties[a], fa)).total_cmp(&ecart(station(&parties[b], fb)))
            })
        else {
            return;
        };
        let [g, d] = station(&parties[rang], fin);
        let milieu = (g[0] + d[0]) / 2.0;
        let centre = [x + (milieu - x).round(), y];
        let demi = [(d[0] - g[0]) / 2.0, (d[1] - g[1]) / 2.0];
        for (bord, signe) in parties[rang].iter_mut().zip([-1.0, 1.0]) {
            let place = [centre[0] + signe * demi[0], centre[1] + signe * demi[1]];
            let ou = if fin { bord.len() } else { 0 };
            bord.insert(ou, place);
        }
    }
}

/// La fenêtre d'un trou et celle d'une demande se touchent : il est alors à lui interdire.
pub fn voisin(trou: &Trou, fenetre: Fenetre) -> bool {
    Fenetre::autour(trou.places(), fenetre.image, 0).is_some_and(|f| se_touchent(f, fenetre))
}

/// Les places déroulées en pixels de la fenêtre, d'un seul tenant, puis un tour plus à gauche et plus à droite.
fn en_pixels(places: &[Place], fenetre: Fenetre) -> [Vec<[f64; 2]>; 3] {
    let decalage = places.first().map_or(0.0, |&p| {
        fenetre.en_pixels(p)[0] - (p[0] * fenetre.image[0] as f64 - fenetre.gauche as f64)
    });
    [-1.0, 0.0, 1.0].map(|tour| {
        places
            .iter()
            .map(|p| {
                let x = p[0] * fenetre.image[0] as f64 - fenetre.gauche as f64;
                [
                    x + decalage + tour * fenetre.image[0] as f64,
                    p[1] * fenetre.image[1] as f64 - fenetre.haut as f64,
                ]
            })
            .collect()
    })
}

/// Ajoute au masque ce que couvre le trou : le contour d'un objet, élargi, ou la peinture d'une ligne.
fn marquer([masque, route, loin]: [&mut [bool]; 3], vue: &Vue<'_>, fenetre: Fenetre, trou: &Trou) {
    let hd = fenetre.image[0] >= LARGEUR_HD;
    match trou {
        Trou::Objet(contour) => {
            let mut interieur = vec![false; masque.len()];
            for polygone in en_pixels(contour, fenetre) {
                remplir_le_polygone(&mut interieur, fenetre.largeur, &polygone);
            }
            let halo = if hd { 4 } else { 2 };
            let elargi = dilater(fenetre.largeur, fenetre.hauteur, &interieur, halo);
            masque.iter_mut().zip(elargi).for_each(|(m, e)| *m |= e);
        }
        Trou::Ligne {
            bords,
            toute_la_bande,
        } => {
            let tours = [en_pixels(&bords[0], fenetre), en_pixels(&bords[1], fenetre)];
            let halo = if hd { 5 } else { 2 };
            for tour in 0..3 {
                let bords = [tours[0][tour].clone(), tours[1][tour].clone()];
                let largeur = fenetre.largeur as f64;
                if bords[0]
                    .iter()
                    .any(|p| (-largeur..2.0 * largeur).contains(&p[0]))
                {
                    trou_de_la_ligne(masque, route, loin, vue, &bords, halo, *toute_la_bande);
                }
            }
        }
    }
}

/// Les pixels de la fenêtre sous le véhicule, à `marge` degrés près.
fn sous(fenetre: Fenetre, vehicule: Option<&[f32; COLONNES]>, marge: f64) -> Vec<bool> {
    let [largeur, hauteur] = [fenetre.largeur, fenetre.hauteur];
    (0..largeur * hauteur)
        .map(|i| {
            let place = fenetre.place_du_pixel(i % largeur, i / largeur);
            vehicule.is_some_and(|e| sous_le_vehicule(e, place, marge))
        })
        .collect()
}

/// Reprend le lointain ligne de pixels par ligne de pixels, d'un bord du trou à l'autre : la route n'y est faite que de
/// bandes en travers (ombres, reprises), qu'une copie prise ailleurs couperait. `bloque` : pixels à ne pas lire.
fn raccorder_le_lointain(rvb: &mut [u8], largeur: usize, loin: &[bool], bloque: &[bool]) {
    for (y, ligne) in loin.chunks(largeur).enumerate() {
        let debut = y * largeur;
        let mut x = 0;
        while x < largeur {
            if !ligne[x] {
                x += 1;
                continue;
            }
            let fin = (x..largeur).find(|&f| !ligne[f]).unwrap_or(largeur);
            // Moyenne des premiers pixels lisibles en partant du trou ; un autre trou lointain arrête la lecture
            let bord = |pixels: &mut dyn Iterator<Item = usize>| -> Option<[f64; 3]> {
                let lus: Vec<usize> = pixels
                    .take(RACCORD_DU_LOINTAIN)
                    .take_while(|&i| !ligne[i] && !bloque[debut + i])
                    .collect();
                let somme = |k: usize| -> f64 {
                    lus.iter()
                        .map(|i| f64::from(rvb[3 * (debut + i) + k]))
                        .sum()
                };
                (!lus.is_empty()).then(|| std::array::from_fn(|k| somme(k) / lus.len() as f64))
            };
            let (gauche, droite) = (bord(&mut (0..x).rev()), bord(&mut (fin..largeur)));
            if let Some((g, d)) = gauche.or(droite).zip(droite.or(gauche)) {
                for i in x..fin {
                    let part = (i - x + 1) as f64 / (fin - x + 1) as f64;
                    for k in 0..3 {
                        rvb[3 * (debut + i) + k] = (g[k] + (d[k] - g[k]) * part).round() as u8;
                    }
                }
            }
            x = fin;
        }
    }
}

/// La pièce d'une demande, `rvb` étant les pixels de `fenetre` (celle de [`Demande::fenetre`]).
///
/// # Errors
///
/// Comme [`retirer`].
pub fn reboucher(
    demande: &Demande,
    fenetre: Fenetre,
    rvb: &[u8],
    annuler: &AtomicBool,
) -> Result<Piece, Erreur> {
    let (largeur, hauteur) = (fenetre.largeur, fenetre.hauteur);
    let vehicule = demande.vehicule.as_ref();
    // Le véhicule ne se copie pas, ni à sa marge, et n'est pas à reboucher
    let interdit = sous(fenetre, vehicule, MARGE_DU_VEHICULE);
    let cache = sous(fenetre, vehicule, 0.0);
    let vue = Vue {
        largeur,
        rvb,
        interdit: &cache,
    };
    let mut trou = vec![false; largeur * hauteur];
    let mut pixels = Vec::with_capacity(demande.trous.len());
    let (mut route, mut loin) = (trou.clone(), trou.clone());
    for t in &demande.trous {
        let mut seul = vec![false; trou.len()];
        marquer([&mut seul, &mut route, &mut loin], &vue, fenetre, t);
        // Une ligne tient déjà compte du véhicule : sa peinture se prolonge sous un contour trop large
        if matches!(t, Trou::Objet(_)) {
            seul.iter_mut().zip(&cache).for_each(|(s, c)| *s &= !c);
        }
        pixels.push(seul.iter().filter(|&&s| s).count());
        trou.iter_mut().zip(seul).for_each(|(a, b)| *a |= b);
    }
    // Sauf l'enrobé reconnu autour d'une ligne prolongée : sans lui, le trou n'aurait rien où se raccorder
    let mut bloque: Vec<bool> = interdit.iter().zip(&route).map(|(i, r)| *i && !r).collect();
    let mut ailleurs = vec![false; trou.len()];
    for t in &demande.interdits {
        match t {
            Trou::Objet(_) => marquer([&mut bloque, &mut route, &mut ailleurs], &vue, fenetre, t),
            Trou::Ligne { bords, .. } => {
                let bande = Trou::Ligne {
                    bords: bords.clone(),
                    toute_la_bande: true,
                };
                marquer(
                    [&mut bloque, &mut route, &mut ailleurs],
                    &vue,
                    fenetre,
                    &bande,
                );
            }
        }
    }
    let mut rempli = retirer(
        largeur,
        hauteur,
        rvb,
        &trou,
        Some(&bloque),
        &Reglages::default(),
        annuler,
    )?;
    raccorder_le_lointain(&mut rempli, largeur, &loin, &bloque);
    Ok(composer(fenetre, &rempli, &trou, pixels))
}

/// La pièce rognée autour du trou, son opacité et ses réductions.
fn composer(fenetre: Fenetre, rempli: &[u8], trou: &[bool], pixels: Vec<usize>) -> Piece {
    let (largeur, hauteur) = (fenetre.largeur, fenetre.hauteur);
    let mut opacite: Vec<u8> = trou.iter().map(|&t| if t { 255 } else { 0 }).collect();
    let mut avant = trou.to_vec();
    for valeur in FONDU {
        let apres = dilater(largeur, hauteur, &avant, 1);
        for ((o, a), b) in opacite.iter_mut().zip(&apres).zip(&avant) {
            if *a && !b {
                *o = valeur;
            }
        }
        avant = apres;
    }
    let mut boite: Option<[usize; 4]> = None;
    for (i, _) in opacite.iter().enumerate().filter(|(_, o)| **o > 0) {
        let (x, y) = (i % largeur, i / largeur);
        let [x0, y0, x1, y1] = boite.unwrap_or([x, y, x + 1, y + 1]);
        boite = Some([x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1)]);
    }
    let Some([x0, y0, x1, y1]) = boite else {
        return Piece {
            fenetre,
            niveaux: Vec::new(),
            pixels,
        };
    };
    let rognee = Fenetre {
        gauche: fenetre.gauche + x0 as i64,
        haut: fenetre.haut + y0,
        largeur: x1 - x0,
        hauteur: y1 - y0,
        image: fenetre.image,
    };
    let rgba = (y0..y1)
        .flat_map(|y| (x0..x1).map(move |x| y * largeur + x))
        .flat_map(|i| {
            [
                rempli[3 * i],
                rempli[3 * i + 1],
                rempli[3 * i + 2],
                opacite[i],
            ]
        })
        .collect();
    let mut niveaux = vec![Niveau {
        largeur: rognee.largeur,
        hauteur: rognee.hauteur,
        rgba,
    }];
    while niveaux.len() < NIVEAUX_MAX
        && let Some(dernier) = niveaux.last()
        && dernier.largeur.max(dernier.hauteur) > 1
    {
        niveaux.push(reduire(dernier));
    }
    Piece {
        fenetre: rognee,
        niveaux,
        pixels,
    }
}

/// De moitié : la couleur est la moyenne, l'opacité la plus forte, pour que la ligne ne reparaisse pas de loin.
fn reduire(niveau: &Niveau) -> Niveau {
    let (largeur, hauteur) = ((niveau.largeur / 2).max(1), (niveau.hauteur / 2).max(1));
    let rgba = (0..largeur * hauteur)
        .flat_map(|i| {
            let (x, y) = (i % largeur, i / largeur);
            let quatre = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(dx, dy)| {
                let x = (2 * x + dx).min(niveau.largeur - 1);
                let y = (2 * y + dy).min(niveau.hauteur - 1);
                4 * (y * niveau.largeur + x)
            });
            let canal = |k: usize| quatre.map(|d| u32::from(niveau.rgba[d + k]));
            let moyenne = |k| ((canal(k).iter().sum::<u32>() + 2) / 4) as u8;
            let fort = canal(3).into_iter().max().unwrap_or(0) as u8;
            [moyenne(0), moyenne(1), moyenne(2), fort]
        })
        .collect();
    Niveau {
        largeur,
        hauteur,
        rgba,
    }
}

#[cfg(test)]
mod tests;
