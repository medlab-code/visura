// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Hauteur de chute d'un pont d'après le modèle de terrain, quand le nuage n'a pas de points classés pont (petits ponts,
//! tablier compté comme du sol).
//!
//! `web-measures` tire ici le tablier de l'altitude GPS des photos : il faut alors une position RTK vérifiée et une
//! hauteur de caméra. Le terrain suffit : il contient le tablier, ou la route de part et d'autre en donne le niveau.

use super::chute::PORTEE_DU_DESSOUS;
use super::{CONTACT, distance};
use crate::profil::{droite_a, longueur, point_a};
use crate::repere::PointLocal;

/// Écart entre deux coupes en travers (m), et nombre de coupes au plus.
const PAS_DES_COUPES: f64 = 2.0;
const COUPES_MAX: usize = 40;
/// Écart entre deux points d'une coupe (m).
const PAS: f64 = 0.5;
/// Points de la route lus au-delà de chaque bout du pont (m) : ils donnent le niveau et la pente des culées.
const CULEES: [f64; 2] = [2.0, 8.0];
/// Pente d'une route au plus : au-delà, le terrain lu est celui du talus ou du fossé.
const PENTE_MAX: f64 = 0.12;
/// Terrain à cela près sous le niveau attendu : c'est le tablier (m).
const TABLIER_LU: f64 = 0.5;
/// Le bord d'un tablier lu : le terrain descend de cela (m).
const BORD: f64 = 0.3;
/// Le bord est cherché jusque-là après la demi-largeur type (m).
const RECHERCHE_DU_BORD: f64 = 4.0;

/// Coupe en travers, d'un côté du pont : ses points s'éloignent de l'axe tous les [`PAS`] m.
#[derive(Clone, Debug)]
struct Coupe {
    /// Place le long du pont, de 0 à 1.
    part: f64,
    points: Vec<PointLocal>,
}

/// Points où lire le terrain pour mesurer un pont.
#[derive(Clone, Debug)]
pub struct Lecture {
    longueur: f64,
    demi_largeur: f64,
    /// Points de la route au-delà de chaque bout.
    culees: [Vec<PointLocal>; 2],
    coupes: Vec<Coupe>,
}

/// Hauteur de chute lue dans le terrain.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChuteDuTerrain {
    pub hauteur: f64,
    /// Le terrain contient le tablier ; sinon son niveau est déduit de la route de part et d'autre.
    pub tablier_lu: bool,
    /// Longueur du pont (m) : plus il est long, moins le niveau déduit est sûr.
    pub longueur: f64,
}

impl Lecture {
    /// `lignes` : tronçons du pont, celui de la photo en premier ; `largeur` : celle de la chaussée (m).
    pub fn preparer(lignes: &[&[PointLocal]], largeur: f64) -> Self {
        let axe = mettre_bout_a_bout(lignes);
        if axe.len() < 2 {
            let zero = PointLocal {
                est: 0.0,
                nord: 0.0,
            };
            return Self {
                longueur: 0.0,
                demi_largeur: largeur / 2.0,
                culees: [vec![zero], vec![zero]],
                coupes: Vec::new(),
            };
        }
        let total = longueur(&axe);
        let demi_largeur = largeur / 2.0;
        let portee = demi_largeur + RECHERCHE_DU_BORD + PORTEE_DU_DESSOUS;
        let nombre = ((total / PAS_DES_COUPES).ceil() as usize).clamp(1, COUPES_MAX);
        let coupes = (0..=nombre)
            .flat_map(|k| [-1.0, 1.0].map(|cote| (k as f64 / nombre as f64, cote)))
            .map(|(part, cote)| {
                let s = part * total;
                let (centre, droite) = (point_a(&axe, s), droite_a(&axe, s));
                let points = (0..=(portee / PAS).ceil() as usize)
                    .map(|k| avancer(centre, droite, cote * PAS * k as f64))
                    .collect();
                Coupe { part, points }
            })
            .collect();
        let dernier = axe.len() - 1;
        Self {
            longueur: total,
            demi_largeur,
            culees: [
                au_dela(axe[1], axe[0]),
                au_dela(axe[dernier - 1], axe[dernier]),
            ],
            coupes,
        }
    }

    /// Points à lire, dans l'ordre attendu par [`Self::mesurer`].
    pub fn points(&self) -> Vec<PointLocal> {
        let coupes = self.coupes.iter().map(|coupe| &coupe.points);
        self.culees
            .iter()
            .chain(coupes)
            .flatten()
            .copied()
            .collect()
    }

    /// La plus grande différence entre le tablier et le terrain à côté de lui ; `None` si les bouts du pont ou tout ce qui
    /// l'entoure sont illisibles.
    pub fn mesurer(&self, altitudes: &[Option<f64>]) -> Option<ChuteDuTerrain> {
        let mut reste = altitudes;
        let mut suivantes = |nombre: usize| {
            let (premieres, apres) = reste.split_at_checked(nombre)?;
            reste = apres;
            Some(premieres)
        };
        let debut = Culee::lire(suivantes(CULEES.len())?)?;
        let fin = Culee::lire(suivantes(CULEES.len())?)?;
        let mut meilleure: Option<ChuteDuTerrain> = None;
        for coupe in &self.coupes {
            let z = suivantes(coupe.points.len())?;
            let droite = debut.niveau + (fin.niveau - debut.niveau) * coupe.part;
            let courbe = niveau_entre(debut, fin, self.longueur, coupe.part);
            if let Some(chute) = self.chute_de_la_coupe(z, droite, courbe)
                && meilleure.is_none_or(|m| chute.hauteur > m.hauteur)
            {
                meilleure = Some(chute);
            }
        }
        meilleure
    }

    /// `droite` et `courbe` : niveaux du tablier, tendu entre les culées ou dans le prolongement de leurs pentes.
    fn chute_de_la_coupe(
        &self,
        z: &[Option<f64>],
        droite: f64,
        courbe: f64,
    ) -> Option<ChuteDuTerrain> {
        let axe = z.first().copied().flatten()?;
        let tablier_lu = axe >= droite.min(courbe) - TABLIER_LU;
        let tablier = if tablier_lu { axe } else { courbe };
        let type_ = (self.demi_largeur / PAS).round() as usize;
        let bord = if tablier_lu {
            let limite = type_ + (RECHERCHE_DU_BORD / PAS) as usize;
            z.iter()
                .take(limite + 1)
                .position(|z| z.is_some_and(|z| z < tablier - BORD))
                .unwrap_or(type_)
        } else {
            type_
        };
        let bas = z
            .iter()
            .skip(bord)
            .take((PORTEE_DU_DESSOUS / PAS) as usize + 1)
            .flatten()
            .copied()
            .min_by(f64::total_cmp)?;
        Some(ChuteDuTerrain {
            hauteur: tablier - bas,
            tablier_lu,
            longueur: self.longueur,
        })
    }
}

/// Route au bout du pont : son niveau (m) et sa pente en allant vers le pont.
#[derive(Clone, Copy)]
struct Culee {
    niveau: f64,
    pente: f64,
}

impl Culee {
    /// D'après les altitudes lues aux distances [`CULEES`] ; plate si une seule est connue.
    fn lire(altitudes: &[Option<f64>]) -> Option<Self> {
        let (pres, loin) = (altitudes[0], altitudes[1]);
        let pente = pres
            .zip(loin)
            .map_or(0.0, |(pres, loin)| (pres - loin) / (CULEES[1] - CULEES[0]))
            .clamp(-PENTE_MAX, PENTE_MAX);
        Some(Self {
            niveau: pres.or(loin)? + pente * CULEES[0],
            pente,
        })
    }
}

/// Niveau du tablier à `part` (0 à 1) d'un pont de `longueur` m, dans le prolongement de la route à ses deux bouts : un
/// pont de canal est bombé entre deux rampes (courbe d'Hermite).
fn niveau_entre(debut: Culee, fin: Culee, longueur: f64, part: f64) -> f64 {
    let t = part;
    let droite = debut.niveau + (fin.niveau - debut.niveau) * (3.0 - 2.0 * t) * t * t;
    droite + longueur * t * (1.0 - t) * (debut.pente * (1.0 - t) + fin.pente * t)
}

/// Les tronçons raccordés en une seule ligne, à partir du premier.
fn mettre_bout_a_bout(lignes: &[&[PointLocal]]) -> Vec<PointLocal> {
    let mut valides = lignes.iter().copied().filter(|l| l.len() >= 2);
    let Some(premiere) = valides.next() else {
        return Vec::new();
    };
    let mut axe = premiere.to_vec();
    let mut restants: Vec<&[PointLocal]> = valides.collect();
    for _ in 0..2 {
        // Le second passage prolonge l'autre bout
        axe.reverse();
        while let Some((rang, a_l_envers)) = raccord(axe[axe.len() - 1], &restants) {
            let mut suite = restants.remove(rang).to_vec();
            if a_l_envers {
                suite.reverse();
            }
            axe.extend_from_slice(&suite[1..]);
        }
    }
    axe
}

/// Rang de la ligne qui touche `bout`, et vrai si c'est par sa fin.
fn raccord(bout: PointLocal, lignes: &[&[PointLocal]]) -> Option<(usize, bool)> {
    lignes.iter().enumerate().find_map(|(rang, ligne)| {
        let (Some(&debut), Some(&fin)) = (ligne.first(), ligne.last()) else {
            return None;
        };
        if distance(debut, bout) < CONTACT {
            Some((rang, false))
        } else if distance(fin, bout) < CONTACT {
            Some((rang, true))
        } else {
            None
        }
    })
}

/// Points de la route au-delà de `bout`, dans la direction venue d'`avant`.
fn au_dela(avant: PointLocal, bout: PointLocal) -> Vec<PointLocal> {
    let ecart = distance(avant, bout).max(f64::EPSILON);
    let sens = PointLocal {
        est: (bout.est - avant.est) / ecart,
        nord: (bout.nord - avant.nord) / ecart,
    };
    CULEES.iter().map(|&d| avancer(bout, sens, d)).collect()
}

fn avancer(depart: PointLocal, sens: PointLocal, d: f64) -> PointLocal {
    PointLocal {
        est: depart.est + sens.est * d,
        nord: depart.nord + sens.nord * d,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pont vers le nord, de 20 m et de 6 m de chaussée, mesuré sur le terrain `z(est, nord)`.
    fn mesurer(z: impl Fn(f64, f64) -> f64) -> Option<ChuteDuTerrain> {
        let axe = [
            PointLocal {
                est: 0.0,
                nord: 0.0,
            },
            PointLocal {
                est: 0.0,
                nord: 20.0,
            },
        ];
        let lecture = Lecture::preparer(&[&axe], 6.0);
        let altitudes: Vec<_> = lecture
            .points()
            .iter()
            .map(|p| Some(z(p.est, p.nord)))
            .collect();
        lecture.mesurer(&altitudes)
    }

    #[test]
    fn le_tablier_contenu_dans_le_terrain_est_lu_jusqu_a_son_bord() {
        // Tablier de 8 m de large bombé de 80 cm, chenal étroit juste au-delà.
        let trouvee = mesurer(|est, nord| {
            let route = 100.0 + 0.8 * (nord.clamp(0.0, 20.0) / 20.0 * std::f64::consts::PI).sin();
            if est.abs() <= 4.0 || !(0.0..=20.0).contains(&nord) {
                route
            } else if (4.5..5.5).contains(&est) {
                96.0
            } else {
                99.0
            }
        })
        .unwrap();
        assert!(trouvee.tablier_lu);
        assert!((trouvee.hauteur - 4.8).abs() < 1e-9, "{trouvee:?}");
    }

    #[test]
    fn sans_tablier_dans_le_terrain_la_route_de_part_et_d_autre_donne_son_niveau() {
        // Route en pente de 100 à 101 m, vallon à 96 m sous tout le pont.
        let trouvee = mesurer(|_, nord| {
            if (0.0..=20.0).contains(&nord) {
                96.0
            } else if nord < 0.0 {
                100.0
            } else {
                101.0
            }
        })
        .unwrap();
        assert!(!trouvee.tablier_lu);
        assert!((trouvee.hauteur - 5.0).abs() < 1e-9, "{trouvee:?}");
    }

    /// Vandenesse-en-Auxois, D18A : le milieu du pont du canal est plus haut que ses deux rampes.
    #[test]
    fn entre_deux_rampes_le_tablier_est_bombe() {
        let trouvee = mesurer(|_, nord| {
            // Rampes de 10 %, jusqu'à 100 m aux deux bouts : 50 cm de plus au milieu.
            if (0.0..=20.0).contains(&nord) {
                95.0
            } else {
                100.0 - 0.1 * (-nord).max(nord - 20.0)
            }
        })
        .unwrap();
        assert!((trouvee.hauteur - 5.5).abs() < 1e-9, "{trouvee:?}");
    }

    #[test]
    fn un_fosse_loin_du_tablier_ne_compte_pas() {
        let trouvee = mesurer(|est, _| {
            if est.abs() <= 4.0 {
                100.0
            } else if est.abs() <= 11.0 {
                98.0
            } else {
                90.0
            }
        });
        assert_eq!(trouvee.unwrap().hauteur, 2.0);
    }

    #[test]
    fn rien_sans_altitude_ni_avec_une_reponse_tronquee() {
        let axe = [
            PointLocal {
                est: 0.0,
                nord: 0.0,
            },
            PointLocal {
                est: 0.0,
                nord: 20.0,
            },
        ];
        let lecture = Lecture::preparer(&[&axe], 6.0);
        assert_eq!(lecture.mesurer(&vec![None; lecture.points().len()]), None);
        assert_eq!(lecture.mesurer(&[Some(1.0); 10]), None);
    }

    #[test]
    fn les_troncons_sont_mis_bout_a_bout_dans_l_ordre() {
        let ligne = |de: f64, a: f64| [de, a].map(|nord| PointLocal { est: 0.0, nord });
        let (milieu, apres, avant) = (ligne(10.0, 20.0), ligne(30.0, 20.0), ligne(0.0, 10.0));
        let axe = mettre_bout_a_bout(&[&milieu, &apres, &avant]);
        let mut nords: Vec<f64> = axe.iter().map(|p| p.nord).collect();
        nords.sort_by(f64::total_cmp);
        assert_eq!(nords, [0.0, 10.0, 20.0, 30.0]);
        assert_eq!(longueur(&axe), 30.0);
    }

    #[test]
    fn preparer_sans_axe_valide_ne_panique_pas() {
        let vide = Lecture::preparer(&[], 6.0);
        assert_eq!(vide.longueur, 0.0);
        assert!(vide.coupes.is_empty());
        let un_point = [PointLocal {
            est: 1.0,
            nord: 2.0,
        }];
        let degenere = Lecture::preparer(&[&un_point], 6.0);
        assert_eq!(degenere.longueur, 0.0);
        assert!(degenere.coupes.is_empty());
    }
}
