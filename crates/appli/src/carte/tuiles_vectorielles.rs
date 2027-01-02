// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Réserve de tuiles vectorielles de la carte (filaire Panoramax, cadastre) : seules les tuiles visibles sont chargées,
//! par quelques fils, et gardées en mémoire bornée. Chaque tuile est préparée une fois, à son arrivée.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use eframe::egui::{Context, Pos2, Rect, vec2};
use geo::geodesie::LonLat;
use interface::masque::FiltreTerritoire;
use interface::tuiles::emprise_tuile;
use walkers::{Projector, TileId};

const FILS: usize = 4;
/// Tuiles gardées en mémoire, et tuiles demandées en attente au plus.
const TUILES_MAX: usize = 256;
const FILE_MAX: usize = 200;
/// Tuiles visibles demandées au plus pour une image : une carte en plein écran 4K en montre environ 170.
const VISIBLES_MAX: usize = 200;
/// Échecs gardés en mémoire au plus (au-delà, les expirés sont purgés, puis la table est vidée).
const ECHECS_MAX: usize = 512;
/// Attente avant de redemander une tuile qui a échoué.
const DELAI_NOUVEL_ESSAI: Duration = Duration::from_secs(10);
/// Côté, en points d'écran, d'une tuile affichée à son propre zoom.
pub const COTE_TUILE: f64 = 256.0;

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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CleTuile {
    pub z: u8,
    pub x: u32,
    pub y: u32,
}

/// Télécharge et prépare une tuile.
type Charger<T> = Arc<dyn Fn(CleTuile) -> Result<T, String> + Send + Sync>;

struct Etat<T> {
    /// `None` : demandée, pas encore arrivée.
    tuiles: HashMap<CleTuile, Option<Arc<T>>>,
    arrivees: VecDeque<CleTuile>,
    attente: Vec<CleTuile>,
    echecs: HashMap<CleTuile, Instant>,
    /// Vrai si le dernier chargement a échoué.
    en_panne: bool,
    /// Vrai si une tuile a été ajoutée à `attente` depuis le dernier réveil des fils.
    travail_nouveau: bool,
    /// Vrai une fois les fils de chargement lancés à la première demande.
    fils_lances: bool,
    arret: bool,
    /// Augmente à chaque changement de ce qui est dessiné : le cache de la carte s'en sert pour savoir s'il est périmé.
    version: u64,
    /// Génération du chargeur : toute tuile chargée par un ancien chargeur est ignorée.
    generation: u64,
    charger: Charger<T>,
    /// Territoire hors duquel aucune tuile n'est demandée ni rendue.
    limite: Option<Arc<FiltreTerritoire>>,
}

impl<T> Etat<T> {
    fn new(charger: Charger<T>) -> Self {
        Self {
            tuiles: HashMap::new(),
            arrivees: VecDeque::new(),
            attente: Vec::new(),
            echecs: HashMap::new(),
            en_panne: false,
            travail_nouveau: false,
            fils_lances: false,
            arret: false,
            version: 0,
            generation: 0,
            charger,
            limite: None,
        }
    }

    fn limiter_a(&mut self, limite: Arc<FiltreTerritoire>) {
        // Les demandes en attente hors de la nouvelle limite sont abandonnées.
        let (gardees, ecartees): (Vec<_>, Vec<_>) = std::mem::take(&mut self.attente)
            .into_iter()
            .partition(|&cle| touche(&limite, cle));
        self.attente = gardees;
        for cle in ecartees {
            self.tuiles.remove(&cle);
        }
        self.limite = Some(limite);
        self.version += 1;
    }

    /// Abandonne les demandes en attente qui ne sont plus visibles.
    fn oublier_l_invisible(&mut self, visibles: &[CleTuile]) {
        let tuiles = &mut self.tuiles;
        self.attente.retain(|cle| {
            let visible = visibles.contains(cle);
            if !visible {
                tuiles.remove(cle);
            }
            visible
        });
    }

    /// Tuile arrivée, ou `None` en la mettant en attente de chargement.
    fn consulter(&mut self, cle: CleTuile) -> Option<Arc<T>> {
        if let Some(entree) = self.tuiles.get(&cle) {
            return entree.clone();
        }
        if self
            .echecs
            .get(&cle)
            .is_some_and(|quand| quand.elapsed() < DELAI_NOUVEL_ESSAI)
        {
            return None;
        }
        self.tuiles.insert(cle, None);
        self.attente.push(cle);
        self.travail_nouveau = true;
        // File pleine : les plus anciennes demandes, devenues invisibles, sont abandonnées.
        while self.attente.len() > FILE_MAX {
            let ancienne = self.attente.remove(0);
            self.tuiles.remove(&ancienne);
        }
        None
    }

    /// Dit s'il y a du travail nouveau pour les fils depuis le dernier appel.
    fn prendre_travail_nouveau(&mut self) -> bool {
        std::mem::take(&mut self.travail_nouveau)
    }

    /// Plus proche tuile déjà chargée, à un zoom inférieur, qui recouvre `cle`.
    fn remplacante(&self, cle: CleTuile) -> Option<(CleTuile, Arc<T>)> {
        (1..=cle.z).find_map(|ecart| {
            let parente = CleTuile {
                z: cle.z - ecart,
                x: cle.x >> ecart,
                y: cle.y >> ecart,
            };
            Some((parente, self.tuiles.get(&parente)?.clone()?))
        })
    }

    fn ranger(&mut self, cle: CleTuile, generation: u64, resultat: Result<T, String>) {
        if generation != self.generation {
            return;
        }
        self.version += 1;
        self.en_panne = resultat.is_err();
        match resultat {
            Ok(tuile) => {
                self.tuiles.insert(cle, Some(Arc::new(tuile)));
                self.arrivees.push_back(cle);
                while self.arrivees.len() > TUILES_MAX {
                    if let Some(ancienne) = self.arrivees.pop_front() {
                        self.tuiles.remove(&ancienne);
                    }
                }
            }
            Err(_) => {
                self.tuiles.remove(&cle);
                if self.echecs.len() >= ECHECS_MAX {
                    self.echecs
                        .retain(|_, instant| instant.elapsed() < DELAI_NOUVEL_ESSAI);
                    if self.echecs.len() >= ECHECS_MAX {
                        self.echecs.clear();
                    }
                }
                self.echecs.insert(cle, Instant::now());
            }
        }
    }
}

struct Partage<T> {
    etat: Mutex<Etat<T>>,
    reveil: Condvar,
    contexte: Context,
}

impl<T> Partage<T> {
    fn verrouiller(&self) -> MutexGuard<'_, Etat<T>> {
        self.etat.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn boucle(&self) {
        loop {
            let (cle, generation, charger) = {
                let mut etat = self.verrouiller();
                loop {
                    if etat.arret {
                        return;
                    }
                    // La demande la plus récente (la dernière arrivée) est celle de la vue courante.
                    if let Some(cle) = etat.attente.pop() {
                        break (cle, etat.generation, Arc::clone(&etat.charger));
                    }
                    etat = self
                        .reveil
                        .wait(etat)
                        .unwrap_or_else(PoisonError::into_inner);
                }
            };
            let resultat = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| charger(cle)))
                .unwrap_or_else(|_| Err("chargement interrompu".to_owned()));
            let echec = resultat.is_err();
            self.verrouiller().ranger(cle, generation, resultat);
            self.contexte.request_repaint();
            if echec {
                // Au repos, rien d'autre ne lancerait le nouvel essai.
                self.contexte.request_repaint_after(DELAI_NOUVEL_ESSAI);
            }
        }
    }
}

/// Tuile prête à dessiner.
pub struct TuilePrete<T> {
    /// Emprise à l'écran de la tuile demandée.
    pub emprise: Rect,
    /// Emprise à l'écran de la tuile dont vient `contenu` : plus grande quand une tuile moins détaillée remplace celle
    /// demandée.
    pub emprise_du_contenu: Rect,
    pub contenu: Arc<T>,
}

pub struct ReserveTuiles<T> {
    partage: Arc<Partage<T>>,
    nb_fils: usize,
}

impl<T> Drop for ReserveTuiles<T> {
    fn drop(&mut self) {
        self.partage.verrouiller().arret = true;
        self.partage.reveil.notify_all();
    }
}

impl<T: Send + Sync + 'static> ReserveTuiles<T> {
    /// `charger` est appelé hors du fil de l'interface. Les fils démarrent à la première demande.
    pub fn new(
        contexte: Context,
        charger: impl Fn(CleTuile) -> Result<T, String> + Send + Sync + 'static,
    ) -> Self {
        Self::avec_fils(contexte, FILS, charger)
    }

    /// Comme [`Self::new`], en fixant le nombre de fils de chargement (au moins 1).
    pub fn avec_fils(
        contexte: Context,
        nb_fils: usize,
        charger: impl Fn(CleTuile) -> Result<T, String> + Send + Sync + 'static,
    ) -> Self {
        let partage = Arc::new(Partage {
            etat: Mutex::new(Etat::new(Arc::new(charger))),
            reveil: Condvar::new(),
            contexte,
        });
        Self {
            partage,
            nb_fils: nb_fils.max(1),
        }
    }

    fn notifier_si_travail(&self, mut etat: MutexGuard<'_, Etat<T>>) {
        if !etat.prendre_travail_nouveau() {
            return;
        }
        let a_lancer = if !etat.fils_lances && !etat.arret {
            etat.fils_lances = true;
            self.nb_fils
        } else {
            0
        };
        drop(etat);
        for _ in 0..a_lancer {
            let partage = Arc::clone(&self.partage);
            std::thread::spawn(move || partage.boucle());
        }
        if a_lancer == 0 {
            self.partage.reveil.notify_all();
        }
    }

    /// Vrai tant que des tuiles sont attendues.
    pub fn en_cours(&self) -> bool {
        let etat = self.partage.verrouiller();
        etat.tuiles.values().any(Option::is_none)
    }

    /// Vrai si le serveur n'a pas fourni la dernière tuile demandée.
    pub fn en_panne(&self) -> bool {
        self.partage.verrouiller().en_panne
    }

    /// Version de ce qui est dessiné : change quand une tuile arrive ou échoue, et à la remise à zéro.
    pub fn version(&self) -> u64 {
        self.partage.verrouiller().version
    }

    /// Vide la mémoire (après le vidage du cache) et ignore les tuiles déjà en vol.
    pub fn reinitialiser(&self) {
        let mut etat = self.partage.verrouiller();
        etat.generation += 1;
        etat.en_panne = false;
        etat.tuiles.clear();
        etat.attente.clear();
        etat.arrivees.clear();
        etat.echecs.clear();
        etat.version += 1;
    }

    /// Écarte désormais les tuiles qui ne touchent pas `filtre`.
    pub fn limiter_a(&self, filtre: Arc<FiltreTerritoire>) {
        self.partage.verrouiller().limiter_a(filtre);
        self.partage.contexte.request_repaint();
    }

    /// Change la source des tuiles : écarte celles déjà chargées et ignore celles qui arriveraient de l'ancienne.
    pub fn changer_de_source(
        &self,
        charger: impl Fn(CleTuile) -> Result<T, String> + Send + Sync + 'static,
    ) {
        let mut etat = self.partage.verrouiller();
        etat.charger = Arc::new(charger);
        etat.generation += 1;
        etat.version += 1;
        etat.tuiles.clear();
        etat.arrivees.clear();
        etat.attente.clear();
        etat.echecs.clear();
        etat.en_panne = false;
        drop(etat);
        self.partage.reveil.notify_all();
        self.partage.contexte.request_repaint();
    }

    /// Demande les tuiles de zoom `z` visibles qui manquent (ou dont le dernier échec est assez ancien pour un nouvel
    /// essai), et abandonne les autres ; `z` absent : rien n'est visible à ce zoom. À appeler à chaque image : le dessin,
    /// lui, peut venir du cache des couches fixes et ne rien demander.
    pub fn demander_visibles(&self, projector: &Projector, zone: Rect, z: Option<u8>) {
        let mut etat = self.partage.verrouiller();
        let cles = z
            .map(|z| tuiles_visibles(projector, zone, z, etat.limite.as_deref()))
            .unwrap_or_default();
        etat.oublier_l_invisible(&cles);
        for cle in cles {
            let _ = etat.consulter(cle);
        }
        self.notifier_si_travail(etat);
    }

    /// Tuiles de zoom `z` visibles ; une tuile qui manque est remplacée par une tuile moins détaillée déjà chargée.
    pub fn visibles(
        &self,
        projector: &Projector,
        cadrage: &Cadrage,
        zone: Rect,
        z: u8,
    ) -> Vec<TuilePrete<T>> {
        let mut etat = self.partage.verrouiller();
        let cles = tuiles_visibles(projector, zone, z, etat.limite.as_deref());
        let resultats = cles
            .into_iter()
            .filter_map(|demandee| {
                let (cle, contenu) = match etat.consulter(demandee) {
                    Some(contenu) => (demandee, contenu),
                    None => etat.remplacante(demandee)?,
                };
                Some(TuilePrete {
                    emprise: cadrage.emprise(demandee),
                    emprise_du_contenu: cadrage.emprise(cle),
                    contenu,
                })
            })
            .collect();
        self.notifier_si_travail(etat);
        resultats
    }
}

/// Passage des coordonnées Mercator à l'écran : une échelle et un décalage, au lieu d'une projection par sommet.
pub struct Cadrage {
    centre_ecran: Pos2,
    centre: PointMercator,
    echelle: f64,
}

impl Cadrage {
    pub fn new(projector: &Projector, zone: Rect, zoom: f64) -> Self {
        let centre = projector.unproject(zone.center().to_vec2());
        Self {
            centre_ecran: zone.center(),
            centre: en_mercator(LonLat {
                lon: centre.x(),
                lat: centre.y(),
            }),
            echelle: COTE_TUILE * zoom.exp2(),
        }
    }

    pub fn placer(&self, p: PointMercator) -> Pos2 {
        self.centre_ecran
            + vec2(
                ((p.x - self.centre.x) * self.echelle) as f32,
                ((p.y - self.centre.y) * self.echelle) as f32,
            )
    }

    /// Coin haut gauche et coin bas droit en Mercator d'un rectangle à l'écran.
    pub fn vers_mercator(&self, zone: Rect) -> (PointMercator, PointMercator) {
        let inv = |p: Pos2| PointMercator {
            x: self.centre.x + f64::from(p.x - self.centre_ecran.x) / self.echelle,
            y: self.centre.y + f64::from(p.y - self.centre_ecran.y) / self.echelle,
        };
        (inv(zone.min), inv(zone.max))
    }

    /// Emprise d'une tuile à l'écran.
    pub fn emprise(&self, cle: CleTuile) -> Rect {
        let n = f64::from(1u32 << cle.z);
        let coin = |x: u32, y: u32| {
            self.placer(PointMercator {
                x: f64::from(x) / n,
                y: f64::from(y) / n,
            })
        };
        Rect::from_min_max(coin(cle.x, cle.y), coin(cle.x + 1, cle.y + 1))
    }
}

fn touche(limite: &FiltreTerritoire, cle: CleTuile) -> bool {
    limite.intersecte_boite(emprise_tuile(TileId {
        zoom: cle.z,
        x: cle.x,
        y: cle.y,
    }))
}

/// Tuiles (z, x, y) qui recouvrent `zone` et touchent `limite`.
fn tuiles_visibles(
    projector: &Projector,
    zone: Rect,
    z: u8,
    limite: Option<&FiltreTerritoire>,
) -> Vec<CleTuile> {
    let nord_ouest = projector.unproject(zone.left_top().to_vec2());
    let sud_est = projector.unproject(zone.right_bottom().to_vec2());
    let n = f64::from(1u32 << z);
    let colonne = |lon: f64| ((lon + 180.0) / 360.0 * n).floor().clamp(0.0, n - 1.0) as u32;
    let ligne = |lat: f64| {
        let r = lat.clamp(-85.05, 85.05).to_radians();
        ((1.0 - (r.tan() + 1.0 / r.cos()).ln() / std::f64::consts::PI) / 2.0 * n)
            .floor()
            .clamp(0.0, n - 1.0) as u32
    };
    let (x0, x1) = (colonne(nord_ouest.x()), colonne(sud_est.x()));
    let (y0, y1) = (ligne(nord_ouest.y()), ligne(sud_est.y()));
    let mut tuiles = Vec::new();
    for x in x0.min(x1)..=x0.max(x1) {
        for y in y0.min(y1)..=y0.max(y1) {
            let cle = CleTuile { z, x, y };
            if limite.is_none_or(|limite| touche(limite, cle)) {
                tuiles.push(cle);
            }
        }
    }
    tuiles.truncate(VISIBLES_MAX);
    tuiles
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cle(x: u32) -> CleTuile {
        CleTuile { z: 15, x, y: 0 }
    }

    fn etat_vide() -> Etat<()> {
        Etat::new(Arc::new(|_| Ok(())))
    }

    fn avec_la_carte(zone: Rect, zoom: f64, essai: impl FnOnce(&Projector)) {
        let mut memoire = walkers::MapMemory::default();
        memoire.set_zoom(zoom).expect("zoom valide");
        let centre = walkers::lon_lat(5.04, 47.32);
        essai(&Projector::new(
            zone,
            &walkers::MercatorProjection,
            &memoire,
            centre,
        ));
    }

    #[test]
    fn les_tuiles_couvrent_toute_une_carte_en_plein_ecran() {
        let zone = Rect::from_min_size(Pos2::ZERO, vec2(3840.0, 2160.0));
        avec_la_carte(zone, 15.0, |projector| {
            let cadrage = Cadrage::new(projector, zone, 15.0);
            let couverte = tuiles_visibles(projector, zone, 15, None)
                .into_iter()
                .fold(Rect::NOTHING, |r, cle| r.union(cadrage.emprise(cle)));
            assert!(couverte.expand(0.1).contains_rect(zone), "{couverte:?}");
        });
    }

    /// Petit carré autour du centre de `avec_la_carte`.
    fn autour_de_dijon() -> Arc<FiltreTerritoire> {
        let emprise = geo::geodesie::EmpriseWgs84 {
            lon_min: 5.03,
            lat_min: 47.31,
            lon_max: 5.05,
            lat_max: 47.33,
        };
        Arc::new(FiltreTerritoire::depuis_anneaux(&[emprise.anneau()], &[]))
    }

    fn centre_de_la_limite() -> LonLat {
        LonLat {
            lon: 5.04,
            lat: 47.32,
        }
    }

    #[test]
    fn seules_les_tuiles_qui_touchent_la_limite_sont_visibles() {
        let zone = Rect::from_min_size(Pos2::ZERO, vec2(3840.0, 2160.0));
        let limite = autour_de_dijon();
        avec_la_carte(zone, 15.0, |projector| {
            let toutes = tuiles_visibles(projector, zone, 15, None);
            let limitees = tuiles_visibles(projector, zone, 15, Some(&limite));
            assert!(!limitees.is_empty() && limitees.len() < toutes.len());
            assert!(limitees.iter().all(|&cle| touche(&limite, cle)));
        });
    }

    #[test]
    fn la_limite_est_appliquee_avant_la_troncature() {
        // Carte assez grande pour dépasser VISIBLES_MAX : la limite, au centre, doit survivre.
        let zone = Rect::from_min_size(Pos2::ZERO, vec2(20_000.0, 20_000.0));
        let limite = autour_de_dijon();
        let mut memoire = walkers::MapMemory::default();
        memoire.set_zoom(15.0).expect("zoom valide");
        let projector = Projector::new(
            zone,
            &walkers::MercatorProjection,
            &memoire,
            walkers::lon_lat(5.04, 47.32),
        );
        assert!(!tuiles_visibles(&projector, zone, 15, Some(&limite)).is_empty());
    }

    #[test]
    fn limiter_abandonne_les_demandes_hors_limite_et_change_la_version() {
        let limite = autour_de_dijon();
        let centre = en_mercator(centre_de_la_limite());
        let n = f64::from(1u32 << 15);
        let dedans = CleTuile {
            z: 15,
            x: (centre.x * n) as u32,
            y: (centre.y * n) as u32,
        };
        let mut etat = etat_vide();
        etat.consulter(cle(1));
        etat.consulter(dedans);
        let version = etat.version;
        etat.limiter_a(limite);
        assert_eq!(etat.attente, vec![dedans]);
        assert!(!etat.tuiles.contains_key(&cle(1)));
        assert!(etat.version > version);
    }

    #[test]
    fn une_tuile_est_demandee_une_seule_fois_puis_rendue() {
        let mut etat = etat_vide();
        assert!(etat.consulter(cle(1)).is_none());
        assert!(etat.consulter(cle(1)).is_none());
        assert_eq!(etat.attente, vec![cle(1)]);
        etat.attente.clear();
        etat.ranger(cle(1), 0, Ok(()));
        assert!(etat.consulter(cle(1)).is_some());
        assert!(etat.attente.is_empty());
    }

    #[test]
    fn la_version_augmente_a_l_arrivee_ou_a_l_echec_d_une_tuile() {
        let mut etat = etat_vide();
        let v0 = etat.version;
        etat.ranger(cle(1), 0, Ok(()));
        let v1 = etat.version;
        assert!(v1 > v0, "tuile arrivée");
        etat.ranger(cle(2), 0, Err("panne".to_owned()));
        assert!(etat.version > v1, "tuile échouée");
    }

    #[test]
    fn les_fils_ne_sont_reveilles_que_pour_une_tuile_nouvelle() {
        let mut etat = etat_vide();
        assert!(!etat.prendre_travail_nouveau());
        etat.consulter(cle(1));
        assert!(etat.prendre_travail_nouveau());
        etat.consulter(cle(1));
        assert!(!etat.prendre_travail_nouveau(), "déjà demandée");
        etat.consulter(cle(2));
        etat.consulter(cle(3));
        assert!(etat.prendre_travail_nouveau());
        assert!(!etat.prendre_travail_nouveau());
    }

    #[test]
    fn une_tuile_en_echec_n_est_pas_redemandee_tout_de_suite() {
        let mut etat = etat_vide();
        etat.consulter(cle(2));
        etat.attente.clear();
        etat.ranger(cle(2), 0, Err("panne".to_owned()));
        assert!(etat.consulter(cle(2)).is_none());
        assert!(
            etat.attente.is_empty(),
            "pas de nouvelle demande avant le délai"
        );
        etat.echecs
            .insert(cle(2), Instant::now() - DELAI_NOUVEL_ESSAI);
        assert!(etat.consulter(cle(2)).is_none());
        assert_eq!(etat.attente, vec![cle(2)], "redemandée après le délai");
    }

    #[test]
    fn cadrage_vers_mercator_est_l_inverse_de_placer() {
        let cadrage = Cadrage {
            centre_ecran: Pos2::new(400.0, 300.0),
            centre: PointMercator { x: 0.51, y: 0.35 },
            echelle: COTE_TUILE * 14.0_f64.exp2(),
        };
        let zone = Rect::from_min_max(Pos2::new(100.0, 50.0), Pos2::new(700.0, 550.0));
        let (min_m, max_m) = cadrage.vers_mercator(zone);
        let min_ecran = cadrage.placer(min_m);
        let max_ecran = cadrage.placer(max_m);
        assert!((min_ecran.x - zone.min.x).abs() < 1e-3);
        assert!((min_ecran.y - zone.min.y).abs() < 1e-3);
        assert!((max_ecran.x - zone.max.x).abs() < 1e-3);
        assert!((max_ecran.y - zone.max.y).abs() < 1e-3);
    }

    #[test]
    fn une_tuile_en_echec_est_remplacee_par_sa_parente_chargee() {
        let mut etat = etat_vide();
        let parente = CleTuile { z: 13, x: 1, y: 0 };
        etat.ranger(parente, 0, Ok(()));
        assert!(!etat.en_panne);
        etat.consulter(cle(5));
        etat.ranger(cle(5), 0, Err("panne".to_owned()));
        assert!(etat.en_panne);
        assert!(etat.remplacante(cle(5)).is_some(), "5 >> 2 = 1");
        assert!(etat.remplacante(cle(9)).is_none(), "9 >> 2 = 2");
    }

    #[test]
    fn le_cadrage_place_les_points_comme_la_carte() {
        let mut memoire = walkers::MapMemory::default();
        let zone = Rect::from_min_size(Pos2::new(30.0, 40.0), vec2(900.0, 700.0));
        for zoom in [8.0, 11.3, 15.0, 18.7] {
            memoire.set_zoom(zoom).expect("zoom valide");
            let projector = Projector::new(
                zone,
                &walkers::MercatorProjection,
                &memoire,
                walkers::lon_lat(5.04, 47.32),
            );
            let cadrage = Cadrage::new(&projector, zone, zoom);
            for decalage in [-300.0, 0.0, 250.0] {
                let attendu = zone.center() + vec2(decalage, -decalage);
                let position = projector.unproject(attendu.to_vec2());
                let obtenu = cadrage.placer(en_mercator(LonLat {
                    lon: position.x(),
                    lat: position.y(),
                }));
                assert!(obtenu.distance(attendu) < 0.1, "zoom {zoom} : {obtenu:?}");
            }
        }
    }

    #[test]
    fn la_memoire_est_bornee() {
        let mut etat = etat_vide();
        for x in 0..(TUILES_MAX + 10) as u32 {
            etat.ranger(cle(x), 0, Ok(()));
        }
        assert_eq!(etat.tuiles.len(), TUILES_MAX);
        assert!(
            etat.consulter(cle(0)).is_none(),
            "la plus ancienne est partie"
        );
        let dernier = (TUILES_MAX + 9) as u32;
        assert!(etat.consulter(cle(dernier)).is_some());
    }

    #[test]
    fn la_file_d_attente_est_bornee_et_garde_les_plus_recentes() {
        let mut etat = etat_vide();
        for x in 0..(FILE_MAX + 5) as u32 {
            etat.consulter(cle(x));
        }
        assert_eq!(etat.attente.len(), FILE_MAX);
        assert_eq!(etat.attente.last(), Some(&cle((FILE_MAX + 4) as u32)));
        assert!(!etat.tuiles.contains_key(&cle(0)));
    }

    #[test]
    fn les_tuiles_sorties_de_la_vue_ne_sont_plus_attendues() {
        let mut etat = etat_vide();
        for x in 0..4 {
            etat.consulter(cle(x));
        }
        // La tuile 3 est en cours de chargement : elle n'est plus en attente, et son arrivée reste attendue.
        assert_eq!(etat.attente.pop(), Some(cle(3)));
        etat.oublier_l_invisible(&[cle(1)]);
        assert_eq!(etat.attente, [cle(1)]);
        assert!(!etat.tuiles.contains_key(&cle(0)) && etat.tuiles.contains_key(&cle(3)));
        etat.consulter(cle(0));
        assert_eq!(etat.attente, [cle(1), cle(0)], "de nouveau visible");
    }

    #[test]
    fn une_tuile_d_une_ancienne_generation_est_ignoree() {
        let mut etat = etat_vide();
        etat.generation = 2;
        let v0 = etat.version;
        etat.ranger(cle(1), 1, Ok(()));
        assert_eq!(etat.version, v0);
        assert!(etat.tuiles.is_empty());
        etat.ranger(cle(1), 2, Ok(()));
        assert_eq!(etat.version, v0 + 1);
        assert!(etat.tuiles.contains_key(&cle(1)));
    }

    #[test]
    fn reinitialiser_ignore_les_tuiles_en_vol_et_efface_la_panne() {
        let reserve = ReserveTuiles::new(Context::default(), |_| Ok(()));
        {
            let mut etat = reserve.partage.verrouiller();
            etat.en_panne = true;
            etat.tuiles.insert(cle(1), None);
            etat.attente.push(cle(2));
        }
        let ancienne_generation = reserve.partage.verrouiller().generation;
        reserve.reinitialiser();
        let mut etat = reserve.partage.verrouiller();
        assert!(!etat.en_panne);
        assert!(etat.tuiles.is_empty() && etat.attente.is_empty());
        assert_eq!(etat.generation, ancienne_generation + 1);
        etat.ranger(cle(1), ancienne_generation, Ok(()));
        assert!(etat.tuiles.is_empty());
    }

    #[test]
    fn les_echecs_sont_bornes() {
        let mut etat = etat_vide();
        for x in 0..(ECHECS_MAX + 20) as u32 {
            etat.ranger(cle(x), 0, Err("panne".to_owned()));
        }
        assert!(etat.echecs.len() <= ECHECS_MAX);
    }

    #[test]
    fn une_panique_du_chargeur_n_arrete_pas_la_reserve() {
        let reserve = ReserveTuiles::new(Context::default(), |c| {
            if c.x == 0 {
                panic!("essai");
            }
            Ok(c.x)
        });
        {
            let mut etat = reserve.partage.verrouiller();
            assert!(etat.consulter(cle(0)).is_none());
            reserve.notifier_si_travail(etat);
        }
        let limite = Instant::now() + Duration::from_secs(5);
        while reserve.en_cours() && Instant::now() < limite {
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(!reserve.en_cours());
        assert!(reserve.en_panne());
        let mut trouve = None;
        while trouve.is_none() && Instant::now() < limite {
            let mut etat = reserve.partage.verrouiller();
            trouve = etat.consulter(cle(1));
            reserve.notifier_si_travail(etat);
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(trouve.as_deref(), Some(&1));
        assert!(!reserve.en_panne());
    }

    #[test]
    fn les_fils_ne_demarrent_qu_a_la_premiere_demande() {
        let reserve = ReserveTuiles::avec_fils(Context::default(), 2, |c| Ok(c.x));
        assert!(!reserve.partage.verrouiller().fils_lances);
        let mut etat = reserve.partage.verrouiller();
        assert!(etat.consulter(cle(7)).is_none());
        reserve.notifier_si_travail(etat);
        assert!(reserve.partage.verrouiller().fils_lances);
        let limite = Instant::now() + Duration::from_secs(5);
        while reserve.en_cours() && Instant::now() < limite {
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(
            reserve.partage.verrouiller().consulter(cle(7)).as_deref(),
            Some(&7)
        );
    }
}
