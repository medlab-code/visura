// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Analyse fine du nuage LiDAR HD sur le travers de la photo : lignes blanches, nature du sol (enrobé,
//! herbe, gravillons), végétation, surface de l'eau et séparateur de chaussée.
//!
//! Porté de `web-measures` (`src/nuage.js`) : mêmes seuils, mêmes résultats. Le terrain (MNT) ne voit ni
//! la peinture ni la nature du sol ; l'intensité du retour laser, si : enrobé sombre, lignes blanches très
//! claires, herbe et béton clairs. Les points lus [`PointNuage`] viennent du lecteur (services) en
//! Lambert 93 ; l'analyse les décompose le long du travers (abscisses du graphique, négatives à gauche).
//! La lecture (dalles, plages HTTP) est ailleurs : ici, du calcul pur.

use std::collections::HashMap;

use crate::mediane::mediane_haute;

use super::{Cote, Origine, ParCote};

/// ± m en travers du travers, pour l'analyse (le MNT du calcul va au-delà).
pub const DEMI_ETENDUE: f64 = 32.0;
/// Marge de lecture autour de l'étendue, pour que les cases du bord soient complètes.
pub const MARGE_LECTURE: f64 = 2.0;
/// ± m le long de la route : la bande du travers de la photo.
pub const DEMI_BANDE: f64 = 1.0;
/// Côté d'une case d'intensité (m).
pub const CASE: f64 = 0.25;
/// ± m le long de la route où les tirets des lignes blanches sont cherchés (travers voisins).
pub const LE_LONG_TIRETS: f64 = 4.0;
/// Sol gardé pour les travers voisins : m le long de la route.
pub const SOL_LE_LONG: f64 = LE_LONG_TIRETS + DEMI_BANDE;
/// Travers voisins (m devant la photo) où les tirets sont cherchés : une ligne à tirets vue ailleurs
/// qu'au travers de la photo.
pub const TRAVERS_TIRETS: [f64; 5] = [-4.0, -2.0, 0.0, 2.0, 4.0];
/// Classes LAS gardées par le lecteur : sol (2), végétation basse, moyenne, haute (3 à 5), eau (9), pont (17).
pub const CLASSES_NUAGE: [u8; 6] = [SOL, 3, 4, 5, EAU, PONT];
const SOL: u8 = 2;
const EAU: u8 = 9;
const PONT: u8 = 17;
/// Écart (m) au plus au niveau du tablier pour être sur lui, pente et dévers compris : plus bas, c'est un mur ou le fond
/// franchi ; plus haut, un autre pont.
const ECART_AU_TABLIER: f64 = 1.0;
/// Le niveau du tablier se lit à cette distance de l'origine (m), et s'écarte au plus d'autant (m) de celui déduit de la
/// route, moins sûr sur un long pont.
const PORTEE_DU_NIVEAU: f64 = 2.0;
const ECART_DU_NIVEAU: f64 = 3.0;

/// Intensité de l'enrobé : en dessous de ce multiple de la référence près de l'origine.
const ENROBE: f64 = 1.6;
/// Ligne blanche : au moins ce multiple de l'enrobé, et au plus large que cela (m).
const PEINTURE: f64 = 3.0;
const LARGEUR_PEINTURE: f64 = 0.75;
/// Surface non revêtue (herbe, gravillons) d'au moins cette largeur : l'enrobé s'arrête là (m).
const VERGE: f64 = 1.0;
/// Herbe : bande non revêtue en moyenne ce multiple plus claire que l'enrobé (le laser, en proche
/// infrarouge, est très renvoyé par la végétation ; gravillons et béton : 2 à 3 fois).
const HERBE: f64 = 3.5;
/// Herbe par la végétation : part des points d'une case (sol et végétation basse) à retours multiples ou
/// classés végétation à [`PRES_DU_SOL`] m au plus du sol de la case.
const PART_VEG: f64 = 0.25;
const POINTS_HERBE: usize = 8;
const PRES_DU_SOL: f64 = 0.5;
/// Ligne blanche : au moins ce multiple de ses cases voisines (une surface claire large n'est pas une ligne).
const CONTRASTE: f64 = 2.0;
/// Tirets : vus sur ce nombre de travers au moins, à cet écart près d'un travers à l'autre (m).
const TRAVERS_REQUIS: usize = 2;
const ACCORD_TIRETS: f64 = 0.5;
/// Séparateur du nuage : largeurs possibles (m), et son milieu à 2 m au plus de celui du calcul.
const SEPARATEUR_LARGEUR: std::ops::RangeInclusive<f64> = 0.5..=12.0;
const SEPARATEUR_ECART: f64 = 2.0;
/// Rayon de la référence d'enrobé près de l'origine (m) : plus grand depuis l'axe, la position de la
/// photo n'y étant pas vérifiée.
const REFERENCE_CAMERA: f64 = 1.5;
const REFERENCE_AXE: f64 = 3.0;
/// Points du sol à lire au moins devant et derrière le travers pour y prendre la référence, quand un feuillage dense le
/// couvre.
const POINTS_DE_REFERENCE: usize = 5;

/// Point du nuage : x, y (Lambert 93), z (IGN69), intensité du retour, classe LAS, nombre de retours.
pub type PointNuage = [f64; 6];

/// Marge de comparaison des abscisses de cases contiguës.
const EPS: f64 = 1e-6;

/// Boîte à couvrir autour de l'origine (Lambert 93) et demi-longueurs de la bande tournée du travers :
/// paramètres de lecture du nuage (services), sans en connaître les détails.
pub fn etendue_de_lecture(origine: [f64; 2]) -> ([f64; 4], f64, f64) {
    (
        [
            origine[0] - DEMI_ETENDUE - MARGE_LECTURE,
            origine[1] - DEMI_ETENDUE - MARGE_LECTURE,
            origine[0] + DEMI_ETENDUE + MARGE_LECTURE,
            origine[1] + DEMI_ETENDUE + MARGE_LECTURE,
        ],
        DEMI_ETENDUE + MARGE_LECTURE,
        DEMI_BANDE + LE_LONG_TIRETS + 1.0,
    )
}

/// Ce que l'analyse doit savoir : points lus, repère du travers et ce que le profil en travers a calculé.
pub struct Demande<'a> {
    /// Points lus, en Lambert 93, plat de pas 6 ([`PointNuage`]).
    pub points: &'a [PointNuage],
    /// Origine du travers, en Lambert 93 : l'abscisse 0 du graphique.
    pub origine: [f64; 2],
    /// Vecteur unitaire vers la droite de la route, en Lambert 93.
    pub vers_droite: [f64; 2],
    /// Caméra ou axe : le rayon de la référence d'enrobé en dépend.
    pub origine_photo: Origine,
    /// Séparateur calculé par le profil, en abscisses du graphique (m) : celui du nuage est cherché près.
    pub separateur: Option<(f64, f64)>,
    /// Bords du travers de la photo (m depuis l'origine, positifs de chaque côté) : les tirets ne sont
    /// retenus que sur la chaussée, jusqu'à un mètre au-delà du bord.
    pub bords: ParCote<Option<f64>>,
    /// Altitude du tablier (m), même approchée, si la photo est sur un pont dont le terrain n'est que le fond franchi : la route est alors
    /// dans les points classés pont.
    pub tablier: Option<f64>,
}

impl Demande<'_> {
    /// (en travers, le long) d'un point, en mètres depuis l'origine.
    fn reperer(&self, point: &PointNuage) -> (f64, f64) {
        let (ex, ey) = (point[0] - self.origine[0], point[1] - self.origine[1]);
        let vers = self.vers_droite;
        (ex * vers[0] + ey * vers[1], ey * vers[0] - ex * vers[1])
    }

    /// Niveau du tablier près de l'origine, lu dans ses points ; `None` hors d'un pont ou sans eux.
    fn niveau_du_tablier(&self) -> Option<f64> {
        let deduit = self.tablier?;
        let proches = self.points.iter().filter(|p| {
            let (en_travers, le_long) = self.reperer(p);
            p[4] == f64::from(PONT)
                && en_travers.hypot(le_long) <= PORTEE_DU_NIVEAU
                && (p[2] - deduit).abs() <= ECART_DU_NIVEAU
        });
        mediane_haute(proches.map(|p| p[2]))
    }

    /// Points à analyser. Sur un pont, le tablier y est le sol, et ce qui est sous lui n'y est plus, sauf l'eau. Les autres
    /// ponts n'y sont jamais.
    fn points_de_la_route(&self) -> Vec<PointNuage> {
        let est = |point: &PointNuage, classe: u8| point[4] == f64::from(classe);
        let autres = self.points.iter().filter(|p| !est(p, PONT));
        let Some(niveau) = self.niveau_du_tablier() else {
            return autres.copied().collect();
        };
        let du_tablier: Vec<PointNuage> = self
            .points
            .iter()
            .filter(|p| est(p, PONT) && (p[2] - niveau).abs() <= ECART_AU_TABLIER)
            .filter(|p| self.reperer(p).1.abs() <= SOL_LE_LONG)
            .map(|&[x, y, z, intensite, _, retours]| [x, y, z, intensite, f64::from(SOL), retours])
            .collect();
        let (gauche, droite) = du_tablier
            .iter()
            .map(|p| self.reperer(p).0)
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(g, d), x| {
                (g.min(x), d.max(x))
            });
        let dessous = |p: &PointNuage| {
            p[2] < niveau - ECART_AU_TABLIER && (gauche..=droite).contains(&self.reperer(p).0)
        };
        autres
            .filter(|p| est(p, EAU) || !dessous(p))
            .copied()
            .chain(du_tablier.iter().copied())
            .collect()
    }
}

/// Résultat de l'analyse fine, en abscisses du graphique (m, négatives à gauche).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AnalyseFine {
    /// Points du sol lus dans la bande du travers.
    pub points_sol: usize,
    /// Intensité de l'enrobé près de l'origine : la référence de toutes les comparaisons.
    pub reference: f64,
    /// Milieux des lignes blanches (tirets compris).
    pub lignes: Vec<f64>,
    /// Bandes d'herbe au sol : (début, fin).
    pub herbe: Vec<(f64, f64)>,
    /// Séparateur de chaussée trouvé dans le nuage : (début, fin).
    pub separateur: Option<(f64, f64)>,
    /// Hauteur maximale de la végétation, case par case : (abscisse, altitude IGN69).
    pub vegetation: Vec<(f64, f64)>,
    /// Surface de l'eau lue dans le nuage : (abscisse, altitude médiane IGN69 de la case).
    pub eau: Vec<(f64, f64)>,
}

/// Nature du sol d'une case, d'après son intensité.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Genre {
    Enrobe,
    Peinture,
    Autre,
}

/// Une case d'intensité du sol, sur l'axe en travers du travers.
struct Case {
    /// Abscisse de son milieu (m).
    x: f64,
    /// Intensité médiane de ses points du sol.
    intensite: f64,
    /// Points de sol et végétation basse de la case : (altitude, classe, retours).
    mix: Vec<(f64, u8, u8)>,
    /// Part de végétation de la case, d'après [`Case::mix`].
    tot: usize,
    veg: usize,
    genre: Genre,
}

impl Case {
    /// Case sans points de végétation, encore à qualifier.
    fn nue(x: f64, intensite: f64) -> Self {
        Self {
            x,
            intensite,
            mix: Vec::new(),
            tot: 0,
            veg: 0,
            genre: Genre::Enrobe,
        }
    }

    /// Part de végétation de la case : seuls les points proches du sol comptent ; sous une canopée haute
    /// (branches au-dessus de [`PRES_DU_SOL`]), les retours multiples du sol ne signalent pas de l'herbe.
    fn compter_la_vegetation(&mut self) {
        let sol = mediane_haute(
            self.mix
                .iter()
                .filter(|(_, cls, _)| *cls == 2)
                .map(|&(z, _, _)| z),
        );
        let a_canopee = self
            .mix
            .iter()
            .any(|&(z, cls, _)| (3..=5).contains(&cls) && sol.is_some_and(|s| z - s > PRES_DU_SOL));
        let proches: Vec<_> = self
            .mix
            .iter()
            .copied()
            .filter(|&(z, _, _)| sol.is_none_or(|s| z - s <= PRES_DU_SOL))
            .collect();
        self.tot = proches.len();
        self.veg = proches
            .into_iter()
            .filter(|&(_, cls, retours)| (3..=5).contains(&cls) || (!a_canopee && retours > 1))
            .count();
    }
}

/// Points de la route rangés par case, sur l'axe en travers.
#[derive(Default)]
struct Classement {
    /// Points du sol lus dans la bande du travers.
    points_sol: usize,
    /// Intensités du sol.
    intensites: HashMap<i64, Vec<f64>>,
    /// Sol et végétation basse : (altitude, classe, retours).
    mix: HashMap<i64, Vec<(f64, u8, u8)>>,
    /// Altitude maximale de la végétation.
    plantes: HashMap<i64, f64>,
    /// Altitudes des points d'eau.
    eau: HashMap<i64, Vec<f64>>,
    /// Sol des travers voisins, pour les tirets : (le long, en travers, intensité).
    sol_voisins: Vec<(f64, f64, f64)>,
}

impl Classement {
    fn lire(demande: &Demande) -> Self {
        let mut lu = Self::default();
        for point in demande.points_de_la_route() {
            let (en_travers, le_long) = demande.reperer(&point);
            let [_, _, z, intensite, classe, retours] = point;
            let (classe, retours) = (classe as u8, retours as u8);
            // Sol des travers voisins seulement : le reste des blocs lus n'y sert pas.
            if classe == SOL && en_travers.abs() <= DEMI_ETENDUE && le_long.abs() <= SOL_LE_LONG {
                lu.sol_voisins.push((le_long, en_travers, intensite));
            }
            if le_long.abs() > DEMI_BANDE || en_travers.abs() > DEMI_ETENDUE {
                continue;
            }
            let k = case_de(en_travers);
            if classe == EAU {
                lu.eau.entry(k).or_default().push(z);
                continue;
            }
            if classe <= 5 {
                lu.mix.entry(k).or_default().push((z, classe, retours));
            }
            if classe != SOL {
                let haut = lu.plantes.entry(k).or_insert(f64::MIN);
                *haut = (*haut).max(z);
                continue;
            }
            lu.intensites.entry(k).or_default().push(intensite);
            lu.points_sol += 1;
        }
        lu
    }

    /// Cases du sol, par abscisse croissante, avec leur part de végétation.
    fn cases(&self) -> Vec<Case> {
        let mut cases: Vec<Case> = self
            .intensites
            .iter()
            .map(|(&k, valeurs)| Case {
                mix: self.mix.get(&k).cloned().unwrap_or_default(),
                ..Case::nue(
                    k as f64 * CASE,
                    mediane_haute(valeurs.iter().copied()).unwrap_or_default(),
                )
            })
            .collect();
        cases.sort_by(|a, b| a.x.total_cmp(&b.x));
        for case in &mut cases {
            case.compter_la_vegetation();
        }
        cases
    }
}

/// Analyse fine du travers : voir [`AnalyseFine`]. `Err` sans sol sous la photo ni à quelques mètres devant ou derrière.
pub fn analyser(demande: &Demande) -> Result<AnalyseFine, String> {
    let rayon_reference = match demande.origine_photo {
        Origine::Camera => REFERENCE_CAMERA,
        Origine::Axe => REFERENCE_AXE,
    };
    let lu = Classement::lire(demande);
    let mut cases = lu.cases();
    let Some(reference) = reference_d_enrobe(&cases, rayon_reference)
        .or_else(|| reference_des_voisins(&lu.sol_voisins, rayon_reference))
    else {
        return Err("le nuage LiDAR n'a pas de sol sous la photo (feuillage dense ?)".to_owned());
    };
    let mut lignes = qualifier_le_sol(&mut cases, reference);
    let herbe = bandes_d_herbe(&cases, reference);
    let separateur = demande
        .separateur
        .and_then(|calcule| separateur_lu(&cases, calcule));
    let tirets = tirets_des_voisins(&lu.sol_voisins, rayon_reference);
    ajouter_les_tirets(demande, &tirets, separateur, &mut lignes, &mut cases);
    let eau = lu
        .eau
        .into_iter()
        .filter_map(|(k, zs)| Some((k, mediane_haute(zs)?)));
    Ok(AnalyseFine {
        points_sol: lu.points_sol,
        reference,
        lignes,
        herbe,
        separateur,
        vegetation: par_abscisse(lu.plantes),
        eau: par_abscisse(eau),
    })
}

/// Valeurs de cases mises en (abscisse, valeur), par abscisse croissante.
fn par_abscisse(cases: impl IntoIterator<Item = (i64, f64)>) -> Vec<(f64, f64)> {
    let mut valeurs: Vec<(f64, f64)> = cases
        .into_iter()
        .map(|(k, valeur)| (k as f64 * CASE, valeur))
        .collect();
    valeurs.sort_by(|a, b| a.0.total_cmp(&b.0));
    valeurs
}

/// Intensité de l'enrobé : médiane des cases à `rayon` mètres au plus de l'origine.
fn reference_d_enrobe(cases: &[Case], rayon: f64) -> Option<f64> {
    let proches = cases.iter().filter(|case| case.x.abs() <= rayon);
    mediane_haute(proches.map(|case| case.intensite)).filter(|&reference| reference > 0.0)
}

/// Intensité de l'enrobé lue jusqu'à [`SOL_LE_LONG`] mètres devant et derrière la photo, sur la même largeur.
fn reference_des_voisins(sol_voisins: &[(f64, f64, f64)], rayon: f64) -> Option<f64> {
    let intensites: Vec<f64> = sol_voisins
        .iter()
        .filter(|(_, en_travers, _)| en_travers.abs() <= rayon)
        .map(|&(_, _, intensite)| intensite)
        .collect();
    if intensites.len() < POINTS_DE_REFERENCE {
        return None;
    }
    mediane_haute(intensites).filter(|&reference| reference > 0.0)
}

/// Donne à chaque case sa nature : enrobé, peinture (bande claire étroite), autre (herbe, gravillons, béton). Rend les
/// milieux des lignes blanches.
fn qualifier_le_sol(cases: &mut [Case], reference: f64) -> Vec<f64> {
    for case in cases.iter_mut() {
        case.genre = if case.intensite < ENROBE * reference {
            Genre::Enrobe
        } else {
            Genre::Autre
        };
    }
    let mut lignes = Vec::new();
    for (debut, fin, etroite) in bandes_claires(cases, reference) {
        if !etroite {
            continue;
        }
        for case in &mut cases[debut..=fin] {
            case.genre = Genre::Peinture;
        }
        lignes.push((cases[debut].x + cases[fin].x) / 2.0);
    }
    lignes
}

/// Séparateur : bande continue non revêtue (peinture comprise) autour du milieu de celui du calcul.
fn separateur_lu(cases: &[Case], (debut, fin): (f64, f64)) -> Option<(f64, f64)> {
    let milieu = (debut + fin) / 2.0;
    let ecart = |&(debut, fin): &(f64, f64)| ecart_au_milieu(debut, fin, milieu);
    bandes_non_revetues(cases)
        .into_iter()
        .filter(|bande| {
            SEPARATEUR_LARGEUR.contains(&(bande.1 - bande.0)) && ecart(bande) <= SEPARATEUR_ECART
        })
        .min_by(|a, b| ecart(a).total_cmp(&ecart(b)))
}

/// Tirets : lignes blanches vues sur les travers voisins.
fn tirets_des_voisins(sol_voisins: &[(f64, f64, f64)], rayon_reference: f64) -> Vec<f64> {
    let mut sections: Vec<(f64, Vec<f64>)> = Vec::new();
    for &at in &TRAVERS_TIRETS {
        let mut intensites: HashMap<i64, Vec<f64>> = HashMap::new();
        for &(le_long, en_travers, intensite) in sol_voisins {
            if (le_long - at).abs() <= DEMI_BANDE {
                let case = intensites.entry(case_de(en_travers)).or_default();
                case.push(intensite);
            }
        }
        let medianes = intensites
            .into_iter()
            .filter_map(|(k, valeurs)| Some((k, mediane_haute(valeurs)?)));
        let cases: Vec<Case> = par_abscisse(medianes)
            .into_iter()
            .map(|(x, intensite)| Case::nue(x, intensite))
            .collect();
        if let Some(reference) = reference_d_enrobe(&cases, rayon_reference) {
            let tirets = bandes_claires(&cases, reference)
                .into_iter()
                .filter(|&(_, _, etroite)| etroite)
                .map(|(debut, fin, _)| (cases[debut].x + cases[fin].x) / 2.0);
            sections.push((at, tirets.collect()));
        }
    }
    lignes_a_tirets(&sections)
}

/// Ajoute aux lignes blanches les tirets de chaque côté, sur la chaussée seulement (hors séparateur) : l'herbe est
/// mouchetée de cases claires.
fn ajouter_les_tirets(
    demande: &Demande,
    tirets: &[f64],
    separateur: Option<(f64, f64)>,
    lignes: &mut Vec<f64>,
    cases: &mut [Case],
) {
    for cote in Cote::TOUS {
        let Some(bord) = demande.bords.du(cote) else {
            continue;
        };
        let signe = cote.signe();
        let portee = bord + 1.0;
        for &tiret in tirets {
            let hors_chaussee = signe * tiret < 0.0 || signe * tiret > portee;
            let deja_lue = lignes
                .iter()
                .any(|ligne| (ligne - tiret).abs() <= ACCORD_TIRETS);
            let dans_le_separateur =
                separateur.is_some_and(|(debut, fin)| tiret >= debut && tiret <= fin);
            if hors_chaussee || deja_lue || dans_le_separateur {
                continue;
            }
            lignes.push(tiret);
            if let Some(case) = cases
                .iter_mut()
                .find(|case| (case.x - tiret).abs() <= CASE / 2.0)
                && case.genre == Genre::Enrobe
            {
                case.genre = Genre::Peinture;
            }
        }
    }
}

/// Rang de la case d'une abscisse : comme `Math.round` du site (les demi-cases montent vers plus l'infini).
fn case_de(en_travers: f64) -> i64 {
    (en_travers / CASE + 0.5).floor() as i64
}

/// Écart d'une bande (début, fin) à un milieu : nul s'il est dedans, sinon la distance à son bord le plus proche.
fn ecart_au_milieu(debut: f64, fin: f64, milieu: f64) -> f64 {
    if debut <= milieu && milieu <= fin {
        0.0
    } else {
        (debut - milieu).abs().min((fin - milieu).abs())
    }
}

/// Bandes claires d'un travers (cases triées par abscisse, référence d'enrobé) : (premier rang, dernier
/// rang, étroite) pour chaque bande à [`PEINTURE`] fois l'enrobé ou plus ; étroite : pas plus large que
/// [`LARGEUR_PEINTURE`] et nettement plus claire que ses cases voisines ([`CONTRASTE`]), donc de la peinture.
fn bandes_claires(cases: &[Case], reference: f64) -> Vec<(usize, usize, bool)> {
    let mut bandes = Vec::new();
    let mut debut = 0;
    while debut < cases.len() {
        if cases[debut].intensite < PEINTURE * reference {
            debut += 1;
            continue;
        }
        let mut fin = debut;
        while fin + 1 < cases.len()
            && cases[fin + 1].intensite >= PEINTURE * reference
            && cases[fin + 1].x - cases[fin].x <= CASE + EPS
        {
            fin += 1;
        }
        let sommet = cases[debut..=fin]
            .iter()
            .map(|case| case.intensite)
            .fold(f64::MIN, f64::max);
        let voisine = |rang: Option<usize>, case: &Case| -> f64 {
            rang.and_then(|rang| cases.get(rang))
                .filter(|voisine| (voisine.x - case.x).abs() <= CASE + EPS)
                .map_or(0.0, |voisine| voisine.intensite)
        };
        let etroite = cases[fin].x - cases[debut].x + CASE <= LARGEUR_PEINTURE + EPS
            && sommet
                >= CONTRASTE
                    * voisine(debut.checked_sub(1), &cases[debut])
                        .max(voisine(Some(fin + 1), &cases[fin]));
        bandes.push((debut, fin, etroite));
        debut = fin + 1;
    }
    bandes
}

/// Herbe au sol : intervalles (début, fin) des bandes non revêtues ([`VERGE`] m au moins) dont l'intensité
/// médiane atteint [`HERBE`] fois la référence, ou dont la part médiane de végétation (cases d'au moins
/// [`POINTS_HERBE`] points, la moitié des cases de la bande au moins) atteint [`PART_VEG`]. Les intervalles
/// qui se touchent sont fusionnés.
fn bandes_d_herbe(cases: &[Case], reference: f64) -> Vec<(f64, f64)> {
    let mut bandes: Vec<(f64, f64)> = Vec::new();
    let mut debut = 0;
    while debut < cases.len() {
        if cases[debut].genre != Genre::Autre {
            debut += 1;
            continue;
        }
        let mut fin = debut;
        while fin + 1 < cases.len()
            && cases[fin + 1].genre == Genre::Autre
            && cases[fin + 1].x - cases[fin].x <= CASE + EPS
        {
            fin += 1;
        }
        if cases[fin].x - cases[debut].x + CASE >= VERGE {
            let riches: Vec<&Case> = cases[debut..=fin]
                .iter()
                .filter(|case| case.tot >= POINTS_HERBE)
                .collect();
            let claire = mediane_haute(cases[debut..=fin].iter().map(|case| case.intensite))
                .is_some_and(|intensite| intensite >= HERBE * reference);
            let feuillee = riches.len() * 2 > fin - debut
                && mediane_haute(riches.iter().map(|case| case.veg as f64 / case.tot as f64))
                    .is_some_and(|part| part >= PART_VEG);
            if claire || feuillee {
                let a = cases[debut].x - CASE / 2.0;
                let b = cases[fin].x + CASE / 2.0;
                match bandes.last_mut() {
                    Some(derniere) if a <= derniere.1 + EPS => derniere.1 = b,
                    _ => bandes.push((a, b)),
                }
            }
        }
        debut = fin + 1;
    }
    bandes
}

/// Bandes contiguës non revêtues (séparateur), sans traverser un vide spatial sans points : un trou d'une
/// case d'enrobé (pied de glissière, case peu remplie) ne coupe pas la bande.
fn bandes_non_revetues(cases: &[Case]) -> Vec<(f64, f64)> {
    let mut bandes = Vec::new();
    let mut debut = 0;
    while debut < cases.len() {
        if cases[debut].genre == Genre::Enrobe {
            debut += 1;
            continue;
        }
        let mut fin = debut;
        while fin + 1 < cases.len() {
            if cases[fin + 1].genre != Genre::Enrobe
                && cases[fin + 1].x - cases[fin].x <= CASE + EPS
            {
                fin += 1;
            } else if cases[fin + 1].genre == Genre::Enrobe
                && fin + 2 < cases.len()
                && cases[fin + 2].genre != Genre::Enrobe
                && cases[fin + 2].x - cases[fin].x <= 2.0 * CASE + EPS
            {
                fin += 2;
            } else {
                break;
            }
        }
        bandes.push((cases[debut].x - CASE / 2.0, cases[fin].x + CASE / 2.0));
        debut = fin + 1;
    }
    bandes
}

/// Lignes à tirets : le travers de la photo peut tomber entre deux tirets. `sections` : (le long, milieux
/// des lignes claires du travers) ; position, lue au travers le plus proche de la photo, des lignes vues
/// sur [`TRAVERS_REQUIS`] travers au moins, à [`ACCORD_TIRETS`] m près d'un travers à l'autre.
fn lignes_a_tirets(sections: &[(f64, Vec<f64>)]) -> Vec<f64> {
    let mut vues: Vec<(f64, f64)> = sections
        .iter()
        .flat_map(|&(at, ref xs)| xs.iter().map(move |&x| (at, x)))
        .collect();
    vues.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut tirets = Vec::new();
    let mut debut = 0;
    while debut < vues.len() {
        let mut fin = debut;
        while fin + 1 < vues.len() && vues[fin + 1].1 - vues[fin].1 <= ACCORD_TIRETS {
            fin += 1;
        }
        let groupe = &vues[debut..=fin];
        let mut travers: Vec<f64> = groupe.iter().map(|&(at, _)| at).collect();
        travers.sort_by(f64::total_cmp);
        travers.dedup();
        if travers.len() >= TRAVERS_REQUIS
            && let Some(&(_, x)) = groupe.iter().min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))
        {
            // La position vient du travers le plus proche de la photo.
            tirets.push(x);
        }
        debut = fin + 1;
    }
    tirets
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un point du sol (classe 2, un seul retour) à (x, y), d'intensité donnée.
    fn sol(x: f64, y: f64, z: f64, intensite: f64) -> PointNuage {
        [x, y, z, intensite, 2.0, 1.0]
    }

    /// Un point de végétation (classe 4) à (x, y), à retours multiples ou non.
    fn vegetation(x: f64, y: f64, z: f64, retours: u8) -> PointNuage {
        [x, y, z, 70.0, 4.0, f64::from(retours)]
    }

    /// Demande par défaut : origine en (0, 0), la droite vers +x, bords à 5 m de chaque côté.
    fn demande(points: &[PointNuage]) -> Demande<'_> {
        Demande {
            points,
            origine: [0.0, 0.0],
            vers_droite: [1.0, 0.0],
            origine_photo: Origine::Camera,
            separateur: None,
            bords: ParCote {
                gauche: Some(5.0),
                droit: Some(5.0),
            },
            tablier: None,
        }
    }

    /// Un point classé pont.
    fn pont(x: f64, y: f64, z: f64, intensite: f64) -> PointNuage {
        [x, y, z, intensite, 17.0, 1.0]
    }

    /// Sur un pont : enrobé et ligne blanche sont ceux du tablier, pas la berge claire 5 m plus bas ; au-delà du tablier, le
    /// terrain reste lu.
    #[test]
    fn sur_un_pont_l_analyse_lit_le_tablier() {
        let abscisses = || (-32..=32).map(|k| f64::from(k) * CASE);
        // Berge claire sous le pont et autour : à elle seule, elle passerait pour de l'enrobé
        let mut points: Vec<PointNuage> = abscisses().map(|x| sol(x, 0.0, 95.0, 200.0)).collect();
        points.extend(abscisses().map(|x| vegetation(x, 0.0, 95.2, 3)));
        points.extend(abscisses().filter(|x| x.abs() <= 4.0).map(|x| {
            let intensite = if x == 1.75 { 200.0 } else { 40.0 };
            pont(x, 0.0, 100.0, intensite)
        }));
        // Mur en aile, au pied du pont
        points.push(pont(3.0, 0.5, 96.0, 200.0));
        let fine = analyser(&Demande {
            // Déduit de la route, sur un long pont : 2 m trop bas
            tablier: Some(98.0),
            ..demande(&points)
        })
        .expect("analyse");
        assert_eq!(fine.reference, 40.0);
        assert_eq!(fine.lignes, vec![1.75]);
        assert_eq!(fine.herbe, vec![(-8.125, -4.125), (4.125, 8.125)]);
        assert!(fine.vegetation.iter().all(|(x, _)| x.abs() > 4.0));
    }

    /// Une route qui passe sous un pont garde son propre sol, et le pont n'est pas de la végétation.
    #[test]
    fn sous_un_pont_l_analyse_garde_la_route() {
        let mut points = enrobe();
        points.extend((-8..=8).map(|k| pont(f64::from(k) * CASE, 0.0, 106.0, 200.0)));
        let fine = analyser(&demande(&points)).expect("analyse");
        assert_eq!((fine.reference, fine.points_sol), (40.0, 17));
        assert!(fine.vegetation.is_empty());
    }

    /// Enrobé plat d'intensité 40, de −2 à +2 m (un point par case de 0,25 m).
    fn enrobe() -> Vec<PointNuage> {
        (-8..=8)
            .map(|k| sol(k as f64 * CASE, 0.0, 100.0, 40.0))
            .collect()
    }

    #[test]
    fn les_rangs_de_cases_suivent_le_site() {
        // Math.round du site : les demi-cases montent vers plus l'infini, même en négatif.
        assert_eq!(case_de(0.125), 1);
        assert_eq!(case_de(-0.125), 0);
        assert_eq!(case_de(-0.375), -1);
        assert_eq!(case_de(0.24), 1);
    }

    #[test]
    fn l_etendue_de_lecture_couvre_la_bande_et_les_travers_voisins() {
        let (boite, demi_travers, demi_le_long) = etendue_de_lecture([838_500.0, 6_659_500.0]);
        assert_eq!(boite, [838_466.0, 6_659_466.0, 838_534.0, 6_659_534.0]);
        assert_eq!((demi_travers, demi_le_long), (34.0, 6.0));
    }

    #[test]
    fn sans_points_du_sol_sous_l_origine_l_analyse_echoue() {
        // L'enrobé ne commence qu'à 2 m : la référence de la caméra le cherche dans 1,5 m.
        let points: Vec<PointNuage> = (8..=8)
            .map(|k| sol(k as f64 * CASE, 0.0, 100.0, 40.0))
            .collect();
        assert_eq!(
            analyser(&demande(&points)),
            Err("le nuage LiDAR n'a pas de sol sous la photo (feuillage dense ?)".to_owned())
        );
    }

    /// Sous les platanes (Marseille, photo 2c080593), le travers n'a du sol que plus loin : l'enrobé se lit alors devant et
    /// derrière la photo.
    #[test]
    fn sous_un_feuillage_la_reference_se_lit_devant_et_derriere() {
        let mut points: Vec<PointNuage> = (-4..=4)
            .map(|k| vegetation(f64::from(k) * CASE, 0.0, 108.0, 3))
            .collect();
        points.extend((20..28).map(|k| sol(f64::from(k) * CASE, 0.0, 100.0, 44.0)));
        points.extend([-4.0, -3.0, 3.0, 4.0].map(|y| sol(0.0, y, 100.0, 40.0)));
        assert!(analyser(&demande(&points)).is_err(), "quatre points");
        points.push(sol(0.5, 3.5, 100.0, 40.0));
        let fine = analyser(&demande(&points)).expect("analyse");
        assert_eq!((fine.reference, fine.points_sol), (40.0, 8));
        assert_eq!(fine.vegetation.len(), 9);
        assert!(fine.lignes.is_empty() && fine.herbe.is_empty());
    }

    #[test]
    fn la_ligne_blanche_est_etroite_et_contrastee() {
        let mut points = enrobe();
        // Une case 5 fois plus claire à +1,75 m : peinture, pas gravillons.
        points.push(sol(1.75, 0.0, 100.0, 200.0));
        let fine = analyser(&demande(&points)).expect("analyse");
        assert_eq!(fine.reference, 40.0);
        assert_eq!(fine.lignes, vec![1.75]);
        assert!(fine.herbe.is_empty());
        assert_eq!(fine.points_sol, 18);
    }

    #[test]
    fn une_surface_claire_large_n_est_pas_une_ligne_mais_de_l_herbe() {
        let mut points = enrobe();
        // 3 m de surface claire (160, 4 fois l'enrobé) dès +3 m : herbe au sol, pas une ligne.
        for k in 12..24 {
            points.push(sol(k as f64 * CASE, 0.0, 100.0, 160.0));
        }
        let fine = analyser(&demande(&points)).expect("analyse");
        assert!(fine.lignes.is_empty());
        assert_eq!(fine.herbe, vec![(2.875, 5.875)]);
    }

    #[test]
    fn l_herbe_se_trouve_aussi_par_sa_vegetation() {
        let mut points = enrobe();
        // 8 cases de 8 points (6 du sol à 70, 2 de végétation à retours multiples) : 25 % de végétation,
        // l'intensité seule (70, moins de 3,5 fois l'enrobé) n'y suffirait pas.
        for k in 12..20 {
            let x = k as f64 * CASE;
            for rang in 0..6 {
                points.push(sol(x + 0.001 * f64::from(rang), 0.0, 100.0, 70.0));
            }
            points.push(vegetation(x + 0.01, 0.0, 100.4, 2));
            points.push(vegetation(x + 0.02, 0.0, 100.4, 2));
        }
        let fine = analyser(&demande(&points)).expect("analyse");
        assert!(
            fine.lignes.is_empty(),
            "l'herbe n'est pas une ligne blanche"
        );
        assert_eq!(fine.herbe, vec![(2.875, 4.875)]);
        assert!(
            fine.vegetation.len() == 8,
            "la végétation est notée case par case"
        );
    }

    #[test]
    fn une_canopee_au_dessus_de_la_chaussee_n_est_pas_de_l_herbe_au_sol() {
        let mut points = enrobe();
        // Chaussée sous des branches hautes (+8 m) : retours multiples sur l'enrobé et la canopée,
        // intensité modérée (70, entre 1,6× et 3,5× la référence 40). Aucune herbe au sol.
        for k in 12..20 {
            let x = k as f64 * CASE;
            for rang in 0..6 {
                points.push([x + 0.001 * f64::from(rang), 0.0, 100.0, 70.0, 2.0, 2.0]);
            }
            points.push([x + 0.01, 0.0, 108.0, 120.0, 5.0, 2.0]);
            points.push([x + 0.02, 0.0, 108.2, 120.0, 5.0, 2.0]);
        }
        let fine = analyser(&demande(&points)).expect("analyse");
        assert!(
            fine.herbe.is_empty(),
            "une canopée haute ne doit pas produire d'herbe au sol : {:?}",
            fine.herbe
        );
        assert_eq!(fine.vegetation.len(), 8);
    }

    #[test]
    fn le_separateur_du_nuage_remplace_le_calcul_quand_il_est_proche() {
        let mut points = enrobe();
        // Bande non revêtue de +1,25 à +2,75 m : le séparateur calculé était à [1 ; 3].
        for k in 5..12 {
            points.push(sol(k as f64 * CASE, 0.0, 100.0, 130.0));
        }
        let mut demande = demande(&points);
        demande.separateur = Some((1.0, 3.0));
        let fine = analyser(&demande).expect("analyse");
        assert_eq!(fine.separateur, Some((1.125, 2.875)));
        assert!(
            fine.lignes.is_empty(),
            "la bande du séparateur n'est pas une ligne"
        );
    }

    #[test]
    fn un_separateur_trop_loin_du_calcul_est_rejete() {
        let mut points = enrobe();
        // Bande non revêtue de +4,5 à +6 m : à plus de 2 m du milieu du séparateur calculé ([1 ; 3]).
        for k in 18..24 {
            points.push(sol(k as f64 * CASE, 0.0, 100.0, 130.0));
        }
        let mut demande = demande(&points);
        demande.separateur = Some((1.0, 3.0));
        let fine = analyser(&demande).expect("analyse");
        assert_eq!(fine.separateur, None);
    }

    #[test]
    fn le_tiret_vu_sur_plusieurs_travers_devient_une_ligne() {
        let mut points = enrobe();
        // Sur cinq travers voisins, une case claire à +2 m : ligne à tirets, retenue à droite du bord (5 m).
        for &at in &TRAVERS_TIRETS {
            for k in -6..=6 {
                points.push(sol(k as f64 * CASE, at, 100.0, 40.0));
            }
            points.push(sol(2.0, at, 100.0, 200.0));
        }
        let fine = analyser(&demande(&points)).expect("analyse");
        assert_eq!(fine.lignes, vec![2.0]);
    }

    #[test]
    fn le_tiret_vu_sur_un_seul_travers_est_ecarte() {
        let mut points = enrobe();
        // La même case claire, mais à 2 m devant la photo seulement : pas de tiret confirmé.
        for k in -6..=6 {
            points.push(sol(k as f64 * CASE, 2.0, 100.0, 40.0));
        }
        points.push(sol(2.0, 2.0, 100.0, 200.0));
        let fine = analyser(&demande(&points)).expect("analyse");
        assert!(fine.lignes.is_empty());
    }

    #[test]
    fn la_vegetation_et_l_eau_sont_notees_case_par_case() {
        let mut points = enrobe();
        // Un arbre (retours multiples) et une case d'eau : altitude maximale et niveau médian.
        points.push(sol(5.0, 0.0, 100.0, 40.0));
        points.push(vegetation(5.0, 0.0, 102.5, 2));
        points.push(vegetation(5.25, 0.0, 103.0, 1));
        points.push([-3.0, 0.0, 98.0, 0.0, 9.0, 1.0]);
        points.push([-3.0, 0.0, 98.4, 0.0, 9.0, 1.0]);
        let fine = analyser(&demande(&points)).expect("analyse");
        assert_eq!(fine.vegetation, vec![(5.0, 102.5), (5.25, 103.0)]);
        assert_eq!(fine.eau, vec![(-3.0, 98.4)]);
        assert_eq!(fine.points_sol, 18);
    }

    #[test]
    fn la_reference_de_l_axe_cherche_plus_loin_que_celle_de_la_camera() {
        let mut points = enrobe();
        // Un point du sol à 2 m seulement : la référence de l'axe (3 m) le voit, celle de la caméra non.
        points.push(sol(2.0, 0.0, 100.0, 80.0));
        let mut demande = demande(&points);
        demande.origine_photo = Origine::Axe;
        let fine = analyser(&demande).expect("analyse");
        // La référence prend la médiane des 9 cases de −2 à +2 : sept à 40, deux à 80 → 40.
        assert_eq!(fine.reference, 40.0);
        // La case à 80 (2 fois l'enrobé) reste de l'enrobé (sous 1,6 fois… non : au-dessus) mais n'est
        // ni assez claire pour une ligne ni assez large pour de l'herbe.
        assert!(fine.lignes.is_empty() && fine.herbe.is_empty());
        demande.origine_photo = Origine::Camera;
        let fine = analyser(&demande).expect("analyse");
        assert_eq!(fine.reference, 40.0);
    }
}
