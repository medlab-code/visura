// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Travers entier, de gauche à droite, tel que le graphique et la carte le montrent, et l'étendue à montrer.

use coeur::profil::{Bord, COUPES, Cote, ParCote, Profil, Separateur};

/// En dessous (m), le fond n'est pas distingué du tablier : pas de cotation de sa hauteur de chute.
const CHUTE_MIN: f64 = 0.5;

/// Terrain montré au moins au-delà de chaque bord (m).
const MARGE_BORD: f64 = 1.0;
const EPS: f64 = 1e-6;

/// Travers entier : abscisses en mètres depuis l'origine, positives à droite.
#[derive(Clone, Debug, PartialEq)]
pub struct Coupe {
    /// Distance devant la photo (m).
    pub le_long: f64,
    /// Terrain (abscisse, altitude), de gauche à droite.
    pub points: Vec<(f64, f64)>,
    pub bords: ParCote<Option<Bord>>,
    pub separateur: Option<Separateur>,
    /// Altitude de la plateforme posée sur le tablier d'un pont (m) ; `None` si le travers est mesuré sur le terrain.
    pub tablier: Option<f64>,
    /// Dessus du tablier lu dans le nuage (abscisse, altitude), de gauche à droite ; vide sans lui.
    pub surface: Vec<(f64, f64)>,
}

impl Coupe {
    /// Travers situé à `le_long` mètres devant la photo ; `None` s'il n'a pas été lu ou pas retenu.
    pub fn du_profil(profil: &Profil, le_long: f64) -> Option<Self> {
        let [gauche, droit] = Cote::TOUS.map(|cote| profil.demi(le_long, cote));
        let points = entiers(gauche.map(|d| &d.points[..]), droit.map(|d| &d.points[..]));
        let surface = entiers(
            gauche.map(|d| &d.surface[..]),
            droit.map(|d| &d.surface[..]),
        );
        let separateur = droit.and_then(|d| d.separateur).or_else(|| {
            let s = gauche?.separateur?;
            Some(Separateur {
                debut: -s.fin,
                fin: -s.debut,
                ..s
            })
        });
        (points.len() > 1).then(|| Self {
            le_long,
            points,
            bords: ParCote {
                gauche: gauche.map(|d| d.bord),
                droit: droit.map(|d| d.bord),
            },
            separateur,
            tablier: droit
                .and_then(|d| d.tablier)
                .or_else(|| gauche.and_then(|g| g.tablier)),
            surface,
        })
    }

    /// Tous les travers retenus d'un profil.
    pub fn toutes(profil: &Profil) -> Vec<Self> {
        COUPES
            .into_iter()
            .filter_map(|le_long| Self::du_profil(profil, le_long))
            .collect()
    }

    /// Altitude du terrain à l'abscisse `x`, interpolée ; `None` hors du terrain lu.
    pub fn altitude(&self, x: f64) -> Option<f64> {
        altitude_sur(&self.points, x)
    }

    /// Terrain entre deux abscisses, coupé exactement à elles quand il va jusque-là.
    pub fn entre(&self, debut: f64, fin: f64) -> Vec<(f64, f64)> {
        entre_sur(&self.points, debut, fin)
    }

    /// Dessus de la route ou de ce qui l'entoure à l'abscisse `x` : le tablier là où il est, sinon le terrain.
    pub fn altitude_du_dessus(&self, x: f64) -> Option<f64> {
        altitude_sur(&self.surface, x)
            .or(self.tablier)
            .or_else(|| self.altitude(x))
    }

    /// Même dessus entre deux abscisses, coupé aux bouts du tablier : un morceau de chaque côté et un sur lui.
    pub fn dessus_entre(&self, debut: f64, fin: f64) -> Vec<Vec<(f64, f64)>> {
        let (Some(&(gauche, _)), Some(&(droite, _))) = (self.surface.first(), self.surface.last())
        else {
            return vec![self.entre(debut, fin)];
        };
        [
            (&self.points, debut, fin.min(gauche)),
            (&self.surface, debut.max(gauche), fin.min(droite)),
            (&self.points, debut.max(droite), fin),
        ]
        .into_iter()
        .filter(|(_, debut, fin)| debut < fin)
        .map(|(points, debut, fin)| entre_sur(points, debut, fin))
        .collect()
    }

    /// Dessus de la plateforme, d'un bord à l'autre : le terrain, ou le tablier, à plat si le nuage ne le donne pas.
    pub fn dessus(&self) -> Vec<(f64, f64)> {
        let (gauche, droite) = self.plateforme();
        match self.tablier {
            None => self.entre(gauche, droite),
            Some(niveau) if self.surface.is_empty() => vec![(gauche, niveau), (droite, niveau)],
            Some(_) => entre_sur(&self.surface, gauche, droite),
        }
    }

    /// Point le plus bas du fond franchi sous la plateforme (abscisse, altitude) ; `None` hors d'un tablier, ou si le fond
    /// n'en est pas distingué.
    pub fn fond_sous_le_tablier(&self) -> Option<(f64, f64)> {
        let tablier = self.tablier?;
        let (gauche, droite) = self.plateforme();
        self.entre(gauche, droite)
            .into_iter()
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .filter(|&(_, fond)| tablier - fond >= CHUTE_MIN)
    }

    /// Abscisse du bord d'un côté.
    pub fn bord(&self, cote: Cote) -> Option<f64> {
        self.bords.du(cote).map(|b| cote.signe() * b.distance)
    }

    /// Abscisses de la plateforme ; un bord inconnu est mis à l'origine.
    pub fn plateforme(&self) -> (f64, f64) {
        let [gauche, droit] = Cote::TOUS.map(|cote| self.bord(cote).unwrap_or(0.0));
        (gauche, droit)
    }
}

/// Points des deux moitiés d'un travers, de gauche à droite.
fn entiers(gauche: Option<&[(f64, f64)]>, droit: Option<&[(f64, f64)]>) -> Vec<(f64, f64)> {
    let gauche = gauche.unwrap_or_default().iter().rev();
    let mut points: Vec<(f64, f64)> = gauche.map(|&(d, z)| (-d, z)).collect();
    // L'origine est commune aux deux moitiés.
    let deja = points.last().is_some_and(|&(x, _)| x > -EPS);
    let droit = droit.unwrap_or_default().iter().copied();
    points.extend(droit.filter(|&(d, _)| !deja || d > EPS));
    points
}

fn altitude_sur(points: &[(f64, f64)], x: f64) -> Option<f64> {
    let k = points.partition_point(|p| p.0 < x - EPS);
    let &(xb, zb) = points.get(k)?;
    if (xb - x).abs() <= EPS {
        return Some(zb);
    }
    let &(xa, za) = points.get(k.checked_sub(1)?)?;
    Some(za + (zb - za) * (x - xa) / (xb - xa))
}

fn entre_sur(points: &[(f64, f64)], debut: f64, fin: f64) -> Vec<(f64, f64)> {
    let bout = |x: f64| altitude_sur(points, x).map(|z| (x, z));
    let dedans = points
        .iter()
        .copied()
        .filter(|&(x, _)| x > debut + EPS && x < fin - EPS);
    bout(debut)
        .into_iter()
        .chain(dedans)
        .chain(bout(fin))
        .collect()
}

/// Ce que le graphique doit montrer. Tirée du profil automatique avec tous ses travers, elle ne dépend que de la distance
/// examinée : cocher une case ou régler un bord ne déplace pas le graphique.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Etendue {
    /// Abscisses (m).
    pub gauche: f64,
    pub droite: f64,
    /// Altitude de la plateforme sous l'origine : la hauteur 0 du graphique.
    pub zero: f64,
    /// Hauteurs du terrain par rapport à ce zéro (m).
    pub bas: f64,
    pub haut: f64,
    /// Point le plus bas de la plateforme, par rapport au zéro (m).
    pub plateforme_bas: f64,
}

impl Etendue {
    /// `zone` mètres de part et d'autre du milieu de la chaussée de chaque travers : tout ce qui y est mesuré tient dans le
    /// graphique. `None` sans terrain sous la photo ni tablier. Sur un tablier, la hauteur 0 du graphique est l'altitude du
    /// tablier : le fond franchi descend dessous.
    pub fn new(coupes: &[Coupe], zone: f64) -> Option<Self> {
        let photo = coupes.iter().find(|c| c.le_long == 0.0)?;
        let zero = photo.tablier.or_else(|| photo.altitude(0.0))?;
        let (gauche, droite) = coupes
            .iter()
            .map(|coupe| {
                let (a, b) = coupe.plateforme();
                let milieu = (a + b) / 2.0;
                let portee = zone.max((b - a) / 2.0 + MARGE_BORD);
                (milieu - portee, milieu + portee)
            })
            .fold((0.0_f64, 0.0_f64), |(gauche, droite), (g, d)| {
                (gauche.min(g), droite.max(d))
            });
        let bornes = |points: &mut dyn Iterator<Item = (f64, f64)>| {
            points.fold((0.0_f64, 0.0_f64), |(bas, haut), (_, z)| {
                (bas.min(z - zero), haut.max(z - zero))
            })
        };
        let (bas, haut) = bornes(&mut coupes.iter().flat_map(|c| c.entre(gauche, droite)));
        let (plateforme_bas, _) = bornes(&mut photo.dessus().into_iter());
        Some(Self {
            gauche,
            droite,
            zero,
            bas,
            haut,
            plateforme_bas,
        })
    }
}

#[cfg(test)]
mod tests {
    use coeur::profil::OrigineBord;

    use super::*;
    use crate::profil::essais::profil_en_remblai;

    #[test]
    fn le_travers_va_de_gauche_a_droite_sans_doubler_l_origine() {
        let coupe = Coupe::du_profil(&profil_en_remblai(), 0.0).expect("travers");
        assert!(coupe.points.windows(2).all(|p| p[0].0 < p[1].0));
        assert_eq!(coupe.points.iter().filter(|p| p.0 == 0.0).count(), 1);
        let (gauche, droite) = coupe.plateforme();
        assert!(gauche < 0.0 && droite > 0.0);
    }

    #[test]
    fn l_etendue_contient_ce_qui_est_mesure_sur_chaque_travers() {
        let coupe = |le_long: f64, droit: f64| {
            let bord = |distance| {
                Some(Bord {
                    distance,
                    origine: OrigineBord::Relief,
                })
            };
            Coupe {
                le_long,
                points: vec![(-30.0, 5.0), (30.0, 5.0)],
                bords: ParCote {
                    gauche: bord(3.0),
                    droit: bord(droit),
                },
                separateur: None,
                tablier: None,
                surface: Vec::new(),
            }
        };
        let etendue = Etendue::new(&[coupe(0.0, 3.0), coupe(5.0, 6.0)], 10.0).expect("terrain");
        assert_eq!((etendue.gauche, etendue.droite), (-10.0, 11.5));
    }

    #[test]
    fn le_terrain_est_coupe_exactement_aux_abscisses_demandees() {
        let coupe = Coupe {
            le_long: 0.0,
            points: vec![(-1.0, 0.0), (0.0, 1.0), (1.0, 3.0)],
            bords: ParCote::default(),
            separateur: None,
            tablier: None,
            surface: Vec::new(),
        };
        assert_eq!(
            coupe.entre(-0.5, 0.25),
            [(-0.5, 0.5), (0.0, 1.0), (0.25, 1.5)]
        );
        assert_eq!(coupe.altitude(1.2), None);
        assert_eq!(coupe.altitude(-1.0), Some(0.0));
        assert_eq!(coupe.entre(-5.0, 0.0), [(-1.0, 0.0), (0.0, 1.0)]);
    }

    /// L'herbe d'un trottoir se pose sur le tablier, celle d'à côté sur le terrain, plus bas.
    #[test]
    fn le_dessus_est_le_tablier_puis_le_terrain() {
        let coupe = Coupe {
            le_long: 0.0,
            points: vec![(-10.0, 240.0), (10.0, 240.0)],
            bords: ParCote::default(),
            separateur: None,
            tablier: Some(250.0),
            surface: vec![(-4.0, 250.0), (4.0, 250.0)],
        };
        assert_eq!(
            coupe.dessus_entre(3.0, 6.0),
            vec![
                vec![(3.0, 250.0), (4.0, 250.0)],
                vec![(4.0, 240.0), (6.0, 240.0)]
            ]
        );
        assert_eq!(coupe.altitude_du_dessus(1.0), Some(250.0));
        let au_sol = Coupe {
            tablier: None,
            surface: Vec::new(),
            ..coupe
        };
        assert_eq!(au_sol.altitude_du_dessus(1.0), Some(240.0));
        assert_eq!(au_sol.dessus_entre(3.0, 6.0).len(), 1);
    }
}
