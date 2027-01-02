// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Tampon copié : un objet de la photo (panneau, mât) est recouvert par la même photo prise à côté, tournée de quelques
//! degrés. C'est le choix imposé par l'usager, et le repli de `rebouchage` sans image ou après un échec. L'écart de couleur entre les deux, lu le long du pourtour, se répartit à l'intérieur : le raccord ne se voit
//! pas au bord. La photo n'est pas modifiée. Les directions sont celles du repère de la photo, comme les masques.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::hauteur::Direction;
use crate::points::{Vecteur, direction};
use crate::simulation::masque::{
    Plan, aire, contour_oriente, dans_la_photo, dans_le_triangle, trianguler, vers_le_dehors,
};
use crate::simulation::trous::place;

/// Mailles par côté du panorama où se regroupent les places copiées : bien plus fines que les tuiles.
const PLACES_COPIEES: f64 = 256.0;

/// Étendue angulaire (degrés) d'un ensemble de caps, franchissement du nord compris.
fn etendue_en_cap(mut caps: impl Iterator<Item = f64>) -> Option<f64> {
    let depart = caps.next()?;
    let (mut min, mut max) = (0.0_f64, 0.0_f64);
    for cap in caps {
        let ecart = (cap - depart + 180.0).rem_euclid(360.0) - 180.0;
        min = min.min(ecart);
        max = max.max(ecart);
    }
    Some(max - min)
}

/// Largeur en cap (degrés) d'un tampon, avec une petite marge pour ne pas recopier l'objet lui-même.
pub fn largeur_en_cap(points: &[Direction]) -> f64 {
    etendue_en_cap(points.iter().map(|p| p.cap)).map_or(4.0, |etendue| (etendue * 1.2).max(4.0))
}

/// Les places du panorama que copie `tamponnage`, sans répéter les voisines.
pub fn places_copiees(tamponnage: &Tamponnage) -> Vec<(f64, f64)> {
    let mailles: BTreeSet<[i64; 2]> = tamponnage
        .sommets
        .iter()
        .map(|sommet| {
            let (x, y) = place(sommet.source.map(f64::from));
            [x, y].map(|v| (v * PLACES_COPIEES).floor() as i64)
        })
        .collect();
    let centre = |rang: i64| (rang as f64 + 0.5) / PLACES_COPIEES;
    mailles
        .into_iter()
        .map(|[x, y]| (centre(x), centre(y)))
        .collect()
}

/// Décalages imposés les plus grands (degrés), en cap et en élévation : choix de Visura.
pub const DECALAGE_CAP_MAX: f64 = 45.0;
pub const DECALAGE_ELEVATION_MAX: f64 = 10.0;
/// Largeur (degrés) de la frange d'opacité décroissante autour du contour : choix de Visura.
const FRANGE: f64 = 0.15;
/// Distance (degrés) au contour où les couleurs du pourtour sont lues, hors du flou de l'objet : choix de Visura.
const MARGE_DU_POURTOUR: f64 = 0.3;
/// Nombre de points du pourtour, et demi-fenêtre du lissage de leurs couleurs : choix de Visura.
const POINTS_DU_POURTOUR: usize = 150;
const LISSAGE: usize = 3;
/// Correction de couleur la plus forte (0 à 1) : choix de Visura, au-delà le pourtour a touché autre chose.
const CORRECTION_MAX: f32 = 0.25;
/// Les triangles ont des côtés d'au plus un seizième du contour, sans dépasser 32 parts par côté : choix de Visura.
const PARTS_DU_CONTOUR: f64 = 16.0;
const SUBDIVISIONS_MAX: usize = 32;
/// Décalages en cap essayés d'eux-mêmes, en largeurs du contour : premier, dernier et pas. Choix de Visura.
const LARGEURS_ESSAYEES: (f64, f64, f64) = (1.1, 4.0, 0.25);
/// Décalages en élévation essayés (degrés) : de part et d'autre, et pas. Choix de Visura.
const ELEVATIONS_ESSAYEES: (f64, f64) = (1.0, 0.25);
/// Côté de la grille des points intérieurs comparés au pourtour : choix de Visura.
const GRILLE: usize = 12;
/// Pénalité d'un éloignement, par largeur de contour et par degré d'élévation : choix de Visura, le plus proche à
/// ressemblance égale.
const COUT_PAR_LARGEUR: f64 = 2e-4;
const COUT_PAR_DEGRE: f64 = 2e-4;

/// D'où vient ce qui recouvre.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum SourceDuTampon {
    /// L'objet est rebouché d'après les alentours (`simulation::rebouchage`). Sans image, ou si le calcul échoue,
    /// le décalage est cherché.
    #[default]
    Auto,
    /// Décalage imposé (degrés).
    Decalage { cap: f64, elevation: f64 },
}

/// Un objet à ôter, propre à une photo.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tampon {
    /// Contour cliqué, dans l'ordre ; au moins trois points pour compter.
    pub points: Vec<Direction>,
    pub source: SourceDuTampon,
    pub visible: bool,
}

impl Default for Tampon {
    fn default() -> Self {
        Self {
            points: Vec::new(),
            source: SourceDuTampon::Auto,
            visible: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SommetTampon {
    /// Du point à couvrir, repère de la photo, non normalisée.
    pub direction: [f32; 3],
    /// Du point copié, de même longueur.
    pub source: [f32; 3],
    /// Ajoutée à la couleur copiée (0 à 1).
    pub correction: [f32; 3],
    pub opacite: f32,
}

/// Triangles à dessiner.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tamponnage {
    pub sommets: Vec<SommetTampon>,
    pub indices: Vec<u32>,
}

impl Tamponnage {
    pub fn ajouter(&mut self, autre: &Tamponnage) {
        let premier = self.sommets.len() as u32;
        self.sommets.extend_from_slice(&autre.sommets);
        self.indices
            .extend(autre.indices.iter().map(|i| premier + i));
    }
}

/// Ce qu'un tampon donne à dessiner et à dire.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tamponne {
    pub maillage: Tamponnage,
    /// Décalage (cap, élévation, degrés) de la source employée ; `None` : contour incomplet, ou aucune source.
    pub decalage: Option<[f64; 2]>,
    /// Aucun décalage essayé ne convient.
    pub sans_source: bool,
    /// La source imposée passe en partie là où la photo ne peut pas servir.
    pub source_genee: bool,
}

/// La direction décalée de (cap, élévation) degrés.
pub fn decaler(d: Direction, [cap, elevation]: [f64; 2]) -> Direction {
    Direction {
        cap: (d.cap + cap).rem_euclid(360.0),
        elevation: (d.elevation + elevation).clamp(-90.0, 90.0),
    }
}

/// Couleur de la photo (0 à 1) dans une direction ; `None` là où elle ne peut pas servir (véhicule, autre objet à
/// ôter).
pub type Lecture<'a> = dyn Fn(Direction) -> Option<[f32; 3]> + 'a;

/// Un point du pourtour : sa place sur le contour, et là où sa couleur est lue, un peu à l'extérieur.
struct Releve {
    bord: [f64; 2],
    lu: Direction,
}

/// Un point intérieur, et le poids de chaque point du pourtour dans ce qu'on y attend.
struct Temoin {
    lu: Direction,
    poids: Vec<f32>,
}

/// Le contour d'un tampon dans le plan tangent à sa direction moyenne.
struct Trace {
    plan: Plan,
    cap: f64,
    contour: Vec<[f64; 2]>,
    triangles: Vec<[usize; 3]>,
    /// Plus grande dimension du contour, dans le plan.
    taille: f64,
}

/// La direction, dans le repère de la photo de cap `cap`, d'un vecteur (droite, haut, devant).
fn direction_de([x, y, z]: Vecteur, cap: f64) -> Direction {
    Direction {
        cap: (cap + x.atan2(z).to_degrees()).rem_euclid(360.0),
        elevation: y.atan2(x.hypot(z)).to_degrees(),
    }
}

fn entre(a: [f64; 2], b: [f64; 2], part: f64) -> [f64; 2] {
    [a[0] + (b[0] - a[0]) * part, a[1] + (b[1] - a[1]) * part]
}

fn longueur(a: [f64; 2], b: [f64; 2]) -> f64 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

/// Poids de Shepard (inverse du carré de la distance) des points du pourtour vus de `p`, de somme 1.
fn poids(releves: &[Releve], p: [f64; 2]) -> Vec<f32> {
    let bruts: Vec<f64> = releves
        .iter()
        .map(|r| 1.0 / (longueur(r.bord, p).powi(2) + 1e-14))
        .collect();
    let somme: f64 = bruts.iter().sum();
    bruts.iter().map(|w| (w / somme) as f32).collect()
}

/// Moyenne des couleurs connues, pondérée.
fn ponderee(couleurs: &[Option<[f32; 3]>], poids: &[f32]) -> [f32; 3] {
    let mut somme = [0.0; 3];
    let mut total = 0.0;
    for (couleur, &w) in couleurs.iter().zip(poids) {
        if let Some(couleur) = couleur {
            somme = std::array::from_fn(|i| somme[i] + w * couleur[i]);
            total += w;
        }
    }
    somme.map(|s| if total > 0.0 { s / total } else { 0.0 })
}

/// Les couleurs connues, chacune moyennée avec ses voisines le long du pourtour.
fn lisser(couleurs: &[Option<[f32; 3]>]) -> Vec<Option<[f32; 3]>> {
    let n = couleurs.len();
    (0..n)
        .map(|k| {
            couleurs[k]?;
            let fenetre: Vec<_> = (0..=2 * LISSAGE)
                .map(|j| couleurs[(k + n + j - LISSAGE) % n])
                .collect();
            Some(ponderee(&fenetre, &[1.0; 2 * LISSAGE + 1]))
        })
        .collect()
}

fn ecart_carre(a: [f32; 3], b: [f32; 3]) -> f64 {
    (0..3).map(|i| f64::from(a[i] - b[i]).powi(2)).sum()
}

impl Trace {
    /// `None` : moins de trois points, contour sans surface ou trop large.
    fn nouveau(points: &[Direction], cap: f64) -> Option<Self> {
        let plan = Plan::nouveau(points, cap)?;
        let contour = contour_oriente(&plan.points);
        if contour.len() < 3 || aire(&contour) < 1e-8 {
            return None;
        }
        let triangles = trianguler(&contour);
        let etendue = |axe: usize| {
            let valeurs = contour.iter().map(|p| p[axe]);
            valeurs.clone().fold(f64::MIN, f64::max) - valeurs.fold(f64::MAX, f64::min)
        };
        let taille = etendue(0).max(etendue(1));
        (!triangles.is_empty()).then_some(Self {
            plan,
            cap,
            contour,
            triangles,
            taille,
        })
    }

    /// `v` : vecteur unitaire du repère de la photo.
    fn contient(&self, v: Vecteur) -> bool {
        self.plan.place(v).is_some_and(|p| self.couvre(p))
    }

    fn couvre(&self, p: [f64; 2]) -> bool {
        self.triangles
            .iter()
            .any(|t| dans_le_triangle(p, t.map(|i| self.contour[i])))
    }

    fn direction(&self, p: [f64; 2]) -> Direction {
        direction_de(self.plan.direction(p), self.cap)
    }

    /// Largeur (degrés de cap) du contour.
    fn largeur_en_cap(&self) -> f64 {
        etendue_en_cap(self.contour.iter().map(|&p| self.direction(p).cap)).unwrap_or(0.0)
    }

    /// Points régulièrement espacés le long du contour.
    fn pourtour(&self) -> Vec<Releve> {
        let n = self.contour.len();
        let cote = |i: usize| (self.contour[i], self.contour[(i + 1) % n]);
        let tour: f64 = (0..n).map(|i| longueur(cote(i).0, cote(i).1)).sum();
        let dehors = vers_le_dehors(&self.contour, MARGE_DU_POURTOUR.to_radians().tan());
        let pas = tour / POINTS_DU_POURTOUR as f64;
        let (mut i, mut avant) = (0, 0.0);
        (0..POINTS_DU_POURTOUR)
            .map(|k| {
                let s = (k as f64 + 0.5) * pas;
                while i + 1 < n && avant + longueur(cote(i).0, cote(i).1) < s {
                    avant += longueur(cote(i).0, cote(i).1);
                    i += 1;
                }
                let (a, b) = cote(i);
                let bord = entre(a, b, ((s - avant) / longueur(a, b)).clamp(0.0, 1.0));
                let lu = [bord[0] + dehors[i][0], bord[1] + dehors[i][1]];
                Releve {
                    bord,
                    lu: self.direction(lu),
                }
            })
            .collect()
    }

    /// Une grille de points dans le contour.
    fn temoins(&self, releves: &[Releve]) -> Vec<Temoin> {
        let bas: [f64; 2] =
            std::array::from_fn(|axe| self.contour.iter().map(|p| p[axe]).fold(f64::MAX, f64::min));
        let pas = self.taille / GRILLE as f64;
        let place = |i: usize, axe: usize| bas[axe] + (i as f64 + 0.5) * pas;
        (0..GRILLE * GRILLE)
            .map(|k| [place(k % GRILLE, 0), place(k / GRILLE, 1)])
            .filter(|&p| self.couvre(p))
            .map(|p| Temoin {
                lu: self.direction(p),
                poids: poids(releves, p),
            })
            .collect()
    }

    /// Le décalage dont le pourtour ressemble le plus à celui du contour, et dont l'intérieur ressemble le plus à son
    /// propre pourtour (un autre objet n'y est ainsi pas apporté).
    fn chercher(&self, releves: &[Releve], lire: &Lecture<'_>) -> Option<[f64; 2]> {
        let temoins = self.temoins(releves);
        let photo: Vec<_> = releves.iter().map(|r| lire(r.lu)).collect();
        let largeur = self.largeur_en_cap();
        let (premier, dernier, pas) = LARGEURS_ESSAYEES;
        let (haut, pas_haut) = ELEVATIONS_ESSAYEES;
        let rangs = ((dernier - premier) / pas).floor() as usize;
        let hauteurs = (2.0 * haut / pas_haut).round() as usize;
        let mut meilleur: Option<(f64, [f64; 2])> = None;
        for rang in 0..=rangs {
            let fois = premier + rang as f64 * pas;
            if fois * largeur > DECALAGE_CAP_MAX {
                break;
            }
            for cote in [-1.0, 1.0] {
                for h in 0..=hauteurs {
                    let elevation = -haut + h as f64 * pas_haut;
                    let decalage = [cote * fois * largeur, elevation];
                    let total = |ressemblance: f64| {
                        ressemblance + COUT_PAR_LARGEUR * fois + COUT_PAR_DEGRE * elevation.abs()
                    };
                    let battu = |ressemblance: f64| {
                        meilleur.is_some_and(|(moindre, _)| total(ressemblance) >= moindre)
                    };
                    if let Some(cout) = cout(releves, &temoins, &photo, decalage, lire, battu) {
                        meilleur = Some((total(cout), decalage));
                    }
                }
            }
        }
        meilleur.map(|(_, decalage)| decalage)
    }

    /// Les corrections aux points du pourtour : photo moins source, lissées et bornées.
    fn ecarts(
        releves: &[Releve],
        decalage: [f64; 2],
        lire: &Lecture<'_>,
    ) -> (Vec<Option<[f32; 3]>>, bool) {
        let mut source_genee = false;
        let bruts: Vec<Option<[f32; 3]>> = releves
            .iter()
            .map(|r| {
                let source = lire(decaler(r.lu, decalage));
                source_genee |= source.is_none();
                let (photo, source) = (lire(r.lu)?, source?);
                Some(std::array::from_fn(|i| photo[i] - source[i]))
            })
            .collect();
        let lisses = lisser(&bruts)
            .into_iter()
            .map(|ecart| ecart.map(|e| e.map(|c| c.clamp(-CORRECTION_MAX, CORRECTION_MAX))))
            .collect();
        (lisses, source_genee)
    }

    /// Parts par côté de chaque triangle : les mêmes pour tous, sans quoi des fentes s'ouvriraient entre eux.
    fn subdivisions(&self) -> usize {
        let plus_long = self
            .triangles
            .iter()
            .flat_map(|&[a, b, c]| [(a, b), (b, c), (c, a)])
            .map(|(a, b)| longueur(self.contour[a], self.contour[b]))
            .fold(0.0, f64::max);
        let parts = (plus_long / (self.taille / PARTS_DU_CONTOUR)).ceil() as usize;
        parts.clamp(1, SUBDIVISIONS_MAX)
    }

    fn sommet(
        &self,
        p: [f64; 2],
        opacite: f32,
        decalage: [f64; 2],
        correction: [f32; 3],
    ) -> SommetTampon {
        let ici = self.plan.direction(p);
        let norme = ici.iter().map(|x| x * x).sum::<f64>().sqrt();
        let source = decaler(direction_de(ici, self.cap), decalage);
        let [est, nord, haut] = direction(source.cap - self.cap, source.elevation);
        SommetTampon {
            direction: ici.map(|x| x as f32),
            source: [est, haut, nord].map(|x| (x * norme) as f32),
            correction,
            opacite,
        }
    }

    /// Les triangles subdivisés, et la frange fondue autour du contour.
    fn mailler(
        &self,
        releves: &[Releve],
        ecarts: &[Option<[f32; 3]>],
        decalage: [f64; 2],
    ) -> Tamponnage {
        let mut maillage = Tamponnage::default();
        let mut ajouter = |p: [f64; 2], bord: [f64; 2], opacite: f32| {
            let correction = ponderee(ecarts, &poids(releves, bord));
            maillage
                .sommets
                .push(self.sommet(p, opacite, decalage, correction));
            maillage.sommets.len() as u32 - 1
        };
        let n = self.subdivisions();
        let part = |k: usize| k as f64 / n as f64;
        let mut indices = Vec::new();
        for triangle in &self.triangles {
            let [a, b, c] = triangle.map(|i| self.contour[i]);
            // Rangée `i` : de `a`→`b` vers `a`→`c`
            let rangees: Vec<Vec<u32>> = (0..=n)
                .map(|i| {
                    let (de, a_) = (entre(a, b, part(i)), entre(a, c, part(i)));
                    (0..=i)
                        .map(|j| {
                            let p = entre(de, a_, if i == 0 { 0.0 } else { j as f64 / i as f64 });
                            ajouter(p, p, 1.0)
                        })
                        .collect()
                })
                .collect();
            for i in 0..n {
                let (haut, bas) = (&rangees[i], &rangees[i + 1]);
                for j in 0..=i {
                    indices.extend([haut[j], bas[j], bas[j + 1]]);
                    if j < i {
                        indices.extend([haut[j], bas[j + 1], haut[j + 1]]);
                    }
                }
            }
        }
        let dehors = vers_le_dehors(&self.contour, FRANGE.to_radians().tan());
        let plus = |p: [f64; 2], d: [f64; 2]| [p[0] + d[0], p[1] + d[1]];
        let cotes = self.contour.len();
        for i in 0..cotes {
            let (a, b) = (self.contour[i], self.contour[(i + 1) % cotes]);
            for k in 0..n {
                let (p, q) = (entre(a, b, part(k)), entre(a, b, part(k + 1)));
                let [p0, q0] = [p, q].map(|p| ajouter(p, p, 1.0));
                let [p1, q1] = [p, q].map(|p| ajouter(plus(p, dehors[i]), p, 0.0));
                indices.extend([p0, q0, q1, p0, q1, p1]);
            }
            // Le coin avec le côté suivant
            let coin = ajouter(b, b, 1.0);
            let avant = ajouter(plus(b, dehors[i]), b, 0.0);
            let apres = ajouter(plus(b, dehors[(i + 1) % cotes]), b, 0.0);
            indices.extend([coin, avant, apres]);
        }
        maillage.indices = indices;
        maillage
    }
}

/// Ressemblance d'un décalage, à minimiser ; `None` : une partie de sa source est inutilisable, ou `battu` le dit déjà
/// moins bon qu'un autre. Elle ne fait que croître au fil du calcul, qui s'arrête donc dès qu'elle est battue.
fn cout(
    releves: &[Releve],
    temoins: &[Temoin],
    photo: &[Option<[f32; 3]>],
    decalage: [f64; 2],
    lire: &Lecture<'_>,
    battu: impl Fn(f64) -> bool,
) -> Option<f64> {
    let source: Vec<Option<[f32; 3]>> = releves
        .iter()
        .map(|r| lire(decaler(r.lu, decalage)).map(Some))
        .collect::<Option<_>>()?;
    let ecarts: Vec<Option<[f32; 3]>> = photo
        .iter()
        .zip(&source)
        .map(|(a, b)| {
            let (a, b) = ((*a)?, (*b)?);
            Some(std::array::from_fn(|i| a[i] - b[i]))
        })
        .collect();
    // Lissés, le grain et les feuilles pèsent moins qu'un bord de route ou une cime mal raccordés
    let paires: Vec<f64> = lisser(&ecarts)
        .into_iter()
        .flatten()
        .map(|ecart| ecart_carre(ecart, [0.0; 3]))
        .collect();
    let du_pourtour = paires.iter().sum::<f64>() / paires.len().max(1) as f64;
    let mut dedans = 0.0;
    let ressemblance = |dedans: f64| du_pourtour + dedans / temoins.len().max(1) as f64;
    if battu(ressemblance(dedans)) {
        return None;
    }
    for temoin in temoins {
        let couleur = lire(decaler(temoin.lu, decalage))?;
        dedans += ecart_carre(couleur, ponderee(&source, &temoin.poids));
        if battu(ressemblance(dedans)) {
            return None;
        }
    }
    Some(ressemblance(dedans))
}

/// Les contours d'autres objets à ôter : un tampon ne doit ni les copier ni s'y raccorder.
pub struct Contours {
    traces: Vec<Trace>,
    cap: f64,
}

impl Contours {
    /// Sur la photo de cap `cap` (degrés) ; un contour incomplet ne compte pas.
    pub fn nouveaux<'a>(tampons: impl Iterator<Item = &'a Tampon>, cap: f64) -> Self {
        Self {
            traces: tampons
                .filter_map(|t| Trace::nouveau(&t.points, cap))
                .collect(),
            cap,
        }
    }

    pub fn contiennent(&self, d: Direction) -> bool {
        let v = dans_la_photo(d, self.cap);
        self.traces.iter().any(|trace| trace.contient(v))
    }
}

/// Le maillage d'un tampon sur la photo de cap `cap` (degrés), dont `lire` donne les couleurs. La visibilité du tampon
/// n'est pas regardée.
pub fn tamponner(tampon: &Tampon, cap: f64, lire: &Lecture<'_>) -> Tamponne {
    let Some(trace) = Trace::nouveau(&tampon.points, cap) else {
        return Tamponne::default();
    };
    let releves = trace.pourtour();
    let decalage = match tampon.source {
        SourceDuTampon::Auto => trace.chercher(&releves, lire),
        SourceDuTampon::Decalage { cap, elevation } => Some([cap, elevation]),
    };
    let Some(decalage) = decalage else {
        return Tamponne {
            sans_source: true,
            ..Tamponne::default()
        };
    };
    let (ecarts, source_genee) = Trace::ecarts(&releves, decalage, lire);
    Tamponne {
        maillage: trace.mailler(&releves, &ecarts, decalage),
        decalage: Some(decalage),
        sans_source: false,
        source_genee,
    }
}

#[cfg(test)]
mod essais;
