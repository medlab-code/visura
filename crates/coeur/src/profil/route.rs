// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Route de la photo : le tronçon de la BD TOPO qui la porte, prolongé par ses voisins, orienté dans le sens de la photo,
//! avec ses carrefours et l'autre chaussée d'une route à chaussées séparées.
//!
//! Porté de `web-measures` (`py/web_chutes.py`, `py/core/roads.py`). Différence : la ligne est retournée une fois pour
//! toutes dans le sens de la photo ; « devant », « à droite » n'ont ensuite plus besoin du sens du tronçon.

use crate::repere::PointLocal;

/// Distance maximale entre la photo et la route (m).
const DISTANCE_MAX: f64 = 15.0;
/// De part et d'autre d'un point : direction locale du tronçon (m).
const TANGENTE: f64 = 10.0;
/// Écart maximal entre le tronçon de la photo et le cap (degrés) : à un carrefour, la voie qui croise peut passer plus près.
const ECART_DE_CAP: f64 = 45.0;
/// Photo sur un pont : tronçon en pont à cette distance au plus (m : demi-chaussée et précision du GPS), dans le sens de la
/// photo à cet angle près (degrés).
const PONT_DISTANCE: f64 = 8.0;
const PONT_ANGLE: f64 = 30.0;
/// Abords d'un pont (m à vol d'oiseau) : le terrain y donne le fond franchi, pas le tablier.
const PONT_ABORDS: f64 = 15.0;
/// Prolongement de la route : déviation maximale d'un tronçon au suivant (degrés), longueur ajoutée de chaque côté (m),
/// distance entre deux bouts qui se touchent (m).
const PROLONGEMENT_ANGLE: f64 = 60.0;
const PROLONGEMENT: f64 = 60.0;
const CONTACT: f64 = 2.0;
/// Autre chaussée : axe à cette distance au plus de la photo (m).
pub(super) const AUTRE_CHAUSSEE_PORTEE: f64 = 40.0;
/// Carrefour assez proche de la photo, le long de la route, pour rendre les bords peu sûrs (m) : la chaussée s'y élargit.
const CARREFOUR_PROCHE: f64 = 12.0;

/// Largeurs types de la chaussée (m) par importance de la BD TOPO, choix prudents du site faute de source : la largeur de
/// la BD TOPO n'est pas fiable.
const LARGEURS: [(&str, f64); 5] = [("1", 7.0), ("2", 7.0), ("3", 6.0), ("4", 5.5), ("5", 3.5)];
const LARGEUR_INCONNUE: f64 = 6.0;
/// Par chaussée d'une route à chaussées séparées.
const LARGEUR_CHAUSSEE_SEPAREE: f64 = 7.0;

/// Tronçon de route de la BD TOPO, en mètres autour de la photo.
#[derive(Clone, Debug, PartialEq)]
pub struct Troncon {
    pub ligne: Vec<PointLocal>,
    /// Numéro de la route, sinon nom de la voie.
    pub nom: Option<String>,
    /// Nom de la voie, même quand elle a un numéro : il est parfois celui du pont.
    pub rue: Option<String>,
    pub nature: String,
    pub importance: String,
    /// Position par rapport au sol : 1 ou plus sur un pont, négative en tunnel.
    pub niveau: i32,
    /// Voie ouverte aux véhicules, ni chemin ni voie privée.
    pub carrossable: bool,
}

impl Troncon {
    pub fn largeur_type(&self) -> f64 {
        if ["Route à 2 chaussées", "Type autoroutier"].contains(&self.nature.as_str()) {
            return LARGEUR_CHAUSSEE_SEPAREE;
        }
        LARGEURS
            .iter()
            .find(|(importance, _)| *importance == self.importance)
            .map_or(LARGEUR_INCONNUE, |&(_, largeur)| largeur)
    }

    /// Même route : même nom ou, sans nom, même nature.
    fn meme_route(&self, autre: &Self) -> bool {
        self.nom == autre.nom && (self.nom.is_some() || self.nature == autre.nature)
    }
}

/// Chaussée parallèle d'une route à chaussées séparées.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct AutreChaussee {
    pub ligne: Vec<PointLocal>,
    pub largeur: f64,
}

/// Raccordement d'une ou plusieurs voies nommées.
#[derive(Clone, Debug, PartialEq)]
pub struct Carrefour {
    /// Distance le long de la route (m), positive devant la photo.
    pub distance: f64,
    pub voies: Vec<String>,
}

/// Bout de la route prolongée : au-delà, la route s'arrête (ou continue sous un autre nom).
#[derive(Clone, Debug, PartialEq)]
pub struct Fin {
    /// Distance le long de la route (m), positive devant la photo.
    pub distance: f64,
    /// Voies nommées qui s'y raccordent.
    pub voies: Vec<String>,
}

/// Raison de l'absence de route exploitable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SansRoute {
    /// Aucun tronçon au sol à moins de 15 m.
    TropLoin,
    /// Le terrain lu serait celui du fond franchi.
    SurUnPont,
}

/// Route de la photo, orientée dans son sens.
#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    pub nom: Option<String>,
    /// Largeur type de la chaussée (m) : une hypothèse.
    pub largeur_type: f64,
    /// Un pont à 15 m au plus : le terrain peut être celui du fond franchi.
    pub abords_de_pont: bool,
    pub carrefours: Vec<Carrefour>,
    /// Les deux bouts de la ligne prolongée.
    pub fins: Vec<Fin>,
    /// Ponts et tunnels de la route (tronçons ajoutés au prolongement), avec leurs niveaux.
    pub(super) ouvrages: Vec<(i32, PointLocal, PointLocal)>,
    /// Toponymes « Pont » de la BD TOPO autour de la photo (mètres locaux) : le nom d'un pont posé sur son tronçon
    /// en pont.
    pub(super) noms_de_ponts: Vec<(PointLocal, String)>,
    pub(super) ligne: Vec<PointLocal>,
    /// Abscisse de la photo le long de la ligne (m).
    pub(super) abscisse: f64,
    pub(super) autres_chaussees: Vec<AutreChaussee>,
}

impl Route {
    /// Route de la photo, prise à l'origine du repère et regardant vers `cap` (degrés) ou, mieux, se déplaçant vers lui.
    pub fn de_la_photo(troncons: &[Troncon], cap: Option<f64>) -> Result<Self, SansRoute> {
        Ok(Self::de_la_photo_avec(troncons, cap, false, &[])?.0)
    }

    /// La même, avec « Autoriser le profil sur les ponts » : la photo posée sur un tablier donne une route qui est le
    /// pont (`near = on_deck or aligned or near`, `py/web_chutes.py::_edges`) ; le terrain lu y est le fond franchi.
    /// Renvoie aussi si la photo est posée sur un tablier : chutes et dévers n'y sont pas mesurés. `noms_de_ponts` :
    /// les toponymes « Pont » de la BD TOPO (mètres locaux), pour nommer les ouvrages.
    pub fn de_la_photo_avec(
        troncons: &[Troncon],
        cap: Option<f64>,
        ponts_autorises: bool,
        noms_de_ponts: &[(PointLocal, String)],
    ) -> Result<(Self, bool), SansRoute> {
        if !ponts_autorises && troncons.iter().any(|t| porte_sur_un_pont(t, cap)) {
            return Err(SansRoute::SurUnPont);
        }
        let pont = troncon_sur_le_pont(troncons, cap).filter(|_| ponts_autorises);
        let sur_le_pont = pont.is_some();
        let choisi = pont
            .or_else(|| troncon_de_la_photo(troncons, cap))
            .ok_or(SansRoute::TropLoin)?;
        let troncon = &troncons[choisi];
        let mut prolongee = prolonger(troncons, choisi);
        if cap.is_some_and(|cap| !va_vers(&prolongee.ligne, cap)) {
            prolongee.ligne.reverse();
        }
        let ligne = prolongee.ligne;
        let abscisse = projeter(&ligne, ORIGINE).1;
        Ok((
            Self {
                nom: troncon.nom.clone(),
                largeur_type: troncon.largeur_type(),
                abords_de_pont: troncons
                    .iter()
                    .any(|t| t.niveau > 0 && projeter(&t.ligne, ORIGINE).0 <= PONT_ABORDS),
                carrefours: carrefours(troncons, troncon, &prolongee.jonctions, &ligne, abscisse),
                fins: fins(troncons, troncon, &ligne, abscisse),
                ouvrages: prolongee.ouvrages,
                noms_de_ponts: noms_de_ponts.to_vec(),
                autres_chaussees: autres_chaussees(troncons, choisi),
                ligne,
                abscisse,
            },
            sur_le_pont,
        ))
    }

    /// Carrefour qui rend les bords peu sûrs, le plus proche de la photo.
    pub fn carrefour_proche(&self) -> Option<&Carrefour> {
        self.carrefours
            .iter()
            .filter(|c| c.distance.abs() <= CARREFOUR_PROCHE)
            .min_by(|a, b| a.distance.abs().total_cmp(&b.distance.abs()))
    }

    /// La route existe-t-elle à `le_long` mètres devant la photo ?
    pub(super) fn atteint(&self, le_long: f64) -> bool {
        (0.0..=longueur(&self.ligne)).contains(&(self.abscisse + le_long))
    }

    /// Point de l'axe à `le_long` mètres devant la photo, et vecteur unitaire vers la droite.
    pub(super) fn repere(&self, le_long: f64) -> (PointLocal, PointLocal) {
        let s = self.abscisse + le_long;
        (point_a(&self.ligne, s), droite_a(&self.ligne, s))
    }
}

const ORIGINE: PointLocal = PointLocal {
    est: 0.0,
    nord: 0.0,
};

fn porte_sur_un_pont(troncon: &Troncon, cap: Option<f64>) -> bool {
    if troncon.niveau <= 0 {
        return false;
    }
    let (distance, s) = projeter(&troncon.ligne, ORIGINE);
    distance <= PONT_DISTANCE
        && cap.is_none_or(|cap| {
            direction(&troncon.ligne, s).is_none_or(|d| ecart_d_axe(d, cap) <= PONT_ANGLE)
        })
}

/// Le tronçon en pont sous la photo, le plus proche : celui sur lequel elle est posée quand le profil y est autorisé.
pub(crate) fn troncon_sur_le_pont(troncons: &[Troncon], cap: Option<f64>) -> Option<usize> {
    troncons
        .iter()
        .enumerate()
        .filter(|(_, t)| porte_sur_un_pont(t, cap))
        .min_by(|a, b| {
            projeter(&a.1.ligne, ORIGINE)
                .0
                .total_cmp(&projeter(&b.1.ligne, ORIGINE).0)
        })
        .map(|(i, _)| i)
}

/// Tronçon au sol le plus proche parmi ceux orientés comme la photo ; à défaut, le plus proche.
fn troncon_de_la_photo(troncons: &[Troncon], cap: Option<f64>) -> Option<usize> {
    let mut proche: Option<(f64, usize)> = None;
    let mut aligne: Option<(f64, usize)> = None;
    for (i, troncon) in troncons.iter().enumerate().filter(|(_, t)| t.niveau == 0) {
        let (distance, s) = projeter(&troncon.ligne, ORIGINE);
        if distance > DISTANCE_MAX {
            continue;
        }
        let meilleur = |actuel: Option<(f64, usize)>| actuel.is_none_or(|(d, _)| distance < d);
        if meilleur(proche) {
            proche = Some((distance, i));
        }
        let dans_le_sens = cap.is_none_or(|cap| {
            direction(&troncon.ligne, s).is_some_and(|d| ecart_d_axe(d, cap) <= ECART_DE_CAP)
        });
        if dans_le_sens && meilleur(aligne) {
            aligne = Some((distance, i));
        }
    }
    aligne.or(proche).map(|(_, i)| i)
}

struct Prolongee {
    ligne: Vec<PointLocal>,
    /// Bouts des tronçons mis bout à bout.
    jonctions: Vec<PointLocal>,
    /// Tronçons en pont ou en tunnel ajoutés au prolongement : (niveau, bout du raccord, bout de sortie).
    ouvrages: Vec<(i32, PointLocal, PointLocal)>,
}

/// Ligne du tronçon prolongée à chaque bout par les tronçons de la même route qui s'y raccordent.
fn prolonger(troncons: &[Troncon], choisi: usize) -> Prolongee {
    let depart = &troncons[choisi];
    if depart.ligne.len() < 2 {
        return Prolongee {
            ligne: Vec::new(),
            jonctions: Vec::new(),
            ouvrages: Vec::new(),
        };
    }
    let mut ligne = depart.ligne.clone();
    let mut jonctions = vec![ligne[0], ligne[ligne.len() - 1]];
    let mut ouvrages = Vec::new();
    // Le pont sur lequel la photo est posée est un ouvrage de la route (le site l'ajoute à la main, `_edges`)
    if depart.niveau > 0 {
        ouvrages.push((depart.niveau, ligne[0], ligne[ligne.len() - 1]));
    }
    // Communs aux deux bouts : sur une boucle, un tronçon ne prolonge la route que d'un côté.
    let mut restants: Vec<&Troncon> = troncons
        .iter()
        .enumerate()
        .filter(|&(i, t)| i != choisi && t.meme_route(depart))
        .map(|(_, t)| t)
        .collect();
    for _ in 0..2 {
        // Le second passage prolonge l'autre bout
        ligne.reverse();
        let mut ajoute = 0.0;
        while ajoute < PROLONGEMENT
            && let Some((rang, suite)) = suite_de_la_route(&ligne, &restants)
        {
            let niveau = restants[rang].niveau;
            restants.remove(rang);
            jonctions.push(suite[suite.len() - 1]);
            ajoute += distance(ligne[ligne.len() - 1], suite[1]) + longueur(&suite[1..]);
            // Le MNT donne sous un pont le fond franchi, sous un tunnel le dessus : rendus à part.
            if niveau != 0 {
                ouvrages.push((niveau, suite[0], suite[suite.len() - 1]));
            }
            ligne.extend_from_slice(&suite[1..]);
        }
    }
    Prolongee {
        ligne,
        jonctions,
        ouvrages,
    }
}

/// Parmi `candidats`, celui qui continue le mieux la ligne dans son alignement, orienté depuis le bout de celle-ci.
fn suite_de_la_route(
    ligne: &[PointLocal],
    candidats: &[&Troncon],
) -> Option<(usize, Vec<PointLocal>)> {
    if ligne.len() < 2 {
        return None;
    }
    let bout = ligne[ligne.len() - 1];
    let sens = vecteur(ligne[ligne.len() - 2], bout);
    let mut meilleur: Option<(f64, usize, Vec<PointLocal>)> = None;
    for (rang, candidat) in candidats.iter().enumerate() {
        if candidat.ligne.len() < 2 {
            continue;
        }
        let mut suite = candidat.ligne.clone();
        if distance(suite[0], bout) > CONTACT {
            suite.reverse();
            if distance(suite[0], bout) > CONTACT {
                continue;
            }
        }
        let alignement = cosinus(sens, vecteur(suite[0], suite[1]));
        if alignement >= PROLONGEMENT_ANGLE.to_radians().cos()
            && meilleur.as_ref().is_none_or(|(a, ..)| alignement > *a)
        {
            meilleur = Some((alignement, rang, suite));
        }
    }
    meilleur.map(|(_, rang, suite)| (rang, suite))
}

/// Raccordements de voies carrossables nommées aux jonctions de la route, hors de ses deux bouts.
fn carrefours(
    troncons: &[Troncon],
    route: &Troncon,
    jonctions: &[PointLocal],
    ligne: &[PointLocal],
    abscisse: f64,
) -> Vec<Carrefour> {
    if ligne.is_empty() {
        return Vec::new();
    }
    let bouts = [ligne[0], ligne[ligne.len() - 1]];
    let touche = |points: &[PointLocal], p: PointLocal| {
        let (Some(&premier), Some(&dernier)) = (points.first(), points.last()) else {
            return false;
        };
        distance(premier, p) <= CONTACT || distance(dernier, p) <= CONTACT
    };
    jonctions
        .iter()
        .filter(|&&jonction| !touche(&bouts, jonction))
        .filter_map(|&jonction| {
            let voies = voies_au(troncons, route, jonction);
            (!voies.is_empty()).then(|| Carrefour {
                distance: projeter(ligne, jonction).1 - abscisse,
                voies,
            })
        })
        .collect()
}

/// Bout de la ligne prolongée, avec les voies nommées qui s'y raccordent.
fn fins(troncons: &[Troncon], route: &Troncon, ligne: &[PointLocal], abscisse: f64) -> Vec<Fin> {
    [ligne[0], ligne[ligne.len() - 1]]
        .into_iter()
        .map(|bout| Fin {
            distance: projeter(ligne, bout).1 - abscisse,
            voies: voies_au(troncons, route, bout),
        })
        .collect()
}

/// Voies carrossables nommées qui touchent `p`, hors de la route.
fn voies_au(troncons: &[Troncon], route: &Troncon, p: PointLocal) -> Vec<String> {
    let touche = |points: &[PointLocal]| {
        let (Some(&premier), Some(&dernier)) = (points.first(), points.last()) else {
            return false;
        };
        distance(premier, p) <= CONTACT || distance(dernier, p) <= CONTACT
    };
    let mut voies: Vec<String> = troncons
        .iter()
        .filter(|t| t.niveau == 0 && t.carrossable && !t.meme_route(route))
        .filter(|t| touche(&t.ligne))
        .filter_map(|t| t.nom.clone())
        .collect();
    voies.sort();
    voies.dedup();
    voies
}

/// Tronçons au sol du même nom à portée : vérifiés travers par travers, un tronçon dans le prolongement n'étant pas une
/// autre chaussée.
fn autres_chaussees(troncons: &[Troncon], choisi: usize) -> Vec<AutreChaussee> {
    let route = &troncons[choisi];
    troncons
        .iter()
        .enumerate()
        .filter(|&(i, t)| i != choisi && t.niveau == 0 && t.nom.is_some() && t.nom == route.nom)
        .filter(|(_, t)| projeter(&t.ligne, ORIGINE).0 <= AUTRE_CHAUSSEE_PORTEE)
        .map(|(_, t)| AutreChaussee {
            ligne: t.ligne.clone(),
            largeur: t.largeur_type(),
        })
        .collect()
}

/// La ligne va-t-elle vers `cap` (à 90° près) au droit de la photo ?
fn va_vers(ligne: &[PointLocal], cap: f64) -> bool {
    let s = projeter(ligne, ORIGINE).1;
    direction(ligne, s).is_none_or(|d| ((d - cap + 180.0).rem_euclid(360.0) - 180.0).abs() <= 90.0)
}

// ---------------------------------------------------------------------------------------------------------------
// Géométrie d'une polyligne
// ---------------------------------------------------------------------------------------------------------------

fn vecteur(a: PointLocal, b: PointLocal) -> PointLocal {
    PointLocal {
        est: b.est - a.est,
        nord: b.nord - a.nord,
    }
}

pub(super) fn scalaire(a: PointLocal, b: PointLocal) -> f64 {
    a.est * b.est + a.nord * b.nord
}

fn norme(v: PointLocal) -> f64 {
    v.est.hypot(v.nord)
}

/// Cosinus de l'angle entre deux vecteurs, 0 si l'un est nul.
fn cosinus(a: PointLocal, b: PointLocal) -> f64 {
    let produit = norme(a) * norme(b);
    if produit == 0.0 {
        0.0
    } else {
        scalaire(a, b) / produit
    }
}

fn distance(a: PointLocal, b: PointLocal) -> f64 {
    norme(vecteur(a, b))
}

pub(crate) fn longueur(ligne: &[PointLocal]) -> f64 {
    ligne.windows(2).map(|c| distance(c[0], c[1])).sum()
}

/// Distance de `p` à la ligne et abscisse curviligne du point le plus proche (m).
pub(crate) fn projeter(ligne: &[PointLocal], p: PointLocal) -> (f64, f64) {
    let mut meilleur = (f64::INFINITY, 0.0);
    let mut parcouru = 0.0;
    for cote in ligne.windows(2) {
        let (a, ab) = (cote[0], vecteur(cote[0], cote[1]));
        let l = norme(ab);
        if l == 0.0 {
            continue;
        }
        let t = (scalaire(vecteur(a, p), ab) / (l * l)).clamp(0.0, 1.0);
        let pied = PointLocal {
            est: a.est + t * ab.est,
            nord: a.nord + t * ab.nord,
        };
        let d = distance(pied, p);
        if d < meilleur.0 {
            meilleur = (d, parcouru + t * l);
        }
        parcouru += l;
    }
    meilleur
}

/// Point de la ligne à l'abscisse `s`, bornée à ses bouts.
pub(crate) fn point_a(ligne: &[PointLocal], s: f64) -> PointLocal {
    let mut parcouru = 0.0;
    for cote in ligne.windows(2) {
        let ab = vecteur(cote[0], cote[1]);
        let l = norme(ab);
        if l > 0.0 && parcouru + l >= s {
            let t = ((s - parcouru) / l).max(0.0);
            return PointLocal {
                est: cote[0].est + t * ab.est,
                nord: cote[0].nord + t * ab.nord,
            };
        }
        parcouru += l;
    }
    ligne[ligne.len() - 1]
}

/// Vecteur unitaire vers la droite de la ligne à l'abscisse `s`, lu sur 1 m de part et d'autre.
pub(crate) fn droite_a(ligne: &[PointLocal], s: f64) -> PointLocal {
    let sens = vecteur(point_a(ligne, s - 1.0), point_a(ligne, s + 1.0));
    let l = norme(sens);
    if l == 0.0 {
        return PointLocal {
            est: 1.0,
            nord: 0.0,
        };
    }
    PointLocal {
        est: sens.nord / l,
        nord: -sens.est / l,
    }
}

/// Cap (degrés) de la ligne autour de l'abscisse `s`, `None` sur un tronçon de moins de 1 m.
fn direction(ligne: &[PointLocal], s: f64) -> Option<f64> {
    let v = vecteur(point_a(ligne, s - TANGENTE), point_a(ligne, s + TANGENTE));
    (norme(v) >= 1.0).then(|| v.est.atan2(v.nord).to_degrees())
}

/// Écart entre deux directions de droite (degrés, 0 à 90).
fn ecart_d_axe(a: f64, b: f64) -> f64 {
    let d = (a - b).rem_euclid(180.0);
    d.min(180.0 - d)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ligne(points: &[(f64, f64)]) -> Vec<PointLocal> {
        points
            .iter()
            .map(|&(est, nord)| PointLocal { est, nord })
            .collect()
    }

    fn troncon(nom: Option<&str>, points: &[(f64, f64)]) -> Troncon {
        Troncon {
            ligne: ligne(points),
            nom: nom.map(str::to_owned),
            rue: None,
            nature: "Route à 1 chaussée".to_owned(),
            importance: "4".to_owned(),
            niveau: 0,
            carrossable: true,
        }
    }

    fn pont(nom: &str, points: &[(f64, f64)]) -> Troncon {
        Troncon {
            niveau: 1,
            ..troncon(Some(nom), points)
        }
    }

    #[test]
    fn a_un_carrefour_la_route_est_celle_du_sens_de_la_photo() {
        let troncons = [
            troncon(Some("D16"), &[(-50.0, 1.0), (50.0, 1.0)]),
            troncon(Some("D70"), &[(3.0, -50.0), (3.0, 50.0)]),
        ];
        let route = Route::de_la_photo(&troncons, Some(5.0)).unwrap();
        assert_eq!(route.nom.as_deref(), Some("D70"));
        // Cap à 50° des deux : la plus proche
        let route = Route::de_la_photo(&troncons[..1], Some(5.0)).unwrap();
        assert_eq!(route.nom.as_deref(), Some("D16"));
    }

    #[test]
    fn route_trop_loin_ou_photo_sur_un_pont() {
        let loin = [troncon(Some("D70"), &[(15.5, -50.0), (15.5, 50.0)])];
        assert_eq!(Route::de_la_photo(&loin, None), Err(SansRoute::TropLoin));
        let dessus = [pont("D70", &[(2.0, -20.0), (2.0, 20.0)])];
        assert_eq!(
            Route::de_la_photo(&dessus, Some(0.0)),
            Err(SansRoute::SurUnPont)
        );
        // Le pont qui passe au-dessus en travers n'est pas celui de la photo
        let dessous = [
            troncon(Some("D70"), &[(2.0, -50.0), (2.0, 50.0)]),
            pont("A38", &[(-20.0, 0.0), (20.0, 0.0)]),
        ];
        let route = Route::de_la_photo(&dessous, Some(0.0)).unwrap();
        assert!(route.abords_de_pont);
        // Autorisé : la photo posée sur un tablier donne une route qui est le pont, ouvrage de la route
        let dessus = [
            troncon(Some("D16"), &[(0.0, -50.0), (0.0, -2.0)]),
            pont("D16", &[(0.0, -2.0), (0.0, 30.0)]),
        ];
        assert_eq!(
            Route::de_la_photo_avec(&dessus, Some(0.0), false, &[]),
            Err(SansRoute::SurUnPont)
        );
        let (route, sur_le_pont) = Route::de_la_photo_avec(&dessus, Some(0.0), true, &[]).unwrap();
        assert!(sur_le_pont);
        assert_eq!(route.nom.as_deref(), Some("D16"));
        assert!(route.abords_de_pont);
        // Le pont de la photo, de son début à sa fin, couvre la photo
        assert_eq!(route.ouvrages.len(), 1);
        let (niveau, debut, fin) = route.ouvrages[0];
        assert_eq!(niveau, 1);
        let s = |p: PointLocal| projeter(&route.ligne, p).1 - route.abscisse;
        assert!((s(debut) + 2.0).abs() < 1e-9 && (s(fin) - 30.0).abs() < 1e-9);
        // Hors pont, l'autorisation ne change rien : la route reste le tronçon au sol
        let (route, sur_le_pont) = Route::de_la_photo_avec(&dessous, Some(0.0), true, &[]).unwrap();
        assert!(!sur_le_pont);
        assert_eq!(route.nom.as_deref(), Some("D70"));
        assert!(route.ouvrages.is_empty());
    }

    #[test]
    fn la_ligne_est_orientee_dans_le_sens_de_la_photo() {
        let troncons = [troncon(Some("D70"), &[(-2.0, 50.0), (-2.0, -50.0)])];
        for (cap, droite) in [(0.0, 1.0), (180.0, -1.0)] {
            let route = Route::de_la_photo(&troncons, Some(cap)).unwrap();
            let (axe, vers_la_droite) = route.repere(10.0);
            assert!((vers_la_droite.est - droite).abs() < 1e-12, "cap {cap}");
            assert!((axe.nord - 10.0 * droite).abs() < 1e-9, "cap {cap}");
        }
    }

    #[test]
    fn la_route_est_prolongee_dans_l_alignement() {
        let troncons = [
            troncon(Some("D70"), &[(0.0, -5.0), (0.0, 5.0)]),
            troncon(Some("D70"), &[(40.0, 10.0), (0.0, 5.0)]), // tourne de 83° : écarté
            troncon(Some("D70"), &[(5.0, 30.0), (0.0, 5.0)]),  // pris, à rebours
            troncon(Some("D70"), &[(5.0, 30.0), (5.0, 130.0)]),
            troncon(Some("D70"), &[(5.0, 130.0), (5.0, 150.0)]), // au-delà de 60 m ajoutés
            troncon(Some("D16"), &[(0.0, -5.0), (0.0, -50.0)]),  // autre route
        ];
        let route = Route::de_la_photo(&troncons, Some(0.0)).unwrap();
        assert_eq!(
            route.ligne,
            ligne(&[(0.0, -5.0), (0.0, 5.0), (5.0, 30.0), (5.0, 130.0)])
        );
        assert!(route.atteint(-5.0) && !route.atteint(-5.1));
    }

    #[test]
    fn sur_une_boucle_un_troncon_ne_sert_qu_une_fois() {
        // Octogone d'environ 49 m de tour : le parcours d'un côté revient au départ
        let sommet = |k: usize| {
            let angle = (k as f64 * 45.0).to_radians();
            (8.0 * angle.cos(), 8.0 * angle.sin())
        };
        let mut troncons: Vec<Troncon> = (0..8)
            .map(|k| troncon(Some("D70"), &[sommet(k), sommet(k + 1)]))
            .collect();
        troncons[4].niveau = 1;
        let boucle = prolonger(&troncons, 0);
        assert_eq!(boucle.ligne.len(), 9, "8 côtés, chacun une fois");
        assert_eq!(boucle.ouvrages.len(), 1);
    }

    #[test]
    fn le_carrefour_est_compte_devant_la_photo() {
        let mut troncons = vec![
            troncon(Some("D16"), &[(0.0, -6.0), (0.0, -80.0)]),
            troncon(Some("D16"), &[(0.0, -6.0), (0.0, 60.0)]),
            troncon(Some("D18"), &[(0.0, -6.0), (40.0, -6.0)]),
            troncon(None, &[(0.0, -6.0), (-40.0, -6.0)]),
        ];
        let route = Route::de_la_photo(&troncons, Some(180.0)).unwrap();
        let carrefour = route.carrefour_proche().unwrap();
        assert!((carrefour.distance - 6.0).abs() < 1e-9);
        assert_eq!(carrefour.voies, ["D18"]);
        // Une voie non carrossable ne fait pas un carrefour
        troncons[2].carrossable = false;
        let route = Route::de_la_photo(&troncons, Some(180.0)).unwrap();
        assert!(route.carrefours.is_empty());
    }

    #[test]
    fn carrefour_au_dela_de_douze_metres() {
        let troncons = [
            troncon(Some("D16"), &[(0.0, 20.0), (0.0, -80.0)]),
            troncon(Some("D16"), &[(0.0, 20.0), (0.0, 60.0)]),
            troncon(Some("D18"), &[(0.0, 20.0), (40.0, 20.0)]),
        ];
        let route = Route::de_la_photo(&troncons, Some(0.0)).unwrap();
        assert_eq!(route.carrefours.len(), 1);
        assert_eq!(route.carrefour_proche(), None);
    }

    #[test]
    fn largeurs_types() {
        let mut t = troncon(None, &[(0.0, 0.0), (0.0, 1.0)]);
        assert_eq!(t.largeur_type(), 5.5);
        t.importance = String::new();
        assert_eq!(t.largeur_type(), 6.0);
        t.nature = "Type autoroutier".to_owned();
        assert_eq!(t.largeur_type(), 7.0);
    }

    #[test]
    fn un_troncon_degenere_ne_fait_pas_paniquer() {
        let troncons = [
            troncon(Some("D16"), &[(0.0, 0.0), (0.0, 40.0)]),
            troncon(Some("D16"), &[]),
            troncon(Some("D18"), &[(0.0, 20.0)]),
        ];
        assert!(Route::de_la_photo(&troncons, Some(0.0)).is_ok());
        assert!(prolonger(&troncons, 1).ligne.is_empty());
        assert!(suite_de_la_route(&[], &[]).is_none());
    }
}
