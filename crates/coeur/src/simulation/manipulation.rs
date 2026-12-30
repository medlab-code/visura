// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Réglages d'un objet par gestes : duplication le long de la route, pas du clavier, rotation à la souris et cote au
//! bord de la chaussée.

use crate::repere::decaler;
use crate::simulation::objets::Objet;

/// Écart (m) le long de la route entre un panneau ou une marque et sa copie : choix de Visura.
const ECART_DE_LA_COPIE: f64 = 10.0;
/// Écart (m) sur le côté entre un panneau au carrefour et sa copie : choix de Visura.
const ECART_AU_CARREFOUR: f64 = 2.0;
/// Longueur (m) au-dessous de laquelle une copie se confondrait avec l'objet : choix de Visura.
const ECART_VISIBLE: f64 = 1.0;

fn au_centimetre(metres: f64) -> f64 {
    (metres * 100.0).round() / 100.0
}

/// Abscisse d'une copie posée `pas` m plus loin, dans la zone ; à défaut de place, `pas` m plus près.
fn plus_loin(abscisse: f64, pas: f64, [premier, dernier]: [f64; 2]) -> Option<f64> {
    let loin = (abscisse + pas).min(dernier);
    let pres = (abscisse - pas).max(premier);
    let place = if loin - abscisse >= ECART_VISIBLE {
        loin
    } else if abscisse - pres >= ECART_VISIBLE {
        pres
    } else {
        return None;
    };
    Some(au_centimetre(place))
}

/// (début, fin) de la copie d'un objet qui a une étendue, à la suite de lui ; `None` s'il va jusqu'au bout de la zone.
fn a_la_suite(
    debut: Option<f64>,
    fin: Option<f64>,
    [premier, dernier]: [f64; 2],
) -> Option<(Option<f64>, Option<f64>)> {
    let fin = fin.filter(|&fin| dernier - fin >= ECART_VISIBLE)?;
    let longueur = fin - debut.unwrap_or(premier);
    let suite = (fin + longueur < dernier).then(|| au_centimetre(fin + longueur));
    Some((Some(fin), suite))
}

/// La copie de `objet`, décalée le long de la route dans la zone calculée (abscisses de ses bouts) ; `None` s'il n'y a
/// pas la place. Un panneau au carrefour se copie sur le côté de sa face, sans zone.
pub fn copie(objet: &Objet, zone: [f64; 2]) -> Option<Objet> {
    let mut copie = *objet;
    match &mut copie {
        Objet::Marque(marque) => {
            marque.abscisse = plus_loin(marque.abscisse, ECART_DE_LA_COPIE, zone)?;
        }
        Objet::Panneau(panneau) if panneau.carrefour.is_some() => {
            let carrefour = panneau.carrefour.as_mut()?;
            carrefour.pied = decaler(carrefour.pied, carrefour.cap + 90.0, ECART_AU_CARREFOUR);
        }
        Objet::Panneau(panneau) => {
            // Une série se copie après son dernier exemplaire
            let pas = panneau.repetition.map_or(ECART_DE_LA_COPIE, |serie| {
                f64::from(serie.exemplaires()) * serie.intervalle
            });
            panneau.abscisse = plus_loin(panneau.abscisse, pas, zone)?;
        }
        Objet::Bande(bande) => {
            (bande.debut, bande.fin) = a_la_suite(bande.debut, bande.fin, zone)?;
        }
        Objet::Ligne(ligne) => {
            (ligne.debut, ligne.fin) = a_la_suite(ligne.debut, ligne.fin, zone)?;
        }
        Objet::Aplat(aplat) => {
            (aplat.debut, aplat.fin) = a_la_suite(aplat.debut, aplat.fin, zone)?;
        }
    }
    Some(copie)
}

/// Bornes des réglages qu'un pas ne franchit pas.
#[derive(Clone, Copy, Debug)]
pub struct Bornes {
    /// Abscisses des bouts de la zone calculée.
    pub zone: [f64; 2],
    /// Décalage le plus grand, d'un côté ou de l'autre.
    pub decalage: f64,
    pub largeur_de_bande: [f64; 2],
}

/// Déplace `objet` de `droite` m en travers (positif à droite) et de `avant` m le long de la route. La chaussée est du
/// côté `cote` de la référence : c'est là qu'est la ligne d'une bande, dont la largeur change.
pub fn pousser(objet: &Objet, droite: f64, avant: f64, cote: f64, bornes: Bornes) -> Objet {
    let [premier, dernier] = bornes.zone;
    let en_travers = |decalage: &mut f64| {
        if droite != 0.0 {
            *decalage =
                au_centimetre((*decalage + droite).clamp(-bornes.decalage, bornes.decalage));
        }
    };
    let en_long = |abscisse: &mut f64| {
        if avant != 0.0 {
            *abscisse = au_centimetre((*abscisse + avant).max(premier).min(dernier));
        }
    };
    // Les deux bouts avancent ensemble : la longueur ne change pas
    let l_etendue = |debut: &mut Option<f64>, fin: &mut Option<f64>| {
        let recul = debut.or(*fin).map_or(0.0, |d| (premier - d).min(0.0));
        let avancee = fin.or(*debut).map_or(0.0, |f| (dernier - f).max(0.0));
        let pas = avant.clamp(recul, avancee);
        if pas != 0.0 {
            for bout in [debut, fin].into_iter().flatten() {
                *bout = au_centimetre(*bout + pas);
            }
        }
    };
    let mut pousse = *objet;
    match &mut pousse {
        Objet::Bande(bande) => {
            if droite != 0.0 {
                let [min, max] = bornes.largeur_de_bande;
                bande.largeur = au_centimetre((bande.largeur + droite * cote).clamp(min, max));
            }
            l_etendue(&mut bande.debut, &mut bande.fin);
        }
        Objet::Ligne(ligne) => {
            en_travers(&mut ligne.decalage);
            l_etendue(&mut ligne.debut, &mut ligne.fin);
        }
        Objet::Aplat(aplat) => {
            en_travers(&mut aplat.decalage);
            l_etendue(&mut aplat.debut, &mut aplat.fin);
        }
        Objet::Marque(marque) => {
            en_travers(&mut marque.decalage);
            en_long(&mut marque.abscisse);
        }
        Objet::Panneau(panneau) => {
            en_travers(&mut panneau.decalage);
            en_long(&mut panneau.abscisse);
        }
    }
    pousse
}

/// (décalage du bord de chaussée le plus proche, distance à lui, négative sur la chaussée) d'un pied à `decalage`, la
/// chaussée allant de la référence (0) à `bord_oppose`.
pub fn cote_au_bord(decalage: f64, bord_oppose: f64) -> (f64, f64) {
    let en_face = (decalage - bord_oppose / 2.0) * bord_oppose > 0.0;
    // Sens qui sort de la chaussée à ce bord
    let (bord, dehors) = if en_face {
        (bord_oppose, bord_oppose.signum())
    } else {
        (0.0, -bord_oppose.signum())
    };
    (bord, (decalage - bord) * dehors)
}

#[cfg(test)]
mod tests {
    use geo::geodesie::LonLat;

    use super::*;
    use crate::repere::vers_local;
    use crate::simulation::objets::{
        AuCarrefour, BandeCyclable, Ligne, Marque, Panneau, Repetition,
    };

    const ZONE: [f64; 2] = [-10.0, 100.0];

    fn panneau(abscisse: f64, repetition: Option<Repetition>) -> Objet {
        Objet::Panneau(Panneau {
            abscisse,
            repetition,
            ..Panneau::default()
        })
    }

    fn abscisse(objet: Option<Objet>) -> Option<f64> {
        match objet? {
            Objet::Panneau(p) => Some(p.abscisse),
            Objet::Marque(m) => Some(m.abscisse),
            _ => None,
        }
    }

    #[test]
    fn la_copie_se_pose_plus_loin_dans_la_zone() {
        assert_eq!(abscisse(copie(&panneau(15.0, None), ZONE)), Some(25.0));
        assert_eq!(abscisse(copie(&panneau(95.0, None), ZONE)), Some(100.0));
        assert_eq!(abscisse(copie(&panneau(99.5, None), ZONE)), Some(89.5));
        assert_eq!(copie(&panneau(0.0, None), [0.0, 0.5]), None);
        let serie = Repetition {
            nombre: 4,
            intervalle: 8.0,
        };
        assert_eq!(
            abscisse(copie(&panneau(15.0, Some(serie)), ZONE)),
            Some(47.0)
        );
        let marque = Objet::Marque(Marque::default());
        assert_eq!(abscisse(copie(&marque, ZONE)), Some(20.0));
    }

    #[test]
    fn ce_qui_a_une_etendue_se_copie_a_la_suite() {
        let ligne = |debut, fin| {
            Objet::Ligne(Ligne {
                debut,
                fin,
                ..Ligne::default()
            })
        };
        let bouts = |objet: Option<Objet>| match objet {
            Some(Objet::Ligne(l)) => Some((l.debut, l.fin)),
            _ => None,
        };
        assert_eq!(
            bouts(copie(&ligne(Some(10.0), Some(30.0)), ZONE)),
            Some((Some(30.0), Some(50.0)))
        );
        // Au bout de la zone, la fin suit la ligne de référence
        assert_eq!(
            bouts(copie(&ligne(Some(0.0), Some(60.0)), ZONE)),
            Some((Some(60.0), None))
        );
        assert_eq!(copie(&ligne(Some(10.0), None), ZONE), None);
        assert_eq!(copie(&ligne(None, Some(100.0)), ZONE), None);
    }

    #[test]
    fn un_pas_reste_dans_les_bornes() {
        let bornes = Bornes {
            zone: ZONE,
            decalage: 15.0,
            largeur_de_bande: [0.5, 4.0],
        };
        let Objet::Panneau(p) = pousser(&panneau(15.0, None), 0.01, -0.1, -1.0, bornes) else {
            panic!("un panneau");
        };
        assert_eq!((p.decalage, p.abscisse), (2.01, 14.9));
        let Objet::Panneau(p) = pousser(&panneau(99.5, None), 20.0, 1.0, -1.0, bornes) else {
            panic!("un panneau");
        };
        assert_eq!((p.decalage, p.abscisse), (15.0, 100.0));
        // La chaussée à gauche : pousser vers la gauche élargit la bande
        let bande = Objet::Bande(BandeCyclable {
            debut: Some(3.0),
            fin: Some(99.0),
            ..BandeCyclable::default()
        });
        let Objet::Bande(b) = pousser(&bande, -0.1, 5.0, -1.0, bornes) else {
            panic!("une bande");
        };
        assert_eq!((b.largeur, b.debut, b.fin), (1.6, Some(4.0), Some(100.0)));
    }

    #[test]
    fn la_cote_part_du_bord_le_plus_proche() {
        // Chaussée à gauche de la référence, de 0 à −6 m
        assert_eq!(cote_au_bord(1.27, -6.0), (0.0, 1.27));
        assert_eq!(cote_au_bord(-1.0, -6.0), (0.0, -1.0));
        assert_eq!(cote_au_bord(-8.0, -6.0), (-6.0, 2.0));
        assert_eq!(cote_au_bord(-1.5, 6.0), (0.0, 1.5));
        assert_eq!(cote_au_bord(7.0, 6.0), (6.0, 1.0));
    }

    #[test]
    fn au_carrefour_la_copie_se_pose_a_2_m_sur_le_cote_sans_zone() {
        let depart = AuCarrefour {
            pied: LonLat {
                lon: 5.0,
                lat: 47.0,
            },
            cap: 180.0,
        };
        let objet = Objet::Panneau(Panneau {
            carrefour: Some(depart),
            ..Panneau::default()
        });
        let Some(Objet::Panneau(copie)) = copie(&objet, [0.0, 0.0]) else {
            panic!("un panneau");
        };
        let carrefour = copie.carrefour.expect("au carrefour");
        let ecart = vers_local(carrefour.pied, depart.pied);
        // Face au sud : le côté est à l'ouest
        assert!((ecart.est + 2.0).abs() < 1e-6 && ecart.nord.abs() < 1e-6);
        assert_eq!(carrefour.cap, 180.0);
    }
}
