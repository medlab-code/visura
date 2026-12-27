// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Lectures d'un pont, en tâche de fond : ce que la BD TOPO montre autour de lui, puis le nuage LiDAR HD le long de son
//! tablier.

use std::collections::{HashMap, HashSet};

use coeur::pont::chute::{self, MARGE_DE_LECTURE};
use coeur::pont::terrain::{self, ChuteDuTerrain};
use coeur::pont::{Alentours, Voie};
use coeur::repere::{PointLocal, vers_geographique, vers_local};
use geo::geodesie::{LonLat, wgs84_vers_lambert93};
use services::altimetrie::{ResultatAltimetrie, SourceAltimetrie, altitudes_sol};
use services::nuage::{self, Dalle, Noeud, PointNuage};
use services::voirie::{self, LigneNommee};
use services::{ClientWeb, eau};

/// Rayon où la BD TOPO est lue autour d'une photo (m) : de quoi couvrir un grand pont.
pub const RAYON: f64 = 300.0;
/// Lectures successives le long du tablier, au plus.
const TOURS: usize = 40;
/// Mètres par degré, compté court : la zone où les dalles sont cherchées est large partout en métropole.
const METRES_PAR_DEGRE: f64 = 70_000.0;

/// Cours d'eau, voies ferrées et ouvrages nommés autour de `centre`, en mètres locaux, et `true` si tout a été lu : un
/// service muet laisse sa part vide.
pub fn alentours(client: &ClientWeb, centre: LonLat) -> (Alentours, bool) {
    let eaux = eau::cours_d_eau_autour(client, centre, RAYON);
    let voies_ferrees = voirie::voies_ferrees(client, centre, RAYON);
    let ouvrages = voirie::ouvrages_nommes(client, centre, RAYON);
    let complet = eaux.is_ok() && voies_ferrees.is_ok() && ouvrages.is_ok();
    let local = |ligne: Vec<LonLat>| ligne.into_iter().map(|p| vers_local(p, centre)).collect();
    let alentours = Alentours {
        eaux: eaux
            .unwrap_or_default()
            .into_iter()
            .map(|eau| Voie {
                ligne: local(eau.ligne),
                nom: eau.nom,
                niveau: eau.niveau,
            })
            .collect(),
        voies_ferrees: voies_ferrees
            .unwrap_or_default()
            .into_iter()
            .map(|LigneNommee { ligne, nom, niveau }| Voie {
                ligne: local(ligne),
                nom,
                niveau,
            })
            .collect(),
        ouvrages: ouvrages
            .unwrap_or_default()
            .into_iter()
            .filter_map(|ouvrage| Some((local(ouvrage.ligne), ouvrage.nom?)))
            .collect(),
    };
    (alentours, complet)
}

/// Nuage LiDAR HD lu de proche en proche autour d'un tablier.
#[derive(Default)]
struct Nuage {
    dalles: HashMap<String, Dalle>,
    rayon_interroge: f64,
    urls_dalles: Vec<String>,
    /// Blocs déjà lus : adresse de la dalle et rang du bloc dans celle-ci.
    lus: HashSet<(String, u64)>,
    points: Vec<PointNuage>,
}

/// Tablier du pont fait de `lignes` et sa hauteur de chute, d'après le nuage LiDAR HD ; `None` sans points classés pont.
/// `voisins` : les autres ponts des environs ; `photo` : une photo prise sur celui-ci. Le nuage est lu près de ce qu'on
/// connaît du tablier, jusqu'à ne plus rien trouver de nouveau : un pont peut dépasser sa ligne.
pub fn tablier_du_nuage(
    client: &ClientWeb,
    photo: LonLat,
    lignes: &[Vec<LonLat>],
    voisins: &[Vec<LonLat>],
) -> Result<Option<chute::Tablier>, String> {
    let (lignes, voisins) = (en_lambert(lignes), en_lambert(voisins));
    let centre = lambert(photo);
    let mut graines = points_le_long(&lignes);
    let mut nuage = Nuage::default();
    let mut tablier = None;
    for _ in 0..TOURS {
        if !nuage.lire_autour(client, photo, centre, &graines)? {
            break;
        }
        let Some(trouve) = chute::mesurer(&nuage.points, &lignes, &voisins) else {
            return Ok(None);
        };
        graines.clone_from(&trouve.cases);
        tablier = Some(trouve);
    }
    Ok(tablier)
}

/// Chute lue dans un modèle de terrain, et lequel : le RGE ALTI est moins précis que le LiDAR HD.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChuteLue {
    pub chute: ChuteDuTerrain,
    pub source: SourceAltimetrie,
}

/// Hauteur de chute d'après le modèle de terrain, le pont fait de `lignes` étant vu depuis `origine`.
pub fn chute_du_terrain(
    client: &ClientWeb,
    origine: LonLat,
    lignes: &[Vec<LonLat>],
    largeur: f64,
) -> Result<ChuteLue, String> {
    let locales: Vec<Vec<PointLocal>> = lignes
        .iter()
        .map(|ligne| ligne.iter().map(|p| vers_local(*p, origine)).collect())
        .collect();
    let locales: Vec<&[PointLocal]> = locales.iter().map(Vec::as_slice).collect();
    let a_lire = terrain::Lecture::preparer(&locales, largeur);
    let points: Vec<LonLat> = a_lire
        .points()
        .into_iter()
        .map(|p| vers_geographique(p, origine))
        .collect();
    let lus = altitudes_sol(client, &[points])?;
    chute_lue(&a_lire, lus.first().ok_or("aucune réponse")?)
}

/// Une chute absente est une erreur, à relire plus tard : le RGE ALTI couvre tout le pays, il manque donc une réponse.
fn chute_lue(a_lire: &terrain::Lecture, lu: &ResultatAltimetrie) -> Result<ChuteLue, String> {
    a_lire
        .mesurer(&lu.altitudes_m)
        .zip(lu.source)
        .map(|(chute, source)| ChuteLue { chute, source })
        .ok_or_else(|| "altitude du terrain non reçue".to_owned())
}

impl Nuage {
    /// Lit les blocs à [`MARGE_DE_LECTURE`] au plus des `graines` ; faux s'il n'y en avait pas de nouveau.
    fn lire_autour(
        &mut self,
        client: &ClientWeb,
        photo: LonLat,
        centre: [f64; 2],
        graines: &[[f64; 2]],
    ) -> Result<bool, String> {
        let boite = boite_autour(graines);
        let rayon = demi_cote(centre, boite);
        if rayon > self.rayon_interroge || self.urls_dalles.is_empty() {
            self.urls_dalles = nuage::dalles_autour(client, photo, rayon)?;
            self.rayon_interroge = rayon;
        }
        let mut nouveau = false;
        for url in &self.urls_dalles {
            if !self.dalles.contains_key(url) {
                let dalle = nuage::ouvrir(client, url, &|_, _| {})?;
                self.dalles.insert(url.clone(), dalle);
            }
            let dalle = &self.dalles[url];
            let blocs = nuage::noeuds_dans(client, dalle, boite, None, &|_, _| {})?;
            // Les deux niveaux les plus fins portent l'essentiel des points, comme pour l'analyse fine.
            let fin = blocs.iter().map(|bloc| bloc.profondeur).max().unwrap_or(0);
            for bloc in blocs.iter().filter(|bloc| bloc.profondeur >= fin - 1) {
                if est_proche(bloc, graines) && self.lus.insert((url.clone(), bloc.at)) {
                    let points =
                        nuage::lire_points(client, dalle, bloc, &chute::CLASSES, &|_, _| {})?;
                    self.points.extend(points);
                    nouveau = true;
                }
            }
        }
        Ok(nouveau)
    }
}

/// Points des lignes, à [`MARGE_DE_LECTURE`] au plus l'un du suivant : un long pont droit n'a parfois que ses deux bouts.
fn points_le_long(lignes: &[Vec<PointLocal>]) -> Vec<[f64; 2]> {
    let mut points = Vec::new();
    for cote in lignes.iter().flat_map(|ligne| ligne.windows(2)) {
        let (de, a) = (cote[0], cote[1]);
        let longueur = (a.est - de.est).hypot(a.nord - de.nord);
        let nombre = (longueur / MARGE_DE_LECTURE).ceil().max(1.0) as usize;
        points.extend((0..=nombre).map(|k| {
            let part = k as f64 / nombre as f64;
            [
                de.est + (a.est - de.est) * part,
                de.nord + (a.nord - de.nord) * part,
            ]
        }));
    }
    points
}

fn en_lambert(lignes: &[Vec<LonLat>]) -> Vec<Vec<PointLocal>> {
    let point = |p: &LonLat| {
        let [est, nord] = lambert(*p);
        PointLocal { est, nord }
    };
    lignes
        .iter()
        .map(|ligne| ligne.iter().map(point).collect())
        .collect()
}

fn lambert(p: LonLat) -> [f64; 2] {
    let p = wgs84_vers_lambert93(p);
    [p.x, p.y]
}

/// Boîte [ouest, sud, est, nord] des graines, avec la marge de lecture.
fn boite_autour(graines: &[[f64; 2]]) -> [f64; 4] {
    let bornes = |axe: usize| {
        let valeurs = graines.iter().map(|graine| graine[axe]);
        (
            valeurs.clone().fold(f64::INFINITY, f64::min) - MARGE_DE_LECTURE,
            valeurs.fold(f64::NEG_INFINITY, f64::max) + MARGE_DE_LECTURE,
        )
    };
    let ((ouest, est), (sud, nord)) = (bornes(0), bornes(1));
    [ouest, sud, est, nord]
}

/// Demi-côté (degrés) d'un carré autour de la photo qui contient la boîte.
fn demi_cote([x, y]: [f64; 2], [ouest, sud, est, nord]: [f64; 4]) -> f64 {
    [est - x, x - ouest, nord - y, y - sud]
        .into_iter()
        .fold(0.0, f64::max)
        / METRES_PAR_DEGRE
}

/// Le carré du bloc est-il à portée d'une graine ?
fn est_proche(bloc: &Noeud, graines: &[[f64; 2]]) -> bool {
    let ecart = |coin: f64, v: f64| (coin - v).max(v - coin - bloc.cote).max(0.0);
    graines
        .iter()
        .any(|[x, y]| ecart(bloc.coin[0], *x).hypot(ecart(bloc.coin[1], *y)) <= MARGE_DE_LECTURE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_terrain_sans_altitude_est_a_relire_et_non_un_pont_sans_chute() {
        let ligne = [0.0, 20.0].map(|nord| PointLocal { est: 0.0, nord });
        let a_lire = terrain::Lecture::preparer(&[&ligne], 6.0);
        let nombre = a_lire.points().len();
        let lu = |altitude, source| ResultatAltimetrie {
            altitudes_m: vec![altitude; nombre],
            source,
        };
        assert!(chute_lue(&a_lire, &lu(None, None)).is_err());
        let source = SourceAltimetrie::RgeAlti;
        let lue = chute_lue(&a_lire, &lu(Some(300.0), Some(source))).expect("terrain plat");
        assert_eq!((lue.chute.hauteur, lue.source), (0.0, source));
    }

    #[test]
    fn la_boite_et_le_carre_de_recherche_contiennent_le_pont() {
        let boite = boite_autour(&[[10.0, 20.0], [110.0, -30.0]]);
        assert_eq!(boite, [1.0, -39.0, 119.0, 29.0]);
        assert_eq!(demi_cote([10.0, 20.0], boite) * METRES_PAR_DEGRE, 109.0);
    }

    #[test]
    fn le_milieu_d_un_long_pont_droit_est_lu_des_le_premier_tour() {
        let ligne = [0.0, 100.0].map(|nord| PointLocal { est: 0.0, nord });
        let points = points_le_long(&[ligne.to_vec()]);
        assert_eq!(
            (points[0], points[points.len() - 1]),
            ([0.0, 0.0], [0.0, 100.0])
        );
        assert!(
            points
                .windows(2)
                .all(|p| p[1][1] - p[0][1] <= MARGE_DE_LECTURE)
        );
    }

    #[test]
    fn un_bloc_est_proche_par_son_bord() {
        let bloc = Noeud {
            profondeur: 3,
            coin: [0.0, 0.0],
            cote: 10.0,
            at: 0,
            taille: 1,
            points: 1,
        };
        assert!(est_proche(&bloc, &[[5.0, 5.0]]));
        assert!(est_proche(&bloc, &[[10.0 + MARGE_DE_LECTURE, 5.0]]));
        assert!(!est_proche(&bloc, &[[10.1 + MARGE_DE_LECTURE, 5.0]]));
    }

    /// Ponts réels de Côte-d'Or, à comparer à `web-measures` : écrit le nom, ce qui est franchi et la chute, et les points
    /// lus dans le dossier `PONTS` pour les redonner à son `bridgeHeight`.
    #[test]
    #[ignore = "réseau : BD TOPO, Panoramax et nuage LiDAR HD"]
    fn les_ponts_reels_a_comparer_au_site() {
        use crate::profil::{sens_de_la_photo, troncon_local};
        use services::panoramax::ApiPanoramax;
        let application = services::Application {
            dossier_cache: "visura",
            agent: "Visura/essais",
        };
        let (client, _) = ClientWeb::avec_cache_defaut(application);
        let site = ApiPanoramax::depuis_site(Some(services::panoramax::SITE_IGN));
        let dossier = std::env::var("PONTS").expect("dossier de sortie");
        for id in std::env::var("PHOTOS").expect("photos").split(',') {
            let photo = site.photo_par_id(&client, id).expect("photo");
            let lus = voirie::troncons_autour(&client, photo.position, RAYON).expect("tronçons");
            let troncons: Vec<_> = lus
                .iter()
                .map(|t| troncon_local(t.clone(), photo.position))
                .collect();
            let Some(pont) = coeur::pont::sous_la_photo(&troncons, sens_de_la_photo(&photo)) else {
                println!("{id} | hors d'un pont");
                continue;
            };
            let (alentours, complet) = alentours(&client, photo.position);
            let identite = coeur::pont::identifier(&troncons, &pont, &alentours);
            let lignes: Vec<_> = pont.iter().map(|&i| lus[i].ligne.clone()).collect();
            let voisins: Vec<_> = (0..lus.len())
                .filter(|i| lus[*i].niveau > 0 && !pont.contains(i))
                .map(|i| lus[i].ligne.clone())
                .collect();
            let debut = std::time::Instant::now();
            let tablier = tablier_du_nuage(&client, photo.position, &lignes, &voisins);
            println!(
                "{id} | {} | {:?} | {complet} | {:?} | {:.0} s",
                identite.nom,
                identite.franchi,
                tablier
                    .as_ref()
                    .map(|t| t.as_ref().map(|t| (t.cases.len(), t.chute))),
                debut.elapsed().as_secs_f64()
            );
            let largeur = troncons[pont[0]].largeur_type();
            let terrain = chute_du_terrain(&client, photo.position, &lignes, largeur);
            println!("    terrain : {terrain:?}");
            let mut nuage = Nuage::default();
            let graines: Vec<_> = tablier.ok().flatten().map(|t| t.cases).unwrap_or_default();
            if !graines.is_empty() {
                nuage
                    .lire_autour(&client, photo.position, lambert(photo.position), &graines)
                    .expect("nuage");
                let octets: Vec<u8> = nuage
                    .points
                    .iter()
                    .flatten()
                    .flat_map(|v| v.to_le_bytes())
                    .collect();
                std::fs::write(format!("{dossier}/{id}.f64"), octets).expect("points");
                let [x, y] = lambert(photo.position);
                std::fs::write(format!("{dossier}/{id}.txt"), format!("{x} {y}")).expect("origine");
            }
        }
    }
}
