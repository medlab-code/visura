// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Effacement d'une ancienne ligne : chaque point de la bande qui la couvre est remplacé par l'enrobé pris à la même
//! abscisse, à un décalage voisin `c` (même distance, donc même grain et même flou), avec une correction de couleur
//! additive. Près du véhicule, où la source serait sous lui, elle est prise plus loin le long de la ligne. Le long de
//! la ligne, `c` est constant par tronçons ; deux tronçons se recouvrent, le second apparaissant en fondu sur le
//! premier, sans jamais faire glisser `c` à travers l'ancienne ligne.

use serde::{Deserialize, Serialize};

use crate::hauteur::Direction;
use crate::points::Vecteur;
use crate::repere::PointLocal;
use crate::simulation::courbe::Courbe;
use crate::simulation::peinture::{marge_en_long, marge_en_travers, opacite_du_sol, stations};
use crate::simulation::reference::{EcartAuBord, Reference, points_au_sol};
use crate::simulation::sol::SolSimulation;

/// Largeur effacée (m) au départ : choix de Visura, une ligne de 3u et sa bavure.
pub const LARGEUR_EFFACEE: f64 = 0.30;
/// Demi-largeur effective au moins, en part de la distance : choix de Visura, quelques texels de l'image SD.
const DEMI_MIN_PAR_M: f64 = 0.0023;
/// Largeur (m) du bord fondu au-delà de la demi-largeur (`effacement.wgsl`) : choix de Visura.
const FONDU: f64 = 0.06;
/// Ce dont la bande dépasse les points extrêmes (m) : choix de Visura.
const DEPASSEMENT: f64 = 0.3;
/// Ce dont la bande s'allonge encore à chaque bout (m) quand la peinture y est cherchée : un bout de trait au-delà du
/// dernier clic ne reste pas, et la recherche de peinture épargne l'enrobé. Choix de Visura.
const PROLONGEMENT: f64 = 1.0;
/// Pas (m) des stations et des relevés de couleur : choix de Visura.
const PAS: f64 = 0.25;
/// Décalages (m) essayés d'eux-mêmes, de chaque côté : choix de Visura.
const CANDIDATS: [f64; 4] = [0.55, 0.85, 1.15, 1.45];
const NOMBRE_DE_CANDIDATS: usize = 2 * CANDIDATS.len();
/// Texels de l'image SD qui séparent la source de l'ancienne ligne : choix de Visura, son flou.
const TEXELS_D_ECART: f64 = 2.5;
/// Incertitude (m) d'un clic au bord : choix de Visura. La source peut en sortir d'autant, une couleur de référence
/// s'en écarte d'autant.
const TOLERANCE_DU_BORD: f64 = 0.10;
/// Écart de luminance en travers de la source qui ne compte pas : choix de Visura, le grain de l'enrobé.
const GRAIN: f32 = 0.04;
/// Poids de l'écart de teinte entre la source et les flancs de l'ancienne ligne : choix de Visura.
const POIDS_DE_LA_TEINTE: f64 = 0.5;
/// Note ajoutée par rang d'éloignement d'un candidat : choix de Visura, le plus proche à qualité égale.
const COUT_PAR_RANG: f64 = 0.03;
/// Longueur (m) sur laquelle la note est lissée : choix de Visura.
const LISSAGE_DE_LA_NOTE: f64 = 3.0;
/// Note d'une source que la photo ne montre pas, sous le véhicule : choix de Visura, permise faute de mieux, car
/// « Véhicule masqué » y reconstitue le sol.
const NOTE_SOUS_LE_VEHICULE: f64 = 0.2;
/// Distance (m) au plus dont la source avance le long de la ligne pour sortir du véhicule : choix de Visura, au-delà le
/// grain et le flou de l'enrobé copié ne ressemblent plus.
const AVANCE_MAX: f64 = 10.0;
/// Coût d'un changement de décalage, en notes de station : choix de Visura, des tronçons de plusieurs mètres.
const COUT_DU_CHANGEMENT: f64 = 0.6;
/// Recouvrement (m) de deux tronçons : choix de Visura.
const RECOUVREMENT: f64 = 1.0;
/// Fenêtre (m) du filtre médian et écart type (m) du lissage de la correction de couleur : choix de Visura.
const FENETRE_MEDIANE: f64 = 1.75;
const ECART_TYPE_DU_LISSAGE: f64 = 0.6;
/// Correction de couleur la plus forte (0 à 1) : choix de Visura, au-delà la source est mauvaise.
const CORRECTION_MAX: f32 = 0.07;
/// Décalage imposé le plus grand (m) : choix de Visura.
pub const DECALAGE_IMPOSE_MAX: f64 = 3.0;

/// D'où vient l'enrobé copié.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Copie {
    /// La peinture est rebouchée d'après les alentours (`simulation::rebouchage`). Sans image, ou si le calcul
    /// échoue, le décalage est choisi tronçon par tronçon.
    #[default]
    Auto,
    /// Décalage imposé (m), positif à droite.
    Decalage(f64),
}

/// Une ancienne ligne à effacer, propre à une photo.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Effacement {
    /// Cliqués le long de la ligne, dans n'importe quel ordre ; au moins deux pour compter.
    pub points: Vec<Direction>,
    /// Largeur effacée (m).
    pub largeur: f64,
    pub copie: Copie,
    /// Reboucher toute la bande, et non la seule peinture trouvée : pour une peinture trop usée pour l'être.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub toute_la_bande: bool,
    pub visible: bool,
}

impl Default for Effacement {
    fn default() -> Self {
        Self {
            points: Vec::new(),
            largeur: LARGEUR_EFFACEE,
            copie: Copie::Auto,
            toute_la_bande: false,
            visible: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SommetEfface {
    /// Du point à couvrir, depuis la caméra, repère de la photo, non normalisée.
    pub direction: [f32; 3],
    /// Du point copié, de même.
    pub source: [f32; 3],
    /// En travers depuis l'axe effacé (m).
    pub e: f32,
    /// Demi-largeur effective (m), avant le bord fondu.
    pub demi_largeur: f32,
    /// Ajoutée à la couleur copiée (0 à 1).
    pub correction: [f32; 3],
    pub opacite: f32,
}

/// Triangles à dessiner, dans l'ordre : un tronçon se dessine après celui qu'il recouvre.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gomme {
    pub sommets: Vec<SommetEfface>,
    pub indices: Vec<u32>,
}

impl Gomme {
    pub fn ajouter(&mut self, autre: &Gomme) {
        let premier = self.sommets.len() as u32;
        self.sommets.extend_from_slice(&autre.sommets);
        self.indices
            .extend(autre.indices.iter().map(|i| premier + i));
    }
}

/// Une station d'un tronçon.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StationEffacee {
    /// Le long de la ligne effacée (m).
    pub abscisse: f64,
    /// Décalage (m) de la source, positif à droite.
    pub decalage: f64,
    /// Ce dont la source avance le long de la ligne (m), pour sortir du véhicule.
    pub avance: f64,
    pub correction: [f32; 3],
    pub opacite: f64,
}

/// Ce qu'un effacement donne à voir et à dire.
#[derive(Clone, Debug, Default)]
pub struct Compte {
    /// Les tronçons, chacun d'un seul décalage.
    pub troncons: Vec<Vec<StationEffacee>>,
    /// Les deux bords de la bande effacée.
    pub bords: Vec<Vec<PointLocal>>,
    /// Les directions de [`Compte::bords`], pour les dessiner.
    pub bords_vus: Vec<Vec<Option<Direction>>>,
    /// Les deux bords de la zone copiée de chaque tronçon.
    pub copie: Vec<Vec<PointLocal>>,
    /// Une partie au moins n'a rien à copier.
    pub sans_source: bool,
    /// Clics dans le ciel, ignorés.
    pub hors_du_sol: usize,
    /// Clics lointains : la bande rebouchée se prolonge dans l'image jusqu'à eux.
    pub lointains: Vec<Direction>,
}

/// Couleur (0 à 1) de la photo en un point du sol ; `None` s'il est invisible ou sous le véhicule.
pub type Lire<'a> = dyn Fn(PointLocal) -> Option<[f32; 3]> + 'a;

/// Ce dont un effacement a besoin autour de lui.
pub struct Terrain<'a> {
    pub sol: &'a SolSimulation,
    /// Le bord de chaussée.
    pub reference: &'a Reference,
    /// L'écart du bord opposé cliqué à [`Terrain::reference`].
    pub ecart: Option<&'a EcartAuBord>,
    pub distance_fiable: f64,
    /// Angle (radians) d'un texel de l'image SD.
    pub texel: f64,
    pub lire: &'a Lire<'a>,
}

/// La ligne à effacer posée au sol, et la chaussée autour d'elle.
struct Chantier<'a> {
    terrain: &'a Terrain<'a>,
    ligne: Courbe,
    largeur: f64,
    ecart: Option<&'a EcartAuBord>,
    /// Côté de la chaussée par rapport à la référence : −1 à gauche, +1 à droite.
    cote: f64,
}

fn luminance([r, v, b]: [f32; 3]) -> f32 {
    0.2126 * r + 0.7152 * v + 0.0722 * b
}

fn moyenne(couleurs: &[[f32; 3]]) -> Option<[f32; 3]> {
    let n = couleurs.len() as f32;
    (!couleurs.is_empty())
        .then(|| std::array::from_fn(|i| couleurs.iter().map(|c| c[i]).sum::<f32>() / n))
}

fn mediane(mut valeurs: Vec<f32>) -> f32 {
    valeurs.sort_by(f32::total_cmp);
    let milieu = valeurs.len() / 2;
    if valeurs.len().is_multiple_of(2) {
        (valeurs[milieu - 1] + valeurs[milieu]) / 2.0
    } else {
        valeurs[milieu]
    }
}

/// Signe et rang d'éloignement du candidat `j`.
fn candidat(j: usize) -> (f64, usize) {
    let signe = if j.is_multiple_of(2) { 1.0 } else { -1.0 };
    (signe, j / 2)
}

impl<'a> Chantier<'a> {
    fn nouveau(terrain: &'a Terrain<'a>, effacement: &Effacement, ligne: Courbe) -> Self {
        let courbe = terrain.reference.courbe();
        let (_, camera) = courbe.projeter(PointLocal {
            est: 0.0,
            nord: 0.0,
        });
        Self {
            terrain,
            ligne,
            largeur: effacement.largeur,
            ecart: terrain.ecart,
            cote: if camera < 0.0 { -1.0 } else { 1.0 },
        }
    }

    fn distance(&self, s: f64) -> f64 {
        let p = self.ligne.point(s, 0.0);
        p.est.hypot(p.nord)
    }

    /// Allongement (m) au-delà de l'abscisse `bout`, dans le sens `sens`, sans passer la distance fiable.
    fn prolongement(&self, bout: f64, sens: f64) -> f64 {
        (1..=(PROLONGEMENT / PAS).round() as usize)
            .map(|k| k as f64 * PAS)
            .take_while(|&d| self.distance(bout + sens * d) <= self.terrain.distance_fiable)
            .last()
            .unwrap_or(0.0)
    }

    fn demi(&self, s: f64) -> f64 {
        (self.largeur / 2.0).max(DEMI_MIN_PAR_M * self.distance(s))
    }

    /// Flou (m) de l'image SD qui sépare la source de l'ancienne ligne.
    fn flou(&self, s: f64) -> f64 {
        TEXELS_D_ECART * self.terrain.texel * self.distance(s)
    }

    /// Distance (m) de l'axe aux flancs de l'ancienne ligne.
    fn aux_flancs(&self, s: f64) -> f64 {
        self.demi(s) + FONDU + self.flou(s)
    }

    /// Décalage le plus petit (m) pour que la source ne touche jamais l'ancienne ligne.
    fn decalage_min(&self, s: f64) -> f64 {
        2.0 * self.demi(s) + FONDU + self.flou(s)
    }

    fn decalage_du_candidat(&self, j: usize, s: f64) -> f64 {
        let (signe, rang) = candidat(j);
        signe * CANDIDATS[rang].max(self.decalage_min(s))
    }

    fn decalage_impose(&self, c: f64, s: f64) -> f64 {
        let signe = if c < 0.0 { -1.0 } else { 1.0 };
        signe * c.abs().max(self.decalage_min(s)).min(DECALAGE_IMPOSE_MAX)
    }

    /// Le point est sur la chaussée, `retrait` m au moins en deçà de la référence, et du bord opposé s'il est connu là.
    fn sur_la_chaussee(&self, p: PointLocal, retrait: f64) -> bool {
        let (s, decalage) = self.terrain.reference.courbe().projeter(p);
        let vers_le_large = self.cote * decalage;
        let oppose = self.ecart.as_ref().and_then(|ecart| ecart.a(s));
        vers_le_large >= retrait && oppose.is_none_or(|o| vers_le_large <= self.cote * o - retrait)
    }

    fn lire(&self, s: f64, decalage: f64) -> Option<[f32; 3]> {
        (self.terrain.lire)(self.ligne.point(s, decalage))
    }

    /// Les flancs, à l'axe puis décalés de `c` et avancés de `avance`, des côtés où les deux se lisent sur la chaussée,
    /// assez loin du bord pour que le flou de l'image n'y mêle pas l'herbe.
    fn flancs(&self, s: f64, c: f64, avance: f64) -> Vec<([f32; 3], [f32; 3])> {
        let f = self.aux_flancs(s);
        let retrait = TOLERANCE_DU_BORD + self.flou(s);
        [-f, f]
            .into_iter()
            .filter(|&d| {
                [(s, d), (s + avance, d + c)]
                    .into_iter()
                    .all(|(s, d)| self.sur_la_chaussee(self.ligne.point(s, d), retrait))
            })
            .filter_map(|d| Some((self.lire(s, d)?, self.lire(s + avance, d + c)?)))
            .collect()
    }

    /// Note de la source à `c` m de la station (plus petite : meilleure) ; `None` si elle sort de la chaussée.
    fn note(&self, s: f64, c: f64, rang: usize) -> Option<f64> {
        let demi = self.demi(s);
        let places = [-1.0, -0.5, 0.0, 0.5, 1.0].map(|part| c + part * demi);
        if !places
            .iter()
            .all(|&d| self.sur_la_chaussee(self.ligne.point(s, d), -TOLERANCE_DU_BORD))
        {
            return None;
        }
        let eloignement = COUT_PAR_RANG * rang as f64;
        let Some(source) = places
            .iter()
            .map(|&d| self.lire(s, d))
            .collect::<Option<Vec<_>>>()
        else {
            return Some(NOTE_SOUS_LE_VEHICULE + eloignement);
        };
        let luminances: Vec<f32> = source.iter().map(|&x| luminance(x)).collect();
        let centre = mediane(luminances.clone());
        let heurts: f32 = luminances
            .iter()
            .map(|l| ((l - centre).abs() - GRAIN).max(0.0))
            .sum();
        let autour: Vec<[f32; 3]> = self.flancs(s, c, 0.0).iter().map(|f| f.0).collect();
        let teinte = moyenne(&autour)
            .zip(moyenne(&source))
            .map_or(0.0, |(a, b)| {
                (0..3).map(|i| (a[i] - b[i]).abs()).sum::<f32>() / 3.0
            });
        Some(f64::from(heurts) + POIDS_DE_LA_TEINTE * f64::from(teinte) + eloignement)
    }

    /// Le candidat de chaque station, par programmation dynamique ; `None` là où aucun n'est permis.
    fn choisir(&self, abscisses: &[f64]) -> Vec<Option<usize>> {
        let brutes: Vec<[Option<f64>; NOMBRE_DE_CANDIDATS]> = abscisses
            .iter()
            .map(|&s| {
                std::array::from_fn(|j| {
                    self.note(s, self.decalage_du_candidat(j, s), candidat(j).1)
                })
            })
            .collect();
        let lissees = lisser_les_notes(&brutes);
        let mut choix = vec![None; abscisses.len()];
        let mut debut = 0;
        while debut < lissees.len() {
            let fin = lissees[debut..]
                .iter()
                .position(|notes| notes.iter().all(Option::is_none))
                .map_or(lissees.len(), |n| debut + n);
            if fin > debut {
                for (place, j) in choix[debut..fin]
                    .iter_mut()
                    .zip(chemin(&lissees[debut..fin]))
                {
                    *place = Some(j);
                }
            }
            debut = fin + 1;
        }
        choix
    }

    /// La correction de couleur de chaque station d'un tronçon : écart entre les flancs de l'ancienne ligne et ceux de
    /// la source, filtré et lissé.
    fn corrections(&self, abscisses: &[f64], decalages: &[f64], avance: f64) -> Vec<[f32; 3]> {
        let brutes: Vec<Option<[f32; 3]>> = abscisses
            .iter()
            .zip(decalages)
            .map(|(&s, &c)| {
                let flancs = self.flancs(s, c, avance);
                let ici: Vec<_> = flancs.iter().map(|f| f.0).collect();
                let la_bas: Vec<_> = flancs.iter().map(|f| f.1).collect();
                let (a, b) = moyenne(&ici).zip(moyenne(&la_bas))?;
                Some(std::array::from_fn(|i| a[i] - b[i]))
            })
            .collect();
        lisser_la_correction(&brutes)
    }

    /// Les stations du tronçon qui va de la station `de` à la station `a` (comprises).
    fn troncon(
        &self,
        abscisses: &[f64],
        (de, a): (usize, usize),
        decalage: impl Fn(f64) -> f64,
        avance: f64,
    ) -> Vec<StationEffacee> {
        let abscisses = &abscisses[de..=a];
        let decalages: Vec<f64> = abscisses.iter().map(|&s| decalage(s)).collect();
        let corrections = self.corrections(abscisses, &decalages, avance);
        abscisses
            .iter()
            .zip(decalages)
            .zip(corrections)
            .map(|((&abscisse, decalage), correction)| StationEffacee {
                abscisse,
                decalage,
                avance,
                correction,
                opacite: self.opacite(abscisse, decalage),
            })
            .collect()
    }

    /// Nulle où une crête cache le point ou sa source, fondue au-delà de la distance fiable. Le véhicule, lui, se coupe
    /// au dessin (`effacement.wgsl`) : masqué, il ne cache plus rien.
    fn opacite(&self, s: f64, c: f64) -> f64 {
        [0.0, c]
            .map(|decalage| {
                let point = self.ligne.point(s, decalage);
                opacite_du_sol(self.terrain.sol, self.terrain.distance_fiable, point)
            })
            .into_iter()
            .fold(1.0, f64::min)
    }

    /// Toute la largeur de la source à `c` m se lit : ni crête, ni véhicule.
    fn source_lisible(&self, s: f64, c: f64) -> bool {
        let demi = self.demi(s) + FONDU;
        [-demi, 0.0, demi]
            .into_iter()
            .all(|e| self.lire(s, c + e).is_some())
    }

    /// Ce dont la source de chaque station avance : nul où elle se lit ; sinon la longueur de toute la partie cachée,
    /// pour copier d'un seul tenant l'enrobé qui la suit.
    fn avances(
        &self,
        abscisses: &[f64],
        choix: &[Option<usize>],
        decalage: impl Fn(usize, f64) -> f64,
    ) -> Vec<f64> {
        let cachee = |k: usize| {
            choix[k].is_some_and(|j| !self.source_lisible(abscisses[k], decalage(j, abscisses[k])))
        };
        let mut avances = vec![0.0; choix.len()];
        let mut de = 0;
        while de < choix.len() {
            let mut a = de;
            while a < choix.len() && cachee(a) {
                a += 1;
            }
            if a > de && a < choix.len() {
                let avance = abscisses[a] - abscisses[de];
                if avance <= AVANCE_MAX {
                    avances[de..a].fill(avance);
                }
            }
            de = a + 1;
        }
        avances
    }

    /// Les tronçons le long de la ligne ; deux voisins se recouvrent, le second en fondu.
    fn troncons(&self, abscisses: &[f64], copie: Copie) -> (Vec<Vec<StationEffacee>>, bool) {
        let choix: Vec<Option<usize>> = match copie {
            Copie::Auto => self.choisir(abscisses),
            Copie::Decalage(_) => vec![Some(0); abscisses.len()],
        };
        let sans_source = choix.iter().any(Option::is_none);
        let decalage_en = |j: usize, s: f64| match copie {
            Copie::Auto => self.decalage_du_candidat(j, s),
            Copie::Decalage(c) => self.decalage_impose(c, s),
        };
        let avances = self.avances(abscisses, &choix, decalage_en);
        let recouvrement = (RECOUVREMENT / PAS).round() as usize;
        // Le recouvrement est du côté où la source se lit : du côté caché, elle montrerait le véhicule
        let avant_la_limite = |k: usize| {
            if avances[k - 1] == 0.0 && avances[k] > 0.0 {
                recouvrement
            } else {
                0
            }
        };
        let mut troncons = Vec::new();
        let mut de = 0;
        while de < choix.len() {
            let mut a = de;
            while a + 1 < choix.len() && choix[a + 1] == choix[de] && avances[a + 1] == avances[de]
            {
                a += 1;
            }
            if let Some(j) = choix[de] {
                let suit = de > 0 && choix[de - 1].is_some();
                let precede = choix.get(a + 1).is_some_and(Option::is_some);
                let premier = if suit {
                    de.saturating_sub(avant_la_limite(de))
                } else {
                    de
                };
                let dernier = if precede {
                    (a + recouvrement - avant_la_limite(a + 1)).min(choix.len() - 1)
                } else {
                    a
                };
                let mut stations = self.troncon(
                    abscisses,
                    (premier, dernier),
                    |s| decalage_en(j, s),
                    avances[de],
                );
                if suit {
                    for (k, station) in stations.iter_mut().take(recouvrement).enumerate() {
                        station.opacite *= k as f64 / recouvrement as f64;
                    }
                }
                troncons.push(stations);
            }
            de = a + 1;
        }
        (troncons, sans_source)
    }

    fn sommet(&self, station: &StationEffacee, e: f64, vers: &Vers<'_>) -> SommetEfface {
        let direction = |s, decalage| vers(self.ligne.point(s, decalage)).map(|x| x as f32);
        SommetEfface {
            direction: direction(station.abscisse, e),
            source: direction(station.abscisse + station.avance, e + station.decalage),
            e: e as f32,
            demi_largeur: self.demi(station.abscisse) as f32,
            correction: station.correction,
            opacite: station.opacite as f32,
        }
    }

    /// Ajoute au maillage le ruban d'un tronçon.
    fn mailler(&self, troncon: &[StationEffacee], vers: &Vers<'_>, gomme: &mut Gomme) {
        let premier = gomme.sommets.len() as u32;
        for station in troncon {
            let s = station.abscisse;
            let demi = self.demi(s) + FONDU + marge_en_travers(self.distance(s));
            for e in [-demi, demi] {
                gomme.sommets.push(self.sommet(station, e, vers));
            }
        }
        for rang in 0..troncon.len().saturating_sub(1) as u32 {
            let a = premier + 2 * rang;
            gomme
                .indices
                .extend_from_slice(&[a, a + 1, a + 2, a + 1, a + 3, a + 2]);
        }
    }

    fn bord(&self, abscisses: &[f64], decalage: impl Fn(f64) -> f64) -> Vec<PointLocal> {
        abscisses
            .iter()
            .map(|&s| self.ligne.point(s, decalage(s)))
            .collect()
    }
}

type Vers<'a> = dyn Fn(PointLocal) -> Vecteur + 'a;

/// Moyenne de chaque note sur [`LISSAGE_DE_LA_NOTE`], là où le candidat est permis.
fn lisser_les_notes(
    brutes: &[[Option<f64>; NOMBRE_DE_CANDIDATS]],
) -> Vec<[Option<f64>; NOMBRE_DE_CANDIDATS]> {
    let demi = (LISSAGE_DE_LA_NOTE / 2.0 / PAS).round() as usize;
    (0..brutes.len())
        .map(|k| {
            let fenetre = &brutes[k.saturating_sub(demi)..(k + demi + 1).min(brutes.len())];
            std::array::from_fn(|j| {
                brutes[k][j]?;
                let notes: Vec<f64> = fenetre.iter().filter_map(|n| n[j]).collect();
                Some(notes.iter().sum::<f64>() / notes.len() as f64)
            })
        })
        .collect()
}

/// Le chemin de moindre coût à travers des stations qui ont toutes un candidat permis.
fn chemin(notes: &[[Option<f64>; NOMBRE_DE_CANDIDATS]]) -> Vec<usize> {
    let note = |k: usize, j: usize| notes[k][j].unwrap_or(f64::INFINITY);
    let mut couts: [f64; NOMBRE_DE_CANDIDATS] = std::array::from_fn(|j| note(0, j));
    let mut venues: Vec<[usize; NOMBRE_DE_CANDIDATS]> = Vec::with_capacity(notes.len());
    let moindre = |couts: &[f64; NOMBRE_DE_CANDIDATS]| {
        (0..NOMBRE_DE_CANDIDATS)
            .min_by(|&a, &b| couts[a].total_cmp(&couts[b]))
            .unwrap_or(0)
    };
    for k in 1..notes.len() {
        let meilleur = moindre(&couts);
        let venue: [usize; NOMBRE_DE_CANDIDATS] = std::array::from_fn(|j| {
            if couts[j] <= couts[meilleur] + COUT_DU_CHANGEMENT {
                j
            } else {
                meilleur
            }
        });
        couts = std::array::from_fn(|j| {
            let change = if venue[j] == j {
                0.0
            } else {
                COUT_DU_CHANGEMENT
            };
            couts[venue[j]] + change + note(k, j)
        });
        venues.push(venue);
    }
    let mut j = moindre(&couts);
    let mut chemin = vec![j; notes.len()];
    for k in (1..notes.len()).rev() {
        j = venues[k - 1][j];
        chemin[k - 1] = j;
    }
    chemin
}

/// Filtre médian puis lissage gaussien, canal par canal, et bornes ; une station loin de tout relevé prend le plus proche.
fn lisser_la_correction(brutes: &[Option<[f32; 3]>]) -> Vec<[f32; 3]> {
    let autour = |k: usize, demi: usize| k.saturating_sub(demi)..(k + demi + 1).min(brutes.len());
    let demi_mediane = (FENETRE_MEDIANE / 2.0 / PAS) as usize;
    let medianes: Vec<Option<[f32; 3]>> = (0..brutes.len())
        .map(|k| {
            let voisines: Vec<[f32; 3]> =
                autour(k, demi_mediane).filter_map(|i| brutes[i]).collect();
            (!voisines.is_empty()).then(|| {
                std::array::from_fn(|canal| mediane(voisines.iter().map(|c| c[canal]).collect()))
            })
        })
        .collect();
    let medianes: Vec<Option<[f32; 3]>> = (0..brutes.len())
        .map(|k| {
            (0..brutes.len())
                .filter(|&i| medianes[i].is_some())
                .min_by_key(|&i| i.abs_diff(k))
                .and_then(|i| medianes[i])
        })
        .collect();
    let sigma = ECART_TYPE_DU_LISSAGE / PAS;
    let demi = (3.0 * sigma).ceil() as usize;
    (0..brutes.len())
        .map(|k| {
            let (mut somme, mut poids) = ([0.0_f64; 3], 0.0);
            for i in autour(k, demi) {
                let Some(valeur) = medianes[i] else {
                    continue;
                };
                let w = (-0.5 * ((i as f64 - k as f64) / sigma).powi(2)).exp();
                poids += w;
                for (total, v) in somme.iter_mut().zip(valeur) {
                    *total += w * f64::from(v);
                }
            }
            somme.map(|total| {
                let valeur = if poids > 0.0 { total / poids } else { 0.0 };
                (valeur as f32).clamp(-CORRECTION_MAX, CORRECTION_MAX)
            })
        })
        .collect()
}

/// Les stations de la ligne, de l'abscisse `de` à l'abscisse `a`.
fn abscisses(de: f64, a: f64) -> Vec<f64> {
    let intervalles = ((a - de) / PAS).ceil() as usize;
    stations(de, a, intervalles + 1).collect()
}

/// Ajoute aux bouts de la bande une station transparente, à la marge en long.
fn fondre_les_bouts(
    chantier: &Chantier<'_>,
    troncons: &mut [Vec<StationEffacee>],
    (de, a): (f64, f64),
) {
    let bout = |station: &StationEffacee, vers: f64| {
        let s = station.abscisse;
        StationEffacee {
            abscisse: s + vers * marge_en_long(chantier.distance(s)),
            opacite: 0.0,
            ..*station
        }
    };
    let proche = |a: f64, b: f64| (a - b).abs() < 1e-6;
    for troncon in troncons {
        if let Some(premiere) = troncon.first().copied()
            && proche(premiere.abscisse, de)
        {
            troncon.insert(0, bout(&premiere, -1.0));
        }
        if let Some(derniere) = troncon.last().copied()
            && proche(derniere.abscisse, a)
        {
            troncon.push(bout(&derniere, 1.0));
        }
    }
}

/// Calcule `effacement` sur ce terrain ; ses triangles s'ajoutent à `gomme` s'il est visible.
pub fn effacer(terrain: &Terrain<'_>, effacement: &Effacement, gomme: &mut Gomme) -> Compte {
    let au_sol = points_au_sol(terrain.sol, &effacement.points);
    let ligne = Reference::nouvelle(&au_sol.points, terrain.sol.pose().cap)
        .and_then(|ligne| au_sol.couper_la_reference(ligne));
    let (lointains, hors_du_sol) = (au_sol.lointains, au_sol.ignores);
    let Some(ligne) = ligne else {
        return Compte {
            lointains,
            hors_du_sol,
            ..Compte::default()
        };
    };
    let chantier = Chantier::nouveau(terrain, effacement, ligne.courbe().clone());
    let longueur = chantier.ligne.longueur();
    let (mut de, mut a) = (-DEPASSEMENT, longueur + DEPASSEMENT);
    // Toute la bande ou un décalage imposé couvrent tout, sans chercher la peinture : rien n'est allongé
    if effacement.copie == Copie::Auto && !effacement.toute_la_bande {
        de -= chantier.prolongement(de, -1.0);
        a += chantier.prolongement(a, 1.0);
    }
    let abscisses = abscisses(de, a);
    let (mut troncons, sans_source) = chantier.troncons(&abscisses, effacement.copie);
    fondre_les_bouts(&chantier, &mut troncons, (de, a));
    if effacement.visible {
        let vers = terrain.sol.vers_la_photo();
        for troncon in &troncons {
            chantier.mailler(troncon, &vers, gomme);
        }
    }
    let demi = effacement.largeur / 2.0;
    let bords = [-1.0, 1.0]
        .map(|cote| chantier.bord(&abscisses, |s| cote * chantier.demi(s).max(demi)))
        .to_vec();
    let vus = |bord: &Vec<PointLocal>| -> Vec<Option<Direction>> {
        bord.iter()
            .map(|&p| terrain.sol.direction_du_point(p))
            .collect()
    };
    let bords_vus = bords.iter().map(vus).collect();
    let copie = troncons
        .iter()
        .flat_map(|troncon| {
            [-1.0, 1.0].map(|cote| {
                troncon
                    .iter()
                    .map(|st| {
                        let d = st.decalage + cote * chantier.demi(st.abscisse);
                        chantier.ligne.point(st.abscisse + st.avance, d)
                    })
                    .collect()
            })
        })
        .collect();
    Compte {
        troncons,
        bords,
        bords_vus,
        copie,
        sans_source,
        hors_du_sol,
        lointains,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::essais::{point, pose};

    const ENROBE: f32 = 0.4;
    /// Angle d'un texel d'une image de 2048 points de large.
    const TEXEL: f64 = std::f64::consts::TAU / 2048.0;

    fn gris(v: f32) -> Option<[f32; 3]> {
        Some([v; 3])
    }

    /// Enrobé avec une ligne blanche de 15 cm à `est` m, là où `fond` dit la couleur autour.
    fn avec_la_ligne(
        est: f64,
        fond: impl Fn(PointLocal) -> f32,
    ) -> impl Fn(PointLocal) -> Option<[f32; 3]> {
        move |p| {
            gris(if (p.est - est).abs() < 0.075 {
                0.9
            } else {
                fond(p)
            })
        }
    }

    /// Efface la ligne à `est` m, de 5 à 40 m devant ; le bord de chaussée est à 3 m à droite.
    fn effacer_a(est: f64, copie: Copie, lire: &Lire<'_>) -> (Compte, Gomme) {
        effacer_jusqu_a(60.0, est, copie, lire)
    }

    /// [`effacer_a`] avec cette distance fiable.
    fn effacer_jusqu_a(
        distance_fiable: f64,
        est: f64,
        copie: Copie,
        lire: &Lire<'_>,
    ) -> (Compte, Gomme) {
        let sol = SolSimulation::nouveau(pose(0.0, 0.0, 0.0, 2.0), None);
        let reference =
            Reference::nouvelle(&[point(3.0, -10.0), point(3.0, 80.0)], 0.0).expect("référence");
        let points =
            [40.0, 5.0].map(|nord| sol.direction_du_point(point(est, nord)).expect("direction"));
        let effacement = Effacement {
            points: points.to_vec(),
            copie,
            ..Effacement::default()
        };
        let terrain = Terrain {
            sol: &sol,
            reference: &reference,
            ecart: None,
            distance_fiable,
            texel: TEXEL,
            lire,
        };
        let mut gomme = Gomme::default();
        let compte = effacer(&terrain, &effacement, &mut gomme);
        (compte, gomme)
    }

    fn stations_de(compte: &Compte) -> impl Iterator<Item = &StationEffacee> {
        compte
            .troncons
            .iter()
            .flatten()
            .filter(|s| (0.0..35.0).contains(&s.abscisse))
    }

    /// La couleur rendue à l'axe d'une station : la source et la correction.
    fn rendue(est: f64, station: &StationEffacee, lire: &Lire<'_>) -> f32 {
        let p = point(
            est + station.decalage,
            5.0 + station.abscisse + station.avance,
        );
        lire(p).expect("lue")[0] + station.correction[0]
    }

    #[test]
    fn sur_un_enrobe_uni_la_ligne_rend_l_enrobe() {
        let lire = avec_la_ligne(0.0, |_| ENROBE);
        let (compte, gomme) = effacer_a(0.0, Copie::Auto, &lire);
        assert!(!compte.sans_source && !gomme.indices.is_empty());
        assert_eq!(compte.troncons.len(), 1);
        for s in stations_de(&compte) {
            assert!((rendue(0.0, s, &lire) - ENROBE).abs() < 0.005, "{s:?}");
            assert!(s.correction[0].abs() < 0.005 && s.opacite == 1.0, "{s:?}");
        }
        assert!(
            gomme
                .indices
                .iter()
                .all(|&i| (i as usize) < gomme.sommets.len())
        );
    }

    #[test]
    fn les_gommes_s_ajoutent() {
        let lire = avec_la_ligne(0.0, |_| ENROBE);
        let (_, seule) = effacer_a(0.0, Copie::Auto, &lire);
        let mut deux = seule.clone();
        deux.ajouter(&seule);
        let n = seule.sommets.len();
        assert_eq!(deux.sommets[n..], seule.sommets);
        let decales: Vec<u32> = seule.indices.iter().map(|i| i + n as u32).collect();
        assert_eq!(deux.indices[seule.indices.len()..], decales);
    }

    #[test]
    fn une_reprise_claire_d_un_cote_fait_choisir_l_autre() {
        let lire = avec_la_ligne(0.0, |p| if p.est > 0.3 { 0.55 } else { ENROBE });
        let (compte, _) = effacer_a(0.0, Copie::Auto, &lire);
        assert!(stations_de(&compte).all(|s| s.decalage < 0.0));
    }

    #[test]
    fn deux_reprises_alternees_font_plusieurs_troncons() {
        let lire = avec_la_ligne(0.0, |p| {
            let reprise = if p.nord < 22.0 {
                p.est > 0.6
            } else {
                p.est < -0.6
            };
            if reprise { 0.6 } else { ENROBE }
        });
        let (compte, _) = effacer_a(0.0, Copie::Auto, &lire);
        assert!(compte.troncons.len() >= 2, "{}", compte.troncons.len());
        for s in stations_de(&compte) {
            let nord = 5.0 + s.abscisse;
            if nord < 18.0 {
                assert!(s.decalage < 0.0, "{s:?}");
            } else if nord > 26.0 {
                assert!(s.decalage > 0.0, "{s:?}");
            }
        }
        // Le second tronçon apparaît en fondu
        assert_eq!(compte.troncons[1][0].opacite, 0.0);
    }

    #[test]
    fn pres_du_vehicule_la_source_avance_pour_en_sortir() {
        let enrobe = |p: PointLocal| ENROBE + 0.02 * p.est as f32;
        let dehors = avec_la_ligne(0.0, enrobe);
        let lire = |p: PointLocal| dehors(p).filter(|_| p.nord > 9.0);
        let (compte, _) = effacer_a(0.0, Copie::Auto, &lire);
        assert!(!compte.sans_source);
        for s in stations_de(&compte) {
            assert!((rendue(0.0, s, &lire) - ENROBE).abs() < 0.01, "{s:?}");
            assert!(s.abscisse > 4.0 || s.avance > 0.0, "{s:?}");
        }
    }

    #[test]
    fn l_herbe_du_bord_ne_teinte_pas_l_effacement() {
        // Le flou de l'image SD étale l'herbe sur 10 cm de chaussée
        let lire = avec_la_ligne(2.7, |p| if p.est > 2.9 { 0.1 } else { ENROBE });
        let (compte, _) = effacer_a(2.7, Copie::Auto, &lire);
        for s in stations_de(&compte) {
            assert!(s.correction[0].abs() < 0.005, "{s:?}");
        }
    }

    #[test]
    fn un_degrade_en_travers_est_corrige() {
        let lire = avec_la_ligne(0.0, |p| ENROBE + 0.02 * p.est as f32);
        let (compte, _) = effacer_a(0.0, Copie::Auto, &lire);
        for s in stations_de(&compte) {
            assert!((rendue(0.0, s, &lire) - ENROBE).abs() < 0.005, "{s:?}");
            assert!(s.correction[0].abs() > 0.005, "{s:?}");
        }
    }

    #[test]
    fn pres_du_bord_la_source_est_cote_chaussee() {
        let lire = avec_la_ligne(2.7, |_| ENROBE);
        let (compte, _) = effacer_a(2.7, Copie::Auto, &lire);
        assert!(!compte.sans_source);
        assert!(stations_de(&compte).all(|s| s.decalage < 0.0));
    }

    #[test]
    fn sans_candidat_rien_n_est_dessine_et_c_est_dit() {
        // À 2 m au-delà du bord : aucun candidat ne ramène sur la chaussée
        let (compte, gomme) = effacer_a(5.0, Copie::Auto, &|_| gris(ENROBE));
        assert!(compte.sans_source && compte.troncons.is_empty());
        assert!(gomme.indices.is_empty());
    }

    #[test]
    fn un_decalage_impose_reste_loin_de_la_ligne_et_borne() {
        let lire = avec_la_ligne(0.0, |_| ENROBE);
        for (impose, attendu) in [(-1.0, -1.0), (8.0, 3.0), (0.01, 0.36)] {
            let (compte, _) = effacer_a(0.0, Copie::Decalage(impose), &lire);
            let station = stations_de(&compte).next().expect("station");
            assert!(
                (station.decalage - attendu).abs() < 0.1,
                "{impose} : {}",
                station.decalage
            );
        }
    }

    #[test]
    fn la_bande_depasse_les_clics_d_un_metre_sauf_imposee_ou_entiere() {
        let lire = avec_la_ligne(0.0, |_| ENROBE);
        let bouts = |compte: &Compte| {
            let stations = compte.bords[0].iter().map(|p| p.nord);
            stations.fold((f64::MAX, f64::MIN), |(a, b), n| (a.min(n), b.max(n)))
        };
        // Clics à 5 et 40 m ; 0,3 m de dépassement, et 1 m de plus quand la peinture est cherchée
        let (debut, fin) = bouts(&effacer_a(0.0, Copie::Auto, &lire).0);
        assert!(
            (debut - 3.7).abs() < 0.01 && (fin - 41.3).abs() < 0.01,
            "{debut} {fin}"
        );
        let (debut, fin) = bouts(&effacer_a(0.0, Copie::Decalage(1.0), &lire).0);
        assert!(
            (debut - 4.7).abs() < 0.01 && (fin - 40.3).abs() < 0.01,
            "{debut} {fin}"
        );
        // Jamais au-delà de la distance fiable
        let (_, fin) = bouts(&effacer_jusqu_a(40.8, 0.0, Copie::Auto, &lire).0);
        assert!((40.3..=40.8).contains(&fin), "{fin}");
    }

    #[test]
    fn un_effacement_se_relit() {
        let effacement = Effacement {
            points: vec![Direction {
                cap: 3.0,
                elevation: -9.0,
            }],
            copie: Copie::Decalage(0.8),
            ..Effacement::default()
        };
        let texte = serde_json::to_string(&effacement).expect("écriture");
        assert_eq!(
            serde_json::from_str::<Effacement>(&texte).ok(),
            Some(effacement)
        );
    }
}
