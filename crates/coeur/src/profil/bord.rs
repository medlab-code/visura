// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Bord de la chaussée et séparateur de chaussée, lus dans le relief de chaque travers puis confrontés aux travers voisins.
//!
//! Le bord est une rupture de pente ou une marche du terrain ; sans l'une ni l'autre, c'est une hypothèse : le bord des
//! travers voisins, sinon la largeur type. Porté de `web-measures` (`py/web_chutes.py`) : seuils réglés sur des photos
//! réelles. Différence : le bord de la largeur type garde sa vraie distance, le site l'arrondissait au demi-mètre.

use crate::mediane::mediane_haute;
use std::borrow::Cow;

use super::Cote;
use super::travers::{DemiTravers, PAS};

/// Pas de bord plus près de l'origine (m) : le véhicule occupe sa voie.
pub(super) const PREMIER_BORD: f64 = 1.5;
/// Rupture de pente : écart à la pente de la chaussée lue sur 1 m, tenu sur plusieurs pas (bruit du MNT : ±5 cm).
const RUPTURE: f64 = 0.08;
const RUPTURE_PAS: usize = 3;
/// Marche du terrain (m) : sur un pas, et encore sur trois pas (pas un seul point qui saute).
const MARCHE: f64 = 0.05;
const MARCHE_TENUE: f64 = 0.04;
/// Après un bombement, une marche doit être plus abrupte que les pas voisins : moins de cette part de son saut.
const MARCHE_NETTE: f64 = 0.5;
/// Bombement : rupture proche de l'axe (m) suivie d'une pente de chaussée (au plus) qui tient sur une longueur (m). Ce n'est
/// pas le bord, cherché alors plus loin (m).
const BOMBEMENT_AXE: f64 = 1.25;
const BOMBEMENT_PENTE: f64 = 0.10;
const BOMBEMENT_TENUE: f64 = 1.5;
pub(super) const BOMBEMENT_RECHERCHE: f64 = 3.0;
/// Bord ou séparateur plus loin que cela (m) de la médiane des travers : ramené à elle, dès ce nombre de travers.
const ACCORD: f64 = 3.0;
const ACCORD_TRAVERS: usize = 3;
/// Séparateur trouvé dans le relief (m) : largeurs possibles, écart de son milieu à celui de la BD TOPO.
const SEPARATEUR_LARGEUR: std::ops::RangeInclusive<f64> = 0.5..=10.0;
const SEPARATEUR_ECART: f64 = 4.0;
/// Séparateur étroit sans marches (glissières dos à dos, muret) : pic au moins de cette hauteur (m), au même endroit à cet
/// écart près (m), sur ce nombre de travers ; demi-largeur dessinée (m).
const PIC: f64 = 0.04;
const PIC_ECART: f64 = 1.0;
const PIC_TRAVERS: usize = 2;
const PIC_DEMI_LARGEUR: f64 = 0.4;

const EPS: f64 = 1e-6;

/// D'où vient la position d'un bord.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrigineBord {
    /// Rupture de pente ou marche du terrain sur ce travers.
    Relief,
    /// Sur un pont : bordure du tablier, ou sa fin, lue dans le nuage LiDAR HD.
    Tablier,
    /// Bord médian des autres travers.
    Voisins,
    /// Demi-largeur type de la route : une hypothèse.
    LargeurType,
    /// Réglé par l'utilisateur.
    Manuel,
}

impl OrigineBord {
    /// Le bord est lu là où il est, et non supposé ni réglé.
    pub fn est_lu(self) -> bool {
        matches!(self, Self::Relief | Self::Tablier)
    }
}

/// Bord de la chaussée (m depuis l'origine du travers).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bord {
    pub distance: f64,
    pub origine: OrigineBord,
}

/// D'où vient la position d'un séparateur de chaussée.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrigineSeparateur {
    /// Deux marches du terrain, de sens contraires.
    Marches,
    /// Pic étroit retrouvé d'un travers à l'autre.
    Bosse,
    /// Bords types des deux chaussées : une hypothèse.
    LargeurType,
}

/// Séparateur de chaussée (m depuis l'origine du travers).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Separateur {
    pub debut: f64,
    pub fin: f64,
    pub origine: OrigineSeparateur,
}

/// Bord et séparateur d'un demi-travers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct BordLu {
    pub bord: Bord,
    pub separateur: Option<Separateur>,
}

/// Demi-travers et les altitudes de la route sous lui : le terrain, ou le tablier si le travers est en l'air (vides alors
/// sans nuage). Le fond franchi n'en fait jamais partie : il ne dit rien de la route.
pub(super) struct ALire<'a> {
    pub travers: &'a DemiTravers,
    pub altitudes: Cow<'a, [Option<f64>]>,
    pub en_l_air: bool,
    /// Bord lu sur le tablier (m depuis l'origine).
    pub bord_du_tablier: Option<f64>,
}

/// Bords et séparateurs des demi-travers, dans leur ordre ; `None` sans terrain sous l'origine. Les travers à terre et ceux
/// d'un tablier s'accordent chacun de leur côté : l'accotement ne donne pas la largeur du pont.
pub(super) fn lire_bords(a_lire: &[ALire]) -> Vec<Option<BordLu>> {
    let mut lus: Vec<Option<BordLu>> = a_lire.iter().map(lire_seul).collect();
    for cote in Cote::TOUS {
        for en_l_air in [false, true] {
            let groupe: Vec<usize> = (0..a_lire.len())
                .filter(|&i| a_lire[i].travers.cote == cote && a_lire[i].en_l_air == en_l_air)
                .collect();
            // Un tablier garde sa largeur : un seul travers lu suffit à le connaître
            let assez = if en_l_air { 1 } else { ACCORD_TRAVERS };
            accorder_bords(&groupe, &mut lus, assez);
            accorder_separateurs(a_lire, &groupe, &mut lus);
        }
    }
    lus
}

/// Bord et séparateur d'après les seules altitudes de ce travers.
fn lire_seul(a_lire: &ALire) -> Option<BordLu> {
    let (travers, z) = (a_lire.travers, &a_lire.altitudes[..]);
    let au_dela = travers.autre_axe.unwrap_or(0.0);
    let lu = if a_lire.en_l_air {
        a_lire
            .bord_du_tablier
            .map(|distance| (distance, OrigineBord::Tablier))
    } else {
        z.first().copied().flatten()?;
        chercher_bord(z, travers.portee_bord, au_dela, travers.axe)
            .map(|i| (distance(i), OrigineBord::Relief))
    };
    let (distance, origine) = lu.unwrap_or((travers.bord_type, OrigineBord::LargeurType));
    let bord = Bord { distance, origine };
    let separateur = travers.separateur_type.map(|(debut, fin)| {
        chercher_separateur(z, (debut + fin) / 2.0, au_dela).unwrap_or(Separateur {
            debut,
            fin,
            origine: OrigineSeparateur::LargeurType,
        })
    });
    Some(BordLu { bord, separateur })
}

fn distance(i: usize) -> f64 {
    i as f64 * PAS
}

/// Pente vers le bas en s'éloignant, sur 1 m à partir du point `i`.
fn pente(z: &[Option<f64>], i: usize) -> Option<f64> {
    Some((*z.get(i)?)? - (*z.get(i + 2)?)?)
}

/// Marche du terrain juste après le point `i` : 1 en montant, −1 en descendant. `nette` : plus abrupte que les pas
/// voisins ; après un bombement, une pente soutenue de plus de 10 % ferait sinon une marche à chaque pas.
fn marche(z: &[Option<f64>], i: usize, nette: bool) -> Option<i8> {
    let [Some(avant), Some(bas), Some(haut), Some(apres)] = *z.get(i.checked_sub(1)?..i + 3)?
    else {
        return None;
    };
    let (saut, tenu) = (haut - bas, apres - avant);
    if nette && (bas - avant).abs().max((apres - haut).abs()) >= MARCHE_NETTE * saut.abs() {
        return None;
    }
    let marque = saut.abs() >= MARCHE && tenu.abs() >= MARCHE_TENUE && saut * tenu > 0.0;
    marque.then_some(if saut > 0.0 { 1 } else { -1 })
}

/// La pente s'écarte-t-elle de celle de la chaussée, dans le même sens, sur plusieurs pas à partir du point `i` ?
fn rupture(z: &[Option<f64>], i: usize, chaussee: f64) -> bool {
    let ecarts: Option<Vec<f64>> = (i..i + RUPTURE_PAS)
        .map(|k| pente(z, k).map(|p| p - chaussee))
        .collect();
    ecarts.is_some_and(|e| e.iter().all(|&e| e > RUPTURE) || e.iter().all(|&e| -e > RUPTURE))
}

/// Rang du bord : premier point d'où le terrain quitte la pente de la chaussée (celle de l'origine, ou de l'axe de l'autre
/// chaussée à `au_dela` m), jusqu'à `portee` m. `axe` : axe de la chaussée, où un sommet de bombement n'est pas le bord ; sans
/// autre rupture ensuite, c'est pourtant lui.
fn chercher_bord(
    z: &[Option<f64>],
    mut portee: f64,
    au_dela: f64,
    axe: Option<f64>,
) -> Option<usize> {
    let depart = ((au_dela / PAS - 0.5).ceil().max(0.0) as usize).min(z.len().checked_sub(1)?);
    let mut chaussee = pente(z, depart)?;
    let mut bombement = None;
    let mut i = depart + 1;
    while i < z.len() && distance(i) <= portee {
        let trouve = if distance(i) < PREMIER_BORD.max(au_dela) - EPS {
            None
        } else if marche(z, i, bombement.is_some()).is_some() {
            Some(i)
        } else if rupture(z, i, chaussee) {
            // La pente sur 1 m voit la rupture un pas avant elle
            let encore = distance(i + 1) <= portee && pas_de_chaussee(z, i, chaussee);
            Some(if encore { i + 1 } else { i })
        } else {
            None
        };
        let Some(j) = trouve else {
            i += 1;
            continue;
        };
        let pres_de_l_axe = axe.is_some_and(|a| (distance(j) - a).abs() <= BOMBEMENT_AXE + EPS);
        let apres = if bombement.is_none() && pres_de_l_axe {
            pente_apres_bombement(z, j, portee)
        } else {
            None
        };
        let Some(apres) = apres else {
            return Some(j);
        };
        bombement = Some(j);
        chaussee = apres;
        portee += BOMBEMENT_RECHERCHE;
        i = j + 1;
    }
    bombement
}

/// Le pas qui suit le point `i` a-t-il encore la pente de la chaussée ?
fn pas_de_chaussee(z: &[Option<f64>], i: usize, chaussee: f64) -> bool {
    let (Some(Some(a)), Some(Some(b))) = (z.get(i), z.get(i + 1)) else {
        return false;
    };
    ((a - b) / PAS - chaussee).abs() <= RUPTURE
}

/// Après une rupture au point `j`, pente de la chaussée qui continue, si elle est assez faible et tient assez longtemps.
fn pente_apres_bombement(z: &[Option<f64>], j: usize, portee: f64) -> Option<f64> {
    let debut = j + 1;
    let fin = distance(debut) + BOMBEMENT_TENUE;
    if fin > portee + EPS {
        return None;
    }
    let premiere = pente(z, debut).filter(|p| p.abs() <= BOMBEMENT_PENTE)?;
    let tient = (debut + 1..)
        .take_while(|&k| distance(k) + 1.0 <= fin + EPS)
        .all(|k| pente(z, k).is_some_and(|p| (p - premiere).abs() <= RUPTURE));
    tient.then_some(premiere)
}

/// Séparateur entre deux marches de sens contraires, avant l'axe de l'autre chaussée, le plus proche de `milieu`.
fn chercher_separateur(z: &[Option<f64>], milieu: f64, autre_axe: f64) -> Option<Separateur> {
    // Marches : (m depuis l'origine, sens, rang du dernier pas), une seule par suite de marches de même sens
    let mut marches: Vec<(f64, i8, usize)> = Vec::new();
    for i in (0..z.len()).take_while(|&i| distance(i) < autre_axe) {
        let Some(sens) = marche(z, i, false) else {
            continue;
        };
        match marches.last_mut() {
            Some((_, dernier_sens, dernier)) if *dernier_sens == sens && i <= *dernier + 1 => {
                *dernier = i;
            }
            _ => marches.push((distance(i) + PAS / 2.0, sens, i)),
        }
    }
    let ecart = |s: &Separateur| ((s.debut + s.fin) / 2.0 - milieu).abs();
    marches
        .windows(2)
        .filter(|m| m[0].1 != m[1].1)
        .map(|m| Separateur {
            debut: m[0].0,
            fin: m[1].0,
            origine: OrigineSeparateur::Marches,
        })
        .filter(|s| SEPARATEUR_LARGEUR.contains(&(s.fin - s.debut)) && ecart(s) <= SEPARATEUR_ECART)
        .min_by(|a, b| ecart(a).total_cmp(&ecart(b)))
}

/// Pics étroits, d'un ou deux points, près du `milieu` du séparateur (m depuis l'origine).
fn chercher_pics(z: &[Option<f64>], milieu: f64, autre_axe: f64) -> Vec<f64> {
    let quatre_points = (1..z.len().saturating_sub(2)).filter_map(|k| {
        let [Some(a), Some(b), Some(c), Some(d)] = z[k - 1..k + 3] else {
            return None;
        };
        Some((k, a, b, c, d))
    });
    quatre_points
        .filter(|&(k, ..)| {
            distance(k) < autre_axe && (distance(k) - milieu).abs() <= SEPARATEUR_ECART
        })
        .filter_map(|(k, a, b, c, d)| {
            if b - a >= PIC && b - c >= PIC {
                Some(distance(k))
            } else if (c - b).abs() < PIC && b - a >= PIC && c - d >= PIC {
                Some(distance(k) + PAS / 2.0)
            } else {
                None
            }
        })
        .collect()
}

/// Ramène à la médiane des bords lus du `groupe`, s'il y en a `assez`, ceux qui s'en écartent et ceux qui n'ont pas été lus.
fn accorder_bords(groupe: &[usize], lus: &mut [Option<BordLu>], assez: usize) {
    let mut trouves: Vec<f64> = groupe
        .iter()
        .filter_map(|&i| Some(lus[i]?.bord))
        .filter(|bord| bord.origine.est_lu())
        .map(|bord| bord.distance)
        .collect();
    if trouves.len() < assez {
        return;
    }
    trouves.sort_by(f64::total_cmp);
    let mediane = trouves[(trouves.len() - 1) / 2]; // médiane basse : le bord le plus proche
    let ecarter = trouves.len() >= ACCORD_TRAVERS;
    for &i in groupe {
        let Some(BordLu { bord, .. }) = &mut lus[i] else {
            continue;
        };
        if !bord.origine.est_lu() || (ecarter && (bord.distance - mediane).abs() > ACCORD) {
            *bord = Bord {
                distance: mediane,
                origine: OrigineBord::Voisins,
            };
        }
    }
}

/// Même accord pour les séparateurs ; sans marches sur aucun travers, un pic étroit qui revient de l'un à l'autre.
fn accorder_separateurs(a_lire: &[ALire], groupe: &[usize], lus: &mut [Option<BordLu>]) {
    let trouves: Vec<Separateur> = groupe
        .iter()
        .filter_map(|&i| lus[i]?.separateur)
        .filter(|s| s.origine == OrigineSeparateur::Marches)
        .collect();
    let commun = if trouves.is_empty() {
        pic_commun(a_lire, groupe).map(|pic| Separateur {
            debut: pic - PIC_DEMI_LARGEUR,
            fin: pic + PIC_DEMI_LARGEUR,
            origine: OrigineSeparateur::Bosse,
        })
    } else {
        mediane_haute(trouves.iter().map(|s| s.debut))
            .zip(mediane_haute(trouves.iter().map(|s| s.fin)))
            .map(|(debut, fin)| Separateur {
                debut,
                fin,
                origine: OrigineSeparateur::Marches,
            })
    };
    let Some(commun) = commun else { return };
    for &i in groupe {
        let Some(separateur) = lus[i].as_mut().and_then(|lu| lu.separateur.as_mut()) else {
            continue;
        };
        let ecart = (separateur.debut - commun.debut)
            .abs()
            .max((separateur.fin - commun.fin).abs());
        if separateur.origine != OrigineSeparateur::Marches || ecart > ACCORD {
            *separateur = commun;
        }
    }
}

/// Position d'un pic retrouvé au même endroit sur assez de travers : la médiane du groupe le plus nombreux.
fn pic_commun(a_lire: &[ALire], groupe: &[usize]) -> Option<f64> {
    let par_travers: Vec<Vec<f64>> = groupe
        .iter()
        .filter_map(|&i| {
            let (t, z) = (a_lire[i].travers, &a_lire[i].altitudes);
            let (debut, fin) = t.separateur_type?;
            Some(chercher_pics(z, (debut + fin) / 2.0, t.autre_axe?))
        })
        .collect();
    let mut tous: Vec<f64> = par_travers.iter().flatten().copied().collect();
    tous.sort_by(f64::total_cmp);
    let mut groupe: Vec<f64> = Vec::new();
    let mut centre_groupe = None;
    for &centre in &tous {
        let voisins: Vec<f64> = tous
            .iter()
            .copied()
            .filter(|p| (p - centre).abs() <= PIC_ECART)
            .collect();
        if voisins.len() > groupe.len() {
            groupe = voisins;
            centre_groupe = Some(centre);
        }
    }
    let centre = centre_groupe?;
    let proche_du_groupe = |p: &f64| (*p - centre).abs() <= PIC_ECART;
    let nombre = par_travers
        .iter()
        .filter(|pics| pics.iter().any(proche_du_groupe))
        .count();
    (nombre >= PIC_TRAVERS).then(|| groupe[groupe.len() / 2])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Travers relevés (MNT LiDAR HD, côté opposé à la caméra) : le sommet du bombement n'est pas le bord. Bord d'enrobé de
    /// l'analyse fine : D24, photo 556607c2-418b-4878-848b-c9eaa438f820 (4,11 m) ; D17, photo
    /// ab10b6f3-30af-4a2f-a950-1e6930dd4555 (3,49 m).
    #[test]
    fn le_sommet_du_bombement_n_est_pas_le_bord() {
        let d24 = [
            197.95, 197.96, 198.02, 198.02, 198.1, 198.1, 198.12, 198.09, 198.13, 198.11, 198.03,
            197.86, 197.36, 197.36, 197.5, 197.53, 197.53, 197.54, 197.54, 197.51, 197.5, 197.52,
            197.52,
        ];
        let d17 = [
            504.82, 504.84, 504.81, 504.81, 504.81, 504.76, 504.76, 504.72, 504.72, 504.59, 504.43,
            504.24, 503.89, 503.89, 503.86, 503.89, 503.85, 503.82,
        ];
        for (altitudes, axe, demi_largeur, enrobe) in [
            (d24.as_slice(), 2.32, 2.75, 4.11),
            (d17.as_slice(), 0.78, 2.0, 3.49),
        ] {
            let z: Vec<Option<f64>> = altitudes.iter().copied().map(Some).collect();
            let portee = demi_largeur + axe + 3.0;
            let sans_axe = distance(chercher_bord(&z, portee, 0.0, None).unwrap());
            let avec_axe = distance(chercher_bord(&z, portee, 0.0, Some(axe)).unwrap());
            assert!(sans_axe < enrobe - 1.0, "{sans_axe}");
            assert!(avec_axe >= enrobe - 0.25, "{avec_axe}");
        }
    }

    #[test]
    fn altitudes_manquantes_ou_absentes() {
        assert_eq!(chercher_bord(&[], 7.0, 0.0, None), None);
        assert_eq!(chercher_bord(&[None; 20], 7.0, 0.0, None), None);
        assert_eq!(chercher_bord(&[Some(1.0); 2], 7.0, 0.0, None), None);
    }

    #[test]
    fn pic_commun_n_elargit_pas_la_fenetre_au_dela_de_son_centre() {
        use crate::profil::Origine;
        use crate::profil::route::{Route, Troncon};
        use crate::profil::travers::Lecture;
        use crate::repere::PointLocal;

        let chaussee = |est: f64| Troncon {
            ligne: vec![
                PointLocal { est, nord: -100.0 },
                PointLocal { est, nord: 100.0 },
            ],
            nom: Some("A6".to_owned()),
            rue: None,
            nature: "Route à 2 chaussées".to_owned(),
            importance: "1".to_owned(),
            niveau: 0,
            carrossable: true,
        };
        let route =
            Route::de_la_photo(&[chaussee(0.0), chaussee(14.0)], Some(0.0)).expect("route 2x2");
        let lecture = Lecture::preparer(&route, Origine::Axe);
        let travers = lecture
            .travers
            .iter()
            .find(|t| t.cote == Cote::Droit && t.le_long == 0.0)
            .expect("demi-travers droit");
        assert_eq!(travers.separateur_type, Some((3.5, 10.5)));

        // Travers 0 : pics à 5,0 m, 6,0 m et 7,0 m (centre retenu : 6,0 m).
        // Travers 1 : pic à 7,5 m (à 0,5 m de 7,0 m mais à 1,5 m > 1,0 m de 6,0 m).
        let mut z0 = vec![Some(0.0); 25];
        z0[10] = Some(0.10); // 5,0 m
        z0[12] = Some(0.10); // 6,0 m
        z0[14] = Some(0.10); // 7,0 m
        let mut z1 = vec![Some(0.0); 25];
        z1[15] = Some(0.10); // 7,5 m
        let a_lire = [
            ALire {
                travers,
                altitudes: Cow::Owned(z0),
                en_l_air: false,
                bord_du_tablier: None,
            },
            ALire {
                travers,
                altitudes: Cow::Owned(z1),
                en_l_air: false,
                bord_du_tablier: None,
            },
        ];
        assert_eq!(pic_commun(&a_lire, &[0, 1]), None);
    }
}
