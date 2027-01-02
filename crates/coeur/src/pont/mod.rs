// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Pont sous la photo : ses tronçons, son nom et ce qu'il franchit, d'après la BD TOPO, en mètres autour de la photo.
//!
//! Porté de `web-measures` (`py/web_ponts.py` : `_bridge_fall`, `_bridge_chain`, `_crossed`, `_named_bridge`).

pub mod chute;
pub mod noms;
pub mod terrain;

use crate::profil::{Troncon, projeter, troncon_sur_le_pont};
use crate::repere::PointLocal;

/// Tronçons en pont bout à bout : un pont coupé en plusieurs tronçons (m).
const CONTACT: f64 = 1.0;
/// Contact aussi près d'un bout du pont : un raccordement, pas un franchissement (m).
const BOUT: f64 = 2.0;
/// Distance maximale entre la photo et la ligne de l'ouvrage qui donne son nom au pont (m).
const PORTEE_DU_NOM: f64 = 25.0;

/// Cours d'eau ou voie ferrée de la BD TOPO.
#[derive(Clone, Debug, PartialEq)]
pub struct Voie {
    pub ligne: Vec<PointLocal>,
    /// Nom du cours d'eau, ou nature de la voie ferrée.
    pub nom: Option<String>,
    /// Position par rapport au sol.
    pub niveau: i32,
}

/// Ce que la BD TOPO donne autour du pont, en plus des routes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Alentours {
    pub eaux: Vec<Voie>,
    pub voies_ferrees: Vec<Voie>,
    /// Lignes des ouvrages nommés, avec leur nom.
    pub ouvrages: Vec<(Vec<PointLocal>, String)>,
}

/// Comment le pont s'appelle et ce qu'il franchit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identite {
    /// « Pont de France (D905) », « Pont de la D111 », sinon « Pont ».
    pub nom: String,
    /// « Au-dessus de l'Armançon » ; `None` si la BD TOPO ne montre rien dessous.
    pub franchi: Option<String>,
}

/// Rangs des tronçons du pont entier sur lequel est posée la photo prise à l'origine en regardant vers `cap`, celui de la
/// photo en premier ; `None` hors d'un pont.
pub fn sous_la_photo(troncons: &[Troncon], cap: Option<f64>) -> Option<Vec<usize>> {
    let mut pont = vec![troncon_sur_le_pont(troncons, cap)?];
    let mut rang = 0;
    while let Some(&courant) = pont.get(rang) {
        for (i, troncon) in troncons.iter().enumerate() {
            let touche = || {
                bouts(&troncon.ligne).iter().any(|a| {
                    bouts(&troncons[courant].ligne)
                        .iter()
                        .any(|b| distance(*a, *b) < CONTACT)
                })
            };
            if troncon.niveau > 0 && !pont.contains(&i) && touche() {
                pont.push(i);
            }
        }
        rang += 1;
    }
    Some(pont)
}

/// Nom du pont fait des tronçons `pont` et ce qu'il franchit.
pub fn identifier(troncons: &[Troncon], pont: &[usize], alentours: &Alentours) -> Identite {
    let nom = pont
        .iter()
        .find_map(|&i| noms::pont_nomme_par_la_rue(troncons[i].rue.as_deref()?))
        .or_else(|| ouvrage_le_plus_proche(&alentours.ouvrages));
    let route = pont
        .iter()
        .find_map(|&i| noms::numero_de_route(troncons[i].nom.as_deref()?));
    Identite {
        nom: noms::nom_complet(nom, route),
        franchi: ce_qu_il_franchit(troncons, pont, alentours),
    }
}

/// Nom de l'ouvrage dont la ligne est la plus proche de la photo, à [`PORTEE_DU_NOM`] au plus.
fn ouvrage_le_plus_proche(ouvrages: &[(Vec<PointLocal>, String)]) -> Option<String> {
    let photo = PointLocal {
        est: 0.0,
        nord: 0.0,
    };
    ouvrages
        .iter()
        .map(|(ligne, nom)| (projeter(ligne, photo).0, nom))
        .filter(|(distance, _)| *distance <= PORTEE_DU_NOM)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, nom)| nom.clone())
}

/// Ce qui passe plus bas que le pont et croise sa ligne : cours d'eau, voies ferrées, routes. Avec de l'eau, seules les
/// routes numérotées sont dites (les autres sont des chemins de berge) ; une voie sans nom ne l'est que faute de mieux.
///
/// `web-measures` ne cite que l'eau dès qu'il y en a, et tait alors la voie ferrée et la route voisines.
fn ce_qu_il_franchit(
    troncons: &[Troncon],
    pont: &[usize],
    alentours: &Alentours,
) -> Option<String> {
    let tablier =
        LigneDuPont::nouvelle(pont.iter().map(|&i| troncons[i].ligne.as_slice()).collect());
    let niveau = pont.iter().map(|&i| troncons[i].niveau).max()?;
    let franchies = |voies: &[Voie]| -> Vec<Option<String>> {
        voies
            .iter()
            .filter(|v| v.niveau < niveau && tablier.croise(&v.ligne))
            .map(|v| v.nom.clone())
            .collect()
    };
    let eaux = franchies(&alentours.eaux);
    let routes: Vec<&Troncon> = troncons
        .iter()
        .enumerate()
        .filter(|(i, t)| t.niveau < niveau && !pont.contains(i) && tablier.croise(&t.ligne))
        .map(|(_, t)| t)
        .collect();
    let mut noms: Vec<String> = eaux
        .iter()
        .flatten()
        .map(|nom| noms::cours_d_eau(nom))
        .collect();
    if noms.is_empty() && !eaux.is_empty() {
        noms.push("un cours d'eau".to_owned());
    }
    noms.extend(
        franchies(&alentours.voies_ferrees)
            .iter()
            .map(|nature| noms::voie_ferree(nature.as_deref()).to_owned()),
    );
    noms.extend(
        routes
            .iter()
            .filter_map(|t| t.nom.as_deref())
            .filter(|nom| eaux.is_empty() || noms::numero_de_route(nom).is_some())
            .filter_map(noms::route),
    );
    if noms.is_empty() {
        noms.extend(
            routes
                .iter()
                .map(|t| noms::voie_sans_nom(&t.nature).to_owned()),
        );
    }
    noms::au_dessus_de(noms)
}

/// Les lignes d'un pont et ses deux bouts, où d'autres routes se raccordent sans être franchies.
struct LigneDuPont<'a> {
    lignes: Vec<&'a [PointLocal]>,
    bouts: Vec<PointLocal>,
}

impl<'a> LigneDuPont<'a> {
    fn nouvelle(lignes: Vec<&'a [PointLocal]>) -> Self {
        let tous: Vec<PointLocal> = lignes
            .iter()
            .filter(|ligne| ligne.len() >= 2)
            .flat_map(|ligne| bouts(ligne))
            .collect();
        // Un bout partagé par deux tronçons est au milieu du pont.
        let seul =
            |p: &PointLocal| tous.iter().filter(|q| distance(*p, **q) < CONTACT).count() == 1;
        let bouts = tous.iter().copied().filter(seul).collect();
        Self { lignes, bouts }
    }

    /// `ligne` croise-t-elle le pont ailleurs qu'à ses bouts ?
    fn croise(&self, ligne: &[PointLocal]) -> bool {
        self.lignes
            .iter()
            .flat_map(|tablier| tablier.windows(2))
            .any(|t| {
                ligne.windows(2).any(|l| {
                    croisement([t[0], t[1]], [l[0], l[1]])
                        .is_some_and(|p| self.bouts.iter().all(|bout| distance(p, *bout) > BOUT))
                })
            })
    }
}

fn bouts(ligne: &[PointLocal]) -> [PointLocal; 2] {
    [ligne[0], ligne[ligne.len() - 1]]
}

fn distance(a: PointLocal, b: PointLocal) -> f64 {
    (a.est - b.est).hypot(a.nord - b.nord)
}

/// Point où deux segments se coupent ou se touchent (la BD TOPO met un sommet commun au croisement de deux niveaux) ;
/// `None` sans contact ou s'ils sont parallèles.
fn croisement([a, b]: [PointLocal; 2], [c, d]: [PointLocal; 2]) -> Option<PointLocal> {
    const TOLERANCE: f64 = 1e-9;
    let determinant = (b.est - a.est) * (d.nord - c.nord) - (b.nord - a.nord) * (d.est - c.est);
    if determinant == 0.0 {
        return None;
    }
    let t =
        ((c.est - a.est) * (d.nord - c.nord) - (c.nord - a.nord) * (d.est - c.est)) / determinant;
    let u =
        ((c.est - a.est) * (b.nord - a.nord) - (c.nord - a.nord) * (b.est - a.est)) / determinant;
    let dedans = |x: f64| (-TOLERANCE..=1.0 + TOLERANCE).contains(&x);
    (dedans(t) && dedans(u)).then_some(PointLocal {
        est: a.est + t * (b.est - a.est),
        nord: a.nord + t * (b.nord - a.nord),
    })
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

    fn troncon(nom: Option<&str>, niveau: i32, points: &[(f64, f64)]) -> Troncon {
        Troncon {
            ligne: ligne(points),
            nom: nom.map(str::to_owned),
            rue: None,
            nature: "Route à 1 chaussée".to_owned(),
            importance: "3".to_owned(),
            niveau,
            carrossable: true,
        }
    }

    /// Pont vers le nord, de 60 m, posé sur la photo.
    fn pont() -> Troncon {
        troncon(Some("D905"), 1, &[(0.0, -30.0), (0.0, 30.0)])
    }

    /// Cours d'eau est-ouest, tous les 5 m vers le nord à partir de la photo.
    fn eaux(noms: &[Option<&str>]) -> Alentours {
        Alentours {
            eaux: noms
                .iter()
                .enumerate()
                .map(|(k, nom)| Voie {
                    ligne: ligne(&[(-20.0, 5.0 * k as f64), (20.0, 5.0 * k as f64)]),
                    nom: nom.map(str::to_owned),
                    niveau: 0,
                })
                .collect(),
            ..Alentours::default()
        }
    }

    fn franchi(troncons: &[Troncon], alentours: &Alentours) -> Option<String> {
        let pont = sous_la_photo(troncons, Some(0.0)).expect("sur un pont");
        identifier(troncons, &pont, alentours).franchi
    }

    /// Cas de `tests/test_calculs_ponts.py::LibelleDuPont` de `web-measures`.
    #[test]
    fn les_cours_d_eau_franchis_sont_enumeres_sans_doublon_ni_anonyme() {
        let franchi = |noms: &[Option<&str>]| franchi(&[pont()], &eaux(noms)).unwrap();
        assert_eq!(
            franchi(&[Some("Canal de Bourgogne"), None, Some("l'Armançon"), None]),
            "Au-dessus du canal de Bourgogne et de l'Armançon"
        );
        assert_eq!(franchi(&[None, None]), "Au-dessus d'un cours d'eau");
        assert_eq!(
            franchi(&[
                Some("Canal de Bourgogne"),
                Some("l'Armançon"),
                Some("la Brenne"),
                Some("l'Armançon")
            ]),
            "Au-dessus du canal de Bourgogne, de l'Armançon et de la Brenne"
        );
    }

    #[test]
    fn la_voie_ferree_et_les_routes_plus_basses_sont_dites() {
        let dessous = [(-20.0, 5.0), (20.0, 5.0)];
        let mut troncons = vec![
            pont(),
            troncon(Some("A6"), 0, &dessous),
            troncon(Some("R DU MOULIN"), 0, &dessous),
            // Même niveau que le pont, ou à côté : pas franchies.
            troncon(Some("D1"), 1, &dessous),
            troncon(Some("D2"), 0, &[(5.0, -30.0), (5.0, 30.0)]),
            troncon(None, 0, &dessous),
        ];
        let voie_ferree = Voie {
            ligne: ligne(&dessous),
            nom: Some("Voie ferrée principale".to_owned()),
            niveau: 0,
        };
        let sans_eau = Alentours {
            voies_ferrees: vec![voie_ferree.clone()],
            ..Alentours::default()
        };
        assert_eq!(
            franchi(&troncons, &sans_eau).unwrap(),
            "Au-dessus de la voie ferrée, de l'A6 et de la rue du Moulin"
        );
        // Avec une rivière, la rue de la berge s'efface, pas la voie ferrée ni l'autoroute.
        let avec_eau = Alentours {
            voies_ferrees: vec![voie_ferree],
            ..eaux(&[Some("l'Ouche")])
        };
        assert_eq!(
            franchi(&troncons, &avec_eau).unwrap(),
            "Au-dessus de l'Ouche, de la voie ferrée et de l'A6"
        );
        troncons.drain(1..3);
        assert_eq!(
            franchi(&troncons, &Alentours::default()).unwrap(),
            "Au-dessus d'une route"
        );
        assert_eq!(franchi(&[pont()], &Alentours::default()), None);
    }

    #[test]
    fn une_route_raccordee_au_bout_du_pont_n_est_pas_franchie() {
        let quai = troncon(Some("D9"), 0, &[(-20.0, 30.0), (20.0, 30.0)]);
        assert_eq!(franchi(&[pont(), quai], &Alentours::default()), None);
    }

    #[test]
    fn le_pont_coupe_en_troncons_est_suivi_en_entier() {
        let troncons = [
            troncon(Some("D1"), 0, &[(0.0, -90.0), (0.0, -30.0)]),
            pont(),
            troncon(Some("D905"), 1, &[(0.0, 30.4), (0.0, 60.0)]),
            troncon(Some("D905"), 1, &[(0.0, 90.0), (0.0, 60.0)]),
            troncon(Some("D905"), 1, &[(0.0, 95.0), (0.0, 120.0)]),
        ];
        assert_eq!(sous_la_photo(&troncons, Some(0.0)), Some(vec![1, 2, 3]));
        // À la jonction de deux tronçons, le ruisseau est bien sous le pont.
        let alentours = Alentours {
            eaux: vec![Voie {
                ligne: ligne(&[(-20.0, 60.0), (20.0, 60.0)]),
                nom: Some("la Vouge".to_owned()),
                niveau: 0,
            }],
            ..Alentours::default()
        };
        assert_eq!(
            franchi(&troncons, &alentours).unwrap(),
            "Au-dessus de la Vouge"
        );
    }

    #[test]
    fn une_photo_prise_dessous_ou_a_cote_n_est_pas_sur_le_pont() {
        assert_eq!(sous_la_photo(&[pont()], Some(90.0)), None);
        let ecarte = troncon(Some("D905"), 1, &[(9.0, -30.0), (9.0, 30.0)]);
        assert_eq!(sous_la_photo(&[ecarte], Some(0.0)), None);
    }

    #[test]
    fn le_nom_vient_de_la_rue_puis_de_l_ouvrage_puis_de_la_route() {
        let nommer = |troncon: Troncon, ouvrages: Vec<(Vec<PointLocal>, String)>| {
            let alentours = Alentours {
                ouvrages,
                ..Alentours::default()
            };
            identifier(&[troncon], &[0], &alentours).nom
        };
        let ouvrage =
            |ecart: f64, nom: &str| (ligne(&[(ecart, -30.0), (ecart, 30.0)]), nom.to_owned());
        let mut rue = pont();
        rue.rue = Some("PONT DE FRANCE".to_owned());
        assert_eq!(
            nommer(rue, vec![ouvrage(1.0, "Pont Joly")]),
            "Pont de France (D905)"
        );
        assert_eq!(
            nommer(
                pont(),
                vec![ouvrage(20.0, "Pont voisin"), ouvrage(-3.0, "Pont Joly")]
            ),
            "Pont Joly (D905)"
        );
        assert_eq!(
            nommer(pont(), vec![ouvrage(26.0, "Pont voisin")]),
            "Pont de la D905"
        );
        let anonyme = troncon(Some("R DE PARIS"), 1, &[(0.0, -30.0), (0.0, 30.0)]);
        assert_eq!(nommer(anonyme, Vec::new()), "Pont");
    }
}
