// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Chute et talus au-delà du bord de la chaussée.
//!
//! La chute est la plus grande descente sous le terrain du bord, lue jusqu'à ce que le terrain remonte. Le talus est la pente
//! qui y mène, de son haut à son pied, en une ou deux parties. Porté de `web-measures` (`py/web_chutes.py`). Différence : le
//! terrain est interpolé au bord exact et au bout de la distance examinée, si bien que la chute suit un bord réglé au
//! centimètre ; le site repartait du point lu le plus proche, tous les 0,5 m.

use super::travers::{PAS, altitude_a};
use serde::{Deserialize, Serialize};

/// Terrain remonté d'autant au-dessus du bord (m) : lecture arrêtée, derrière n'est pas une chute.
const REMONTEE: f64 = 1.0;
/// Le point le plus bas est le plus proche du bord à cela près (m).
const PLAT: f64 = 0.05;
/// En dessous (m), terrain non distingué du bord : végétation, buse.
pub(super) const HAUTEUR_MIN: f64 = 0.5;
/// Talus : descente d'au moins cette pente, lue sur cette longueur (m).
const TALUS_PENTE: f64 = 0.10;
const TALUS_FENETRE: f64 = 2.0;
/// Rupture nette entre deux parties d'un talus : pente de la plus raide rapportée à l'autre, hauteur (m et part de celle du
/// talus) et longueur (m) de chacune, écart quadratique des deux droites rapporté à celui d'une seule, écart des pentes en
/// nombre d'incertitudes.
const PARTIES_RAPPORT: f64 = 2.0;
const PARTIES_HAUTEUR: f64 = 1.0;
const PARTIES_PART: f64 = 0.25;
const PARTIES_LONGUEUR: f64 = 2.0;
const PARTIES_GAIN: f64 = 0.75;
const PARTIES_SIGMAS: f64 = 3.0;
/// Pente à partir de laquelle on parle de paroi (45°), puis de paroi quasi verticale, dont le chiffre serait une fausse
/// précision : le MNT adoucit les murs.
const PAROI: f64 = 1.0;
const PAROI_VERTICALE: f64 = 1.5;

const EPS: f64 = 1e-6;

/// Point du terrain au-delà du bord.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointDeTalus {
    /// Distance au bord (m).
    pub distance: f64,
    pub altitude: f64,
}

/// Plus grande descente sous le terrain du bord.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chute {
    pub hauteur: f64,
    /// Distance au bord du point de départ (m).
    pub depart: f64,
    /// Distance au bord du point le plus bas (m).
    pub distance: f64,
    /// Le terrain descend encore au bout de la distance examinée : la chute est d'au moins `hauteur`.
    pub au_moins: bool,
    /// Travers où elle est lue (m devant la photo).
    pub le_long: f64,
    /// Départ et arrivée placés par l'utilisateur.
    pub manuel: bool,
}

/// Nature d'une pente, pour la nommer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NaturePente {
    Talus,
    Paroi,
    /// Mur ou enrochement : sans pourcentage.
    ParoiVerticale,
}

/// Pente entre deux points du terrain.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pente {
    pub haut: PointDeTalus,
    pub pied: PointDeTalus,
}

impl Pente {
    pub fn hauteur(&self) -> f64 {
        self.haut.altitude - self.pied.altitude
    }

    fn longueur(&self) -> f64 {
        self.pied.distance - self.haut.distance
    }

    /// Hauteur rapportée à la distance horizontale (1 pour 100 %).
    pub fn valeur(&self) -> f64 {
        if self.longueur() > 0.0 {
            self.hauteur() / self.longueur()
        } else {
            0.0
        }
    }

    pub fn nature(&self) -> NaturePente {
        match self.valeur() {
            p if p >= PAROI_VERTICALE => NaturePente::ParoiVerticale,
            p if p >= PAROI => NaturePente::Paroi,
            _ => NaturePente::Talus,
        }
    }
}

/// Talus d'un côté de la route.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Talus {
    pub pente: Pente,
    /// Ses deux parties, si une rupture nette les sépare.
    pub parties: Option<[Pente; 2]>,
    /// Travers où il est lu (m devant la photo).
    pub le_long: f64,
    /// Haut et pied placés par l'utilisateur.
    pub manuel: bool,
}

/// Haut et pied d'un talus placés par l'utilisateur (m depuis le bord).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TalusManuel {
    pub haut: f64,
    pub pied: f64,
}

/// Départ et arrivée d'une chute placés par l'utilisateur (m depuis le bord).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChuteManuelle {
    pub depart: f64,
    pub arrivee: f64,
}

/// Terrain d'un travers au-delà de son bord, avec ce qui y a été lu.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct AuDelaDuBord {
    le_long: f64,
    bord: f64,
    altitudes: Vec<Option<f64>>,
    chute: Chute,
    /// Distance au bord où le terrain est remonté (m).
    pub arret: Option<f64>,
    talus: Option<Talus>,
}

/// Lit le terrain du bord (`bord`, m depuis l'origine) à `etendue` mètres au-delà ; `None` sans terrain au bord.
pub(super) fn lire(
    altitudes: &[Option<f64>],
    le_long: f64,
    bord: f64,
    etendue: f64,
) -> Option<AuDelaDuBord> {
    let points = terrain_au_dela(altitudes, bord, etendue)?;
    let z_bord = points[0].altitude;
    let remonte = points.iter().position(|p| p.altitude - z_bord >= REMONTEE);
    let lus = &points[..remonte.unwrap_or(points.len())];
    let bas = point_le_plus_bas(lus);
    let bout = lus[lus.len() - 1].distance;
    Some(AuDelaDuBord {
        le_long,
        bord,
        altitudes: altitudes.to_vec(),
        chute: Chute {
            hauteur: z_bord - bas.altitude,
            depart: 0.0,
            distance: bas.distance,
            au_moins: remonte.is_none() && bas.distance >= bout - EPS,
            le_long,
            manuel: false,
        },
        arret: remonte.map(|k| points[k].distance),
        talus: chercher_talus(lus).map(|pente| Talus {
            pente: Pente {
                haut: lus[pente.0],
                pied: lus[pente.1],
            },
            parties: separer(&lus[pente.0..=pente.1]),
            le_long,
            manuel: false,
        }),
    })
}

/// Point le plus bas et, à hauteur voisine, le plus proche du bord. Le bout interpolé, à moins d'un pas du dernier point lu,
/// prolonge celui-ci si le terrain y descend encore : la chute ne saute pas quand le bord se déplace.
fn point_le_plus_bas(points: &[PointDeTalus]) -> PointDeTalus {
    let z_bord = points[0].altitude;
    let palier = |p: &PointDeTalus| ((z_bord - p.altitude) / PLAT).round_ties_even();
    let bas = points.iter().fold(
        points[0],
        |bas, &p| if palier(&p) > palier(&bas) { p } else { bas },
    );
    if let [.., avant, bout] = points {
        let pas = bout.distance - avant.distance;
        let descend = avant.altitude - bout.altitude >= TALUS_PENTE * pas;
        if bas == *avant && pas < PAS - EPS && descend {
            return *bout;
        }
    }
    bas
}

/// Chute et talus d'un côté : la plus grande chute des travers, donnés du plus proche de la photo au plus éloigné, et le
/// talus du même travers (les deux chiffres portent sur le même terrain), à défaut le talus médian.
pub(super) fn retenir(
    travers: &[AuDelaDuBord],
    chute_manuelle: Option<ChuteManuelle>,
    talus_manuel: Option<TalusManuel>,
) -> (Option<Chute>, Option<Talus>) {
    let plus_haute = travers
        .iter()
        .map(|t| t.chute)
        .reduce(|a, b| if b.hauteur > a.hauteur { b } else { a });
    let Some(chute) = plus_haute.filter(|c| c.hauteur >= HAUTEUR_MIN) else {
        return (None, None);
    };
    let chute_placee = chute_manuelle.and_then(|m| {
        let t = travers.iter().find(|t| t.le_long == chute.le_long)?;
        chute_placee(t, m)
    });
    let mut talus: Vec<Talus> = travers.iter().filter_map(|t| t.talus).collect();
    talus.sort_by(|a, b| a.pente.valeur().total_cmp(&b.pente.valeur()));
    let calcule = talus
        .iter()
        .find(|t| t.le_long == chute.le_long)
        .or_else(|| talus.get(talus.len() / 2))
        .copied();
    let le_long = calcule.map_or(chute.le_long, |t| t.le_long);
    let place = talus_manuel.and_then(|m| {
        let t = travers.iter().find(|t| t.le_long == le_long)?;
        talus_place(t, m)
    });
    (Some(chute_placee.unwrap_or(chute)), place.or(calcule))
}

/// Terrain connu, du bord à `etendue` mètres au-delà, interpolé à ces deux extrémités.
fn terrain_au_dela(
    altitudes: &[Option<f64>],
    bord: f64,
    etendue: f64,
) -> Option<Vec<PointDeTalus>> {
    let au_bord = altitude_a(altitudes, bord)?;
    let mut points = vec![PointDeTalus {
        distance: 0.0,
        altitude: au_bord,
    }];
    let entre = altitudes.iter().enumerate().filter_map(|(k, z)| {
        Some(PointDeTalus {
            distance: k as f64 * PAS - bord,
            altitude: (*z)?,
        })
    });
    points.extend(entre.filter(|p| p.distance > EPS && p.distance < etendue - EPS));
    points.extend(
        altitude_a(altitudes, bord + etendue).map(|altitude| PointDeTalus {
            distance: etendue,
            altitude,
        }),
    );
    Some(points)
}

/// Talus le plus haut (rangs de son haut et de son pied), d'au moins [`HAUTEUR_MIN`].
fn chercher_talus(points: &[PointDeTalus]) -> Option<(usize, usize)> {
    let suivant = |k: usize| {
        (k + 1..points.len())
            .find(|&j| points[j].distance - points[k].distance >= TALUS_FENETRE - EPS)
    };
    let en_pente = |k: usize| {
        suivant(k).is_some_and(|j| {
            let descente = points[k].altitude - points[j].altitude;
            descente / (points[j].distance - points[k].distance) >= TALUS_PENTE
        })
    };
    let hauteur = |(haut, pied): (usize, usize)| points[haut].altitude - points[pied].altitude;
    let mut meilleur: Option<(usize, usize)> = None;
    let mut k = 0;
    while k < points.len() {
        if !en_pente(k) {
            k += 1;
            continue;
        }
        let debut = k;
        while k < points.len() && en_pente(k) {
            k += 1;
        }
        let talus = ajuster(points, debut, suivant(k - 1).unwrap_or(points.len() - 1));
        if hauteur(talus) >= HAUTEUR_MIN && meilleur.is_none_or(|m| hauteur(talus) > hauteur(m)) {
            meilleur = Some(talus);
        }
    }
    meilleur
}

/// Retire d'une descente le plat du haut et celui du fond, sur lesquels débordent les fenêtres de lecture de la pente : un
/// talus à 50 % serait sinon lu à 33 %.
fn ajuster(points: &[PointDeTalus], debut: usize, fin: usize) -> (usize, usize) {
    let plus_bas = (debut..=fin)
        .map(|k| points[k].altitude)
        .fold(f64::INFINITY, f64::min);
    let pied = (debut..=fin)
        .find(|&k| points[k].altitude <= plus_bas + PLAT)
        .unwrap_or(fin);
    let mut haut = debut;
    while haut + 1 < pied {
        let (a, b) = (points[haut], points[haut + 1]);
        if a.altitude - b.altitude >= TALUS_PENTE / 2.0 * (b.distance - a.distance) {
            break;
        }
        haut += 1;
    }
    (haut, pied)
}

/// Droite des moindres carrés : pente vers le bas, somme des carrés des écarts, incertitude de la pente.
struct Droite {
    pente: f64,
    carres: f64,
    incertitude: f64,
}

fn ajuster_droite(points: &[PointDeTalus]) -> Droite {
    let n = points.len() as f64;
    let moyenne = |f: fn(&PointDeTalus) -> f64| points.iter().map(f).sum::<f64>() / n;
    let (mx, mz) = (moyenne(|p| p.distance), moyenne(|p| p.altitude));
    let sxx: f64 = points.iter().map(|p| (p.distance - mx).powi(2)).sum();
    let sxz: f64 = points
        .iter()
        .map(|p| (p.distance - mx) * (p.altitude - mz))
        .sum();
    let pente = sxz / sxx;
    let carres: f64 = points
        .iter()
        .map(|p| (p.altitude - mz - pente * (p.distance - mx)).powi(2))
        .sum();
    Droite {
        pente: -pente,
        carres,
        incertitude: (carres / n / sxx).sqrt(),
    }
}

/// Les deux parties d'un talus, si deux droites séparées en un point mesuré rendent une rupture nette entre deux pentes.
fn separer(points: &[PointDeTalus]) -> Option<[Pente; 2]> {
    if points.len() < 6 {
        return None;
    }
    let entier = ajuster_droite(points).carres;
    let corde = |p: &[PointDeTalus]| Pente {
        haut: p[0],
        pied: p[p.len() - 1],
    };
    let hauteur_min = PARTIES_HAUTEUR.max(PARTIES_PART * corde(points).hauteur());
    let assez_grande =
        |p: &Pente| p.longueur() >= PARTIES_LONGUEUR - EPS && p.hauteur() >= hauteur_min;
    (2..points.len() - 2)
        .filter_map(|coupure| {
            let (haute, basse) = (&points[..=coupure], &points[coupure..]);
            let parties = [corde(haute), corde(basse)];
            if !parties.iter().all(assez_grande) {
                return None;
            }
            let (a, b) = (ajuster_droite(haute), ajuster_droite(basse));
            let carres = a.carres + b.carres;
            let pentes = parties.map(|p| p.valeur());
            let (douce, raide) = (pentes[0].min(pentes[1]), pentes[0].max(pentes[1]));
            let nette = raide >= PARTIES_RAPPORT * douce
                && carres <= PARTIES_GAIN.powi(2) * entier
                && (b.pente - a.pente).abs() >= PARTIES_SIGMAS * a.incertitude.hypot(b.incertitude);
            nette.then_some((carres, parties))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, parties)| parties)
}

/// Point du terrain interpolé à `distance` mètres du bord ; `None` hors du terrain lu.
fn point_a(travers: &AuDelaDuBord, distance: f64) -> Option<PointDeTalus> {
    if distance < -EPS {
        return None;
    }
    let distance = distance.max(0.0);
    let altitude = altitude_a(&travers.altitudes, travers.bord + distance)?;
    Some(PointDeTalus { distance, altitude })
}

/// Chute entre les deux points placés par l'utilisateur ; `None` hors du terrain lu ou si l'arrivée n'est pas plus basse.
fn chute_placee(travers: &AuDelaDuBord, place: ChuteManuelle) -> Option<Chute> {
    if place.arrivee <= place.depart {
        return None;
    }
    let depart = point_a(travers, place.depart)?;
    let arrivee = point_a(travers, place.arrivee)?;
    let hauteur = depart.altitude - arrivee.altitude;
    (hauteur > 0.0).then_some(Chute {
        hauteur,
        depart: place.depart,
        distance: place.arrivee,
        au_moins: false,
        le_long: travers.le_long,
        manuel: true,
    })
}

/// Talus entre les deux points placés par l'utilisateur ; `None` hors du terrain lu ou si le haut n'est pas plus haut.
fn talus_place(travers: &AuDelaDuBord, place: TalusManuel) -> Option<Talus> {
    let pente = Pente {
        haut: point_a(travers, place.haut)?,
        pied: point_a(travers, place.pied)?,
    };
    (pente.hauteur() > 0.0 && pente.longueur() > 0.0).then_some(Talus {
        pente,
        parties: None,
        le_long: travers.le_long,
        manuel: true,
    })
}
