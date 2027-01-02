// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Noms des voies sans numéro : mise en clair, soudure des tronçons et placement lettre par lettre le long de la ligne.
//! Calculs purs, en degrés pour la soudure et en points d'écran pour le placement.

use std::collections::BTreeMap;
use std::f32::consts::{PI, TAU};

use eframe::egui::Pos2;
use geo::geodesie::LonLat;

/// Écart, en degrés, en deçà duquel deux bouts de tronçons se touchent.
const TOLERANCE_SOUDURE: f64 = 1e-6;
/// Longueur de voie, en points, à ajouter au texte pour qu'une même voie soit nommée une fois de plus.
pub const ECART_MEME_NOM: f32 = 350.0;
/// Pas entre deux départs essayés.
const PAS_DEPART: f32 = 8.0;
/// Marge entre le texte et les bords de sa section.
const MARGE_SECTION: f32 = 4.0;
/// Demi-longueur de la corde qui donne l'angle d'une lettre : elle lisse les petits sommets.
const DEMI_CORDE: f32 = 6.0;
const ANGLE_VOISINES_MAX: f32 = 18.0 * PI / 180.0;
const ANGLE_TOTAL_MAX: f32 = 70.0 * PI / 180.0;

/// Mots qui restent en minuscules.
const LIAISONS: [&str; 13] = [
    "de", "du", "des", "la", "le", "les", "aux", "au", "et", "à", "en", "sur", "sous",
];

/// Voie nommée, soudée d'un bout à l'autre dans sa tuile.
pub struct Rue {
    pub nom: String,
    pub ligne: Vec<LonLat>,
}

/// Nom à afficher d'un tronçon : celui de la BAN tel quel, sinon le nom collaboratif mis en clair ; vide s'il n'y en a pas.
pub fn nom_de_voie(
    ban_gauche: &str,
    ban_droite: &str,
    collaboratif_gauche: &str,
    collaboratif_droite: &str,
) -> String {
    let premier = |noms: [&str; 2]| {
        noms.into_iter().find(|nom| !nom.is_empty()).map(|nom| {
            if nom.contains(['\r', '\n']) {
                nom.split_whitespace().collect::<Vec<_>>().join(" ")
            } else {
                nom.to_owned()
            }
        })
    };
    premier([ban_gauche, ban_droite])
        .or_else(|| premier([collaboratif_gauche, collaboratif_droite]).map(|nom| en_clair(&nom)))
        .unwrap_or_default()
}

/// Type de voie abrégé en tête d'un nom collaboratif, selon les noms abrégés et complets du Plan IGN.
fn developper(code: &str) -> Option<&'static str> {
    Some(match code {
        "R" => "rue",
        "CHE" => "chemin",
        "PL" => "place",
        "IMP" => "impasse",
        "AV" => "avenue",
        "BD" => "boulevard",
        "RLE" => "ruelle",
        "RTE" => "route",
        "ALL" => "allée",
        "SQ" => "square",
        "PAS" => "passage",
        "PTE" => "porte",
        "ESP" => "esplanade",
        "SEN" => "sentier",
        "RPT" => "rond-point",
        "REM" => "rempart",
        "PROM" => "promenade",
        "PLE" => "passerelle",
        "TRA" => "traverse",
        "MTE" => "montée",
        "VEN" => "venelle",
        "VOI" => "voie",
        "VC" => "voie communale",
        "CRS" => "cours",
        "FG" => "faubourg",
        "PRV" => "parvis",
        "PTR" => "petite rue",
        "RPE" => "rampe",
        "ESC" => "escalier",
        "VGE" => "village",
        "QU" => "quai",
        "RES" => "résidence",
        "LOT" => "lotissement",
        "HAM" => "hameau",
        "CHS" => "chaussée",
        _ => return None,
    })
}

/// « CHE DE QUATRE RUELLES » : « Chemin de Quatre Ruelles ».
fn en_clair(nom: &str) -> String {
    let mots: Vec<String> = nom
        .split_whitespace()
        .enumerate()
        .map(|(rang, mot)| match developper(mot).filter(|_| rang == 0) {
            Some(developpe) => developpe
                .split(' ')
                .map(en_casse)
                .collect::<Vec<_>>()
                .join(" "),
            None => en_casse(mot),
        })
        .collect();
    majuscule(&mots.join(" "))
}

/// Casse d'un mot, composé ou non : « SAINT-PHILIBERT » donne « Saint-Philibert », « L'AUXOIS » donne « l'Auxois ».
fn en_casse(mot: &str) -> String {
    let minuscules = mot.to_lowercase();
    let parties: Vec<String> = minuscules.split('-').map(en_casse_simple).collect();
    parties.join("-")
}

fn en_casse_simple(mot: &str) -> String {
    if LIAISONS.contains(&mot) {
        return mot.to_owned();
    }
    let Some((avant, apres)) = mot.split_once(['\'', '’']) else {
        return majuscule(mot);
    };
    let apostrophe = &mot[avant.len()..mot.len() - apres.len()];
    let avant = if matches!(avant, "d" | "l") {
        avant.to_owned()
    } else {
        majuscule(avant)
    };
    format!("{avant}{apostrophe}{}", majuscule(apres))
}

fn majuscule(mot: &str) -> String {
    let mut lettres = mot.chars();
    lettres.next().map_or_else(String::new, |premiere| {
        premiere.to_uppercase().chain(lettres).collect()
    })
}

/// Joint bout à bout les tronçons de même nom : un nom se pose sur la voie entière, pas sur chaque tronçon.
pub fn souder(troncons: Vec<(String, Vec<LonLat>)>) -> Vec<Rue> {
    let mut par_nom: BTreeMap<String, Vec<Vec<LonLat>>> = BTreeMap::new();
    for (nom, ligne) in troncons {
        par_nom.entry(nom).or_default().push(ligne);
    }
    let mut rues = Vec::new();
    for (nom, mut restantes) in par_nom {
        while let Some(mut ligne) = restantes.pop() {
            while let Some(rang) = restantes
                .iter()
                .position(|autre| joindre(&mut ligne, autre))
            {
                restantes.remove(rang);
            }
            rues.push(Rue {
                nom: nom.clone(),
                ligne,
            });
        }
    }
    rues
}

/// Ajoute `autre` à `ligne` si elles se touchent par un bout ; les deux lignes ont au moins deux points.
fn joindre(ligne: &mut Vec<LonLat>, autre: &[LonLat]) -> bool {
    let touche = |a: LonLat, b: LonLat| {
        (a.lon - b.lon).abs() <= TOLERANCE_SOUDURE && (a.lat - b.lat).abs() <= TOLERANCE_SOUDURE
    };
    // Par la fin, puis, ligne retournée, par le début ; deux retournements la rendent intacte.
    for _ in 0..2 {
        let fin = ligne[ligne.len() - 1];
        if touche(fin, autre[0]) {
            ligne.extend_from_slice(&autre[1..]);
            return true;
        }
        if touche(fin, autre[autre.len() - 1]) {
            ligne.extend(autre.iter().rev().skip(1));
            return true;
        }
        ligne.reverse();
    }
    false
}

/// Ligne à l'écran et la distance de chacun de ses points au premier.
pub struct LigneEcran {
    points: Vec<Pos2>,
    abscisses: Vec<f32>,
}

impl LigneEcran {
    /// `points` : au moins deux.
    pub fn new(points: Vec<Pos2>) -> Self {
        let mut parcouru = 0.0;
        let mut abscisses = vec![0.0];
        for segment in points.windows(2) {
            parcouru += segment[0].distance(segment[1]);
            abscisses.push(parcouru);
        }
        Self { points, abscisses }
    }

    fn longueur(&self) -> f32 {
        self.abscisses[self.abscisses.len() - 1]
    }

    /// Point à la distance `s` du début, borné aux deux bouts.
    fn point(&self, s: f32) -> Pos2 {
        let suivant = self
            .abscisses
            .partition_point(|&abscisse| abscisse < s)
            .clamp(1, self.points.len() - 1);
        let (de, vers) = (self.abscisses[suivant - 1], self.abscisses[suivant]);
        let part = if vers > de {
            ((s - de) / (vers - de)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.points[suivant - 1].lerp(self.points[suivant], part)
    }
}

/// Texte posé sur une ligne.
pub struct TexteSurLigne {
    pub centre: Pos2,
    /// Centre et angle (radians, sens horaire) de chaque caractère.
    pub lettres: Vec<(Pos2, f32)>,
}

/// Places d'un texte, section par section, du milieu de la section vers ses bords. Elles ne dépendent que de la ligne et
/// des avances des caractères : un nom ne glisse pas quand on déplace la carte.
pub fn places_possibles<'a>(
    ligne: &'a LigneEcran,
    avances: &'a [f32],
) -> impl Iterator<Item = impl Iterator<Item = TexteSurLigne> + 'a> + 'a {
    let largeur: f32 = avances.iter().sum();
    let sections = (ligne.longueur() / (largeur + ECART_MEME_NOM))
        .floor()
        .max(1.0);
    let longueur = ligne.longueur() / sections;
    (0..sections as usize).map(move |rang| {
        let debut = rang as f32 * longueur + MARGE_SECTION;
        let fin = (rang + 1) as f32 * longueur - MARGE_SECTION;
        departs(debut, fin - largeur)
            .filter_map(move |depart| poser(ligne, avances, depart, largeur))
    })
}

/// Départs de `premier` à `dernier`, du milieu vers les bords ; aucun si le texte est plus long que la section.
fn departs(premier: f32, dernier: f32) -> impl Iterator<Item = f32> {
    let milieu = (premier + dernier) / 2.0;
    let demi = (dernier - premier) / 2.0;
    let pas = (demi >= 0.0).then(|| (demi / PAS_DEPART) as u32);
    pas.into_iter().flat_map(move |nombre| {
        let autres = (1..=nombre).flat_map(move |i| {
            let ecart = i as f32 * PAS_DEPART;
            [milieu + ecart, milieu - ecart]
        });
        std::iter::once(milieu).chain(autres)
    })
}

/// Le texte posé à partir de `depart`, lu de gauche à droite ; `None` si la ligne tourne trop sous lui.
fn poser(ligne: &LigneEcran, avances: &[f32], depart: f32, largeur: f32) -> Option<TexteSurLigne> {
    if avances.is_empty() {
        return None;
    }
    let demi_avance = |i: usize| avances.get(i).map_or(0.0, |avance| avance / 2.0);
    let a_l_envers = ligne
        .point(depart + largeur - demi_avance(avances.len() - 1))
        .x
        < ligne.point(depart + demi_avance(0)).x;
    let (origine, sens) = if a_l_envers {
        (depart + largeur, -1.0)
    } else {
        (depart, 1.0)
    };
    let mut lettres: Vec<(Pos2, f32)> = Vec::with_capacity(avances.len());
    // Angle cumulé depuis la première lettre, sans saut d'un tour.
    let (mut cumul, mut min, mut max) = (0.0_f32, 0.0_f32, 0.0_f32);
    let mut parcouru = 0.0;
    for &avance in avances {
        let s = origine + sens * (parcouru + avance / 2.0);
        parcouru += avance;
        let corde = ligne.point(s + sens * DEMI_CORDE) - ligne.point(s - sens * DEMI_CORDE);
        if corde.length_sq() < 1e-6 {
            return None;
        }
        let angle = corde.angle();
        if let Some(&(_, precedent)) = lettres.last() {
            let ecart = (angle - precedent + PI).rem_euclid(TAU) - PI;
            cumul += ecart;
            min = min.min(cumul);
            max = max.max(cumul);
            if ecart.abs() > ANGLE_VOISINES_MAX || max - min > ANGLE_TOTAL_MAX {
                return None;
            }
        }
        lettres.push((ligne.point(s), angle));
    }
    Some(TexteSurLigne {
        centre: ligne.point(depart + largeur / 2.0),
        lettres,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{pos2, vec2};

    /// Dix caractères de 8 points.
    const AVANCES: [f32; 10] = [8.0; 10];

    /// Première place de chaque section.
    fn places(points: &[Pos2]) -> Vec<TexteSurLigne> {
        let ligne = LigneEcran::new(points.to_vec());
        places_possibles(&ligne, &AVANCES)
            .filter_map(|mut section| section.next())
            .collect()
    }

    #[test]
    fn les_noms_collaboratifs_sont_mis_en_clair() {
        for (brut, clair) in [
            ("CHE DE QUATRE RUELLES", "Chemin de Quatre Ruelles"),
            ("FG DE L'AUXOIS", "Faubourg de l'Auxois"),
            ("R SAINT-PHILIBERT", "Rue Saint-Philibert"),
            ("PTR D'AHUY", "Petite Rue d'Ahuy"),
            ("L'ORME", "L'Orme"),
            ("LA COMBE AUX LOUPS", "La Combe aux Loups"),
            ("RPT DE L'EUROPE", "Rond-Point de l'Europe"),
        ] {
            assert_eq!(en_clair(brut), clair);
        }
    }

    #[test]
    fn la_ban_passe_avant_le_nom_collaboratif() {
        assert_eq!(nom_de_voie("", "Rue A", "R B", ""), "Rue A");
        assert_eq!(nom_de_voie("", "", "", "R B"), "Rue B");
        assert_eq!(nom_de_voie("", "", "", ""), "");
    }

    #[test]
    fn trois_troncons_sont_soudes_meme_a_l_envers() {
        let p = |lon| LonLat { lon, lat: 47.0 };
        let troncon = |a, b| ("Rue A".to_owned(), vec![p(a), p(b)]);
        let rues = souder(vec![
            troncon(5.0, 5.1),
            troncon(5.2, 5.1),
            troncon(5.2, 5.3),
        ]);
        assert_eq!(rues.len(), 1);
        let mut longitudes: Vec<f64> = rues[0].ligne.iter().map(|p| p.lon).collect();
        if longitudes[0] > longitudes[3] {
            longitudes.reverse();
        }
        assert_eq!(longitudes, [5.0, 5.1, 5.2, 5.3]);
    }

    #[test]
    fn sur_une_droite_le_texte_est_centre_et_droit() {
        let places = places(&[pos2(0.0, 50.0), pos2(200.0, 50.0)]);
        assert_eq!(places.len(), 1);
        assert_eq!(places[0].centre, pos2(100.0, 50.0));
        assert_eq!(places[0].lettres[0], (pos2(64.0, 50.0), 0.0));
        assert_eq!(places[0].lettres[9], (pos2(136.0, 50.0), 0.0));
    }

    #[test]
    fn une_ligne_tracee_vers_la_gauche_se_lit_vers_la_droite() {
        let places = places(&[pos2(200.0, 50.0), pos2(0.0, 50.0)]);
        assert_eq!(places[0].lettres[0], (pos2(64.0, 50.0), 0.0));
        assert_eq!(places[0].lettres[9], (pos2(136.0, 50.0), 0.0));
    }

    #[test]
    fn une_ligne_trop_courte_n_a_pas_de_nom() {
        assert!(places(&[pos2(0.0, 0.0), pos2(87.0, 0.0)]).is_empty());
    }

    #[test]
    fn aucun_texte_ne_passe_par_un_angle_droit() {
        let coude = pos2(150.0, 0.0);
        let ligne = LigneEcran::new(vec![pos2(0.0, 0.0), coude, pos2(150.0, 150.0)]);
        let toutes: Vec<TexteSurLigne> = places_possibles(&ligne, &AVANCES).flatten().collect();
        assert!(!toutes.is_empty());
        for texte in toutes {
            // Toutes les lettres sur la même branche du coude.
            let avant = texte.lettres.iter().all(|(p, _)| p.y.abs() < 1e-3);
            let apres = texte
                .lettres
                .iter()
                .all(|(p, _)| (p.x - 150.0).abs() < 1e-3);
            assert!(avant || apres);
        }
    }

    #[test]
    fn une_longue_ligne_est_nommee_plusieurs_fois() {
        let places = places(&[pos2(0.0, 0.0), pos2(2000.0, 0.0)]);
        assert_eq!(places.len(), 4);
        for paire in places.windows(2) {
            assert!(paire[0].centre.distance(paire[1].centre) > ECART_MEME_NOM);
        }
    }

    #[test]
    fn les_lettres_suivent_le_deplacement_de_la_ligne() {
        let points = [pos2(0.0, 0.0), pos2(100.0, 20.0), pos2(200.0, 30.0)];
        let deplacement = vec2(-37.0, 512.0);
        let avant = places(&points);
        let apres = places(&points.map(|p| p + deplacement));
        assert_eq!(avant[0].lettres.len(), 10);
        for (a, b) in avant[0].lettres.iter().zip(&apres[0].lettres) {
            assert!((a.0 + deplacement).distance(b.0) < 1e-3);
            assert!((a.1 - b.1).abs() < 1e-4);
        }
    }

    #[test]
    fn nom_de_voie_aplatit_les_retours_a_la_ligne() {
        assert_eq!(nom_de_voie("Rue\nA", "", "", ""), "Rue A");
        assert_eq!(nom_de_voie("", "", "R\r\nSAINT-JEAN", ""), "Rue Saint-Jean");
    }

    #[test]
    fn poser_refuse_un_demi_tour_a_corde_nulle() {
        let ligne = LigneEcran::new(vec![pos2(0.0, 0.0), pos2(100.0, 0.0), pos2(0.0, 0.0)]);
        assert!(poser(&ligne, &[10.0], 95.0, 10.0).is_none());
        assert!(poser(&ligne, &[], 0.0, 0.0).is_none());
    }
}
