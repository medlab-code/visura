// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Lieu d'une photo en une ligne (« D16 – PR 27 +0185 – Place de la Liberation – Pouilly-en-Auxois ») : route, point
//! de repère (PR), rue et numéro d'adresse, véloroute, écluse, lieu-dit et commune, tirés de la BD TOPO et de la base
//! adresse nationale (Géoplateforme). Logique reprise de `describe` dans `lieu.js` du site web-measures : même
//! étiquette, mêmes rayons.

use std::sync::Mutex;

use geo::Point2;
use geo::geodesie::{LonLat, wgs84_vers_lambert93};

use crate::ClientWeb;
use crate::panoramax::{distance_m, recherche_sequence_brute};
use crate::reponse;
use crate::requeteur::{
    PrRoute, abscisse_projetee_l93, cap_a_abscisse_l93, distance_l93, echapper_cql, extraire_ligne,
    parser_prs_route, point_a_abscisse_l93, requete_wfs_geojson,
};

const COUCHE_TRONCONS: &str = "BDTOPO_V3:troncon_de_route";
const COUCHE_SECTIONS_PR: &str = "BDTOPO_V3:section_de_points_de_repere";
const COUCHE_PR: &str = "BDTOPO_V3:point_de_repere";
const COUCHE_COMMUNE: &str = "BDTOPO_V3:commune";
const COUCHE_HABITATIONS: &str = "BDTOPO_V3:zone_d_habitation";
const COUCHE_CONSTRUCTIONS: &str = "BDTOPO_V3:construction_surfacique";
/// Géocodeur inverse de la Géoplateforme (`GEOCODER` de `lieu.js`).
const URL_GEOCODEUR: &str = "https://data.geopf.fr/geocodage/reverse";

/// Rayon de recherche des tronçons autour de la photo, en mètres (`REACH` de `lieu.js` : 25 m).
const RAYON_TRONCONS_M: f64 = 25.0;
/// Rayon de recherche de la section de PR de la route, en mètres (`SECTION_REACH` de `lieu.js` : 40 m).
const RAYON_SECTION_M: f64 = 40.0;
/// Écart (m) sous lequel deux tronçons de routes différentes sont jugés au même croisement (`CROSSING` de `lieu.js`).
const ECART_CROISEMENT_M: f64 = 3.0;
/// Nombre de sections de PR essayées au plus (une section sans PR numérotés fait essayer la voisine).
const SECTIONS_ESSAYEES: usize = 3;
/// Natures de tronçons où ne roule pas le véhicule de prise de vue (`NOT_DRIVEN` de `lieu.js`).
const NATURES_NON_ROULEES: [&str; 3] = ["Sentier", "Escalier", "Bac ou liaison maritime"];
const PROPRIETES_TRONCONS: &str = "nature,importance,cpx_numero,nom_voie_ban_gauche,nom_voie_ban_droite,position_par_rapport_au_sol,cpx_nature_itineraire_autre,cpx_toponyme_itineraire_autre,geometrie";

/// Photos de la séquence lues autour d'un croisement : à plus de `SUIVI_DE_M` et à moins de `SUIVI_A_M` mètres de la
/// photo (le croisement passé, routes en angle fermé comprises : D905 et A38 encore à 3 m l'une de l'autre à 30 m du
/// pont), à `SUIVI_RANGS` rangs au plus (pas les autres passages de la séquence au même endroit) : `FOLLOW_FROM`,
/// `FOLLOW_TO` et `FOLLOW_RANKS` de `lieu.js`.
const SUIVI_DE_M: f64 = 30.0;
const SUIVI_A_M: f64 = 80.0;
const SUIVI_RANGS: i64 = 40;
/// Nombre de photos demandées à Panoramax autour du croisement (`limit` de `followedRoad`).
const SUIVI_PHOTOS: usize = 500;
/// Trajet tout autour de la photo (à moins de `SUIVI_DE_M` mètres), quand la séquence change de route : photos voisines
/// qu'il faut au moins, et avance (m, en distance moyenne) qu'une route doit avoir sur les autres. Valeurs de départ.
const TRAJET_PHOTOS_MIN: usize = 2;
const TRAJET_AVANCE_M: f64 = 1.0;
/// Distance moyenne (m), avant ou après la photo, au-delà de laquelle le trajet ne suit pas une route : le long de deux voies parallèles, il ne dit
/// pas sur laquelle est la photo.
const TRAJET_ECART_MAX_M: f64 = 3.0;
/// Deux tronçons d'une route se suivent si leurs bouts sont à moins de cette distance (m).
const JONCTION_M: f64 = 0.5;

/// Distance (m) à laquelle une véloroute est cherchée (`CYCLE_REACH` de `lieu.js`) et nature de ses itinéraires.
const RAYON_VELOROUTE_M: f64 = 12.0;
const NATURE_VELOROUTE: &str = "Itinéraire cyclable";
/// Rayon (m) de recherche de l'écluse la plus proche, pour une photo prise sur une véloroute (`LOCK_REACH`).
const RAYON_ECLUSE_M: f64 = 2000.0;
/// Rayon (m) de recherche des adresses autour de la photo (`ADDRESS_REACH` de `lieu.js`) : un point d'adresse est à
/// l'entrée du bâtiment, en retrait de la chaussée.
const RAYON_ADRESSE_M: f64 = 40.0;
/// Zone d'habitation la plus proche cherchée à cette distance (m) (`HAMLET_REACH` de `lieu.js`) : ces zones suivent les
/// bâtiments au plus près, l'entrée du hameau par la route en reste souvent dehors.
const RAYON_LIEUDIT_M: f64 = 100.0;
const NATURES_HABITATION: [&str; 2] = ["Lieu-dit habité", "Quartier"];
/// Nombre d'entrées du cache des lieux (`lruSet(cache, key, …, 500)` de `lieu.js`).
const ENTREES_CACHE: usize = 500;

/// Lieu d'une photo : chaque élément est absent (`None`) quand il n'a pas été trouvé.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lieu {
    /// Numéro de la route (« D974 »).
    pub voie: Option<String>,
    /// Dernier PR passé sur la route (numéro de la route requis) et distance en mètres depuis lui le long de la route
    /// (négative avant le premier PR de la section).
    pub pr: Option<(u32, f64)>,
    /// Nom de la voie, précédé du numéro de l'adresse la plus proche dans la même rue : « 54 Avenue Raymond Poincaré ».
    pub rue: Option<String>,
    /// Véloroute suivie, hors route départementale (chemin de halage, voie verte…).
    pub veloroute: Option<String>,
    /// Écluse la plus proche, seulement sur une véloroute : « écluse n° 22 de Marigny à 250 m ».
    pub ecluse: Option<String>,
    /// Hameau ou quartier (zone d'habitation de la BD TOPO).
    pub lieudit: Option<String>,
    pub commune: Option<String>,
    /// À un croisement, la route suivie n'a pas pu être lue : la voie et ce qui en dépend peuvent être d'une autre route.
    pub voie_incertaine: bool,
    /// Faux si une requête a échoué (service saturé, réseau coupé) : l'étiquette, partielle, est à redemander.
    pub complet: bool,
}

impl Lieu {
    /// « D16 – PR 27 +0185 – Place de la Liberation – Pouilly-en-Auxois » : éléments présents, dans l'ordre route, PR,
    /// rue, véloroute, écluse, lieu-dit, commune, joints par « – » (comme `describe` de `lieu.js`) ; `None` si rien.
    pub fn texte(&self) -> Option<String> {
        let elements: Vec<String> = [
            self.voie.clone(),
            self.pr.map(|(numero, distance)| texte_pr(numero, distance)),
            self.rue.clone(),
            self.veloroute.clone(),
            self.ecluse.clone(),
            self.lieudit.clone(),
            self.commune.clone(),
        ]
        .into_iter()
        .flatten()
        .collect();
        (!elements.is_empty()).then(|| elements.join(" – "))
    }
}

/// « PR 4 +0185 » (« PR 4 -0185 » avant le PR) : distance arrondie au mètre, sur 4 chiffres au moins (`repereText`).
pub fn texte_pr(numero: u32, distance_m: f64) -> String {
    let metres = distance_m.round() as i64;
    let signe = if metres < 0 { '-' } else { '+' };
    format!("PR {numero} {signe}{:04}", metres.abs())
}

fn non_vide(texte: &str) -> Option<String> {
    (!texte.is_empty()).then(|| texte.to_owned())
}

/// Texte en minuscules, sans accents ni ponctuation ni espaces multiples (`plain` de `lieu.js`) : la BD TOPO et la
/// base adresse écrivent un nom de voie en toutes lettres (« Avenue Raymond Poincaré »), mais pas toujours pareil.
fn simplifier(texte: &str) -> String {
    let sans_accent = |c: char| match c {
        'à' | 'â' | 'ä' => 'a',
        'ç' => 'c',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'î' | 'ï' => 'i',
        'ô' | 'ö' => 'o',
        'ù' | 'û' | 'ü' => 'u',
        'ÿ' => 'y',
        autre => autre,
    };
    let minuscules: String = texte
        .chars()
        .flat_map(char::to_lowercase)
        .map(sans_accent)
        .collect();
    minuscules
        .replace('œ', "oe")
        .replace('æ', "ae")
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|mot| !mot.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Tronçon de route de la BD TOPO proche de la photo, en Lambert 93.
#[derive(Clone, Debug)]
struct Troncon {
    numero: String,
    nom: String,
    /// Importance de la BD TOPO (1 la plus forte).
    importance: u32,
    niveau: String,
    /// Faux pour un sentier, un escalier, un bac : le véhicule de prise de vue n'y roule pas.
    roulable: bool,
    /// Noms des itinéraires cyclables que porte le tronçon.
    veloroutes: Vec<String>,
    ligne: Vec<Point2>,
    /// Distance du point de référence à la ligne (m).
    distance: f64,
    /// Abscisse curviligne (m) du point de la ligne le plus proche du point de référence.
    abscisse: f64,
}

impl Troncon {
    /// Numéro de route, à défaut nom de la voie (comme `identity` de `lieu.js`).
    fn identite(&self) -> &str {
        if !self.numero.is_empty() {
            &self.numero
        } else {
            &self.nom
        }
    }

    /// Cap de la route à la photo (degrés depuis le nord, dans le sens du tracé).
    fn cap(&self) -> Option<f64> {
        cap_a_abscisse_l93(&self.ligne, self.abscisse, false)
    }
}

/// Distance (m) de `cible` à `ligne` et abscisse curviligne (m) du point le plus proche.
fn projeter(ligne: &[Point2], cible: Point2) -> (f64, f64) {
    let (abscisse, _) = abscisse_projetee_l93(ligne, cible);
    let proche = point_a_abscisse_l93(ligne, abscisse);
    (distance_l93(proche, cible), abscisse)
}

fn ligne_l93(points: &[LonLat]) -> Vec<Point2> {
    points.iter().copied().map(wgs84_vers_lambert93).collect()
}

/// Lignes (en WGS 84) d'une géométrie GeoJSON `LineString` ou `MultiLineString`.
pub(crate) fn lignes_geojson(geometrie: &serde_json::Value) -> Vec<Vec<LonLat>> {
    let coordonnees = &geometrie["coordinates"];
    match geometrie["type"].as_str() {
        Some("LineString") => extraire_ligne(coordonnees).into_iter().collect(),
        Some("MultiLineString") => coordonnees
            .as_array()
            .map(|parties| parties.iter().filter_map(extraire_ligne).collect())
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

pub(crate) fn texte_propriete(proprietes: &serde_json::Value, nom: &str) -> String {
    proprietes[nom].as_str().unwrap_or("").trim().to_owned()
}

/// Anneaux (en WGS 84) d'une géométrie GeoJSON `Polygon` ou `MultiPolygon`.
pub(crate) fn anneaux_geojson(geometrie: &serde_json::Value) -> Vec<Vec<LonLat>> {
    let coordonnees = &geometrie["coordinates"];
    match geometrie["type"].as_str() {
        Some("Polygon") => anneaux(coordonnees),
        Some("MultiPolygon") => coordonnees
            .as_array()
            .map(|polygones| polygones.iter().flat_map(anneaux).collect())
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

fn anneaux(valeur: &serde_json::Value) -> Vec<Vec<LonLat>> {
    valeur
        .as_array()
        .map(|anneaux| anneaux.iter().filter_map(extraire_ligne).collect())
        .unwrap_or_default()
}

pub(crate) fn features(json: &str) -> Result<Vec<serde_json::Value>, String> {
    let valeur: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("réponse WFS illisible : {e}"))?;
    valeur
        .get("features")
        .and_then(serde_json::Value::as_array)
        .cloned()
        .ok_or_else(|| "réponse WFS sans champ « features »".to_owned())
}

/// Numéro de route sans doublon, ordre gardé : « D905/D905 » donne « D905 ».
fn numero_route(brut: &str) -> String {
    let mut numeros: Vec<&str> = Vec::new();
    for numero in brut.split('/').map(str::trim).filter(|n| !n.is_empty()) {
        if !numeros.contains(&numero) {
            numeros.push(numero);
        }
    }
    numeros.join("/")
}

/// Noms des itinéraires cyclables d'un tronçon : la BD TOPO donne natures et noms en listes parallèles séparées par
/// « / » (une seule nature pour tous les noms si les listes n'ont pas la même longueur).
fn noms_veloroutes(proprietes: &serde_json::Value) -> Vec<String> {
    let liste = |nom: &str| -> Vec<String> {
        proprietes[nom]
            .as_str()
            .unwrap_or("")
            .split('/')
            .map(str::to_owned)
            .collect()
    };
    let natures = liste("cpx_nature_itineraire_autre");
    let noms = liste("cpx_toponyme_itineraire_autre");
    noms.iter()
        .enumerate()
        .filter(|(rang, nom)| {
            let nature = natures.get(if natures.len() == noms.len() {
                *rang
            } else {
                0
            });
            !nom.trim().is_empty() && nature.is_some_and(|n| n == NATURE_VELOROUTE)
        })
        .map(|(_, nom)| nom.trim().to_owned())
        .collect()
}

/// Tronçons lus, avec leur distance à `reference` (Lambert 93), le plus proche d'abord.
fn lire_troncons(json: &str, reference: Point2) -> Result<Vec<Troncon>, String> {
    let mut troncons = Vec::new();
    for feature in features(json)? {
        let proprietes = &feature["properties"];
        let nature = texte_propriete(proprietes, "nature");
        let nom = {
            let gauche = texte_propriete(proprietes, "nom_voie_ban_gauche");
            if gauche.is_empty() {
                texte_propriete(proprietes, "nom_voie_ban_droite")
            } else {
                gauche
            }
        };
        for points in lignes_geojson(&feature["geometry"]) {
            let ligne = ligne_l93(&points);
            let (distance, abscisse) = projeter(&ligne, reference);
            troncons.push(Troncon {
                numero: numero_route(&texte_propriete(proprietes, "cpx_numero")),
                nom: nom.clone(),
                importance: texte_propriete(proprietes, "importance")
                    .parse()
                    .unwrap_or(9),
                niveau: proprietes["position_par_rapport_au_sol"]
                    .as_str()
                    .unwrap_or("0")
                    .to_owned(),
                roulable: !NATURES_NON_ROULEES.contains(&nature.as_str()),
                veloroutes: noms_veloroutes(proprietes),
                ligne,
                distance,
                abscisse,
            });
        }
    }
    troncons.sort_by(|a, b| a.distance.total_cmp(&b.distance));
    Ok(troncons)
}

/// Écart entre deux caps, sans tenir compte du sens de circulation (0 à 90°).
fn ecart_de_cap(a: f64, b: f64) -> f64 {
    let ecart = (a - b).rem_euclid(180.0);
    ecart.min(180.0 - ecart)
}

/// Tronçons roulables à moins de `RAYON_TRONCONS_M` de la photo, à moins de `ECART_CROISEMENT_M` du plus proche
/// (lui compris), le plus proche d'abord (`candidates` de `lieu.js`). Un trottoir saisi en sentier peut passer plus
/// près de la photo que l'axe de la chaussée : d'où le tri des natures.
fn candidats(troncons: &[Troncon]) -> Vec<&Troncon> {
    let proches: Vec<&Troncon> = troncons
        .iter()
        .filter(|t| t.roulable && t.distance <= RAYON_TRONCONS_M)
        .collect();
    let Some(plus_proche) = proches.first().map(|t| t.distance) else {
        return Vec::new();
    };
    proches
        .into_iter()
        .filter(|t| t.distance <= plus_proche + ECART_CROISEMENT_M)
        .collect()
}

/// Les candidats sont-ils de routes différentes (croisement : D931 à Fixin, PR 2 +050, chemin à 0,2 m et D931 à
/// 0,5 m ; D905 sous le pont de l'A38 à Sainte-Marie-sur-Ouche, A38 à 0,1 m et D905 à 1,7 m) ?
fn est_croisement(troncons: &[Troncon]) -> bool {
    let candidats = candidats(troncons);
    candidats
        .iter()
        .any(|t| t.identite() != candidats[0].identite())
}

/// Écart angulaire (degrés) sous lequel deux routes d'un croisement sont jugées presque parallèles au cap :
/// niveau, importance et distance les départagent alors avant l'angle exact.
const ECART_CAP_PROCHE_DEG: f64 = 15.0;

/// Route de la photo parmi les tronçons triés par distance. Seuls comptent ceux de `candidats`. S'ils sont de routes
/// différentes (croisement), par ordre de préférence : la route que suit la séquence de la photo avant et après le
/// croisement, à défaut celle que longe son trajet (`suivie`, [`route_suivie_de`]) ; celle dont la direction s'approche le plus du cap de la photo
/// (ajout de Visura, quand la séquence ne tranche pas ou n'est pas connue) ; sans cap ou entre routes quasi parallèles
/// (règle de `lieu.js`), au même niveau la plus importante (importance de la BD TOPO, 1 la plus forte), à niveaux
/// différents (pont, tunnel) la plus proche.
fn choisir_troncon<'a>(
    troncons: &'a [Troncon],
    suivie: Option<&str>,
    cap_deg: Option<f64>,
) -> Option<&'a Troncon> {
    let mut candidats = candidats(troncons);
    let plus_proche = *candidats.first()?;
    if !est_croisement(troncons) {
        return Some(plus_proche);
    }
    if let Some(suivie) = suivie
        && let Some(trouve) = candidats.iter().find(|t| t.identite() == suivie)
    {
        return Some(trouve);
    }
    let mut ecart_min = None;
    if let Some(cap) = cap_deg.filter(|c| c.is_finite()) {
        let ecart = |t: &&Troncon| t.cap().map_or(f64::INFINITY, |c| ecart_de_cap(c, cap));
        let meilleur = candidats.iter().map(ecart).fold(f64::INFINITY, f64::min);
        if meilleur.is_finite() {
            candidats.retain(|t| ecart(t) <= meilleur + ECART_CAP_PROCHE_DEG);
            if candidats
                .iter()
                .all(|t| t.identite() == candidats[0].identite())
            {
                return Some(candidats[0]);
            }
            ecart_min = Some(cap);
        }
    }
    let reference = *candidats.first()?;
    if candidats.iter().all(|t| t.niveau == reference.niveau) {
        return candidats.into_iter().min_by(|a, b| {
            let cmp = a
                .importance
                .cmp(&b.importance)
                .then(a.distance.total_cmp(&b.distance));
            if let Some(cap) = ecart_min {
                let ecart = |t: &Troncon| t.cap().map_or(f64::INFINITY, |c| ecart_de_cap(c, cap));
                cmp.then_with(|| ecart(a).total_cmp(&ecart(b)))
            } else {
                cmp
            }
        });
    }
    Some(reference)
}

/// Route retenue : numéro de la BD TOPO et nom de la voie, tous deux possiblement vides.
struct Route {
    numero: String,
    nom: String,
}

impl Route {
    fn de(troncon: &Troncon) -> Self {
        Self {
            numero: troncon.numero.clone(),
            nom: troncon.nom.clone(),
        }
    }

    /// Numéro de la première route quand le tronçon en porte plusieurs (« D905/D17 »).
    fn premier_numero(&self) -> &str {
        self.numero.split('/').next().unwrap_or_default()
    }

    /// Route départementale (« D » suivi d'un chiffre) : pas de véloroute cherchée (`/^D\d/` de `lieu.js`).
    fn est_departementale(&self) -> bool {
        let mut caracteres = self.numero.chars();
        caracteres.next() == Some('D') && caracteres.next().is_some_and(|c| c.is_ascii_digit())
    }
}

/// Véloroutes du tronçon le plus proche qui en porte, à `RAYON_VELOROUTE_M` au plus (chemin, voie verte, route…, sans
/// les itinéraires de randonnée), noms joints par « / » sans doublon (`cycleRoutes`). Tous les tronçons comptent,
/// sentiers compris : un chemin de halage est souvent saisi en sentier.
fn veloroute(troncons: &[Troncon]) -> Option<String> {
    let proche = troncons
        .iter()
        .filter(|t| !t.veloroutes.is_empty() && t.distance <= RAYON_VELOROUTE_M)
        .min_by(|a, b| a.distance.total_cmp(&b.distance))?;
    let mut noms: Vec<&str> = Vec::new();
    for nom in &proche.veloroutes {
        if !noms.contains(&nom.as_str()) {
            noms.push(nom);
        }
    }
    Some(noms.join(" / "))
}

/// Section de points de repère de la BD TOPO proche de la photo.
struct Section {
    identifiant: String,
    ligne: Vec<Point2>,
    distance: f64,
    abscisse: f64,
}

/// Sections à moins de `RAYON_SECTION_M` de `photo`, la plus proche d'abord.
fn lire_sections(json: &str, photo: Point2) -> Result<Vec<Section>, String> {
    let mut sections = Vec::new();
    for feature in features(json)? {
        let identifiant = texte_propriete(&feature["properties"], "identifiant_de_section");
        for points in lignes_geojson(&feature["geometry"]) {
            let ligne = ligne_l93(&points);
            let (distance, abscisse) = projeter(&ligne, photo);
            if distance <= RAYON_SECTION_M && !identifiant.is_empty() {
                sections.push(Section {
                    identifiant: identifiant.clone(),
                    ligne,
                    distance,
                    abscisse,
                });
            }
        }
    }
    sections.sort_by(|a, b| a.distance.total_cmp(&b.distance));
    Ok(sections)
}

/// Dernier PR passé le long de `ligne` à l'abscisse `abscisse` et distance depuis lui (m), mesurée sur la ligne
/// sans mise à l'échelle (chaque PR du filaire IGN fait foi). Le tracé peut aller vers les PR décroissants : on le
/// déduit de l'ordre des abscisses officielles des PR. Avant le premier PR, la distance est négative.
fn repere_sur_ligne(ligne: &[Point2], abscisse: f64, prs: &[PrRoute]) -> Option<(u32, f64)> {
    let mut reperes: Vec<(f64, u32, f64)> = prs
        .iter()
        .filter_map(|pr| {
            let officielle = pr.abscisse?;
            let (s, _) = abscisse_projetee_l93(ligne, wgs84_vers_lambert93(pr.position));
            Some((officielle, pr.numero, s))
        })
        .collect();
    reperes.sort_by(|a, b| a.0.total_cmp(&b.0));
    let premier = reperes.first()?;
    let dernier = reperes.last()?;
    let (_, longueur) = abscisse_projetee_l93(ligne, *ligne.last()?);
    let inverse = reperes.len() >= 2 && dernier.2 < premier.2;
    let sens = |s: f64| if inverse { longueur - s } else { s };
    let position = sens(abscisse);
    let passe = reperes
        .iter()
        .rev()
        .find(|(_, _, s)| sens(*s) <= position)
        .unwrap_or(premier);
    Some((passe.1, position - sens(passe.2)))
}

/// PR et distance de la photo sur la route `numero` : une requête pour les sections proches, une pour les PR de la
/// section retenue (la plus proche qui a des PR numérotés).
fn repere_de_route(
    client: &ClientWeb,
    numero: &str,
    photo: LonLat,
) -> Result<Option<(u32, f64)>, String> {
    let filtre = format!(
        "numero_de_route='{}' AND DWITHIN(geometrie,POINT({} {}),{RAYON_SECTION_M},meters)",
        echapper_cql(numero),
        photo.lat,
        photo.lon
    );
    let json = requete_wfs_geojson(
        client,
        COUCHE_SECTIONS_PR,
        &filtre,
        Some("identifiant_de_section,geometrie"),
        50,
        None,
    )?;
    let photo_l93 = wgs84_vers_lambert93(photo);
    for section in lire_sections(&json, photo_l93)?
        .iter()
        .take(SECTIONS_ESSAYEES)
    {
        let filtre = format!(
            "identifiant_de_section='{}'",
            echapper_cql(&section.identifiant)
        );
        let json = requete_wfs_geojson(client, COUCHE_PR, &filtre, None, 500, None)?;
        if let Some(repere) =
            repere_sur_ligne(&section.ligne, section.abscisse, &parser_prs_route(&json)?)
        {
            return Ok(Some(repere));
        }
    }
    Ok(None)
}

/// Nom de la commune qui contient `photo` (BD TOPO, comme `commune` de `lieu.js`), s'il y en a une.
fn commune_de(client: &ClientWeb, photo: LonLat) -> Result<Option<String>, String> {
    let filtre = format!("INTERSECTS(geometrie,POINT({} {}))", photo.lat, photo.lon);
    let json = requete_wfs_geojson(
        client,
        COUCHE_COMMUNE,
        &filtre,
        Some("nom_officiel"),
        1,
        None,
    )?;
    Ok(features(&json)?
        .first()
        .map(|f| texte_propriete(&f["properties"], "nom_officiel"))
        .filter(|nom| !nom.is_empty()))
}

/// Zone d'habitation de la BD TOPO : un polygone ou plus, chacun fait de l'anneau extérieur puis des trous.
struct Habitation {
    toponyme: String,
    nature: String,
    importance: f64,
    polygones: Vec<Vec<Vec<Point2>>>,
}

/// Polygones d'une géométrie GeoJSON `Polygon` ou `MultiPolygon`, en Lambert 93.
fn polygones_geojson(geometrie: &serde_json::Value) -> Vec<Vec<Vec<Point2>>> {
    let anneaux = |polygone: &serde_json::Value| -> Vec<Vec<Point2>> {
        polygone
            .as_array()
            .map(|liste| {
                liste
                    .iter()
                    .filter_map(extraire_ligne)
                    .map(|points| ligne_l93(&points))
                    .collect()
            })
            .unwrap_or_default()
    };
    let coordonnees = &geometrie["coordinates"];
    match geometrie["type"].as_str() {
        Some("Polygon") => vec![anneaux(coordonnees)],
        Some("MultiPolygon") => coordonnees
            .as_array()
            .map(|liste| liste.iter().map(anneaux).collect())
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

fn lire_habitations(json: &str) -> Result<Vec<Habitation>, String> {
    Ok(features(json)?
        .iter()
        .map(|feature| {
            let proprietes = &feature["properties"];
            Habitation {
                toponyme: texte_propriete(proprietes, "toponyme"),
                nature: texte_propriete(proprietes, "nature"),
                importance: texte_propriete(proprietes, "importance")
                    .parse()
                    .unwrap_or(0.0),
                polygones: polygones_geojson(&feature["geometry"]),
            }
        })
        .collect())
}

/// `point` est-il dans l'anneau ? (lancer de rayon vers l'est)
fn dans_anneau(anneau: &[Point2], point: Point2) -> bool {
    let mut dedans = false;
    let mut precedent = anneau.last();
    for courant in anneau {
        if let Some(p) = precedent
            && (courant.y > point.y) != (p.y > point.y)
            && point.x < (p.x - courant.x) * (point.y - courant.y) / (p.y - courant.y) + courant.x
        {
            dedans = !dedans;
        }
        precedent = Some(courant);
    }
    dedans
}

/// `point` est-il dans un des polygones (anneau extérieur sans les trous) ?
fn dans_polygones(polygones: &[Vec<Vec<Point2>>], point: Point2) -> bool {
    polygones.iter().any(|anneaux| match anneaux.split_first() {
        Some((exterieur, trous)) => {
            dans_anneau(exterieur, point) && !trous.iter().any(|trou| dans_anneau(trou, point))
        }
        None => false,
    })
}

/// Distance (m) de `point` aux polygones : 0 dedans (`distanceTo` de `lieu.js`).
fn distance_aux_polygones(polygones: &[Vec<Vec<Point2>>], point: Point2) -> f64 {
    if dans_polygones(polygones, point) {
        return 0.0;
    }
    polygones
        .iter()
        .flatten()
        .map(|anneau| projeter(anneau, point).0)
        .fold(f64::INFINITY, f64::min)
}

/// Nom du hameau ou du quartier où est `photo`, ou du plus proche à `RAYON_LIEUDIT_M`, sauf le bourg qui porte le nom
/// de la commune (`hamlet` de `lieu.js`). À égalité de distance (zones emboîtées, dedans) : la plus petite
/// (importance la plus faible, nombre le plus grand).
fn lieudit(habitations: &[Habitation], photo: Point2, commune: Option<&str>) -> Option<String> {
    let commune = commune.map(simplifier);
    let mut trouvees: Vec<(f64, &Habitation)> = habitations
        .iter()
        .filter(|h| !h.toponyme.is_empty() && NATURES_HABITATION.contains(&h.nature.as_str()))
        .filter(|h| commune.as_deref() != Some(&simplifier(&h.toponyme)))
        .map(|h| (distance_aux_polygones(&h.polygones, photo), h))
        .filter(|(distance, _)| *distance <= RAYON_LIEUDIT_M)
        .collect();
    trouvees.sort_by(|a, b| {
        a.0.total_cmp(&b.0)
            .then(b.1.importance.total_cmp(&a.1.importance))
    });
    trouvees.first().map(|(_, h)| h.toponyme.clone())
}

/// Texte d'une écluse : « écluse n° 22 de Marigny à 250 m » ou, au-delà de 1 000 m, « … à 1,2 km » (`nearestLock`).
fn texte_ecluse(nom: &str, distance_m: f64) -> String {
    const PREFIXE: &str = "écluse numéro";
    let debut: String = nom.chars().take(PREFIXE.chars().count()).collect();
    let nom = if debut.to_lowercase() == PREFIXE {
        let suite: String = nom.chars().skip(PREFIXE.chars().count()).collect();
        format!("écluse n° {}", suite.trim_start())
    } else {
        nom.to_owned()
    };
    let distance = if distance_m < 1000.0 {
        format!("{} m", (distance_m / 10.0).round() as i64 * 10)
    } else {
        format!(
            "{} km",
            format!("{:.1}", distance_m / 1000.0).replace('.', ",")
        )
    };
    format!("{nom} à {distance}")
}

/// Écluse la plus proche de `photo` parmi celles de la réponse (constructions de nature « Ecluse » nommées), à
/// `RAYON_ECLUSE_M` au plus, à vol d'oiseau jusqu'au centre de l'écluse (moyenne des sommets de son contour).
fn lire_ecluse(json: &str, photo: Point2) -> Result<Option<String>, String> {
    let mut meilleure: Option<(f64, String)> = None;
    for feature in features(json)? {
        let proprietes = &feature["properties"];
        let toponyme = texte_propriete(proprietes, "toponyme");
        if proprietes["nature"].as_str() != Some("Ecluse") || toponyme.is_empty() {
            continue;
        }
        let Some(anneau) = polygones_geojson(&feature["geometry"])
            .into_iter()
            .next()
            .and_then(|anneaux| anneaux.into_iter().next())
            .filter(|anneau| !anneau.is_empty())
        else {
            continue;
        };
        let distance = distance_l93(moyenne_des_sommets(&anneau), photo);
        if distance <= RAYON_ECLUSE_M && meilleure.as_ref().is_none_or(|(d, _)| distance < *d) {
            meilleure = Some((distance, toponyme));
        }
    }
    Ok(meilleure.map(|(distance, nom)| texte_ecluse(&nom, distance)))
}

/// Moyenne des sommets d'un anneau non vide ; le dernier, qui répète le premier, ne compte pas deux fois.
fn moyenne_des_sommets(anneau: &[Point2]) -> Point2 {
    let sommets = match anneau {
        [premier, reste @ .., dernier] if premier == dernier => &anneau[..=reste.len()],
        _ => anneau,
    };
    let n = sommets.len() as f64;
    Point2 {
        x: sommets.iter().map(|p| p.x).sum::<f64>() / n,
        y: sommets.iter().map(|p| p.y).sum::<f64>() / n,
    }
}

fn ecluse_proche(client: &ClientWeb, photo: LonLat) -> Result<Option<String>, String> {
    let filtre = format!(
        "nature='Ecluse' AND DWITHIN(geometrie,POINT({} {}),{RAYON_ECLUSE_M},meters)",
        photo.lat, photo.lon
    );
    let json = requete_wfs_geojson(
        client,
        COUCHE_CONSTRUCTIONS,
        &filtre,
        Some("nature,toponyme,geometrie"),
        1000,
        None,
    )?;
    lire_ecluse(&json, wgs84_vers_lambert93(photo))
}

/// Numéro de l'adresse la plus proche (à `RAYON_ADRESSE_M` au plus) dans la voie `rue` : « 54 », « 12 bis »… ; `None`
/// sans adresse dans cette voie (le numéro d'une autre rue n'est jamais donné). Approximatif : le côté pair ou impair
/// peut être celui d'en face (`houseNumber`).
fn lire_numero_adresse(json: &str, rue: &str) -> Result<Option<String>, String> {
    let reponse: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("réponse du géocodeur illisible : {e}"))?;
    let voulue = simplifier(rue);
    let mut adresses: Vec<(f64, String)> = reponse["features"]
        .as_array()
        .map(|liste| {
            liste
                .iter()
                .map(|f| &f["properties"])
                .filter(|p| p["type"].as_str() == Some("housenumber"))
                .filter(|p| simplifier(p["street"].as_str().unwrap_or("")) == voulue)
                .filter_map(|p| {
                    let distance = p["distance"].as_f64().filter(|d| *d <= RAYON_ADRESSE_M)?;
                    let numero = p["housenumber"].as_str().filter(|n| !n.is_empty())?;
                    Some((distance, numero.to_owned()))
                })
                .collect()
        })
        .unwrap_or_default();
    adresses.sort_by(|a, b| a.0.total_cmp(&b.0));
    Ok(adresses.into_iter().next().map(|(_, numero)| numero))
}

fn numero_adresse(client: &ClientWeb, rue: &str, photo: LonLat) -> Result<Option<String>, String> {
    let url = format!(
        "{URL_GEOCODEUR}?lon={}&lat={}&index=address&limit=5",
        photo.lon, photo.lat
    );
    let reponse = client
        .http()
        .get(&url)
        .send()
        .map_err(|e| format!("géocodeur injoignable : {e}"))?;
    if !reponse.status().is_success() {
        return Err(format!("géocodeur : HTTP {}", reponse.status()));
    }
    let json =
        reponse::texte(reponse).map_err(|e| format!("réponse du géocodeur illisible : {e}"))?;
    lire_numero_adresse(&json, rue)
}

/// Photo d'une séquence Panoramax : rang dans la séquence et position.
struct PhotoDeSequence {
    rang: i64,
    position: LonLat,
}

fn lire_photos_de_sequence(json: &str) -> Result<Vec<PhotoDeSequence>, String> {
    let reponse: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("réponse Panoramax illisible : {e}"))?;
    Ok(reponse["features"]
        .as_array()
        .map(|liste| {
            liste
                .iter()
                .filter_map(|f| {
                    let rang = f["properties"]["geovisio:rank_in_collection"].as_i64()?;
                    let lon = f["geometry"]["coordinates"][0].as_f64()?;
                    let lat = f["geometry"]["coordinates"][1].as_f64()?;
                    Some(PhotoDeSequence {
                        rang,
                        position: LonLat { lon, lat },
                    })
                })
                .collect()
        })
        .unwrap_or_default())
}

/// Identité de la route la plus proche de `position` parmi les tronçons roulables (à `RAYON_TRONCONS_M` au plus).
fn identite_la_plus_proche(troncons: &[Troncon], position: LonLat) -> Option<&str> {
    let point = wgs84_vers_lambert93(position);
    troncons
        .iter()
        .filter(|t| t.roulable)
        .map(|t| (projeter(&t.ligne, point).0, t))
        .filter(|(distance, _)| *distance <= RAYON_TRONCONS_M)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, t)| t.identite())
}

/// Compte une photo de plus pour la route `identite`, en gardant l'ordre de première apparition.
fn compter<'a>(cote: &mut Vec<(&'a str, u32)>, identite: &'a str) {
    match cote.iter_mut().find(|(i, _)| *i == identite) {
        Some((_, nombre)) => *nombre += 1,
        None => cote.push((identite, 1)),
    }
}

/// Identité de la route (numéro, à défaut nom) que suit la séquence avant et après `photo` (`followedRoad`) : la plus
/// vue des deux côtés parmi les photos entre `SUIVI_DE_M` et `SUIVI_A_M` mètres, à `SUIVI_RANGS` rangs au plus.
/// `troncons` couvre ces photos. Le rang de la photo est celui du résultat le plus proche (la photo elle-même) ; `None`
/// si elle n'y est pas, sans photos des deux côtés ou sans route commune.
fn route_suivie<'a>(
    photos: &[PhotoDeSequence],
    troncons: &'a [Troncon],
    photo: LonLat,
) -> Option<&'a str> {
    let distance = |p: &PhotoDeSequence| distance_m(photo, p.position);
    let elle_meme = photos
        .iter()
        .min_by(|a, b| distance(a).total_cmp(&distance(b)))?;
    if distance(elle_meme) >= SUIVI_DE_M {
        return None;
    }
    let (mut avant, mut apres) = (Vec::new(), Vec::new());
    for voisine in photos {
        let ecart_de_rang = (voisine.rang - elle_meme.rang).abs();
        if ecart_de_rang == 0
            || ecart_de_rang > SUIVI_RANGS
            || !(SUIVI_DE_M..=SUIVI_A_M).contains(&distance(voisine))
        {
            continue;
        }
        if let Some(identite) = identite_la_plus_proche(troncons, voisine.position) {
            let cote = if voisine.rang < elle_meme.rang {
                &mut avant
            } else {
                &mut apres
            };
            compter(cote, identite);
        }
    }
    let mut communes: Vec<(&str, u32)> = avant
        .iter()
        .filter_map(|(identite, n)| {
            let vues_apres = apres.iter().find(|(i, _)| i == identite)?.1;
            Some((*identite, n + vues_apres))
        })
        .collect();
    communes.sort_by_key(|c| std::cmp::Reverse(c.1));
    communes.first().map(|(identite, _)| *identite)
}

/// Distance (m) de `point` à la route `identite` ; `None` s'il est au-delà d'un bout où elle s'arrête : elle ne passe pas
/// devant lui (bretelle avant sa séparation, rue après son débouché).
fn distance_devant(troncons: &[Troncon], identite: &str, point: Point2) -> Option<f64> {
    let de_la_route = || {
        troncons
            .iter()
            .filter(|t| t.roulable && t.identite() == identite)
    };
    let (distance, pied) = de_la_route()
        .map(|t| {
            let (distance, abscisse) = projeter(&t.ligne, point);
            (distance, point_a_abscisse_l93(&t.ligne, abscisse))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))?;
    let bouts = de_la_route()
        .flat_map(|t| [t.ligne.first(), t.ligne.last()])
        .flatten()
        .filter(|bout| distance_l93(**bout, pied) < JONCTION_M)
        .count();
    (bouts != 1).then_some(distance)
}

/// Photo voisine : après la photo dans la séquence ou avant, et distance (m) à chaque route du croisement (voir
/// [`distance_devant`]).
struct Voisine {
    apres: bool,
    distances: Vec<Option<f64>>,
}

/// Distance moyenne (m) des `voisines` à la route de rang `route`, sur celles devant lesquelles elle passe ; `None` s'il n'y
/// en a aucune.
fn distance_moyenne<'a>(voisines: impl Iterator<Item = &'a Voisine>, route: usize) -> Option<f64> {
    let distances: Vec<f64> = voisines.filter_map(|v| v.distances[route]).collect();
    (!distances.is_empty()).then(|| distances.iter().sum::<f64>() / distances.len() as f64)
}

/// Identité de la route que longe le trajet tout autour de `photo`, parmi celles du croisement : pour une séquence qui
/// tourne, prend une bretelle, commence ou finit là, et n'a donc pas de [`route_suivie`]. Seules comptent les routes qui
/// passent devant la photo, comparées sur les photos devant lesquelles elles passent toutes. `None` si aucune n'est nettement
/// plus près du trajet que les autres, si le trajet ne la suit ni avant ni après, ou si la photo est déjà plus près d'une autre, suivie avant ou après elle.
/// `troncons` : distances prises depuis `photo`.
fn route_du_trajet<'a>(
    photos: &[PhotoDeSequence],
    troncons: &'a [Troncon],
    photo: LonLat,
) -> Option<&'a str> {
    let elle_meme = photos
        .iter()
        .min_by(|a, b| distance_m(photo, a.position).total_cmp(&distance_m(photo, b.position)))?;
    // (identité, distance à la photo)
    let mut routes: Vec<(&str, f64)> = Vec::new();
    for troncon in candidats(troncons) {
        let identite = troncon.identite();
        if !routes.iter().any(|(connue, _)| *connue == identite)
            && let Some(distance) = distance_devant(troncons, identite, wgs84_vers_lambert93(photo))
        {
            routes.push((identite, distance));
        }
    }
    let voisines: Vec<Voisine> = photos
        .iter()
        .filter(|p| {
            (1..=SUIVI_RANGS).contains(&(p.rang - elle_meme.rang).abs())
                && distance_m(photo, p.position) < SUIVI_DE_M
        })
        .map(|p| {
            let point = wgs84_vers_lambert93(p.position);
            Voisine {
                apres: p.rang > elle_meme.rang,
                distances: routes
                    .iter()
                    .map(|(identite, _)| distance_devant(troncons, identite, point))
                    .collect(),
            }
        })
        .collect();
    let communes: Vec<&Voisine> = voisines
        .iter()
        .filter(|v| v.distances.iter().all(Option::is_some))
        .collect();
    if communes.len() < TRAJET_PHOTOS_MIN {
        return None;
    }
    let mut classees: Vec<(usize, f64)> = (0..routes.len())
        .filter_map(|route| Some((route, distance_moyenne(communes.iter().copied(), route)?)))
        .collect();
    classees.sort_by(|a, b| a.1.total_cmp(&b.1));
    let &(retenue, ecart) = classees.first()?;
    let departagee = classees
        .get(1)
        .is_none_or(|(_, seconde)| seconde - ecart >= TRAJET_AVANCE_M);
    let suivie_d_un_cote = |route| {
        [false, true].into_iter().any(|apres| {
            distance_moyenne(voisines.iter().filter(|v| v.apres == apres), route)
                .is_some_and(|ecart| ecart <= TRAJET_ECART_MAX_M)
        })
    };
    if !departagee || !suivie_d_un_cote(retenue) {
        return None;
    }
    let (identite, distance) = routes[retenue];
    let deja_sur_une_autre = (0..routes.len())
        .any(|route| distance - routes[route].1 >= TRAJET_AVANCE_M && suivie_d_un_cote(route));
    (!deja_sur_une_autre).then_some(identite)
}

/// Route de la photo d'après sa séquence, parmi celles du croisement : la route suivie avant et après, à défaut celle que
/// longe le trajet. Des voies sans nom ne sont pas forcément la même (bretelles d'un échangeur, de part et d'autre d'une
/// rue) : une voie sans nom suivie ne compte que si le trajet ne dit rien.
fn route_de_la_sequence<'a>(
    photos: &[PhotoDeSequence],
    troncons: &'a [Troncon],
    photo: LonLat,
) -> Option<&'a str> {
    let suivie = route_suivie(photos, troncons, photo)
        .filter(|suivie| candidats(troncons).iter().any(|t| t.identite() == *suivie));
    suivie
        .filter(|suivie| !suivie.is_empty())
        .or_else(|| route_du_trajet(photos, troncons, photo))
        .or(suivie)
}

/// Requête des tronçons de route à moins de `rayon_m` de `photo`, avec leur distance à `reference`.
fn troncons_autour(
    client: &ClientWeb,
    photo: LonLat,
    rayon_m: f64,
    reference: Point2,
) -> Result<Vec<Troncon>, String> {
    let filtre = format!(
        "DWITHIN(geometrie,POINT({} {}),{rayon_m},meters)",
        photo.lat, photo.lon
    );
    let json = requete_wfs_geojson(
        client,
        COUCHE_TRONCONS,
        &filtre,
        Some(PROPRIETES_TRONCONS),
        500,
        None,
    )?;
    lire_troncons(&json, reference)
}

/// Route de `photo` d'après sa séquence `sequence` (voir [`route_de_la_sequence`]) : deux requêtes en parallèle (photos de la séquence,
/// tronçons autour d'elles).
fn route_suivie_de(
    client: &ClientWeb,
    sequence: &str,
    photo: LonLat,
) -> Result<Option<String>, String> {
    let (photos, troncons) = std::thread::scope(|s| {
        let photos = s.spawn(|| {
            recherche_sequence_brute(client, photo, SUIVI_A_M, sequence, SUIVI_PHOTOS)
                .and_then(|json| lire_photos_de_sequence(&json))
        });
        let troncons = s.spawn(|| {
            troncons_autour(
                client,
                photo,
                SUIVI_A_M + RAYON_TRONCONS_M,
                wgs84_vers_lambert93(photo),
            )
        });
        (attendre(photos), attendre(troncons))
    });
    let (photos, mut troncons) = (photos?, troncons?);
    troncons.sort_by(|a, b| a.distance.total_cmp(&b.distance));
    Ok(route_de_la_sequence(&photos, &troncons, photo).map(str::to_owned))
}

/// Résultat d'une tâche lancée avec `std::thread::scope` ; une tâche en panne compte pour une requête échouée.
fn attendre<T>(tache: std::thread::ScopedJoinHandle<'_, Result<T, String>>) -> Result<T, String> {
    tache
        .join()
        .unwrap_or_else(|_| Err("requête interrompue".to_owned()))
}

/// Cache des lieux déjà lus, des plus anciens aux plus récents : au plus `capacite` entrées, la moins récemment
/// utilisée sort la première (`lruSet` de `lieu.js`). Seuls les lieux complets y entrent.
pub struct CacheLieux {
    capacite: usize,
    entrees: Mutex<Vec<(String, Lieu)>>,
}

impl CacheLieux {
    pub const fn new(capacite: usize) -> Self {
        Self {
            capacite,
            entrees: Mutex::new(Vec::new()),
        }
    }

    fn lire(&self, cle: &str) -> Option<Lieu> {
        let mut entrees = self.entrees.lock().unwrap_or_else(|e| e.into_inner());
        let rang = entrees.iter().position(|(c, _)| c == cle)?;
        let entree = entrees.remove(rang);
        let lieu = entree.1.clone();
        entrees.push(entree);
        Some(lieu)
    }

    fn garder(&self, cle: String, lieu: Lieu) {
        if self.capacite == 0 {
            return;
        }
        let mut entrees = self.entrees.lock().unwrap_or_else(|e| e.into_inner());
        entrees.retain(|(c, _)| *c != cle);
        if entrees.len() >= self.capacite {
            entrees.remove(0);
        }
        entrees.push((cle, lieu));
    }
}

/// Lieux lus par `decrire_lieu`, gardés pour toute l'application.
static CACHE_LIEUX: CacheLieux = CacheLieux::new(ENTREES_CACHE);

/// Résultats des trois requêtes de départ.
struct Depart {
    troncons: Result<Vec<Troncon>, String>,
    commune: Result<Option<String>, String>,
    habitations: Result<Vec<Habitation>, String>,
}

/// Les trois requêtes de départ, en parallèle (comme le `Promise.all` de `describe`) : tronçons proches, commune,
/// zones d'habitation proches.
fn requetes_de_depart(client: &ClientWeb, photo: LonLat, photo_l93: Point2) -> Depart {
    std::thread::scope(|s| {
        let troncons = s.spawn(|| troncons_autour(client, photo, RAYON_TRONCONS_M, photo_l93));
        let commune = s.spawn(|| commune_de(client, photo));
        let habitations = s.spawn(|| {
            let filtre = format!(
                "DWITHIN(geometrie,POINT({} {}),{RAYON_LIEUDIT_M},meters)",
                photo.lat, photo.lon
            );
            requete_wfs_geojson(
                client,
                COUCHE_HABITATIONS,
                &filtre,
                Some("toponyme,nature,importance,geometrie"),
                100,
                None,
            )
            .and_then(|json| lire_habitations(&json))
        });
        Depart {
            troncons: attendre(troncons),
            commune: attendre(commune),
            habitations: attendre(habitations),
        }
    })
}

/// Résultat d'une requête, ou sa valeur par défaut en notant l'échec dans `complet`.
fn ou_defaut<T: Default>(resultat: Result<T, String>, complet: &mut bool) -> T {
    resultat.unwrap_or_else(|_| {
        *complet = false;
        T::default()
    })
}

/// Éléments qui dépendent de la route retenue, lus en parallèle : PR, écluse (sur une véloroute seulement) et numéro
/// d'adresse (si la route a un nom de voie).
struct DetailsRoute {
    pr: Result<Option<(u32, f64)>, String>,
    ecluse: Result<Option<String>, String>,
    numero_adresse: Result<Option<String>, String>,
}

fn details_de_route(
    client: &ClientWeb,
    route: &Route,
    sur_veloroute: bool,
    photo: LonLat,
) -> DetailsRoute {
    std::thread::scope(|s| {
        let pr = s.spawn(|| match route.premier_numero() {
            "" => Ok(None),
            numero => repere_de_route(client, numero, photo),
        });
        let ecluse = s.spawn(|| {
            if sur_veloroute {
                ecluse_proche(client, photo)
            } else {
                Ok(None)
            }
        });
        let numero_adresse = s.spawn(|| {
            if route.nom.is_empty() {
                Ok(None)
            } else {
                numero_adresse(client, &route.nom, photo)
            }
        });
        DetailsRoute {
            pr: attendre(pr),
            ecluse: attendre(ecluse),
            numero_adresse: attendre(numero_adresse),
        }
    })
}

/// Décrit l'endroit d'une photo : « D16 – PR 27 +0185 – Place de la Liberation – Pouilly-en-Auxois » (voir
/// `Lieu::texte`). `cap_deg` : cap de la photo, `sequence` : identifiant (UUID entier) de sa séquence Panoramax ; l'un
/// et l'autre ne servent qu'à départager les routes d'un croisement, la séquence d'abord.
///
/// Requêtes (en parallèle quand elles sont indépendantes) : 3 au mieux (tronçons proches, commune, zones d'habitation :
/// photo sur aucune route) ; 5 pour une route numérotée sans nom de voie ni véloroute (+ sections de PR, PR de la
/// section) ; 11 au pire (croisement avec séquence : +2, trois sections de PR essayées : +2 de plus, écluse, adresse).
/// Une requête qui échoue laisse son champ à `None` et met `complet` à faux ; l'erreur n'est renvoyée que si les
/// requêtes des tronçons et de la commune échouent toutes les deux (réseau coupé). Un lieu complet est gardé dans un
/// cache de 500 entrées, par position (5 décimales), séquence et cap : aucune requête en le relisant.
pub fn decrire_lieu(
    client: &ClientWeb,
    lon: f64,
    lat: f64,
    cap_deg: Option<f64>,
    sequence: Option<&str>,
) -> Result<Lieu, String> {
    let cle = cle_du_lieu(lon, lat, cap_deg, sequence);
    if let Some(lieu) = CACHE_LIEUX.lire(&cle) {
        return Ok(lieu);
    }
    let lieu = lire_lieu(client, LonLat { lon, lat }, cap_deg, sequence)?;
    if lieu.complet && lieu.texte().is_some() {
        CACHE_LIEUX.garder(cle, lieu.clone());
    }
    Ok(lieu)
}

/// Clé du cache des lieux. Le cap y est : deux photos d'un même croisement peuvent suivre deux routes.
fn cle_du_lieu(lon: f64, lat: f64, cap_deg: Option<f64>, sequence: Option<&str>) -> String {
    let cap = cap_deg
        .filter(|c| c.is_finite())
        .map(|cap| format!("{}", (cap.rem_euclid(360.0).round() as u32) % 360))
        .unwrap_or_default();
    format!("{lon:.5},{lat:.5},{cap},{}", sequence.unwrap_or(""))
}

fn lire_lieu(
    client: &ClientWeb,
    photo: LonLat,
    cap_deg: Option<f64>,
    sequence: Option<&str>,
) -> Result<Lieu, String> {
    let photo_l93 = wgs84_vers_lambert93(photo);
    let depart = requetes_de_depart(client, photo, photo_l93);
    if let (Err(erreur), Err(_)) = (&depart.troncons, &depart.commune) {
        return Err(format!("lieu de la photo indisponible : {erreur}"));
    }
    let mut complet = true;
    let troncons = ou_defaut(depart.troncons, &mut complet);
    let commune = ou_defaut(depart.commune, &mut complet);
    let habitations = ou_defaut(depart.habitations, &mut complet);
    let lieudit = lieudit(&habitations, photo_l93, commune.as_deref());
    // Croisement (routes différentes) : la route suivie par la séquence, si elle est connue
    let suivie = match sequence {
        Some(sequence) if est_croisement(&troncons) => route_suivie_de(client, sequence, photo),
        _ => Ok(None),
    };
    let voie_incertaine = suivie.is_err();
    let suivie = ou_defaut(suivie, &mut complet);
    let route = choisir_troncon(&troncons, suivie.as_deref(), cap_deg).map(Route::de);
    let mut lieu = Lieu {
        commune,
        lieudit,
        voie_incertaine,
        ..Lieu::default()
    };
    if let Some(route) = route {
        // Hors route départementale : la véloroute suivie, s'il y en a une (chemin de halage, voie verte…)
        lieu.veloroute = if route.est_departementale() {
            None
        } else {
            veloroute(&troncons)
        };
        let details = details_de_route(client, &route, lieu.veloroute.is_some(), photo);
        let numero_adresse = ou_defaut(details.numero_adresse, &mut complet);
        lieu.voie = non_vide(&route.numero);
        lieu.pr = ou_defaut(details.pr, &mut complet);
        lieu.ecluse = ou_defaut(details.ecluse, &mut complet);
        // « 54 Avenue Raymond Poincaré » : le numéro de l'adresse la plus proche devant le nom de la voie
        lieu.rue = non_vide(&route.nom).map(|nom| match numero_adresse {
            Some(numero) => format!("{numero} {nom}"),
            None => nom,
        });
    }
    lieu.complet = complet;
    Ok(lieu)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: f64, y: f64) -> Point2 {
        Point2 { x, y }
    }

    fn troncon(
        numero: &str,
        importance: u32,
        niveau: &str,
        ligne: Vec<Point2>,
        photo: Point2,
    ) -> Troncon {
        let (distance, abscisse) = projeter(&ligne, photo);
        Troncon {
            numero: numero.to_owned(),
            nom: String::new(),
            importance,
            niveau: niveau.to_owned(),
            roulable: true,
            veloroutes: Vec::new(),
            ligne,
            distance,
            abscisse,
        }
    }

    /// Photo à l'origine ; D1 nord-sud à 0,5 m, D2 est-ouest à 1 m.
    fn croisement(niveau_d2: &str) -> Vec<Troncon> {
        let photo = p(0.0, 0.0);
        let mut troncons = vec![
            troncon("D1", 3, "0", vec![p(0.5, -50.0), p(0.5, 50.0)], photo),
            troncon("D2", 2, niveau_d2, vec![p(-50.0, 1.0), p(50.0, 1.0)], photo),
        ];
        troncons.sort_by(|a, b| a.distance.total_cmp(&b.distance));
        troncons
    }

    #[test]
    fn sans_cap_le_croisement_va_a_la_route_la_plus_importante() {
        let troncons = croisement("0");
        assert_eq!(choisir_troncon(&troncons, None, None).unwrap().numero, "D2");
    }

    #[test]
    fn sans_cap_a_niveaux_differents_la_plus_proche_l_emporte() {
        let troncons = croisement("1");
        assert_eq!(choisir_troncon(&troncons, None, None).unwrap().numero, "D1");
    }

    #[test]
    fn le_cap_departage_le_croisement() {
        let troncons = croisement("0");
        assert_eq!(
            choisir_troncon(&troncons, None, Some(2.0)).unwrap().numero,
            "D1"
        );
        assert_eq!(
            choisir_troncon(&troncons, None, Some(180.0))
                .unwrap()
                .numero,
            "D1"
        );
        assert_eq!(
            choisir_troncon(&troncons, None, Some(88.0)).unwrap().numero,
            "D2"
        );
        assert_eq!(
            choisir_troncon(&troncons, None, Some(268.0))
                .unwrap()
                .numero,
            "D2"
        );
    }

    #[test]
    fn un_troncon_lointain_n_entre_pas_dans_le_croisement() {
        let photo = p(0.0, 0.0);
        let troncons = vec![
            troncon("D1", 3, "0", vec![p(0.5, -50.0), p(0.5, 50.0)], photo),
            troncon("D2", 1, "0", vec![p(-50.0, 10.0), p(50.0, 10.0)], photo),
        ];
        assert_eq!(
            choisir_troncon(&troncons, None, Some(90.0)).unwrap().numero,
            "D1"
        );
    }

    #[test]
    fn sans_troncon_pas_de_route() {
        assert!(choisir_troncon(&[], None, Some(10.0)).is_none());
    }

    #[test]
    fn les_numeros_en_double_sont_fusionnes() {
        assert_eq!(numero_route("D905/D905"), "D905");
        assert_eq!(numero_route("D905 / D17"), "D905/D17");
        assert_eq!(numero_route(""), "");
    }

    fn pr(numero: u32, abscisse: f64, point: Point2) -> PrRoute {
        let position = geo::geodesie::lambert93_vers_wgs84(point);
        PrRoute {
            numero,
            abscisse: Some(abscisse),
            section: None,
            position,
        }
    }

    /// Ligne est-ouest de 3 000 m en Lambert 93, PR 10 à 0 m, PR 11 à 1 000 m, PR 12 à 2 000 m.
    fn ligne_et_prs(inverse: bool) -> (Vec<Point2>, Vec<PrRoute>) {
        let x0 = 800_000.0;
        let y = 6_600_000.0;
        let ligne = vec![p(x0, y), p(x0 + 1_500.0, y), p(x0 + 3_000.0, y)];
        let prs = [(10, 0.0), (11, 1_000.0), (12, 2_000.0)]
            .iter()
            .map(|&(n, s)| pr(n, s, p(x0 + if inverse { 3_000.0 - s } else { s }, y)))
            .collect();
        (ligne, prs)
    }

    fn assert_repere(obtenu: Option<(u32, f64)>, numero: u32, distance: f64) {
        let (n, d) = obtenu.expect("un PR");
        assert_eq!(n, numero);
        assert!(
            (d - distance).abs() < 0.5,
            "distance {d}, attendue {distance}"
        );
    }

    #[test]
    fn le_pr_est_le_dernier_passe_sur_la_ligne() {
        let (ligne, prs) = ligne_et_prs(false);
        assert_repere(repere_sur_ligne(&ligne, 1_350.0, &prs), 11, 350.0);
        assert_repere(repere_sur_ligne(&ligne, 2_800.0, &prs), 12, 800.0);
    }

    #[test]
    fn le_pr_suit_le_sens_des_pr_si_le_trace_est_inverse() {
        let (ligne, prs) = ligne_et_prs(true);
        // Abscisse 1 650 m du tracé : 1 350 m du début côté PR, soit PR 11 + 350 m.
        assert_repere(repere_sur_ligne(&ligne, 1_650.0, &prs), 11, 350.0);
    }

    #[test]
    fn avant_le_premier_pr_la_distance_est_negative() {
        let (mut ligne, prs) = ligne_et_prs(false);
        ligne.insert(0, p(799_900.0, 6_600_000.0));
        assert_repere(repere_sur_ligne(&ligne, 80.0, &prs), 10, -20.0);
    }

    #[test]
    fn sans_pr_numerote_pas_de_repere() {
        let (ligne, _) = ligne_et_prs(false);
        assert_eq!(repere_sur_ligne(&ligne, 100.0, &[]), None);
    }

    #[test]
    fn la_route_suivie_l_emporte_sur_le_cap_et_l_importance() {
        let troncons = croisement("0");
        let numero = |suivie, cap| {
            choisir_troncon(&troncons, suivie, cap)
                .unwrap()
                .numero
                .clone()
        };
        // Sans la séquence, D2 (plus importante) ou le cap ; avec elle, la route suivie même contre le cap
        assert_eq!(numero(None, None), "D2");
        assert_eq!(numero(Some("D1"), None), "D1");
        assert_eq!(numero(Some("D1"), Some(88.0)), "D1");
        // Route suivie absente des candidats : retour au cap
        assert_eq!(numero(Some("D9"), Some(88.0)), "D2");
    }

    #[test]
    fn un_sentier_ou_un_troncon_lointain_n_est_pas_candidat() {
        let photo = wgs84_vers_lambert93(LonLat {
            lon: 2.0005,
            lat: 46.00001,
        });
        let json = r#"{"features":[
            {"properties":{"nature":"Sentier","cpx_numero":"X"},"geometry":{"type":"LineString","coordinates":[[2.0,46.0],[2.001,46.0]]}},
            {"properties":{"nature":"Route à 2 chaussées","cpx_numero":"D1","importance":"2"},"geometry":{"type":"LineString","coordinates":[[2.0,46.0],[2.001,46.0]]}},
            {"properties":{"nature":"Route","cpx_numero":"D9"},"geometry":{"type":"LineString","coordinates":[[2.0,46.01],[2.001,46.01]]}}]}"#;
        let troncons = lire_troncons(json, photo).unwrap();
        assert_eq!(troncons.len(), 3);
        let candidats = candidats(&troncons);
        assert_eq!(candidats.len(), 1);
        assert_eq!(candidats[0].numero, "D1");
        assert_eq!(candidats[0].importance, 2);
        assert!(!est_croisement(&troncons));
    }

    #[test]
    fn le_nom_de_voie_sert_d_identite_sans_numero() {
        let photo = p(0.0, 0.0);
        let mut t = troncon("D974", 3, "0", vec![p(0.0, -5.0), p(0.0, 5.0)], photo);
        t.nom = "Rue des Écoles".to_owned();
        assert_eq!(t.identite(), "D974");
        t.numero.clear();
        assert_eq!(t.identite(), "Rue des Écoles");
    }

    #[test]
    fn seule_une_route_departementale_est_exclue_des_veloroutes() {
        let route = |numero: &str| Route {
            numero: numero.to_owned(),
            nom: String::new(),
        };
        assert!(route("D974").est_departementale());
        assert!(route("D905/D17").est_departementale());
        assert!(!route("").est_departementale());
        assert!(!route("N74").est_departementale());
        assert!(!route("A38").est_departementale());
        assert!(!route("DX").est_departementale());
        assert_eq!(route("D905/D17").premier_numero(), "D905");
    }

    #[test]
    fn les_veloroutes_viennent_du_troncon_cyclable_le_plus_proche() {
        let json = r#"{"features":[
            {"properties":{"nature":"Sentier","cpx_nature_itineraire_autre":"Itinéraire cyclable/Itinéraire de randonnée/Itinéraire cyclable",
              "cpx_toponyme_itineraire_autre":"Canal de Bourgogne/GR 7/Canal de Bourgogne"},
             "geometry":{"type":"LineString","coordinates":[[2.0,46.00005],[2.001,46.00005]]}},
            {"properties":{"nature":"Route","cpx_nature_itineraire_autre":"Itinéraire cyclable","cpx_toponyme_itineraire_autre":"Autre"},
             "geometry":{"type":"LineString","coordinates":[[2.0,46.0005],[2.001,46.0005]]}}]}"#;
        let photo = wgs84_vers_lambert93(LonLat {
            lon: 2.0005,
            lat: 46.0,
        });
        let troncons = lire_troncons(json, photo).unwrap();
        // Le sentier (à 5,6 m) compte pour les véloroutes ; randonnée écartée, doublon fusionné ; l'autre est à 55 m
        assert_eq!(veloroute(&troncons).as_deref(), Some("Canal de Bourgogne"));
        let loin = wgs84_vers_lambert93(LonLat {
            lon: 2.0005,
            lat: 46.0002,
        });
        assert_eq!(veloroute(&lire_troncons(json, loin).unwrap()), None);
    }

    #[test]
    fn une_nature_unique_vaut_pour_tous_les_noms() {
        let proprietes: serde_json::Value = serde_json::from_str(
            r#"{"cpx_nature_itineraire_autre":"Itinéraire cyclable","cpx_toponyme_itineraire_autre":"A/B"}"#,
        )
        .unwrap();
        assert_eq!(noms_veloroutes(&proprietes), ["A", "B"]);
    }

    #[test]
    fn le_pr_s_ecrit_avec_quatre_chiffres_et_un_signe() {
        assert_eq!(texte_pr(4, 185.2), "PR 4 +0185");
        assert_eq!(texte_pr(4, -185.2), "PR 4 -0185");
        assert_eq!(texte_pr(27, 0.0), "PR 27 +0000");
        assert_eq!(texte_pr(12, 1_350.0), "PR 12 +1350");
        assert_eq!(texte_pr(4, -20.0), "PR 4 -0020");
    }

    fn lieu_complet() -> Lieu {
        Lieu {
            voie: Some("D16".to_owned()),
            pr: Some((27, 185.0)),
            rue: Some("54 Avenue Raymond Poincaré".to_owned()),
            veloroute: Some("Canal de Bourgogne".to_owned()),
            ecluse: Some("écluse n° 22 de Marigny à 250 m".to_owned()),
            lieudit: Some("Fixin-le-Haut".to_owned()),
            commune: Some("Pouilly-en-Auxois".to_owned()),
            voie_incertaine: false,
            complet: true,
        }
    }

    #[test]
    fn le_texte_suit_l_ordre_de_l_etiquette_du_site() {
        assert_eq!(
            lieu_complet().texte().as_deref(),
            Some(
                "D16 – PR 27 +0185 – 54 Avenue Raymond Poincaré – Canal de Bourgogne – écluse n° 22 de Marigny à 250 m – Fixin-le-Haut – Pouilly-en-Auxois"
            )
        );
    }

    #[test]
    fn le_texte_saute_les_elements_absents() {
        let lieu = Lieu {
            veloroute: None,
            ecluse: None,
            rue: None,
            lieudit: None,
            ..lieu_complet()
        };
        assert_eq!(
            lieu.texte().as_deref(),
            Some("D16 – PR 27 +0185 – Pouilly-en-Auxois")
        );
        let sans_route = Lieu {
            voie: None,
            pr: None,
            ..lieu
        };
        assert_eq!(sans_route.texte().as_deref(), Some("Pouilly-en-Auxois"));
        assert_eq!(Lieu::default().texte(), None);
    }

    fn habitation(
        toponyme: &str,
        nature: &str,
        importance: f64,
        x: f64,
        y: f64,
        cote: f64,
    ) -> Habitation {
        Habitation {
            toponyme: toponyme.to_owned(),
            nature: nature.to_owned(),
            importance,
            polygones: vec![vec![vec![
                p(x, y),
                p(x + cote, y),
                p(x + cote, y + cote),
                p(x, y + cote),
                p(x, y),
            ]]],
        }
    }

    #[test]
    fn le_lieudit_est_la_zone_qui_contient_la_photo_ou_la_plus_proche_a_100_m() {
        let photo = p(0.0, 0.0);
        let dedans = habitation("Marigny", "Lieu-dit habité", 5.0, -50.0, -50.0, 100.0);
        assert_eq!(lieudit(&[dedans], photo, None).as_deref(), Some("Marigny"));
        // Zone à 60 m : retenue ; à 150 m : trop loin
        let proche = habitation("Le Pont", "Quartier", 5.0, 60.0, 0.0, 50.0);
        assert_eq!(lieudit(&[proche], photo, None).as_deref(), Some("Le Pont"));
        let loin = habitation("Loin", "Quartier", 5.0, 150.0, 0.0, 50.0);
        assert_eq!(lieudit(&[loin], photo, None), None);
    }

    #[test]
    fn le_lieudit_ignore_le_bourg_de_la_commune_et_les_autres_natures() {
        let photo = p(0.0, 0.0);
        let bourg = habitation("Nolay", "Quartier", 5.0, -50.0, -50.0, 100.0);
        let ville = habitation("Autre", "Bourg", 5.0, -50.0, -50.0, 100.0);
        let sans_nom = habitation("", "Quartier", 5.0, -50.0, -50.0, 100.0);
        assert_eq!(
            lieudit(&[bourg, ville, sans_nom], photo, Some("NOLAY")),
            None
        );
    }

    #[test]
    fn le_lieudit_prefere_le_plus_proche_puis_le_plus_petit() {
        let photo = p(0.0, 0.0);
        let grand = habitation("Grand", "Quartier", 4.0, -50.0, -50.0, 100.0);
        let petit = habitation("Petit", "Lieu-dit habité", 6.0, -10.0, -10.0, 20.0);
        let proche = habitation("Proche", "Quartier", 1.0, 20.0, 0.0, 10.0);
        assert_eq!(
            lieudit(&[grand, petit, proche], photo, None).as_deref(),
            Some("Petit")
        );
    }

    #[test]
    fn un_trou_de_la_zone_n_est_pas_dedans() {
        let mut zone = habitation("Marigny", "Quartier", 5.0, -50.0, -50.0, 100.0);
        zone.polygones[0].push(vec![
            p(-10.0, -10.0),
            p(10.0, -10.0),
            p(10.0, 10.0),
            p(-10.0, 10.0),
            p(-10.0, -10.0),
        ]);
        assert!(!dans_polygones(&zone.polygones, p(0.0, 0.0)));
        assert!(dans_polygones(&zone.polygones, p(30.0, 0.0)));
        assert!((distance_aux_polygones(&zone.polygones, p(0.0, 0.0)) - 10.0).abs() < 1e-6);
    }

    #[test]
    fn les_habitations_lues_prennent_polygones_et_multipolygones() {
        let json = r#"{"features":[
            {"properties":{"toponyme":"A","nature":"Quartier","importance":"3"},"geometry":{"type":"Polygon","coordinates":[[[2.0,46.0],[2.001,46.0],[2.001,46.001],[2.0,46.0]]]}},
            {"properties":{"toponyme":"B","nature":"Quartier"},"geometry":{"type":"MultiPolygon","coordinates":[[[[2.0,46.0],[2.001,46.0],[2.001,46.001],[2.0,46.0]]],[[[2.1,46.0],[2.101,46.0],[2.101,46.001],[2.1,46.0]]]]}}]}"#;
        let habitations = lire_habitations(json).unwrap();
        assert_eq!(habitations[0].polygones.len(), 1);
        assert_eq!(habitations[0].importance, 3.0);
        assert_eq!(habitations[1].polygones.len(), 2);
    }

    #[test]
    fn le_numero_d_adresse_est_celui_de_la_meme_rue_la_plus_proche() {
        let json = r#"{"features":[
            {"properties":{"type":"housenumber","housenumber":"56","street":"Avenue Raymond Poincare","distance":22.0}},
            {"properties":{"type":"housenumber","housenumber":"54","street":"Avenue Raymond Poincaré","distance":12.5}},
            {"properties":{"type":"housenumber","housenumber":"3","street":"Rue des Écoles","distance":4.0}},
            {"properties":{"type":"housenumber","housenumber":"60","street":"Avenue Raymond Poincaré","distance":45.0}},
            {"properties":{"type":"street","street":"Avenue Raymond Poincaré","distance":1.0}}]}"#;
        let numero = |rue| lire_numero_adresse(json, rue).unwrap();
        assert_eq!(numero("avenue raymond poincare").as_deref(), Some("54"));
        assert_eq!(numero("Rue des Écoles").as_deref(), Some("3"));
        assert_eq!(numero("Place de la Liberation"), None);
    }

    #[test]
    fn l_ecluse_la_plus_proche_est_decrite_a_10_m_ou_au_dixieme_de_km_pres() {
        assert_eq!(
            texte_ecluse("Écluse Numéro 22 de Marigny", 252.0),
            "écluse n° 22 de Marigny à 250 m"
        );
        assert_eq!(
            texte_ecluse("Ecluse de Crugey", 1_234.0),
            "Ecluse de Crugey à 1,2 km"
        );
    }

    #[test]
    fn l_ecluse_lue_est_la_plus_proche_dans_le_rayon() {
        let ecluse = |nom: &str, lon: f64| {
            format!(
                r#"{{"properties":{{"nature":"Ecluse","toponyme":"{nom}"}},"geometry":{{"type":"Polygon","coordinates":[[[{lon},46.0],[{lon2},46.0],[{lon2},46.0001],[{lon},46.0001],[{lon},46.0]]]}}}}"#,
                lon2 = lon + 0.0001
            )
        };
        let json = format!(
            r#"{{"features":[{},{},{}]}}"#,
            ecluse("Ecluse de Loin", 2.01),
            ecluse("Écluse Numéro 3", 2.003),
            ecluse("Ecluse trop loin", 2.1)
        );
        let photo = wgs84_vers_lambert93(LonLat {
            lon: 2.0,
            lat: 46.0,
        });
        let texte = lire_ecluse(&json, photo).unwrap().unwrap();
        assert!(texte.starts_with("écluse n° 3 à 2"), "{texte}");
        assert!(texte.ends_with(" m"), "{texte}");
    }

    /// Photos de la séquence tous les 0,00065° de longitude (~50 m) autour de (2,0 ; 46,0), rangs 1 à 5, la photo au
    /// rang 3 ; D1 est-ouest et D2 nord-sud se croisent en (2,0 ; 46,0), D1 se prolonge jusqu'aux photos.
    fn sequence_et_troncons() -> (Vec<PhotoDeSequence>, Vec<Troncon>, LonLat) {
        let photos = (1..=5)
            .map(|rang| PhotoDeSequence {
                rang,
                position: LonLat {
                    lon: 2.0 + (rang - 3) as f64 * 0.00065,
                    lat: 46.0,
                },
            })
            .collect();
        let photo = LonLat {
            lon: 2.0,
            lat: 46.0,
        };
        let json = r#"{"features":[
            {"properties":{"nature":"Route","cpx_numero":"D1","importance":"3"},"geometry":{"type":"LineString","coordinates":[[1.99,46.0],[2.01,46.0]]}},
            {"properties":{"nature":"Route","cpx_numero":"D2","importance":"2"},"geometry":{"type":"LineString","coordinates":[[2.0,45.99],[2.0,46.01]]}}]}"#;
        let troncons = lire_troncons(json, wgs84_vers_lambert93(photo)).unwrap();
        (photos, troncons, photo)
    }

    #[test]
    fn la_route_suivie_est_celle_des_photos_avant_et_apres() {
        let (photos, troncons, photo) = sequence_et_troncons();
        assert_eq!(route_suivie(&photos, &troncons, photo), Some("D1"));
    }

    #[test]
    fn sans_photos_des_deux_cotes_pas_de_route_suivie() {
        let (photos, troncons, photo) = sequence_et_troncons();
        let avant: Vec<PhotoDeSequence> = photos.into_iter().filter(|p| p.rang <= 3).collect();
        assert_eq!(route_suivie(&avant, &troncons, photo), None);
        assert_eq!(route_suivie(&[], &troncons, photo), None);
    }

    /// Route du trajet qui passe par `points` (m), photo au rang `rang` ; `routes` : numéro et tracé (m).
    fn trajet(
        points: &[(f64, f64)],
        rang: usize,
        routes: &[(&str, &[(f64, f64)])],
    ) -> Option<String> {
        let (x0, y0) = (850_000.0, 6_690_000.0);
        let place = |&(x, y): &(f64, f64)| p(x0 + x, y0 + y);
        let photos: Vec<PhotoDeSequence> = points
            .iter()
            .enumerate()
            .map(|(rang, point)| PhotoDeSequence {
                rang: rang as i64,
                position: geo::geodesie::lambert93_vers_wgs84(place(point)),
            })
            .collect();
        let mut troncons: Vec<Troncon> = routes
            .iter()
            .map(|(numero, trace)| {
                let ligne = trace.iter().map(place).collect();
                troncon(numero, 3, "0", ligne, place(&points[rang]))
            })
            .collect();
        troncons.sort_by(|a, b| a.distance.total_cmp(&b.distance));
        let photo = photos[rang].position;
        route_de_la_sequence(&photos, &troncons, photo).map(str::to_owned)
    }

    const PRINCIPALE: (&str, &[(f64, f64)]) = ("D1", &[(0.0, -200.0), (0.0, 200.0)]);
    /// Se sépare de la principale en (0 ; 0), à 11° environ.
    const BRETELLE: (&str, &[(f64, f64)]) = ("D2", &[(0.0, 0.0), (20.0, 100.0)]);

    #[test]
    fn le_trajet_distingue_la_bretelle_de_la_route_qu_elle_quitte() {
        let sur_la_bretelle =
            [-20.0, -10.0, 0.0, 10.0, 20.0, 30.0].map(|y: f64| (0.2 * y.max(0.0), y));
        // Rang 3 : 10 m après la séparation, les deux routes sont à 2 m l'une de l'autre.
        let routes = [PRINCIPALE, BRETELLE];
        assert_eq!(trajet(&sur_la_bretelle, 3, &routes).as_deref(), Some("D2"));
        // 10 m avant, la bretelle n'existe pas encore.
        assert_eq!(trajet(&sur_la_bretelle, 1, &routes).as_deref(), Some("D1"));
        let tout_droit = [-20.0, -10.0, 0.0, 10.0, 20.0, 30.0].map(|y| (0.0, y));
        assert_eq!(trajet(&tout_droit, 3, &routes).as_deref(), Some("D1"));
    }

    #[test]
    fn le_trajet_donne_la_route_en_debut_de_sequence_et_au_tournant() {
        let transversale: (&str, &[(f64, f64)]) = ("D3", &[(-200.0, 0.0), (200.0, 0.0)]);
        let routes = [PRINCIPALE, transversale];
        // Début de séquence au croisement, vers le nord.
        let depart = [0.0, 8.0, 16.0, 24.0].map(|y| (0.0, y));
        assert_eq!(trajet(&depart, 0, &routes).as_deref(), Some("D1"));
        // Virage de D1 vers D3, photo 2,5 m avant puis après, puis au milieu du croisement.
        let virage = |ecart: f64| {
            [-3.0, -2.0, -1.0, 0.0, 1.0, 2.0, 3.0].map(|k: f64| {
                let s = 9.0 * k + ecart;
                (s.max(0.0), s.min(0.0))
            })
        };
        assert_eq!(trajet(&virage(-2.5), 3, &routes).as_deref(), Some("D1"));
        assert_eq!(trajet(&virage(2.5), 3, &routes).as_deref(), Some("D3"));
        assert_eq!(trajet(&virage(0.0), 3, &routes), None);
        // Une photo isolée ne fait pas un trajet.
        assert_eq!(trajet(&[(0.0, 0.0), (0.0, 8.0)], 0, &routes), None);
    }

    #[test]
    fn le_trajet_ne_tranche_pas_sans_preuve() {
        // Entre deux voies parallèles, à 3,6 et 5,2 m : il n'en suit aucune.
        let paralleles: [(&str, &[(f64, f64)]); 2] = [
            ("D1", &[(-5.2, -200.0), (-5.2, 200.0)]),
            ("D2", &[(3.6, -200.0), (3.6, 200.0)]),
        ];
        let tout_droit = [-20.0, -10.0, 0.0, 10.0, 20.0].map(|y| (0.0, y));
        assert_eq!(trajet(&tout_droit, 2, &paralleles), None);
        // D1 finit 1 m plus loin, en biais ; la photo l'a déjà quittée pour D2, suivie ensuite.
        let relais: [(&str, &[(f64, f64)]); 2] = [
            ("D1", &[(0.0, -200.0), (0.0, 1.0)]),
            ("D2", &[(-60.0, -60.0), (60.0, 60.0)]),
        ];
        let passage = [
            (0.0, -24.0),
            (0.0, -16.0),
            (0.5, -8.0),
            (4.0, 0.5),
            (8.0, 8.0),
            (14.0, 14.0),
            (20.0, 20.0),
        ];
        assert_eq!(trajet(&passage, 3, &relais), None);
    }

    #[test]
    fn deux_bretelles_sans_nom_ne_font_pas_une_route_suivie() {
        // Bretelle, 40 m de D1, puis une autre bretelle : la photo est sur D1, au départ de la seconde.
        let routes: [(&str, &[(f64, f64)]); 3] = [
            ("", &[(-100.0, 0.0), (0.0, 0.0)]),
            ("D1", &[(0.0, -200.0), (0.0, 200.0)]),
            ("", &[(0.0, 40.0), (100.0, 40.0)]),
        ];
        let points = [
            (-50.0, 0.0),
            (-35.0, 0.0),
            (-10.0, 0.0),
            (0.0, 10.0),
            (0.0, 20.0),
            (0.0, 30.0),
            (0.0, 38.0),
            (10.0, 40.0),
            (35.0, 40.0),
            (50.0, 40.0),
        ];
        assert_eq!(trajet(&points, 6, &routes).as_deref(), Some("D1"));
    }

    #[test]
    fn une_route_en_plusieurs_troncons_ne_s_arrete_pas_a_leur_jonction() {
        let nord: (&str, &[(f64, f64)]) = ("D1", &[(0.0, 0.0), (0.0, 200.0)]);
        let sud: (&str, &[(f64, f64)]) = ("D1", &[(0.0, -200.0), (0.0, 0.0)]);
        let transversale: (&str, &[(f64, f64)]) = ("D3", &[(-200.0, 0.0), (200.0, 0.0)]);
        let tout_droit = [-20.0, -10.0, 0.0, 10.0, 20.0].map(|y| (0.0, y));
        assert_eq!(
            trajet(&tout_droit, 2, &[nord, sud, transversale]).as_deref(),
            Some("D1")
        );
    }

    #[test]
    fn les_photos_trop_proches_ou_trop_eloignees_en_rang_sont_ignorees() {
        let (mut photos, troncons, photo) = sequence_et_troncons();
        // Un passage lointain dans la séquence (rang 100) ne compte pas, la photo voisine (~15 m) non plus
        photos.push(PhotoDeSequence {
            rang: 100,
            position: LonLat {
                lon: 2.0,
                lat: 46.0005,
            },
        });
        photos.push(PhotoDeSequence {
            rang: 4,
            position: LonLat {
                lon: 2.0002,
                lat: 46.0,
            },
        });
        assert_eq!(route_suivie(&photos, &troncons, photo), Some("D1"));
    }

    #[test]
    fn les_photos_de_la_sequence_se_lisent_dans_la_reponse_de_panoramax() {
        let json = r#"{"features":[
            {"geometry":{"coordinates":[2.0,46.0]},"properties":{"geovisio:rank_in_collection":7}},
            {"geometry":{"coordinates":[2.1,46.1]},"properties":{}}]}"#;
        let photos = lire_photos_de_sequence(json).unwrap();
        assert_eq!(photos.len(), 1);
        assert_eq!(photos[0].rang, 7);
    }

    #[test]
    fn le_nom_de_voie_se_compare_sans_accents_ni_ponctuation() {
        assert_eq!(
            simplifier("Avenue  Raymond-Poincaré"),
            "avenue raymond poincare"
        );
        assert_eq!(
            simplifier("Rue du Sacré-Cœur"),
            simplifier("RUE DU SACRE COEUR")
        );
        assert_eq!(simplifier("  "), "");
    }

    #[test]
    fn deux_caps_au_meme_croisement_sont_deux_lieux() {
        let cle = |cap| cle_du_lieu(4.5, 47.2, cap, None);
        assert_ne!(cle(Some(0.0)), cle(Some(90.0)));
        assert_ne!(cle(Some(0.0)), cle(None));
        assert_eq!(cle(Some(90.0)), cle(Some(90.2)));
        assert_eq!(cle(Some(359.7)), cle(Some(0.2)));
        assert_eq!(cle(Some(f64::NAN)), cle(None));
    }

    #[test]
    fn routes_quasi_paralleles_departagees_par_importance() {
        let photo = p(0.0, 0.0);
        let angle = 5.0_f64.to_radians();
        let troncons = vec![
            troncon("C1", 5, "0", vec![p(0.2, -50.0), p(0.2, 50.0)], photo),
            troncon(
                "D974",
                2,
                "0",
                vec![
                    p(0.4 - 50.0 * angle.sin(), -50.0 * angle.cos()),
                    p(0.4 + 50.0 * angle.sin(), 50.0 * angle.cos()),
                ],
                photo,
            ),
        ];
        // Au cap 0°, C1 est exactement aligné mais D974 (à 5°) est bien plus importante au même niveau.
        assert_eq!(
            choisir_troncon(&troncons, None, Some(0.0)).unwrap().numero,
            "D974"
        );
        // Un cap non fini retombe sur l'importance au lieu de choisir au hasard.
        assert_eq!(
            choisir_troncon(&troncons, None, Some(f64::NAN))
                .unwrap()
                .numero,
            "D974"
        );
    }

    #[test]
    fn le_cache_de_capacite_nulle_ne_panique_pas() {
        let cache = CacheLieux::new(0);
        let lieu = Lieu {
            commune: Some("Dijon".to_owned()),
            complet: true,
            ..Lieu::default()
        };
        cache.garder("a".to_owned(), lieu);
        assert_eq!(cache.lire("a"), None);
    }

    #[test]
    fn le_centre_d_une_ecluse_ne_penche_pas_vers_son_premier_sommet() {
        let p = |x, y| Point2 { x, y };
        let ferme = [
            p(0.0, 0.0),
            p(40.0, 0.0),
            p(40.0, 8.0),
            p(0.0, 8.0),
            p(0.0, 0.0),
        ];
        assert_eq!(moyenne_des_sommets(&ferme), p(20.0, 4.0));
        assert_eq!(moyenne_des_sommets(&ferme[..4]), p(20.0, 4.0));
        assert_eq!(moyenne_des_sommets(&ferme[..1]), p(0.0, 0.0));
    }

    #[test]
    fn le_cache_garde_les_plus_recemment_lus() {
        let cache = CacheLieux::new(2);
        let lieu = |commune: &str| Lieu {
            commune: Some(commune.to_owned()),
            complet: true,
            ..Lieu::default()
        };
        cache.garder("a".to_owned(), lieu("A"));
        cache.garder("b".to_owned(), lieu("B"));
        assert_eq!(cache.lire("a"), Some(lieu("A")));
        // « b » est maintenant le moins récent : il sort quand « c » entre
        cache.garder("c".to_owned(), lieu("C"));
        assert_eq!(cache.lire("b"), None);
        assert_eq!(cache.lire("a"), Some(lieu("A")));
        assert_eq!(cache.lire("c"), Some(lieu("C")));
    }

    #[test]
    fn features_refuse_un_json_sans_tableau_features() {
        assert!(features(r#"{"error":"quota"}"#).is_err());
        assert!(features(r#"{"features":"pas un tableau"}"#).is_err());
        assert_eq!(features(r#"{"features":[]}"#).expect("vide").len(), 0);
    }

    /// Essai contre les vrais services, sur trois points : `cargo test -p services lieu_reel -- --ignored --nocapture`.
    #[test]
    #[ignore = "interroge la Géoplateforme"]
    fn lieu_reel() {
        let client = ClientWeb::new(
            crate::Application {
                dossier_cache: "visura-essai",
                agent: "visura-essai",
            },
            None,
        );
        for (nom, lon, lat) in [
            ("D974 entre deux PR", 4.77609093, 46.96775322),
            ("rue de Nolay", 4.6317, 46.9487),
            ("chemin de halage", 4.5545, 47.2602),
        ] {
            let lieu = decrire_lieu(&client, lon, lat, None, None).expect("lieu");
            println!("{nom} : {:?} -> {:?}", lieu, lieu.texte());
        }
    }
}
