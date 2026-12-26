// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Triangulation d'un voile de masquage autour d'un ou plusieurs anneaux (département et enclaves).

use geo::geodesie::{EmpriseWgs84, LonLat};

struct AnneauFiltre {
    sommets: Vec<LonLat>,
    emprise: EmpriseWgs84,
}

/// Filtre géométrique exact sur un ou plusieurs anneaux inclus (département) et exclus (enclaves).
pub struct FiltreTerritoire {
    inclus: Vec<AnneauFiltre>,
    exclus: Vec<AnneauFiltre>,
}

fn point_dans_anneau(sommets: &[LonLat], p: LonLat) -> bool {
    let mut dedans = false;
    let n = sommets.len();
    for i in 0..n {
        let a = sommets[i];
        let b = sommets[(i + 1) % n];
        if (a.lat > p.lat) != (b.lat > p.lat) {
            let x_inter = a.lon + (p.lat - a.lat) * (b.lon - a.lon) / (b.lat - a.lat);
            if p.lon < x_inter {
                dedans = !dedans;
            }
        }
    }
    dedans
}

fn segment_intersecte_boite(a: LonLat, b: LonLat, boite: EmpriseWgs84) -> bool {
    let mut t0 = 0.0_f64;
    let mut t1 = 1.0_f64;
    let dx = b.lon - a.lon;
    let dy = b.lat - a.lat;
    for (p, q) in [
        (-dx, a.lon - boite.lon_min),
        (dx, boite.lon_max - a.lon),
        (-dy, a.lat - boite.lat_min),
        (dy, boite.lat_max - a.lat),
    ] {
        if p.abs() < 1e-15 {
            if q < 0.0 {
                return false;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                if r > t1 {
                    return false;
                }
                if r > t0 {
                    t0 = r;
                }
            } else {
                if r < t0 {
                    return false;
                }
                if r < t1 {
                    t1 = r;
                }
            }
        }
    }
    t0 <= t1
}

fn construire_anneaux(anneaux: &[Vec<LonLat>]) -> Vec<AnneauFiltre> {
    anneaux
        .iter()
        .filter(|a| a.len() >= 3)
        .map(|sommets| {
            let mut lon_min = f64::INFINITY;
            let mut lon_max = f64::NEG_INFINITY;
            let mut lat_min = f64::INFINITY;
            let mut lat_max = f64::NEG_INFINITY;
            for &p in sommets {
                lon_min = lon_min.min(p.lon);
                lon_max = lon_max.max(p.lon);
                lat_min = lat_min.min(p.lat);
                lat_max = lat_max.max(p.lat);
            }
            AnneauFiltre {
                sommets: sommets.clone(),
                emprise: EmpriseWgs84 {
                    lon_min,
                    lat_min,
                    lon_max,
                    lat_max,
                },
            }
        })
        .collect()
}

fn arete_intersecte_boite(anneau: &AnneauFiltre, boite: EmpriseWgs84) -> bool {
    let n = anneau.sommets.len();
    (0..n).any(|i| segment_intersecte_boite(anneau.sommets[i], anneau.sommets[(i + 1) % n], boite))
}

fn coins_boite(boite: EmpriseWgs84) -> [LonLat; 4] {
    [
        LonLat {
            lon: boite.lon_min,
            lat: boite.lat_min,
        },
        LonLat {
            lon: boite.lon_max,
            lat: boite.lat_min,
        },
        LonLat {
            lon: boite.lon_max,
            lat: boite.lat_max,
        },
        LonLat {
            lon: boite.lon_min,
            lat: boite.lat_max,
        },
    ]
}

fn anneau_intersecte_boite(
    anneau: &AnneauFiltre,
    boite: EmpriseWgs84,
    coins: &[LonLat; 4],
) -> bool {
    if !anneau.emprise.intersecte(boite) {
        return false;
    }
    if anneau.sommets.iter().any(|&pt| boite.contient(pt)) {
        return true;
    }
    if coins.iter().any(|&c| point_dans_anneau(&anneau.sommets, c)) {
        return true;
    }
    arete_intersecte_boite(anneau, boite)
}

fn anneau_contient_boite(anneau: &AnneauFiltre, boite: EmpriseWgs84, coins: &[LonLat; 4]) -> bool {
    anneau.emprise.lon_min <= boite.lon_min
        && anneau.emprise.lon_max >= boite.lon_max
        && anneau.emprise.lat_min <= boite.lat_min
        && anneau.emprise.lat_max >= boite.lat_max
        && coins.iter().all(|&c| point_dans_anneau(&anneau.sommets, c))
        && !arete_intersecte_boite(anneau, boite)
}

impl FiltreTerritoire {
    pub fn depuis_anneaux(inclus: &[Vec<LonLat>], exclus: &[Vec<LonLat>]) -> Self {
        Self {
            inclus: construire_anneaux(inclus),
            exclus: construire_anneaux(exclus),
        }
    }

    pub fn contient_point(&self, p: LonLat) -> bool {
        let dans_inclus = self
            .inclus
            .iter()
            .any(|a| a.emprise.contient(p) && point_dans_anneau(&a.sommets, p));
        let dans_exclus = self
            .exclus
            .iter()
            .any(|a| a.emprise.contient(p) && point_dans_anneau(&a.sommets, p));
        dans_inclus && !dans_exclus
    }

    pub fn intersecte_boite(&self, boite: EmpriseWgs84) -> bool {
        let coins = coins_boite(boite);
        let touche_inclus = self
            .inclus
            .iter()
            .any(|a| anneau_intersecte_boite(a, boite, &coins));
        if !touche_inclus {
            return false;
        }
        !self
            .exclus
            .iter()
            .any(|ex| anneau_contient_boite(ex, boite, &coins))
    }
}

/// Maillage triangulé en coordonnées WGS 84 couvrant l'extérieur des anneaux retenus.
pub struct MasqueMaillage {
    pub sommets: Vec<LonLat>,
    pub indices: Vec<u32>,
}

fn aire_signee(anneau: &[LonLat]) -> f64 {
    let n = anneau.len();
    if n < 3 {
        return 0.0;
    }
    let mut somme = 0.0;
    for i in 0..n {
        let a = anneau[i];
        let b = anneau[(i + 1) % n];
        somme += a.lon * b.lat - b.lon * a.lat;
    }
    0.5 * somme
}

fn orienter_ccw(anneau: Vec<LonLat>) -> Vec<LonLat> {
    let mut res = anneau;
    if aire_signee(&res) < 0.0 {
        res.reverse();
    }
    res
}

fn orienter_cw(anneau: Vec<LonLat>) -> Vec<LonLat> {
    let mut res = anneau;
    if aire_signee(&res) > 0.0 {
        res.reverse();
    }
    res
}

fn produit_vectoriel(a: LonLat, b: LonLat, c: LonLat) -> f64 {
    (b.lon - a.lon) * (c.lat - a.lat) - (b.lat - a.lat) * (c.lon - a.lon)
}

fn point_dans_triangle(p: LonLat, a: LonLat, b: LonLat, c: LonLat) -> bool {
    let c1 = produit_vectoriel(a, b, p);
    let c2 = produit_vectoriel(b, c, p);
    let c3 = produit_vectoriel(c, a, p);
    c1 >= -1e-12 && c2 >= -1e-12 && c3 >= -1e-12
}

/// Vrai si la direction de `vers` part vers l'intérieur du polygone CCW au coin `precedent`, `sommet`, `suivant`.
fn dans_le_coin(precedent: LonLat, sommet: LonLat, suivant: LonLat, vers: LonLat) -> bool {
    let apres_l_entrante = produit_vectoriel(precedent, sommet, vers) >= 0.0;
    let apres_la_sortante = produit_vectoriel(sommet, suivant, vers) >= 0.0;
    let pv = produit_vectoriel(precedent, sommet, suivant);
    let reflexe = if pv == 0.0 {
        // Rebroussement anti-parallèle (pointe à 360°, fréquente sur un sommet portant déjà un pont).
        let dot = (sommet.lon - precedent.lon) * (suivant.lon - sommet.lon)
            + (sommet.lat - precedent.lat) * (suivant.lat - sommet.lat);
        dot < 0.0
    } else {
        pv < 0.0
    };
    if reflexe {
        apres_l_entrante || apres_la_sortante
    } else {
        apres_l_entrante && apres_la_sortante
    }
}

/// Relie un trou (orienté CW) à l'anneau extérieur (orienté CCW) par un pont sans intersection.
fn fusionner_trou(exterieur: &mut Vec<LonLat>, trou: &[LonLat]) {
    if trou.len() < 3 {
        return;
    }
    let (idx_m, &m) = trou
        .iter()
        .enumerate()
        .max_by(|(_, a), (_, b)| a.lon.total_cmp(&b.lon))
        .expect("trou non vide");

    // Rayon horizontal vers +lon depuis M : plus proche intersection sur une arête de `exterieur`.
    let n = exterieur.len();
    let mut meilleur_x = f64::INFINITY;
    let mut arete_i = None;
    for i in 0..n {
        let a = exterieur[i];
        let b = exterieur[(i + 1) % n];
        let monte = a.lat <= m.lat && b.lat > m.lat;
        let descend = b.lat <= m.lat && a.lat > m.lat;
        if (monte || descend) && (b.lat - a.lat).abs() > 1e-15 {
            let x_inter = a.lon + (m.lat - a.lat) * (b.lon - a.lon) / (b.lat - a.lat);
            if x_inter >= m.lon - 1e-12 && x_inter < meilleur_x {
                meilleur_x = x_inter;
                arete_i = Some(i);
            }
        }
    }
    let Some(i_arete) = arete_i else { return };
    let a = exterieur[i_arete];
    let b = exterieur[(i_arete + 1) % n];
    let mut idx_p = if a.lon >= b.lon {
        i_arete
    } else {
        (i_arete + 1) % n
    };
    let p_cand = exterieur[idx_p];
    let i_inter = LonLat {
        lon: meilleur_x,
        lat: m.lat,
    };

    // Vérifie qu'aucun sommet réflexe ou colinéaire de `exterieur` ne tombe dans le triangle (M, I, P).
    let (ta, tb, tc) = if produit_vectoriel(m, i_inter, p_cand) >= 0.0 {
        (m, i_inter, p_cand)
    } else {
        (m, p_cand, i_inter)
    };
    let confondu =
        |p: LonLat, q: LonLat| (p.lon - q.lon).abs() < 1e-12 && (p.lat - q.lat).abs() < 1e-12;
    let mut meilleur_angle = f64::INFINITY;
    let mut reflexe_choisi = None;
    for (j, &r) in exterieur.iter().enumerate() {
        if j == idx_p || r.lon < m.lon - 1e-12 || confondu(r, m) || confondu(r, p_cand) {
            continue;
        }
        let prev = exterieur[(j + n - 1) % n];
        let next = exterieur[(j + 1) % n];
        if produit_vectoriel(prev, r, next) <= 0.0 && point_dans_triangle(r, ta, tb, tc) {
            let d = (r.lon - m.lon).hypot(r.lat - m.lat);
            let angle = (r.lat - m.lat).abs().atan2((r.lon - m.lon).max(1e-15));
            if angle < meilleur_angle
                || ((angle - meilleur_angle).abs() < 1e-12
                    && d < (exterieur[reflexe_choisi.unwrap_or(idx_p)].lon - m.lon)
                        .hypot(exterieur[reflexe_choisi.unwrap_or(idx_p)].lat - m.lat))
            {
                meilleur_angle = angle;
                reflexe_choisi = Some(j);
            }
        }
    }
    if let Some(r_idx) = reflexe_choisi {
        idx_p = r_idx;
    }
    // Un sommet qui porte déjà un pont figure plusieurs fois : partir du passage dont le coin regarde M.
    let pont = exterieur[idx_p];
    if let Some(j) = (0..n).find(|&j| {
        exterieur[j] == pont
            && dans_le_coin(exterieur[(j + n - 1) % n], pont, exterieur[(j + 1) % n], m)
    }) {
        idx_p = j;
    }

    let mut nouveau = Vec::with_capacity(n + trou.len() + 2);
    nouveau.extend_from_slice(&exterieur[..=idx_p]);
    for k in 0..=trou.len() {
        nouveau.push(trou[(idx_m + k) % trou.len()]);
    }
    nouveau.push(exterieur[idx_p]);
    nouveau.extend_from_slice(&exterieur[idx_p + 1..]);
    *exterieur = nouveau;
}

/// Triangule un polygone simple orienté CCW par découpage d'oreilles.
fn trianguler_ccw(sommets: &[LonLat]) -> Vec<u32> {
    let n = sommets.len();
    if n < 3 {
        return Vec::new();
    }
    let meme_point =
        |p: LonLat, q: LonLat| (p.lon - q.lon).abs() < 1e-12 && (p.lat - q.lat).abs() < 1e-12;
    let mut restants: Vec<usize> = Vec::with_capacity(n);
    for i in 0..n {
        if restants
            .last()
            .is_some_and(|&prev| meme_point(sommets[prev], sommets[i]))
        {
            continue;
        }
        restants.push(i);
    }
    while restants.len() > 1
        && let Some(&dernier) = restants.last()
        && meme_point(sommets[restants[0]], sommets[dernier])
    {
        restants.pop();
    }
    if restants.len() < 3 {
        return Vec::new();
    }
    let mut indices = Vec::with_capacity((restants.len() - 2) * 3);
    let mut garde = restants.len() * restants.len() + restants.len();

    while restants.len() > 3 && garde > 0 {
        garde -= 1;
        let m = restants.len();
        let mut trouve = false;
        for i in 0..m {
            let ip = restants[(i + m - 1) % m];
            let ic = restants[i];
            let inx = restants[(i + 1) % m];
            let a = sommets[ip];
            let b = sommets[ic];
            let c = sommets[inx];
            if produit_vectoriel(a, b, c) <= 1e-14 {
                continue;
            }
            let contient_autre = restants.iter().any(|&k| {
                k != ip
                    && k != ic
                    && k != inx
                    && !meme_point(sommets[k], a)
                    && !meme_point(sommets[k], b)
                    && !meme_point(sommets[k], c)
                    && point_dans_triangle(sommets[k], a, b, c)
            });
            if !contient_autre {
                indices.push(ip as u32);
                indices.push(ic as u32);
                indices.push(inx as u32);
                restants.remove(i);
                trouve = true;
                break;
            }
        }
        if !trouve {
            // Repli : retire un sommet colinéaire ou dégénéré avant d'abandonner.
            let colineaire = (0..m).find(|&i| {
                let ip = restants[(i + m - 1) % m];
                let ic = restants[i];
                let inx = restants[(i + 1) % m];
                produit_vectoriel(sommets[ip], sommets[ic], sommets[inx]).abs() <= 1e-14
            });
            match colineaire {
                Some(i) => {
                    restants.remove(i);
                }
                None => break,
            }
        }
    }

    if restants.len() == 3 {
        indices.push(restants[0] as u32);
        indices.push(restants[1] as u32);
        indices.push(restants[2] as u32);
    }
    indices
}

/// Rectangle couvert par le voile extérieur : la France continentale et la marge des fonds de carte.
const RECTANGLE_MASQUE: EmpriseWgs84 = EmpriseWgs84 {
    lon_min: -6.0,
    lat_min: 41.0,
    lon_max: 10.0,
    lat_max: 52.0,
};

/// Construit le maillage du voile couvrant l'extérieur des anneaux fournis (dans `RECTANGLE_MASQUE`).
pub fn construire_masque_exterieur(anneaux: &[Vec<LonLat>]) -> MasqueMaillage {
    let mut polygone = orienter_ccw(RECTANGLE_MASQUE.anneau());

    let mut trous: Vec<Vec<LonLat>> = anneaux
        .iter()
        .filter(|a| a.len() >= 3)
        .cloned()
        .map(orienter_cw)
        .collect();
    trous.sort_by(|a, b| {
        let max_a = a.iter().map(|p| p.lon).fold(f64::NEG_INFINITY, f64::max);
        let max_b = b.iter().map(|p| p.lon).fold(f64::NEG_INFINITY, f64::max);
        max_b.total_cmp(&max_a)
    });

    for trou in &trous {
        fusionner_trou(&mut polygone, trou);
    }

    let indices = trianguler_ccw(&polygone);
    MasqueMaillage {
        sommets: polygone,
        indices,
    }
}

/// Construit le maillage triangulé couvrant l'intérieur des anneaux fournis.
pub fn construire_masque_interieur(anneaux: &[Vec<LonLat>]) -> MasqueMaillage {
    let mut sommets = Vec::new();
    let mut indices = Vec::new();
    for anneau in anneaux {
        if anneau.len() < 3 {
            continue;
        }
        let ccw = orienter_ccw(anneau.clone());
        let base = sommets.len() as u32;
        let tris = trianguler_ccw(&ccw);
        sommets.extend(ccw);
        indices.extend(tris.into_iter().map(|i| base + i));
    }
    MasqueMaillage { sommets, indices }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use geo::departements::DEPARTEMENTS;
    use services::admin::charger_limites;

    use super::*;

    fn aire_maillage(maillage: &MasqueMaillage) -> f64 {
        maillage
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|tri| {
                let a = maillage.sommets[tri[0] as usize];
                let b = maillage.sommets[tri[1] as usize];
                let c = maillage.sommets[tri[2] as usize];
                0.5 * produit_vectoriel(a, b, c).abs()
            })
            .sum()
    }

    #[test]
    fn le_voile_couvre_tous_les_departements_et_la_marge_des_fonds() {
        for departement in &DEPARTEMENTS {
            let emprise = departement.emprise.elargie(50.0);
            assert!(
                emprise
                    .anneau()
                    .into_iter()
                    .all(|coin| RECTANGLE_MASQUE.contient(coin)),
                "{}",
                departement.nom
            );
        }
    }

    fn somme_des_aires(anneaux: &[Vec<LonLat>]) -> f64 {
        anneaux.iter().map(|a| aire_signee(a).abs()).sum()
    }

    #[test]
    #[ignore = "réseau : télécharge les contours des 94 départements et de leurs métropoles"]
    fn les_masques_de_tous_les_departements_ont_la_bonne_aire() {
        let application = services::Application {
            dossier_cache: "essai",
            agent: "essai",
        };
        let client = services::ClientWeb::new(application, None);
        let aire_rectangle = aire_signee(&RECTANGLE_MASQUE.anneau()).abs();
        let tolerance = 1e-6 * aire_rectangle;
        let mut echecs = Vec::new();
        let mut plus_long = (Duration::ZERO, "");
        for departement in &DEPARTEMENTS {
            let limites = match charger_limites(&client, departement) {
                Ok(limites) => limites,
                Err(erreur) => {
                    echecs.push(format!("{} : {erreur}", departement.code));
                    continue;
                }
            };
            let debut = Instant::now();
            let exterieur = construire_masque_exterieur(&limites.departement);
            let metropoles = construire_masque_interieur(&limites.metropoles);
            let enclaves = construire_masque_interieur(&limites.enclaves);
            let duree = debut.elapsed();
            if duree > plus_long.0 {
                plus_long = (duree, departement.code);
            }
            let ecarts = [
                aire_maillage(&exterieur)
                    - (aire_rectangle - somme_des_aires(&limites.departement)),
                aire_maillage(&metropoles) - somme_des_aires(&limites.metropoles),
                aire_maillage(&enclaves) - somme_des_aires(&limites.enclaves),
            ];
            if ecarts.iter().any(|ecart| ecart.abs() > tolerance) {
                echecs.push(format!(
                    "{} : écarts (extérieur, métropoles, enclaves) = {ecarts:?}",
                    departement.code
                ));
            }
        }
        println!("Construction la plus longue : {plus_long:?}");
        assert!(echecs.is_empty(), "{}", echecs.join("\n"));
    }

    #[test]
    fn deux_ponts_vers_le_meme_coin_ne_se_melangent_pas() {
        // Les deux trous se relient au coin sud-est du rectangle : chacun doit partir du bon passage de ce coin.
        let triangle =
            |points: [(f64, f64); 3]| points.map(|(lon, lat)| LonLat { lon, lat }).to_vec();
        let trous = [
            triangle([(-4.0, 43.0), (-3.0, 42.0), (-2.0, 43.0)]),
            triangle([(-3.0, 46.0), (-1.0, 47.0), (-3.0, 47.0)]),
        ];
        let maillage = construire_masque_exterieur(&trous);
        let aire_attendue = 16.0 * 11.0 - somme_des_aires(&trous);
        assert!((aire_maillage(&maillage) - aire_attendue).abs() < 1e-9);
    }

    #[test]
    fn masque_avec_un_trou_conserve_aire_exacte() {
        let trou = vec![
            LonLat {
                lon: 4.0,
                lat: 47.0,
            },
            LonLat {
                lon: 5.0,
                lat: 47.0,
            },
            LonLat {
                lon: 5.0,
                lat: 48.0,
            },
            LonLat {
                lon: 4.0,
                lat: 48.0,
            },
        ];
        let maillage = construire_masque_exterieur(&[trou]);
        let aire_attendue = 16.0 * 11.0 - 1.0;
        assert!((aire_maillage(&maillage) - aire_attendue).abs() < 1e-9);
    }

    #[test]
    fn masque_avec_enclave_conserve_aire_exacte() {
        let principal = vec![
            LonLat {
                lon: 4.3,
                lat: 47.0,
            },
            LonLat {
                lon: 5.5,
                lat: 47.0,
            },
            LonLat {
                lon: 5.5,
                lat: 48.0,
            },
            LonLat {
                lon: 4.3,
                lat: 48.0,
            },
        ];
        let enclave = vec![
            LonLat {
                lon: 4.1,
                lat: 47.1,
            },
            LonLat {
                lon: 4.2,
                lat: 47.1,
            },
            LonLat {
                lon: 4.2,
                lat: 47.2,
            },
            LonLat {
                lon: 4.1,
                lat: 47.2,
            },
        ];
        let maillage = construire_masque_exterieur(&[principal, enclave]);
        let aire_attendue = 16.0 * 11.0 - 1.2 * 1.0 - 0.1 * 0.1;
        assert!((aire_maillage(&maillage) - aire_attendue).abs() < 1e-9);
    }

    #[test]
    fn filtre_point_interieur_exterieur_et_enclave() {
        let principal = vec![
            LonLat {
                lon: 4.3,
                lat: 47.0,
            },
            LonLat {
                lon: 5.5,
                lat: 47.0,
            },
            LonLat {
                lon: 5.5,
                lat: 48.0,
            },
            LonLat {
                lon: 4.3,
                lat: 48.0,
            },
        ];
        let enclave = vec![
            LonLat {
                lon: 4.1,
                lat: 47.1,
            },
            LonLat {
                lon: 4.2,
                lat: 47.1,
            },
            LonLat {
                lon: 4.2,
                lat: 47.2,
            },
            LonLat {
                lon: 4.1,
                lat: 47.2,
            },
        ];
        let filtre = FiltreTerritoire::depuis_anneaux(&[principal, enclave], &[]);
        assert!(filtre.contient_point(LonLat {
            lon: 4.8,
            lat: 47.5
        }));
        assert!(filtre.contient_point(LonLat {
            lon: 4.15,
            lat: 47.15
        }));
        assert!(!filtre.contient_point(LonLat {
            lon: 4.25,
            lat: 47.15
        }));
        assert!(!filtre.contient_point(LonLat {
            lon: 6.0,
            lat: 47.5
        }));
    }

    #[test]
    fn filtre_boite_intersection_exacte() {
        // Polygone en L : [0..2] x [0..1] U [0..1] x [1..2] (coin haut-droit [1..2] x [1..2] vide).
        let en_l = vec![
            LonLat { lon: 0.0, lat: 0.0 },
            LonLat { lon: 2.0, lat: 0.0 },
            LonLat { lon: 2.0, lat: 1.0 },
            LonLat { lon: 1.0, lat: 1.0 },
            LonLat { lon: 1.0, lat: 2.0 },
            LonLat { lon: 0.0, lat: 2.0 },
        ];
        let filtre = FiltreTerritoire::depuis_anneaux(&[en_l], &[]);

        // Boîte entièrement incluse dans le L.
        assert!(filtre.intersecte_boite(EmpriseWgs84 {
            lon_min: 0.2,
            lat_min: 0.2,
            lon_max: 0.8,
            lat_max: 0.8,
        }));
        // Polygone entièrement inclus dans une grande boîte.
        assert!(filtre.intersecte_boite(EmpriseWgs84 {
            lon_min: -1.0,
            lat_min: -1.0,
            lon_max: 3.0,
            lat_max: 3.0,
        }));
        // Boîte qui chevauche uniquement une arête horizontale (aucun sommet dedans).
        assert!(filtre.intersecte_boite(EmpriseWgs84 {
            lon_min: 1.2,
            lat_min: 0.8,
            lon_max: 1.8,
            lat_max: 1.2,
        }));
        // Boîte dans la bbox globale [0..2]x[0..2] mais hors du L.
        assert!(!filtre.intersecte_boite(EmpriseWgs84 {
            lon_min: 1.2,
            lat_min: 1.2,
            lon_max: 1.8,
            lat_max: 1.8,
        }));
    }

    #[test]
    fn filtre_exclut_zone_interieure() {
        let dep = vec![
            LonLat {
                lon: 4.0,
                lat: 47.0,
            },
            LonLat {
                lon: 6.0,
                lat: 47.0,
            },
            LonLat {
                lon: 6.0,
                lat: 48.0,
            },
            LonLat {
                lon: 4.0,
                lat: 48.0,
            },
        ];
        let metropole = vec![
            LonLat {
                lon: 4.9,
                lat: 47.25,
            },
            LonLat {
                lon: 5.15,
                lat: 47.25,
            },
            LonLat {
                lon: 5.15,
                lat: 47.4,
            },
            LonLat {
                lon: 4.9,
                lat: 47.4,
            },
        ];
        let filtre = FiltreTerritoire::depuis_anneaux(&[dep], &[metropole]);

        assert!(filtre.contient_point(LonLat {
            lon: 4.5,
            lat: 47.5
        }));
        assert!(!filtre.contient_point(LonLat {
            lon: 5.0,
            lat: 47.32
        }));

        // Boîte entièrement à l'intérieur de la Métropole : aucune requête.
        assert!(!filtre.intersecte_boite(EmpriseWgs84 {
            lon_min: 4.95,
            lat_min: 47.28,
            lon_max: 5.10,
            lat_max: 47.36,
        }));
        // Boîte chevauchant la frontière de la Métropole : requête autorisée.
        assert!(filtre.intersecte_boite(EmpriseWgs84 {
            lon_min: 4.85,
            lat_min: 47.28,
            lon_max: 5.0,
            lat_max: 47.36,
        }));
    }

    #[test]
    fn masque_interieur_conserve_aire_exacte() {
        let carre1 = vec![
            LonLat { lon: 0.0, lat: 0.0 },
            LonLat { lon: 2.0, lat: 0.0 },
            LonLat { lon: 2.0, lat: 2.0 },
            LonLat { lon: 0.0, lat: 2.0 },
        ];
        let carre2 = vec![
            LonLat { lon: 5.0, lat: 5.0 },
            LonLat { lon: 5.0, lat: 6.0 },
            LonLat { lon: 6.0, lat: 6.0 },
            LonLat { lon: 6.0, lat: 5.0 },
        ];
        let maillage = construire_masque_interieur(&[carre1, carre2]);
        assert!((aire_maillage(&maillage) - 5.0).abs() < 1e-9);
    }

    #[test]
    fn dans_le_coin_reconnait_une_pointe_a_360_degres() {
        let precedent = LonLat { lon: 1.0, lat: 0.0 };
        let sommet = LonLat { lon: 0.0, lat: 0.0 };
        let vers = LonLat { lon: 0.0, lat: 1.0 };
        // Aller-retour exact : l'intérieur couvre 360° autour du sommet.
        assert!(dans_le_coin(precedent, sommet, precedent, vers));
    }

    #[test]
    fn anneau_ferme_et_sommets_colineaires_conservent_l_aire() {
        let carre_ferme = vec![
            LonLat {
                lon: 0.0,
                lat: 44.0,
            },
            LonLat {
                lon: 1.0,
                lat: 44.0,
            },
            LonLat {
                lon: 2.0,
                lat: 44.0,
            },
            LonLat {
                lon: 2.0,
                lat: 45.0,
            },
            LonLat {
                lon: 2.0,
                lat: 46.0,
            },
            LonLat {
                lon: 0.0,
                lat: 46.0,
            },
            LonLat {
                lon: 0.0,
                lat: 44.0,
            },
        ];
        let interieur = construire_masque_interieur(std::slice::from_ref(&carre_ferme));
        assert!((aire_maillage(&interieur) - 4.0).abs() < 1e-9);

        let exterieur = construire_masque_exterieur(&[carre_ferme]);
        let aire_attendue = aire_signee(&RECTANGLE_MASQUE.anneau()).abs() - 4.0;
        assert!((aire_maillage(&exterieur) - aire_attendue).abs() < 1e-9);
    }

    #[test]
    fn fusionner_trou_prend_en_compte_un_sommet_colineaire_dans_le_triangle() {
        let mut exterieur = vec![
            LonLat { lon: 0.0, lat: 0.0 },
            LonLat {
                lon: 10.0,
                lat: 0.0,
            },
            LonLat {
                lon: 10.0,
                lat: 5.0,
            },
            LonLat { lon: 7.0, lat: 2.0 },
            LonLat { lon: 6.0, lat: 1.0 },
            LonLat {
                lon: 10.0,
                lat: 10.0,
            },
            LonLat {
                lon: 0.0,
                lat: 10.0,
            },
        ];
        let exterieur = orienter_ccw(std::mem::take(&mut exterieur));
        let aire_ext = aire_signee(&exterieur).abs();
        let trou = orienter_cw(vec![
            LonLat { lon: 2.0, lat: 2.0 },
            LonLat { lon: 4.0, lat: 2.0 },
            LonLat { lon: 4.0, lat: 4.0 },
            LonLat { lon: 2.0, lat: 4.0 },
        ]);
        let aire_trou = aire_signee(&trou).abs();
        let mut fusion = exterieur;
        fusionner_trou(&mut fusion, &trou);
        let indices = trianguler_ccw(&fusion);
        let maillage = MasqueMaillage {
            sommets: fusion,
            indices,
        };
        assert!((aire_maillage(&maillage) - (aire_ext - aire_trou)).abs() < 1e-9);
    }
}
