// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Tracé d'une tuile du filaire, préparé une fois pour toutes : sommets déjà projetés, lignes simplifiées, passages
//! répétés sur une même route réduits à un seul.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

use geo::geodesie::LonLat;
use services::mvt::{CoucheMvt, GeometrieMvt};

use crate::filtres::FiltrePhotos;

/// Position en Mercator : le monde entier va de 0 à 1, x vers l'est et y vers le sud.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PointMercator {
    pub x: f64,
    pub y: f64,
}

pub fn en_mercator(p: LonLat) -> PointMercator {
    PointMercator {
        x: p.lon / 360.0 + 0.5,
        y: 0.5 - p.lat.to_radians().tan().asinh() / std::f64::consts::TAU,
    }
}

/// Ligne et son emprise, qui sert à écarter vite ce qui est hors de l'écran.
#[derive(Debug, PartialEq)]
pub struct Ligne {
    pub sommets: Vec<PointMercator>,
    pub min: PointMercator,
    pub max: PointMercator,
}

impl Ligne {
    fn new(sommets: Vec<PointMercator>) -> Self {
        let borne = |choix: fn(f64, f64) -> f64| {
            sommets
                .iter()
                .copied()
                .reduce(|a, b| PointMercator {
                    x: choix(a.x, b.x),
                    y: choix(a.y, b.y),
                })
                .unwrap_or_default()
        };
        Self {
            min: borne(f64::min),
            max: borne(f64::max),
            sommets,
        }
    }
}

#[derive(Default)]
pub struct TraceTuile {
    pub lignes: Vec<Ligne>,
    pub photos: Vec<PointMercator>,
}

impl TraceTuile {
    /// Prépare les séquences et les photos d'une tuile. `pas` : écart en dessous duquel deux sommets se confondent ;
    /// `None` garde tout. Seules les entités acceptées par `filtre` sont gardées.
    pub fn preparer(couches: &[CoucheMvt], pas: Option<f64>, filtre: &FiltrePhotos) -> Self {
        let mut trace = Self::default();
        let mut simplifieur = pas.map(Simplifieur::new);
        for couche in couches {
            for entite in couche
                .entites
                .iter()
                .filter(|entite| filtre.accepte_entite_mvt(&couche.nom, entite))
            {
                match (couche.nom.as_str(), &entite.geometrie) {
                    ("sequences", GeometrieMvt::Lignes(lignes)) => {
                        for ligne in lignes.iter().filter(|ligne| ligne.len() >= 2) {
                            let sommets = ligne.iter().map(|&p| en_mercator(p)).collect();
                            match &mut simplifieur {
                                Some(simplifieur) => {
                                    simplifieur.ajouter(sommets, &mut trace.lignes);
                                }
                                None => trace.lignes.push(Ligne::new(sommets)),
                            }
                        }
                    }
                    ("pictures", GeometrieMvt::Points(points)) => {
                        trace.photos.extend(points.iter().map(|&p| en_mercator(p)));
                    }
                    _ => {}
                }
            }
        }
        trace
    }
}

type Case = (i64, i64);

/// Réunit les sommets d'une même case d'une grille, puis ne garde chaque segment qu'une fois.
struct Simplifieur {
    pas: f64,
    /// Premier sommet rencontré dans chaque case : il représente tous les autres.
    representants: HashMap<Case, PointMercator>,
    segments: HashSet<(Case, Case)>,
}

impl Simplifieur {
    fn new(pas: f64) -> Self {
        Self {
            pas,
            representants: HashMap::new(),
            segments: HashSet::new(),
        }
    }

    fn case(&self, p: PointMercator) -> Case {
        ((p.x / self.pas) as i64, (p.y / self.pas) as i64)
    }

    fn ajouter(&mut self, sommets: Vec<PointMercator>, lignes: &mut Vec<Ligne>) {
        let mut cases: Vec<Case> = sommets.iter().map(|&p| self.case(p)).collect();
        let seule = cases[0];
        if cases.iter().all(|&case| case == seule) {
            // Séquence plus petite qu'une case : gardée telle quelle si rien d'autre ne la montre.
            if let Entry::Vacant(libre) = self.representants.entry(seule) {
                libre.insert(sommets[0]);
                lignes.push(Ligne::new(vec![sommets[0], sommets[sommets.len() - 1]]));
            }
            return;
        }
        for (&case, &sommet) in cases.iter().zip(&sommets) {
            self.representants.entry(case).or_insert(sommet);
        }
        cases.dedup();
        let mut morceau: Vec<PointMercator> = Vec::new();
        for paire in cases.windows(2) {
            let (a, b) = (paire[0], paire[1]);
            if self.segments.insert((a.min(b), a.max(b))) {
                if morceau.is_empty() {
                    morceau.push(self.representants[&a]);
                }
                morceau.push(self.representants[&b]);
            } else if !morceau.is_empty() {
                lignes.push(Ligne::new(std::mem::take(&mut morceau)));
            }
        }
        if !morceau.is_empty() {
            lignes.push(Ligne::new(morceau));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn points(coordonnees: &[(f64, f64)]) -> Vec<PointMercator> {
        coordonnees
            .iter()
            .map(|&(x, y)| PointMercator { x, y })
            .collect()
    }

    fn simplifier(entrees: &[&[(f64, f64)]]) -> Vec<Ligne> {
        let mut simplifieur = Simplifieur::new(1.0);
        let mut lignes = Vec::new();
        for entree in entrees {
            simplifieur.ajouter(points(entree), &mut lignes);
        }
        lignes
    }

    use services::mvt::EntiteMvt;

    use crate::filtres::Producteur;

    fn entite(compte: Option<&str>) -> EntiteMvt {
        EntiteMvt {
            geometrie: GeometrieMvt::Points(Vec::new()),
            attributs: compte
                .map(|c| HashMap::from([("account_id".to_owned(), c.to_owned())]))
                .unwrap_or_default(),
        }
    }

    fn filtre_compte(id: &str) -> FiltrePhotos {
        FiltrePhotos {
            producteur: Some(Producteur {
                id: id.to_owned(),
                nom: id.to_owned(),
            }),
            ..FiltrePhotos::default()
        }
    }

    #[test]
    fn la_tuile_ne_garde_que_les_photos_du_compte() {
        let photo = |compte| {
            let mut e = entite(Some(compte));
            e.geometrie = GeometrieMvt::Points(vec![LonLat {
                lon: 5.0,
                lat: 47.0,
            }]);
            e
        };
        let couches = [CoucheMvt {
            nom: "pictures".to_owned(),
            entites: vec![photo("a"), photo("b")],
        }];
        assert_eq!(
            TraceTuile::preparer(&couches, None, &filtre_compte("a"))
                .photos
                .len(),
            1
        );
        assert_eq!(
            TraceTuile::preparer(&couches, None, &FiltrePhotos::default())
                .photos
                .len(),
            2
        );
    }

    #[test]
    fn la_tuile_filtre_par_date_gps_et_sequence() {
        let mut ok = entite(Some("a"));
        ok.geometrie = GeometrieMvt::Points(vec![LonLat {
            lon: 5.0,
            lat: 47.0,
        }]);
        ok.attributs
            .insert("ts".to_owned(), "2025-05-10T10:00:00Z".to_owned());
        ok.attributs
            .insert("gps_accuracy".to_owned(), "1.5".to_owned());
        ok.attributs
            .insert("first_sequence".to_owned(), "seq-1".to_owned());

        let mut hors_gps = ok.clone();
        hors_gps
            .attributs
            .insert("gps_accuracy".to_owned(), "3.5".to_owned());

        let couches = [CoucheMvt {
            nom: "pictures".to_owned(),
            entites: vec![ok, hors_gps],
        }];
        let filtre = FiltrePhotos {
            producteur: Some(Producteur {
                id: "a".to_owned(),
                nom: "a".to_owned(),
            }),
            precision_gps_max: Some(2.0),
            type_photo: None,
            depuis: Some("2025-05-01".to_owned()),
            sequence: Some("seq-1".to_owned()),
        };
        assert_eq!(
            TraceTuile::preparer(&couches, None, &filtre).photos.len(),
            1
        );
    }

    #[test]
    fn mercator_va_de_zero_a_un() {
        let centre = en_mercator(LonLat { lon: 0.0, lat: 0.0 });
        assert!((centre.x - 0.5).abs() < 1e-12 && (centre.y - 0.5).abs() < 1e-12);
        let nord = en_mercator(LonLat {
            lon: -180.0,
            lat: 85.051_128_78,
        });
        assert!(nord.x.abs() < 1e-12 && nord.y.abs() < 1e-9);
    }

    #[test]
    fn un_second_passage_sur_la_meme_route_n_est_pas_redessine() {
        let aller: &[(f64, f64)] = &[(0.5, 0.5), (2.5, 0.5), (4.5, 0.5)];
        let retour: &[(f64, f64)] = &[(4.6, 0.6), (2.6, 0.6), (0.6, 0.6)];
        let lignes = simplifier(&[aller, retour]);
        assert_eq!(lignes.len(), 1);
        assert_eq!(lignes[0].sommets, points(aller));
        assert_eq!(lignes[0].max, PointMercator { x: 4.5, y: 0.5 });
    }

    #[test]
    fn un_embranchement_reste_relie_a_la_route_commune() {
        let lignes = simplifier(&[
            &[(0.5, 0.5), (2.5, 0.5), (4.5, 0.5)],
            &[(0.6, 0.6), (2.6, 0.6), (2.5, 3.5)],
        ]);
        assert_eq!(lignes.len(), 2);
        assert_eq!(lignes[1].sommets, points(&[(2.5, 0.5), (2.5, 3.5)]));
    }

    #[test]
    fn une_sequence_minuscule_isolee_reste_visible() {
        let lignes = simplifier(&[&[(0.2, 0.2), (0.4, 0.4)], &[(0.3, 0.3), (0.5, 0.5)]]);
        assert_eq!(lignes.len(), 1);
    }
}
