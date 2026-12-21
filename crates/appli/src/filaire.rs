// SPDX-FileCopyrightText: 2026 Cédric COCHART
// SPDX-License-Identifier: GPL-2.0-or-later

//! Filaire Panoramax sur la carte : séquences (lignes, dès le zoom 6) et photos (points, dès le zoom 15), tirées des
//! tuiles vectorielles de l'API. Seules les tuiles visibles sont chargées, par quelques fils, en mémoire bornée.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use eframe::egui::epaint::CircleShape;
use eframe::egui::{Color32, Context, Pos2, Rect, Shape, Stroke, vec2};
use geo::geodesie::LonLat;
use services::ClientWeb;
use services::panoramax::ApiPanoramax;
use walkers::Projector;

use crate::couches_fixes::FormesDecoupees;
use crate::filtres::FiltrePhotos;
use crate::trace_filaire::{PointMercator, TraceTuile, en_mercator};

const FILS: usize = 4;
/// Tuiles gardées en mémoire, et tuiles demandées en attente au plus.
const TUILES_MAX: usize = 256;
const FILE_MAX: usize = 64;
/// Tuiles visibles demandées au plus pour une image (garde-fou si la fenêtre est très grande).
const VISIBLES_MAX: usize = 36;
/// Plus petit zoom où les séquences existent, et zoom de données maximal de l'API.
const ZOOM_MIN_LIGNES: f64 = 6.0;
const ZOOM_DONNEES_MAX: u8 = 15;
/// Zoom à partir duquel les photos (points) existent.
const ZOOM_MIN_POINTS: f64 = 15.0;
/// Attente avant de redemander une tuile qui a échoué.
const DELAI_NOUVEL_ESSAI: Duration = Duration::from_secs(10);
/// Côté, en points d'écran, d'une tuile affichée à son propre zoom.
const COTE_TUILE: f64 = 256.0;
/// Deux photos plus proches que cela, en points d'écran, ne donnent qu'un point.
const ECART_POINTS: f32 = 2.0;
/// Orange du site `web-measures` (#ff6f00), à 45 % d'opacité.
const ORANGE: Color32 = Color32::from_rgba_premultiplied(115, 50, 0, 115);
const BLANC_TRANSPARENT: Color32 = Color32::from_rgba_premultiplied(115, 115, 115, 115);
const RAYON_POINT: f32 = 2.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct CleTuile {
    z: u8,
    x: u32,
    y: u32,
}

#[derive(Default)]
struct Etat {
    /// `None` : demandée, pas encore arrivée.
    tuiles: HashMap<CleTuile, Option<Arc<TraceTuile>>>,
    arrivees: VecDeque<CleTuile>,
    attente: Vec<CleTuile>,
    echecs: HashMap<CleTuile, Instant>,
    /// Vrai si le dernier chargement a échoué.
    en_panne: bool,
    /// Vrai si une tuile a été ajoutée à `attente` depuis le dernier réveil des fils.
    travail_nouveau: bool,
    arret: bool,
    /// Augmente à chaque changement de ce qui est dessiné : le cache de la carte s'en sert pour savoir s'il est périmé.
    version: u64,
    /// Génération de configuration : toute tuile chargée pour une ancienne génération est ignorée.
    generation: u64,
    api: ApiPanoramax,
    filtre: FiltrePhotos,
}

impl Etat {
    fn new(api: ApiPanoramax, filtre: FiltrePhotos) -> Self {
        Self {
            tuiles: HashMap::new(),
            arrivees: VecDeque::new(),
            attente: Vec::new(),
            echecs: HashMap::new(),
            en_panne: false,
            travail_nouveau: false,
            arret: false,
            version: 0,
            generation: 0,
            api,
            filtre,
        }
    }
    /// Tuile arrivée, ou `None` en la mettant en attente de chargement.
    fn consulter(&mut self, cle: CleTuile) -> Option<Arc<TraceTuile>> {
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
    fn remplacante(&self, cle: CleTuile) -> Option<Arc<TraceTuile>> {
        (1..=cle.z).find_map(|ecart| {
            let parente = CleTuile {
                z: cle.z - ecart,
                x: cle.x >> ecart,
                y: cle.y >> ecart,
            };
            self.tuiles.get(&parente)?.clone()
        })
    }

    fn ranger(&mut self, cle: CleTuile, generation: u64, resultat: Result<TraceTuile, String>) {
        if generation != self.generation {
            return;
        }
        self.version += 1;
        self.en_panne = resultat.is_err();
        match resultat {
            Ok(trace) => {
                self.tuiles.insert(cle, Some(Arc::new(trace)));
                self.arrivees.push_back(cle);
                while self.arrivees.len() > TUILES_MAX {
                    if let Some(ancienne) = self.arrivees.pop_front() {
                        self.tuiles.remove(&ancienne);
                    }
                }
            }
            Err(_) => {
                self.tuiles.remove(&cle);
                self.echecs.insert(cle, Instant::now());
            }
        }
    }
}

struct Partage {
    etat: Mutex<Etat>,
    reveil: Condvar,
    client: Arc<ClientWeb>,
    contexte: Context,
}

fn verrouiller(etat: &Mutex<Etat>) -> MutexGuard<'_, Etat> {
    etat.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Partage {
    fn boucle(&self) {
        loop {
            let (cle, generation, api, filtre) = {
                let mut etat = verrouiller(&self.etat);
                loop {
                    if etat.arret {
                        return;
                    }
                    // La demande la plus récente (la dernière arrivée) est celle de la vue courante.
                    if let Some(cle) = etat.attente.pop() {
                        break (cle, etat.generation, etat.api.clone(), etat.filtre.clone());
                    }
                    etat = self
                        .reveil
                        .wait(etat)
                        .unwrap_or_else(PoisonError::into_inner);
                }
            };
            // Tracé préparé ici, une seule fois : le fil de l'interface n'a plus qu'à le placer à l'écran.
            let resultat = api
                .tuile_filaire(&self.client, cle.z, cle.x, cle.y)
                .map(|couches| {
                    TraceTuile::preparer(&couches, pas_de_simplification(cle.z), &filtre)
                });
            verrouiller(&self.etat).ranger(cle, generation, resultat);
            self.contexte.request_repaint();
        }
    }
}

pub struct Filaire {
    partage: Arc<Partage>,
}

impl Drop for Filaire {
    fn drop(&mut self) {
        verrouiller(&self.partage.etat).arret = true;
        self.partage.reveil.notify_all();
    }
}

/// Pas de simplification du tracé d'une tuile, en coordonnées Mercator : 1,5 point d'écran au zoom de la tuile. Les tuiles du zoom de données maximal, agrandies au-delà, gardent tous leurs sommets.
fn pas_de_simplification(z: u8) -> Option<f64> {
    (z < ZOOM_DONNEES_MAX).then(|| 1.5 / (COTE_TUILE * f64::from(1u32 << z)))
}

/// Passage des coordonnées Mercator à l'écran : une échelle et un décalage, au lieu d'une projection par sommet.
struct Cadrage {
    centre_ecran: Pos2,
    centre: PointMercator,
    echelle: f64,
}

impl Cadrage {
    fn new(projector: &Projector, zone: Rect, zoom: f64) -> Self {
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

    fn placer(&self, p: PointMercator) -> Pos2 {
        self.centre_ecran
            + vec2(
                ((p.x - self.centre.x) * self.echelle) as f32,
                ((p.y - self.centre.y) * self.echelle) as f32,
            )
    }
}

/// Largeur du trait d'une séquence : 0,6 au zoom 6, 1,5 au zoom 12, 3 au zoom 17 (comme sur `web-measures`).
fn largeur_trait(zoom: f64) -> f32 {
    let entre = |z0: f64, l0: f64, z1: f64, l1: f64| l0 + (zoom - z0) / (z1 - z0) * (l1 - l0);
    let largeur = if zoom < 12.0 {
        entre(6.0, 0.6, 12.0, 1.5)
    } else {
        entre(12.0, 1.5, 17.0, 3.0)
    };
    largeur.clamp(0.6, 3.0) as f32
}

/// Tuiles (z, x, y) qui recouvrent `zone`.
fn tuiles_visibles(projector: &Projector, zone: Rect, z: u8) -> Vec<CleTuile> {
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
            tuiles.push(CleTuile { z, x, y });
        }
    }
    tuiles.truncate(VISIBLES_MAX);
    tuiles
}

/// Emprise d'une tuile à l'écran.
fn rect_tuile(cadrage: &Cadrage, cle: CleTuile) -> Rect {
    let n = f64::from(1u32 << cle.z);
    let coin = |x: u32, y: u32| {
        cadrage.placer(PointMercator {
            x: f64::from(x) / n,
            y: f64::from(y) / n,
        })
    };
    Rect::from_min_max(coin(cle.x, cle.y), coin(cle.x + 1, cle.y + 1))
}

impl Filaire {
    pub fn new(
        client: Arc<ClientWeb>,
        contexte: Context,
        api: ApiPanoramax,
        filtre: FiltrePhotos,
    ) -> Self {
        let partage = Arc::new(Partage {
            etat: Mutex::new(Etat::new(api, filtre)),
            reveil: Condvar::new(),
            client,
            contexte,
        });
        for _ in 0..FILS {
            let partage = Arc::clone(&partage);
            std::thread::spawn(move || partage.boucle());
        }
        Self { partage }
    }

    /// Vrai tant que des tuiles sont attendues.
    pub fn en_cours(&self) -> bool {
        verrouiller(&self.partage.etat)
            .tuiles
            .values()
            .any(Option::is_none)
    }

    /// Vrai si le serveur Panoramax n'a pas fourni la dernière tuile demandée.
    pub fn en_panne(&self) -> bool {
        verrouiller(&self.partage.etat).en_panne
    }

    /// Vide la mémoire (après le vidage du cache).
    pub fn reinitialiser(&self) {
        let mut etat = verrouiller(&self.partage.etat);
        etat.tuiles.retain(|_, entree| entree.is_none());
        etat.arrivees.clear();
        etat.echecs.clear();
        etat.version += 1;
    }

    /// Change l'instance Panoramax ou le filtre des tuiles ; écarte les tuiles déjà chargées et ignore celles
    /// qui arriveraient de l'ancienne configuration.
    pub fn reconfigurer(&self, api: ApiPanoramax, filtre: FiltrePhotos) {
        let mut etat = verrouiller(&self.partage.etat);
        if etat.api == api && etat.filtre == filtre {
            return;
        }
        etat.api = api;
        etat.filtre = filtre;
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

    /// Version de ce qui est dessiné : change quand une tuile arrive ou échoue, et à la remise à zéro.
    pub fn version(&self) -> u64 {
        verrouiller(&self.partage.etat).version
    }

    /// Formes de ce qui est visible dans `zone` au zoom `zoom` de la carte, par rectangle de découpe (`decoupe` : celui du
    /// peintre de la carte). Une tuile qui manque est remplacée par la partie correspondante d'une tuile moins détaillée
    /// déjà chargée.
    /// Demande les tuiles visibles qui manquent (ou dont le dernier échec est assez ancien pour un nouvel essai). À
    /// appeler à chaque image : le dessin, lui, peut venir du cache des couches fixes et ne rien demander.
    pub fn demander_visibles(&self, projector: &Projector, zone: Rect, zoom: f64) {
        if zoom < ZOOM_MIN_LIGNES {
            return;
        }
        let z = (zoom.floor() as u8).min(ZOOM_DONNEES_MAX);
        let mut etat = verrouiller(&self.partage.etat);
        for cle in tuiles_visibles(projector, zone, z) {
            etat.consulter(cle);
        }
        let reveiller = etat.prendre_travail_nouveau();
        drop(etat);
        if reveiller {
            self.partage.reveil.notify_all();
        }
    }

    pub fn formes(
        &self,
        projector: &Projector,
        zone: Rect,
        decoupe: Rect,
        zoom: f64,
    ) -> Vec<FormesDecoupees> {
        if zoom < ZOOM_MIN_LIGNES {
            return Vec::new();
        }
        let z = (zoom.floor() as u8).min(ZOOM_DONNEES_MAX);
        let cadrage = Cadrage::new(projector, zone, zoom);
        let traces: Vec<(Rect, Arc<TraceTuile>)> = {
            let mut etat = verrouiller(&self.partage.etat);
            let prets = tuiles_visibles(projector, zone, z)
                .into_iter()
                .filter_map(|cle| match etat.consulter(cle) {
                    Some(trace) => Some((decoupe, trace)),
                    None => {
                        let cadre = rect_tuile(&cadrage, cle).intersect(decoupe);
                        Some((cadre, etat.remplacante(cle)?))
                    }
                })
                .collect();
            let reveiller = etat.prendre_travail_nouveau();
            drop(etat);
            if reveiller {
                self.partage.reveil.notify_all();
            }
            prets
        };
        let trait_sequence = Stroke::new(largeur_trait(zoom), ORANGE);
        let mut groupes: Vec<FormesDecoupees> = traces
            .iter()
            .map(|(cadre, trace)| FormesDecoupees {
                decoupe: *cadre,
                formes: formes_lignes(*cadre, &cadrage, trace, trait_sequence),
            })
            .collect();
        if zoom >= ZOOM_MIN_POINTS {
            groupes.push(FormesDecoupees {
                decoupe,
                formes: formes_photos(&cadrage, &traces, zone.expand(RAYON_POINT)),
            });
        }
        groupes
    }
}

/// Lignes d'une tuile qui touchent le rectangle de découpe `decoupe`.
fn formes_lignes(
    decoupe: Rect,
    cadrage: &Cadrage,
    trace: &TraceTuile,
    trait_ligne: Stroke,
) -> Vec<Shape> {
    let cadre = decoupe.expand(trait_ligne.width);
    trace
        .lignes
        .iter()
        .filter(|ligne| {
            Rect::from_min_max(cadrage.placer(ligne.min), cadrage.placer(ligne.max))
                .intersects(cadre)
        })
        .map(|ligne| {
            let points = ligne.sommets.iter().map(|&p| cadrage.placer(p)).collect();
            Shape::line(points, trait_ligne)
        })
        .collect()
}

/// Points des photos ; ceux qui se superposent à l'écran ne sont dessinés qu'une fois.
fn formes_photos(cadrage: &Cadrage, traces: &[(Rect, Arc<TraceTuile>)], zone: Rect) -> Vec<Shape> {
    let mut occupees = HashSet::new();
    let mut formes = Vec::new();
    for &photo in traces.iter().flat_map(|(_, trace)| &trace.photos) {
        let centre = cadrage.placer(photo);
        let case = (
            (centre.x / ECART_POINTS) as i32,
            (centre.y / ECART_POINTS) as i32,
        );
        if zone.contains(centre) && occupees.insert(case) {
            formes.push(Shape::Circle(CircleShape {
                center: centre,
                radius: RAYON_POINT,
                fill: ORANGE,
                stroke: Stroke::new(0.7, BLANC_TRANSPARENT),
            }));
        }
    }
    formes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cle(x: u32) -> CleTuile {
        CleTuile { z: 15, x, y: 0 }
    }

    #[test]
    fn une_tuile_est_demandee_une_seule_fois_puis_rendue() {
        let mut etat = Etat::default();
        assert!(etat.consulter(cle(1)).is_none());
        assert!(etat.consulter(cle(1)).is_none());
        assert_eq!(etat.attente, vec![cle(1)]);
        etat.attente.clear();
        etat.ranger(cle(1), 0, Ok(TraceTuile::default()));
        assert!(etat.consulter(cle(1)).is_some());
        assert!(etat.attente.is_empty());
    }

    #[test]
    fn la_version_augmente_a_l_arrivee_ou_a_l_echec_d_une_tuile() {
        let mut etat = Etat::default();
        let v0 = etat.version;
        etat.ranger(cle(1), 0, Ok(TraceTuile::default()));
        let v1 = etat.version;
        assert!(v1 > v0, "tuile arrivée");
        etat.ranger(cle(2), 0, Err("panne".to_owned()));
        assert!(etat.version > v1, "tuile échouée");
    }

    #[test]
    fn les_fils_ne_sont_reveilles_que_pour_une_tuile_nouvelle() {
        let mut etat = Etat::default();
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
        let mut etat = Etat::default();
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
    fn une_tuile_en_echec_est_remplacee_par_sa_parente_chargee() {
        let mut etat = Etat::default();
        let parente = CleTuile { z: 13, x: 1, y: 0 };
        etat.ranger(parente, 0, Ok(TraceTuile::default()));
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
        let mut etat = Etat::default();
        for x in 0..(TUILES_MAX + 10) as u32 {
            etat.ranger(cle(x), 0, Ok(TraceTuile::default()));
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
        let mut etat = Etat::default();
        for x in 0..(FILE_MAX + 5) as u32 {
            etat.consulter(cle(x));
        }
        assert_eq!(etat.attente.len(), FILE_MAX);
        assert_eq!(etat.attente.last(), Some(&cle((FILE_MAX + 4) as u32)));
        assert!(!etat.tuiles.contains_key(&cle(0)));
    }

    #[test]
    fn largeur_du_trait_comme_sur_le_site() {
        assert!((largeur_trait(6.0) - 0.6).abs() < 1e-6);
        assert!((largeur_trait(12.0) - 1.5).abs() < 1e-6);
        assert!((largeur_trait(17.0) - 3.0).abs() < 1e-6);
        assert!((largeur_trait(19.0) - 3.0).abs() < 1e-6);
        assert!(largeur_trait(9.0) > 0.6 && largeur_trait(9.0) < 1.5);
    }

    #[test]
    fn une_tuile_d_une_ancienne_generation_est_ignoree() {
        let mut etat = Etat {
            generation: 2,
            ..Default::default()
        };
        let v0 = etat.version;
        etat.ranger(cle(1), 1, Ok(TraceTuile::default()));
        assert_eq!(etat.version, v0);
        assert!(etat.tuiles.is_empty());
        etat.ranger(cle(1), 2, Ok(TraceTuile::default()));
        assert_eq!(etat.version, v0 + 1);
        assert!(etat.tuiles.contains_key(&cle(1)));
    }
}
