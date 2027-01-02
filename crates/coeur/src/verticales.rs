// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Inclinaison d'une photo 360° calculée d'après ses verticales, sans clic.
//!
//! Repris de `mesures-core` (`autotilt.rs`, vérifié contre Python), porté de `py/core/autotilt.py` (`segments`,
//! `_refine`, `_clusters`, `_gap`, `fit`) et de la logique de `py/web_tilt.py` (`estimate`) de `web-measures`. Une
//! caméra montée sur un véhicule penche avec lui (1 à 3° sur les photos imajbox) ; sur une photo équirectangulaire de
//! niveau, les arêtes verticales du monde (angles de façades, poteaux, encadrements) restent verticales dans l'image,
//! et la caméra penchée, elles s'inclinent selon une loi connue.
//!
//! 1. Bandes de `HAUTEUR_BANDE` degrés d'élévation, au-dessus de l'horizon (le sol, les véhicules et la voiture de
//!    prise de vue sont en dessous) : pour chaque pente possible, somme du gradient horizontal le long de droites de
//!    cette pente (transformée de Radon locale). Une arête rectiligne y fait un pic net : sa position et sa pente
//!    donnent un segment.
//! 2. Chaque segment impose, comme le ferait un objet vertical, que la vraie verticale soit dans le plan qui contient
//!    la caméra et le segment. Moindres carrés sur des centaines de segments, rejet itératif des segments qui ne sont
//!    pas vraiment verticaux (arbres, toits, objets penchés).
//!
//! Validé à Pouilly-en-Auxois (photos imajbox) : une inclinaison imposée de 1° est retrouvée à 0,05° près ; il faut
//! des bâtiments ou des poteaux tout autour (en campagne : pas assez de verticales).
//!
//! Fidélité à numpy : les opérations gardent le type et l'ordre de sommation de la version Python.
//! - `einsum("kr,krx->x", …)` de `segments` accumule en `f32`, la pente (k) en boucle extérieure puis la ligne (r),
//!   sans multiplication-addition fusionnée : vérifié bit à bit contre numpy ;
//! - les sommes sur le dernier axe (`sum(axis=…)`) suivent la sommation par paires de numpy (voir `paires_f64`) ;
//! - `np.round` arrondit au pair le plus proche (`round_ties_even`), `argmax` rend le premier maximum.

use serde::{Deserialize, Serialize};
use std::fmt;

use crate::decodage::{Bande, decoder_bande};
use crate::inclinaison::{produit_scalaire, produit_vectoriel, unitaire};
use crate::points::{Vecteur, direction};

/// Bande analysée (degrés au-dessus de l'horizon).
pub const ELEVATION_MIN: f64 = 3.0;
pub const ELEVATION_MAX: f64 = 45.0;
/// Hauteur d'une bande d'analyse (degrés) : arêtes courtes ou coupées comprises.
pub const HAUTEUR_BANDE: f64 = 2.5;
/// Pente maximale retenue (pixels par pixel, environ 6,8°) : une verticale vue à 45° au-dessus de l'horizon penche de
/// deux fois l'inclinaison de la caméra (jusqu'à 3° sur l'imajbox).
pub const PENTE_MAX: f64 = 0.12;
/// Pentes calculées, de part et d'autre.
pub const PLAGE_PENTES: f64 = 0.13;
pub const NOMBRE_PENTES: usize = 131;
/// Largeur de travail (photo HD imajbox : 12 288, décodée au demi).
pub const LARGEUR: usize = 6144;
pub const SEGMENTS_MIN: usize = 40;
/// Incertitude maximale acceptée (degrés).
pub const SIGMA_MAX: f64 = 0.25;
/// Degrés de cap : segments d'une même arête (incertitude).
pub const LARGEUR_ARETE: f64 = 0.3;
/// Degrés : pieds dans une même grappe de cette largeur, une même arête (inclinée de 1 à 2°, le pied glisse d'environ
/// inclinaison · tan(élévation) d'une bande à l'autre).
pub const FUSION_ARETES: f64 = 1.5;
/// Seuils de la fragilité (voir [`Verticales::raison_fragile`]) : provisoires, à caler sur des photos de référence.
/// Plus grand secteur d'azimut sans arête (degrés) : au-delà, arêtes d'un seul côté.
pub const SECTEUR_VIDE_FRAGILE: f64 = 150.0;
/// Arêtes distinctes : en dessous, trop peu.
pub const ARETES_FRAGILE: usize = 8;
/// Incertitude par axe (degrés), tangage ou roulis.
pub const SIGMA_FRAGILE: f64 = 0.15;
/// Au-delà (degrés), l'inclinaison est sûrement fausse (verticales à seuil élargi : objets penchés).
pub const INCLINAISON_MAX: f64 = 10.0;
/// Verticales refusées pour les mesures (incertitude au-delà de [`SIGMA_MAX`]) mais gardées jusqu'à cette incertitude
/// (degrés), mieux que la pente de la route (±1°). Giratoire b47b4351 (08/11/2026) : 73 segments à ±0,42°, roulis de
/// 3,0° contre 0,95° par la route ; largeur 8,06 m pour 8,0 m mesurés sur le terrain (9,08 m par la route).
pub const SIGMA_ELARGI: f64 = 0.5;

/// Dispersion minimale des segments retenus (radians) : `math.radians(0.05)`.
fn dispersion_min() -> f64 {
    0.05_f64.to_radians()
}

/// Direction (cap, élévation) en degrés.
pub type Direction = (f64, f64);

/// Segment quasi vertical : direction du bas, direction du haut.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    pub bas: Direction,
    pub haut: Direction,
}

// ---------------------------------------------------------------------------------------------------------------
// Sommation par paires de numpy
// ---------------------------------------------------------------------------------------------------------------

/// Définit une somme identique à `np.add.reduce` sur un axe contigu (`pairwise_sum` de numpy) : moins de 8
/// éléments en séquence ; jusqu'à 128, huit accumulateurs puis leur arbre ; au-delà, coupure en deux moitiés.
macro_rules! somme_par_paires {
    ($nom:ident, $t:ty) => {
        fn $nom(a: &[$t]) -> $t {
            let n = a.len();
            if n < 8 {
                let mut total: $t = 0.0;
                for &v in a {
                    total += v;
                }
                total
            } else if n <= 128 {
                let mut r = [0.0 as $t; 8];
                r.copy_from_slice(&a[..8]);
                let fin = n - n % 8;
                let mut i = 8;
                while i < fin {
                    for j in 0..8 {
                        r[j] += a[i + j];
                    }
                    i += 8;
                }
                let mut total = ((r[0] + r[1]) + (r[2] + r[3])) + ((r[4] + r[5]) + (r[6] + r[7]));
                while i < n {
                    total += a[i];
                    i += 1;
                }
                total
            } else {
                let mut moitie = n / 2;
                moitie -= moitie % 8;
                $nom(&a[..moitie]) + $nom(&a[moitie..])
            }
        }
    };
}
somme_par_paires!(paires_f32, f32);
somme_par_paires!(paires_f64, f64);

/// `np.median` d'un tableau `f32` (moyenne des deux valeurs centrales si le nombre est pair, en `f32`).
fn mediane_f32(valeurs: &[f32]) -> f32 {
    let mut copie = valeurs.to_vec();
    let n = copie.len();
    let milieu = n / 2;
    let haut = *copie.select_nth_unstable_by(milieu, f32::total_cmp).1;
    if n % 2 == 1 {
        haut
    } else {
        let bas = copie[..milieu]
            .iter()
            .copied()
            .max_by(f32::total_cmp)
            .unwrap_or(haut);
        (bas + haut) / 2.0
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Segments
// ---------------------------------------------------------------------------------------------------------------

/// `np.linspace(-PLAGE_PENTES, PLAGE_PENTES, NOMBRE_PENTES)` (même formule que numpy : `i * pas + début`, fin exacte).
fn pentes() -> Vec<f64> {
    let debut = -PLAGE_PENTES;
    let pas = (PLAGE_PENTES - debut) / (NOMBRE_PENTES - 1) as f64;
    let mut v: Vec<f64> = (0..NOMBRE_PENTES).map(|i| i as f64 * pas + debut).collect();
    v[NOMBRE_PENTES - 1] = PLAGE_PENTES;
    v
}

/// Décalages et poids d'une pente : la ligne r est lue décalée de `base[r]` (poids `1 − fraction[r]`) et de
/// `base[r] + 1` (poids `fraction[r]`).
struct Plan {
    /// Décalage dans la fenêtre élargie (`base − bas`) de chaque ligne, pour les deux lectures.
    decalage: [Vec<usize>; 2],
    poids: [Vec<f32>; 2],
}

/// Largeur d'un morceau de colonnes traité d'un coup : l'accumulateur reste dans le cache de premier niveau.
const MORCEAU: usize = 1024;

/// Segments quasi verticaux de la bande : directions brutes (cap de la photo `cap` ajouté, comme les clics).
pub fn segments(bande: &Bande, cap: f64) -> Vec<Segment> {
    let (largeur, hauteur) = (bande.largeur, bande.hauteur);
    let mut sortie = Vec::new();
    if largeur < 3 || hauteur == 0 || bande.pixels.len() < largeur {
        return sortie;
    }
    let lignes_totales = bande.pixels.len() / largeur;
    let degres_par_ligne = 180.0 / hauteur as f64;
    let lignes = ((HAUTEUR_BANDE / degres_par_ligne).round_ties_even() as usize).max(8);

    // Gradient horizontal : gx[:, 1:-1] = bande[:, 2:] - bande[:, :-2], bords nuls.
    let mut gradient = vec![0.0_f32; lignes_totales * largeur];
    for (g, b) in gradient
        .chunks_exact_mut(largeur)
        .zip(bande.pixels.chunks_exact(largeur))
    {
        for ((s, haut), bas) in g[1..largeur - 1]
            .iter_mut()
            .zip(&b[2..])
            .zip(&b[..largeur - 2])
        {
            *s = haut - bas;
        }
    }

    let liste_pentes = pentes();
    let decalages: Vec<f64> = (0..lignes)
        .map(|r| r as f64 - (lignes as f64 - 1.0) / 2.0)
        .collect();
    // Bases entières des décalages (plancher), puis plan de chaque pente.
    let bases: Vec<Vec<i64>> = liste_pentes
        .iter()
        .map(|p| decalages.iter().map(|d| (p * d).floor() as i64).collect())
        .collect();
    let bas = bases.iter().flatten().copied().min().unwrap_or(0);
    let haut = bases.iter().flatten().copied().max().unwrap_or(0) + 1;
    let supplement = (haut - bas) as usize;
    let plans: Vec<Plan> = liste_pentes
        .iter()
        .zip(&bases)
        .map(|(p, base)| {
            let mut plan = Plan {
                decalage: [Vec::new(), Vec::new()],
                poids: [Vec::new(), Vec::new()],
            };
            for (r, &b) in base.iter().enumerate() {
                let fraction = (p * decalages[r] - b as f64) as f32;
                plan.decalage[0].push((b - bas) as usize);
                plan.decalage[1].push((b + 1 - bas) as usize);
                plan.poids[0].push(1.0 - fraction);
                plan.poids[1].push(fraction);
            }
            plan
        })
        .collect();

    let largeur_elargie = largeur + supplement;
    // Fenêtre élargie : elargie[r][j] = gradient[r][(j + bas) mod largeur].
    let mut elargie = vec![0.0_f32; lignes * largeur_elargie];
    let mut cumul = vec![0.0_f32; MORCEAU];
    let mut pic = vec![0.0_f32; largeur];
    let mut meilleure = vec![0_u8; largeur];
    let direction_du_pixel = |px: f64, py: f64| -> Direction {
        (
            ((px + 0.5) / largeur as f64 * 360.0 - 180.0 + cap).rem_euclid(360.0),
            90.0 - (py + 0.5) * degres_par_ligne,
        )
    };

    let longueur_gauche = usize::try_from(-bas).ok().filter(|&l| l <= largeur);
    let longueur_droite = longueur_gauche
        .map(|l| largeur_elargie - l - largeur)
        .filter(|&r| r <= largeur);
    let mut haut_fenetre = 0;
    while haut_fenetre + lignes <= lignes_totales {
        let fenetre = &gradient[haut_fenetre * largeur..(haut_fenetre + lignes) * largeur];
        if let (Some(l), Some(r)) = (longueur_gauche, longueur_droite) {
            for (e, g) in elargie
                .chunks_exact_mut(largeur_elargie)
                .zip(fenetre.chunks_exact(largeur))
            {
                e[..l].copy_from_slice(&g[largeur - l..]);
                e[l..l + largeur].copy_from_slice(g);
                e[l + largeur..].copy_from_slice(&g[..r]);
            }
        } else {
            for (e, g) in elargie
                .chunks_exact_mut(largeur_elargie)
                .zip(fenetre.chunks_exact(largeur))
            {
                for (j, v) in e.iter_mut().enumerate() {
                    *v = g[(j as i64 + bas).rem_euclid(largeur as i64) as usize];
                }
            }
        }
        // Pour chaque pente : somme pondérée des lignes décalées (einsum de Python), valeur absolue, premier maximum.
        pic.fill(f32::NEG_INFINITY);
        meilleure.fill(0);
        let mut x0 = 0;
        while x0 < largeur {
            let longueur = MORCEAU.min(largeur - x0);
            for (k, plan) in plans.iter().enumerate() {
                let cumul = &mut cumul[..longueur];
                cumul.fill(0.0);
                for lecture in 0..2 {
                    for r in 0..lignes {
                        let debut = r * largeur_elargie + x0 + plan.decalage[lecture][r];
                        let source = &elargie[debut..debut + longueur];
                        let poids = plan.poids[lecture][r];
                        for (c, &s) in cumul.iter_mut().zip(source) {
                            *c += poids * s;
                        }
                    }
                }
                let pic = &mut pic[x0..x0 + longueur];
                let meilleure = &mut meilleure[x0..x0 + longueur];
                for ((p, m), &c) in pic.iter_mut().zip(meilleure.iter_mut()).zip(cumul.iter()) {
                    let v = c.abs();
                    let plus_grand = v > *p;
                    *p = if plus_grand { v } else { *p };
                    *m = if plus_grand { k as u8 } else { *m };
                }
            }
            x0 += MORCEAU;
        }

        let seuil = (5.0 * lignes as f64).max(4.0 * mediane_f32(&pic) as f64);
        let yc = (bande.premiere_ligne + haut_fenetre) as f64 + (lignes as f64 - 1.0) / 2.0;
        let demi = lignes as f64 / 2.0;
        // Maxima locaux sur ±4 colonnes (circulaire), au-dessus du seuil, de pente dans la plage cherchée.
        let mut colonnes = Vec::new();
        let mut pentes_approchees = Vec::new();
        let mut garder = |x: usize, max_voisin: f32| {
            let pente = liste_pentes[meilleure[x] as usize];
            if pic[x] >= max_voisin && f64::from(pic[x]) > seuil && pente.abs() <= PENTE_MAX {
                colonnes.push(x);
                pentes_approchees.push(pente);
            }
        };
        let bord = |plage: std::ops::Range<usize>, garder: &mut dyn FnMut(usize, f32)| {
            for x in plage {
                let mut max_voisin = f32::NEG_INFINITY;
                for d in -4_i64..=4 {
                    max_voisin =
                        max_voisin.max(pic[(x as i64 - d).rem_euclid(largeur as i64) as usize]);
                }
                garder(x, max_voisin);
            }
        };
        if largeur <= 8 {
            bord(0..largeur, &mut garder);
        } else {
            bord(0..4, &mut garder);
            for x in 4..largeur - 4 {
                let mut max_voisin = f32::NEG_INFINITY;
                for &v in &pic[x - 4..=x + 4] {
                    max_voisin = max_voisin.max(v);
                }
                garder(x, max_voisin);
            }
            bord(largeur - 4..largeur, &mut garder);
        }
        if !colonnes.is_empty() {
            for (xc, b, rectiligne) in
                affiner(fenetre, largeur, &colonnes, &pentes_approchees, &decalages)
            {
                if rectiligne {
                    sortie.push(Segment {
                        bas: direction_du_pixel(xc + b * demi, yc + demi),
                        haut: direction_du_pixel(xc - b * demi, yc - demi),
                    });
                }
            }
        }
        haut_fenetre += lignes / 2;
    }
    sortie
}

/// Position et pente précises des arêtes détectées aux colonnes `colonnes` avec les pentes approchées `pentes` : centre
/// du gradient sur chaque ligne (autour de la droite approchée), puis droite des moindres carrés. Arête par arête
/// (numpy les traite toutes d'un coup, avec les mêmes opérations).
/// Rend `(x au milieu de la bande, pente, rectiligne)` ; `rectiligne` est faux si l'arête n'est pas rectiligne ou pas
/// continue sur toute la bande.
fn affiner(
    fenetre: &[f32],
    largeur: usize,
    colonnes: &[usize],
    pentes: &[f64],
    decalages: &[f64],
) -> Vec<(f64, f64, bool)> {
    const PORTEE: i64 = 5;
    const ETENDUE: usize = (2 * PORTEE + 1) as usize;
    let lignes = decalages.len();
    let mut resultat = Vec::with_capacity(colonnes.len());
    let mut cols = vec![[0_i64; ETENDUE]; lignes];
    let mut poids = vec![[0.0_f32; ETENDUE]; lignes];
    let mut totaux = vec![0.0_f32; lignes];
    let mut nettes = vec![false; lignes];
    let mut centres = vec![0.0_f64; lignes];
    let mut masque = vec![0.0_f64; lignes];
    let mut tmp = vec![0.0_f64; lignes];
    let mut tmp2 = vec![0.0_f64; lignes];
    let mut autour = Vec::with_capacity(lignes * ETENDUE);
    let mut residus = vec![0.0_f64; lignes];
    for (&x, &pente) in colonnes.iter().zip(pentes) {
        let (mut a, mut b) = (x as f64, pente);
        let mut rectiligne = true;
        let mut compte = 1.0;
        for _ in 0..3 {
            // Recentrée sur la droite trouvée : moins d'effet de la grille des pixels.
            autour.clear();
            for ligne in 0..lignes {
                let c0 = (a + b * decalages[ligne]).round_ties_even() as i64;
                for (j, col) in cols[ligne].iter_mut().enumerate() {
                    *col = c0 + j as i64 - PORTEE;
                    autour.push(fenetre[ligne * largeur + col.rem_euclid(largeur as i64) as usize]);
                }
            }
            let signe: f32 = if paires_f32(&autour) >= 0.0 {
                1.0
            } else {
                -1.0
            };
            for ligne in 0..lignes {
                for (j, p) in poids[ligne].iter_mut().enumerate() {
                    *p = (signe * autour[ligne * ETENDUE + j]).max(0.0);
                }
                totaux[ligne] = paires_f32(&poids[ligne]);
            }
            let un_positif = totaux.iter().any(|&t| t > 0.0);
            let limite = 0.3_f32 * mediane_f32(&totaux);
            for ligne in 0..lignes {
                nettes[ligne] = if un_positif {
                    totaux[ligne] > limite
                } else {
                    totaux[ligne] > 0.0
                };
            }
            let nombre_nettes = nettes.iter().filter(|&&s| s).count();
            rectiligne &= nombre_nettes as f64 / lignes as f64 >= 0.8; // sinon arête interrompue
            if !rectiligne {
                break;
            }
            for ligne in 0..lignes {
                let mut produits = [0.0_f64; ETENDUE];
                for (p, (&w, &c)) in produits
                    .iter_mut()
                    .zip(poids[ligne].iter().zip(&cols[ligne]))
                {
                    *p = f64::from(w) * c as f64;
                }
                let diviseur = if nettes[ligne] {
                    f64::from(totaux[ligne])
                } else {
                    1.0
                };
                centres[ligne] = paires_f64(&produits) / diviseur;
                masque[ligne] = if nettes[ligne] { 1.0 } else { 0.0 };
            }
            // Droite des moindres carrés sur les lignes nettes (masque), écrite directement.
            compte = paires_f64(&masque).max(1.0);
            for ligne in 0..lignes {
                tmp[ligne] = masque[ligne] * decalages[ligne];
            }
            let moyenne_decalages = paires_f64(&tmp) / compte;
            for ligne in 0..lignes {
                tmp[ligne] = masque[ligne] * centres[ligne];
            }
            let moyenne_centres = paires_f64(&tmp) / compte;
            for ligne in 0..lignes {
                tmp2[ligne] = (decalages[ligne] - moyenne_decalages) * masque[ligne];
                tmp[ligne] = tmp2[ligne] * tmp2[ligne];
            }
            let denominateur = paires_f64(&tmp);
            for ligne in 0..lignes {
                tmp[ligne] = tmp2[ligne] * (centres[ligne] - moyenne_centres);
            }
            let numerateur = paires_f64(&tmp);
            b = numerateur
                / if denominateur > 0.0 {
                    denominateur
                } else {
                    1.0
                };
            a = moyenne_centres - b * moyenne_decalages;
        }
        if !rectiligne {
            resultat.push((a, b, false));
            continue;
        }
        // Résidus de la droite finale sur les lignes nettes : pas rectiligne si l'écart-type dépasse 0,4 pixel.
        for ligne in 0..lignes {
            residus[ligne] = centres[ligne] - (a + b * decalages[ligne]);
            tmp[ligne] = masque[ligne] * residus[ligne];
        }
        let moyenne = paires_f64(&tmp) / compte;
        for ligne in 0..lignes {
            let d = residus[ligne] - moyenne;
            tmp[ligne] = masque[ligne] * (d * d);
        }
        rectiligne &= (paires_f64(&tmp) / compte).sqrt() <= 0.4;
        resultat.push((a, b, rectiligne));
    }
    resultat
}

// ---------------------------------------------------------------------------------------------------------------
// Ajustement de la verticale
// ---------------------------------------------------------------------------------------------------------------

/// Positions (degrés, médiane) des arêtes distinctes : azimuts de pied triés sur le cercle, regroupés en grappes de
/// largeur au plus `FUSION_ARETES`.
fn grappes(azimuts: &[f64]) -> Vec<f64> {
    let mut tries: Vec<f64> = azimuts
        .iter()
        .map(|a| {
            let m = a.rem_euclid(360.0);
            if m >= 360.0 { 0.0 } else { m }
        })
        .collect();
    tries.sort_by(|a, b| a.total_cmp(b));
    let n = tries.len();
    if n == 0 {
        return Vec::new();
    }
    // Coupe au plus grand vide (le premier en cas d'égalité, comme `max` de Python).
    let mut coupure = 0;
    let mut vide_max = f64::NEG_INFINITY;
    for i in 0..n {
        let vide = if i + 1 < n {
            tries[i + 1] - tries[i]
        } else {
            tries[0] + 360.0 - tries[i]
        };
        if vide > vide_max {
            vide_max = vide;
            coupure = i;
        }
    }
    let mut tournes: Vec<f64> = tries[coupure + 1..].to_vec();
    tournes.extend(tries[..=coupure].iter().map(|a| a + 360.0));
    let mut groupes: Vec<Vec<f64>> = vec![vec![tournes[0]]];
    for &a in &tournes[1..] {
        match groupes.last_mut() {
            Some(groupe) if a - groupe[0] <= FUSION_ARETES => groupe.push(a),
            _ => groupes.push(vec![a]),
        }
    }
    groupes.iter().map(|g| g[g.len() / 2]).collect()
}

/// Plus grand secteur d'azimut (degrés) sans arête, sur le cercle ; 360 pour une seule arête.
fn plus_grand_vide(positions: &[f64]) -> f64 {
    if positions.len() < 2 {
        return 360.0;
    }
    let mut plus_grand = f64::NEG_INFINITY;
    for (i, &a) in positions.iter().enumerate() {
        let b = if i + 1 < positions.len() {
            positions[i + 1]
        } else {
            positions[0] + 360.0
        };
        plus_grand = plus_grand.max(b - a);
    }
    plus_grand
}

/// Verticale vraie trouvée, avec ses indicateurs de qualité (le `dict` rendu par `autotilt.fit`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Verticales {
    /// Verticale vraie vue de la caméra `[est, nord, haut]`.
    pub verticale_vraie: Vecteur,
    /// Inclinaison (degrés).
    pub inclinaison: f64,
    /// Cap vers lequel la caméra penche (degrés).
    pub vers_cap: f64,
    /// Dispersion des segments retenus (degrés).
    pub dispersion: f64,
    /// Segments retenus.
    pub nombre_segments: usize,
    /// Incertitude (degrés).
    pub sigma: f64,
    /// Arêtes distinctes (regroupées à `FUSION_ARETES` près : distinct du compte à `LARGEUR_ARETE` de `sigma`).
    pub aretes: usize,
    /// Plus grand secteur d'azimut sans arête (degrés).
    pub plus_grand_vide: f64,
    /// Incertitude du tangage (degrés) : la covariance σ²·A⁻¹ de (haut_x/haut_z, haut_y/haut_z) projetée sur l'axe de
    /// l'avant de la caméra. Des arêtes seulement devant et derrière contraignent le roulis, pas le tangage.
    pub sigma_tangage: f64,
    /// Incertitude du roulis (degrés), sur l'axe de la droite de la caméra.
    pub sigma_roulis: f64,
    /// Pourquoi les verticales sont fragiles, s'il y a lieu (sans effet sur l'estimation ni sur les refus).
    pub raison_fragile: Option<String>,
}

impl Verticales {
    pub fn fragile(&self) -> bool {
        self.raison_fragile.is_some()
    }
}

/// Verticale vraie d'après des segments, avec rejet itératif des segments qui s'en écartent, sans seuil de refus (ceux
/// de `autotilt.fit` sont appliqués par [`estimer_segments`]). `cap` : cap du centre de l'image. `None` si les
/// segments sont trop peu nombreux ou mal répartis.
fn ajuster(segments: &[Segment], cap: f64) -> Option<Verticales> {
    let mut normales: Vec<Vecteur> = Vec::new();
    let mut azimuts: Vec<f64> = Vec::new();
    for s in segments {
        let n = produit_vectoriel(direction(s.bas.0, s.bas.1), direction(s.haut.0, s.haut.1));
        let norme = produit_scalaire(n, n).sqrt();
        if norme > 0.0 {
            normales.push([n[0] / norme, n[1] / norme, n[2] / norme]);
            azimuts.push(s.bas.0);
        }
    }
    let mut gardes: Vec<usize> = (0..normales.len()).collect();
    let mut haut = [0.0, 0.0, 1.0];
    let (mut a11, mut a12, mut a22) = (0.0, 0.0, 0.0);
    let mut sigma = 0.0;
    for iteration in 0..8 {
        if gardes.len() < 3 {
            return None;
        }
        (a11, a12, a22) = (0.0, 0.0, 0.0);
        let (mut r1, mut r2) = (0.0, 0.0);
        for &i in &gardes {
            let [nx, ny, nz] = normales[i];
            a11 += nx * nx;
            a12 += nx * ny;
            a22 += ny * ny;
            r1 -= nx * nz;
            r2 -= ny * nz;
        }
        let det = a11 * a22 - a12 * a12;
        if !det.is_finite() || det <= 1e-18 {
            return None;
        }
        let (a, b) = ((a22 * r1 - a12 * r2) / det, (a11 * r2 - a12 * r1) / det);
        haut = unitaire([a, b, 1.0]);
        let residus: Vec<f64> = normales
            .iter()
            .map(|&n| produit_scalaire(n, haut))
            .collect();
        let mut gardes_abs: Vec<f64> = gardes.iter().map(|&i| residus[i].abs()).collect();
        gardes_abs.sort_by(|a, b| a.total_cmp(b));
        sigma = (1.4826 * gardes_abs[gardes_abs.len() / 2]).max(dispersion_min());
        let nouveaux: Vec<usize> = (0..normales.len())
            .filter(|&i| residus[i].abs() < 3.0 * sigma)
            .collect();
        if nouveaux == gardes || iteration == 7 {
            break;
        }
        gardes = nouveaux;
    }
    // Ici `gardes` compte au moins trois segments : le contrôle du début de la boucle l'a garanti avant chaque sortie.
    // Incertitude : écart-type des segments sur l'information apportée, dans la direction la moins contrainte.
    // Une arête donne un segment par bande qu'elle traverse : leurs erreurs ne sont pas indépendantes, on compte les
    // arêtes distinctes (cap à LARGEUR_ARETE° près).
    let lambda = (a11 + a22) / 2.0 - (((a11 - a22) / 2.0).powi(2) + a12 * a12).sqrt();
    let nb_classes = (360.0 / LARGEUR_ARETE).round() as i64;
    let mut classes: Vec<i64> = gardes
        .iter()
        .map(|&i| {
            ((azimuts[i].rem_euclid(360.0) / LARGEUR_ARETE).round_ties_even() as i64)
                .rem_euclid(nb_classes)
        })
        .collect();
    classes.sort_unstable();
    classes.dedup();
    let sigma_de_base = (sigma / lambda.max(1e-12).sqrt()).to_degrees();
    let sigma_deg = sigma_de_base * (gardes.len() as f64 / classes.len().max(1) as f64).sqrt();
    let echelle = sigma_deg / sigma_de_base.max(1e-12); // √(segments/arêtes)
    let det = a11 * a22 - a12 * a12;
    if !det.is_finite() || det.abs() <= 1e-18 {
        return None;
    }
    let inverse = (a22 / det, -a12 / det, a11 / det); // A⁻¹ : (xx, xy, yy)
    let h = cap.to_radians();
    let axe = |ux: f64, uy: f64| {
        (sigma
            * echelle
            * (inverse.0 * ux * ux + 2.0 * inverse.1 * ux * uy + inverse.2 * uy * uy)
                .max(0.0)
                .sqrt())
        .to_degrees()
    };
    let sigma_tangage = axe(h.sin(), h.cos());
    let sigma_roulis = axe(h.cos(), -h.sin());
    let positions = grappes(&gardes.iter().map(|&i| azimuts[i]).collect::<Vec<_>>());
    let aretes = positions.len();
    let vide = plus_grand_vide(&positions);
    let raison_fragile = if vide > SECTEUR_VIDE_FRAGILE {
        Some("verticales d'un seul côté")
    } else if aretes < ARETES_FRAGILE {
        Some("peu d'arêtes distinctes")
    } else if sigma_tangage.max(sigma_roulis) > SIGMA_FRAGILE {
        Some(if sigma_tangage >= sigma_roulis {
            "incertitude élevée sur le tangage"
        } else {
            "incertitude élevée sur le roulis"
        })
    } else {
        None
    };
    Some(Verticales {
        verticale_vraie: haut,
        inclinaison: haut[2].min(1.0).acos().to_degrees(),
        vers_cap: haut[0].atan2(haut[1]).to_degrees().rem_euclid(360.0),
        dispersion: sigma.to_degrees(),
        nombre_segments: gardes.len(),
        sigma: sigma_deg,
        aretes,
        plus_grand_vide: vide,
        sigma_tangage,
        sigma_roulis,
        raison_fragile: raison_fragile.map(str::to_owned),
    })
}

// ---------------------------------------------------------------------------------------------------------------
// Estimation (logique de web_tilt.py)
// ---------------------------------------------------------------------------------------------------------------

/// Pourquoi les verticales d'une photo sont refusées (textes pour l'utilisateur).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RaisonEchec {
    PhotoIllisible,
    /// Arêtes trop peu nombreuses ou trop imprécises : même texte pour l'utilisateur.
    PeuDAretes,
    InclinaisonTropForte,
}

impl fmt::Display for RaisonEchec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::PhotoIllisible => "photo HD illisible",
            Self::PeuDAretes => "pas assez d'arêtes verticales dans la photo",
            Self::InclinaisonTropForte => "inclinaison trouvée trop forte",
        })
    }
}

/// Résultat de l'estimation des verticales d'une photo.
#[derive(Clone, Debug, PartialEq)]
pub enum Estimation {
    /// Verticales acceptées.
    Trouvees(Verticales),
    /// Échec : sa raison, et les verticales à seuil élargi si elles passent à [`SIGMA_ELARGI`] près (assez bonnes pour
    /// la vue du dessus, ou faute de mieux, pas pour les mesures).
    Echec {
        raison: RaisonEchec,
        elargies: Option<Verticales>,
    },
}

impl Estimation {
    fn echec(raison: RaisonEchec) -> Self {
        Self::Echec {
            raison,
            elargies: None,
        }
    }
}

/// Estimation des verticales d'une photo d'après ses segments : l'ajustement sans seuil, puis dans l'ordre des refus
/// de `autotilt.fit` (nombre de segments, incertitude, inclinaison maximale). `cap` : cap du centre de l'image.
pub fn estimer_segments(segments: &[Segment], cap: f64) -> Estimation {
    let Some(ajustees) = ajuster(segments, cap) else {
        return Estimation::echec(RaisonEchec::PeuDAretes);
    };
    if ajustees.nombre_segments >= SEGMENTS_MIN && ajustees.sigma <= SIGMA_MAX {
        if ajustees.inclinaison <= INCLINAISON_MAX {
            return Estimation::Trouvees(ajustees);
        }
        return Estimation::echec(RaisonEchec::InclinaisonTropForte);
    }
    if ajustees.nombre_segments >= SEGMENTS_MIN
        && ajustees.sigma <= SIGMA_ELARGI
        && ajustees.inclinaison <= INCLINAISON_MAX
    {
        return Estimation::Echec {
            raison: RaisonEchec::PeuDAretes,
            elargies: Some(ajustees),
        };
    }
    Estimation::echec(RaisonEchec::PeuDAretes)
}

/// Estimation des verticales d'une bande déjà décodée.
pub fn estimer_bande(bande: &Bande, cap: f64) -> Estimation {
    let valide = bande.largeur != 0
        && bande.hauteur != 0
        && !bande.pixels.is_empty()
        && bande.pixels.len().is_multiple_of(bande.largeur);
    if !valide {
        return Estimation::echec(RaisonEchec::PhotoIllisible);
    }
    estimer_segments(&segments(bande, cap), cap)
}

/// Estimation des verticales d'une photo : octets du JPEG équirectangulaire et cap du centre de l'image (degrés).
pub fn estimer(octets: &[u8], cap: f64) -> Estimation {
    match decoder_bande(octets, LARGEUR, ELEVATION_MIN, ELEVATION_MAX) {
        Some(bande) => estimer_bande(&bande, cap),
        None => Estimation::echec(RaisonEchec::PhotoIllisible),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grappes_doublons_azimut() {
        assert_eq!(grappes(&[0.0, 0.0, 1.0]).len(), 1);
        assert_eq!(grappes(&[45.0, 45.0]).len(), 1);
        assert_eq!(grappes(&[359.5, 0.0, 0.0, 0.5]).len(), 1);
        let g = grappes(&[10.0, 10.0, 200.0]);
        assert_eq!(g.len(), 2);
        assert!((plus_grand_vide(&g) - 190.0).abs() < 1e-9);
        assert_eq!(grappes(&[-1e-17, 0.0, 200.0]).len(), 2);
    }

    /// La liste des segments gardés reste synchronisée à la huitième itération (le compte et les arêtes sont ceux de
    /// la liste de la septième).
    #[test]
    fn ajuster_garde_les_segments_synchronises_a_la_huitieme_iteration() {
        fn residu_de(d: f64) -> f64 {
            let n = produit_vectoriel(direction(0.0, 5.0), direction(d, 25.0));
            n[2].abs() / produit_scalaire(n, n).sqrt()
        }
        fn ecart_pour_residu(cible: f64) -> f64 {
            let (mut bas, mut haut) = (0.0, 20.0);
            for _ in 0..60 {
                let milieu = 0.5 * (bas + haut);
                if residu_de(milieu) < cible {
                    bas = milieu;
                } else {
                    haut = milieu;
                }
            }
            0.5 * (bas + haut)
        }
        let mut actuels: Vec<Segment> = Vec::new();
        for i in 0..24 {
            let az = (i % 2) as f64 * 90.0 + i as f64 * 3.7;
            let d = 0.02 + 0.02 * i as f64;
            actuels.push(Segment {
                bas: (az, 5.0),
                haut: (az + d, 25.0),
            });
            actuels.push(Segment {
                bas: (az + 180.0, 5.0),
                haut: (az + 180.0 + d, 25.0),
            });
        }
        let quatre = |d: f64, decalage: f64| -> Vec<Segment> {
            (0..4)
                .map(|q| {
                    let az = q as f64 * 90.0 + decalage;
                    Segment {
                        bas: (az, 5.0),
                        haut: (az + d, 25.0),
                    }
                })
                .collect()
        };
        let mut essai = actuels.clone();
        let mut coupures = Vec::new();
        for _ in 0..9 {
            let mut residus: Vec<f64> = essai
                .iter()
                .map(|s| residu_de((s.haut.0 - s.bas.0).abs()))
                .collect();
            residus.sort_by(|a, b| a.total_cmp(b));
            let sigma = (1.4826 * residus[residus.len() / 2]).max(dispersion_min());
            coupures.push(3.0 * sigma);
            essai.extend(quatre(10.0, 0.0));
        }
        let mut segments = actuels;
        for s in 1..9 {
            let residu_cible = if s < 8 {
                0.5 * (coupures[s] + coupures[s + 1])
            } else {
                coupures[8] * 1.15
            };
            segments.extend(quatre(
                ecart_pour_residu(residu_cible),
                15.0 + s as f64 * 7.0,
            ));
        }
        let trouvees = ajuster(&segments, 0.0).unwrap();
        assert_eq!(trouvees.nombre_segments, 52);
        let azimuts_52: Vec<f64> = segments[..52].iter().map(|s| s.bas.0).collect();
        assert_eq!(trouvees.aretes, grappes(&azimuts_52).len());
    }

    #[test]
    fn mediane_impair_et_pair() {
        assert_eq!(mediane_f32(&[5.0, 1.0, 3.0]), 3.0);
        assert_eq!(mediane_f32(&[10.0, 2.0, 8.0, 4.0]), 6.0);
        assert_eq!(mediane_f32(&[7.0]), 7.0);
    }

    #[test]
    fn photo_illisible() {
        let echec = estimer(b"pas un jpeg", 0.0);
        assert_eq!(echec, Estimation::echec(RaisonEchec::PhotoIllisible));
        let vide = Bande {
            pixels: Vec::new(),
            premiere_ligne: 0,
            hauteur: 10,
            largeur: 10,
        };
        assert_eq!(
            estimer_bande(&vide, 0.0),
            Estimation::echec(RaisonEchec::PhotoIllisible)
        );
    }

    #[test]
    fn classes_d_aretes_bouclent_entre_359_et_0_degres() {
        let segment = |azimut: f64| Segment {
            bas: (azimut, -10.0),
            haut: (azimut + 0.2, 10.0),
        };
        let pres_de_zero = [
            segment(0.2),
            segment(359.8),
            segment(90.0),
            segment(180.0),
            segment(270.0),
        ];
        let tournes = [
            segment(10.2),
            segment(9.8),
            segment(100.0),
            segment(190.0),
            segment(280.0),
        ];
        let v0 = ajuster(&pres_de_zero, 0.0).expect("ajustement 0°");
        let v10 = ajuster(&tournes, 10.0).expect("ajustement 10°");
        assert!(
            (v0.sigma - v10.sigma).abs() < 1e-6,
            "{} vs {}",
            v0.sigma,
            v10.sigma
        );
    }

    #[test]
    fn ajuster_refuse_les_segments_avec_nan() {
        let segments = [
            Segment {
                bas: (f64::NAN, -10.0),
                haut: (0.0, 10.0),
            },
            Segment {
                bas: (90.0, -10.0),
                haut: (90.2, 10.0),
            },
            Segment {
                bas: (180.0, -10.0),
                haut: (180.2, 10.0),
            },
        ];
        assert!(ajuster(&segments, 0.0).is_none());
    }
}
