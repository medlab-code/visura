// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Relief le long de la route, lu au LiDAR HD dans un couloir étroit autour de la trajectoire de la séquence, puis
//! lissé. Abscisses en mètres depuis la photo affichée, positives dans le sens de prise de vue.

use geo::geodesie::LonLat;

use crate::repere::{PointLocal, vers_geographique, vers_local};
use crate::simulation::courbe::Courbe;

/// Longueur lue (m) de part et d'autre de la photo : choix de Visura, la simulation va à 100 m environ.
pub const PORTEE: f64 = 110.0;
/// Écart (m) entre stations le long de la route : choix de Visura, bien sous le lissage.
const PAS_DES_STATIONS: f64 = 1.0;
/// Marge (m) contre les arrondis de la longueur d'une polyligne : choix de Visura.
const ARRONDI: f64 = 1e-6;
/// Décalages (m) des points lus à chaque station : choix de Visura, toujours sur la chaussée roulée.
const DECALAGES: [f64; 5] = [-2.0, -1.0, 0.0, 1.0, 2.0];
/// Écart-type (m) du lissage : choix de Visura, essai du 28/12/2026 sur une route plate à traits `T2` connus, erreur de
/// distance < 1,5 m à 100 m.
const LISSAGE: f64 = 5.0;
/// Distance (m) entre photos successives au-delà de laquelle la trajectoire s'arrête : choix de Visura, une coupure de
/// séquence ne doit pas inventer de route.
const ECART_MAX: f64 = 20.0;
/// Distance (m) sous laquelle une photo n'apporte rien (véhicule arrêté, bruit du GPS) : choix de Visura.
const ECART_MIN: f64 = 0.5;
/// Décalage (m) au-delà duquel le dévers n'est plus prolongé : choix de Visura, la largeur d'une demi-chaussée large.
const DECALAGE_MAX_DEVERS: f64 = 8.0;

/// Trajectoire autour de la photo affichée.
#[derive(Clone, Debug, PartialEq)]
pub struct Trajet {
    photo: LonLat,
    courbe: Courbe,
    /// Abscisse de la photo sur la courbe.
    origine: f64,
}

fn distance(a: PointLocal, b: PointLocal) -> f64 {
    (a.est - b.est).hypot(a.nord - b.nord)
}

/// Positions retenues en s'éloignant de la photo : jusqu'à la première rupture, ou une fois [`PORTEE`] dépassée.
fn suite(photos: impl Iterator<Item = PointLocal>) -> Vec<PointLocal> {
    let mut gardees = Vec::new();
    let (mut precedente, mut retenue) = (
        PointLocal {
            est: 0.0,
            nord: 0.0,
        },
        PointLocal {
            est: 0.0,
            nord: 0.0,
        },
    );
    let mut parcouru = 0.0;
    for p in photos {
        if distance(p, precedente) > ECART_MAX {
            break;
        }
        precedente = p;
        let pas = distance(p, retenue);
        if pas < ECART_MIN {
            continue;
        }
        retenue = p;
        gardees.push(p);
        parcouru += pas;
        if parcouru > PORTEE {
            break;
        }
    }
    gardees
}

impl Trajet {
    /// `photos` : positions des photos de la séquence dans l'ordre de prise de vue ; `indice` : la photo affichée.
    /// `None` s'il ne reste pas deux points.
    pub fn nouveau(photos: &[LonLat], indice: usize) -> Option<Self> {
        let photo = *photos.get(indice)?;
        let local = |p: &LonLat| vers_local(*p, photo);
        let mut points = suite(photos[..indice].iter().rev().map(local));
        points.reverse();
        let ici = PointLocal {
            est: 0.0,
            nord: 0.0,
        };
        points.push(ici);
        points.extend(suite(photos[indice + 1..].iter().map(local)));
        let courbe = Courbe::par(&points)?;
        let origine = courbe.abscisse_du_sommet(ici)?;
        Some(Self {
            photo,
            courbe,
            origine,
        })
    }

    /// Point à `abscisse` m de la photo le long du trajet, à `decalage` m à droite.
    pub fn point(&self, abscisse: f64, decalage: f64) -> PointLocal {
        self.courbe.point(self.origine + abscisse, decalage)
    }

    /// (abscisse depuis la photo, décalage) de `p`.
    pub fn projeter(&self, p: PointLocal) -> (f64, f64) {
        let (abscisse, decalage) = self.courbe.projeter(p);
        (abscisse - self.origine, decalage)
    }

    /// Abscisses des stations : multiples du pas, dans la portée et sur le trajet.
    fn stations(&self) -> Vec<f64> {
        let nombre =
            |longueur: f64| ((longueur.min(PORTEE) + ARRONDI) / PAS_DES_STATIONS).floor() as i32;
        let arriere = nombre(self.origine);
        let avant = nombre(self.courbe.longueur() - self.origine);
        (-arriere..=avant)
            .map(|k| f64::from(k) * PAS_DES_STATIONS)
            .collect()
    }

    /// Points dont l'altitude est à lire : cinq par station, dans l'ordre attendu par [`Couloir::depuis_lecture`].
    pub fn points_de_lecture(&self) -> Vec<LonLat> {
        self.stations()
            .into_iter()
            .flat_map(|s| DECALAGES.map(|d| vers_geographique(self.point(s, d), self.photo)))
            .collect()
    }
}

/// Relief lissé le long du trajet.
#[derive(Clone, Debug, PartialEq)]
pub struct Couloir {
    trajet: Trajet,
    stations: Vec<f64>,
    /// Altitude (m) au droit du trajet, à chaque station.
    niveaux: Vec<f64>,
    /// Dévers (m/m, positif quand le sol monte vers la droite), à chaque station.
    devers: Vec<f64>,
}

/// Régression linéaire locale pondérée par une gaussienne : sans biais aux bouts, contrairement à une moyenne.
fn lisser(stations: &[f64], valeurs: &[f64]) -> Vec<f64> {
    stations
        .iter()
        .map(|&ici| {
            let (mut p, mut x, mut xx, mut y, mut xy) = (0.0, 0.0, 0.0, 0.0, 0.0);
            for (&s, &v) in stations.iter().zip(valeurs) {
                let u = s - ici;
                let poids = (-0.5 * (u / LISSAGE).powi(2)).exp();
                p += poids;
                x += poids * u;
                xx += poids * u * u;
                y += poids * v;
                xy += poids * u * v;
            }
            (xx * y - x * xy) / (p * xx - x * x)
        })
        .collect()
}

/// (niveau, dévers) d'une station par moindres carrés sur ses points ; les décalages sont symétriques.
fn profil_en_travers(altitudes: &[f64]) -> (f64, f64) {
    let carres: f64 = DECALAGES.iter().map(|d| d * d).sum();
    let niveau = altitudes.iter().sum::<f64>() / altitudes.len() as f64;
    let devers = DECALAGES
        .iter()
        .zip(altitudes)
        .map(|(d, z)| d * z)
        .sum::<f64>()
        / carres;
    (niveau, devers)
}

impl Couloir {
    /// Couloir d'après les altitudes des [`Trajet::points_de_lecture`] ; `None` s'il en manque une, si leur nombre est
    /// faux ou s'il n'y a pas deux stations.
    pub fn depuis_lecture(trajet: Trajet, altitudes: &[Option<f64>]) -> Option<Self> {
        let stations = trajet.stations();
        if stations.len() < 2 || altitudes.len() != stations.len() * DECALAGES.len() {
            return None;
        }
        let lues: Vec<f64> = altitudes.iter().copied().collect::<Option<_>>()?;
        let (niveaux, devers): (Vec<f64>, Vec<f64>) =
            lues.chunks(DECALAGES.len()).map(profil_en_travers).unzip();
        Some(Self {
            niveaux: lisser(&stations, &niveaux),
            devers: lisser(&stations, &devers),
            stations,
            trajet,
        })
    }

    pub fn trajet(&self) -> &Trajet {
        &self.trajet
    }

    /// Altitude (m) du sol en `p` (repère local de la photo).
    pub fn altitude(&self, p: PointLocal) -> f64 {
        let (s, decalage) = self.trajet.projeter(p);
        let i = self
            .stations
            .partition_point(|&x| x <= s)
            .clamp(1, self.stations.len() - 1)
            - 1;
        let t = (s - self.stations[i]) / (self.stations[i + 1] - self.stations[i]);
        // Le niveau se prolonge avec la pente du bout, le dévers reste celui du bout
        let entre = |v: &[f64], t: f64| v[i] + t * (v[i + 1] - v[i]);
        entre(&self.niveaux, t)
            + entre(&self.devers, t.clamp(0.0, 1.0))
                * decalage.clamp(-DECALAGE_MAX_DEVERS, DECALAGE_MAX_DEVERS)
    }

    /// Longueur (m) réellement lue devant la photo.
    pub fn portee_avant(&self) -> f64 {
        self.stations[self.stations.len() - 1]
    }

    /// Longueur (m) réellement lue derrière la photo.
    pub fn portee_arriere(&self) -> f64 {
        -self.stations[0]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::essais::{PHOTO, couloir, point, sur_la_route, trajet};

    /// Altitude sur une route : 3 % de pente, 2,5 % de dévers.
    fn plan(t: &Trajet, p: PointLocal) -> f64 {
        let (s, d) = t.projeter(p);
        100.0 + 0.03 * s + 0.025 * d
    }

    #[test]
    fn plan_incline_avec_devers_rendu_exactement() {
        for rayon in [None, Some(150.0)] {
            let t = trajet(rayon);
            let c = couloir(t.clone(), |p| plan(&t, p));
            assert!((c.portee_avant() - 110.0).abs() < 1e-9);
            assert!((c.portee_arriere() - 110.0).abs() < 1e-9);
            for s in [-140.0, -60.0, 0.0, 37.4, 100.0, 130.0] {
                for d in [-5.0, 0.0, 3.0] {
                    let p = t.point(s, d);
                    let z = c.altitude(p);
                    assert!((z - plan(&t, p)).abs() < 1e-6, "{rayon:?} {s} {d} : {z}");
                }
            }
        }
    }

    #[test]
    fn le_bruit_est_fortement_reduit() {
        let t = trajet(None);
        let mut k = 0.0_f64;
        let altitudes: Vec<_> = t
            .points_de_lecture()
            .iter()
            .map(|_| {
                k += 1.0;
                Some(200.0 + 0.02 * (k * k * 0.7).sin())
            })
            .collect();
        let c = Couloir::depuis_lecture(t, &altitudes).expect("couloir");
        for s in -100..=100 {
            let z = c.altitude(point(0.0, f64::from(s)));
            assert!((z - 200.0).abs() < 0.005, "{s} : {z}");
        }
    }

    #[test]
    fn la_trajectoire_s_arrete_a_un_trou() {
        let photos: Vec<LonLat> = [-40.0, -10.0, -5.0, 0.0, 5.0, 10.0, 40.0, 45.0]
            .iter()
            .map(|&s| vers_geographique(sur_la_route(None, s), PHOTO))
            .collect();
        let t = Trajet::nouveau(&photos, 3).expect("trajet");
        let altitudes = vec![Some(1.0); t.points_de_lecture().len()];
        let c = Couloir::depuis_lecture(t, &altitudes).expect("couloir");
        assert!((c.portee_avant() - 10.0).abs() < 1e-9);
        assert!((c.portee_arriere() - 10.0).abs() < 1e-9);
        // Photo isolée
        assert!(Trajet::nouveau(&photos, 0).is_none());
    }

    #[test]
    fn un_point_manquant_refuse_le_couloir() {
        let t = trajet(None);
        let mut altitudes = vec![Some(1.0); t.points_de_lecture().len()];
        assert!(Couloir::depuis_lecture(t.clone(), &altitudes[1..]).is_none());
        altitudes[7] = None;
        assert!(Couloir::depuis_lecture(t, &altitudes).is_none());
    }
}
