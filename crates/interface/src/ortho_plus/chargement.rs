// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Données d'« Orthophoto + » : chargées par quelques fils, triées une fois pour toutes (ce qui se dessine, dans le
//! territoire seulement) et gardées en mémoire bornée. Seul ce que la carte montre à l'instant est demandé.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use eframe::egui::Context;
use geo::geodesie::{EmpriseWgs84, LonLat};
use services::ClientWeb;
use services::admin::{
    InfoCommune, PointRepere, charger_communes, charger_infos_communes, charger_pr_emprise,
};
use services::mvt::{CoucheMvt, EntiteMvt, GeometrieMvt, tuile_geoplateforme};
use walkers::TileId;

use super::noms_voies::{Rue, nom_de_voie, souder};
use crate::masque::FiltreTerritoire;

const FILS: usize = 4;
/// Demandes satisfaites gardées en mémoire.
const PRETES_MAX: usize = 512;
/// Attente avant de redemander ce qui a échoué.
const DELAI_NOUVEL_ESSAI: Duration = Duration::from_secs(10);
/// Côté d'une maille de points de repère, en degrés.
const COTE_MAILLE: f64 = 0.1;

/// Ce que la carte peut demander.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Demande {
    /// Tuile du Plan IGN : routes numérotées et noms.
    PlanIgn(TileId),
    /// Tuile de la BD TOPO : voies, leurs noms et leurs numéros.
    BdTopo(TileId),
    /// Limites de toutes les communes du département.
    Communes,
    /// Statuts administratifs, chefs-lieux de canton et populations des communes.
    HierarchieCommunes,
    /// Points de repère d'une maille (latitude, longitude, en mailles).
    Reperes(i32, i32),
}

/// Emprise d'une maille de points de repère.
pub fn emprise_maille(lat: i32, lon: i32) -> EmpriseWgs84 {
    EmpriseWgs84 {
        lon_min: f64::from(lon) * COTE_MAILLE,
        lat_min: f64::from(lat) * COTE_MAILLE,
        lon_max: f64::from(lon + 1) * COTE_MAILLE,
        lat_max: f64::from(lat + 1) * COTE_MAILLE,
    }
}

/// Maille (latitude, longitude) d'une position.
pub fn maille(position: LonLat) -> (i32, i32) {
    let indice = |degres: f64| (degres / COTE_MAILLE).floor() as i32;
    (indice(position.lat), indice(position.lon))
}

/// Route numérotée du Plan IGN.
pub struct Route {
    pub numero: String,
    pub lignes: Vec<Vec<LonLat>>,
}

/// Rang d'une localité déduit du Plan IGN (`toponyme_localite_ponc`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RangLocalite {
    GrandeVille,
    Ville,
    Commune,
    LieuDit,
}

/// Localité (ville, commune ou lieu-dit) issue du Plan IGN.
pub struct Localite {
    pub position: LonLat,
    pub texte: String,
    pub rang_ign: RangLocalite,
}

/// Numéro de route posé en un point, avec son importance BD TOPO (1 à 5) si connue.
pub struct NumeroRoute {
    pub position: LonLat,
    pub texte: String,
    pub importance: Option<u8>,
}

/// Limite d'une commune (un de ses anneaux).
pub struct Commune {
    pub emprise: EmpriseWgs84,
    pub sommets: Vec<LonLat>,
}

/// Réponse à une demande : seules les listes que la demande concerne sont remplies.
#[derive(Default)]
pub struct Donnees {
    /// Voies sans numéro.
    pub voies: Vec<Vec<LonLat>>,
    pub routes: Vec<Route>,
    pub numeros: Vec<NumeroRoute>,
    pub localites: Vec<Localite>,
    /// Voies sans numéro qui ont un nom.
    pub rues: Vec<Rue>,
    pub communes: Vec<Commune>,
    pub infos_communes: HashMap<String, InfoCommune>,
    pub reperes: Vec<PointRepere>,
}

fn attribut<'a>(entite: &'a EntiteMvt, nom: &str) -> &'a str {
    entite.attributs.get(nom).map_or("", |texte| texte.trim())
}

/// Morceaux de `ligne` dans le territoire, d'au moins deux points.
fn tronquer(ligne: &[LonLat], filtre: &FiltreTerritoire) -> Vec<Vec<LonLat>> {
    ligne
        .split(|&p| !filtre.contient_point(p))
        .filter(|morceau| morceau.len() >= 2)
        .map(<[LonLat]>::to_vec)
        .collect()
}

/// Lignes d'une entité, coupées au territoire ; vide pour des points ou des polygones.
fn lignes_du_territoire(entite: &EntiteMvt, filtre: &FiltreTerritoire) -> Vec<Vec<LonLat>> {
    match &entite.geometrie {
        GeometrieMvt::Lignes(lignes) => lignes.iter().flat_map(|l| tronquer(l, filtre)).collect(),
        GeometrieMvt::Points(_) | GeometrieMvt::Anneaux(_) => Vec::new(),
    }
}

/// Sommet du milieu de la première ligne.
fn milieu(lignes: &[Vec<LonLat>]) -> Option<LonLat> {
    let ligne = lignes.first()?;
    ligne.get(ligne.len() / 2).copied()
}

/// Classement d'une localité à partir des attributs `symbo` et `txt_typo` du Plan IGN.
pub fn rang_localite_ign(symbo: &str, txt_typo: &str) -> RangLocalite {
    let est_lieu_dit_ou_quartier = matches!(symbo, "LIEU-DIT-HABITE" | "QUARTIER")
        || txt_typo.starts_with("BAT_HAMEAU")
        || txt_typo.starts_with("BAT_QUARTIER")
        || txt_typo.starts_with("TYPO_E_")
        || matches!(txt_typo, "TYPO_A_9" | "TYPO_A_10");
    if est_lieu_dit_ou_quartier {
        return RangLocalite::LieuDit;
    }
    if matches!(
        txt_typo,
        "commune 1"
            | "TYPO_A_1"
            | "BAT_COMMUNE_1"
            | "BAT_COMMUNE_1_T"
            | "commune 2"
            | "commune 2 capitale"
            | "TYPO_A_2"
            | "BAT_COMMUNE_2"
            | "BAT_COMMUNE-2"
            | "BAT_COMMUNE_2_T"
    ) {
        return RangLocalite::GrandeVille;
    }
    if matches!(
        txt_typo,
        "commune 3"
            | "commune 3 capitale"
            | "TYPO_A_3"
            | "BAT_COMMUNE_3"
            | "BAT_COMMUNE_3_T"
            | "TYPO_A_4"
            | "BAT_COMMUNE_4"
            | "BAT_COMMUNE_4_T"
    ) {
        return RangLocalite::Ville;
    }
    if matches!(txt_typo, "TYPO_A_6" | "TYPO_A_7" | "TYPO_A_8")
        && !matches!(symbo, "COMMUNE_CHEF_LIEU" | "COMMUNE_FUSIONNEE")
    {
        return RangLocalite::LieuDit;
    }
    RangLocalite::Commune
}

impl Donnees {
    fn du_plan_ign(couches: &[CoucheMvt], filtre: &FiltreTerritoire) -> Self {
        let mut donnees = Self::default();
        for couche in couches {
            for entite in &couche.entites {
                let texte = attribut(entite, "texte");
                let lignes = lignes_du_territoire(entite, filtre);
                match couche.nom.as_str() {
                    "toponyme_routier_numero_lin" => {
                        if let Some(position) = milieu(&lignes).filter(|_| !texte.is_empty()) {
                            donnees.numeros.push(NumeroRoute {
                                position,
                                texte: texte.to_owned(),
                                importance: None,
                            });
                        }
                        donnees.routes.push(Route {
                            numero: texte.to_owned(),
                            lignes,
                        });
                    }
                    "toponyme_localite_ponc" => {
                        let GeometrieMvt::Points(points) = &entite.geometrie else {
                            continue;
                        };
                        let position = points.first().copied();
                        if let Some(position) =
                            position.filter(|&p| !texte.is_empty() && filtre.contient_point(p))
                        {
                            let symbo = attribut(entite, "symbo");
                            let txt_typo = attribut(entite, "txt_typo");
                            donnees.localites.push(Localite {
                                position,
                                texte: texte.to_owned(),
                                rang_ign: rang_localite_ign(symbo, txt_typo),
                            });
                        }
                    }
                    _ => {}
                }
            }
        }
        donnees
    }

    fn de_la_bd_topo(couches: &[CoucheMvt], filtre: &FiltreTerritoire) -> Self {
        let mut donnees = Self::default();
        let mut troncons_nommes = Vec::new();
        for entite in couches.iter().flat_map(|couche| &couche.entites) {
            let lignes = lignes_du_territoire(entite, filtre);
            let nature = attribut(entite, "nature");
            let numero = attribut(entite, "cpx_numero");
            let europeen = attribut(entite, "cpx_numero_route_europeenne");
            let importance = attribut(entite, "importance").parse::<u8>().ok();
            if !matches!(nature, "Bretelle" | "Rond-point") {
                let texte = format!("{europeen} {numero}");
                let texte = texte.trim();
                if let Some(position) = milieu(&lignes).filter(|_| !texte.is_empty()) {
                    donnees.numeros.push(NumeroRoute {
                        position,
                        texte: texte.to_owned(),
                        importance,
                    });
                }
            }
            let a_dessiner = !matches!(nature, "Sentier" | "Escalier" | "Bac ou liaison maritime");
            if numero.is_empty() && a_dessiner {
                let nom = nom_de_voie(
                    attribut(entite, "nom_voie_ban_gauche"),
                    attribut(entite, "nom_voie_ban_droite"),
                    attribut(entite, "nom_collaboratif_gauche"),
                    attribut(entite, "nom_collaboratif_droite"),
                );
                if !nom.is_empty() {
                    troncons_nommes.extend(lignes.iter().map(|l| (nom.clone(), l.clone())));
                }
                donnees.voies.extend(lignes);
            }
        }
        donnees.rues = souder(troncons_nommes);
        donnees
    }

    fn des_communes(anneaux: Vec<Vec<LonLat>>) -> Self {
        let communes = anneaux
            .into_iter()
            .filter(|sommets| sommets.len() >= 3)
            .map(|sommets| Commune {
                emprise: emprise(&sommets),
                sommets,
            })
            .collect();
        Self {
            communes,
            ..Self::default()
        }
    }
}

fn emprise(sommets: &[LonLat]) -> EmpriseWgs84 {
    let vide = EmpriseWgs84 {
        lon_min: f64::INFINITY,
        lat_min: f64::INFINITY,
        lon_max: f64::NEG_INFINITY,
        lat_max: f64::NEG_INFINITY,
    };
    sommets.iter().fold(vide, |e, p| EmpriseWgs84 {
        lon_min: e.lon_min.min(p.lon),
        lat_min: e.lat_min.min(p.lat),
        lon_max: e.lon_max.max(p.lon),
        lat_max: e.lat_max.max(p.lat),
    })
}

fn charger(
    client: &ClientWeb,
    filtre: &FiltreTerritoire,
    code_departement: &str,
    demande: Demande,
) -> Result<Donnees, String> {
    let tuile = |jeu, t: TileId, couches: &[&str]| {
        tuile_geoplateforme(client, jeu, (t.zoom, t.x, t.y), couches)
    };
    match demande {
        Demande::PlanIgn(t) => {
            let couches = ["toponyme_routier_numero_lin", "toponyme_localite_ponc"];
            Ok(Donnees::du_plan_ign(
                &tuile("PLAN.IGN", t, &couches)?,
                filtre,
            ))
        }
        Demande::BdTopo(t) => Ok(Donnees::de_la_bd_topo(
            &tuile("BDTOPO", t, &["troncon_de_route"])?,
            filtre,
        )),
        Demande::Communes => charger_communes(client, code_departement).map(Donnees::des_communes),
        Demande::HierarchieCommunes => {
            charger_infos_communes(client, code_departement).map(|infos_communes| Donnees {
                infos_communes,
                ..Donnees::default()
            })
        }
        Demande::Reperes(lat, lon) => {
            let e = emprise_maille(lat, lon);
            let mut reperes =
                charger_pr_emprise(client, e.lat_min, e.lon_min, e.lat_max, e.lon_max)?;
            reperes.retain(|pr| filtre.contient_point(pr.position));
            Ok(Donnees {
                reperes,
                ..Donnees::default()
            })
        }
    }
}

#[derive(Default)]
struct Etat {
    /// Demandes de la vue affichée qui restent à charger ; la dernière passe en premier.
    attente: Vec<Demande>,
    /// Demandes qu'un fil est en train de charger.
    en_charge: HashSet<Demande>,
    pretes: HashMap<Demande, Arc<Donnees>>,
    /// Demandes satisfaites qui peuvent être retirées de la mémoire, de la plus ancienne à la plus récente.
    arrivees: VecDeque<Demande>,
    echecs: HashMap<Demande, Instant>,
    /// Augmente à chaque arrivée.
    version: u64,
    /// Vrai une fois les fils de chargement lancés à la première demande.
    fils_lances: bool,
    arret: bool,
}

impl Etat {
    /// Remplace l'attente par ce qui manque à la vue affichée : ce qui n'est plus visible est abandonné.
    /// Retourne vrai si l'attente change et contient au moins une demande.
    fn demander(&mut self, visibles: Vec<Demande>, maintenant: Instant) -> bool {
        let nouvelle: Vec<Demande> = visibles
            .into_iter()
            .filter(|demande| {
                let echec_recent = self.echecs.get(demande).is_some_and(|&quand| {
                    maintenant.saturating_duration_since(quand) < DELAI_NOUVEL_ESSAI
                });
                !echec_recent
                    && !self.pretes.contains_key(demande)
                    && !self.en_charge.contains(demande)
            })
            .collect();
        let change = nouvelle != self.attente;
        self.attente = nouvelle;
        change && !self.attente.is_empty()
    }

    fn prendre(&mut self) -> Option<Demande> {
        let demande = self.attente.pop()?;
        self.en_charge.insert(demande);
        Some(demande)
    }

    fn ranger(&mut self, demande: Demande, resultat: Result<Donnees, String>, maintenant: Instant) {
        self.en_charge.remove(&demande);
        let Ok(donnees) = resultat else {
            self.echecs.insert(demande, maintenant);
            return;
        };
        self.echecs.remove(&demande);
        self.pretes.insert(demande, Arc::new(donnees));
        // Une seule de chaque, utile partout : jamais retirée.
        if !matches!(demande, Demande::Communes | Demande::HierarchieCommunes) {
            self.arrivees.push_back(demande);
        }
        self.version += 1;
        while self.arrivees.len() > PRETES_MAX {
            if let Some(ancienne) = self.arrivees.pop_front() {
                self.pretes.remove(&ancienne);
            }
        }
    }
}

struct Partage {
    etat: Mutex<Etat>,
    reveil: Condvar,
    client: Arc<ClientWeb>,
    contexte: Context,
    filtre: Arc<FiltreTerritoire>,
    code_departement: &'static str,
}

fn verrouiller(etat: &Mutex<Etat>) -> MutexGuard<'_, Etat> {
    etat.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Garde de sécurité : si le fil panique pendant un chargement, la demande est retirée d'`en_charge` et marquée en échec.
struct GardePanique<'a> {
    partage: &'a Partage,
    demande: Option<Demande>,
}

impl Drop for GardePanique<'_> {
    fn drop(&mut self) {
        if let Some(demande) = self.demande.take() {
            verrouiller(&self.partage.etat).ranger(
                demande,
                Err("chargement interrompu".to_owned()),
                Instant::now(),
            );
            self.partage
                .contexte
                .request_repaint_after(DELAI_NOUVEL_ESSAI);
            self.partage.contexte.request_repaint();
        }
    }
}

impl Partage {
    fn boucle(&self) {
        loop {
            let demande = {
                let mut etat = verrouiller(&self.etat);
                loop {
                    if etat.arret {
                        return;
                    }
                    if let Some(demande) = etat.prendre() {
                        break demande;
                    }
                    etat = self
                        .reveil
                        .wait(etat)
                        .unwrap_or_else(PoisonError::into_inner);
                }
            };
            let mut garde = GardePanique {
                partage: self,
                demande: Some(demande),
            };
            let resultat = charger(&self.client, &self.filtre, self.code_departement, demande);
            if resultat.is_err() {
                self.contexte.request_repaint_after(DELAI_NOUVEL_ESSAI);
            }
            garde.demande = None;
            verrouiller(&self.etat).ranger(demande, resultat, Instant::now());
            self.contexte.request_repaint();
        }
    }
}

/// Fils de chargement et données prêtes ; les fils s'arrêtent quand il est abandonné.
pub struct Chargeur {
    partage: Arc<Partage>,
}

impl Drop for Chargeur {
    fn drop(&mut self) {
        verrouiller(&self.partage.etat).arret = true;
        self.partage.reveil.notify_all();
    }
}

impl Chargeur {
    /// Les fils de chargement démarrent à la première demande.
    pub fn new(
        client: Arc<ClientWeb>,
        contexte: Context,
        filtre: Arc<FiltreTerritoire>,
        code_departement: &'static str,
    ) -> Self {
        let partage = Arc::new(Partage {
            etat: Mutex::new(Etat::default()),
            reveil: Condvar::new(),
            client,
            contexte,
            filtre,
            code_departement,
        });
        Self { partage }
    }

    pub fn filtre(&self) -> &FiltreTerritoire {
        &self.partage.filtre
    }

    /// Demande ce que montre la vue affichée, à chaque image ; la dernière demande de la liste est servie la première.
    pub fn demander(&self, visibles: Vec<Demande>) {
        let mut etat = verrouiller(&self.partage.etat);
        let reveiller = etat.demander(visibles, Instant::now());
        if etat.attente.is_empty() {
            return;
        }
        let lancer = !etat.fils_lances && !etat.arret;
        if lancer {
            etat.fils_lances = true;
        }
        drop(etat);
        if lancer {
            for _ in 0..FILS {
                let partage = Arc::clone(&self.partage);
                std::thread::spawn(move || partage.boucle());
            }
        } else if reveiller {
            self.partage.reveil.notify_all();
        }
    }

    /// Données déjà là pour ces demandes.
    pub fn pretes(&self, demandes: &[Demande]) -> Vec<Arc<Donnees>> {
        let etat = verrouiller(&self.partage.etat);
        demandes
            .iter()
            .filter_map(|demande| etat.pretes.get(demande).cloned())
            .collect()
    }

    /// Donne la réponse à une demande, sans réseau.
    #[cfg(test)]
    pub fn poser(&self, demande: Demande, donnees: Donnees) {
        verrouiller(&self.partage.etat)
            .pretes
            .insert(demande, Arc::new(donnees));
    }

    pub fn en_cours(&self) -> bool {
        let etat = verrouiller(&self.partage.etat);
        !etat.attente.is_empty() || !etat.en_charge.is_empty()
    }

    /// Change à chaque arrivée de données.
    pub fn version(&self) -> u64 {
        verrouiller(&self.partage.etat).version
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(lon: f64, lat: f64) -> LonLat {
        LonLat { lon, lat }
    }

    /// Territoire carré de 5 à 6° de longitude et de 47 à 48° de latitude.
    fn filtre() -> FiltreTerritoire {
        let carre = vec![p(5.0, 47.0), p(6.0, 47.0), p(6.0, 48.0), p(5.0, 48.0)];
        FiltreTerritoire::depuis_anneaux(&[carre], &[])
    }

    fn entite(geometrie: GeometrieMvt, attributs: &[(&str, &str)]) -> EntiteMvt {
        EntiteMvt {
            geometrie,
            attributs: attributs
                .iter()
                .map(|(nom, valeur)| ((*nom).to_owned(), (*valeur).to_owned()))
                .collect(),
        }
    }

    fn ligne() -> GeometrieMvt {
        GeometrieMvt::Lignes(vec![vec![p(5.1, 47.5), p(5.2, 47.5), p(5.3, 47.5)]])
    }

    fn numeros(numeros: &[NumeroRoute]) -> Vec<&str> {
        numeros.iter().map(|n| n.texte.as_str()).collect()
    }

    fn localites(localites: &[Localite]) -> Vec<&str> {
        localites.iter().map(|l| l.texte.as_str()).collect()
    }

    #[test]
    fn une_ligne_est_coupee_au_territoire() {
        let dehors = p(6.5, 47.5);
        let ligne = [
            p(5.1, 47.5),
            p(5.2, 47.5),
            dehors,
            p(5.3, 47.5),
            dehors,
            p(5.4, 47.5),
            p(5.5, 47.5),
            p(5.6, 47.5),
        ];
        let morceaux = tronquer(&ligne, &filtre());
        assert_eq!(morceaux.iter().map(Vec::len).collect::<Vec<_>>(), [2, 3]);
    }

    #[test]
    fn la_bd_topo_donne_les_voies_sans_numero_et_les_numeros() {
        let couches = [CoucheMvt {
            nom: "troncon_de_route".to_owned(),
            entites: vec![
                entite(ligne(), &[("nature", "Route à 1 chaussée")]),
                entite(ligne(), &[("nature", "Sentier")]),
                entite(
                    ligne(),
                    &[
                        ("nature", "Route à 1 chaussée"),
                        ("cpx_numero", "D974"),
                        ("importance", "2"),
                    ],
                ),
                entite(ligne(), &[("nature", "Rond-point"), ("cpx_numero", "D700")]),
                entite(
                    ligne(),
                    &[
                        ("nature", "Type autoroutier"),
                        ("cpx_numero", "A31"),
                        ("cpx_numero_route_europeenne", "E17"),
                        ("importance", "1"),
                    ],
                ),
            ],
        }];
        let donnees = Donnees::de_la_bd_topo(&couches, &filtre());
        assert_eq!(donnees.voies.len(), 1);
        assert_eq!(numeros(&donnees.numeros), ["D974", "E17 A31"]);
        assert_eq!(donnees.numeros[0].importance, Some(2));
        assert_eq!(donnees.numeros[0].position, p(5.2, 47.5));
    }

    #[test]
    fn seules_les_voies_sans_numero_donnent_un_nom() {
        let nommee = |attributs: &[(&str, &str)]| entite(ligne(), attributs);
        let couches = [CoucheMvt {
            nom: "troncon_de_route".to_owned(),
            entites: vec![
                nommee(&[("nom_collaboratif_droite", "R DES LILAS")]),
                nommee(&[("nom_voie_ban_gauche", "Rue Haute"), ("cpx_numero", "D974")]),
                nommee(&[
                    ("nom_voie_ban_gauche", "Sente Basse"),
                    ("nature", "Sentier"),
                ]),
            ],
        }];
        let donnees = Donnees::de_la_bd_topo(&couches, &filtre());
        let noms: Vec<&str> = donnees.rues.iter().map(|rue| rue.nom.as_str()).collect();
        assert_eq!(noms, ["Rue des Lilas"]);
    }

    #[test]
    fn le_plan_ign_donne_les_routes_et_les_noms_du_territoire() {
        let couche = |nom: &str, entites| CoucheMvt {
            nom: nom.to_owned(),
            entites,
        };
        let point = |lon| GeometrieMvt::Points(vec![p(lon, 47.5)]);
        let couches = [
            couche(
                "toponyme_routier_numero_lin",
                vec![entite(ligne(), &[("texte", " D 996 ")])],
            ),
            couche(
                "toponyme_localite_ponc",
                vec![
                    entite(
                        point(5.5),
                        &[
                            ("texte", "Dijon"),
                            ("txt_typo", "TYPO_A_2"),
                            ("symbo", "COMMUNE_CHEF_LIEU"),
                        ],
                    ),
                    entite(
                        point(5.5),
                        &[
                            ("texte", "Les Granges"),
                            ("symbo", "LIEU-DIT-HABITE"),
                            ("txt_typo", "TYPO_E_GE"),
                        ],
                    ),
                    entite(point(6.5), &[("texte", "Dole")]),
                    entite(point(5.5), &[]),
                ],
            ),
        ];
        let donnees = Donnees::du_plan_ign(&couches, &filtre());
        assert_eq!(donnees.routes[0].numero, "D 996");
        assert_eq!(numeros(&donnees.numeros), ["D 996"]);
        assert_eq!(localites(&donnees.localites), ["Dijon", "Les Granges"]);
        assert_eq!(donnees.localites[0].rang_ign, RangLocalite::GrandeVille);
        assert_eq!(donnees.localites[1].rang_ign, RangLocalite::LieuDit);
    }

    #[test]
    fn l_attente_suit_la_vue_et_ne_redemande_pas_ce_qui_charge_ou_est_pret() {
        let mut etat = Etat::default();
        let t0 = Instant::now();
        let maille = |lon| Demande::Reperes(470, lon);
        etat.demander(vec![maille(50), maille(51), maille(52)], t0);
        assert_eq!(etat.prendre(), Some(maille(52)), "la dernière d'abord");
        etat.demander(vec![maille(51), maille(52), maille(53)], t0);
        assert_eq!(etat.attente, [maille(51), maille(53)]);
        etat.ranger(maille(52), Ok(Donnees::default()), t0);
        assert_eq!(etat.version, 1);
        etat.demander(vec![maille(52)], t0);
        assert!(etat.attente.is_empty());
    }

    #[test]
    fn un_echec_est_retente_apres_le_delai() {
        let mut etat = Etat::default();
        let t0 = Instant::now();
        etat.demander(vec![Demande::Communes], t0);
        etat.prendre();
        etat.ranger(Demande::Communes, Err("en panne".to_owned()), t0);
        assert_eq!(etat.version, 0, "rien de nouveau à dessiner");
        etat.demander(vec![Demande::Communes], t0 + DELAI_NOUVEL_ESSAI / 2);
        assert!(etat.attente.is_empty());
        etat.demander(vec![Demande::Communes], t0 + DELAI_NOUVEL_ESSAI);
        assert_eq!(etat.attente, [Demande::Communes]);
    }

    #[test]
    fn la_memoire_est_bornee() {
        let mut etat = Etat::default();
        let t0 = Instant::now();
        let n = PRETES_MAX as i32 + 3;
        etat.ranger(Demande::Communes, Ok(Donnees::default()), t0);
        for lon in 0..n {
            etat.ranger(Demande::Reperes(0, lon), Ok(Donnees::default()), t0);
        }
        assert_eq!(etat.pretes.len(), PRETES_MAX + 1);
        assert!(etat.pretes.contains_key(&Demande::Communes));
        assert!(!etat.pretes.contains_key(&Demande::Reperes(0, 2)));
    }

    #[test]
    fn une_maille_contient_sa_position() {
        let position = p(5.04, 47.32);
        let (lat, lon) = maille(position);
        assert!(emprise_maille(lat, lon).contient(position));
    }

    #[test]
    fn les_fils_ne_demarrent_qu_a_la_premiere_demande() {
        let application = services::Application {
            dossier_cache: "essai",
            agent: "essai",
        };
        let client = Arc::new(ClientWeb::new(application, None));
        let chargeur = Chargeur::new(client, Context::default(), Arc::new(filtre()), "21");
        assert!(!verrouiller(&chargeur.partage.etat).fils_lances);

        chargeur.demander(Vec::new());
        assert!(!verrouiller(&chargeur.partage.etat).fils_lances);

        chargeur.poser(Demande::Communes, Donnees::default());
        chargeur.demander(vec![Demande::Communes]);
        assert!(!verrouiller(&chargeur.partage.etat).fils_lances);
    }

    #[test]
    fn une_panique_retire_la_demande_en_charge() {
        let application = services::Application {
            dossier_cache: "essai",
            agent: "essai",
        };
        let client = Arc::new(ClientWeb::new(application, None));
        let chargeur = Chargeur::new(client, Context::default(), Arc::new(filtre()), "21");
        let demande = Demande::Reperes(1, 2);
        verrouiller(&chargeur.partage.etat)
            .en_charge
            .insert(demande);

        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _garde = GardePanique {
                partage: &chargeur.partage,
                demande: Some(demande),
            };
            panic!("panique simulée");
        }));

        let etat = verrouiller(&chargeur.partage.etat);
        assert!(!etat.en_charge.contains(&demande));
        assert!(etat.echecs.contains_key(&demande));
    }
}
